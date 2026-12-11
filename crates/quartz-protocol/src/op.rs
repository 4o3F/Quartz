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

macro_rules! operations {
    ($( $(#[$meta:meta])* $op:ident => ($name:literal, $family:ident, [$($role:ident),*]); )*) => {
        /// Client request operations listed in docs/design/04-ipc.md §4–§7.
        /// Unknown wire names decode to `Unknown`, preserving the enclosing request ID.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, strum::VariantArray)]
        pub enum Op {
            $( $(#[$meta])* $op, )*
        }

        impl Op {
            const fn entry(self) -> (&'static str, OpFamily, &'static [Role]) {
                match self {
                    $( Self::$op => ($name, OpFamily::$family, &[$(Role::$role),*]), )*
                }
            }

            fn from_name(name: &str) -> Self {
                match name {
                    $( $name => Self::$op, )*
                    _ => Self::Unknown,
                }
            }
        }
    };
}

operations! {
    /// The `hello` request.
    Hello => ("hello", Hello, [Ui, Cli, Browser, External, Mcp]);
    /// The `subscribe` request.
    Subscribe => ("subscribe", Subscribe, [Ui]);
    /// Removes topics from this connection.
    Unsubscribe => ("unsubscribe", Subscribe, [Ui]);
    /// The `core.status` request.
    CoreStatus => ("core.status", Core, [Ui, Cli, Mcp]);
    /// Opens or activates the UI through the core.
    UiOpen => ("ui.open", Ui, [Ui, Cli]);
    /// The `ui.first_frame` request.
    UiFirstFrame => ("ui.first_frame", Ui, [Ui]);
    /// UI reports that its last window has closed.
    UiHidden => ("ui.hidden", Ui, [Ui]);
    /// Requests an application icon lazily.
    AppIcon => ("app.icon", App, [Ui]);
    /// The `query.facts` request.
    QueryFacts => ("query.facts", Query, [Ui, Cli]);
    /// The `query.day` request.
    QueryDay => ("query.day", Query, [Ui, Cli, Mcp]);
    /// The `query.timeline` request.
    QueryTimeline => ("query.timeline", Query, [Ui, Cli, Mcp]);
    /// The `query.range` request.
    QueryRange => ("query.range", Query, [Ui, Cli, Mcp]);
    /// The `query.segment_detail` request.
    QuerySegmentDetail => ("query.segment_detail", Query, [Ui, Cli]);
    /// The `query.entity_detail` request.
    QueryEntityDetail => ("query.entity_detail", Query, [Ui, Cli, Mcp]);
    /// The `query.unclassified` request.
    QueryUnclassified => ("query.unclassified", Query, [Ui, Cli, Mcp]);
    /// The `query.annotations` request.
    QueryAnnotations => ("query.annotations", Query, [Ui, Cli]);
    /// The `query.pending_away` request.
    QueryPendingAway => ("query.pending_away", Query, [Ui, Cli]);
    /// The `rule_sets.tree` request.
    RuleSetsTree => ("rule_sets.tree", RuleSets, [Ui, Cli, Mcp]);
    /// The `rule_sets.get` request.
    RuleSetsGet => ("rule_sets.get", RuleSets, [Ui, Cli, Mcp]);
    /// The `rule_sets.set_enabled` request.
    RuleSetsSetEnabled => ("rule_sets.set_enabled", RuleSets, [Ui]);
    /// The `rule_sets.delete` request.
    RuleSetsDelete => ("rule_sets.delete", RuleSets, [Ui]);
    /// The `rule_sets.edit` request.
    RuleSetsEdit => ("rule_sets.edit", RuleSets, [Ui]);
    /// The `rules.preview` request.
    RulesPreview => ("rules.preview", Rules, [Ui]);
    /// The `rules_text.validate` request.
    RulesTextValidate => ("rules_text.validate", RulesText, [Ui, Cli, Mcp]);
    /// The `rules_text.import` request.
    RulesTextImport => ("rules_text.import", RulesText, [Ui, Mcp]);
    /// The `rules_text.export` request.
    RulesTextExport => ("rules_text.export", RulesText, [Ui, Cli, Mcp]);
    /// The `categories.list` request.
    CategoriesList => ("categories.list", Categories, [Ui, Mcp]);
    /// The `categories.create` request.
    CategoriesCreate => ("categories.create", Categories, [Ui]);
    /// The `categories.update` request.
    CategoriesUpdate => ("categories.update", Categories, [Ui]);
    /// The `categories.archive` request.
    CategoriesArchive => ("categories.archive", Categories, [Ui]);
    /// The `categories.reorder` request.
    CategoriesReorder => ("categories.reorder", Categories, [Ui]);
    /// The `annotations.create` request.
    AnnotationsCreate => ("annotations.create", Annotations, [Ui]);
    /// The `annotations.update` request.
    AnnotationsUpdate => ("annotations.update", Annotations, [Ui]);
    /// The `annotations.delete` request.
    AnnotationsDelete => ("annotations.delete", Annotations, [Ui]);
    /// The `settings.get` request.
    SettingsGet => ("settings.get", Settings, [Ui, Cli]);
    /// The `settings.set` request.
    SettingsSet => ("settings.set", Settings, [Ui, Cli]);
    /// The `tracking.pause` request.
    TrackingPause => ("tracking.pause", Tracking, [Ui]);
    /// The `tracking.resume` request.
    TrackingResume => ("tracking.resume", Tracking, [Ui]);
    /// The `tracking.keep_alive` request.
    TrackingKeepAlive => ("tracking.keep_alive", Tracking, [Ui]);
    /// The `privacy_mode.set` request.
    PrivacyModeSet => ("privacy_mode.set", PrivacyMode, [Ui]);
    /// The `data.info` request.
    DataInfo => ("data.info", Data, [Ui]);
    /// The `data.backup` request.
    DataBackup => ("data.backup", Data, [Ui]);
    /// The `data.compact` request.
    DataCompact => ("data.compact", Data, [Ui]);
    /// The `data.delete_range` request.
    DataDeleteRange => ("data.delete_range", Data, [Ui]);
    DataDeleteSubject => ("data.delete_subject", Data, [Ui]);
    /// The `browser.state` request.
    BrowserState => ("browser.state", Browser, [Browser]);
    /// The `browser_hosts.status` request.
    BrowserHostsStatus => ("browser_hosts.status", BrowserHosts, [Ui]);
    /// Reads page state and first history pages from one committed state.
    SelfregPage => ("selfreg.page", Selfreg, [Ui, Cli, Mcp]);
    FocusChains => ("focus.chains", Focus, [Ui, Cli, Mcp]);
    FocusGet => ("focus.get", Focus, [Ui, Cli, Mcp]);
    FocusEvidence => ("focus.evidence", Focus, [Ui, Cli, Mcp]);
    FocusHistory => ("focus.history", Focus, [Ui, Cli, Mcp]);
    FocusCreate => ("focus.create", Focus, [Ui]);
    FocusSaveChain => ("focus.save_chain", Focus, [Ui]);
    FocusUpdate => ("focus.update", Focus, [Ui]);
    FocusArchive => ("focus.archive", Focus, [Ui]);
    FocusStart => ("focus.start", Focus, [Ui, Cli]);
    FocusReserve => ("focus.reserve", Focus, [Ui, Cli]);
    FocusImmediate => ("focus.immediate", Focus, [Ui, Cli]);
    FocusComplete => ("focus.complete", Focus, [Ui]);
    FocusAbandon => ("focus.abandon", Focus, [Ui]);
    FocusReport => ("focus.report", Focus, [Ui, Cli]);
    FocusJudgeFail => ("focus.judge_fail", Focus, [Ui, Cli]);
    FocusPreviewAllow => ("focus.preview_allow", Focus, [Ui]);
    FocusJudgeAllow => ("focus.judge_allow", Focus, [Ui]);
    PolicyLibrary => ("policy.library", Policy, [Ui, Cli, Mcp]);
    PolicyTree => ("policy.tree", Policy, [Ui, Cli, Mcp]);
    PolicyHistory => ("policy.history", Policy, [Ui, Cli, Mcp]);
    PolicyReview => ("policy.review", Policy, [Ui, Cli, Mcp]);
    PolicyCreate => ("policy.create", Policy, [Ui, Mcp]);
    PolicyUpdate => ("policy.update", Policy, [Ui]);
    PolicyArchive => ("policy.archive", Policy, [Ui]);
    PolicyLight => ("policy.light", Policy, [Ui]);
    PolicyGroupCreate => ("policy.group_create", Policy, [Ui]);
    PolicyGroupRelightMember => ("policy.group_relight_member", Policy, [Ui]);
    PolicyStrengthen => ("policy.strengthen", Policy, [Ui]);
    PolicyFreeze => ("policy.freeze", Policy, [Ui]);
    PolicyUnfreeze => ("policy.unfreeze", Policy, [Ui]);
    PolicyPreviewExtinguish => ("policy.preview_extinguish", Policy, [Ui]);
    PolicyExtinguish => ("policy.extinguish", Policy, [Ui]);
    PolicyEvaluate => ("policy.evaluate", Policy, [Ui, Cli, Mcp]);
    PolicySettle => ("policy.settle", Policy, [Ui]);
    SignalSourcesList => ("signal.sources.list", SignalSources, [Ui]);
    SignalSourcesCreate => ("signal.sources.create", SignalSources, [Ui]);
    SignalSourcesUpdate => ("signal.sources.update", SignalSources, [Ui]);
    SignalSourcesRotate => ("signal.sources.rotate", SignalSources, [Ui]);
    SignalSourcesDelete => ("signal.sources.delete", SignalSources, [Ui]);
    SignalStart => ("signal.start", Signal, [Ui, External]);
    SignalReserve => ("signal.reserve", Signal, [Ui, External]);
    SignalImmediate => ("signal.immediate", Signal, [Ui, External]);
    SignalReport => ("signal.report", Signal, [Ui, External]);
    SignalPolicyEvidence => ("signal.policy_evidence", Signal, [Ui, External]);
    SignalHeartbeat => ("signal.heartbeat", Signal, [Ui, External]);
    /// A future or invalid request name; respond with `unknown_op`.
    Unknown => ("", Unknown, []);
}

impl Op {
    /// Returns the wire name, or `None` for an unrecognized operation.
    #[must_use]
    pub const fn name(self) -> Option<&'static str> {
        if matches!(self, Self::Unknown) {
            None
        } else {
            Some(self.entry().0)
        }
    }

    /// Returns the operation's prefix family.
    #[must_use]
    pub const fn family(self) -> OpFamily {
        self.entry().1
    }

    pub(crate) fn roles(self) -> &'static [Role] {
        self.entry().2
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
                Ok(Op::from_name(&name))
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
    fn operations_have_unique_names_and_round_trip() {
        let mut names = std::collections::BTreeSet::new();
        for &op in Op::VARIANTS {
            if let Some(name) = op.name() {
                assert!(names.insert(name), "duplicate name: {name}");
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
