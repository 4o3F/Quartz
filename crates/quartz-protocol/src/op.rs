//! Request operations, prefix families, and pushed control operations.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Role;
use quartz_schema::selfreg::SelfregOpenReview;

const SELFREG_REVIEW_KEY: &str = "selfreg_review";

/// Permission families matching operation prefixes in 04 §5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpFamily {
    /// The UI-only `app` operation family.
    App,
    /// The `hello` operation family.
    Hello,
    /// The `subscribe` operation family.
    Subscribe,
    /// The `core` operation family.
    Core,
    /// The `ui` operation family.
    Ui,
    /// The `query` operation family.
    Query,
    /// The `rule_sets` operation family.
    RuleSets,
    /// The `rules` operation family.
    Rules,
    /// The `rules_text` operation family.
    RulesText,
    /// The `categories` operation family.
    Categories,
    /// The `annotations` operation family.
    Annotations,
    /// The `settings` operation family.
    Settings,
    /// The `tracking` operation family.
    Tracking,
    /// The `privacy_mode` operation family.
    PrivacyMode,
    /// The `data` operation family.
    Data,
    /// The `browser` operation family.
    Browser,
    /// The `browser_hosts` operation family.
    BrowserHosts,
    /// The self-regulation page read family.
    Selfreg,
    Focus,
    Policy,
    Signal,
    SignalSources,
    /// An unrecognized operation; no role may authorize it.
    Unknown,
}

/// Client request operations listed in docs/design/04-ipc.md §4–§7.
///
/// Unknown wire names decode to `Unknown`, preserving the enclosing request ID.
/// Core-to-client pushes are represented separately by [`ControlOp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, strum::VariantArray)]
pub enum Op {
    /// The `hello` request.
    Hello,
    /// The `subscribe` request.
    Subscribe,
    /// Removes topics from this connection.
    Unsubscribe,
    /// The `core.status` request.
    CoreStatus,
    /// Opens or activates the UI through the core.
    UiOpen,
    /// The `ui.first_frame` request.
    UiFirstFrame,
    /// UI reports that its last window has closed.
    UiHidden,
    /// Requests an application icon lazily.
    AppIcon,
    /// The `query.facts` request.
    QueryFacts,
    /// The `query.day` request.
    QueryDay,
    /// The `query.timeline` request.
    QueryTimeline,
    /// The `query.range` request.
    QueryRange,
    /// The `query.segment_detail` request.
    QuerySegmentDetail,
    /// The `query.entity_detail` request.
    QueryEntityDetail,
    /// The `query.unclassified` request.
    QueryUnclassified,
    /// The `query.annotations` request.
    QueryAnnotations,
    /// The `query.pending_away` request.
    QueryPendingAway,
    /// The `rule_sets.tree` request.
    RuleSetsTree,
    /// The `rule_sets.get` request.
    RuleSetsGet,
    /// The `rule_sets.set_enabled` request.
    RuleSetsSetEnabled,
    /// The `rule_sets.delete` request.
    RuleSetsDelete,
    /// The `rule_sets.edit` request.
    RuleSetsEdit,
    /// The `rules.preview` request.
    RulesPreview,
    /// The `rules_text.validate` request.
    RulesTextValidate,
    /// The `rules_text.import` request.
    RulesTextImport,
    /// The `rules_text.export` request.
    RulesTextExport,
    /// The `categories.list` request.
    CategoriesList,
    /// The `categories.create` request.
    CategoriesCreate,
    /// The `categories.update` request.
    CategoriesUpdate,
    /// The `categories.archive` request.
    CategoriesArchive,
    /// The `categories.reorder` request.
    CategoriesReorder,
    /// The `annotations.create` request.
    AnnotationsCreate,
    /// The `annotations.update` request.
    AnnotationsUpdate,
    /// The `annotations.delete` request.
    AnnotationsDelete,
    /// The `settings.get` request.
    SettingsGet,
    /// The `settings.set` request.
    SettingsSet,
    /// The `tracking.pause` request.
    TrackingPause,
    /// The `tracking.resume` request.
    TrackingResume,
    /// The `tracking.keep_alive` request.
    TrackingKeepAlive,
    /// The `privacy_mode.set` request.
    PrivacyModeSet,
    /// The `data.info` request.
    DataInfo,
    /// The `data.backup` request.
    DataBackup,
    /// The `data.compact` request.
    DataCompact,
    /// The `data.delete_range` request.
    DataDeleteRange,
    DataDeleteSubject,
    /// The `browser.state` request.
    BrowserState,
    /// The `browser_hosts.status` request.
    BrowserHostsStatus,
    /// Reads page state and first history pages from one committed state.
    SelfregPage,
    FocusChains,
    FocusGet,
    FocusEvidence,
    FocusHistory,
    FocusCreate,
    FocusSaveChain,
    FocusUpdate,
    FocusArchive,
    FocusStart,
    FocusReserve,
    FocusImmediate,
    FocusComplete,
    FocusAbandon,
    FocusReport,
    FocusJudgeFail,
    FocusPreviewAllow,
    FocusJudgeAllow,
    PolicyLibrary,
    PolicyTree,
    PolicyHistory,
    PolicyReview,
    PolicyCreate,
    PolicyUpdate,
    PolicyArchive,
    PolicyLight,
    PolicyGroupCreate,
    PolicyGroupRelightMember,
    PolicyStrengthen,
    PolicyFreeze,
    PolicyUnfreeze,
    PolicyPreviewExtinguish,
    PolicyExtinguish,
    PolicyEvaluate,
    PolicySettle,
    SignalSourcesList,
    SignalSourcesCreate,
    SignalSourcesUpdate,
    SignalSourcesRotate,
    SignalSourcesDelete,
    SignalStart,
    SignalReserve,
    SignalImmediate,
    SignalReport,
    SignalPolicyEvidence,
    SignalHeartbeat,
    /// A future or invalid request name; respond with `unknown_op`.
    Unknown,
}

