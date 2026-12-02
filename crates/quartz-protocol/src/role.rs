//! Role authorization from the operation-prefix table in 04 §5.

use serde::{Deserialize, Serialize};
use snafu::Snafu;

use crate::{Op, OpFamily};

/// Connection role declared by a validated hello handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Interactive UI and its privileged management operations.
    Ui,
    /// Command-line reads and explicitly permitted focus actions.
    Cli,
    /// Native Messaging host forwarding browser extension state.
    Browser,
    External,
}

impl Role {
    /// Checks the role's request permission without performing I/O.
    ///
    /// Unknown operations must be answered with `unknown_op` before authorization.
    ///
    /// # Errors
    /// Returns the role and operation when access is not granted by 04 §5.
    pub fn authorize(self, op: Op) -> Result<(), AuthorizeOpError> {
        let allowed = match self {
            Self::Ui => match op.family() {
                OpFamily::Unknown | OpFamily::Browser => false,
                OpFamily::App
                | OpFamily::Hello
                | OpFamily::Subscribe
                | OpFamily::Core
                | OpFamily::Ui
                | OpFamily::Query
                | OpFamily::RuleSets
                | OpFamily::Rules
                | OpFamily::RulesText
                | OpFamily::Categories
                | OpFamily::Annotations
                | OpFamily::Settings
                | OpFamily::Tracking
                | OpFamily::PrivacyMode
                | OpFamily::Data
                | OpFamily::BrowserHosts
                | OpFamily::Focus
                | OpFamily::Policy
                | OpFamily::Signal
                | OpFamily::SignalSources => true,
            },
            Self::Cli => match op.family() {
                OpFamily::Hello | OpFamily::Query | OpFamily::Core | OpFamily::Settings => true,
                OpFamily::Ui
                | OpFamily::RuleSets
                | OpFamily::Rules
                | OpFamily::RulesText
                | OpFamily::Focus
                | OpFamily::Policy => op.cli_individual_permission(),
                OpFamily::App
                | OpFamily::Subscribe
                | OpFamily::Categories
                | OpFamily::Annotations
                | OpFamily::Tracking
                | OpFamily::PrivacyMode
                | OpFamily::Data
                | OpFamily::Browser
                | OpFamily::BrowserHosts
                | OpFamily::Signal
                | OpFamily::SignalSources
                | OpFamily::Unknown => false,
            },
            Self::Browser => matches!(op.family(), OpFamily::Hello | OpFamily::Browser),
            Self::External => matches!(op.family(), OpFamily::Hello | OpFamily::Signal),
        };
        if allowed {
            Ok(())
        } else {
            Err(AuthorizeOpError { role: self, op })
        }
    }
}

impl Op {
    fn cli_individual_permission(self) -> bool {
        match self {
            Self::FocusChains
            | Self::FocusGet
            | Self::FocusHistory
            | Self::FocusReserve
            | Self::FocusImmediate
            | Self::FocusStart
            | Self::FocusReport
            | Self::FocusJudgeFail
            | Self::PolicyLibrary
            | Self::PolicyTree
            | Self::PolicyHistory
            | Self::PolicyReview
            | Self::PolicyEvaluate
            | Self::UiOpen
            | Self::RuleSetsGet
            | Self::RuleSetsTree
            | Self::RulesTextValidate
            | Self::RulesTextExport => true,
            Self::AppIcon
            | Self::Hello
            | Self::Subscribe
            | Self::Unsubscribe
            | Self::CoreStatus
            | Self::UiHidden
            | Self::UiFirstFrame
            | Self::QueryFacts
            | Self::QueryDay
            | Self::QueryTimeline
            | Self::QueryRange
            | Self::QuerySegmentDetail
            | Self::QueryEntityDetail
            | Self::QueryUnclassified
            | Self::QueryAnnotations
            | Self::QueryPendingAway
            | Self::RuleSetsSetEnabled
            | Self::RuleSetsDelete
            | Self::RuleSetsEdit
            | Self::RulesPreview
            | Self::RulesTextImport
            | Self::CategoriesList
            | Self::CategoriesCreate
            | Self::CategoriesUpdate
            | Self::CategoriesArchive
            | Self::CategoriesReorder
            | Self::AnnotationsCreate
            | Self::AnnotationsUpdate
            | Self::AnnotationsDelete
            | Self::SettingsGet
            | Self::SettingsSet
            | Self::TrackingPause
            | Self::TrackingResume
            | Self::TrackingKeepAlive
            | Self::PrivacyModeSet
            | Self::DataInfo
            | Self::DataBackup
            | Self::DataCompact
            | Self::DataDeleteSubject
            | Self::DataDeleteRange
            | Self::BrowserState
            | Self::BrowserHostsStatus
            | Self::FocusSaveChain
            | Self::FocusCreate
            | Self::FocusUpdate
            | Self::FocusArchive
            | Self::FocusAbandon
            | Self::FocusComplete
            | Self::FocusPreviewAllow
            | Self::FocusJudgeAllow
            | Self::PolicyCreate
            | Self::PolicyUpdate
            | Self::PolicyArchive
            | Self::PolicyGroupCreate
            | Self::PolicyGroupRelightMember
            | Self::PolicyStrengthen
            | Self::PolicyFreeze
            | Self::PolicyUnfreeze
            | Self::PolicyLight
            | Self::PolicyPreviewExtinguish
            | Self::PolicyExtinguish
            | Self::PolicySettle
            | Self::SignalSourcesList
            | Self::SignalSourcesCreate
            | Self::SignalSourcesUpdate
            | Self::SignalSourcesRotate
            | Self::SignalSourcesDelete
            | Self::SignalStart
            | Self::SignalReserve
            | Self::SignalImmediate
            | Self::SignalReport
            | Self::SignalPolicyEvidence
            | Self::SignalHeartbeat
            | Self::Unknown => false,
        }
    }
}

