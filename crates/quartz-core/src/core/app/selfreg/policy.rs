use super::{
    Command, Error, Selfreg, Snapshot,
    calls::{self, policy::WriteRequest},
};
use crate::persistence::query_runner::QueryRunner;
use quartz_data::{query::RunQueryError, store::Store};
use quartz_domain::rules::{self, RuleBody, RuleKind, RuleTarget, registry::RuleSnapshot};
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::{
    rsip,
    signal::{ObjectId, RequestId, UtcMillis},
};
use quartz_protocol::{ErrorKind, ProtocolError};
use quartz_schema as wire;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

fn reject() -> Error {
    Error::Focus {
        kind: quartz_protocol::ErrorKind::BadRequest,
    }
}
fn stale() -> Error {
    Error::Focus {
        kind: quartz_protocol::ErrorKind::SelfregPreviewStale,
    }
}
fn object(value: &wire::selfreg::ProtocolObjectId) -> ObjectId {
    value.0.clone().into()
}
fn uuid(value: &wire::selfreg::SelfregRequestUuid) -> RequestId {
    value.0.clone().into()
}
fn policy_definition(value: wire::selfreg::PolicyDefinition) -> rsip::PolicyDefinition {
    let check = |value: wire::selfreg::SelfregRuleReference| rsip::PolicyCheckRef {
        full_name: value.full_name,
        version: value.version.get(),
    };
    rsip::PolicyDefinition {
        version: value.version,
        id: value.id.0.into(),
        name: value.name,
        description: value.description,
        kind: value.kind,
        evaluation: match value.evaluation {
            wire::selfreg::PolicyEvaluationMode::Manual {} => rsip::EvaluationMode::Manual,
            wire::selfreg::PolicyEvaluationMode::Automatic { check: value } => {
                rsip::EvaluationMode::Automatic {
                    check: check(value),
                }
            }
            wire::selfreg::PolicyEvaluationMode::AutomaticSuggestion { check: value } => {
                rsip::EvaluationMode::AutomaticSuggestion {
                    check: check(value),
                }
            }
        },
        strengthenable: value.strengthenable,
    }
}
fn definition(
    value: wire::selfreg::PolicyDefinition,
    snapshot: &RuleSnapshot,
) -> Result<rsip::PolicyDefinition, Error> {
    let definition = policy_definition(value);
    definition
        .validate()
        .map_err(|source| Error::Rsip { source })?;
    if let rsip::EvaluationMode::Automatic { check }
    | rsip::EvaluationMode::AutomaticSuggestion { check } = &definition.evaluation
    {
        let target = check
            .full_name
            .parse::<RuleTarget>()
            .map_err(|_| reject())?;
        let set = snapshot
            .state()
            .sets
            .get(target.set_key())
            .ok_or_else(reject)?;
        let version = set.versions.get(&check.version).ok_or_else(reject)?;
        let header = version.header.as_ref().unwrap_or(&set.current.set.header);
        if header.kind != RuleKind::PolicyCheck
            || set.current.enabled != rules::Enablement::Enabled
            || set.deletion != rules::registry::RuleSetDeletion::Active
            || !version.content.rule.iter().any(|rule| {
                rule.id == target.rule_id().as_str()
                    && matches!(rule.body, RuleBody::PolicyCheck { .. })
            })
        {
            return Err(reject());
        }
    }
    Ok(definition)
}
fn day(value: &wire::selfreg::SelfregLogicalDay) -> common::LogicalDay {
    common::LogicalDay {
        date: value.date,
        start: UtcMillis::new(value.start_utc_ms),
        end: UtcMillis::new(value.end_utc_ms),
    }
}
#[derive(Debug)]
struct Ticket {
    preview: rsip::ExtinguishPreview,
    version: u64,
    issued: i64,
}
#[derive(Debug, Default)]
pub(crate) struct Tickets {
    entries: BTreeMap<String, Ticket>,
    sequence: u64,
}
#[derive(Debug)]
pub struct EvaluationInput {
    pub request: wire::selfreg::PolicyEvaluateRequest,
    pub day: common::LogicalDay,
    pub version: wire::selfreg::SelfregVersion,
    pub zone: jiff::tz::TimeZone,
}
impl Selfreg {
    pub(crate) fn begin_policy_checks(
        &self,
        reader: &mut Option<quartz_data::store::ReadOnlyStore>,
        day: common::LogicalDay,
        zone: jiff::tz::TimeZone,
        rules: Arc<quartz_domain::rules::registry::RuleSnapshot>,
    ) -> Result<quartz_data::query::selfreg::PolicyCheckJob, Error> {
        let snapshot = self.snapshot()?;
        let requests = snapshot
            .rsip
            .settlements_on(&day)
            .map_err(|source| Error::Rsip { source })?
            .into_iter()
            .filter_map(|status| {
                let policy = status.policy;
                if policy.failed || !snapshot.operable(&policy.definition.id) {
                    return None;
                }
                let check = match &policy.definition.evaluation {
                    rsip::EvaluationMode::Manual => return None,
                    rsip::EvaluationMode::Automatic { check }
                    | rsip::EvaluationMode::AutomaticSuggestion { check } => check.clone(),
                };
                Some(quartz_data::query::selfreg::PolicyCheck {
                    policy: policy.definition.id.clone(),
                    configuration_version: policy.configuration_version,
                    check,
                })
            })
            .collect();
        quartz_data::query::selfreg::PolicyCheckJob::start(reader, day, zone, rules, requests)
            .map_err(|source| Error::PolicyQuery { source })
    }

