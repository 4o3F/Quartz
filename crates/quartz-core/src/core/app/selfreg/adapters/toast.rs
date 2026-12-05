use super::super::{Error, Request, Selfreg, Snapshot, calls};
use quartz_data::store::selfreg::Event;
use quartz_domain::selfreg::signal::{ObjectId, RequestId};
use quartz_schema as wire;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, str::FromStr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetNotice {
    pub object: ObjectId,
    pub name: String,
    pub generation: u64,
}

impl ResetNotice {
    pub(in crate::core::app::selfreg) fn from_events(
        events: &[Event],
        snapshot: &Snapshot,
    ) -> Vec<Self> {
        events
            .iter()
            .filter_map(|event| {
                let Event::Ctdp(quartz_domain::selfreg::ctdp::Event::ChainReset {
                    metadata,
                    generation,
                    ..
                }) = event
                else {
                    return None;
                };
                let name = snapshot
                    .ctdp
                    .chains()
                    .get(&metadata.object)
                    .map(|chain| chain.definition.name.clone())
                    .or_else(|| {
                        snapshot
                            .ctdp
                            .reservations()
                            .get(&metadata.object)
                            .and_then(|reservation| {
                                snapshot
                                    .ctdp
                                    .chains()
                                    .get(&reservation.definition.target_chain)
                            })
                            .map(|chain| chain.definition.name.clone())
                    })?;
                Some(Self {
                    object: metadata.object.clone(),
                    name,
                    generation: *generation,
                })
            })
            .collect()
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardRequest {
    pub toast: String,
}
impl quartz_protocol::client_request::CoreRequest for ForwardRequest {
    type Response = wire::status::AcceptedBody;
    const OP: quartz_protocol::Op = quartz_protocol::Op::UiOpen;
}

#[derive(Debug)]
pub struct Call {
    pub activation: Activation,
    pub reply: Option<
        tokio::sync::oneshot::Sender<
            Result<wire::status::AcceptedBody, quartz_protocol::ProtocolError>,
        >,
    >,
}

impl crate::core::app::SelfregPort {
    pub fn toast(
        &self,
        activation: Activation,
    ) -> Result<calls::Reply<wire::status::AcceptedBody>, quartz_protocol::ProtocolError> {
        let (reply, receiver) = tokio::sync::oneshot::channel();
        self.submit_call(crate::core::app::SelfregAction::Toast(Box::new(Call {
            activation,
            reply: Some(reply),
        })))
        .map_err(|_| quartz_protocol::ProtocolError::new(quartz_protocol::ErrorKind::Busy))?;
        Ok(receiver)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    JudgeFail,
    OpenReview,
    OpenAllow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activation {
    pub action: Action,
    pub event: RequestId,
    pub chain: ObjectId,
    pub generation: u64,
    pub version: i64,
}

#[derive(Debug, snafu::Snafu)]
#[snafu(display("invalid toast activation arguments"))]
pub struct ParseActivationError;

impl Activation {
    pub(crate) fn fail_request(&self, event_id: i64) -> Result<Request, Error> {
        Selfreg::wire_request(calls::focus::WriteRequest::JudgeFail(
            wire::selfreg::FocusJudgeFailRequest {
                request_uuid: wire::selfreg::SelfregRequestUuid(self.request_uuid().into()),
                expected_version: wire::selfreg::SelfregVersion(self.version as u64),
                suspect: wire::selfreg::FocusSuspectRef {
                    object: wire::selfreg::ProtocolObjectId(self.chain.clone().into()),
                    generation: wire::selfreg::ChainGeneration(self.generation),
                    event_id: wire::selfreg::SelfregEventId(event_id as u64),
                },
            },
        ))
    }

    pub(crate) fn is_pending(&self, snapshot: &Snapshot) -> bool {
        self.version == snapshot.last_event_id
            && snapshot.ctdp.pending(&self.chain).is_ok_and(|pending| {
                pending.iter().any(|item| {
                    item.generation == self.generation && item.id.as_str() == self.event.as_str()
                })
            })
    }
    pub fn arguments(&self) -> String {
        let action = match self.action {
            Action::JudgeFail => "judge_fail",
            Action::OpenReview => "open_adjudicate",
            Action::OpenAllow => "open_allow",
        };
        let mut arguments = format!(
            "action={action}&v=1&vid={}&cid={}&gen={}&ver={}",
            self.event, self.chain, self.generation, self.version
        );
        if self.action == Action::JudgeFail {
            arguments.push_str(&format!("&req={}", self.request_uuid()));
        }
        arguments
    }

    pub fn request_uuid(&self) -> RequestId {
        let bytes = Sha256::digest(format!(
            "quartz.toast.fail.v1:{}:{}:{}:{}",
            self.event, self.chain, self.generation, self.version
        ));
        let mut uuid = bytes[..16].to_vec();
        uuid[6] = (uuid[6] & 15) | 0x80;
        uuid[8] = (uuid[8] & 63) | 0x80;
        let hex: String = uuid.iter().map(|b| format!("{b:02x}")).collect();
        format!(
            "{}-{}-{}-{}-{}",
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..]
        )
        .parse()
        .expect("formatted request uuid")
    }
}

impl FromStr for Activation {
    type Err = ParseActivationError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.len() > 512 || !value.is_ascii() {
            return Err(ParseActivationError);
        }
        let mut fields = BTreeMap::new();
        for field in value.split('&') {
            let (key, value) = field.split_once('=').ok_or(ParseActivationError)?;
            if fields.insert(key, value).is_some() {
                return Err(ParseActivationError);
            }
        }
        let field = |name| fields.get(name).copied().ok_or(ParseActivationError);
        if field("v")? != "1" {
            return Err(ParseActivationError);
        }
        let action = match field("action")? {
            "judge_fail" => Action::JudgeFail,
            "open_adjudicate" => Action::OpenReview,
            "open_allow" => Action::OpenAllow,
            _ => return Err(ParseActivationError),
        };
        let parsed = Self {
            action,
            event: field("vid")?.parse().map_err(|_| ParseActivationError)?,
            chain: field("cid")?.parse().map_err(|_| ParseActivationError)?,
            generation: field("gen")?.parse().map_err(|_| ParseActivationError)?,
            version: field("ver")?.parse().map_err(|_| ParseActivationError)?,
        };
        if parsed.version <= 0
            || fields.len() != if action == Action::JudgeFail { 7 } else { 6 }
            || field("gen")? != parsed.generation.to_string()
            || field("ver")? != parsed.version.to_string()
        {
            return Err(ParseActivationError);
        }
        if action == Action::JudgeFail && field("req")? != parsed.request_uuid().as_str() {
            return Err(ParseActivationError);
        }
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample(action: Action) -> Activation {
        Activation {
            action,
            event: "10000000-0000-0000-0000-000000000001"
                .parse()
                .expect("event"),
            chain: "20000000-0000-0000-0000-000000000001"
                .parse()
                .expect("chain"),
            generation: 2,
            version: 7,
        }
    }

    #[test]
    fn arguments_round_trip_and_reject_missing_duplicate_unknown_and_modified_fields() {
        for action in [Action::JudgeFail, Action::OpenReview, Action::OpenAllow] {
            let value = sample(action);
            assert_eq!(
                value.arguments().parse::<Activation>().expect("parse"),
                value
            );
            for invalid in [
                value.arguments().replace("&v=1", "&v=2"),
                value.arguments().replace("&vid=", "&missing="),
                format!("{}&extra=1", value.arguments()),
                format!("{}&gen=2", value.arguments()),
                value.arguments().replace("&ver=7", "&ver=-1"),
            ] {
                assert!(invalid.parse::<Activation>().is_err(), "{invalid}");
            }
        }
        let value = sample(Action::JudgeFail).arguments();
        assert!(
            value
                .replace("&gen=2", "&gen=3")
                .parse::<Activation>()
                .is_err()
        );
        assert!(
            value
                .replace("&ver=7", "&ver=8")
                .parse::<Activation>()
                .is_err()
        );
        assert!(
            value
                .replace("10000000", "10000001")
                .parse::<Activation>()
                .is_err()
        );
        assert!(
            value
                .replace("20000000", "20000001")
                .parse::<Activation>()
                .is_err()
        );
    }
}
