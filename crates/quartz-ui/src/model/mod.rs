//! View models mapped from core responses or preview fixtures. They do not depend on GPUI,
//! the database, or rule evaluation.

pub(crate) mod annotation_editor;
mod application;
pub(crate) mod categories;
mod category;
mod day;
mod details;
mod generation;
pub(crate) mod live_details;
mod palette;
#[cfg(any(test, feature = "preview"))]
pub(crate) mod preview;
mod progress;
mod ranking;
pub(crate) mod rule_editor;
pub(crate) mod rule_import;
pub(crate) mod rules;
mod segment;
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "view models are consumed by the Windows UI")
)]
pub(crate) mod selfreg;
pub(crate) mod settings;
mod state;
mod summary;
mod time;
mod track;
pub(crate) mod unclassified;
pub(crate) mod week;

#[cfg(windows)]
pub(crate) use annotation_editor::{
    AnnotationCategoryDisplay, AnnotationDraft, AnnotationEditor, AnnotationEditorEffect,
    AnnotationEditorMode, AnnotationList, AnnotationWriteNotice, DayTimeContext,
    DeleteConfirmState, EndpointBoundary, EndpointRole, FoldChoice, OutsideDayHint,
    SavedAnnotationRow, TodayPanelTab, ValidateAnnotationDraftError, ValidateAnnotationTimeError,
    format_note_excerpt, resolve_annotation_category,
};
pub(crate) use application::{AppId, AppInfo, Glyph};
pub(crate) use category::{BuiltinCategory, Category, CategoryId, CategoryName, Tendency};
#[cfg(windows)]
pub(crate) use day::PendingAwaySpan;
#[cfg(feature = "preview")]
pub(crate) use day::preview::EARLIER_DAYS;
#[cfg(any(test, feature = "preview"))]
pub(crate) use day::preview::{DayParts, EarlierDays};
pub(crate) use day::{Day, DaySource};
pub(crate) use details::DetailsSubject;
#[cfg(windows)]
pub(crate) use palette::PaletteSlotMap;
pub(crate) use palette::{CategoryColor, PaletteSlot};
#[cfg(all(windows, any(test, feature = "preview")))]
pub(crate) use preview::details::{BarDay, Details};
#[cfg(all(windows, any(test, feature = "preview")))]
pub(crate) use preview::rule::Explanation;
#[cfg(any(test, feature = "preview"))]
pub(crate) use preview::rule::RuleCondition;
#[cfg(any(test, feature = "preview"))]
pub(crate) use preview::rule::{Rule, RuleField, RuleId, RuleOperator};
pub(crate) use progress::{LoadProgress, ProgressUpdate, QueryProgress};
#[cfg(windows)]
pub(crate) use ranking::RankKey;
pub(crate) use ranking::{DocumentId, DocumentMeta, RankLabel, RankRow, RankingKind};
pub(crate) use rule_editor::DiagnosticCodeKind;
#[cfg(windows)]
pub(crate) use rule_editor::{
    ClassificationRulePrefill, EditorLoadState, LeaveConfirmation, LeaveDecision, LeaveTarget,
    PreviewState, RuleEditor, RuleEditorEffect, RuleEditorMode, RuleEditorSession, SaveOutcome,
    StaleNotice, VALIDATE_DEBOUNCE_DELAY, ValidateRuleSetKeyError, ValidationState,
    classification_append_targets, valid_parents_for_kind,
};
#[cfg(windows)]
pub(crate) use rule_import::{
    ExtractImportKeyError, ImportAction, ImportOutcome, ImportTarget, RuleImport, RuleImportEffect,
    RuleImportSession,
};
pub(crate) use rules::{
    ConditionItem, ConditionPolarity, EntryConditionSummary, PrivacyEffectSummary, RuleEntryLabel,
};
#[cfg(windows)]
pub(crate) use rules::{
    DeleteConfirmation, FlatTreeRow, LoadState, MutationActivity, NodeEnablement, RuleEntryDetail,
    RuleSetDetail, RuleSetEnablement, RuleTree, RuleTreeNode, RulesEffect, RulesKeyAction,
    RulesMutation, RulesPage, RulesTab, TreeDirection,
};
pub(crate) use segment::{ClassificationSource, Segment, SegmentId};
#[cfg(windows)]
pub(crate) use settings::{
    BrowserHostDisplayStatus, BrowserHostsLoadState, CompactNotice, CoreStatusLoadState,
    DataInfoLoadState, DataInfoView, DataOperation, DeleteNotice, DeleteRangeConfirm,
    GeneralSettingChange, MAX_DELETE_RANGE_DAYS, McpBinaryStatus, McpPrivacyConfirm,
    McpWriteConfirm, RetentionConfirm, RowVisibility, SaveActivity, SettingsEffect,
    SettingsLoadState, SettingsPage,
    SettingsValues, ValidateDeleteRangeError, browser_host_presentation,
    build_claude_desktop_config_json, max_deletable_date,
};
pub(crate) use state::{AwayLabel, ClockAnomaly, StateBlock, StateKind};
#[cfg(feature = "preview")]
pub(crate) use summary::CategoryTotal;
pub(crate) use summary::{DaySummary, HourlyBar, Share};
pub(crate) use time::{MILLIS_PER_SECOND, SECONDS_PER_MINUTE, TimeOfDay, TimeSpan};
#[cfg(windows)]
pub(crate) use track::Lane;
pub(crate) use track::MainBlock;
pub(crate) use unclassified::UnclassifiedEntityLabel;
#[cfg(windows)]
pub(crate) use unclassified::{
    UNCLASSIFIED_DEBOUNCE_DELAY, UnclassifiedEffect, UnclassifiedEntityKind, UnclassifiedList,
    UnclassifiedQueue, UnclassifiedRow, UnclassifiedSpan, ValidateUnclassifiedSearchError,
};
#[cfg(windows)]
pub(crate) use week::{
    PageVisibility, WEEK_DAY_COUNT, WeekData, WeekDay, WeekDayKind, WeekEffect, WeekLoadState,
    WeekPage, weekday_from_protocol,
};

#[cfg(test)]
pub(crate) mod fixture;

#[cfg(windows)]
pub(crate) use categories::{
    ArchiveConfirmation, ArchivedVisibility, CategoryEditorDraft, CategoryEditorMode, CategoryItem,
    CategoryMutation, CategoryOrigin, ReorderDirection, ValidateCategoryNameError,
};
pub(crate) use categories::{CategoryCatalog, ResolvedCategory};
