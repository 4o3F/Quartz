use super::{
    BaseVersion, BuildRuleSnapshotError, DecideRegistryCommandError, ProtocolRuleError,
    command_error, protocol_validation,
};
use crate::rules;
use quartz_types::BUILTIN_RULE_SET_KEY_PREFIX;
use snafu::ResultExt;

use crate::rules::{
    Content, ContentHash, Enablement, InstalledSet, ReferenceCatalog, RuleOrigin, RuleSet,
    RuleSetKey,
};
use std::collections::{BTreeMap, BTreeSet};

/// Whether a retained rule set participates in the current tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleSetDeletion {
    /// Includes the set according to its enabled flag and ancestors.
    Active,
    /// Hides the set while retaining every historical revision.
    Deleted,
}

/// One immutable canonical revision and the parent revision it was based on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSetVersion {
    /// Revision number within this rule set.
    pub version: u32,
    /// Canonical rule definitions and overlays.
    pub content: Content,
    /// Saved header; absent only in revisions written before header snapshots.
    pub header: Option<crate::rules::SetHeader>,
    /// Parent revision captured when these contents were authored.
    pub parent_version: Option<u32>,
    /// Optional revision annotation.
    pub note: Option<String>,
    /// UTC milliseconds assigned by the shell; absent while a decision awaits persistence.
    pub created_utc_ms: Option<i64>,
}
impl RuleSetVersion {
    /// Hashes canonical entries for rule-content comparisons, excluding the saved header.
    pub fn content_hash(&self) -> ContentHash {
        self.content.content_hash()
    }
}

/// Current tree metadata and all retained revisions of one set.
#[derive(Debug, Clone)]
pub struct RuleSetState {
    /// Current parsed contents, revision, enablement, and sibling position.
    pub current: InstalledSet,
    /// Import authority recorded independently of the key prefix.
    pub origin: RuleOrigin,
    /// Embedded upstream revision, present only for builtin sets.
    pub builtin_revision: Option<u32>,
    /// Whether the set is visible in the active tree.
    pub deletion: RuleSetDeletion,
    /// Immutable revisions, including the current revision and deleted contents.
    pub versions: BTreeMap<u32, RuleSetVersion>,
}

/// Complete bounded registry state loaded by the shell, including deleted history.
#[derive(Debug, Clone, Default)]
pub struct RegistryState {
    /// Sets indexed by their validated durable keys.
    sets: BTreeMap<RuleSetKey, RuleSetState>,
    /// Category identities available when validating imported text.
    references: ReferenceCatalog,
}
impl RegistryState {
    /// Restores the complete retained history and its validation references.
    pub fn new(sets: BTreeMap<RuleSetKey, RuleSetState>, references: ReferenceCatalog) -> Self {
        Self { sets, references }
    }
    /// Borrows retained sets, including deleted history.
    pub fn sets(&self) -> &BTreeMap<RuleSetKey, RuleSetState> {
        &self.sets
    }
    /// Borrows category references used to validate authored rules.
    pub fn references(&self) -> &ReferenceCatalog {
        &self.references
    }
    pub(super) fn update_references(&mut self, references: ReferenceCatalog) {
        self.references = references;
    }
    pub(super) fn record_commit_time(&mut self, writes: &[RuleSetWrite], created_utc_ms: i64) {
        for write in writes {
            let update = write.update();
            self.sets
                .get_mut(&update.key)
                .expect("decision contains written set")
                .versions
                .get_mut(&update.revision.version)
                .expect("decision contains written revision")
                .created_utc_ms = Some(created_utc_ms);
        }
    }

    /// Returns current, non-deleted tree inputs without compiling them.
    pub fn installed_sets(&self) -> Vec<InstalledSet> {
        self.sets
            .values()
            .filter(|entry| entry.deletion == RuleSetDeletion::Active)
            .map(|entry| entry.current.clone())
            .collect()
    }
    /// Reads any retained revision, including a deleted set's history.
    pub fn version(&self, key: &RuleSetKey, version: u32) -> Option<&RuleSetVersion> {
        self.sets.get(key)?.versions.get(&version)
    }
}

