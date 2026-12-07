//! Indexed query facts and reusable daily buffers.

use super::sweep::Pipeline;
use crate::query::{
    classification::{ClassificationId, Classifier, ExtractedTitle},
    documents::DocumentIdentity,
    input::{FactId, InputRow, QueryAnnotation, QueryRange},
};
use quartz_domain::{
    capture::{GapReason, StopReason},
    domain_name::DomainName,
    facts::{ClockSegmentId, Foreground, SpanDuration},
    rules::WebPageKind,
};
use quartz_schema::query::CategoryRef;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
const RETAINED_DAILY_ROWS: usize = 4096;
const RETAINED_DAILY_ANNOTATIONS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Activity {
    Active,
    ActiveOverride(quartz_schema::annotations::AnnotationId),
    // 03 section 5.1 names this activity OfflineActivity.
    OfflineActivity(quartz_schema::annotations::AnnotationId),
    Idle,
    NoForeground,
    Excluded,
    Stopped { reasons: Vec<StopReason> },
    CoreOffline,
    Gap { reason: GapReason },
}
impl Activity {
    pub(in crate::query) fn is_captured_active(&self) -> bool {
        matches!(self, Self::Active | Self::ActiveOverride(_))
    }
    pub(in crate::query) fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Active | Self::ActiveOverride(_) | Self::OfflineActivity(_)
        )
    }
}
#[derive(Debug, Clone)]
pub(crate) enum CategorySource {
    Annotation(quartz_schema::annotations::AnnotationId),
    Rule(std::sync::Arc<quartz_domain::rules::ExplanationId>),
    Unclassified,
}
/// Identifies a fact within one daily arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct RowIndex(pub(super) usize);

