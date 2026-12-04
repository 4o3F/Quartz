//! Fixed week presentation data.
use super::*;
impl WeekPage {
    /// Lets fixed preview fixtures supply independent chart series from the design data.
    pub(crate) fn preview_data_mut(&mut self) -> Option<&mut WeekData> {
        match &mut self.state {
            WeekLoadState::Ready(data) => Some(data),
            _ => None,
        }
    }

    pub(crate) fn set_failure_total(&mut self, total: std::time::Duration) {
        if let WeekLoadState::Failed { total_active, .. } = &mut self.state {
            *total_active = Some(total);
        }
    }
}
