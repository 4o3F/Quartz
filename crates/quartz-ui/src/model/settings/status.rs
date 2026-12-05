//! Core status snapshot and live recording updates.

use quartz_schema as wire;

use super::{RequestState, SettingsEffect, SettingsGeneration};
use crate::request::LoadDataError;

/// Load state of `core.status`.
#[derive(Debug)]
pub(crate) enum CoreStatusLoadState {
    Loading,
    Ready(wire::status::CoreStatusResponse),
    Failed(LoadDataError),
}

#[derive(Debug)]
pub(super) struct CoreStatus {
    core_status: RequestState<CoreStatusLoadState>,
}

impl CoreStatus {
    pub(super) fn new() -> Self {
        Self {
            core_status: RequestState {
                state: CoreStatusLoadState::Loading,
                generation: SettingsGeneration::default(),
            },
        }
    }

    /// Current load state of `core.status`.
    #[must_use]
    pub(super) const fn core_status(&self) -> &CoreStatusLoadState {
        &self.core_status.state
    }

    /// Requests fresh `core.status` metadata for the About card.
    #[must_use]
    pub(super) fn load_core_status(&mut self) -> SettingsEffect {
        self.core_status.generation = self.core_status.generation.next();
        if !matches!(self.core_status.state, CoreStatusLoadState::Ready(_)) {
            self.core_status.state = CoreStatusLoadState::Loading;
        }
        SettingsEffect::LoadCoreStatus {
            generation: self.core_status.generation,
        }
    }

    /// Applies the reply from `core.status`, dropping stale generations.
    pub(super) fn apply_core_status_loaded(
        &mut self,
        generation: SettingsGeneration,
        result: Result<wire::status::CoreStatusResponse, LoadDataError>,
    ) {
        if !self.core_status.generation.accepts(generation) {
            return;
        }
        match result {
            Ok(response) => {
                self.core_status.state = CoreStatusLoadState::Ready(response);
            }
            Err(error) => {
                if !matches!(self.core_status.state, CoreStatusLoadState::Ready(_)) {
                    self.core_status.state = CoreStatusLoadState::Failed(error);
                }
            }
        }
    }

    /// Keeps the About recording status synchronized with live `StateSnapshot` pushes.
    pub(super) fn sync_recording_state(
        &mut self,
        recording: bool,
        stop_reason: Option<wire::status::StopReason>,
    ) {
        if let CoreStatusLoadState::Ready(status) = &mut self.core_status.state {
            status.recording = recording;
            status.stop_reason = stop_reason;
        }
    }
}
