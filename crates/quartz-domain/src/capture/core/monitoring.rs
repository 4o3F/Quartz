//! Privacy-filtered foreground input for monitoring.

use super::super::{CaptureLevel, Foreground, IntervalFact, OpenAvailability, RowId, phase::Phase};
use super::{
    availability::AvailabilityTracker, batch::BatchLedger, foreground::ForegroundTracker,
    web::WebCorrelator,
};
/// Retained foreground values available to monitoring after capture privacy filtering.
pub struct MonitoringForeground {
    /// Executable name reported for the retained application.
    pub exe_name: Option<String>,
    /// Stable application identity key.
    pub identity_key: String,
    /// Application display name.
    pub display_name: String,
    /// Foreground window class.
    pub window_class: String,
    /// Window title retained by the effective privacy policy.
    pub title: Option<String>,
    /// Domain retained for the linked browser tab.
    pub domain: Option<String>,
    /// Tab title retained by the effective privacy policy.
    pub tab_title: Option<String>,
}
impl std::fmt::Debug for MonitoringForeground {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MonitoringForeground")
            .field("has_title", &self.title.is_some())
            .field("has_domain", &self.domain.is_some())
            .field("has_tab_title", &self.tab_title.is_some())
            .finish_non_exhaustive()
    }
}

pub struct MonitoringInput {
    pub trusted: bool,
    pub required_batch: u64,
    pub interval: Option<RowId>,
    pub foreground: Option<MonitoringForeground>,
    pub availability: Vec<OpenAvailability>,
}
impl std::fmt::Debug for MonitoringInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MonitoringInput")
            .field("interval", &self.interval)
            .field("availability", &self.availability.len())
            .finish_non_exhaustive()
    }
}

pub(super) fn input(
    phase: &Phase,
    ledger: &BatchLedger,
    tracker: &ForegroundTracker,
    web: &WebCorrelator,
    availability: &AvailabilityTracker,
) -> MonitoringInput {
    let mut input = MonitoringInput {
        trusted: !matches!(
            phase,
            Phase::Gap(_) | Phase::Ended | Phase::AwaitingSession { .. }
        ),
        required_batch: ledger.emitted().get(),
        interval: None,
        foreground: None,
        availability: availability.monitor_rows(),
    };
    let Some(row) = phase.interval() else {
        return input;
    };
    let IntervalFact::Window { fields, .. } = row.fact else {
        return input;
    };
    if fields.level == CaptureLevel::Excluded {
        input.trusted = false;
        return input;
    }
    let Some(Foreground::Window { facts, .. }) = tracker.current() else {
        return input;
    };
    input.interval = Some(row.id);
    input.foreground = Some(MonitoringForeground {
        exe_name: facts.exe_name,
        identity_key: facts.app.key(),
        display_name: facts.display_name,
        window_class: facts.class,
        title: fields.title,
        domain: web.fields().and_then(|fields| fields.domain.clone()),
        tab_title: web.fields().and_then(|fields| fields.tab_title.clone()),
    });
    input
}
