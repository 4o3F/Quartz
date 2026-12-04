//! Self-regulation event display text.

use super::{Arg, Formatter, Msg};
use quartz_i18n::duration::{DurationFormatter, seconds_text};
use std::time::Duration;

/// Localized incident descriptions from self-regulation facts.
pub(crate) trait SelfregFormat {
    /// Returns the incident sentence when all its facts are available.
    fn focus_event_summary(
        &self,
        name: &str,
        summary: &quartz_schema::selfreg::FocusEventSummary,
    ) -> Option<String>;
}

impl SelfregFormat for Formatter {
    fn focus_event_summary(
        &self,
        name: &str,
        summary: &quartz_schema::selfreg::FocusEventSummary,
    ) -> Option<String> {
        use quartz_schema::selfreg::FocusEventTrigger;
        let minute = summary.task_elapsed_minute?;
        let observed = summary.observed_ms?;
        let grace = summary.grace_ms?;
        if observed <= grace {
            return None;
        }
        let (message, value) = match summary.trigger.as_ref()? {
            FocusEventTrigger::Domain { host } => (Msg::FocusEventDomain, host),
            FocusEventTrigger::Application { name } => (Msg::FocusEventApplication, name),
            FocusEventTrigger::Title { title } => (Msg::FocusEventTitle, title),
            FocusEventTrigger::External { name } => (Msg::FocusEventExternal, name),
        };
        if value.is_empty() {
            return None;
        }
        let duration =
            DurationFormatter::new(self.language()).event(Duration::from_millis(observed));
        Some(self.text_with(
            message,
            &[
                Arg::Name.with(name),
                Arg::Minutes.with(&minute.to_string()),
                Arg::Value.with(value),
                Arg::Duration.with(&duration),
                Arg::Count.with(&seconds_text(Duration::from_millis(grace))),
            ],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_i18n::Language;

    const ZH: Formatter = Formatter::new(Language::SimplifiedChinese);
    const EN: Formatter = Formatter::new(Language::English);

    #[test]
    fn live_focus_event_matches_the_design_in_both_languages() {
        let summary = quartz_schema::selfreg::FocusEventSummary {
            task_elapsed_minute: Some(31),
            trigger: Some(quartz_schema::selfreg::FocusEventTrigger::Domain {
                host: "bilibili.com".into(),
            }),
            observed_ms: Some(135_000),
            grace_ms: Some(15_000),
        };
        assert_eq!(
            ZH.focus_event_summary("深度工作", &summary).as_deref(),
            Some(
                "“深度工作”进行到第 31 分钟时，打开了 bilibili.com，持续 2 分 15 秒，超过 15 秒宽限期。"
            )
        );
        assert_eq!(
            EN.focus_event_summary("Deep work", &summary).as_deref(),
            Some(
                "At minute 31 of “Deep work”, bilibili.com was open for 2m 15s — past the 15-second grace period."
            )
        );
        for missing in 0..4 {
            let mut partial = summary.clone();
            match missing {
                0 => partial.task_elapsed_minute = None,
                1 => partial.trigger = None,
                2 => partial.observed_ms = None,
                _ => partial.grace_ms = None,
            }
            assert!(ZH.focus_event_summary("深度工作", &partial).is_none());
            assert!(EN.focus_event_summary("Deep work", &partial).is_none());
        }
        let mut within_grace = summary.clone();
        within_grace.observed_ms = Some(10_000);
        assert!(ZH.focus_event_summary("深度工作", &within_grace).is_none());
        for trigger in [
            quartz_schema::selfreg::FocusEventTrigger::Application {
                name: "Editor".into(),
            },
            quartz_schema::selfreg::FocusEventTrigger::Title {
                title: "Research".into(),
            },
            quartz_schema::selfreg::FocusEventTrigger::External {
                name: "Timer".into(),
            },
        ] {
            let summary = quartz_schema::selfreg::FocusEventSummary {
                trigger: Some(trigger),
                ..summary.clone()
            };
            for formatter in [ZH, EN] {
                let text = formatter
                    .focus_event_summary("Work", &summary)
                    .expect("complete facts");
                assert!(!text.contains("%{"));
            }
        }
    }
}
