//! Rule-set text editor view model: create/edit/override templates, key and parent validation,
//! debounced validation generations, 7-day preview gating, stale-version recovery, and dirty-leave
//! confirmation without GPUI dependencies.

#[cfg(feature = "preview")]
mod preview;

use std::time::Duration;

use jiff::ToSpan as _;
use quartz_protocol::ErrorKind;
use quartz_schema::{self as wire, topic::LocalDate};

use crate::{
    model::{
        LoadProgress, ProgressUpdate, QueryProgress,
        rules::{MutationActivity, RuleTree, RulesTab},
    },
    request::{LoadDataError, LoadDataErrorCode},
};

/// Delay before firing `rules_text.validate` after the user stops typing.
pub(crate) const VALIDATE_DEBOUNCE_DELAY: Duration = Duration::from_millis(400);

mod buffer;
mod category_ref;
mod template;

use buffer::RuleBuffer;
pub(crate) use buffer::RuleEditorSession;
#[cfg(windows)]
pub(crate) use category_ref::{
    CategoryChoice, CategoryProblem, category_choices, category_problem,
};
pub(crate) use template::*;

crate::model::generation::define_generation! {
    /// Monotonic generation counter for dropping late export, validation, preview, or save responses.
    pub(crate) struct EditorGeneration;
}
/// Returns the half-open range for seven logical days ending after `today`.
#[must_use]
pub(crate) fn preview_last_seven_days(today: LocalDate) -> Option<(LocalDate, LocalDate)> {
    let span = (wire::rules::PREVIEW_MAX_DAYS - 1).days();
    let start_date = today.checked_sub(span).ok()?;
    let end_date = today.tomorrow().ok()?;
    Some((start_date, end_date))
}

/// Classification of wire validation diagnostic codes defined in `docs/rules/rule-format.md` §4.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiagnosticCodeKind {
    Format,
    Key,
    Set,
    Parent,
    Target,
    Conflict,
    Field,
    Op,
    Value,
    Regex,
    Ref,
    Dup,
    Unknown,
}

impl DiagnosticCodeKind {
    /// Parses a server diagnostic code string; unrecognized future codes map to [`Self::Unknown`].
    #[must_use]
    pub(crate) fn parse(code: &str) -> Self {
        match code {
            "E-RULE-FORMAT" => Self::Format,
            "E-RULE-KEY" => Self::Key,
            "E-RULE-SET" => Self::Set,
            "E-RULE-PARENT" => Self::Parent,
            "E-RULE-TARGET" => Self::Target,
            "E-RULE-CONFLICT" => Self::Conflict,
            "E-RULE-FIELD" => Self::Field,
            "E-RULE-OP" => Self::Op,
            "E-RULE-VALUE" => Self::Value,
            "E-RULE-REGEX" => Self::Regex,
            "E-RULE-REF" => Self::Ref,
            "E-RULE-DUP" => Self::Dup,
            _ => Self::Unknown,
        }
    }
}

/// Whether the text buffer has unsaved edits relative to its baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DirtyState {
    Clean,
    Dirty,
}

/// Whether metadata picker changes in create mode keep regenerating the template text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TemplateSync {
    Auto,
    Manual,
}

/// Whether the editor is editing an existing user rule set or creating a new user rule set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RuleEditorMode {
    EditExisting {
        key: String,
        kind: wire::rules::AuthoredRuleKind,
        base_version: u32,
    },
    CreateNew {
        key: String,
        kind: wire::rules::AuthoredRuleKind,
        parent: Option<String>,
        key_error: Option<ValidateRuleSetKeyError>,
        template_sync: TemplateSync,
        template_source: CreateTemplateSource,
    },
}

/// Lifecycle of loading the initial text into the editor.
#[derive(Debug)]
pub(crate) enum EditorLoadState {
    Loading,
    Ready,
    Failed(LoadDataError),
}

/// Current server validation state of the active text buffer.
#[derive(Debug)]
pub(crate) enum ValidationState {
    Idle,
    Debouncing,
    Validating,
    Valid,
    Invalid {
        diagnostics: Vec<wire::rules::RuleDiagnostic>,
        truncated: bool,
    },
    Failed(LoadDataError),
}

