use super::{Command, Error, Selfreg, Snapshot};
use crate::{ipc::selfreg::policy::WriteRequest, rules::registry::RegistryShell};
use quartz_domain::rules::{self, RuleBody, RuleKind, RuleTarget};
use quartz_protocol as wire;
use quartz_protocols::{
    ctdp, rsip,
    signal::{ObjectId, RequestId, UtcMillis},
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn reject() -> Error {
    Error::Focus {
        kind: wire::ErrorKind::BadRequest,
    }
}
fn stale() -> Error {
    Error::Focus {
        kind: wire::ErrorKind::SelfregPreviewStale,
    }
}
fn object(value: &wire::ProtocolObjectId) -> ObjectId {
    value.to_string().parse().expect("canonical uuid")
}
fn uuid(value: &wire::SelfregRequestUuid) -> RequestId {
    value.to_string().parse().expect("canonical uuid")
}
fn definition(
    value: wire::PolicyDefinition,
    registry: &RegistryShell,
) -> Result<rsip::PolicyDefinition, Error> {
    let definition: rsip::PolicyDefinition =
        serde_json::from_value(serde_json::to_value(value)?).map_err(|_| reject())?;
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
        let snapshot = registry.snapshots().load();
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
fn day(value: &wire::SelfregLogicalDay) -> rsip::LogicalDay {
    rsip::LogicalDay {
        date: value.date.to_string(),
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
pub(crate) struct EvaluationInput {
    pub request: wire::PolicyEvaluateRequest,
    pub day: rsip::LogicalDay,
    pub version: wire::SelfregVersion,
    pub zone: jiff::tz::TimeZone,
}
impl Selfreg {
    pub(crate) fn policy_request(request: WriteRequest) -> Result<super::Request, Error> {
        let (id, version) = request.identity();
        Ok(super::Request {
            uuid: uuid(id),
            expected_version: version.0.try_into().map_err(|_| reject())?,
            command: Command::Policy(Box::new(request)),
        })
    }
    pub(crate) fn preview_policy(
        &mut self,
        request: wire::PolicyPreviewExtinguishRequest,
        context: &ctdp::Context,
    ) -> Result<wire::PolicyPreviewExtinguishResponse, Error> {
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
            .map(|id| id.as_str().parse().map_err(|_| reject()))
            .collect::<Result<_, _>>()?;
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
        Ok(wire::PolicyPreviewExtinguishResponse {
            token: wire::SelfregPreviewToken(token),
            policies,
            version: request.expected_version,
        })
    }
    fn policy_ticket(
        &self,
        token: &wire::SelfregPreviewToken,
        root: &ObjectId,
        current: &Snapshot,
        context: &ctdp::Context,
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
        registry: &RegistryShell,
        request: WriteRequest,
        current: &Snapshot,
        context: &ctdp::Context,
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
            WriteRequest::Create(r) => {
                rsip::UserAction::Create(definition(r.definition, registry)?)
            }
            WriteRequest::Update(r) => {
                rsip::UserAction::Update(definition(r.definition, registry)?)
            }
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
                    if r.timing != wire::PolicySettlementTiming::ManualEarly
                        || day.start != context.logical_day.start
                        || day.end != context.logical_day.end
                    {
                        return Err(reject());
                    }
                } else if day.end > context.logical_day.start {
                    return Err(reject());
                }
                let policy = object(&r.object);
                if r.unmet_action == wire::PolicyUnmetAction::Extinguish {
                    if r.result != wire::PolicyCheckResult::Unsatisfied {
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
                    wire::PolicyCheckResult::Satisfied => rsip::SettlementDecision::Satisfied,
                    wire::PolicyCheckResult::Unknown => rsip::SettlementDecision::Pending,
                    wire::PolicyCheckResult::Unsatisfied => rsip::SettlementDecision::Unsatisfied {
                        action: match r.unmet_action {
                            wire::PolicyUnmetAction::Keep => rsip::UnmetAction::Keep,
                            wire::PolicyUnmetAction::Extinguish => rsip::UnmetAction::Extinguish,
                        },
                    },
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
    pub(crate) fn policy_evaluation(
        &self,
        request: wire::PolicyEvaluateRequest,
        context: &ctdp::Context,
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
            version: wire::SelfregVersion(current.last_event_id as u64),
            zone,
        })
    }
}
pub(crate) fn response(receipt: &super::Receipt) -> Result<serde_json::Value, wire::ProtocolError> {
    crate::ipc::selfreg::json(receipt)
}
pub(crate) fn evaluation_response(
    input: &EvaluationInput,
    suggestions: Vec<crate::query::selfreg::Suggestion>,
) -> Result<serde_json::Value, wire::ProtocolError> {
    use crate::ipc::selfreg::{bad, internal, json};
    let limit = input.request.limit.map_or(100, |n| n.get().min(1000)) as usize;
    let after = input.request.after.as_ref().map(ToString::to_string);
    let mut suggestions = suggestions.into_iter().filter(|s| {
        after
            .as_deref()
            .is_none_or(|after| s.policy.as_str() > after)
    });
    let mut entries = Vec::new();
    for suggestion in suggestions.by_ref().take(limit) {
        entries.push(wire::PolicySuggestion {
            policy: suggestion.policy.as_str().parse().map_err(internal)?,
            configuration_version: suggestion.configuration_version,
            check: Some(wire::SelfregRuleReferenceView {
                full_name: suggestion.check.full_name,
                version: std::num::NonZeroU32::new(suggestion.check.version)
                    .ok_or_else(|| internal("zero rule version"))?,
            }),
            logical_day: wire::SelfregLogicalDayView {
                date: suggestion.day.date.parse().map_err(bad)?,
                start_utc_ms: suggestion.day.start.get(),
                end_utc_ms: suggestion.day.end.get(),
            },
            result: match suggestion.result {
                rsip::SettlementResult::Satisfied => wire::PolicyCheckResult::Satisfied,
                rsip::SettlementResult::Unsatisfied => wire::PolicyCheckResult::Unsatisfied,
                rsip::SettlementResult::Pending => wire::PolicyCheckResult::Unknown,
            },
            evidence: wire::PolicyCheckEvidence {
                first_fact: suggestion
                    .evidence
                    .first_fact
                    .map(|v| v.try_into())
                    .transpose()
                    .map_err(internal)?,
                last_fact: suggestion
                    .evidence
                    .last_fact
                    .map(|v| v.try_into())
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
    let result = json(wire::PolicyEvaluateResponse {
        suggestions: entries,
        next,
        version: input.version,
    })?;
    if serde_json::to_vec(&result).map_err(internal)?.len() > crate::query::QUERY_MAX_RESPONSE_BYTES
    {
        return Err(crate::ipc::selfreg::error(wire::ErrorKind::PageTooLarge));
    }
    Ok(result)
}
