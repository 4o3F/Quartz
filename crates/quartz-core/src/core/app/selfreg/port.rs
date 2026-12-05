//! Self-regulation request admission and publication channels.

use super as selfreg;
use crate::core::app::{CONTROL_CAPACITY, CaptureLife, deadlines};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use std::sync::Arc;

pub const SELFREG_REQUEST_CAPACITY: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfregIntent {
    Snapshot,
    Notify,
    OpenReview,
    TaskReady,
    HotkeyChainMissing,
    ToastExpired,
}

#[derive(Debug, Clone)]
pub struct SelfregPublication {
    pub reset_notices: Vec<selfreg::toast::ResetNotice>,
    pub toast_observations: std::collections::BTreeMap<
        quartz_domain::selfreg::signal::RequestId,
        quartz_domain::selfreg::notice::Observation,
    >,
    pub review: Option<selfreg::toast::Activation>,
    pub settings: quartz_schema::settings::SelfregSettings,
    pub version: i64,
    pub snapshot: Option<Arc<selfreg::Snapshot>>,
    pub pending_count: usize,
    pub intent: SelfregIntent,
}
impl SelfregPublication {
    pub(in crate::core::app) fn enabled(
        snapshot: Arc<selfreg::Snapshot>,
        intent: SelfregIntent,
    ) -> Result<Self, selfreg::Error> {
        let pending_count = snapshot
            .ctdp
            .chains()
            .keys()
            .chain(snapshot.ctdp.reservations().keys())
            .try_fold(0, |count, id| {
                snapshot
                    .ctdp
                    .pending(id)
                    .map(|pending| count + pending.len())
            })
            .map_err(|source| selfreg::Error::Ctdp { source })?;
        Ok(Self {
            reset_notices: Vec::new(),
            toast_observations: Default::default(),
            review: None,
            settings: quartz_schema::settings::SelfregSettings {
                enabled: quartz_schema::settings::SelfregEnabled::Enabled,
                ..Default::default()
            },
            version: snapshot.last_event_id,
            snapshot: Some(snapshot),
            pending_count,
            intent,
        })
    }
    pub(in crate::core::app) fn disabled(version: i64) -> Self {
        Self {
            reset_notices: Vec::new(),
            toast_observations: Default::default(),
            review: None,
            settings: quartz_schema::settings::SelfregSettings {
                enabled: quartz_schema::settings::SelfregEnabled::Disabled,
                ..Default::default()
            },
            version,
            snapshot: None,
            pending_count: 0,
            intent: SelfregIntent::Snapshot,
        }
    }
    pub(in crate::core::app) fn merge_intent(&mut self, previous: &Self) {
        if self.snapshot.is_some() {
            let mut notices = previous.reset_notices.clone();
            for notice in &self.reset_notices {
                if !notices.contains(notice) {
                    notices.push(notice.clone());
                }
            }
            self.reset_notices = notices;
        }
        if self.review.is_none() && self.snapshot.is_some() {
            self.review = previous.review.clone();
        }
        if self.intent == SelfregIntent::Snapshot
            && matches!(
                previous.intent,
                SelfregIntent::TaskReady
                    | SelfregIntent::HotkeyChainMissing
                    | SelfregIntent::ToastExpired
            )
            && self.snapshot.is_some()
        {
            self.intent = previous.intent;
        }
        if self.pending_count > 0 {
            self.intent = match (previous.intent, self.intent) {
                (SelfregIntent::HotkeyChainMissing, _) | (_, SelfregIntent::HotkeyChainMissing) => {
                    SelfregIntent::HotkeyChainMissing
                }
                (SelfregIntent::OpenReview, _) | (_, SelfregIntent::OpenReview) => {
                    SelfregIntent::OpenReview
                }
                (SelfregIntent::Notify, _) | (_, SelfregIntent::Notify) => SelfregIntent::Notify,
                (SelfregIntent::ToastExpired, _) | (_, SelfregIntent::ToastExpired) => {
                    SelfregIntent::ToastExpired
                }

                _ => SelfregIntent::Snapshot,
            };
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct MonitorPlan {
    pub(in crate::core::app) monitoring: Option<selfreg::monitor::Plan>,
    pub version: i64,
    pub snapshot: Option<Arc<selfreg::Snapshot>>,
    pub(in crate::core::app) deadlines: Vec<deadlines::ProtocolDeadline>,
}
pub(in crate::core::app) struct MonitorPublisher {
    sender: Sender<MonitorPlan>,
    replace: Receiver<MonitorPlan>,
}
impl MonitorPublisher {
    pub(in crate::core::app) fn channel() -> (Self, Receiver<MonitorPlan>) {
        let (sender, receiver) = crossbeam_channel::bounded(CONTROL_CAPACITY);
        (
            Self {
                sender,
                replace: receiver.clone(),
            },
            receiver,
        )
    }
    pub(in crate::core::app) fn publish(
        &self,
        plan: MonitorPlan,
    ) -> Result<(), SelfregAdmissionError> {
        match self.sender.try_send(plan) {
            Ok(()) => Ok(()),
            Err(TrySendError::Disconnected(_)) => Err(SelfregAdmissionError::Disconnected),
            Err(TrySendError::Full(plan)) => {
                let _ = self.replace.try_recv();
                self.sender
                    .try_send(plan)
                    .map_err(SelfregAdmissionError::from_send)
            }
        }
    }
}

#[derive(Debug)]
pub(crate) enum SelfregAction {
    Tray(Box<selfreg::tray::TrayRequest>),
    Toast(Box<selfreg::toast::Call>),
    Focus(Box<selfreg::calls::focus::WriteCall>),
    FocusPreview(Box<selfreg::calls::focus::PreviewCall>),
    Policy(Box<selfreg::calls::policy::WriteCall>),
    PolicyEvaluate(Box<selfreg::calls::policy::EvaluateCall>),
    External(Box<selfreg::adapters::signal::Call>),
    Hotkey(Box<selfreg::hotkeys::HotkeyRequest>),
    HotkeyHint,
    Execute(Box<selfreg::Request>),
    #[cfg_attr(not(test), expect(dead_code, reason = "constructed by runtime tests"))]
    SetEnabled(quartz_data::store::selfreg::Enablement),
    #[cfg_attr(not(test), expect(dead_code, reason = "constructed by runtime tests"))]
    OpenReview,
    Monitor(Box<selfreg::MonitorCandidate>),
}
#[derive(Debug)]
pub(crate) enum SelfregResponse {
    Handled,
    Receipt(selfreg::Receipt),
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "state values are inspected by runtime tests")
    )]
    State {
        mode: quartz_data::store::selfreg::Enablement,
        version: i64,
    },
}
pub(in crate::core::app) struct SelfregRequest {
    pub(in crate::core::app) action: SelfregAction,
    pub(in crate::core::app) reply: SelfregCompletion,
}
#[derive(Default)]
pub(in crate::core::app) struct SelfregCompletion(
    Option<Sender<Result<SelfregResponse, selfreg::Error>>>,
);
impl SelfregCompletion {
    pub(in crate::core::app) fn try_send(
        &self,
        result: Result<SelfregResponse, selfreg::Error>,
    ) -> Result<(), crossbeam_channel::TrySendError<Result<SelfregResponse, selfreg::Error>>> {
        match &self.0 {
            Some(reply) => reply.try_send(result),
            None => Ok(()),
        }
    }
}
impl From<Sender<Result<SelfregResponse, selfreg::Error>>> for SelfregCompletion {
    fn from(reply: Sender<Result<SelfregResponse, selfreg::Error>>) -> Self {
        Self(Some(reply))
    }
}
#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub enum SelfregAdmissionError {
    #[snafu(display("busy"))]
    Busy,
    #[snafu(display("selfreg worker disconnected"))]
    Disconnected,
}
impl SelfregAdmissionError {
    pub(in crate::core::app) fn from_send<T>(error: TrySendError<T>) -> Self {
        match error {
            TrySendError::Full(_) => Self::Busy,
            TrySendError::Disconnected(_) => Self::Disconnected,
        }
    }
}
pub(in crate::core::app) type HotkeyStatus =
    Arc<std::sync::Mutex<Vec<quartz_schema::settings::HotkeyRegistration>>>;

