//! Unclassified queue view model: last-7-logical-days `query.unclassified` state machine,
//! group-by toggle (application / document), debounced search, generation gating, `WorkEntity`
//! visibility mapping (including hidden entities), and prefilled classification rule templates.

use std::fmt;
#[cfg(windows)]
use std::time::Duration;

use jiff::ToSpan as _;
use quartz_schema::{self as wire, topic::LocalDate};
use snafu::Snafu;

use crate::{
    model::{
        AppInfo, LoadProgress, ProgressUpdate,
        rule_editor::{ClassificationRulePrefill, PrefilledCondition},
        rules::LoadState,
    },
    request::LoadDataError,
};

/// How many logical days, ending on the anchor day, the unclassified queue covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum UnclassifiedSpan {
    /// Only the anchor day.
    #[default]
    Day,
    /// The anchor day and the 6 days before it.
    Week,
    /// The anchor day and the 29 days before it.
    Month,
}
impl UnclassifiedSpan {
    const fn days(self) -> i64 {
        match self {
            Self::Day => 1,
            Self::Week => 7,
            Self::Month => 30,
        }
    }
}
/// Delay before firing `query.unclassified` after typing in the search box or receiving a day
/// change notification.
#[cfg(windows)]
pub(crate) const UNCLASSIFIED_DEBOUNCE_DELAY: Duration = Duration::from_millis(350);

crate::model::generation::define_generation! {
    /// Monotonic generation counter for dropping late `query.unclassified` responses.
    pub(crate) struct UnclassifiedGeneration;
}

/// Computes the half-open `[start_date, end_date)` range covering `span` logical days up to and
/// including `last_day`.
#[must_use]
pub(crate) fn unclassified_range(
    last_day: LocalDate,
    span: UnclassifiedSpan,
) -> Option<(LocalDate, LocalDate)> {
    let start_date = last_day.checked_sub((span.days() - 1).days()).ok()?;
    let end_date = last_day.tomorrow().ok()?;
    Some((start_date, end_date))
}

/// Client-side validation failure for the unclassified search input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
pub(crate) enum ValidateUnclassifiedSearchError {
    #[snafu(display("unclassified search exceeds the maximum length"))]
    TooLong,
}

/// Language-independent primary display label for a [`wire::query::WorkEntity`], preserving privacy
/// redactions without synthesizing hidden fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UnclassifiedEntityLabel {
    Visible(String),
    LocalFile,
    HiddenApp,
    HiddenDocument,
}

/// Whether an unclassified row represents an application, document, or website.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnclassifiedEntityKind {
    App,
    Document,
    Website,
}

/// One sorted row in the unclassified queue.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct UnclassifiedRow {
    pub(crate) app_id: Option<wire::query::ApplicationId>,
    pub(crate) kind: UnclassifiedEntityKind,
    pub(crate) label: UnclassifiedEntityLabel,
    pub(crate) secondary: Option<String>,
    pub(crate) active_ms: i64,
    pub(crate) prefill: Option<ClassificationRulePrefill>,
}

impl fmt::Debug for UnclassifiedRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UnclassifiedRow")
            .field("kind", &self.kind)
            .field("active_ms", &self.active_ms)
            .field("has_prefill", &self.prefill.is_some())
            .finish_non_exhaustive()
    }
}