    pub fn policy_request(request: WriteRequest) -> Result<super::Request, Error> {
        let (id, version) = request.identity();
        Ok(super::Request {
            uuid: uuid(id),
            expected_version: version.0.try_into().map_err(|_| reject())?,
            command: Command::Policy(Box::new(request)),
        })
    }
    pub fn preview_policy(
        &mut self,
        request: wire::selfreg::PolicyPreviewExtinguishRequest,
        context: &common::Context,
    ) -> Result<wire::selfreg::PolicyPreviewExtinguishResponse, Error> {
        let current = self.snapshot()?;
        if request.expected_version.0 != current.last_event_id as u64 {
            return Err(Error::VersionConflict {
                expected: request
                    .expected_version
                    .0
                    .try_into()
                    .map_err(|_| reject())?,
                actual: current.last_event_id,
            });
        }
        let preview = current
            .rsip
            .preview_extinguish(&object(&request.object))
            .map_err(|source| Error::Rsip { source })?;
        self.policy_previews.sequence = self
            .policy_previews
            .sequence
            .checked_add(1)
            .ok_or_else(reject)?;
        let token = quartz_domain::text::encode_hex(&Sha256::digest(serde_json::to_vec(&(
            request.expected_version,
            &preview,
            context.at,
            self.policy_previews.sequence,
        ))?));
        let policies = preview
            .policies
            .iter()
            .map(|id| wire::selfreg::ProtocolObjectId(id.clone().into()))
            .collect();
        if self.policy_previews.entries.len() >= 128
            && let Some(old) = self
                .policy_previews
                .entries
                .iter()
                .min_by_key(|(_, t)| t.issued)
                .map(|(k, _)| k.clone())
        {
            self.policy_previews.entries.remove(&old);
        }
        self.policy_previews.entries.insert(
            token.clone(),
            Ticket {
                preview,
                version: request.expected_version.0,
                issued: context.at.get(),
            },
        );
        Ok(wire::selfreg::PolicyPreviewExtinguishResponse {
            token: wire::selfreg::SelfregPreviewToken(token),
            policies,
            version: request.expected_version,
        })
    }
    fn policy_ticket(
        &self,
        token: &wire::selfreg::SelfregPreviewToken,
        root: &ObjectId,
        current: &Snapshot,
        context: &common::Context,
    ) -> Result<rsip::ExtinguishPreview, Error> {
        let ticket = self
            .policy_previews
            .entries
            .get(&token.0)
            .ok_or_else(stale)?;
        if ticket.version != current.last_event_id as u64
            || &ticket.preview.root != root
            || context.at.get() < ticket.issued
            || context.at.get().saturating_sub(ticket.issued) > 600_000
            || current.rsip.preview_extinguish(root).map_err(|_| stale())? != ticket.preview
        {
            return Err(stale());
        }
        Ok(ticket.preview.clone())
    }
    pub(super) fn prepare_policy(
        &self,
        rules: &RuleSnapshot,
        request: WriteRequest,
        current: &Snapshot,
        context: &common::Context,
    ) -> Result<Command, Error> {
        let request_uuid = uuid(request.identity().0);
        let action = match request {
            WriteRequest::GroupCreate(r) => rsip::UserAction::GroupCreate {
                definition: rsip::PolicyDefinition {
                    version: 1,
                    id: object(&r.object),
                    name: r.name.clone(),
                    description: r.name,
                    kind: rsip::PolicyKind::Active,
                    evaluation: rsip::EvaluationMode::Manual,
                    strengthenable: None,
                },
                members: r.members.iter().map(object).collect(),
                tolerance: r.tolerance,
                parent: r.parent.as_ref().map(object),
            },
            WriteRequest::GroupRelightMember(r) => rsip::UserAction::GroupRelightMember {
                group: object(&r.object),
                member: object(&r.member),
            },
            WriteRequest::Create(r) => rsip::UserAction::Create(definition(r.definition, rules)?),
            WriteRequest::Update(r) => rsip::UserAction::Update(definition(r.definition, rules)?),
            WriteRequest::Archive(r) => rsip::UserAction::Archive(object(&r.object)),
            WriteRequest::Strengthen(r) => rsip::UserAction::Strengthen(object(&r.object)),
            WriteRequest::Freeze(r) => rsip::UserAction::Freeze {
                policy: object(&r.object),
                from: r.from.to_string(),
                until: r.until.to_string(),
                reason: r.reason,
            },
            WriteRequest::Unfreeze(r) => rsip::UserAction::Unfreeze(object(&r.object)),
            WriteRequest::Light(r) => rsip::UserAction::Light {
                policy: object(&r.object),
                parent: r.parent.as_ref().map(object),
            },
            WriteRequest::Extinguish(r) => rsip::UserAction::Extinguish(self.policy_ticket(
                &r.preview_token,
                &object(&r.object),
                current,
                context,
            )?),
            WriteRequest::Settle(r) => {
                let day = day(&r.logical_day);
                if day.start >= day.end || day.date > context.logical_day.date {
                    return Err(reject());
                }
                if day.date == context.logical_day.date {
                    if r.timing != wire::selfreg::PolicySettlementTiming::ManualEarly
                        || day.start != context.logical_day.start
                        || day.end != context.logical_day.end
                    {
                        return Err(reject());
                    }
                } else if day.end > context.logical_day.start {
                    return Err(reject());
                }
                let policy = object(&r.object);
                if r.unmet_action == wire::selfreg::PolicyUnmetAction::Extinguish {
                    if r.result != wire::selfreg::PolicyCheckResult::Unsatisfied {
                        return Err(reject());
                    }
                    self.policy_ticket(
                        r.preview_token.as_ref().ok_or_else(reject)?,
                        &policy,
                        current,
                        context,
                    )?;
                }
                let decision = match r.result {
                    wire::selfreg::PolicyCheckResult::Satisfied => {
                        rsip::SettlementDecision::Satisfied
                    }
                    wire::selfreg::PolicyCheckResult::Unknown => rsip::SettlementDecision::Pending,
                    wire::selfreg::PolicyCheckResult::Unsatisfied => {
                        rsip::SettlementDecision::Unsatisfied {
                            action: match r.unmet_action {
                                wire::selfreg::PolicyUnmetAction::Keep => rsip::UnmetAction::Keep,
                                wire::selfreg::PolicyUnmetAction::Extinguish => {
                                    rsip::UnmetAction::Extinguish
                                }
                            },
                        }
                    }
                };
                rsip::UserAction::Settle {
                    policy,
                    day,
                    decision,
                }
            }
        };
        Ok(Command::Rsip(rsip::Command::User(rsip::UserCommand {
            request_uuid,
            base_version: current.rsip.version(),
            action,
        })))
    }
    pub fn policy_evaluation(
        &self,
        request: wire::selfreg::PolicyEvaluateRequest,
        context: &common::Context,
        zone: jiff::tz::TimeZone,
    ) -> Result<EvaluationInput, Error> {
        let current = self.snapshot()?;
        let day = day(&request.logical_day);
        if day.start >= day.end || day.date > context.logical_day.date || day.start > context.at {
            return Err(reject());
        }
        current
            .rsip
            .settlements_on(&day)
            .map_err(|source| Error::Rsip { source })?;
        Ok(EvaluationInput {
            request,
            day,
            version: wire::selfreg::SelfregVersion(current.last_event_id as u64),
            zone,
        })
    }
}
pub(crate) fn evaluation_response(
    input: &EvaluationInput,
    suggestions: Vec<quartz_data::query::selfreg::Suggestion>,
) -> Result<wire::selfreg::PolicyEvaluateResponse, quartz_protocol::ProtocolError> {
    use calls::internal;
    let limit = input.request.limit.map_or(100, |n| n.get().min(1000)) as usize;
    let after = input.request.after.as_ref().map(ToString::to_string);
    let mut suggestions = suggestions.into_iter().filter(|s| {
        after
            .as_deref()
            .is_none_or(|after| s.policy.as_str() > after)
    });
    let mut entries = Vec::new();
    for suggestion in suggestions.by_ref().take(limit) {
        entries.push(wire::selfreg::PolicySuggestion {
            policy: wire::selfreg::ProtocolObjectId(suggestion.policy.into()),
            configuration_version: suggestion.configuration_version,
            check: Some(wire::selfreg::SelfregRuleReferenceView {
                full_name: suggestion.check.full_name,
                version: std::num::NonZeroU32::new(suggestion.check.version)
                    .ok_or_else(|| internal("zero rule version"))?,
            }),
            logical_day: wire::selfreg::SelfregLogicalDayView {
                date: suggestion.day.date,
                start_utc_ms: suggestion.day.start.get(),
                end_utc_ms: suggestion.day.end.get(),
            },
            result: match suggestion.result {
                rsip::SettlementResult::Satisfied => wire::selfreg::PolicyCheckResult::Satisfied,
                rsip::SettlementResult::Unsatisfied => {
                    wire::selfreg::PolicyCheckResult::Unsatisfied
                }
                rsip::SettlementResult::Pending => wire::selfreg::PolicyCheckResult::Unknown,
            },
            evidence: wire::selfreg::PolicyCheckEvidence {
                first_fact: suggestion
                    .evidence
                    .first_fact
                    .map(|v| u64::try_from(v).and_then(quartz_domain::facts::FactId::try_from))
                    .transpose()
                    .map_err(internal)?,
                last_fact: suggestion
                    .evidence
                    .last_fact
                    .map(|v| u64::try_from(v).and_then(quartz_domain::facts::FactId::try_from))
                    .transpose()
                    .map_err(internal)?,
                duration_ms: suggestion.evidence.duration_ms,
                active_time: suggestion.evidence.active_time.map(UtcMillis::get),
            },
            unknown: suggestion
                .unknown
                .into_iter()
                .map(|reason| {
                    serde_json::to_value(reason)
                        .map_err(internal)
                        .and_then(|v| {
                            v.as_str()
                                .map(str::to_owned)
                                .ok_or_else(|| internal("unknown reason"))
                        })
                })
                .collect::<Result<_, _>>()?,
        });
    }
    let next = if suggestions.next().is_some() {
        entries.last().map(|entry| entry.policy.clone())
    } else {
        None
    };
    let result = wire::selfreg::PolicyEvaluateResponse {
        suggestions: entries,
        next,
        version: input.version,
    };
    if serde_json::to_vec(&result).map_err(internal)?.len() > crate::QUERY_LIMITS.max_response_bytes
    {
        return Err(calls::error(quartz_protocol::ErrorKind::PageTooLarge));
    }
    Ok(result)
}

