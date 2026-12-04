use super::{PrecedentBinding, RegistryState, RuleSetWrite, SnapshotEpoch};
use crate::rules::{
    self, CompileRulesError, CompiledRules, ContentHash, Diagnostic, DiagnosticCode, Enablement,
    Resolution, RuleKind, RuleSetKey, resolve::RuleTree,
};
use arc_swap::ArcSwap;
use snafu::{ResultExt, Snafu};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Hashes used by queries and caches independently of a process's publication epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotHashes {
    /// Effective privacy-list hash.
    pub privacy: ContentHash,
    /// Effective classification-list hash.
    pub classification: ContentHash,
    /// Effective extraction-list hash.
    pub extraction: ContentHash,
}

/// A stored set excluded from evaluation, or a tree diagnostic requiring user attention.
#[derive(Debug)]
pub enum RuleWarning {
    /// Excludes a stored set whose expressions no longer compile.
    Compilation {
        /// Stable key of the rule set affected by this value.
        key: RuleSetKey,
        /// Rule-set revision identified by this value.
        version: u32,
        /// Original failure retained as the standard error source.
        source: CompileRulesError,
    },
    /// Retains a tree diagnostic requiring user attention.
    Tree(Diagnostic),
}

/// Immutable compiled inputs; a work unit retains one Arc for its entire evaluation.
#[derive(Debug)]
pub struct RuleSnapshot {
    epoch: SnapshotEpoch,
    privacy: CompiledRules,
    classification: CompiledRules,
    extraction: CompiledRules,
    policy_check: CompiledRules,
    precedents: BTreeMap<PrecedentBinding, (ContentHash, CompiledRules)>,
    hashes: SnapshotHashes,
    warnings: Vec<RuleWarning>,
    state: RegistryState,
    resolutions: Vec<Resolution>,
}
impl RuleSnapshot {
    /// Returns the publication sequence within this registry process.
    pub fn epoch(&self) -> SnapshotEpoch {
        self.epoch
    }
    /// Borrows compiled privacy rules for this snapshot.
    pub fn privacy(&self) -> &CompiledRules {
        &self.privacy
    }
    /// Borrows compiled classification rules for this snapshot.
    pub fn classification(&self) -> &CompiledRules {
        &self.classification
    }
    /// Borrows compiled extraction rules for this snapshot.
    pub fn extraction(&self) -> &CompiledRules {
        &self.extraction
    }
    /// Borrows compiled activity conditions and deferred policy query specifications.
    pub fn policy_check(&self) -> &CompiledRules {
        &self.policy_check
    }
    /// Borrows only machine precedents owned by the requested chain generation.
    pub fn precedents(&self, binding: PrecedentBinding) -> Option<&CompiledRules> {
        self.precedents.get(&binding).map(|(_, compiled)| compiled)
    }
    /// Returns the content hash of one chain generation's machine precedents.
    pub fn precedent_hash(&self, binding: PrecedentBinding) -> Option<&ContentHash> {
        self.precedents.get(&binding).map(|(hash, _)| hash)
    }
    /// Returns a family hash without changing existing capture/query hash inputs.
    pub fn family_hash(&self, kind: RuleKind) -> Option<&ContentHash> {
        self.resolution(kind)
            .map(|resolution| &resolution.effective.version_hash)
    }
    /// Borrows effective-list hashes used by queries and caches.
    pub fn hashes(&self) -> &SnapshotHashes {
        &self.hashes
    }
    /// Borrows structured startup compilation and tree warnings.
    pub fn warnings(&self) -> &[RuleWarning] {
        &self.warnings
    }

    /// Borrows the exact registry history published with these compiled rules.
    pub fn state(&self) -> &RegistryState {
        &self.state
    }
    /// Borrows shared resolver output for one supported rule family.
    pub fn resolution(&self, kind: RuleKind) -> Option<&Resolution> {
        self.resolutions
            .iter()
            .find(|resolution| resolution.effective.kind == kind)
    }

    pub(super) fn record_commit_time(&mut self, writes: &[RuleSetWrite], created_utc_ms: i64) {
        for write in writes {
            let update = write.update();
            self.state
                .sets
                .get_mut(&update.key)
                .expect("decision contains written set")
                .versions
                .get_mut(&update.revision.version)
                .expect("decision contains written revision")
                .created_utc_ms = Some(created_utc_ms);
        }
    }

