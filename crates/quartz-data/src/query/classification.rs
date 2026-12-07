//! Per-query classification using the retained rule and SQLite snapshots.

use super::{documents::DocumentIdentity, pipeline::CategorySource};
use quartz_domain::{
    categories::{Category, CategoryUuid},
    domain_name::DomainName,
    facts::{ApplicationId, CaptureLevel, Foreground, ForegroundKind, TitleId},
    rules::{
        Field, FieldSnapshot, PreparedClassifier, PreparedExtractor, WebPageKind,
        registry::RuleSnapshot,
    },
};
use quartz_schema::query::CategoryRef;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

pub(super) use quartz_domain::rules::ExtractedTitle;

/// Daily memo tables retain space for a typical day after releasing their entries.
const RETAINED_DAILY_ENTRIES: usize = 2048;
/// Prepared application plans are shared across days up to this application count.
const MAX_APPLICATION_PLANS: usize = 128;
#[derive(Debug, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(Clone))]
struct ExtractionKey {
    app: ApplicationId,
    title: Option<TitleId>,
    level: CaptureLevel,
}

#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
struct ExtractedInput {
    title: Arc<ExtractedTitle>,
    document: Option<Arc<DocumentIdentity>>,
}

struct QueryCategory {
    uuid: CategoryUuid,
    wire: Arc<quartz_schema::query::Category>,
}
impl From<Category> for QueryCategory {
    fn from(category: Category) -> Self {
        Self {
            uuid: category.uuid.clone(),
            wire: Arc::new(quartz_schema::query::Category {
                id: category.id,
                uuid: category.uuid,
                builtin_key: category.builtin_key,
                name: category.name,
                color: category.color,
                tendency: category.tendency,
            }),
        }
    }
}
/// Query aggregation treats unclassified time as neutral.
pub trait QueryCategoryRef {
    /// Returns neutral tendency for unclassified time.
    fn tendency(&self) -> quartz_schema::CategoryTendency;
    /// Returns the category identifier, or none for unclassified time.
    fn id(&self) -> Option<quartz_schema::query::CategoryId>;
}
impl QueryCategoryRef for CategoryRef {
    fn tendency(&self) -> quartz_schema::CategoryTendency {
        match self {
            Self::Unclassified => quartz_schema::CategoryTendency::Neutral,
            Self::Classified { category } => category.tendency,
        }
    }
    fn id(&self) -> Option<quartz_schema::query::CategoryId> {
        match self {
            Self::Unclassified => None,
            Self::Classified { category } => Some(category.id),
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(Clone))]
struct MatchKey<'key> {
    app: Option<ApplicationId>,
    title: Option<TitleId>,
    window_class: Option<Cow<'key, str>>,
    domain: Option<Cow<'key, DomainName>>,
    web_kind: Option<WebPageKind>,
    level: CaptureLevel,
}
impl std::fmt::Debug for MatchKey<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MatchKey")
            .field("app", &self.app)
            .field("title", &self.title)
            .field("window_class", &self.window_class)
            .field("domain", &self.domain.as_ref().map(|_| "[redacted]"))
            .field("web_kind", &self.web_kind)
            .field("level", &self.level)
            .finish()
    }
}
impl MatchKey<'_> {
    fn into_owned(self) -> MatchKey<'static> {
        MatchKey {
            app: self.app,
            title: self.title,
            level: self.level,
            window_class: self.window_class.map(|text| Cow::Owned(text.into_owned())),
            domain: self.domain.map(|domain| Cow::Owned(domain.into_owned())),
            web_kind: self.web_kind,
        }
    }
}