/// Exact after-image of one revision, with no database identifiers or timestamps.
#[derive(Debug, Clone)]
pub struct RuleSetUpdate {
    /// Stable key identifying the persisted row.
    pub key: RuleSetKey,
    /// Current header and source locations for in-memory validation.
    pub set: RuleSet,
    /// Immutable revision to append.
    pub revision: RuleSetVersion,
    /// Stored import authority.
    pub origin: RuleOrigin,
    /// Expected persisted state before this write.
    pub expected: ExpectedRuleVersion,
    /// Current enablement after this write.
    pub enabled: Enablement,
    /// Current sibling position after this write.
    pub sibling_order: i64,
    /// Embedded revision after this write, present only for builtin sets.
    pub builtin_revision: Option<u32>,
    /// Current deletion state after this write.
    pub deletion: RuleSetDeletion,
}
/// Persistence precondition, including retained revisions of deleted sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpectedRuleVersion {
    /// Creates a key that has never been persisted.
    Absent,
    /// Updates a row still at this revision.
    Version(u32),
}
/// Domain descriptions executed together by a persistence adapter.
#[derive(Debug, Clone)]
pub enum RuleSetWrite {
    /// Appends imported or edited user contents.
    CommitVersion(RuleSetUpdate),
    /// Appends unchanged contents with a new enabled state.
    Toggle(RuleSetUpdate),
    /// Retains the row and history while marking it deleted.
    MarkDeleted(RuleSetUpdate),
    /// Appends a builtin version and records its upstream revision.
    InstallBuiltin(RuleSetUpdate),
}
impl RuleSetWrite {
    /// Borrows the exact after-image to persist without interpreting the command.
    pub fn update(&self) -> &RuleSetUpdate {
        match self {
            Self::CommitVersion(update)
            | Self::Toggle(update)
            | Self::MarkDeleted(update)
            | Self::InstallBuiltin(update) => update,
        }
    }
}

/// First persisted revision of a new user rule set.
const INITIAL_REVISION: u32 = 1;
/// Builtin roots precede every user root in the same family.
const FIRST_USER_ROOT_ORDER: usize = 1;