// Columns: operation, wire name, permission family, additional role grants.
// Unknown has no wire name and cannot be serialized.
#[rustfmt::skip]
const OPERATIONS: [(Op, &str, OpFamily, &[Role]); Op::Unknown as usize + 1] = [
    (Op::Hello, "hello", OpFamily::Hello, &[]),
    (Op::Subscribe, "subscribe", OpFamily::Subscribe, &[]),
    (Op::Unsubscribe, "unsubscribe", OpFamily::Subscribe, &[]),
    (Op::CoreStatus, "core.status", OpFamily::Core, &[]),
    (Op::UiOpen, "ui.open", OpFamily::Ui, &[Role::Cli]),
    (Op::UiFirstFrame, "ui.first_frame", OpFamily::Ui, &[]),
    (Op::UiHidden, "ui.hidden", OpFamily::Ui, &[]),
    (Op::AppIcon, "app.icon", OpFamily::App, &[]),
    (Op::QueryFacts, "query.facts", OpFamily::Query, &[]),
    (Op::QueryDay, "query.day", OpFamily::Query, &[]),
    (Op::QueryTimeline, "query.timeline", OpFamily::Query, &[]),
    (Op::QueryRange, "query.range", OpFamily::Query, &[]),
    (Op::QuerySegmentDetail, "query.segment_detail", OpFamily::Query, &[]),
    (Op::QueryEntityDetail, "query.entity_detail", OpFamily::Query, &[]),
    (Op::QueryUnclassified, "query.unclassified", OpFamily::Query, &[]),
    (Op::QueryAnnotations, "query.annotations", OpFamily::Query, &[]),
    (Op::QueryPendingAway, "query.pending_away", OpFamily::Query, &[]),
    (Op::RuleSetsTree, "rule_sets.tree", OpFamily::RuleSets, &[Role::Cli]),
    (Op::RuleSetsGet, "rule_sets.get", OpFamily::RuleSets, &[Role::Cli]),
    (Op::RuleSetsSetEnabled, "rule_sets.set_enabled", OpFamily::RuleSets, &[]),
    (Op::RuleSetsDelete, "rule_sets.delete", OpFamily::RuleSets, &[]),
    (Op::RuleSetsEdit, "rule_sets.edit", OpFamily::RuleSets, &[]),
    (Op::RulesPreview, "rules.preview", OpFamily::Rules, &[]),
    (Op::RulesTextValidate, "rules_text.validate", OpFamily::RulesText, &[Role::Cli]),
    (Op::RulesTextImport, "rules_text.import", OpFamily::RulesText, &[]),
    (Op::RulesTextExport, "rules_text.export", OpFamily::RulesText, &[Role::Cli]),
    (Op::CategoriesList, "categories.list", OpFamily::Categories, &[]),
    (Op::CategoriesCreate, "categories.create", OpFamily::Categories, &[]),
    (Op::CategoriesUpdate, "categories.update", OpFamily::Categories, &[]),
    (Op::CategoriesArchive, "categories.archive", OpFamily::Categories, &[]),
    (Op::CategoriesReorder, "categories.reorder", OpFamily::Categories, &[]),
    (Op::AnnotationsCreate, "annotations.create", OpFamily::Annotations, &[]),
    (Op::AnnotationsUpdate, "annotations.update", OpFamily::Annotations, &[]),
    (Op::AnnotationsDelete, "annotations.delete", OpFamily::Annotations, &[]),
    (Op::SettingsGet, "settings.get", OpFamily::Settings, &[]),
    (Op::SettingsSet, "settings.set", OpFamily::Settings, &[]),
    (Op::TrackingPause, "tracking.pause", OpFamily::Tracking, &[]),
    (Op::TrackingResume, "tracking.resume", OpFamily::Tracking, &[]),
    (Op::TrackingKeepAlive, "tracking.keep_alive", OpFamily::Tracking, &[]),
    (Op::PrivacyModeSet, "privacy_mode.set", OpFamily::PrivacyMode, &[]),
    (Op::DataInfo, "data.info", OpFamily::Data, &[]),
    (Op::DataBackup, "data.backup", OpFamily::Data, &[]),
    (Op::DataCompact, "data.compact", OpFamily::Data, &[]),
    (Op::DataDeleteRange, "data.delete_range", OpFamily::Data, &[]),
    (Op::DataDeleteSubject, "data.delete_subject", OpFamily::Data, &[]),
    (Op::BrowserState, "browser.state", OpFamily::Browser, &[]),
    (Op::BrowserHostsStatus, "browser_hosts.status", OpFamily::BrowserHosts, &[]),
    (Op::SelfregPage, "selfreg.page", OpFamily::Selfreg, &[Role::Cli]),
    (Op::FocusChains, "focus.chains", OpFamily::Focus, &[Role::Cli]),
    (Op::FocusGet, "focus.get", OpFamily::Focus, &[Role::Cli]),
    (Op::FocusEvidence, "focus.evidence", OpFamily::Focus, &[Role::Cli]),
    (Op::FocusHistory, "focus.history", OpFamily::Focus, &[Role::Cli]),
    (Op::FocusCreate, "focus.create", OpFamily::Focus, &[]),
    (Op::FocusSaveChain, "focus.save_chain", OpFamily::Focus, &[]),
    (Op::FocusUpdate, "focus.update", OpFamily::Focus, &[]),
    (Op::FocusArchive, "focus.archive", OpFamily::Focus, &[]),
    (Op::FocusStart, "focus.start", OpFamily::Focus, &[Role::Cli]),
    (Op::FocusReserve, "focus.reserve", OpFamily::Focus, &[Role::Cli]),
    (Op::FocusImmediate, "focus.immediate", OpFamily::Focus, &[Role::Cli]),
    (Op::FocusComplete, "focus.complete", OpFamily::Focus, &[]),
    (Op::FocusAbandon, "focus.abandon", OpFamily::Focus, &[]),
    (Op::FocusReport, "focus.report", OpFamily::Focus, &[Role::Cli]),
    (Op::FocusJudgeFail, "focus.judge_fail", OpFamily::Focus, &[Role::Cli]),
    (Op::FocusPreviewAllow, "focus.preview_allow", OpFamily::Focus, &[]),
    (Op::FocusJudgeAllow, "focus.judge_allow", OpFamily::Focus, &[]),
    (Op::PolicyLibrary, "policy.library", OpFamily::Policy, &[Role::Cli]),
    (Op::PolicyTree, "policy.tree", OpFamily::Policy, &[Role::Cli]),
    (Op::PolicyHistory, "policy.history", OpFamily::Policy, &[Role::Cli]),
    (Op::PolicyReview, "policy.review", OpFamily::Policy, &[Role::Cli]),
    (Op::PolicyCreate, "policy.create", OpFamily::Policy, &[]),
    (Op::PolicyUpdate, "policy.update", OpFamily::Policy, &[]),
    (Op::PolicyArchive, "policy.archive", OpFamily::Policy, &[]),
    (Op::PolicyLight, "policy.light", OpFamily::Policy, &[]),
    (Op::PolicyGroupCreate, "policy.group_create", OpFamily::Policy, &[]),
    (Op::PolicyGroupRelightMember, "policy.group_relight_member", OpFamily::Policy, &[]),
    (Op::PolicyStrengthen, "policy.strengthen", OpFamily::Policy, &[]),
    (Op::PolicyFreeze, "policy.freeze", OpFamily::Policy, &[]),
    (Op::PolicyUnfreeze, "policy.unfreeze", OpFamily::Policy, &[]),
    (Op::PolicyPreviewExtinguish, "policy.preview_extinguish", OpFamily::Policy, &[]),
    (Op::PolicyExtinguish, "policy.extinguish", OpFamily::Policy, &[]),
    (Op::PolicyEvaluate, "policy.evaluate", OpFamily::Policy, &[Role::Cli]),
    (Op::PolicySettle, "policy.settle", OpFamily::Policy, &[]),
    (Op::SignalSourcesList, "signal.sources.list", OpFamily::SignalSources, &[]),
    (Op::SignalSourcesCreate, "signal.sources.create", OpFamily::SignalSources, &[]),
    (Op::SignalSourcesUpdate, "signal.sources.update", OpFamily::SignalSources, &[]),
    (Op::SignalSourcesRotate, "signal.sources.rotate", OpFamily::SignalSources, &[]),
    (Op::SignalSourcesDelete, "signal.sources.delete", OpFamily::SignalSources, &[]),
    (Op::SignalStart, "signal.start", OpFamily::Signal, &[]),
    (Op::SignalReserve, "signal.reserve", OpFamily::Signal, &[]),
    (Op::SignalImmediate, "signal.immediate", OpFamily::Signal, &[]),
    (Op::SignalReport, "signal.report", OpFamily::Signal, &[]),
    (Op::SignalPolicyEvidence, "signal.policy_evidence", OpFamily::Signal, &[]),
    (Op::SignalHeartbeat, "signal.heartbeat", OpFamily::Signal, &[]),
    (Op::Unknown, "", OpFamily::Unknown, &[]),
];

