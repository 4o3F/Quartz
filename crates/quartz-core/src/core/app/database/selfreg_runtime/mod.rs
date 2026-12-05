mod actions;
mod commit;
mod requests;
mod state;
#[cfg(test)]
mod tests;

use crate::{
    core::app,
    selfreg_external::{
        Registry,
        crypto::{CreateSecrets, SecretProvider},
    },
};

pub(in crate::core::app) struct SelfregRuntime {
    #[cfg(test)]
    pub(in crate::core::app::database) sync_calls: usize,
    selfreg: Option<app::selfreg::Selfreg>,
    needs_sync: bool,
    deferred_deadlines: Vec<app::deadlines::ProtocolDeadline>,
    monitor_version: i64,
    monitor_deadlines: Vec<app::deadlines::ProtocolDeadline>,
    external: Option<Registry<Box<dyn SecretProvider + Send>>>,
    secrets: CreateSecrets,
    deferred_monitors: std::collections::VecDeque<app::SelfregRequest>,
    capture_committed: app::selfreg::CaptureBarrier,
    hotkey_status: app::HotkeyStatus,
    toast_feedback: Option<quartz_schema::selfreg::ToastFeedback>,
    monitor: app::MonitorPublisher,
    selfreg_updates: tokio::sync::watch::Sender<()>,
}

impl SelfregRuntime {
    pub(in crate::core::app) fn new(
        capture_committed: app::selfreg::CaptureBarrier,
        selfreg_updates: tokio::sync::watch::Sender<()>,
        hotkey_status: app::HotkeyStatus,
        monitor: app::MonitorPublisher,
        secrets: CreateSecrets,
    ) -> Self {
        Self {
            #[cfg(test)]
            sync_calls: 0,
            selfreg: None,
            needs_sync: false,
            deferred_deadlines: Vec::new(),
            monitor_version: 0,
            monitor_deadlines: Vec::new(),
            external: None,
            secrets,
            deferred_monitors: Default::default(),
            capture_committed,
            hotkey_status,
            toast_feedback: None,
            monitor,
            selfreg_updates,
        }
    }
    fn invalidate_focus_previews(&mut self) {
        if let Some(service) = &mut self.selfreg {
            service.invalidate_focus_previews();
        }
    }

    pub(in crate::core::app) fn hotkey_status(
        &self,
    ) -> Vec<quartz_schema::settings::HotkeyRegistration> {
        self.hotkey_status
            .lock()
            .expect("bounded hotkey status lock")
            .clone()
    }

    pub(in crate::core::app) fn shutdown(
        &mut self,
        requests: &crossbeam_channel::Receiver<app::SelfregRequest>,
    ) {
        while let Some(request) = self.deferred_monitors.pop_front() {
            let _ = request.reply.try_send(Err(app::selfreg::Error::Busy));
        }
        while let Ok(request) = requests.try_recv() {
            let _ = request.reply.try_send(Err(app::selfreg::Error::Busy));
        }
        self.selfreg = None;
    }
}