impl UnclassifiedRow {
    /// Maps one protocol [`wire::query::UnclassifiedItem`] while respecting `WorkEntity` visibility
    /// fields exactly as returned.
    #[must_use]
    pub(crate) fn from_protocol(item: wire::query::UnclassifiedItem) -> Self {
        let app_id = match &item.entity {
            wire::query::WorkEntity::App { id, .. } => Some(*id),
            wire::query::WorkEntity::Document { .. } | wire::query::WorkEntity::Website { .. } => {
                None
            }
        };
        let prefill = prefill_from_work_entity(&item.entity);
        let (kind, label, secondary) = match item.entity {
            wire::query::WorkEntity::App {
                exe_name,
                display_name,
                ..
            } => {
                let visible_display = (!display_name.trim().is_empty()).then_some(display_name);
                let visible_exe = exe_name.filter(|name| !name.trim().is_empty());
                match (visible_display, visible_exe) {
                    (Some(display), Some(exe)) => {
                        let secondary = (exe != display).then_some(exe);
                        (
                            UnclassifiedEntityKind::App,
                            UnclassifiedEntityLabel::Visible(display),
                            secondary,
                        )
                    }
                    (Some(display), None) => (
                        UnclassifiedEntityKind::App,
                        UnclassifiedEntityLabel::Visible(display),
                        None,
                    ),
                    (None, Some(exe)) => (
                        UnclassifiedEntityKind::App,
                        UnclassifiedEntityLabel::Visible(exe),
                        None,
                    ),
                    (None, None) => (
                        UnclassifiedEntityKind::App,
                        UnclassifiedEntityLabel::HiddenApp,
                        None,
                    ),
                }
            }
            wire::query::WorkEntity::Document {
                document,
                project,
                profile,
                ..
            } => {
                let mut meta_parts = Vec::new();
                if let Some(proj) = project.filter(|value| !value.trim().is_empty()) {
                    meta_parts.push(proj);
                }
                if let Some(prof) = profile.filter(|value| !value.trim().is_empty()) {
                    meta_parts.push(prof);
                }
                let secondary = (!meta_parts.is_empty()).then(|| meta_parts.join(" · "));
                let label = if document.trim().is_empty() {
                    UnclassifiedEntityLabel::HiddenDocument
                } else {
                    UnclassifiedEntityLabel::Visible(document)
                };
                (UnclassifiedEntityKind::Document, label, secondary)
            }
            wire::query::WorkEntity::Website { domain } => {
                let label = if domain == wire::browser::LOCAL_FILE_BROWSER_DOMAIN {
                    UnclassifiedEntityLabel::LocalFile
                } else {
                    UnclassifiedEntityLabel::Visible(domain)
                };
                (UnclassifiedEntityKind::Website, label, None)
            }
        };

        Self {
            app_id,
            kind,
            label,
            secondary,
            active_ms: item.active_ms,
            prefill,
        }
    }
}

pub(crate) fn real_domain(domain: &str) -> Option<&str> {
    (!domain.trim().is_empty()
        && !matches!(
            domain,
            wire::browser::INTERNAL_BROWSER_DOMAIN | wire::browser::LOCAL_FILE_BROWSER_DOMAIN
        ))
    .then_some(domain)
}

pub(crate) fn prefill_for_website(domain: &str) -> Option<ClassificationRulePrefill> {
    if domain == wire::browser::LOCAL_FILE_BROWSER_DOMAIN {
        return Some(ClassificationRulePrefill {
            slug_hint: "local-file".to_owned(),
            rule_label: wire::browser::LOCAL_FILE_BROWSER_DOMAIN.to_owned(),
            conditions: vec![PrefilledCondition {
                field: "web.kind",
                op: "equals",
                value: wire::WebPageKind::LocalFile.as_str().to_owned(),
            }],
        });
    }
    prefill_for_domain(domain)
}

pub(crate) fn prefill_for_domain(domain: &str) -> Option<ClassificationRulePrefill> {
    let domain = real_domain(domain)?;
    Some(ClassificationRulePrefill {
        slug_hint: domain.to_owned(),
        rule_label: domain.to_owned(),
        conditions: vec![PrefilledCondition {
            field: "web.domain",
            op: "domain_suffix",
            value: domain.to_owned(),
        }],
    })
}

/// Prefills an `app.exe_name` rule, or an `app.display_name` rule when the exe name is hidden.
pub(crate) fn prefill_for_app(
    exe_name: Option<&str>,
    display_name: &str,
) -> Option<ClassificationRulePrefill> {
    let visible_exe = exe_name.filter(|name| !name.trim().is_empty());
    let visible_display = (!display_name.trim().is_empty()).then_some(display_name);
    if let Some(exe) = visible_exe {
        let slug_hint = exe
            .strip_suffix(".exe")
            .or_else(|| exe.strip_suffix(".EXE"))
            .unwrap_or(exe)
            .to_owned();
        return Some(ClassificationRulePrefill {
            slug_hint,
            rule_label: visible_display.unwrap_or(exe).to_owned(),
            conditions: vec![PrefilledCondition {
                field: "app.exe_name",
                op: "equals",
                value: exe.to_owned(),
            }],
        });
    }
    let display = visible_display?;
    Some(ClassificationRulePrefill {
        slug_hint: display.to_owned(),
        rule_label: display.to_owned(),
        conditions: vec![PrefilledCondition {
            field: "app.display_name",
            op: "equals",
            value: display.to_owned(),
        }],
    })
}

/// Prefills a rule for a timeline segment: its real website domain when it has one, else its app.
pub(crate) fn prefill_for_segment(
    domain: Option<&str>,
    app: &AppInfo,
) -> Option<ClassificationRulePrefill> {
    domain
        .and_then(prefill_for_domain)
        .or_else(|| prefill_for_app(Some(&app.exe), &app.name))
}