impl RegistryState {
    pub(super) fn check_user_target(
        &self,
        key: &RuleSetKey,
    ) -> Result<(), DecideRegistryCommandError> {
        if let Some(entry) = self
            .sets
            .get(key)
            .filter(|entry| entry.current.set.header.kind == rules::RuleKind::Precedent)
        {
            return Err(protocol_validation(
                &entry.current.set,
                ProtocolRuleError::AppendOnly,
            ));
        }
        if key.as_str().starts_with(BUILTIN_RULE_SET_KEY_PREFIX)
            || self
                .sets
                .get(key)
                .is_some_and(|entry| entry.origin == RuleOrigin::Builtin)
        {
            return Err(DecideRegistryCommandError::ReservedSet { key: key.clone() });
        }
        Ok(())
    }
    pub(super) fn active(
        &self,
        key: &RuleSetKey,
    ) -> Result<&RuleSetState, DecideRegistryCommandError> {
        self.sets
            .get(key)
            .filter(|entry| entry.deletion == RuleSetDeletion::Active)
            .ok_or(DecideRegistryCommandError::MissingSet)
    }
    pub(super) fn check_base(
        &self,
        key: &RuleSetKey,
        base_version: u32,
    ) -> Result<(), DecideRegistryCommandError> {
        let current_version = self
            .sets
            .get(key)
            .filter(|entry| entry.deletion == RuleSetDeletion::Active)
            .map(|entry| entry.current.version);
        if current_version.map_or(BaseVersion::New, BaseVersion::Version)
            != BaseVersion::from(base_version)
        {
            return Err(DecideRegistryCommandError::Stale {
                key: key.clone(),
                base_version,
                current_version,
            });
        }
        Ok(())
    }
    pub(super) fn save_text(
        &mut self,
        set: RuleSet,
        origin: RuleOrigin,
    ) -> Result<RuleSetWrite, DecideRegistryCommandError> {
        self.save_text_with_enablement(set, origin, Enablement::Enabled)
    }
    pub(super) fn save_text_with_enablement(
        &mut self,
        set: RuleSet,
        origin: RuleOrigin,
        initial_enablement: Enablement,
    ) -> Result<RuleSetWrite, DecideRegistryCommandError> {
        let key: RuleSetKey = set
            .header
            .key
            .parse()
            .context(command_error::IdentitySnafu)?;
        if origin == RuleOrigin::User && key.as_str().starts_with(BUILTIN_RULE_SET_KEY_PREFIX) {
            return Err(DecideRegistryCommandError::ReservedSet { key: key.clone() });
        }
        let old = self.sets.get(&key);
        if old.is_some_and(|entry| entry.origin != origin) {
            return Err(DecideRegistryCommandError::ReservedSet { key: key.clone() });
        }
        // A deleted key starts a new life: only an active set pins its kind. Parents may change;
        // ancestry, family, and target checks run when the candidate snapshot is built.
        let active = old.filter(|entry| entry.deletion == RuleSetDeletion::Active);
        if active.is_some_and(|entry| entry.current.set.header.kind != set.header.kind) {
            return Err(DecideRegistryCommandError::ChangeRuleKind);
        }
        // New keys start at the initial revision; retained histories advance from their last revision.
        let version = old
            .map(|entry| {
                entry
                    .current
                    .version
                    .checked_add(1)
                    .ok_or(DecideRegistryCommandError::RevisionOverflow)
            })
            .transpose()?
            .unwrap_or(INITIAL_REVISION);
        let builtin_revision = old.and_then(|entry| entry.builtin_revision);
        let update =
            self.content_update(set, version, origin, builtin_revision, initial_enablement)?;
        self.apply_update(&update);
        Ok(RuleSetWrite::CommitVersion(update))
    }
    fn parent_version(&self, set: &RuleSet) -> Result<Option<u32>, DecideRegistryCommandError> {
        let mut parent = set.header.parent.as_deref();
        let mut visited = BTreeSet::from([set.header.key.as_str()]);
        let mut version = None;
        while let Some(name) = parent {
            let invalid_parent = || DecideRegistryCommandError::Snapshot {
                source: BuildRuleSnapshotError::Tree {
                    diagnostics: vec![set.diagnostic(
                        rules::DiagnosticCode::Parent,
                        "set.parent",
                        "parent ancestry is missing, invalid, or cyclic",
                    )],
                },
            };
            let key: RuleSetKey = name.parse().map_err(|_| invalid_parent())?;
            if !visited.insert(name) {
                return Err(invalid_parent());
            }
            let entry = self.active(&key).map_err(|_| invalid_parent())?;
            version.get_or_insert(entry.current.version);
            parent = entry.current.set.header.parent.as_deref();
        }
        Ok(version)
    }
    pub(super) fn content_update(
        &self,
        set: RuleSet,
        version: u32,
        origin: RuleOrigin,
        builtin_revision: Option<u32>,
        initial_enablement: Enablement,
    ) -> Result<RuleSetUpdate, DecideRegistryCommandError> {
        let key: RuleSetKey = set
            .header
            .key
            .parse()
            .context(command_error::IdentitySnafu)?;
        let old = self.sets.get(&key);
        let parent_version = self.parent_version(&set)?;
        let enabled = old
            .filter(|entry| entry.deletion == RuleSetDeletion::Active)
            .map_or(initial_enablement, |entry| entry.current.enabled);
        let sibling_order = match old {
            Some(entry) => entry.current.sibling_order,
            None if origin == RuleOrigin::Builtin => 0,
            None => i64::try_from(self.installed_sets().len().max(FIRST_USER_ROOT_ORDER))
                .context(command_error::SiblingOrderOverflowSnafu)?,
        };
        Ok(RuleSetUpdate {
            key,
            revision: RuleSetVersion {
                version,
                content: set.content.clone(),
                header: Some(set.header.clone()),
                parent_version,
                note: None,
                created_utc_ms: None,
            },
            set,
            origin,
            expected: old.map_or(ExpectedRuleVersion::Absent, |entry| {
                ExpectedRuleVersion::Version(entry.current.version)
            }),
            enabled,
            sibling_order,
            builtin_revision,
            deletion: RuleSetDeletion::Active,
        })
    }
    pub(super) fn metadata(
        &mut self,
        key: &RuleSetKey,
        enabled: Option<Enablement>,
        deletion: RuleSetDeletion,
    ) -> Result<RuleSetUpdate, DecideRegistryCommandError> {
        let old = self.active(key)?;
        let version = old
            .current
            .version
            .checked_add(1)
            .ok_or(DecideRegistryCommandError::RevisionOverflow)?;
        let mut revision = old
            .versions
            .get(&old.current.version)
            .ok_or(DecideRegistryCommandError::MissingRevision)?
            .clone();
        revision.version = version;
        revision.header = Some(old.current.set.header.clone());
        revision.created_utc_ms = None;
        revision.note = Some("rule-set state changed".into());
        let update = RuleSetUpdate {
            key: key.clone(),
            set: old.current.set.clone(),
            revision,
            origin: old.origin,
            expected: ExpectedRuleVersion::Version(old.current.version),
            // Absent metadata edits retain the persisted values.
            enabled: enabled.unwrap_or(old.current.enabled),
            sibling_order: old.current.sibling_order,
            builtin_revision: old.builtin_revision,
            deletion,
        };
        self.apply_update(&update);
        Ok(update)
    }
    pub(super) fn apply_update(&mut self, update: &RuleSetUpdate) {
        let mut versions = self
            .sets
            .remove(&update.key)
            .map_or_else(BTreeMap::new, |entry| entry.versions);
        versions.insert(update.revision.version, update.revision.clone());
        self.sets.insert(
            update.key.clone(),
            RuleSetState {
                current: InstalledSet {
                    set: update.set.clone(),
                    version: update.revision.version,
                    enabled: update.enabled,
                    sibling_order: update.sibling_order,
                },
                origin: update.origin,
                builtin_revision: update.builtin_revision,
                deletion: update.deletion,
                versions,
            },
        );
    }
}