pub trait StartPolicyExt {
    fn start_policy(
        &mut self,
        store: &mut Store,
        service: &Selfreg,
        input: EvaluationInput,
        rules: Arc<quartz_domain::rules::registry::RuleSnapshot>,
        reply: tokio::sync::oneshot::Sender<
            Result<wire::selfreg::PolicyEvaluateResponse, ProtocolError>,
        >,
    ) -> Result<(), RunQueryError>;
}

impl StartPolicyExt for QueryRunner {
    fn start_policy(
        &mut self,
        store: &mut Store,
        service: &Selfreg,
        input: EvaluationInput,
        rules: Arc<quartz_domain::rules::registry::RuleSnapshot>,
        reply: tokio::sync::oneshot::Sender<
            Result<wire::selfreg::PolicyEvaluateResponse, ProtocolError>,
        >,
    ) -> Result<(), RunQueryError> {
        if self.is_running() {
            let _ = reply.send(Err(ProtocolError::new(ErrorKind::Busy)));
            return Ok(());
        }
        let mut reader = store.take_query_reader();
        match service.begin_policy_checks(&mut reader, input.day.clone(), input.zone.clone(), rules)
        {
            Ok(job) => self.start_policy_job(
                job,
                move |suggestions| evaluation_response(&input, suggestions),
                reply,
            ),
            Err(error) => {
                if let Some(reader) = reader {
                    store.return_query_reader(reader);
                }
                let kind = match &error {
                    Error::PolicyQuery { source } => {
                        crate::persistence::data_error::data_kind(source.kind())
                    }
                    _ => ErrorKind::Internal,
                };
                let _ = reply.send(Err(ProtocolError::new(kind)));
                if let Error::PolicyQuery { source } = error
                    && matches!(
                        source,
                        RunQueryError::Cleanup { .. } | RunQueryError::ReaderUnavailable
                    )
                {
                    return Err(source.recover_reader(store));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::TimeZone;
    use quartz_domain::rules::{
        Enablement, InstalledSet, ParseContext, RuleOrigin, RuleSet,
        registry::{
            RegistryState, RuleRegistry, RuleSetDeletion, RuleSetState, RuleSetVersion,
            RuleSnapshot,
        },
    };
    use quartz_domain::selfreg::{common::LogicalDay, rsip::SettlementResult};

    #[test]
    fn policy_definition_conversion_matches_json_and_keeps_validation_errors() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../quartz-protocol/tests/fixtures/selfreg-responses.json"
        )))
        .expect("responses");
        let rules = RuleRegistry::from_state(Default::default())
            .expect("registry")
            .snapshots()
            .load();
        for entry in fixture
            .pointer("/policy_library/policies")
            .expect("/policy_library/policies field")
            .as_array()
            .expect("policies")
        {
            let value: wire::selfreg::PolicyDefinition =
                serde_json::from_value(entry.get("definition").expect("definition field").clone())
                    .expect("definition");
            let expected: rsip::PolicyDefinition =
                serde_json::from_value(serde_json::to_value(&value).expect("serialize"))
                    .expect("old conversion");
            assert_eq!(policy_definition(value.clone()), expected);
            let mut invalid = value;
            invalid.name.clear();
            assert!(matches!(
                definition(invalid, &rules),
                Err(Error::Rsip {
                    source: rsip::Error::InvalidDefinition
                })
            ));
        }
        let mut value: wire::selfreg::PolicyDefinition = serde_json::from_value(
            fixture
                .pointer("/policy_library/policies/0/definition")
                .expect("/policy_library/policies/0/definition field")
                .clone(),
        )
        .expect("definition");
        value.evaluation = wire::selfreg::PolicyEvaluationMode::Automatic {
            check: wire::selfreg::SelfregRuleReference {
                full_name: "missing.check/one".into(),
                version: std::num::NonZeroU32::new(1).expect("positive"),
            },
        };
        assert!(matches!(
            definition(value, &rules),
            Err(Error::Focus {
                kind: quartz_protocol::ErrorKind::BadRequest
            })
        ));
    }