/// Lifecycle of the 7-day rule preview panel.
#[derive(Debug)]
pub(crate) enum PreviewState {
    Idle,
    Loading(LoadProgress),
    Ready(RulePreviewReport),
    Failed(LoadDataError),
}

/// Sections of a rule preview report, including an optional sample table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RulePreviewReport {
    pub(crate) rules: Vec<wire::rules::RulePreviewStatistics>,
    pub(crate) totals: wire::rules::RulePreviewTotals,
    pub(crate) document_change_count: u64,
    pub(crate) further_hidden_count: u64,
    pub(crate) samples: Option<RulePreviewSamples>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RulePreviewSamples {
    pub(crate) rows: Vec<wire::rules::RulePreviewSample>,
    pub(crate) truncated: bool,
}
impl From<wire::rules::RulesPreviewResponse> for RulePreviewReport {
    fn from(response: wire::rules::RulesPreviewResponse) -> Self {
        Self {
            rules: response.rules,
            totals: response.totals,
            document_change_count: response.document_change_count,
            further_hidden_count: response.further_hidden_count,
            samples: Some(RulePreviewSamples {
                rows: response.samples,
                truncated: response.samples_truncated,
            }),
        }
    }
}

/// Inline stale-version conflict notice returned when `base_version` is outdated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StaleNotice {
    pub(crate) current_version: u32,
}

/// Destination the user tried to navigate to while leaving the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LeaveTarget {
    CloseEditor,
    OpenImport,
    OpenNewRuleSet,
    SelectRuleSet(String),
    SwitchTab(RulesTab),
    LeavePage,
}

/// Inline unsaved-change confirmation state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum LeaveConfirmation {
    #[default]
    Idle,
    Pending {
        target: LeaveTarget,
    },
}

/// Immediate outcome of requesting to leave the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LeaveDecision {
    Proceed(LeaveTarget),
    NeedsConfirm,
    Busy,
}

/// Outcome of finishing a `rule_sets.edit` save request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SaveOutcome {
    Ignored,
    Saved { key: String },
    Failed,
}

/// Side effect emitted by [`RuleEditor`] transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RuleEditorEffect {
    None,
    ExportText {
        key: String,
        generation: EditorGeneration,
    },
    ReloadStale {
        key: String,
        generation: EditorGeneration,
    },
    ScheduleValidate {
        generation: EditorGeneration,
    },
    Validate {
        request: wire::rules::RulesTextValidateRequest,
        generation: EditorGeneration,
    },
    Preview {
        request: wire::rules::RulesPreviewRequest,
        buffer_generation: EditorGeneration,
        preview_generation: EditorGeneration,
    },
    Save {
        request: wire::rules::RuleSetsEditRequest,
        generation: EditorGeneration,
    },
}

/// Coordinates rule session loading, saving and leave confirmation.
#[derive(Debug, Default)]
pub(crate) struct RuleEditor {
    buffer: RuleBuffer,
    load_generation: EditorGeneration,
    save_generation: EditorGeneration,
    /// User classification set the last prefilled rule was saved into.
    last_append_target: Option<String>,
}

impl RuleEditor {
    /// Updates the inline conflict notice without changing the active session.
    pub(crate) fn set_stale_notice(&mut self, notice: Option<StaleNotice>) {
        self.buffer.stale_notice = notice;
    }

    /// Current conflict with a newer stored rule-set version.
    #[must_use]
    pub(crate) const fn stale_notice(&self) -> Option<StaleNotice> {
        self.buffer.stale_notice
    }

    /// Creates a closed rule-set editor.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Active editing session, if the editor is open.
    #[must_use]
    pub(crate) const fn session(&self) -> Option<&RuleEditorSession> {
        self.buffer.session.as_ref()
    }

    /// Whether the editor is currently open.
    #[must_use]
    pub(crate) const fn is_open(&self) -> bool {
        self.buffer.session.is_some()
    }

