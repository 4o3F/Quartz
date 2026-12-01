use super::activation::{Action, Activation};
use crate::store::selfreg::notice::Observation;
use quartz_i18n::{Language, MessageArgument, MessageKey};

fn escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&apos;"),
            c if matches!(c, '\t' | '\n' | '\r') || c >= '\u{20}' => output.push(c),
            _ => {}
        }
    }
    output
}

#[derive(Debug)]
pub(super) struct Content<'a> {
    pub chain: &'a str,
    pub task_started: Option<i64>,
    pub occurred: i64,
    pub observation: Option<&'a Observation>,
}

fn duration(seconds: u64, language: Language) -> String {
    MessageKey::new(if seconds < 60 {
        "toast.duration_seconds"
    } else {
        "toast.duration_minutes_seconds"
    })
    .format(
        language,
        &[
            MessageArgument::new("minutes", &(seconds / 60).to_string()),
            MessageArgument::new("seconds", &(seconds % 60).to_string()),
        ],
    )
}
impl Content<'_> {
    fn minute(&self, at: i64) -> Option<u64> {
        self.task_started
            .and_then(|started| at.checked_sub(started))
            .and_then(|elapsed| u64::try_from(elapsed).ok())
            .map(|elapsed| elapsed / 60_000 + 1)
    }
    fn summary(&self, language: Language) -> String {
        match self.observation {
            Some(Observation::Domain {
                host,
                start_utc_ms,
                end_utc_ms,
            }) if self.task_started.is_some() => {
                let start = (*start_utc_ms).max(self.task_started.unwrap_or(*start_utc_ms));
                let seconds = u64::try_from(end_utc_ms.saturating_sub(start)).unwrap_or(0) / 1000;
                MessageKey::new("toast.selfreg.violation.domain").format(
                    language,
                    &[
                        MessageArgument::new(
                            "minute",
                            &self.minute(start).unwrap_or(1).to_string(),
                        ),
                        MessageArgument::new("domain", host),
                        MessageArgument::new("duration", &duration(seconds, language)),
                    ],
                )
            }
            Some(Observation::External { name, interrupted }) => {
                let minute = self.minute(self.occurred);
                MessageKey::new(if *interrupted && minute.is_some() {
                    "toast.selfreg.violation.external_interrupted"
                } else {
                    "toast.selfreg.violation.external"
                })
                .format(
                    language,
                    &[
                        MessageArgument::new("source", name),
                        MessageArgument::new("minute", &minute.unwrap_or(1).to_string()),
                    ],
                )
            }
            _ => match self
                .task_started
                .and_then(|started| self.occurred.checked_sub(started))
                .and_then(|elapsed| u64::try_from(elapsed).ok())
            {
                Some(elapsed) => MessageKey::new("toast.selfreg.violation.duration").format(
                    language,
                    &[MessageArgument::new(
                        "duration",
                        &duration(elapsed / 1000, language),
                    )],
                ),
                None => MessageKey::new("toast.selfreg.violation.summary")
                    .in_language(language)
                    .into_owned(),
            },
        }
    }
}

pub(super) fn violation(target: &Activation, content: &Content<'_>, language: Language) -> String {
    let text = |key| escape(&MessageKey::new(key).in_language(language));
    let mut open = target.clone();
    open.action = Action::OpenReview;
    let mut allow = target.clone();
    allow.action = Action::OpenAllow;
    let mut fail = target.clone();
    fail.action = Action::JudgeFail;
    let title = MessageKey::new("toast.selfreg.violation.title")
        .format(language, &[MessageArgument::new("chain", content.chain)]);
    let attribution = if matches!(content.observation, Some(Observation::External { .. })) {
        format!(
            "<text placement=\"attribution\">{}</text>",
            text("toast.selfreg.external_source")
        )
    } else {
        String::new()
    };
    format!(
        "<toast launch=\"{}\" scenario=\"default\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>{attribution}</binding></visual><actions><action content=\"{}\" activationType=\"background\" arguments=\"{}\"/><action content=\"{}\" activationType=\"foreground\" arguments=\"{}\"/></actions></toast>",
        escape(&open.arguments()),
        escape(&title),
        escape(&content.summary(language)),
        text("selfreg.adjudicate.btn_fail"),
        escape(&fail.arguments()),
        text("selfreg.adjudicate.btn_allow_preview"),
        escape(&allow.arguments()),
    )
}

