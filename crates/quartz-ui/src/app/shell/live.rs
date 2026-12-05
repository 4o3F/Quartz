//! Live Today state and intents. All I/O runs through the pipe thread.
use crate::request::{DayGeneration, LoadDataError};
use crate::{
    format::{Formatter, Msg},
    link::{DayRequest, Link},
    model::Day,
};
use gpui_kit::Task;
use quartz_schema::{state::StateSnapshot, status::StopReason};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadPhase {
    Loading,
    Ready,
    Refreshing,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Indicator {
    Hidden,
    Visible,
}
#[derive(Debug)]
pub(super) struct LivePage {
    pub(super) link: Option<Link>,
    pub snapshot: StateSnapshot,
    pub generation: DayGeneration,
    pub phase: LoadPhase,
    pub failure: Option<LoadDataError>,
    pub(super) request: Option<DayRequest>,
    pub(super) actions: ActionWrites,
    pub(super) indicator: Indicator,
    pub(super) timer: Option<Task<()>>,
    pub(super) load_task: Option<Task<()>>,
    pub(super) resume_task: Option<Task<()>>,
}
impl LivePage {
    pub(super) fn finish_annotation(
        &mut self,
        day: &Day,
        range: crate::request::UtcRange,
        action: crate::link::AwayAction,
        result: Result<(), crate::request::RequestCoreError>,
    ) {
        let succeeded = result.is_ok();
        self.actions.finish(range, action, result);
        if succeeded {
            self.actions.reconcile(day);
        }
    }
    pub(super) fn clear_resume_failure(&mut self) {
        if self
            .actions
            .failure
            .as_ref()
            .is_some_and(|failure| matches!(failure.action, MutationAction::Resume))
        {
            self.actions.failure = None;
        }
    }
    pub(super) fn begin_resume(&mut self) {
        self.resume_task = None;
        self.clear_resume_failure();
    }
    pub(super) fn observe_recording(&mut self) {
        if self.snapshot.recording {
            self.resume_task = None;
            self.clear_resume_failure();
        }
    }
    pub(super) fn change_date(&mut self) {
        self.actions.failure = None;
        self.load_task = None;
        self.resume_task = None;
    }
    pub(super) fn finish_resume(&mut self, result: Result<(), crate::request::RequestCoreError>) {
        match result {
            Ok(()) => self.clear_resume_failure(),
            Err(_) if self.snapshot.recording => self.clear_resume_failure(),
            Err(source) => {
                self.actions.failure = Some(ActionFailure {
                    action: MutationAction::Resume,
                    error: source.into(),
                })
            }
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WritePhase {
    Writing,
    Submitted,
}
#[derive(Debug)]
pub(super) struct SpanWrite {
    pub(super) range: crate::request::UtcRange,
    pub(super) phase: WritePhase,
}
#[derive(Debug, Clone, Copy)]
pub(super) enum MutationAction {
    Away(crate::link::AwayAction),
    Resume,
}
impl MutationAction {
    pub(super) fn message(self, formatter: Formatter) -> String {
        match self {
            Self::Resume => formatter.text(Msg::ResumeFailed),
            Self::Away(action) => formatter.text_with(
                Msg::AwayFailed,
                &[crate::format::Arg::Name.with(&formatter.text(match action {
                    crate::link::AwayAction::Rest => Msg::PendingRest,
                    crate::link::AwayAction::Meeting => Msg::PendingMeeting,
                    crate::link::AwayAction::Reading => Msg::PendingReading,
                    crate::link::AwayAction::Ignore => Msg::PendingDismiss,
                }))],
            ),
        }
    }
}
#[derive(Debug)]
pub(super) struct ActionFailure {
    pub(super) action: MutationAction,
    pub(super) error: LoadDataError,
}
#[derive(Debug, Default)]
pub(super) struct ActionWrites {
    pub(super) spans: Vec<SpanWrite>,
    pub(super) failure: Option<ActionFailure>,
}
impl ActionWrites {
    pub(super) fn contains(&self, range: crate::request::UtcRange) -> bool {
        self.spans.iter().any(|write| write.range == range)
    }
    pub(super) fn begin(
        &mut self,
        range: crate::request::UtcRange,
    ) -> Result<(), crate::request::RequestCoreError> {
        if self.contains(range) {
            return Err(crate::request::RequestCoreError::Busy);
        }
        self.spans.push(SpanWrite {
            range,
            phase: WritePhase::Writing,
        });
        self.failure = None;
        Ok(())
    }
    pub(super) fn finish(
        &mut self,
        range: crate::request::UtcRange,
        action: crate::link::AwayAction,
        result: Result<(), crate::request::RequestCoreError>,
    ) {
        match result {
            Ok(()) => {
                if let Some(write) = self.spans.iter_mut().find(|write| write.range == range) {
                    write.phase = WritePhase::Submitted;
                }
            }
            Err(source) => {
                self.spans.retain(|write| write.range != range);
                self.failure = Some(ActionFailure {
                    action: MutationAction::Away(action),
                    error: source.into(),
                });
            }
        }
    }
    pub(super) fn reconcile(&mut self, day: &Day) {
        self.spans.retain(|write| {
            write.phase == WritePhase::Writing
                || day
                    .pending_ranges()
                    .iter()
                    .any(|pending| day.utc_range(pending.span) == Some(write.range))
        });
    }
}
/// Maps a core [`StopReason`] to its localized status message key.
pub(super) const fn stop_reason_msg(reason: StopReason) -> Msg {
    match reason {
        StopReason::Starting => Msg::StopStarting,
        StopReason::PersistenceFailed => Msg::StopPersistence,
        StopReason::SessionUnavailable => Msg::StopSession,
        StopReason::CaptureGap => Msg::StopGap,
        StopReason::Locked => Msg::StopLocked,
        StopReason::Disconnected => Msg::StopDisconnected,
        StopReason::Suspended => Msg::StopSuspended,
        StopReason::Paused => Msg::StopPaused,
        StopReason::NoForeground => Msg::StopForeground,
        StopReason::Ended => Msg::StopEnded,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_loaded_day_can_be_presented_without_an_ipc_connection() {
        let mut page = page();
        page.link = None;
        page.phase = LoadPhase::Refreshing;
        page.indicator = Indicator::Visible;
        page.failure = Some(LoadDataError::InvalidData);
        assert!(page.link.is_none());
        assert_eq!(page.phase, LoadPhase::Refreshing);
        assert!(matches!(page.failure, Some(LoadDataError::InvalidData)));
        page.change_date();
        assert!(page.load_task.is_none());
        assert!(page.resume_task.is_none());
    }

    use super::*;
    use crate::link::AwayAction;
    use crate::request::{RequestCoreError, UtcRange};

    pub(super) fn page() -> LivePage {
        LivePage {
            link: Some(Link::closed_for_test()),
            snapshot: StateSnapshot {
                logical_date: "1970-01-01".parse().expect("date"),
                foreground: None,
                recording: false,
                stop_reason: Some(StopReason::Paused),
                timed_policies: Default::default(),
                browser_streams: Vec::new(),
                ui_resident: quartz_schema::settings::ResidentEnabled::Disabled,
                ui_language: quartz_schema::state::UiLanguage::English,
                locale: None,
            },
            generation: DayGeneration::default(),
            phase: LoadPhase::Ready,
            failure: None,
            request: None,
            actions: ActionWrites::default(),
            indicator: Indicator::Hidden,
            timer: None,
            load_task: None,
            resume_task: None,
        }
    }
    #[test]
    pub(super) fn resume_error_is_cleared_by_retry_success_and_recording_recovery() {
        let mut page = page();
        page.finish_resume(Err(RequestCoreError::Timeout));
        assert!(page.actions.failure.is_some());
        page.begin_resume();
        assert!(
            page.actions.failure.is_none(),
            "retry clears the previous Resume notice"
        );
        page.finish_resume(Err(RequestCoreError::Timeout));
        page.finish_resume(Ok(()));
        assert!(
            page.actions.failure.is_none(),
            "successful Resume clears the notice"
        );
        page.finish_resume(Err(RequestCoreError::Timeout));
        page.snapshot.recording = true;
        page.observe_recording();
        assert!(
            page.actions.failure.is_none(),
            "tray recovery clears Resume errors"
        );
    }
    #[test]
    pub(super) fn date_change_clears_action_errors_and_late_success_reconciles_pending_spans() {
        let mut page = page();
        let range = UtcRange {
            start: 0,
            end: 900_000,
        };
        page.actions.begin(range).expect("submit");
        page.actions
            .finish(range, AwayAction::Rest, Err(RequestCoreError::Timeout));
        page.change_date();
        assert!(
            page.actions.failure.is_none(),
            "navigation and midnight follow clear notices"
        );
        page.actions.begin(range).expect("submit again");
        let updated_day = Day::empty(page.snapshot.logical_date);
        page.actions.reconcile(&updated_day);
        assert!(
            page.actions.contains(range),
            "the write is still in flight during day_loaded"
        );
        page.finish_annotation(&updated_day, range, AwayAction::Rest, Ok(()));
        assert!(
            !page.actions.contains(range),
            "late success observes the already refreshed day"
        );
    }

    #[test]
    pub(super) fn away_submissions_guard_each_span_until_success_is_reflected_and_allow_failed_retries()
     {
        let first = UtcRange {
            start: 0,
            end: 900_000,
        };
        let second = UtcRange {
            start: 900_000,
            end: 1_800_000,
        };
        let mut writes = ActionWrites::default();
        writes.begin(first).expect("first write");
        assert!(matches!(writes.begin(first), Err(RequestCoreError::Busy)));
        writes
            .begin(second)
            .expect("another span remains independent");
        writes.finish(first, AwayAction::Rest, Ok(()));
        assert!(
            writes.begin(first).is_err(),
            "success still waits for refreshed data"
        );
        writes.finish(second, AwayAction::Meeting, Err(RequestCoreError::Timeout));
        assert!(!writes.contains(second));
        let failure = writes.failure.as_ref().expect("action failure");
        assert!(matches!(
            failure.action,
            MutationAction::Away(AwayAction::Meeting)
        ));
        assert_eq!(failure.error.code().as_str(), "timeout");
        writes.begin(second).expect("retry failed action");
        writes.reconcile(&Day::empty("1970-01-01".parse().expect("date")));
        assert!(!writes.contains(first));
        assert!(
            writes.contains(second),
            "a refresh cannot release a write still in flight"
        );
    }

    #[test]
    pub(super) fn annotation_failure_preserves_ready_day_content_and_uses_its_own_notice() {
        let snapshot = StateSnapshot {
            logical_date: "1970-01-01".parse().expect("date"),
            foreground: None,
            recording: true,
            stop_reason: None,
            timed_policies: Default::default(),
            browser_streams: Vec::new(),
            ui_resident: quartz_schema::settings::ResidentEnabled::Disabled,
            ui_language: quartz_schema::state::UiLanguage::English,
            locale: None,
        };
        let mut live = LivePage {
            link: Some(Link::closed_for_test()),
            snapshot,
            generation: DayGeneration::default(),
            phase: LoadPhase::Ready,
            failure: None,
            request: None,
            actions: ActionWrites::default(),
            indicator: Indicator::Hidden,
            timer: None,
            load_task: None,
            resume_task: None,
        };
        let range = UtcRange {
            start: 0,
            end: 900_000,
        };
        live.actions.begin(range).expect("submit");
        live.finish_annotation(
            &Day::empty(live.snapshot.logical_date),
            range,
            AwayAction::Rest,
            Err(RequestCoreError::Timeout),
        );
        assert_eq!(live.phase, LoadPhase::Ready);
        assert!(
            live.failure.is_none(),
            "day-load notice must not replace the loaded content"
        );
        assert!(live.actions.failure.is_some());
        assert!(
            !live.actions.contains(range),
            "failed actions can be retried"
        );
    }

    #[test]
    pub(super) fn mutation_failures_name_the_action_instead_of_a_day_load_failure() {
        let formatter = Formatter::new(quartz_i18n::Language::English);
        assert_eq!(
            MutationAction::Resume.message(formatter),
            "Couldn’t resume recording. Try again."
        );
        assert!(
            MutationAction::Away(AwayAction::Rest)
                .message(formatter)
                .contains("Break")
        );
        let mut writes = ActionWrites::default();
        let range = UtcRange {
            start: 0,
            end: 900_000,
        };
        writes.begin(range).expect("write");
        writes.finish(range, AwayAction::Rest, Err(RequestCoreError::Timeout));
        assert!(writes.failure.is_some());
    }
}
