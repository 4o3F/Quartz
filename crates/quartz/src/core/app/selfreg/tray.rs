use super::{Command, Error, Request, Snapshot};
use quartz_protocols::{
    ctdp,
    signal::{Evidence, ObjectId, RequestId, Signal, SignalKind, SignalSource},
};
use std::num::NonZeroU32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Reserve { count: Option<NonZeroU32> },
    Start,
    Immediate,
    Complete,
    Report,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub action: Action,
    pub object: ObjectId,
    pub generation: u64,
    pub version: i64,
}
#[derive(Debug, Clone)]
pub(crate) struct TrayRequest {
    pub target: Target,
    pub uuid: RequestId,
}
impl TrayRequest {
    pub(crate) fn prepare(
        self,
        snapshot: &Snapshot,
        context: &ctdp::Context,
    ) -> Result<Request, Error> {
        let current = snapshot
            .ctdp
            .generation(&self.target.object)
            .map_err(|source| Error::Ctdp { source })?;
        if current != self.target.generation || snapshot.last_event_id != self.target.version {
            return Err(Error::VersionConflict {
                expected: self.target.version,
                actual: snapshot.last_event_id,
            });
        }
        let command = match self.target.action {
            Action::Complete => ctdp::Command::TrayComplete {
                request_uuid: self.uuid.clone(),
                object: self.target.object,
            },
            action => ctdp::Command::Signal(Signal {
                source: SignalSource::Tray,
                kind: match action {
                    Action::Reserve { count } => SignalKind::Reserve { count },
                    Action::Start => SignalKind::Start { goal: None },
                    Action::Immediate => SignalKind::Immediate,
                    Action::Report => SignalKind::ReportSuspected,
                    Action::Complete => {
                        return Err(Error::Focus {
                            kind: quartz_protocol::ErrorKind::BadRequest,
                        });
                    }
                },
                object: Some(self.target.object),
                at: context.at,
                request_uuid: self.uuid.clone(),
                evidence: Evidence::None,
            }),
        };
        Ok(Request {
            uuid: self.uuid,
            expected_version: self.target.version,
            command: Command::Ctdp(command),
        })
    }
}