/// Reads an index retained by the arena without borrowing the whole pipeline.
pub(super) fn fact(rows: &[ClassifiedInput], index: RowIndex) -> &ClassifiedInput {
    rows.get(index.0).expect("fact index belongs to this arena")
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ForegroundIndex(pub(super) RowIndex);
#[derive(Debug, Clone, Copy)]
pub(super) struct WebIndex(pub(super) RowIndex);
#[derive(Debug, Clone)]
pub struct DerivedSegment {
    pub span: SpanDuration,
    pub clock_segment_id: Option<ClockSegmentId>,
    pub(super) foreground: Option<ForegroundIndex>,
    pub(super) retained_foreground: Option<ForegroundIndex>,
    pub(super) web: Option<WebIndex>,
    pub(super) classification: ClassificationId,
    pub activity: Activity,
    pub(super) category_source: CategorySource,
    pub interval_id: Option<FactId>,
    pub pending_idle: Option<QueryRange>,
}
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct SegmentFacts {
    pub(super) rows: Vec<ClassifiedInput>,
    pub(super) classifier: Classifier,
    pub(super) scratch: PipelineScratch,
}
impl SegmentFacts {
    /// Releases daily facts before resetting the classifier for the next logical day.
    pub(in crate::query) fn into_classifier(self) -> Classifier {
        let Self {
            rows,
            mut classifier,
            scratch,
        } = self;
        drop(rows);
        drop(scratch);
        classifier.reset_day();
        classifier
    }

    pub(in crate::query) fn into_pipeline(
        self,
        range: QueryRange,
        mut segments: Vec<DerivedSegment>,
    ) -> Pipeline {
        let Self {
            mut rows,
            mut classifier,
            mut scratch,
        } = self;
        rows.clear();
        scratch.foregrounds.clear();
        scratch.annotations.clear();
        scratch.offline.clear();
        segments.clear();
        rows.shrink_to(RETAINED_DAILY_ROWS);
        segments.shrink_to(RETAINED_DAILY_ROWS);
        scratch.foregrounds.shrink_to(RETAINED_DAILY_ROWS);
        scratch.annotations.shrink_to(RETAINED_DAILY_ANNOTATIONS);
        scratch.offline.shrink_to(RETAINED_DAILY_ANNOTATIONS);
        classifier.reset_day();
        Pipeline::with_buffers(range, classifier, rows, scratch, segments)
    }

    #[cfg(test)]
    pub(in crate::query) fn rename_category(&mut self, segment: &DerivedSegment, name: &str) {
        if let CategoryRef::Classified { category } =
            &mut self.classifier.result_mut(segment.classification).category
        {
            std::sync::Arc::make_mut(category).name = Some(name.into());
        }
    }
    pub(in crate::query) fn captured_duration_within(
        &self,
        segment: &DerivedSegment,
        range: QueryRange,
    ) -> i64 {
        self.foreground(segment)
            .expect("captured application activity has a foreground fact")
            .span
            .duration_within(range)
    }
    pub(in crate::query) fn rule_details(
        &self,
        segment: &DerivedSegment,
    ) -> Option<quartz_schema::query::EntityClassificationRule> {
        match &segment.category_source {
            CategorySource::Rule(id) => Some(
                self.classifier
                    .rule_details(id, self.category(segment).clone()),
            ),
            CategorySource::Annotation(_) | CategorySource::Unclassified => None,
        }
    }
    pub(in crate::query) fn provides_category(&self, segment: &DerivedSegment, rule: &str) -> bool {
        matches!(&segment.category_source, CategorySource::Rule(source) if source.as_str() == rule)
    }
    pub(in crate::query) fn preview_fields(
        &self,
        segment: &DerivedSegment,
        rules: &quartz_domain::rules::CompiledRules,
    ) -> quartz_domain::rules::FieldSnapshot {
        self.fields(segment, rules.fields())
    }
    fn fields(
        &self,
        segment: &DerivedSegment,
        required: impl IntoIterator<Item = quartz_domain::rules::Field>,
    ) -> quartz_domain::rules::FieldSnapshot {
        let Some(row) = self.retained_foreground(segment) else {
            return Default::default();
        };
        let extraction = segment
            .retained_foreground
            .and_then(|index| fact(&self.rows, index.0).extraction.as_deref());
        quartz_domain::rules::FieldSnapshot::from_foreground_with_web(
            row,
            required,
            extraction.map(|value| &value.fields),
            self.domain(segment),
            self.web_kind(segment),
        )
    }
    pub(in crate::query) fn domain(&self, segment: &DerivedSegment) -> Option<&DomainName> {
        if !self.retained_foreground(segment)?.is_retained_window() {
            return None;
        }
        fact(&self.rows, segment.web?.0)
            .web
            .as_ref()?
            .domain
            .as_deref()
    }
    pub(in crate::query) fn web_kind(&self, segment: &DerivedSegment) -> Option<WebPageKind> {
        if !self.retained_foreground(segment)?.is_retained_window() {
            return None;
        }
        fact(&self.rows, segment.web?.0).web.as_ref()?.web_kind
    }
    pub(in crate::query) fn display_domain(&self, segment: &DerivedSegment) -> Option<&str> {
        if !segment.activity.is_captured_active() || !self.foreground(segment)?.is_retained_window()
        {
            return None;
        }
        fact(&self.rows, segment.web?.0)
            .web_row()
            .map(|row| row.domain.as_ref())
    }
    pub(in crate::query) fn retained_foreground(
        &self,
        segment: &DerivedSegment,
    ) -> Option<&Foreground> {
        segment
            .retained_foreground
            .and_then(|index| fact(&self.rows, index.0).foreground())
    }
    pub(in crate::query) fn foreground(&self, segment: &DerivedSegment) -> Option<&Foreground> {
        segment
            .foreground
            .and_then(|index| fact(&self.rows, index.0).foreground())
    }
    pub(in crate::query) fn category(&self, segment: &DerivedSegment) -> &CategoryRef {
        &self.classifier.result(segment.classification).category
    }
    pub(in crate::query) fn extraction(
        &self,
        segment: &DerivedSegment,
    ) -> quartz_schema::query::TitleExtraction {
        let Some(index) = segment.foreground else {
            return Default::default();
        };
        let Some(extracted) = &fact(&self.rows, index.0).extraction else {
            return Default::default();
        };
        let fields = &extracted.fields;
        quartz_schema::query::TitleExtraction {
            document: fields.document.clone(),
            project: fields.project.clone(),
            profile: fields.profile.clone(),
            dirty: Some(fields.dirty),
            normalized_title: fields.normalized_title.clone(),
            extractor_rule: extracted.extractor_rule.clone(),
            status: Some(fields.status),
        }
    }
    pub(in crate::query) fn app(
        &self,
        segment: &DerivedSegment,
    ) -> Option<&quartz_domain::facts::ApplicationRef> {
        self.foreground(segment)
            .and_then(|row| row.visible_app().map(std::convert::AsRef::as_ref))
    }
    pub(in crate::query) fn matches_document(
        &self,
        segment: &DerivedSegment,
        identity: &DocumentIdentity,
    ) -> bool {
        self.cached_document_identity(segment)
            .is_some_and(|cached| cached.as_ref() == identity)
    }
    pub(in crate::query) fn cached_document_identity(
        &self,
        segment: &DerivedSegment,
    ) -> Option<&Arc<DocumentIdentity>> {
        self.app(segment)?;
        fact(&self.rows, segment.foreground?.0)
            .document_identity
            .as_ref()
    }
    pub(in crate::query) fn document_identity(
        &self,
        segment: &DerivedSegment,
    ) -> Option<DocumentIdentity> {
        self.cached_document_identity(segment)
            .map(|identity| identity.as_ref().clone())
    }
    pub(in crate::query) fn project_app(
        app: &quartz_domain::facts::ApplicationRef,
    ) -> quartz_schema::query::ApplicationRef {
        quartz_schema::query::ApplicationRef {
            id: app.id,
            exe_name: app.exe_name.clone(),
            display_name: app.display_name.clone(),
            aumid: app.aumid.clone(),
        }
    }
}
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct DerivedSegments {
    pub segments: Vec<DerivedSegment>,
    pub facts: SegmentFacts,
}
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub(in crate::query) struct ClassifiedInput {
    pub(super) input: InputRow,
    pub(super) extraction: Option<std::sync::Arc<ExtractedTitle>>,
    pub(super) document_identity: Option<Arc<DocumentIdentity>>,
    pub(super) classification: ClassificationId,
    pub(super) source: CategorySource,
    pub(super) web: Option<WebContext>,
}
#[derive(Clone)]
pub(super) struct WebContext {
    pub(super) foreground: ForegroundIndex,
    pub(super) domain: Option<Arc<DomainName>>,
    pub(super) web_kind: Option<WebPageKind>,
}
impl std::fmt::Debug for WebContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WebContext")
            .field("foreground", &self.foreground)
            .field("domain", &self.domain.as_ref().map(|_| "[redacted]"))
            .field("web_kind", &self.web_kind)
            .finish()
    }
}
#[derive(Debug, Default)]
#[cfg_attr(test, derive(Clone))]
pub(super) struct PipelineScratch {
    pub(super) foregrounds: HashMap<FactId, ForegroundIndex>,
    pub(super) annotations: Vec<RowIndex>,
    pub(super) offline: VecDeque<QueryRange>,
}

impl DerivedSegment {
    pub(in crate::query) fn apply_offline(
        &mut self,
        annotation: &QueryAnnotation,
        classification: ClassificationId,
    ) {
        self.activity = Activity::OfflineActivity(annotation.id.clone());
        self.classification = classification;
        self.category_source = CategorySource::Annotation(annotation.id.clone());
        self.foreground = None;
        self.interval_id = None;
    }
}

impl ClassifiedInput {
    pub(super) fn foreground(&self) -> Option<&Foreground> {
        match &self.input {
            InputRow::Foreground(row) => Some(row),
            _ => None,
        }
    }
    fn web_row(&self) -> Option<&crate::store::query::WebInterval> {
        match &self.input {
            InputRow::Web(row) => Some(row),
            _ => None,
        }
    }
}