#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
struct ClassificationPlan {
    classifier: PreparedClassifier,
    title: bool,
    window_class: bool,
    domain: bool,
    web_kind: bool,
}
impl ClassificationPlan {
    fn new(classifier: PreparedClassifier) -> Self {
        let mut plan = Self {
            classifier,
            title: false,
            window_class: false,
            domain: false,
            web_kind: false,
        };
        for field in plan.classifier.fields() {
            match field {
                Field::RawTitle
                | Field::NormalizedTitle
                | Field::Document
                | Field::Project
                | Field::Profile => plan.title = true,
                Field::WindowClass => plan.window_class = true,
                Field::Domain => plan.domain = true,
                Field::WebKind => plan.web_kind = true,
                _ => {}
            }
        }
        plan
    }
}

#[derive(Clone, Default)]
pub(super) struct ParsedWebHost {
    pub(super) domain: Option<Arc<DomainName>>,
    pub(super) web_kind: Option<WebPageKind>,
}
#[derive(Default)]
#[cfg_attr(test, derive(Clone))]
struct ParsedDomains(HashMap<Arc<str>, ParsedWebHost>);
impl std::fmt::Debug for ParsedDomains {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ParsedDomains")
            .field("count", &self.0.len())
            .finish()
    }
}

/// Index into the immutable results retained by one query's classifier.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClassificationId(usize);
impl ClassificationId {
    /// Every classifier reserves its first result for absence of classification.
    pub(super) const UNCLASSIFIED: Self = Self(0);
}
#[derive(Debug, Clone)]
pub(crate) struct Classification {
    pub category: CategoryRef,
    pub source: CategorySource,
}
impl Classification {
    fn unclassified() -> Self {
        Self {
            category: CategoryRef::Unclassified,
            source: CategorySource::Unclassified,
        }
    }
}
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct Classifier {
    rules: Arc<RuleSnapshot>,
    categories: BTreeMap<CategoryUuid, Arc<quartz_schema::query::Category>>,
    required_fields: BTreeSet<Field>,
    extraction_fields: BTreeSet<Field>,
    extractions: HashMap<ExtractionKey, ExtractedInput>,
    extractors: HashMap<ApplicationId, PreparedExtractor>,
    classifiers: HashMap<Option<ApplicationId>, ClassificationPlan>,
    key_app: bool,
    domains: ParsedDomains,
    // The retained rule and database snapshots fix rule hashes and metadata for both caches.
    cache: HashMap<MatchKey<'static>, ClassificationId>,
    results: Vec<Classification>,
}
impl Classifier {
    pub fn new(rules: Arc<RuleSnapshot>, categories: Vec<Category>) -> Self {
        let required_fields: BTreeSet<_> = rules.classification().fields().collect();
        let key_app = required_fields.iter().any(|field| {
            matches!(
                field,
                Field::IdentityKey
                    | Field::ExeName
                    | Field::DisplayName
                    | Field::NormalizedTitle
                    | Field::Document
                    | Field::Project
                    | Field::Profile
            )
        });
        let extraction_fields = rules
            .extraction()
            .fields()
            .chain([Field::DisplayName])
            .collect();
        Self {
            rules,
            categories: categories
                .into_iter()
                .map(QueryCategory::from)
                .map(|category| (category.uuid, category.wire))
                .collect(),
            required_fields,
            key_app,
            domains: ParsedDomains::default(),
            extraction_fields,
            extractions: HashMap::new(),
            extractors: HashMap::new(),
            classifiers: HashMap::new(),
            cache: HashMap::new(),
            results: vec![Classification::unclassified()],
        }
    }
    /// Called only after the previous day's segments and classification IDs are released.
    pub(super) fn reset_day(&mut self) {
        self.extractions.clear();
        self.cache.clear();
        self.results.truncate(1);
        self.domains.0.clear();
        self.extractions.shrink_to(RETAINED_DAILY_ENTRIES);
        self.cache.shrink_to(RETAINED_DAILY_ENTRIES);
        self.results.shrink_to(RETAINED_DAILY_ENTRIES);
        self.domains.0.shrink_to(RETAINED_DAILY_ENTRIES);
        if self.extractors.len() > MAX_APPLICATION_PLANS {
            self.extractors.clear();
            self.extractors.shrink_to(MAX_APPLICATION_PLANS);
        }
        if self.classifiers.len() > MAX_APPLICATION_PLANS {
            self.classifiers.clear();
            self.classifiers.shrink_to(MAX_APPLICATION_PLANS);
        }
    }
    pub(super) fn parse_web_host(&mut self, host: &Arc<str>) -> ParsedWebHost {
        if let Some(parsed) = self.domains.0.get(host.as_ref()) {
            return parsed.clone();
        }
        let parsed = match host.as_ref() {
            quartz_schema::browser::INTERNAL_BROWSER_DOMAIN => ParsedWebHost {
                domain: None,
                web_kind: Some(WebPageKind::Internal),
            },
            quartz_schema::browser::LOCAL_FILE_BROWSER_DOMAIN => ParsedWebHost {
                domain: None,
                web_kind: Some(WebPageKind::LocalFile),
            },
            raw => match DomainName::parse(raw) {
                Ok(domain) => ParsedWebHost {
                    domain: Some(Arc::new(domain)),
                    web_kind: Some(WebPageKind::Website),
                },
                Err(_) => ParsedWebHost::default(),
            },
        };
        self.domains.0.insert(host.clone(), parsed.clone());
        parsed
    }
    #[cfg(test)]
    pub(super) fn parse_domain(&mut self, host: &Arc<str>) -> Option<Arc<DomainName>> {
        self.parse_web_host(host).domain
    }
    pub(super) fn annotation(
        &mut self,
        annotation: &crate::store::query::QueryAnnotation,
    ) -> ClassificationId {
        let category = annotation
            .category
            .and_then(|id| self.categories.values().find(|category| category.id == id))
            .cloned();
        if let Some(category_id) = annotation.category
            && category.is_none()
        {
            tracing::debug!(annotation = %annotation.id.0, category = category_id.0, "annotation references a missing or archived category");
        }
        let id = ClassificationId(self.results.len());
        self.results.push(Classification {
            category: category.map_or(CategoryRef::Unclassified, |category| {
                CategoryRef::Classified { category }
            }),
            source: CategorySource::Annotation(annotation.id.clone()),
        });
        id
    }
    #[cfg(test)]
    pub(super) fn result_mut(&mut self, id: ClassificationId) -> &mut Classification {
        &mut self.results[id.0]
    }
    pub(super) fn result(&self, id: ClassificationId) -> &Classification {
        &self.results[id.0]
    }
    pub(super) fn rule_details(
        &self,
        id: &quartz_domain::rules::ExplanationId,
        category: CategoryRef,
    ) -> quartz_schema::query::EntityClassificationRule {
        let rule = self
            .rules
            .classification()
            .rule(id)
            .expect("classification source belongs to retained rule snapshot");
        quartz_schema::query::EntityClassificationRule {
            rule: id
                .as_str()
                .parse()
                .expect("domain revision satisfies wire grammar"),
            label: rule.label.clone(),
            label_key: rule
                .builtin
                .as_ref()
                .and_then(|metadata| metadata.label_key.clone()),
            category,
        }
    }
    pub(super) fn accepts_extraction(row: &Foreground) -> bool {
        row.capture_level() == CaptureLevel::Full
            && matches!(row.kind, ForegroundKind::Window)
            && row.visible_app().is_some()
    }
    #[cfg(test)]
    pub(super) fn extract(&mut self, row: &Foreground) -> Option<Arc<ExtractedTitle>> {
        self.extract_input(row).map(|(title, _)| title)
    }
    pub(super) fn extract_input(
        &mut self,
        row: &Foreground,
    ) -> Option<(Arc<ExtractedTitle>, Option<Arc<DocumentIdentity>>)> {
        if !Self::accepts_extraction(row) {
            return None;
        }
        let app = row.visible_app()?.id;
        let key = ExtractionKey {
            app,
            title: row.visible_title_id(),
            level: row.capture_level(),
        };
        let extracted = self.extractions.entry(key).or_insert_with(|| {
            let extractor = self.extractors.entry(app).or_insert_with(|| {
                let fields = FieldSnapshot::from_foreground(
                    row,
                    self.extraction_fields.iter().copied(),
                    None,
                );
                self.rules.extraction().prepare_extractor(&fields)
            });
            let title = Arc::new(extractor.extract(row.visible_title()));
            let document = DocumentIdentity::from_extraction(app, &title.fields).map(Arc::new);
            ExtractedInput { title, document }
        });
        Some((extracted.title.clone(), extracted.document.clone()))
    }
    #[cfg(test)]
    pub(super) fn classify(
        &mut self,
        row: &Foreground,
        extraction: Option<&ExtractedTitle>,
        domain: Option<&DomainName>,
    ) -> ClassificationId {
        self.classify_with_web(
            row,
            extraction,
            domain,
            domain.map(|_| WebPageKind::Website),
        )
    }
    pub(super) fn classify_with_web(
        &mut self,
        row: &Foreground,
        extraction: Option<&ExtractedTitle>,
        domain: Option<&DomainName>,
        web_kind: Option<WebPageKind>,
    ) -> ClassificationId {
        if !row.is_retained_window() {
            return ClassificationId::UNCLASSIFIED;
        }
        let app = row.visible_app().map(|app| app.id);
        let plan = self.classifiers.entry(app).or_insert_with(|| {
            let app_fields = self.required_fields.iter().copied().filter(|field| {
                matches!(
                    field,
                    Field::IdentityKey | Field::ExeName | Field::DisplayName
                )
            });
            let fields = FieldSnapshot::from_foreground(row, app_fields, None);
            ClassificationPlan::new(self.rules.classification().prepare_classifier(&fields))
        });
        let key = MatchKey {
            app: if self.key_app { app } else { None },
            title: if plan.title {
                row.visible_title_id()
            } else {
                None
            },
            window_class: if plan.window_class {
                row.visible_window_class().map(Cow::Borrowed)
            } else {
                None
            },
            domain: if plan.domain {
                domain.map(Cow::Borrowed)
            } else {
                None
            },
            web_kind: if plan.web_kind { web_kind } else { None },
            level: row.capture_level(),
        };
        if let Some(result) = self.cache.get(&key) {
            return *result;
        }
        let result = self.evaluate(row, extraction, domain, web_kind);
        let id = if matches!(&result.category, CategoryRef::Unclassified) {
            ClassificationId::UNCLASSIFIED
        } else {
            let id = ClassificationId(self.results.len());
            self.results.push(result);
            id
        };
        self.cache.insert(key.into_owned(), id);
        id
    }
    pub(super) fn active_category(
        &self,
        category: &CategoryUuid,
    ) -> Option<&Arc<quartz_schema::query::Category>> {
        self.categories.get(category)
    }
    fn evaluate(
        &self,
        row: &Foreground,
        extraction: Option<&ExtractedTitle>,
        domain: Option<&DomainName>,
        web_kind: Option<WebPageKind>,
    ) -> Classification {
        let app = row.visible_app().map(|app| app.id);
        match self
            .classifiers
            .get(&app)
            .expect("application classification is prepared before evaluation")
            .classifier
            .classify_foreground_with_web(
                row,
                extraction.map(|value| &value.fields),
                domain,
                web_kind,
            ) {
            None => Classification::unclassified(),
            Some(matched) => match self.active_category(&matched.category) {
                Some(category) => Classification {
                    category: CategoryRef::Classified {
                        category: category.clone(),
                    },
                    source: CategorySource::Rule(std::sync::Arc::new(matched.rule)),
                },
                None => {
                    tracing::debug!(rule = matched.rule.as_str(), category = %matched.category.0, "classification rule references a missing or archived category");
                    Classification::unclassified()
                }
            },
        }
    }
}

#[cfg(test)]
mod tests;