#[derive(Clone)]
pub struct SelfregPort {
    pub(in crate::core::app) queries: crate::persistence::query_dispatch::QueryPort,
    pub(in crate::core::app) sender: Sender<SelfregRequest>,
    pub(in crate::core::app) life: CaptureLife,
    pub(in crate::core::app) updates: tokio::sync::watch::Sender<()>,
    pub(in crate::core::app) hotkey_status: HotkeyStatus,
}
impl std::fmt::Debug for SelfregPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfregPort").finish_non_exhaustive()
    }
}
impl SelfregPort {
    pub fn submit_tray(
        &self,
        request: selfreg::tray::TrayRequest,
    ) -> Result<(), SelfregAdmissionError> {
        self.submit(SelfregAction::Tray(Box::new(request)))
            .map(|_| ())
    }
    pub fn submit_hotkey(
        &self,
        request: selfreg::hotkeys::HotkeyRequest,
    ) -> Result<(), SelfregAdmissionError> {
        self.submit(SelfregAction::Hotkey(Box::new(request)))
            .map(|_| ())
    }
    pub fn submit_hotkey_hint(&self) -> Result<(), SelfregAdmissionError> {
        self.submit(SelfregAction::HotkeyHint).map(|_| ())
    }
    pub fn activate_toast(
        &self,
        activation: selfreg::toast::Activation,
    ) -> Result<(), SelfregAdmissionError> {
        self.submit(SelfregAction::Toast(Box::new(selfreg::toast::Call {
            activation,
            reply: None,
        })))
        .map(|_| ())
    }
    pub fn record_hotkeys(&self, status: Vec<quartz_schema::settings::HotkeyRegistration>) {
        let mut previous = self
            .hotkey_status
            .lock()
            .expect("bounded hotkey status lock");
        if *previous != status {
            *previous = status;
            drop(previous);
            self.updates.send_replace(());
        }
    }
    pub fn changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.updates.subscribe()
    }
    pub(crate) fn submit(
        &self,
        action: SelfregAction,
    ) -> Result<Receiver<Result<SelfregResponse, selfreg::Error>>, SelfregAdmissionError> {
        let (reply, receiver) = crossbeam_channel::bounded(CONTROL_CAPACITY);
        self.admit(action, reply.into())?;
        Ok(receiver)
    }
    pub(in crate::core::app) fn submit_call(
        &self,
        action: SelfregAction,
    ) -> Result<(), SelfregAdmissionError> {
        self.admit(action, SelfregCompletion::default())
    }
    fn admit(
        &self,
        action: SelfregAction,
        reply: SelfregCompletion,
    ) -> Result<(), SelfregAdmissionError> {
        if self.life.is_stopped() {
            return Err(SelfregAdmissionError::Busy);
        }
        self.sender
            .try_send(SelfregRequest { action, reply })
            .map_err(SelfregAdmissionError::from_send)
    }
}
