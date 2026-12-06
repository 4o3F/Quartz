//! Editable rule session, debounced validation and preview requests.

use std::fmt;

use quartz_protocol::ErrorKind;
use quartz_schema::{self as wire, topic::LocalDate};

use super::{
    ClassificationRulePrefill, CreateTemplateSource, DirtyState, EditorGeneration, EditorLoadState,
    LeaveConfirmation, PreviewState, RuleEditorEffect, RuleEditorMode, StaleNotice, TemplateSync,
    ValidationState, append_prefilled_classification_rule, default_parent_for_kind,
    preview_last_seven_days, rebuild_create_template, template_for_kind, validate_new_set_key,
};
use crate::{
    model::{
        LoadProgress, ProgressUpdate, QueryProgress,
        rules::{MutationActivity, RuleTree},
    },
    request::{LoadDataError, LoadDataErrorCode},
};

/// Active rule-set editor session; redacts rule text in [`fmt::Debug`] so logs never leak rules.
pub(crate) struct RuleEditorSession {
    pub(crate) mode: RuleEditorMode,
    pub(crate) load_state: EditorLoadState,
    pub(super) text: String,
    pub(super) saved_text: String,
    pub(crate) dirty: DirtyState,
    pub(crate) validation: ValidationState,
    pub(crate) preview: PreviewState,
    pub(crate) preview_range: Option<(LocalDate, LocalDate)>,
    pub(crate) saving: MutationActivity,
    pub(crate) save_error: Option<LoadDataError>,
    pub(crate) leave_confirm: LeaveConfirmation,
    /// Unclassified entity this session adds a rule for, whether appended or in a new set.
    pub(crate) prefill: Option<ClassificationRulePrefill>,
}

impl fmt::Debug for RuleEditorSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuleEditorSession")
            .field("mode", &self.mode)
            .field("load_state", &self.load_state)
            .field("text", &"[redacted]")
            .field("dirty", &self.dirty)
            .field("validation", &self.validation)
            .field("preview", &self.preview)
            .field("preview_range", &self.preview_range)
            .field("saving", &self.saving)
            .field("leave_confirm", &self.leave_confirm)
            .finish_non_exhaustive()
    }
}

impl RuleEditorSession {
    /// Current editable TOML buffer.
    #[must_use]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Current rule-set key targeted by this editing session.
    #[must_use]
    pub(crate) fn key(&self) -> &str {
        match &self.mode {
            RuleEditorMode::EditExisting { key, .. } | RuleEditorMode::CreateNew { key, .. } => {
                key.as_str()
            }
        }
    }

    /// Existing set a prefilled rule is being appended to; `None` when it starts a new set or the
    /// session has no prefilled rule.
    #[must_use]
    pub(crate) fn append_target(&self) -> Option<&str> {
        match (&self.mode, &self.prefill) {
            (RuleEditorMode::EditExisting { key, .. }, Some(_)) => Some(key.as_str()),
            _ => None,
        }
    }

    /// Replaces the buffer with exported text, re-appending the prefilled rule as an unsaved edit.
    pub(super) fn load_exported(&mut self, text: String) {
        self.text = match &self.prefill {
            Some(prefill) => append_prefilled_classification_rule(&text, prefill),
            None => text.clone(),
        };
        self.dirty = if self.text == text {
            DirtyState::Clean
        } else {
            DirtyState::Dirty
        };
        self.saved_text = text;
    }

    /// Expected base version sent in validate, preview, and edit requests (`0` for new sets).
    #[must_use]
    pub(crate) const fn base_version(&self) -> u32 {
        match &self.mode {
            RuleEditorMode::EditExisting { base_version, .. } => *base_version,
            RuleEditorMode::CreateNew { .. } => 0,
        }
    }