    pub(super) fn build(
        installed: &RegistryState,
        epoch: SnapshotEpoch,
        policy: BuildPolicy,
        baseline: Option<&RuleSnapshot>,
        edited: &BTreeSet<&str>,
    ) -> Result<Self, BuildRuleSnapshotError> {
        let mut sets = installed.installed_sets();
        let mut warnings = Vec::new();
        for entry in &mut sets {
            if let Err(source) = entry.set.validate_compilation() {
                let key = entry
                    .set
                    .header
                    .key
                    .parse()
                    .context(snapshot_error::IdentitySnafu)?;
                let already_disabled = baseline.is_some_and(|snapshot| snapshot.warnings.iter().any(|warning| matches!(warning,
                    RuleWarning::Compilation { key: old_key, version, .. } if old_key == &key && *version == entry.version)));
                match policy {
                    _ if policy == BuildPolicy::Startup || already_disabled => {
                        warnings.push(RuleWarning::Compilation {
                            key,
                            version: entry.version,
                            source,
                        });
                        entry.enabled = Enablement::Disabled;
                    }
                    _ => {
                        return Err(BuildRuleSnapshotError::Compile { key, source });
                    }
                }
            }
        }
        let tree = RuleTree::new(&sets);
        let family_resolutions: Vec<_> = [
            RuleKind::Privacy,
            RuleKind::Classification,
            RuleKind::Extraction,
            RuleKind::Precedent,
            RuleKind::PolicyCheck,
        ]
        .into_iter()
        .map(|kind| tree.resolve(kind))
        .collect();
        let diagnostics: Vec<_> = tree
            .diagnostics()
            .iter()
            .chain(
                family_resolutions
                    .iter()
                    .flat_map(|family| family.diagnostics()),
            )
            .cloned()
            .collect();
        let blocking: Vec<_> = diagnostics.iter().filter(|diagnostic| {
            let existing = baseline.is_some_and(|snapshot| snapshot.warnings.iter().any(|warning| matches!(warning,
                RuleWarning::Tree(old) if old.code == diagnostic.code && old.set_key == diagnostic.set_key && old.path == diagnostic.path && old.location == diagnostic.location)));
            (diagnostic.code == DiagnosticCode::Target && edited.contains(diagnostic.set_key.as_str()))
                || (!existing && (policy == BuildPolicy::Strict || diagnostic.code != DiagnosticCode::Target))
        }).cloned().collect();
        if !blocking.is_empty() && policy != BuildPolicy::Startup {
            return Err(BuildRuleSnapshotError::Tree {
                diagnostics: blocking,
            });
        }
        warnings.extend(diagnostics.into_iter().map(RuleWarning::Tree));
        let resolutions: Vec<_> = family_resolutions
            .into_iter()
            .map(|family| family.into_resolution())
            .collect();
        let mut families = Vec::new();
        for resolution in &resolutions {
            let hash = resolution.effective.version_hash.clone();
            let compiled = resolution
                .effective
                .compile()
                .context(snapshot_error::EffectiveSnafu)?;
            families.push((compiled, hash));
        }
        let (policy_check, _) = families.pop().expect("policy check family");
        let _ = families.pop().expect("precedent family");
        let mut precedents = BTreeMap::new();
        let bindings: BTreeSet<_> = sets
            .iter()
            .filter_map(|entry| entry.set.header.precedent)
            .collect();
        for binding in bindings {
            let bound: Vec<_> = sets
                .iter()
                .filter(|entry| entry.set.header.precedent == Some(binding))
                .cloned()
                .collect();
            let resolved = Resolution::resolve(&bound, RuleKind::Precedent);
            let hash = resolved.effective.version_hash.clone();
            let compiled = resolved
                .effective
                .compile()
                .context(snapshot_error::EffectiveSnafu)?;
            precedents.insert(binding, (hash, compiled));
        }
        let (extraction, extraction_hash) = families.pop().expect("three rule families");
        let (classification, classification_hash) =
            families.pop().expect("two rule families remain");
        let (privacy, privacy_hash) = families.pop().expect("privacy family remains");
        Ok(Self {
            epoch,
            state: installed.clone(),
            resolutions,
            privacy,
            classification,
            extraction,
            policy_check,
            precedents,
            hashes: SnapshotHashes {
                privacy: privacy_hash,
                classification: classification_hash,
                extraction: extraction_hash,
            },
            warnings,
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BuildPolicy {
    Strict,
    BuiltinUpgrade,
    Startup,
}

/// Tree or expression failures encountered while constructing a rule snapshot.
#[derive(Debug, Snafu)]
#[snafu(module(snapshot_error))]
pub enum BuildRuleSnapshotError {
    /// Could not compile rule set.
    #[snafu(display("could not compile rule set {key}"))]
    Compile {
        /// Stable key of the rule set affected by this value.
        key: RuleSetKey,
        /// Original failure retained as the standard error source.
        source: CompileRulesError,
    },
    /// Could not compile effective rules.
    #[snafu(display("could not compile effective rules"))]
    Effective {
        /// Original failure retained as the standard error source.
        source: CompileRulesError,
    },
    /// Rule tree failed validation.
    #[snafu(display("rule tree failed validation"))]
    Tree {
        /// Structured tree diagnostics with their original source locations.
        diagnostics: Vec<Diagnostic>,
    },
    /// Stored rule-set identity is invalid.
    #[snafu(display("stored rule-set identity is invalid"))]
    Identity {
        /// Original failure retained as the standard error source.
        source: rules::ParseRuleSetKeyError,
    },
}

/// Startup retained a snapshot or a read handle before publication began.
#[derive(Debug, Snafu)]
#[snafu(display("could not reset snapshot epoch while readers are retained"))]
pub struct ResetSnapshotEpochError;

/// Cloneable read handle. Only this module can publish a replacement.
#[derive(Debug, Clone)]
pub struct SnapshotCell(Arc<ArcSwap<RuleSnapshot>>);
impl SnapshotCell {
    pub(super) fn new(snapshot: RuleSnapshot) -> Self {
        Self(Arc::new(ArcSwap::from_pointee(snapshot)))
    }
    /// Atomically retains one immutable snapshot for a complete work unit.
    pub fn load(&self) -> Arc<RuleSnapshot> {
        self.0.load_full()
    }
    pub(super) fn into_initial(self) -> Result<Self, ResetSnapshotEpochError> {
        let snapshots = Arc::try_unwrap(self.0).map_err(|_| ResetSnapshotEpochError)?;
        let mut snapshot =
            Arc::try_unwrap(snapshots.into_inner()).map_err(|_| ResetSnapshotEpochError)?;
        snapshot.epoch = SnapshotEpoch::initial();
        Ok(Self::new(snapshot))
    }
    pub(super) fn publish(&self, snapshot: Arc<RuleSnapshot>) {
        self.0.store(snapshot);
    }
}

/// Signals a published snapshot; readers also compare epochs directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RulesChanged {
    /// Process-local snapshot publication sequence.
    pub epoch: SnapshotEpoch,
}