    const CATEGORY: &str = "00000000-0000-0000-0000-000000000099";
    fn object(n: u64) -> ObjectId {
        format!("00000000-0000-0000-0000-{n:012x}")
            .parse()
            .expect("object")
    }
    fn snapshot(predicate: &str, condition: &str) -> Arc<RuleSnapshot> {
        let mut state = RegistryState::default();
        state.references.insert_category(CATEGORY, None, None);
        let condition = if condition.is_empty() && !predicate.contains("active_time") {
            "when=[{field='activity',op='equals',value='active'}]"
        } else {
            condition
        };
        let text = format!(
            "format='quartz-rules/1'\n[set]\nkey='user.check'\nkind='policy_check'\nname='Check'\n[[rule]]\nid='one'\nlabel='Check'\npredicate={predicate}\n{condition}\n"
        );
        let classification = format!(
            "format='quartz-rules/1'\n[set]\nkey='user.classification'\nkind='classification'\nname='Class'\n[[rule]]\nid='one'\nlabel='Class'\ncategory='{CATEGORY}'\nwhen=[{{field='app.exe_name',op='equals',value='editor.exe'}}]\n"
        );
        for text in [&text, &classification] {
            let set = RuleSet::parse(
                "policy.toml",
                text,
                ParseContext {
                    origin: RuleOrigin::User,
                    references: &state.references,
                },
            )
            .expect("rules");
            let version = RuleSetVersion {
                version: 1,
                content: set.content.clone(),
                header: Some(set.header.clone()),
                parent_version: None,
                note: None,
                created_utc_ms: Some(0),
            };
            state.sets.insert(
                set.header.key.parse().expect("key"),
                RuleSetState {
                    current: InstalledSet {
                        set,
                        version: 1,
                        enabled: Enablement::Enabled,
                        sibling_order: 0,
                    },
                    origin: RuleOrigin::User,
                    builtin_revision: None,
                    deletion: RuleSetDeletion::Active,
                    versions: std::collections::BTreeMap::from([(1, version)]),
                },
            );
        }
        RuleRegistry::from_state(state)
            .expect("registry")
            .snapshots()
            .load()
    }
    fn fixture_day(
        fixture: &quartz_data::store::test_support::query::QueryFixture,
    ) -> (LogicalDay, TimeZone) {
        let zone = TimeZone::try_system().expect("zone");
        let start = jiff::Timestamp::from_millisecond(fixture.start)
            .expect("start")
            .to_zoned_datetime(zone.clone());
        let end = start
            .date()
            .tomorrow()
            .expect("tomorrow")
            .to_datetime(start.time())
            .to_zoned_datetime(zone.clone())
            .expect("day end")
            .timestamp()
            .as_millisecond();
        (
            LogicalDay {
                date: start.date(),
                start: UtcMillis::new(fixture.start),
                end: UtcMillis::new(end),
            },
            zone,
        )
    }
    #[test]
    fn service_evaluates_automatic_modes_without_confirming_or_extinguishing() {
        use super::super::Request;
        use quartz_domain::selfreg::{rsip, signal::RequestId};
        let mut fixture = quartz_data::store::test_support::query::QueryFixture::new(2);
        fixture.fill_policy_inactive_tail();
        fixture
            .store
            .set_selfreg_enabled(quartz_data::store::selfreg::Enablement::Enabled)
            .expect("enable");
        let mut registry = quartz_data::rules::registry::RegistryShell::open(
            &mut fixture.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("clock"),
        )
        .expect("registry");
        let mut service = Selfreg::load(&mut fixture.store.selfreg()).expect("load");
        let (day, zone) = fixture_day(&fixture);
        let check = rsip::PolicyCheckRef {
            full_name: "user.check/one".to_owned(),
            version: 1,
        };
        let mut n = 100;
        for (index, evaluation) in [
            rsip::EvaluationMode::Manual,
            rsip::EvaluationMode::Automatic {
                check: check.clone(),
            },
            rsip::EvaluationMode::AutomaticSuggestion { check },
        ]
        .into_iter()
        .enumerate()
        {
            let offset = i64::try_from(index).expect("index") - 2;
            let date = day
                .date
                .checked_add(jiff::Span::new().days(offset))
                .expect("date offset");
            let start = date
                .at(0, 0, 0, 0)
                .to_zoned_datetime(zone.clone())
                .expect("start")
                .timestamp()
                .as_millisecond();
            let end = date
                .tomorrow()
                .expect("tomorrow")
                .at(0, 0, 0, 0)
                .to_zoned_datetime(zone.clone())
                .expect("end")
                .timestamp()
                .as_millisecond();
            let context = common::Context {
                at: UtcMillis::new(start),
                logical_day: common::LogicalDay {
                    date,
                    start: UtcMillis::new(start),
                    end: UtcMillis::new(end),
                },
            };
            let id = object(index as u64 + 1);
            for action in [
                rsip::UserAction::Create(rsip::PolicyDefinition {
                    version: 1,
                    id: id.clone(),
                    name: "Policy".to_owned(),
                    description: "Policy".to_owned(),
                    kind: rsip::PolicyKind::Passive,
                    evaluation,
                    strengthenable: None,
                }),
                rsip::UserAction::Light {
                    policy: id.clone(),
                    parent: None,
                },
            ] {
                n += 1;
                let uuid: RequestId = format!("00000000-0000-0000-0000-{n:012x}")
                    .parse()
                    .expect("request");
                let current = service.snapshot().expect("snapshot");
                let request = Request {
                    uuid: uuid.clone(),
                    expected_version: current.last_event_id,
                    command: Command::Rsip(rsip::Command::User(rsip::UserCommand {
                        request_uuid: uuid,
                        base_version: current.rsip.version(),
                        action,
                    })),
                };
                service
                    .handle(
                        &mut fixture.store.selfreg(),
                        &mut registry,
                        request,
                        &context,
                    )
                    .expect("policy command");
            }
        }
        let before = service.snapshot().expect("before");
        let mut reader = fixture.store.take_query_reader();
        let rules = snapshot(
            "{kind='duration_limit',start='00:00',end='23:59',max_duration_ms=2000}",
            "",
        );
        let mut job = service
            .begin_policy_checks(&mut reader, day.clone(), zone, rules)
            .expect("begin policies");
        let results = loop {
            if let Some(results) = job.advance().expect("advance") {
                break results;
            }
        };
        fixture
            .store
            .return_query_reader(job.finish().expect("finish"));
        assert_eq!(results.len(), 2);
        assert!(
            results
                .iter()
                .all(|suggestion| suggestion.result == SettlementResult::Satisfied)
        );
        assert_eq!(service.snapshot().expect("unchanged"), before);
        for status in before.rsip.settlements_on(&day).expect("daily") {
            assert_eq!(status.result, SettlementResult::Pending);
            assert_eq!(status.policy.internalized_days, 0);
            assert!(matches!(
                status.policy.placement,
                rsip::Placement::Lit { .. }
            ));
        }
    }
}