pub(super) fn reset(
    notice: &crate::core::app::selfreg::toast::ResetNotice,
    language: Language,
) -> String {
    let title = MessageKey::new("toast.selfreg.reset.title")
        .format(language, &[MessageArgument::new("chain", &notice.name)]);
    let body = MessageKey::new("toast.selfreg.reset.body").format(
        language,
        &[MessageArgument::new(
            "generation",
            &notice.generation.to_string(),
        )],
    );
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual><audio silent=\"true\"/></toast>",
        escape(&title),
        escape(&body)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_escapes_text_and_preserves_activation_arguments() {
        assert_eq!(escape("<&>\"'\u{1}"), "&lt;&amp;&gt;&quot;&apos;");
        let target = Activation {
            action: Action::OpenReview,
            event: "10000000-0000-0000-0000-000000000001"
                .parse()
                .expect("event"),
            chain: "20000000-0000-0000-0000-000000000001"
                .parse()
                .expect("chain"),
            generation: 2,
            version: 7,
        };
        for language in [Language::English, Language::SimplifiedChinese] {
            let xml = violation(
                &target,
                &Content {
                    chain: "Focus",
                    task_started: Some(0),
                    occurred: 15_000,
                    observation: None,
                },
                language,
            );
            assert!(xml.contains("&amp;vid=10000000-0000-0000-0000-000000000001"));
            assert!(xml.contains("&amp;cid=20000000-0000-0000-0000-000000000001"));
            assert!(xml.contains("&amp;gen=2&amp;ver=7"));
            assert!(xml.contains(&format!("&amp;req={}", target.request_uuid())));
            assert!(xml.contains("activationType=\"background\""));
            assert!(xml.contains("activationType=\"foreground\""));
            assert!(xml.starts_with("<toast launch=\"action=open_adjudicate&amp;"));
            assert!(xml.contains("arguments=\"action=open_allow&amp;"));
            assert!(xml.contains("15"));
            assert!(!xml.contains("toast.selfreg") && !xml.contains("selfreg.adjudicate"));
            assert!(!xml.contains("title=") && !xml.contains("evidence") && !xml.contains("goal"));
        }
    }
    #[test]
    fn reset_notice_uses_design_copy_escapes_names_and_is_silent() {
        let notice = crate::core::app::selfreg::toast::ResetNotice {
            object: "20000000-0000-0000-0000-000000000001"
                .parse()
                .expect("object"),
            name: "深度工作".into(),
            generation: 4,
        };
        let xml = reset(&notice, Language::SimplifiedChinese);
        assert!(xml.contains("<text>深度工作 已清零</text>"));
        assert!(xml.contains("<text>下次从 #1 开始，第 4 代。</text>"));
        assert!(xml.contains("<audio silent=\"true\"/>"));
        assert!(!xml.contains("<actions>"));
        let english = reset(&notice, Language::English);
        assert!(english.contains("Next task starts at #1, generation 4."));
        let escaped = reset(
            &crate::core::app::selfreg::toast::ResetNotice {
                name: "<&>".into(),
                ..notice
            },
            Language::English,
        );
        assert!(escaped.contains("&lt;&amp;&gt; reset"));
    }
    #[test]
    fn notification_copy_describes_domain_duration_and_external_interruption() {
        let domain = Observation::Domain {
            host: "bilibili.com".into(),
            start_utc_ms: 30 * 60_000,
            end_utc_ms: 30 * 60_000 + 135_000,
        };
        let content = Content {
            chain: "深度工作",
            task_started: Some(0),
            occurred: 32 * 60_000 + 15_000,
            observation: Some(&domain),
        };
        assert_eq!(
            content.summary(Language::SimplifiedChinese),
            "第 31 分钟起打开了 bilibili.com，已持续 2 分 15 秒。"
        );
        assert_eq!(
            content.summary(Language::English),
            "Opened bilibili.com at minute 31; active for 2 min 15 sec."
        );
        let external = Observation::External {
            name: "手机 · 跑步检测".into(),
            interrupted: true,
        };
        let content = Content {
            chain: "晨跑",
            task_started: Some(0),
            occurred: 11 * 60_000,
            observation: Some(&external),
        };
        assert_eq!(
            content.summary(Language::SimplifiedChinese),
            "“手机 · 跑步检测”报告：任务在第 12 分钟中断。"
        );
    }
}