/// Builds a prefilled classification rule template input from a visible [`wire::query::WorkEntity`], or
/// `None` when every matchable field is hidden or empty.
#[must_use]
pub(crate) fn prefill_from_work_entity(
    entity: &wire::query::WorkEntity,
) -> Option<ClassificationRulePrefill> {
    match entity {
        wire::query::WorkEntity::Website { domain } => prefill_for_website(domain),
        wire::query::WorkEntity::App {
            exe_name,
            display_name,
            ..
        } => prefill_for_app(exe_name.as_deref(), display_name),
        wire::query::WorkEntity::Document {
            document,
            project,
            profile,
            ..
        } => {
            if document.trim().is_empty() {
                return None;
            }
            let mut conditions = vec![PrefilledCondition {
                field: "doc.document",
                op: "equals",
                value: document.clone(),
            }];
            if let Some(proj) = project.as_deref().filter(|value| !value.trim().is_empty()) {
                conditions.push(PrefilledCondition {
                    field: "doc.project",
                    op: "equals",
                    value: proj.to_owned(),
                });
            }
            if let Some(prof) = profile.as_deref().filter(|value| !value.trim().is_empty()) {
                conditions.push(PrefilledCondition {
                    field: "doc.profile",
                    op: "equals",
                    value: prof.to_owned(),
                });
            }
            Some(ClassificationRulePrefill {
                slug_hint: document.clone(),
                rule_label: document.clone(),
                conditions,
            })
        }
    }
}

/// Loaded unclassified queue snapshot sorted by `active_ms` descending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnclassifiedList {
    pub(crate) items: Vec<UnclassifiedRow>,
    pub(crate) truncated: bool,
}

impl UnclassifiedList {
    /// Maps a `query.unclassified` response into a list guaranteed to be sorted by `active_ms`
    /// descending while preserving core tie-breaking order.
    #[must_use]
    pub(crate) fn from_protocol(response: wire::query::QueryUnclassifiedResponse) -> Self {
        let mut items: Vec<UnclassifiedRow> = response
            .items
            .into_iter()
            .map(UnclassifiedRow::from_protocol)
            .collect();
        items.sort_by_key(|item| std::cmp::Reverse(item.active_ms));
        Self {
            items,
            truncated: response.truncated,
        }
    }
}

/// Whether the queue has a current response or should refresh next time it becomes visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum QueueFreshness {
    #[default]
    Unloaded,
    Fresh,
    Stale,
}

/// Side effect emitted by [`UnclassifiedQueue`] transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UnclassifiedEffect {
    None,
    ScheduleQuery {
        generation: UnclassifiedGeneration,
    },
    Query {
        request: wire::query::QueryUnclassifiedRequest,
        range: (LocalDate, LocalDate),
        generation: UnclassifiedGeneration,
    },
}

/// State machine for the Rules page "Unclassified" tab.
pub(crate) struct UnclassifiedQueue {
    group_by: wire::query::UnclassifiedGroupBy,
    search_text: String,
    search_error: Option<ValidateUnclassifiedSearchError>,
    state: LoadState<UnclassifiedList>,
    progress: LoadProgress,
    partial: Option<UnclassifiedList>,
    loaded_range: Option<(LocalDate, LocalDate)>,
    freshness: QueueFreshness,
    generation: UnclassifiedGeneration,
    span: UnclassifiedSpan,
    /// Last covered day when it is not the current logical day, such as a day opened from Today.
    anchor: Option<LocalDate>,
}

impl fmt::Debug for UnclassifiedQueue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UnclassifiedQueue")
            .field("group_by", &self.group_by)
            .field("has_search", &!self.search_text.trim().is_empty())
            .field("search_error", &self.search_error)
            .field("progress", &self.progress)
            .field("loaded_range", &self.loaded_range)
            .field("freshness", &self.freshness)
            .field("generation", &self.generation)
            .field("span", &self.span)
            .field("anchor", &self.anchor)
            .finish_non_exhaustive()
    }
}

