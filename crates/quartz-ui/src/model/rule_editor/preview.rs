//! Fixed editor report inputs for the gallery.
use super::*;
impl RuleEditor {
    pub(crate) fn omit_sample_table(&mut self) {
        if let Some(session) = &mut self.buffer.session
            && let PreviewState::Ready(report) = &mut session.preview
        {
            report.samples = None;
        }
    }
}
