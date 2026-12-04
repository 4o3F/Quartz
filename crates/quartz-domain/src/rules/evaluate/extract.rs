//! Named title extraction and application-suffix fallback.

use super::{
    CompiledRules, RuleObserver, RuleStage, Unobserved,
    fields::FieldSnapshot,
    matching::{FieldValues, bounded, bounded_text},
};
use crate::rules::{Field, RuleBody};
use crate::text::NfcText;
use regex::Regex;

/// Named extraction outputs captured from a bounded NFC title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extraction {
    /// Captured document name, or the non-empty title produced by the generic fallback.
    pub document: Option<String>,
    /// Captured project name when the matching pattern supplies one.
    pub project: Option<String>,
    /// Captured browser or application profile suffix when supplied by the pattern.
    pub profile: Option<String>,
    /// Whether the matching pattern captured its `dirty` group.
    pub dirty: bool,
    /// NFC title span covering named outputs, or the generic suffix-stripped title; absent without input.
    pub normalized_title: Option<String>,
    /// Whether named extraction, fallback, empty text, or missing input produced this result.
    pub status: ExtractionStatus,
}
/// First extraction match or generic fallback, including its defining rule revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedTitle {
    /// Extracted or fallback title fields.
    pub fields: Extraction,
    /// Defining extraction rule, absent when the generic fallback supplies the fields.
    pub extractor_rule: Option<String>,
}
/// Whether an extractor matched, used the generic suffix fallback, or lacked input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractionStatus {
    /// An application predicate and extraction pattern matched the title.
    Extracted,
    /// No extraction rule matched, so the generic application-suffix fallback supplied a title.
    Fallback,
    /// The fallback produced an empty title.
    Empty,
    /// No raw title was available for extraction or fallback.
    Unknown,
}
impl Extraction {
    pub(super) fn capture(pattern: &Regex, title: &str) -> Option<Self> {
        pattern
            .captures(title)
            .map(|captures| Self::from_captures(&captures, title))
    }
    fn from_captures(captures: &regex::Captures<'_>, title: &str) -> Self {
        Self {
            document: captures.name("document").map(|m| m.as_str().into()),
            project: captures.name("project").map(|m| m.as_str().into()),
            profile: captures.name("profile").map(|m| m.as_str().into()),
            dirty: captures.name("dirty").is_some(),
            normalized_title: {
                let spans: Vec<_> = ["document", "project", "profile"]
                    .into_iter()
                    .filter_map(|name| captures.name(name))
                    .collect();
                // Only fields allowed by privacy policy reach extraction (06 §6).
                // A match without named captures retains that allowed title in full.
                if spans.is_empty() {
                    Some(title.to_owned())
                } else {
                    let start = spans
                        .iter()
                        .map(|capture| capture.start())
                        .min()
                        .expect("capture spans are nonempty");
                    let end = spans
                        .iter()
                        .map(|capture| capture.end())
                        .max()
                        .expect("capture spans are nonempty");
                    Some(
                        title
                            .get(start..end)
                            .expect("regex capture spans are UTF-8 boundaries")
                            .to_owned(),
                    )
                }
            },
            status: ExtractionStatus::Extracted,
        }
    }
    pub(super) fn fallback(snapshot: &FieldSnapshot) -> Self {
        Self::fallback_observed(snapshot, &mut Unobserved)
    }
    fn fallback_observed(snapshot: &FieldSnapshot, observer: &mut impl RuleObserver) -> Self {
        let title = observer.measure(RuleStage::NormalizeFallback, || {
            snapshot
                .value(Field::RawTitle)
                .map(|title| NfcText::new(&bounded(title)).as_str().to_owned())
        });
        let title = observer.measure(RuleStage::Fallback, || {
            title.map(|title| {
                let suffix = snapshot
                    .value(Field::DisplayName)
                    .map(|name| format!(" - {name}"));
                // Titles without the application's suffix remain unchanged.
                suffix
                    .as_deref()
                    .and_then(|suffix| title.strip_suffix(suffix))
                    .unwrap_or(&title)
                    .to_owned()
            })
        });
        observer.measure(RuleStage::Output, || {
            let status = match title.as_deref() {
                None => ExtractionStatus::Unknown,
                Some("") => ExtractionStatus::Empty,
                Some(_) => ExtractionStatus::Fallback,
            };
            Self {
                document: title.as_ref().filter(|title| !title.is_empty()).cloned(),
                project: None,
                profile: None,
                dirty: false,
                normalized_title: title,
                status,
            }
        })
    }
}
/// Application-specific extraction candidates, in the original effective resolution order.
#[derive(Debug, Clone)]
pub struct PreparedExtractor {
    patterns: Vec<PreparedPattern>,
    fallback_suffix: Option<String>,
}
#[derive(Debug, Clone)]
struct PreparedPattern {
    pattern: Regex,
    provenance: String,
}
impl PreparedExtractor {
    /// Normalizes each visible raw title once, then tries the retained candidates.
    #[must_use]
    pub fn extract(&self, title: Option<&str>) -> ExtractedTitle {
        self.extract_observed(title, &mut Unobserved)
    }
    /// Extracts with independent phase observations for offline profiling.
    pub fn extract_observed(
        &self,
        title: Option<&str>,
        observer: &mut impl RuleObserver,
    ) -> ExtractedTitle {
        let title = observer.measure(RuleStage::NormalizeTitle, || title.map(NfcText::new));
        let title = title.as_ref().map(|title| bounded_text(title.as_str()));
        if let Some(title) = title {
            for candidate in &self.patterns {
                if let Some(captures) =
                    observer.measure(RuleStage::Regex, || candidate.pattern.captures(title))
                {
                    return observer.measure(RuleStage::Output, || ExtractedTitle {
                        fields: Extraction::from_captures(&captures, title),
                        extractor_rule: Some(candidate.provenance.clone()),
                    });
                }
            }
        }
        let title = observer.measure(RuleStage::Fallback, || {
            title.map(|title| {
                self.fallback_suffix
                    .as_deref()
                    .and_then(|suffix| title.strip_suffix(suffix))
                    .unwrap_or(title)
            })
        });
        observer.measure(RuleStage::Output, || ExtractedTitle {
            fields: Extraction {
                document: title.filter(|title| !title.is_empty()).map(str::to_owned),
                normalized_title: title.map(str::to_owned),
                project: None,
                profile: None,
                dirty: false,
                status: match title {
                    None => ExtractionStatus::Unknown,
                    Some("") => ExtractionStatus::Empty,
                    Some(_) => ExtractionStatus::Fallback,
                },
            },
            extractor_rule: None,
        })
    }
}
impl CompiledRules {
    /// Selects all extraction rules whose application conditions match immutable app metadata.
    /// Candidate order is identical to the effective rule list, including unindexable predicates.
    #[must_use]
    pub fn prepare_extractor(&self, app: &FieldSnapshot) -> PreparedExtractor {
        self.prepare_extractor_observed(app, &mut Unobserved)
    }
    /// Prepares application candidates with optional offline phase observations.
    pub fn prepare_extractor_observed(
        &self,
        app: &FieldSnapshot,
        observer: &mut impl RuleObserver,
    ) -> PreparedExtractor {
        observer.measure(RuleStage::Select, || {
            let mut fields = FieldValues::new(app);
            let mut patterns = Vec::new();
            for ((entry, conditions), pattern) in self
                .effective
                .rules
                .iter()
                .zip(&self.conditions)
                .zip(&self.patterns)
            {
                if matches!(entry.rule.body, RuleBody::Extraction { .. })
                    && conditions
                        .iter()
                        .all(|condition| fields.evaluate(condition).matched)
                {
                    patterns.push(PreparedPattern {
                        pattern: pattern
                            .as_ref()
                            .expect("extraction pattern is compiled")
                            .clone(),
                        provenance: entry.explanation_id(),
                    });
                }
            }
            PreparedExtractor {
                patterns,
                fallback_suffix: app
                    .value(Field::DisplayName)
                    .map(|name| format!(" - {name}")),
            }
        })
    }
    /// Extracts the first matching title without constructing explanations for other rules.
    #[must_use]
    pub fn extract(&self, snapshot: &FieldSnapshot) -> ExtractedTitle {
        self.extract_observed(snapshot, &mut Unobserved)
    }
    /// Extracts with phase observations for offline profiling.
    pub fn extract_observed(
        &self,
        snapshot: &FieldSnapshot,
        observer: &mut impl RuleObserver,
    ) -> ExtractedTitle {
        let mut values = FieldValues::new(snapshot);
        if let Some(title) = snapshot.value(Field::RawTitle) {
            let title =
                observer.measure(RuleStage::NormalizeTitle, || NfcText::new(&bounded(title)));
            for ((entry, conditions), pattern) in self
                .effective
                .rules
                .iter()
                .zip(&self.conditions)
                .zip(&self.patterns)
            {
                if !matches!(entry.rule.body, RuleBody::Extraction { .. }) {
                    continue;
                }
                if !observer.measure(RuleStage::Select, || {
                    conditions
                        .iter()
                        .all(|condition| values.evaluate(condition).matched)
                }) {
                    continue;
                }
                let pattern = pattern.as_ref().expect("extraction pattern is compiled");
                if let Some(captures) =
                    observer.measure(RuleStage::Regex, || pattern.captures(title.as_str()))
                {
                    return observer.measure(RuleStage::Output, || ExtractedTitle {
                        fields: Extraction::from_captures(&captures, title.as_str()),
                        extractor_rule: Some(entry.explanation_id()),
                    });
                }
            }
        }
        ExtractedTitle {
            fields: Extraction::fallback_observed(snapshot, observer),
            extractor_rule: None,
        }
    }
}