impl Default for UnclassifiedQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl UnclassifiedQueue {
    /// Creates an unloaded unclassified queue defaulted to grouping by application.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            group_by: wire::query::UnclassifiedGroupBy::App,
            search_text: String::new(),
            search_error: None,
            state: LoadState::Loading,
            progress: LoadProgress::Waiting,
            partial: None,
            loaded_range: None,
            freshness: QueueFreshness::Unloaded,
            generation: UnclassifiedGeneration::default(),
            span: UnclassifiedSpan::Day,
            anchor: None,
        }
    }

    /// Selected number of covered days.
    #[must_use]
    pub(crate) const fn span(&self) -> UnclassifiedSpan {
        self.span
    }

    /// Range the next query covers: `span` days ending on the anchor day, or on `today`.
    #[must_use]
    pub(crate) fn range(&self, today: LocalDate) -> Option<(LocalDate, LocalDate)> {
        unclassified_range(self.anchor.unwrap_or(today), self.span)
    }

    /// Rows aggregated so far for the current loading generation.
    pub(crate) fn partial(&self) -> Option<&UnclassifiedList> {
        self.partial.as_ref()
    }

    /// Active grouping mode.
    #[must_use]
    pub(crate) const fn group_by(&self) -> wire::query::UnclassifiedGroupBy {
        self.group_by
    }

    /// Current raw search box text.
    #[cfg(windows)]
    #[must_use]
    pub(crate) fn search_text(&self) -> &str {
        &self.search_text
    }

    /// Whether a non-empty search filter is active.
    #[cfg(windows)]
    #[must_use]
    pub(crate) fn has_search_filter(&self) -> bool {
        !self.search_text.trim().is_empty()
    }

    /// Client-side search validation error, if the query exceeds protocol bounds.
    #[must_use]
    pub(crate) const fn search_error(&self) -> Option<ValidateUnclassifiedSearchError> {
        self.search_error
    }

    /// Current load state of the queue.
    #[must_use]
    pub(crate) const fn state(&self) -> &LoadState<UnclassifiedList> {
        &self.state
    }

    /// Current per-day loading progress of the active unclassified query.
    #[must_use]
    pub(crate) const fn progress(&self) -> LoadProgress {
        self.progress
    }

    /// Currently loaded or active logical range.
    #[cfg(windows)]
    #[must_use]
    pub(crate) const fn loaded_range(&self) -> Option<(LocalDate, LocalDate)> {
        self.loaded_range
    }

    /// Starts or refreshes the queue when the Unclassified tab is opened.
    #[must_use]
    pub(crate) fn open(&mut self, today: LocalDate) -> UnclassifiedEffect {
        self.reload(today)
    }

    /// Opens the queue on a single day, such as the day shown on Today.
    #[must_use]
    pub(crate) fn open_for_day(&mut self, day: LocalDate, today: LocalDate) -> UnclassifiedEffect {
        self.anchor = (day != today).then_some(day);
        self.span = UnclassifiedSpan::Day;
        self.reload(today)
    }

    /// Changes how many days ending on the anchor day are covered and reloads.
    #[must_use]
    pub(crate) fn set_span(
        &mut self,
        span: UnclassifiedSpan,
        today: LocalDate,
    ) -> UnclassifiedEffect {
        if self.span == span {
            return UnclassifiedEffect::None;
        }
        self.span = span;
        self.reload(today)
    }

    /// Forces a fresh `query.unclassified` request for the selected range.
    #[must_use]
    pub(crate) fn reload(&mut self, today: LocalDate) -> UnclassifiedEffect {
        if self.search_error.is_some() {
            return UnclassifiedEffect::None;
        }
        self.issue_query(today)
    }

    /// Switches between grouping by application and document, issuing a new request and
    /// invalidating any in-flight response for the previous grouping.
    #[must_use]
    pub(crate) fn set_group_by(
        &mut self,
        group_by: wire::query::UnclassifiedGroupBy,
        today: LocalDate,
    ) -> UnclassifiedEffect {
        if self.group_by == group_by {
            return UnclassifiedEffect::None;
        }
        self.group_by = group_by;
        if self.search_error.is_some() {
            self.generation = self.generation.next();
            self.progress = LoadProgress::Waiting;
            self.partial = None;
            return UnclassifiedEffect::None;
        }
        self.issue_query(today)
    }

    /// Updates the search text and schedules a debounced `query.unclassified` request when within
    /// protocol scalar limits.
    #[must_use]
    pub(crate) fn set_search(&mut self, raw: String) -> UnclassifiedEffect {
        if self.search_text == raw {
            return UnclassifiedEffect::None;
        }
        self.search_text = raw;
        self.generation = self.generation.next();
        self.progress = LoadProgress::Waiting;
        self.partial = None;
        if self.search_text.trim().chars().count() > wire::query::UNCLASSIFIED_MAX_SEARCH_SCALARS {
            self.search_error = Some(ValidateUnclassifiedSearchError::TooLong);
            return UnclassifiedEffect::None;
        }
        self.search_error = None;
        UnclassifiedEffect::ScheduleQuery {
            generation: self.generation,
        }
    }

    /// Executes the debounced query if `generation` is still current.
    #[must_use]
    pub(crate) fn trigger_debounced_query(
        &mut self,
        generation: UnclassifiedGeneration,
        today: LocalDate,
    ) -> UnclassifiedEffect {
        if !self.generation.accepts(generation) || self.search_error.is_some() {
            return UnclassifiedEffect::None;
        }
        let Some((start_date, end_date)) = self.range(today) else {
            return UnclassifiedEffect::None;
        };
        let request = self.build_request(start_date, end_date);
        self.state = LoadState::Loading;
        self.progress = LoadProgress::Waiting;
        self.partial = None;
        self.loaded_range = Some((start_date, end_date));
        UnclassifiedEffect::Query {
            request,
            range: (start_date, end_date),
            generation,
        }
    }

    /// Records per-day progress for an in-flight `query.unclassified` request, dropping updates
    /// from superseded generations or after loading has finished.
    pub(crate) fn apply_progress(
        &mut self,
        generation: UnclassifiedGeneration,
        mut progress: quartz_protocol::Progress,
    ) -> ProgressUpdate {
        if !self.generation.accepts(generation) || !matches!(self.state, LoadState::Loading) {
            return ProgressUpdate::Ignored;
        }
        if let Some(page) = progress.unclassified.take() {
            self.partial = Some(UnclassifiedList::from_protocol(*page));
        }
        self.progress.record(progress.into());
        ProgressUpdate::Applied
    }

    /// Applies the outcome of `query.unclassified`, dropping responses from older generations.
    pub(crate) fn apply_loaded(
        &mut self,
        generation: UnclassifiedGeneration,
        range: (LocalDate, LocalDate),
        result: Result<wire::query::QueryUnclassifiedResponse, LoadDataError>,
    ) {
        if !self.generation.accepts(generation) {
            return;
        }
        self.progress = LoadProgress::Waiting;
        self.partial = None;
        match result {
            Ok(response) => {
                self.loaded_range = Some(range);
                self.freshness = QueueFreshness::Fresh;
                self.state = LoadState::Ready(UnclassifiedList::from_protocol(response));
            }
            Err(LoadDataError::Stale) => {
                self.freshness = QueueFreshness::Stale;
                self.state = LoadState::Stale;
            }
            Err(error) => {
                self.freshness = QueueFreshness::Stale;
                self.state = LoadState::Failed(error);
            }
        }
    }

    /// Marks the queue stale after rule mutations so it refreshes when visible or next opened.
    #[cfg(windows)]
    pub(crate) fn mark_stale(&mut self) {
        if self.freshness == QueueFreshness::Fresh {
            self.freshness = QueueFreshness::Stale;
        }
    }

    /// Schedules a coalesced refresh when a `day` topic event touches any covered logical date.
    #[must_use]
    pub(crate) fn on_day_changed(
        &mut self,
        changed_date: LocalDate,
        today: LocalDate,
    ) -> UnclassifiedEffect {
        if self.search_error.is_some() {
            return UnclassifiedEffect::None;
        }
        let covered = self.loaded_range.or_else(|| self.range(today));
        let Some((start_date, end_date)) = covered else {
            return UnclassifiedEffect::None;
        };
        if changed_date < start_date || changed_date >= end_date {
            return UnclassifiedEffect::None;
        }
        self.freshness = QueueFreshness::Stale;
        self.generation = self.generation.next();
        self.progress = LoadProgress::Waiting;
        self.partial = None;
        UnclassifiedEffect::ScheduleQuery {
            generation: self.generation,
        }
    }

    fn issue_query(&mut self, today: LocalDate) -> UnclassifiedEffect {
        let Some((start_date, end_date)) = self.range(today) else {
            return UnclassifiedEffect::None;
        };
        self.generation = self.generation.next();
        self.state = LoadState::Loading;
        self.progress = LoadProgress::Waiting;
        self.partial = None;
        self.loaded_range = Some((start_date, end_date));
        UnclassifiedEffect::Query {
            request: self.build_request(start_date, end_date),
            range: (start_date, end_date),
            generation: self.generation,
        }
    }

    fn build_request(
        &self,
        start_date: LocalDate,
        end_date: LocalDate,
    ) -> wire::query::QueryUnclassifiedRequest {
        let trimmed = self.search_text.trim();
        let search = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        wire::query::QueryUnclassifiedRequest {
            start_date,
            end_date,
            group_by: self.group_by,
            search,
        }
    }
}

#[cfg(test)]
mod tests;