/// A request is outside the declared role's permitted operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("role {role:?} cannot request {op:?}"))]
pub struct AuthorizeOpError {
    /// Role that attempted the operation.
    pub role: Role,
    /// Denied operation.
    pub op: Op,
}

#[cfg(test)]
mod tests {
    use super::*;
    use strum::VariantArray;

    #[test]
    fn every_role_and_operation_matches_the_independent_permission_table() {
        // Written as wire-name lists, independently of the production family helper.
        let ui = "app.icon hello subscribe unsubscribe core.status ui.open ui.first_frame ui.hidden query.facts query.day query.timeline query.range query.segment_detail query.entity_detail query.unclassified query.pending_away query.annotations rule_sets.tree rule_sets.get rule_sets.set_enabled rule_sets.delete rule_sets.edit rules.preview rules_text.validate rules_text.import rules_text.export categories.list categories.create categories.update categories.archive categories.reorder annotations.create annotations.update annotations.delete settings.get settings.set tracking.pause tracking.resume tracking.keep_alive privacy_mode.set data.info data.backup data.compact data.delete_range data.delete_subject browser_hosts.status focus.chains focus.get focus.history focus.create focus.save_chain focus.update focus.archive focus.start focus.reserve focus.immediate focus.complete focus.abandon focus.report focus.judge_fail focus.preview_allow focus.judge_allow policy.library policy.tree policy.history policy.review policy.create policy.update policy.archive policy.light policy.preview_extinguish policy.extinguish policy.evaluate policy.settle policy.group_create policy.group_relight_member policy.strengthen policy.freeze policy.unfreeze signal.sources.list signal.sources.create signal.sources.update signal.sources.rotate signal.sources.delete signal.start signal.reserve signal.immediate signal.report signal.policy_evidence signal.heartbeat";
        let cli = "hello settings.get settings.set ui.open query.facts query.day query.timeline query.range query.segment_detail query.entity_detail query.unclassified query.pending_away query.annotations core.status rules_text.validate rules_text.export rule_sets.tree rule_sets.get focus.chains focus.get focus.history focus.reserve focus.immediate focus.start focus.report focus.judge_fail policy.library policy.tree policy.history policy.review policy.evaluate";
        let browser = "hello browser.state";
        let external = "hello signal.start signal.reserve signal.immediate signal.report signal.policy_evidence signal.heartbeat";
        for role in [Role::Ui, Role::Cli, Role::Browser, Role::External] {
            let expected = match role {
                Role::Ui => ui,
                Role::Cli => cli,
                Role::Browser => browser,
                Role::External => external,
            };
            let expected: std::collections::BTreeSet<_> = expected.split_whitespace().collect();
            let mut actual = std::collections::BTreeSet::new();
            for &op in Op::VARIANTS.iter().filter(|op| **op != Op::Unknown) {
                let name = serde_json::to_value(op).expect("known op");
                let name = name.as_str().expect("op wire string").to_owned();
                assert_eq!(
                    role.authorize(op).is_ok(),
                    expected.contains(name.as_str()),
                    "{role:?} {name}"
                );
                if role.authorize(op).is_ok() {
                    actual.insert(name.clone());
                }
                assert_eq!(
                    serde_json::from_value::<Op>(serde_json::json!(name)).expect("parse op"),
                    op
                );
                assert_eq!(
                    serde_json::to_value(op).expect("serialize op"),
                    serde_json::json!(name)
                );
            }
            assert_eq!(
                actual
                    .iter()
                    .map(String::as_str)
                    .collect::<std::collections::BTreeSet<_>>(),
                expected,
                "no missing request operation for {role:?}"
            );
            assert!(role.authorize(Op::Unknown).is_err());
        }
    }
}

impl Role {
    pub fn authorize_topic(self, topic: &crate::topic::Topic) -> Result<(), AuthorizeTopicError> {
        if self == Self::Ui {
            Ok(())
        } else {
            Err(AuthorizeTopicError {
                role: self,
                topic: topic.clone(),
            })
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(display("role {role:?} cannot subscribe to {topic}"))]
pub struct AuthorizeTopicError {
    pub role: Role,
    pub topic: crate::topic::Topic,
}