impl Op {
    const fn entry(self) -> (Self, &'static str, OpFamily, &'static [Role]) {
        match OPERATIONS.split_at_checked(self as usize) {
            Some((_, [entry, ..])) => *entry,
            _ => (Self::Unknown, "", OpFamily::Unknown, &[]),
        }
    }

    /// Returns the wire name, or `None` for an unrecognized operation.
    #[must_use]
    pub const fn name(self) -> Option<&'static str> {
        if matches!(self, Self::Unknown) {
            None
        } else {
            Some(self.entry().1)
        }
    }

    /// Returns the prefix family used for authorization.
    #[must_use]
    pub const fn family(self) -> OpFamily {
        self.entry().2
    }

    pub(crate) fn additional_roles(self) -> &'static [Role] {
        self.entry().3
    }

    pub const fn signal_path(self) -> Option<&'static str> {
        match self {
            Self::SignalStart => Some("/signal/start"),
            Self::SignalReserve => Some("/signal/reserve"),
            Self::SignalImmediate => Some("/signal/immediate"),
            Self::SignalReport => Some("/signal/report"),
            Self::SignalPolicyEvidence => Some("/signal/policy_evidence"),
            Self::SignalHeartbeat => Some("/signal/heartbeat"),
            _ => None,
        }
    }
}

