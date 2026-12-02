use super::{Command, Error, Request, Snapshot};
use quartz_domain::selfreg::{
    ctdp,
    signal::{Evidence, RequestId, Signal, SignalKind, SignalSource},
};
use quartz_protocol::{selfreg::ProtocolObjectId, settings::HotkeyAction};
#[derive(Debug, Clone)]
pub(crate) struct HotkeyRequest {
    pub action: HotkeyAction,
    pub chain: ProtocolObjectId,
    pub uuid: RequestId,
}
impl HotkeyRequest {
    pub(crate) fn prepare(
        self,
        snapshot: &Snapshot,
        context: &ctdp::Context,
    ) -> Result<Request, Error> {
        let chain = self
            .chain
            .to_string()
            .parse()
            .expect("canonical chain uuid");
        let target = snapshot.ctdp.chains().get(&chain).ok_or(Error::Focus {
            kind: quartz_protocol::ErrorKind::BadRequest,
        })?;
        let invalid = || Error::Focus {
            kind: quartz_protocol::ErrorKind::BadRequest,
        };
        let reservations = || {
            snapshot.ctdp.reservations().values().filter(|r| {
                r.definition.target_chain == chain && r.status == ctdp::DefinitionStatus::Active
            })
        };
        let (object, kind) = match self.action {
            HotkeyAction::Start => (chain.clone(), SignalKind::Start { goal: None }),
            HotkeyAction::Reserve => (
                reservations()
                    .find(|r| matches!(r.phase, ctdp::ReservationPhase::Ready))
                    .ok_or_else(invalid)?
                    .definition
                    .id
                    .clone(),
                SignalKind::Reserve { count: None },
            ),
            HotkeyAction::Immediate => (
                reservations()
                    .find(|r| matches!(r.phase, ctdp::ReservationPhase::Waiting(_)))
                    .ok_or_else(invalid)?
                    .definition
                    .id
                    .clone(),
                SignalKind::Immediate,
            ),
            HotkeyAction::Report => {
                let object = match target.phase {
                    ctdp::ChainPhase::Running(_) | ctdp::ChainPhase::AwaitingJudgment(_) => {
                        chain.clone()
                    }
                    ctdp::ChainPhase::Ready => reservations()
                        .find(|r| !matches!(r.phase, ctdp::ReservationPhase::Ready))
                        .ok_or_else(invalid)?
                        .definition
                        .id
                        .clone(),
                };
                (object, SignalKind::ReportSuspected)
            }
        };
        Ok(Request {
            uuid: self.uuid.clone(),
            expected_version: snapshot.last_event_id,
            command: Command::Ctdp(ctdp::Command::Signal(Signal {
                source: SignalSource::Hotkey,
                kind,
                object: Some(object),
                at: context.at,
                request_uuid: self.uuid,
                evidence: Evidence::None,
            })),
        })
    }
}
