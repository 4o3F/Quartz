//! Commands and capture evidence admitted by the self-regulation runtime.
use super::{Error, Snapshot, calls, toast};
use crate::core::app::deadlines::ProtocolDeadline;
use quartz_data::rules::registry::RegistryResult;
use quartz_domain::{
    capture::{RowId, RunId},
    rules::Rule,
    selfreg::{
        ctdp, rsip,
        signal::{Evidence, RequestId, Signal, SignalKind, SignalSource},
    },
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum Command {
    Focus(Box<calls::focus::WriteRequest>),
    Policy(Box<calls::policy::WriteRequest>),
    External(Box<crate::selfreg_external::VerifiedSignal>),
    Deadline(ProtocolDeadline),
    Monitor(Box<MonitorCandidate>),
    Ctdp(ctdp::Command),
    Rsip(rsip::Command),
    AllowWithRule {
        command: ctdp::UserCommand,
        rule: Box<Rule>,
    },
}
impl Command {
    pub(super) fn identity(&self) -> (RequestId, SignalSource) {
        match self {
            Self::Ctdp(
                ctdp::Command::TrayComplete { request_uuid, .. }
                | ctdp::Command::TrayAbandon { request_uuid, .. },
            ) => (request_uuid.clone(), SignalSource::Tray),
            Self::Focus(request) => {
                let (request_uuid, _) = request.identity();
                (request_uuid.0.clone().into(), SignalSource::User)
            }
            Self::Policy(request) => {
                let (request_uuid, _) = request.identity();
                (request_uuid.0.clone().into(), SignalSource::User)
            }
            Self::External(verified) => {
                (verified.request_uuid().0.clone().into(), verified.source())
            }
            Self::Deadline(deadline) => (deadline.request_uuid(), SignalSource::Monitor),
            Self::Monitor(candidate) => {
                (candidate.signal.request_uuid.clone(), SignalSource::Monitor)
            }
            Self::Ctdp(ctdp::Command::User(command)) | Self::AllowWithRule { command, .. } => {
                (command.request_uuid.clone(), SignalSource::User)
            }
            Self::Ctdp(ctdp::Command::Deadline(command)) => {
                (command.request_uuid.clone(), SignalSource::Monitor)
            }
            Self::Ctdp(ctdp::Command::Signal(signal))
            | Self::Rsip(rsip::Command::Signal(signal))
            | Self::Rsip(rsip::Command::Evidence { signal, .. }) => {
                (signal.request_uuid.clone(), signal.source.clone())
            }
            Self::Rsip(rsip::Command::User(command)) => {
                (command.request_uuid.clone(), SignalSource::User)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureBarrier {
    pub run: RunId,
    pub sequence: u64,
}
impl CaptureBarrier {
    pub(in crate::core::app) fn admits(self, required: Self) -> bool {
        self.run == required.run && self.sequence >= required.sequence
    }
}
#[derive(Debug, Clone)]
pub struct MonitorCandidate {
    pub kind: CaptureFactKind,
    pub task: Option<MonitorTaskRef>,
    pub committed_ids: Option<(u64, u64)>,
    pub barrier: CaptureBarrier,
    pub first: RowId,
    pub last: RowId,
    pub signal: Signal,
    pub expected_version: i64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CaptureFactKind {
    Interval,
    Availability,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MonitorTaskRef {
    pub session: RequestId,
    pub generation: u64,
    pub rule_epoch: u64,
    pub metadata_version: i64,
}
impl MonitorCandidate {
    pub(in crate::core::app) fn validate(&self) -> Result<(), Error> {
        if self.signal.source != SignalSource::Monitor
            || self.signal.kind != SignalKind::ReportSuspected
            || self.signal.object.is_none()
            || self.signal.evidence != Evidence::None
            || self.first.get() == 0
            || self.first > self.last
        {
            return Err(Error::InvalidMonitor);
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Request {
    pub uuid: RequestId,
    pub expected_version: i64,
    pub command: Command,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub request_uuid: RequestId,
    pub event_ids: Vec<i64>,
    pub state_version: i64,
}

#[derive(Debug)]
pub struct Publication {
    pub reset_notices: Vec<toast::ResetNotice>,
    pub snapshot: Arc<Snapshot>,
    #[cfg_attr(not(test), expect(dead_code, reason = "inspected by runtime tests"))]
    pub rules: Option<RegistryResult>,
}
#[derive(Debug)]
pub struct Outcome {
    pub receipt: Receipt,
    pub publication: Option<Publication>,
}
