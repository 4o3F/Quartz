use super::activation::{Action, Activation};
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

pub(super) fn violation(
    target: &Activation,
    duration_seconds: Option<u64>,
    language: Language,
) -> String {
    let text = |key| escape(&MessageKey::new(key).in_language(language));
    let mut open = target.clone();
    open.action = Action::OpenReview;
    let mut fail = target.clone();
    fail.action = Action::JudgeFail;
    let summary = match duration_seconds {
        Some(seconds) => MessageKey::new("toast.selfreg.violation.duration").format(
            language,
            &[MessageArgument::new("seconds", &seconds.to_string())],
        ),
        None => MessageKey::new("toast.selfreg.violation.summary")
            .in_language(language)
            .into_owned(),
    };
    format!(
        "<toast launch=\"{}\" scenario=\"default\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual><actions><action content=\"{}\" activationType=\"background\" arguments=\"{}\"/><action content=\"{}\" activationType=\"foreground\" arguments=\"{}\"/></actions></toast>",
        escape(&open.arguments()),
        text("toast.selfreg.violation.title"),
        escape(&summary),
        text("selfreg.adjudicate.btn_fail"),
        escape(&fail.arguments()),
        text("selfreg.adjudicate.btn_allow_preview"),
        escape(&open.arguments()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_escapes_text_and_arguments_and_contains_no_fact_content() {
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
            let xml = violation(&target, Some(15), language);
            assert!(xml.contains("&amp;vid=10000000-0000-0000-0000-000000000001"));
            assert!(xml.contains("&amp;cid=20000000-0000-0000-0000-000000000001"));
            assert!(xml.contains("&amp;gen=2&amp;ver=7"));
            assert!(xml.contains(&format!("&amp;req={}", target.request_uuid())));
            assert!(xml.contains("activationType=\"background\""));
            assert!(xml.contains("activationType=\"foreground\""));
            assert!(xml.contains("15"));
            assert!(!xml.contains("toast.selfreg") && !xml.contains("selfreg.adjudicate"));
            assert!(!xml.contains("title=") && !xml.contains("evidence") && !xml.contains("goal"));
        }
    }
}
