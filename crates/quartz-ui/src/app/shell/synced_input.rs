//! Input entities and the pending model-to-view synchronization flag they share.

/// Whether input entities need to be updated from their view model during render.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum InputSyncState {
    #[default]
    Synced,
    NeedsSync,
}

/// Keeps an input entity or a form's input set together with its synchronization state.
#[derive(Debug, Default)]
pub(super) struct SyncedInput<S> {
    pub(super) state: S,
    sync: InputSyncState,
}

impl<S> SyncedInput<S> {
    pub(super) fn mark_dirty(&mut self) {
        self.sync = InputSyncState::NeedsSync;
    }

    pub(super) fn mark_synced(&mut self) {
        self.sync = InputSyncState::Synced;
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.sync == InputSyncState::NeedsSync
    }

    /// Consumes a pending synchronization request before the caller updates the inputs.
    pub(super) fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.sync) == InputSyncState::NeedsSync
    }
}