    /// Whether the editor is open with unsaved modifications.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_dirty(&self) -> bool {
        self.buffer
            .session
            .as_ref()
            .is_some_and(|session| session.dirty == DirtyState::Dirty)
    }

    /// Opens an existing user rule set for text editing and emits an export request.
    #[must_use]
    pub(crate) fn open_edit(
        &mut self,
        key: String,
        kind: wire::rules::AuthoredRuleKind,
        base_version: u32,
    ) -> RuleEditorEffect {
        self.load_generation = self.load_generation.next();
        self.buffer.buffer_generation = self.buffer.buffer_generation.next();
        self.buffer.preview_generation = self.buffer.preview_generation.next();
        self.save_generation = self.save_generation.next();
        let request_key = key.clone();
        self.buffer.stale_notice = None;
        self.buffer.session = Some(RuleEditorSession {
            mode: RuleEditorMode::EditExisting {
                key,
                kind,
                base_version,
            },
            load_state: EditorLoadState::Loading,
            text: String::new(),
            saved_text: String::new(),
            dirty: DirtyState::Clean,
            validation: ValidationState::Idle,
            preview: PreviewState::Idle,
            preview_range: None,
            saving: MutationActivity::Idle,
            save_error: None,
            leave_confirm: LeaveConfirmation::Idle,
            prefill: None,
        });
        RuleEditorEffect::ExportText {
            key: request_key,
            generation: self.load_generation,
        }
    }

    /// Opens the editor for creating a new user rule set prefilled with a minimal template.
    pub(crate) fn open_new(
        &mut self,
        kind: wire::rules::AuthoredRuleKind,
        tree: Option<&RuleTree>,
    ) {
        self.load_generation = self.load_generation.next();
        self.buffer.buffer_generation = self.buffer.buffer_generation.next();
        self.buffer.preview_generation = self.buffer.preview_generation.next();
        self.save_generation = self.save_generation.next();
        let parent = default_parent_for_kind(tree, kind);
        let key = DEFAULT_NEW_SET_KEY.to_owned();
        let template = template_for_kind(&key, kind, parent.as_deref());
        self.buffer.stale_notice = None;
        self.buffer.session = Some(RuleEditorSession {
            mode: RuleEditorMode::CreateNew {
                key,
                kind,
                parent,
                key_error: None,
                template_sync: TemplateSync::Auto,
                template_source: CreateTemplateSource::Default,
            },
            load_state: EditorLoadState::Ready,
            text: template.clone(),
            saved_text: template,
            dirty: DirtyState::Clean,
            validation: ValidationState::Idle,
            preview: PreviewState::Idle,
            preview_range: None,
            saving: MutationActivity::Idle,
            save_error: None,
            leave_confirm: LeaveConfirmation::Idle,
            prefill: None,
        });
    }

    /// Opens a privacy rule draft matching the selected subject for user review.
    pub(crate) fn open_prefilled_privacy(
        &mut self,
        condition: PrefilledCondition,
        comment: &str,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.open_new(wire::rules::AuthoredRuleKind::Privacy, tree);
        let key = suggested_user_key("user.privacy.", &condition.value, "subject", tree);
        let _ = self.set_new_key(key.clone(), tree);
        let parent = default_parent_for_kind(tree, wire::rules::AuthoredRuleKind::Privacy);
        let mut text = format_set_header(
            &key,
            wire::rules::AuthoredRuleKind::Privacy,
            &display_name_for_key(&key),
            parent.as_deref(),
        );
        text.push_str(&format!(
            r#"
# {}
[[rule]]
id = "selected-subject"
label = {}
match = "all"
when = [{{ field = {}, op = "equals", value = {} }}]
preset = "title_hidden"
"#,
            comment.replace(['\r', '\n'], " "),
            toml_basic_string(comment),
            toml_basic_string(condition.field),
            toml_basic_string(&condition.value)
        ));
        self.set_text(text)
    }

    /// Opens the editor to create a new user child set overriding/disabling `target` from a
    /// built-in parent rule set, and triggers immediate validation of the prefilled template.
    #[must_use]
    pub(crate) fn open_override_child(
        &mut self,
        parent: String,
        kind: wire::rules::AuthoredRuleKind,
        rule_id: &str,
        target: String,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.load_generation = self.load_generation.next();
        self.buffer.buffer_generation = self.buffer.buffer_generation.next();
        self.buffer.preview_generation = self.buffer.preview_generation.next();
        self.save_generation = self.save_generation.next();
        let key = suggested_child_key(rule_id, tree);
        let key_error = validate_new_set_key(&key, tree).err();
        let template = override_child_template(&key, kind, &parent, &target);
        let request = key_error
            .is_none()
            .then(|| wire::rules::RulesTextValidateRequest {
                key: key.clone(),
                base_version: 0,
                text: template.clone(),
            });
        let validation = if request.is_some() {
            ValidationState::Validating
        } else {
            ValidationState::Idle
        };
        self.buffer.stale_notice = None;
        self.buffer.session = Some(RuleEditorSession {
            mode: RuleEditorMode::CreateNew {
                key,
                kind,
                parent: Some(parent),
                key_error,
                template_sync: TemplateSync::Auto,
                template_source: CreateTemplateSource::OverrideTarget(target),
            },
            load_state: EditorLoadState::Ready,
            text: template.clone(),
            saved_text: template,
            dirty: DirtyState::Clean,
            validation,
            preview: PreviewState::Idle,
            preview_range: None,
            saving: MutationActivity::Idle,
            save_error: None,
            leave_confirm: LeaveConfirmation::Idle,
            prefill: None,
        });
        match request {
            Some(request) => RuleEditorEffect::Validate {
                request,
                generation: self.buffer.buffer_generation,
            },
            None => RuleEditorEffect::None,
        }
    }

    /// Opens the editor with a classification rule matching an unclassified entity, leaving
    /// `category` empty for the user to choose. The rule is appended to an existing user
    /// classification set when one exists, otherwise it starts a new set.
    #[must_use]
    pub(crate) fn open_prefilled_classification(
        &mut self,
        prefill: ClassificationRulePrefill,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        let target = default_append_target(tree, self.last_append_target.as_deref());
        self.open_prefilled_into(prefill, target.as_deref(), tree)
    }

    /// Moves the prefilled rule of the open session to another user classification set, or to a
    /// new set when `target` is `None`, regenerating the editor text.
    #[must_use]
    pub(crate) fn retarget_prefilled_classification(
        &mut self,
        target: Option<&str>,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        let Some(session) = &self.buffer.session else {
            return RuleEditorEffect::None;
        };
        if session.saving == MutationActivity::Busy || target == session.append_target() {
            return RuleEditorEffect::None;
        }
        let Some(prefill) = session.prefill.clone() else {
            return RuleEditorEffect::None;
        };
        self.open_prefilled_into(prefill, target, tree)
    }

    fn open_prefilled_into(
        &mut self,
        prefill: ClassificationRulePrefill,
        target: Option<&str>,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        let Some(node) = target.and_then(|key| tree?.find(key)) else {
            return self.open_prefilled_new_set(prefill, tree);
        };
        let effect = self.open_edit(
            node.key.clone(),
            wire::rules::AuthoredRuleKind::Classification,
            node.version,
        );
        if let Some(session) = &mut self.buffer.session {
            session.prefill = Some(prefill);
        }
        effect
    }

    fn open_prefilled_new_set(
        &mut self,
        prefill: ClassificationRulePrefill,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.load_generation = self.load_generation.next();
        self.buffer.buffer_generation = self.buffer.buffer_generation.next();
        self.buffer.preview_generation = self.buffer.preview_generation.next();
        self.save_generation = self.save_generation.next();
        let kind = wire::rules::AuthoredRuleKind::Classification;
        let parent = default_parent_for_kind(tree, kind);
        let key = suggested_classification_key(&prefill.slug_hint, tree);
        let key_error = validate_new_set_key(&key, tree).err();
        let template = prefilled_classification_template(&key, parent.as_deref(), &prefill);
        let request = key_error
            .is_none()
            .then(|| wire::rules::RulesTextValidateRequest {
                key: key.clone(),
                base_version: 0,
                text: template.clone(),
            });
        let validation = if request.is_some() {
            ValidationState::Validating
        } else {
            ValidationState::Idle
        };
        self.buffer.stale_notice = None;
        self.buffer.session = Some(RuleEditorSession {
            mode: RuleEditorMode::CreateNew {
                key,
                kind,
                parent,
                key_error,
                template_sync: TemplateSync::Auto,
                template_source: CreateTemplateSource::PrefilledClassification(prefill.clone()),
            },
            load_state: EditorLoadState::Ready,
            text: template.clone(),
            saved_text: template,
            dirty: DirtyState::Clean,
            validation,
            preview: PreviewState::Idle,
            preview_range: None,
            saving: MutationActivity::Idle,
            save_error: None,
            leave_confirm: LeaveConfirmation::Idle,
            prefill: Some(prefill),
        });
        match request {
            Some(request) => RuleEditorEffect::Validate {
                request,
                generation: self.buffer.buffer_generation,
            },
            None => RuleEditorEffect::None,
        }
    }

    /// Applies the exported canonical rule text for an existing user set and validates it.
    #[must_use]
    pub(crate) fn apply_export_loaded(
        &mut self,
        generation: EditorGeneration,
        result: Result<wire::rules::RulesTextExportResponse, LoadDataError>,
    ) -> RuleEditorEffect {
        if !self.load_generation.accepts(generation) {
            return RuleEditorEffect::None;
        }
        let Some(session) = &mut self.buffer.session else {
            return RuleEditorEffect::None;
        };
        match result {
            Ok(response) => {
                session.load_exported(response.text);
                session.load_state = EditorLoadState::Ready;
                self.buffer.stale_notice = None;
                session.save_error = None;
                session.preview = PreviewState::Idle;
                session.preview_range = None;
                self.buffer.buffer_generation = self.buffer.buffer_generation.next();
                session.validation = ValidationState::Validating;
                RuleEditorEffect::Validate {
                    request: wire::rules::RulesTextValidateRequest {
                        key: session.key().to_owned(),
                        base_version: session.base_version(),
                        text: session.text.clone(),
                    },
                    generation: self.buffer.buffer_generation,
                }
            }
            Err(error) => {
                session.load_state = EditorLoadState::Failed(error);
                RuleEditorEffect::None
            }
        }
    }

    /// Retries loading text when opening an existing user set failed.
    #[must_use]
    pub(crate) fn retry_load(&mut self) -> RuleEditorEffect {
        let Some(session) = &mut self.buffer.session else {
            return RuleEditorEffect::None;
        };
        let RuleEditorMode::EditExisting { key, .. } = &session.mode else {
            return RuleEditorEffect::None;
        };
        let key = key.clone();
        self.load_generation = self.load_generation.next();
        session.load_state = EditorLoadState::Loading;
        RuleEditorEffect::ExportText {
            key,
            generation: self.load_generation,
        }
    }

    /// Updates the new rule-set key in create mode, validates it, refreshes auto-synced templates,
    /// and schedules debounced server validation when valid.
    #[must_use]
    pub(crate) fn set_new_key(
        &mut self,
        raw_key: String,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.buffer.set_new_key(raw_key, tree)
    }

    /// Changes the rule family in create mode, updating the parent selection and auto-synced
    /// template to match `kind`.
    #[must_use]
    pub(crate) fn set_new_kind(
        &mut self,
        new_kind: wire::rules::AuthoredRuleKind,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.buffer.set_new_kind(new_kind, tree)
    }

    /// Selects a parent rule set (or `None` for a root set) in create mode, limited to valid
    /// parents of the same rule family.
    #[must_use]
    pub(crate) fn set_new_parent(
        &mut self,
        new_parent: Option<String>,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        self.buffer.set_new_parent(new_parent, tree)
    }

    /// Updates the editable rule-set text buffer and schedules a debounced validation.
    #[must_use]
    pub(crate) fn set_text(&mut self, text: String) -> RuleEditorEffect {
        self.buffer.set_text(text)
    }

    /// Fires `rules_text.validate` when the debounce timer for `generation` matures.
    #[must_use]
    pub(crate) fn trigger_validate(&mut self, generation: EditorGeneration) -> RuleEditorEffect {
        self.buffer.trigger_validate(generation)
    }

    /// Applies the result of `rules_text.validate`, ignoring responses for older buffer generations.
    pub(crate) fn apply_validation_finished(
        &mut self,
        generation: EditorGeneration,
        result: Result<wire::rules::RulesTextValidateResponse, LoadDataError>,
    ) {
        self.buffer.apply_validation_finished(generation, result)
    }

    /// Whether the 7-day preview action is currently enabled (only after a clean validate).
    #[must_use]
    pub(crate) fn can_preview(&self) -> bool {
        self.buffer.can_preview()
    }

    /// Requests a 7-day `rules.preview` for the current validated draft.
    #[must_use]
    pub(crate) fn request_preview(&mut self, today: LocalDate) -> RuleEditorEffect {
        self.buffer.request_preview(today)
    }

    /// Records per-day progress for an in-flight `rules.preview` request, dropping updates from
    /// older buffers or superseded preview generations.
    pub(crate) fn apply_preview_progress(
        &mut self,
        buffer_generation: EditorGeneration,
        preview_generation: EditorGeneration,
        progress: QueryProgress,
    ) -> ProgressUpdate {
        self.buffer
            .apply_preview_progress(buffer_generation, preview_generation, progress)
    }

    /// Applies the result of `rules.preview`, dropping responses from older buffers or requests.
    pub(crate) fn apply_preview_finished(
        &mut self,
        buffer_generation: EditorGeneration,
        preview_generation: EditorGeneration,
        result: Result<wire::rules::RulesPreviewResponse, LoadDataError>,
    ) {
        self.buffer
            .apply_preview_finished(buffer_generation, preview_generation, result)
    }

    /// Whether the save button should be enabled.
    #[must_use]
    pub(crate) fn can_save(&self) -> bool {
        let Some(session) = &self.buffer.session else {
            return false;
        };
        matches!(session.load_state, EditorLoadState::Ready)
            && session.saving == MutationActivity::Idle
            && self.buffer.stale_notice.is_none()
            && !matches!(session.validation, ValidationState::Invalid { .. })
            && session.has_valid_key()
    }

    /// Validates the key (in create mode) and emits `rule_sets.edit`.
    #[must_use]
    pub(crate) fn submit_save(&mut self, tree: Option<&RuleTree>) -> RuleEditorEffect {
        let Some(session) = &mut self.buffer.session else {
            return RuleEditorEffect::None;
        };
        if !matches!(session.load_state, EditorLoadState::Ready)
            || session.saving == MutationActivity::Busy
            || self.buffer.stale_notice.is_some()
            || matches!(session.validation, ValidationState::Invalid { .. })
        {
            return RuleEditorEffect::None;
        }
        if let RuleEditorMode::CreateNew { key, key_error, .. } = &mut session.mode {
            match validate_new_set_key(key, tree) {
                Ok(validated) => {
                    *key = validated;
                    *key_error = None;
                }
                Err(error) => {
                    *key_error = Some(error);
                    return RuleEditorEffect::None;
                }
            }
        }
        self.save_generation = self.save_generation.next();
        session.saving = MutationActivity::Busy;
        session.save_error = None;
        session.leave_confirm = LeaveConfirmation::Idle;
        RuleEditorEffect::Save {
            request: wire::rules::RuleSetsEditRequest {
                key: session.key().to_owned(),
                base_version: session.base_version(),
                text: session.text.clone(),
            },
            generation: self.save_generation,
        }
    }

    /// Applies the outcome of `rule_sets.edit`. Success closes the editor and returns the saved
    /// key so the page can reload the tree and select it; stale maps to an inline reload notice.
    #[must_use]
    pub(crate) fn apply_save_finished(
        &mut self,
        generation: EditorGeneration,
        result: Result<wire::rules::RuleSetsWriteResponse, LoadDataError>,
    ) -> SaveOutcome {
        if !self.save_generation.accepts(generation) {
            return SaveOutcome::Ignored;
        }
        let Some(session) = &mut self.buffer.session else {
            return SaveOutcome::Ignored;
        };
        session.saving = MutationActivity::Idle;
        match result {
            Ok(_) => {
                let saved_key = session.key().to_owned();
                if session.prefill.is_some() {
                    self.last_append_target = Some(saved_key.clone());
                }
                self.buffer.session = None;
                self.buffer.stale_notice = None;
                SaveOutcome::Saved { key: saved_key }
            }
            Err(error) => {
                match error.code() {
                    LoadDataErrorCode::Protocol(ErrorKind::RuleSetStale {
                        current_version,
                        ..
                    }) => {
                        self.buffer.stale_notice = Some(StaleNotice {
                            current_version: current_version.0,
                        });
                        session.save_error = None;
                    }
                    LoadDataErrorCode::Protocol(ErrorKind::RuleValidationFailed {
                        diagnostics,
                        truncated,
                    }) => {
                        session.validation = ValidationState::Invalid {
                            diagnostics,
                            truncated,
                        };
                        session.save_error = None;
                    }
                    _ => {
                        session.save_error = Some(error);
                    }
                }
                SaveOutcome::Failed
            }
        }
    }

    /// Reloads the latest version and canonical text after a stale conflict notice.
    #[must_use]
    pub(crate) fn reload_after_stale(&mut self) -> RuleEditorEffect {
        let Some(session) = &mut self.buffer.session else {
            return RuleEditorEffect::None;
        };
        if session.saving == MutationActivity::Busy {
            return RuleEditorEffect::None;
        }
        match &session.mode {
            RuleEditorMode::EditExisting { key, .. } => {
                let key = key.clone();
                self.load_generation = self.load_generation.next();
                self.buffer.buffer_generation = self.buffer.buffer_generation.next();
                self.buffer.preview_generation = self.buffer.preview_generation.next();
                session.load_state = EditorLoadState::Loading;
                self.buffer.stale_notice = None;
                session.save_error = None;
                session.validation = ValidationState::Idle;
                session.preview = PreviewState::Idle;
                session.preview_range = None;
                session.leave_confirm = LeaveConfirmation::Idle;
                RuleEditorEffect::ReloadStale {
                    key,
                    generation: self.load_generation,
                }
            }
            RuleEditorMode::CreateNew { .. } => {
                self.buffer.stale_notice = None;
                session.save_error = None;
                RuleEditorEffect::None
            }
        }
    }

    /// Applies a consistent `(version, exported_text)` pair after clicking "Reload" on a stale
    /// conflict notice.
    #[must_use]
    pub(crate) fn apply_stale_reloaded(
        &mut self,
        generation: EditorGeneration,
        result: Result<(u32, wire::rules::RulesTextExportResponse), LoadDataError>,
    ) -> RuleEditorEffect {
        if !self.load_generation.accepts(generation) {
            return RuleEditorEffect::None;
        }
        let Some(session) = &mut self.buffer.session else {
            return RuleEditorEffect::None;
        };
        match result {
            Ok((version, response)) => {
                if let RuleEditorMode::EditExisting { base_version, .. } = &mut session.mode {
                    *base_version = version;
                }
                session.load_exported(response.text);
                session.load_state = EditorLoadState::Ready;
                self.buffer.stale_notice = None;
                session.save_error = None;
                session.preview = PreviewState::Idle;
                session.preview_range = None;
                session.leave_confirm = LeaveConfirmation::Idle;
                self.buffer.buffer_generation = self.buffer.buffer_generation.next();
                session.validation = ValidationState::Validating;
                RuleEditorEffect::Validate {
                    request: wire::rules::RulesTextValidateRequest {
                        key: session.key().to_owned(),
                        base_version: session.base_version(),
                        text: session.text.clone(),
                    },
                    generation: self.buffer.buffer_generation,
                }
            }
            Err(error) => {
                session.load_state = EditorLoadState::Failed(error);
                RuleEditorEffect::None
            }
        }
    }

    /// Requests leaving the editor; clean buffers close immediately, dirty buffers ask for inline
    /// confirmation first.
    #[must_use]
    pub(crate) fn request_leave(&mut self, target: LeaveTarget) -> LeaveDecision {
        let Some(session) = &mut self.buffer.session else {
            return LeaveDecision::Proceed(target);
        };
        if session.saving == MutationActivity::Busy {
            return LeaveDecision::Busy;
        }
        match session.dirty {
            DirtyState::Clean => {
                self.buffer.session = None;
                self.buffer.stale_notice = None;
                LeaveDecision::Proceed(target)
            }
            DirtyState::Dirty => {
                session.leave_confirm = LeaveConfirmation::Pending { target };
                LeaveDecision::NeedsConfirm
            }
        }
    }

    /// Dismisses a pending unsaved-change confirmation and stays in the editor.
    pub(crate) fn cancel_leave(&mut self) {
        if let Some(session) = &mut self.buffer.session {
            session.leave_confirm = LeaveConfirmation::Idle;
        }
    }

    /// Confirms discarding unsaved changes, closes the editor, and returns the deferred target.
    #[must_use]
    pub(crate) fn confirm_leave(&mut self) -> Option<LeaveTarget> {
        let target = {
            let session = self.buffer.session.as_mut()?;
            if session.saving == MutationActivity::Busy {
                return None;
            }
            match std::mem::take(&mut session.leave_confirm) {
                LeaveConfirmation::Pending { target } => target,
                LeaveConfirmation::Idle => return None,
            }
        };
        self.buffer.session = None;
        self.buffer.stale_notice = None;
        Some(target)
    }
}

#[cfg(test)]
mod tests;