impl Serialize for Op {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.name() {
            Some(name) => serializer.serialize_str(name),
            None => Err(serde::ser::Error::custom(
                "the enum variant Op::Unknown cannot be serialized",
            )),
        }
    }
}

impl<'de> Deserialize<'de> for Op {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Op;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an IPC operation")
            }

            fn visit_enum<A: serde::de::EnumAccess<'de>>(self, data: A) -> Result<Op, A::Error> {
                use serde::de::VariantAccess;
                let (name, variant) = data.variant::<String>()?;
                variant.unit_variant()?;
                Ok(OPERATIONS
                    .iter()
                    .find(|entry| entry.1 == name)
                    .map_or(Op::Unknown, |entry| entry.0))
            }
        }
        deserializer.deserialize_enum("Op", &[], Visitor)
    }
}

/// Operations pushed in event bodies on the `control` topic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ControlOp {
    /// The `ui.show` control notification.
    #[serde(rename = "ui.show")]
    UiShow,
    /// The `ui.activate` control notification.
    #[serde(rename = "ui.activate")]
    UiActivate,
    /// The `ui.shutdown` control notification.
    #[serde(rename = "ui.shutdown")]
    UiShutdown,
}

/// A typed control operation with raw, operation-specific JSON fields.
///
/// Use as the body of an [`crate::Event`] with [`quartz_schema::topic::Topic::Control`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlBody {
    /// Control operation, never a request operation.
    pub op: ControlOp,
    /// Operation-specific fields at the same object level as `op`.
    #[serde(flatten)]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

