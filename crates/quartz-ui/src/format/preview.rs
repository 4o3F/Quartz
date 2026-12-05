//! Typed messages used only by fixed preview fixtures.
use super::message::Arg;
use quartz_i18n::MessageKey;
macro_rules! messages {
    ($($variant:ident => $key:literal $([$($arg:ident),+])?,)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub(crate) enum Msg { $($variant,)+ }
        impl Msg {
            pub(crate) const fn key(self) -> MessageKey<'static> {
                MessageKey::new(match self { $(Self::$variant => $key,)+ })
            }
            pub(crate) const fn args(self) -> &'static [Arg] {
                match self { $(Self::$variant => &[$($(Arg::$arg),+)?],)+ }
            }
            #[cfg(test)]
            const ALL: &[Self] = &[$(Self::$variant,)+];
        }
    };
}
messages! {
    RankingMixed => "today.ranking.mixed",
    DetailsSegmentCount => "details.segment_count" [Count],
    DetailsMergedHint => "details.merged_hint",
    DetailsWhyCategory => "details.why_category" [Name],
    DetailsRulePriority => "details.rule_priority" [Rule, Priority],
    DetailsEffective => "details.effective",
    DetailsRuleSet => "details.rule_set" [Name],
    DetailsActual => "details.actual" [Value],
    DetailsNoShadowed => "details.no_shadowed",

    PolicyEvidence => "selfreg.policy.evidence" [Duration],
    FocusMonitorActivity => "selfreg.focus.monitor_activity",
    FocusReportedActivity => "selfreg.focus.reported_activity",
    SettingsAutostartFailed => "settings.general.autostart.failed",

    SamplePolicyBedtime => "preview.sample.policy_bedtime",
    SamplePolicyShower => "preview.sample.policy_shower",
    SamplePolicyWorkVideoRestriction => "preview.sample.policy_work_video_restriction",
    SamplePolicyDailyReading => "preview.sample.policy_daily_reading",
    SamplePolicyBedtimeDescription => "preview.sample.policy_bedtime_description",
    SamplePolicyWorkVideoRestrictionDescription => "preview.sample.policy_work_video_restriction_description",
    SamplePolicyGroupEveningRoutine => "preview.sample.policy_group_evening_routine",
    SamplePolicyGroupBedtime => "preview.sample.policy_group_bedtime",
    SamplePolicyGroupShower => "preview.sample.policy_group_shower",
    SamplePolicyGroupPhoneRestriction => "preview.sample.policy_group_phone_restriction",
    SampleAdjudicateBriefBody => "preview.sample.adjudicate_brief_body",
    SampleFocusReviewNode => "preview.sample.focus_review_node",
    SampleFocusReviewRuling => "preview.sample.focus_review_ruling",
    SampleFocusReviewProtocol => "preview.sample.focus_review_protocol",
    SampleFocusReviewTimer => "preview.sample.focus_review_timer",
    SampleFocusReviewUser => "preview.sample.focus_review_user",
    SampleFocusReviewSettled => "preview.sample.focus_review_settled",
    SampleAdjudicateActivityList => "preview.sample.adjudicate_activity_list",
    SampleAdjudicateOtherApplications => "preview.sample.adjudicate_other_applications",
    SampleFocusDeepWorkRitual => "preview.sample.focus_deep_work_ritual",
    SampleFocusRunningRitual => "preview.sample.focus_running_ritual",
    SampleFocusVocabulary => "preview.sample.focus_vocabulary",
    SampleFocusVocabularyRitual => "preview.sample.focus_vocabulary_ritual",
    SampleFocusDocumentationPrecedent => "preview.sample.focus_documentation_precedent",
    SampleFocusAdvisorPrecedent => "preview.sample.focus_advisor_precedent",
    SampleFocusTimelineGoal => "preview.sample.focus_timeline_goal",
    SampleAdjudicateReviewGoal => "preview.sample.adjudicate_review_goal",
    SampleFocusAssaultTask => "preview.sample.focus_assault_task",
    SampleAdjudicateTalkPrecedent => "preview.sample.adjudicate_talk_precedent",
    PreviewAnnotationLunch => "preview.annotation.lunch",
    PreviewAnnotationDiscussion => "preview.annotation.discussion",
    PreviewAnnotationTalk => "preview.annotation.talk",
    PreviewAnnotationReboot => "preview.annotation.reboot",
    PreviewCategoryBrowsing => "preview.category.browsing",
    PreviewAnnotationReading => "preview.annotation.reading",
    SampleFocusRunning => "preview.sample.focus_running",
    SampleFocusPhoneSource => "preview.sample.focus_phone_source",
}
impl From<Msg> for super::Msg {
    fn from(message: Msg) -> Self {
        Self::Fixture(message)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use quartz_i18n::LanguageExt as _;
    #[test]
    fn fixture_and_production_message_keys_are_unique() {
        let normal = super::super::Msg::ALL;
        let keys = normal
            .iter()
            .map(|msg| msg.key())
            .chain(Msg::ALL.iter().map(|msg| msg.key()))
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(keys.len(), normal.len() + Msg::ALL.len());
    }
    #[test]
    fn fixture_keys_exist_in_each_interface_catalog() {
        for message in Msg::ALL {
            for language in [
                quartz_i18n::Language::English,
                quartz_i18n::Language::SimplifiedChinese,
            ] {
                assert!(
                    language.has_message(message.key()),
                    "missing fixture translation: {message:?}"
                );
            }
        }
    }
}