    /// Whether the session's key is valid for issuing server validate/preview/save calls.
    #[must_use]
    pub(super) fn has_valid_key(&self) -> bool {
        match &self.mode {
            RuleEditorMode::EditExisting { .. } => true,
            RuleEditorMode::CreateNew { key, key_error, .. } => {
                key_error.is_none() && validate_new_set_key(key, None).is_ok()
            }
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct RuleBuffer {
    pub(super) session: Option<RuleEditorSession>,
    pub(super) stale_notice: Option<StaleNotice>,
    pub(super) buffer_generation: EditorGeneration,
    pub(super) preview_generation: EditorGeneration,
}

impl RuleBuffer {
    /// Updates the new rule-set key in create mode, validates it, refreshes auto-synced templates,
    /// and schedules debounced server validation when valid.
    #[must_use]
    pub(super) fn set_new_key(
        &mut self,
        raw_key: String,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        let Some(session) = &mut self.session else {
            return RuleEditorEffect::None;
        };
        if session.saving == MutationActivity::Busy {
            return RuleEditorEffect::None;
        }
        let RuleEditorMode::CreateNew {
            key,
            kind,
            parent,
            key_error,
            template_sync,
            template_source,
        } = &mut session.mode
        else {
            return RuleEditorEffect::None;
        };
        if *key == raw_key {
            return RuleEditorEffect::None;
        }
        *key = raw_key;
        *key_error = validate_new_set_key(key, tree).err();
        if *template_sync == TemplateSync::Auto {
            session.text = rebuild_create_template(key, *kind, parent.as_deref(), template_source);
        }
        session.dirty = DirtyState::Dirty;
        self.stale_notice = None;
        session.save_error = None;
        session.preview = PreviewState::Idle;
        session.preview_range = None;
        session.leave_confirm = LeaveConfirmation::Idle;
        self.buffer_generation = self.buffer_generation.next();
        self.preview_generation = self.preview_generation.next();
        if key_error.is_none() {
            session.validation = ValidationState::Debouncing;
            RuleEditorEffect::ScheduleValidate {
                generation: self.buffer_generation,
            }
        } else {
            session.validation = ValidationState::Idle;
            RuleEditorEffect::None
        }
    }

    /// Changes the rule family in create mode, updating the parent selection and auto-synced
    /// template to match `kind`.
    #[must_use]
    pub(super) fn set_new_kind(
        &mut self,
        new_kind: wire::rules::AuthoredRuleKind,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        let Some(session) = &mut self.session else {
            return RuleEditorEffect::None;
        };
        if session.saving == MutationActivity::Busy {
            return RuleEditorEffect::None;
        }
        let RuleEditorMode::CreateNew {
            key,
            kind,
            parent,
            key_error,
            template_sync,
            template_source,
        } = &mut session.mode
        else {
            return RuleEditorEffect::None;
        };
        if *kind == new_kind {
            return RuleEditorEffect::None;
        }
        *kind = new_kind;
        *template_source = CreateTemplateSource::Default;
        let parent_still_valid = parent.as_deref().is_some_and(|parent_key| {
            tree.is_some_and(|loaded| {
                loaded
                    .find(parent_key)
                    .is_some_and(|node| node.kind == new_kind)
            })
        });
        if !parent_still_valid {
            *parent = default_parent_for_kind(tree, new_kind);
        }
        if *template_sync == TemplateSync::Auto {
            session.text = template_for_kind(key, *kind, parent.as_deref());
        }
        session.dirty = DirtyState::Dirty;
        self.stale_notice = None;
        session.save_error = None;
        session.preview = PreviewState::Idle;
        session.preview_range = None;
        session.leave_confirm = LeaveConfirmation::Idle;
        self.buffer_generation = self.buffer_generation.next();
        self.preview_generation = self.preview_generation.next();
        if key_error.is_none() && validate_new_set_key(key, tree).is_ok() {
            session.validation = ValidationState::Debouncing;
            RuleEditorEffect::ScheduleValidate {
                generation: self.buffer_generation,
            }
        } else {
            session.validation = ValidationState::Idle;
            RuleEditorEffect::None
        }
    }

    /// Selects a parent rule set (or `None` for a root set) in create mode, limited to valid
    /// parents of the same rule family.
    #[must_use]
    pub(super) fn set_new_parent(
        &mut self,
        new_parent: Option<String>,
        tree: Option<&RuleTree>,
    ) -> RuleEditorEffect {
        let Some(session) = &mut self.session else {
            return RuleEditorEffect::None;
        };
        if session.saving == MutationActivity::Busy {
            return RuleEditorEffect::None;
        }
        let RuleEditorMode::CreateNew {
            key,
            kind,
            parent,
            key_error,
            template_sync,
            template_source,
        } = &mut session.mode
        else {
            return RuleEditorEffect::None;
        };
        if let Some(candidate) = new_parent.as_deref()
            && !tree.is_some_and(|loaded| {
                loaded
                    .find(candidate)
                    .is_some_and(|node| node.kind == *kind)
            })
        {
            return RuleEditorEffect::None;
        }
        if *parent == new_parent {
            return RuleEditorEffect::None;
        }
        *parent = new_parent;
        if *template_sync == TemplateSync::Auto {
            session.text = rebuild_create_template(key, *kind, parent.as_deref(), template_source);
        }
        session.dirty = DirtyState::Dirty;
        self.stale_notice = None;
        session.save_error = None;
        session.preview = PreviewState::Idle;
        session.preview_range = None;
        session.leave_confirm = LeaveConfirmation::Idle;
        self.buffer_generation = self.buffer_generation.next();
        self.preview_generation = self.preview_generation.next();
        if key_error.is_none() && validate_new_set_key(key, tree).is_ok() {
            session.validation = ValidationState::Debouncing;
            RuleEditorEffect::ScheduleValidate {
                generation: self.buffer_generation,
            }
        } else {
            session.validation = ValidationState::Idle;
            RuleEditorEffect::None
        }
    }

    /// Updates the editable rule-set text buffer and schedules a debounced validation.
    #[must_use]
    pub(super) fn set_text(&mut self, text: String) -> RuleEditorEffect {
        let Some(session) = &mut self.session else {
            return RuleEditorEffect::None;
        };
        if !matches!(session.load_state, EditorLoadState::Ready)
            || session.saving == MutationActivity::Busy
        {
            return RuleEditorEffect::None;
        }
        if session.text == text {
            return RuleEditorEffect::None;
        }
        session.text = text;
        match &mut session.mode {
            RuleEditorMode::EditExisting { .. } => {
                session.dirty = if session.text == session.saved_text {
                    DirtyState::Clean
                } else {
                    DirtyState::Dirty
                };
            }
            RuleEditorMode::CreateNew { template_sync, .. } => {
                *template_sync = TemplateSync::Manual;
                session.dirty = DirtyState::Dirty;
            }
        }
        session.save_error = None;
        session.preview = PreviewState::Idle;
        session.preview_range = None;
        session.leave_confirm = LeaveConfirmation::Idle;
        self.buffer_generation = self.buffer_generation.next();
        self.preview_generation = self.preview_generation.next();
        if self.stale_notice.is_some() || !session.has_valid_key() {
            session.validation = ValidationState::Idle;
            return RuleEditorEffect::None;
        }
        session.validation = ValidationState::Debouncing;
        RuleEditorEffect::ScheduleValidate {
            generation: self.buffer_generation,
        }
    }

    /// Fires `rules_text.validate` when the debounce timer for `generation` matures.
    #[must_use]
    pub(super) fn trigger_validate(&mut self, generation: EditorGeneration) -> RuleEditorEffect {
        if !self.buffer_generation.accepts(generation) {
            return RuleEditorEffect::None;
        }
        let Some(session) = &mut self.session else {
            return RuleEditorEffect::None;
        };
        if !matches!(session.load_state, EditorLoadState::Ready)
            || self.stale_notice.is_some()
            || !session.has_valid_key()
        {
            return RuleEditorEffect::None;
        }
        session.validation = ValidationState::Validating;
        RuleEditorEffect::Validate {
            request: wire::rules::RulesTextValidateRequest {
                key: session.key().to_owned(),
                base_version: session.base_version(),
                text: session.text.clone(),
            },
            generation,
        }
    }

    /// Applies the result of `rules_text.validate`, ignoring responses for older buffer generations.
    pub(super) fn apply_validation_finished(
        &mut self,
        generation: EditorGeneration,
        result: Result<wire::rules::RulesTextValidateResponse, LoadDataError>,
    ) {
        if !self.buffer_generation.accepts(generation) {
            return;
        }
        let Some(session) = &mut self.session else {
            return;
        };
        match result {
            Ok(response) => {
                if response.valid && response.diagnostics.is_empty() {
                    session.validation = ValidationState::Valid;
                } else {
                    session.validation = ValidationState::Invalid {
                        diagnostics: response.diagnostics,
                        truncated: response.truncated,
                    };
                }
            }
            Err(error) => match error.code() {
                LoadDataErrorCode::Protocol(ErrorKind::RuleSetStale {
                    current_version, ..
                }) => {
                    self.stale_notice = Some(StaleNotice {
                        current_version: current_version.0,
                    });
                    session.validation = ValidationState::Failed(error);
                }
                LoadDataErrorCode::Protocol(ErrorKind::RuleValidationFailed {
                    diagnostics,
                    truncated,
                }) => {
                    session.validation = ValidationState::Invalid {
                        diagnostics,
                        truncated,
                    };
                }
                _ => {
                    session.validation = ValidationState::Failed(error);
                }
            },
        }
    }

    /// Whether the 7-day preview action is currently enabled (only after a clean validate).
    #[must_use]
    pub(super) fn can_preview(&self) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        matches!(session.load_state, EditorLoadState::Ready)
            && matches!(session.validation, ValidationState::Valid)
            && self.stale_notice.is_none()
            && session.saving == MutationActivity::Idle
            && !matches!(session.preview, PreviewState::Loading(_))
            && session.has_valid_key()
    }

    /// Requests a 7-day `rules.preview` for the current validated draft.
    #[must_use]
    pub(super) fn request_preview(&mut self, today: LocalDate) -> RuleEditorEffect {
        if !self.can_preview() {
            return RuleEditorEffect::None;
        }
        let Some((start_date, end_date)) = preview_last_seven_days(today) else {
            return RuleEditorEffect::None;
        };
        let Some(session) = &mut self.session else {
            return RuleEditorEffect::None;
        };
        self.preview_generation = self.preview_generation.next();
        session.preview = PreviewState::Loading(LoadProgress::Waiting);
        session.preview_range = Some((start_date, end_date));
        let edit = wire::rules::RuleSetsEditRequest {
            key: session.key().to_owned(),
            base_version: session.base_version(),
            text: session.text.clone(),
        };
        RuleEditorEffect::Preview {
            request: wire::rules::RulesPreviewRequest {
                mutation: wire::rules::RulePreviewMutation::Edit(edit),
                start_date,
                end_date,
            },
            buffer_generation: self.buffer_generation,
            preview_generation: self.preview_generation,
        }
    }

    /// Records per-day progress for an in-flight `rules.preview` request, dropping updates from
    /// older buffers or superseded preview generations.
    pub(super) fn apply_preview_progress(
        &mut self,
        buffer_generation: EditorGeneration,
        preview_generation: EditorGeneration,
        progress: QueryProgress,
    ) -> ProgressUpdate {
        if !self.buffer_generation.accepts(buffer_generation)
            || !self.preview_generation.accepts(preview_generation)
        {
            return ProgressUpdate::Ignored;
        }
        let Some(session) = &mut self.session else {
            return ProgressUpdate::Ignored;
        };
        let PreviewState::Loading(load_progress) = &mut session.preview else {
            return ProgressUpdate::Ignored;
        };
        load_progress.record(progress);
        ProgressUpdate::Applied
    }

    /// Applies the result of `rules.preview`, dropping responses from older buffers or requests.
    pub(super) fn apply_preview_finished(
        &mut self,
        buffer_generation: EditorGeneration,
        preview_generation: EditorGeneration,
        result: Result<wire::rules::RulesPreviewResponse, LoadDataError>,
    ) {
        if !self.buffer_generation.accepts(buffer_generation)
            || !self.preview_generation.accepts(preview_generation)
        {
            return;
        }
        let Some(session) = &mut self.session else {
            return;
        };
        match result {
            Ok(response) => {
                session.preview = PreviewState::Ready(response.into());
            }
            Err(error) => {
                if let LoadDataErrorCode::Protocol(ErrorKind::RuleSetStale {
                    current_version,
                    ..
                }) = error.code()
                {
                    self.stale_notice = Some(StaleNotice {
                        current_version: current_version.0,
                    });
                }
                session.preview = PreviewState::Failed(error);
            }
        }
    }
}