impl ControlBody {
    pub fn with_selfreg_review(
        op: ControlOp,
        review: SelfregOpenReview,
    ) -> Result<Self, serde_json::Error> {
        let value = serde_json::to_value(review)?;
        Ok(Self {
            op,
            fields: serde_json::Map::from_iter([(SELFREG_REVIEW_KEY.to_owned(), value)]),
        })
    }

    pub fn selfreg_review(&self) -> Result<Option<SelfregOpenReview>, serde_json::Error> {
        self.fields
            .get(SELFREG_REVIEW_KEY)
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strum::VariantArray;

    #[test]
    fn operation_table_covers_every_variant_in_order_with_unique_names() {
        assert_eq!(OPERATIONS.len(), Op::VARIANTS.len());
        let mut names = std::collections::BTreeSet::new();
        for (&op, entry) in Op::VARIANTS.iter().zip(OPERATIONS) {
            assert_eq!(op, entry.0, "operation table order");
            assert!(names.insert(entry.1), "duplicate name: {}", entry.1);
            if let Some(name) = op.name() {
                assert_eq!(serde_json::to_value(op).expect("serialize"), name);
                assert_eq!(
                    serde_json::from_value::<Op>(serde_json::json!(name)).expect("deserialize"),
                    op
                );
            }
        }
        assert!(serde_json::to_value(Op::Unknown).is_err());
        assert_eq!(
            serde_json::from_str::<Op>(r#""future.operation""#).expect("unknown"),
            Op::Unknown
        );
    }
}
