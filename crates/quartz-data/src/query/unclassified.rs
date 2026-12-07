//! Daily folding of final unclassified active slices into visible work groups.

use super::{
    RunQueryError,
    documents::{DocumentIdentity, DocumentReference},
    pipeline::{DerivedSegment, SegmentFacts},
};
use quartz_domain::{domain_name::DomainName, rules::WebPageKind, text::FoldedKey};
use quartz_schema::{
    browser::LOCAL_FILE_BROWSER_DOMAIN,
    query::{
        ApplicationId, CategoryRef, QueryUnclassifiedRequest, QueryVersions, ReferenceRange,
        UNCLASSIFIED_MAX_SAMPLES, UnclassifiedGroupBy, UnclassifiedItem, UnclassifiedSampleRange,
        WorkEntity,
    },
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum WebsiteIdentity {
    Domain(DomainName),
    LocalFile,
}
impl std::fmt::Debug for WebsiteIdentity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("WebsiteIdentity([redacted])")
    }
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum GroupIdentity {
    App(ApplicationId),
    Document(DocumentIdentity),
    Website(WebsiteIdentity),
}
#[derive(Debug, Clone)]
enum VisibleEntity {
    App(WorkEntity),
    Document(DocumentIdentity),
    Website(WebsiteIdentity),
}
impl VisibleEntity {
    fn into_wire(
        self,
        range: ReferenceRange,
        versions: &QueryVersions,
    ) -> Result<WorkEntity, RunQueryError> {
        Ok(match self {
            Self::App(entity) => entity,
            Self::Document(identity) => WorkEntity::Document {
                document_ref: DocumentReference::issue(identity.clone(), range, versions.clone())?,
                app: identity.app,
                document: identity.document,
                project: identity.project,
                profile: identity.profile,
            },
            Self::Website(WebsiteIdentity::Domain(domain)) => WorkEntity::Website {
                domain: domain.as_ascii().to_owned(),
            },
            Self::Website(WebsiteIdentity::LocalFile) => WorkEntity::Website {
                domain: LOCAL_FILE_BROWSER_DOMAIN.to_owned(),
            },
        })
    }
}
#[derive(Debug, Clone)]
pub(super) struct UnclassifiedGroup {
    identity: GroupIdentity,
    entity: VisibleEntity,
    active_ms: i64,
    samples: Vec<UnclassifiedSampleRange>,
}
impl UnclassifiedGroup {
    fn push(&mut self, segment: &DerivedSegment) {
        self.active_ms += segment.span.duration_ms;
        let sample = UnclassifiedSampleRange {
            start_utc_ms: segment.span.start_utc_ms,
            end_utc_ms: segment.span.end_utc_ms,
            clock_segment_id: segment.clock_segment_id,
        };
        // Clock corrections can revisit earlier UTC times; keep the earliest five globally.
        let index = self.samples.partition_point(|existing| existing <= &sample);
        if index < UNCLASSIFIED_MAX_SAMPLES {
            self.samples.insert(index, sample);
            self.samples.truncate(UNCLASSIFIED_MAX_SAMPLES);
        }
    }
    pub(super) fn into_item(
        self,
        range: ReferenceRange,
        versions: &QueryVersions,
    ) -> Result<UnclassifiedItem, RunQueryError> {
        Ok(UnclassifiedItem {
            entity: self.entity.into_wire(range, versions)?,
            active_ms: self.active_ms,
            sample_ranges: self.samples,
        })
    }
}
#[derive(Debug)]
pub(super) struct UnclassifiedAccumulator {
    group_by: UnclassifiedGroupBy,
    search: Option<FoldedKey>,
    #[cfg(test)]
    pub(super) search_evaluations: std::cell::Cell<usize>,
    groups: BTreeMap<GroupIdentity, UnclassifiedGroup>,
    rejected: BTreeSet<GroupIdentity>,
}
impl UnclassifiedAccumulator {
    pub(super) fn new(request: &QueryUnclassifiedRequest) -> Self {
        Self {
            #[cfg(test)]
            search_evaluations: std::cell::Cell::new(0),
            group_by: request.group_by,
            search: request.search.as_deref().map(FoldedKey::new),
            groups: BTreeMap::new(),
            rejected: BTreeSet::new(),
        }
    }
    fn matches(&self, text: &str) -> bool {
        #[cfg(test)]
        self.search_evaluations.update(|count| count + 1);
        self.search
            .as_ref()
            .is_none_or(|search| FoldedKey::new(text).contains(search))
    }
    pub(super) fn push(&mut self, segment: &DerivedSegment, facts: &SegmentFacts) {
        if !segment.activity.is_active()
            || segment.span.duration_ms <= 0
            || *facts.category(segment) != CategoryRef::Unclassified
        {
            return;
        }
        let entity = match self.group_by {
            UnclassifiedGroupBy::App => {
                let Some(app) = facts.app(segment) else {
                    return;
                };
                VisibleEntity::App(WorkEntity::App {
                    id: app.id,
                    exe_name: app.exe_name.clone(),
                    display_name: app.display_name.clone(),
                })
            }
            UnclassifiedGroupBy::Document => {
                if facts.app(segment).is_none() {
                    return;
                }
                let Some(identity) = facts.document_identity(segment) else {
                    return;
                };
                VisibleEntity::Document(identity)
            }
            UnclassifiedGroupBy::Website => {
                if !segment.activity.is_captured_active() {
                    return;
                }
                let identity = if let Some(domain) = facts.domain(segment) {
                    WebsiteIdentity::Domain(domain.clone())
                } else if facts.web_kind(segment) == Some(WebPageKind::LocalFile) {
                    WebsiteIdentity::LocalFile
                } else {
                    return;
                };
                VisibleEntity::Website(identity)
            }
        };
        let identity = match &entity {
            VisibleEntity::App(WorkEntity::App { id, .. }) => GroupIdentity::App(*id),
            VisibleEntity::App(_) => unreachable!("application group contains an application"),
            VisibleEntity::Document(identity) => GroupIdentity::Document(identity.clone()),
            VisibleEntity::Website(identity) => GroupIdentity::Website(identity.clone()),
        };
        if self.rejected.contains(&identity) {
            return;
        }
        if let Some(group) = self.groups.get_mut(&identity) {
            group.push(segment);
            return;
        }
        let matches = match &entity {
            VisibleEntity::App(WorkEntity::App {
                display_name,
                exe_name,
                ..
            }) => {
                self.matches(display_name)
                    || exe_name.as_deref().is_some_and(|name| self.matches(name))
            }
            VisibleEntity::App(_) => unreachable!("application group contains an application"),
            VisibleEntity::Document(identity) => {
                facts.app(segment).is_some_and(|app| {
                    self.matches(&app.display_name)
                        || app
                            .exe_name
                            .as_deref()
                            .is_some_and(|name| self.matches(name))
                }) || self.matches(&identity.document)
                    || identity
                        .project
                        .as_deref()
                        .is_some_and(|name| self.matches(name))
                    || identity
                        .profile
                        .as_deref()
                        .is_some_and(|name| self.matches(name))
            }
            VisibleEntity::Website(WebsiteIdentity::Domain(domain)) => {
                self.matches(domain.as_ascii()) || self.matches(&domain.to_unicode())
            }
            VisibleEntity::Website(WebsiteIdentity::LocalFile) => {
                self.matches(LOCAL_FILE_BROWSER_DOMAIN) || self.matches("file://")
            }
        };
        if !matches {
            self.rejected.insert(identity);
            return;
        }
        let group = self
            .groups
            .entry(identity.clone())
            .or_insert(UnclassifiedGroup {
                identity,
                entity,
                active_ms: 0,
                samples: Vec::with_capacity(UNCLASSIFIED_MAX_SAMPLES),
            });
        group.push(segment);
    }
    /// Projects only the top page from the groups already folded, without rereading days.
    pub(super) fn partial_items(
        &self,
        range: ReferenceRange,
        versions: &QueryVersions,
    ) -> Result<(Vec<UnclassifiedItem>, bool), RunQueryError> {
        let mut groups: Vec<_> = self.groups.values().collect();
        let compare = |left: &&UnclassifiedGroup, right: &&UnclassifiedGroup| {
            right
                .active_ms
                .cmp(&left.active_ms)
                .then_with(|| left.identity.cmp(&right.identity))
        };
        let truncated = groups.len() > quartz_schema::query::UNCLASSIFIED_MAX_ITEMS;
        if truncated {
            groups.select_nth_unstable_by(quartz_schema::query::UNCLASSIFIED_MAX_ITEMS, compare);
            groups.truncate(quartz_schema::query::UNCLASSIFIED_MAX_ITEMS);
        }
        groups.sort_by(compare);
        let items = groups
            .into_iter()
            .map(|group| group.clone().into_item(range, versions))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((items, truncated))
    }

    pub(super) fn finish(self) -> Vec<UnclassifiedGroup> {
        let mut groups: Vec<_> = self.groups.into_values().collect();
        groups.sort_by(|left, right| {
            right
                .active_ms
                .cmp(&left.active_ms)
                .then_with(|| left.identity.cmp(&right.identity))
        });
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{
        QueryRequest, QueryResponse,
        classification::Classifier,
        input::{InputRow, QueryAnnotation, QueryRange},
        pipeline::{DerivedSegments, Pipeline},
        progress::ProgressSink,
    };
    use crate::store::query::{
        WebInterval,
        test_support::{QueryFixture, WebIntervalEnd},
    };
    use quartz_domain::{facts, rules::registry::RuleRegistry};
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };

    fn request(search: Option<&str>) -> QueryUnclassifiedRequest {
        QueryUnclassifiedRequest {
            start_date: "2025-01-02".parse().expect("start"),
            end_date: "2025-01-03".parse().expect("end"),
            group_by: UnclassifiedGroupBy::Website,
            search: search.map(str::to_owned),
        }
    }
    fn foreground(id: i64, app: Option<&str>, start: i64, end: i64) -> InputRow {
        InputRow::Foreground(facts::Foreground::new(
            facts::FactSpan {
                id: facts::FactId::from(id),
                segment: facts::ClockSegmentId(1),
                start_utc_ms: start,
                end_utc_ms: end,
                start_mono_ms: start,
                end_mono_ms: end,
            },
            facts::ForegroundKind::Window,
            facts::CaptureLevel::Full,
            facts::ForegroundContent {
                app: app.map(|exe| {
                    Arc::new(facts::ApplicationRef {
                        id: facts::ApplicationId(id),
                        identity_key: format!("exe:{exe}"),
                        exe_name: Some(exe.into()),
                        display_name: exe.into(),
                        aumid: None,
                    })
                }),
                ..Default::default()
            },
        ))
    }
    fn web(id: i64, start: i64, end: i64, domain: &str) -> InputRow {
        InputRow::Web(WebInterval {
            interval_id: facts::FactId::from(id),
            start_utc_ms: start,
            end_utc_ms: end,
            domain: domain.into(),
        })
    }
    fn derive(rows: Vec<InputRow>, start: i64, end: i64) -> DerivedSegments {
        let rules = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots()
            .load();
        let mut pipeline = Pipeline::new(
            QueryRange { start, end },
            Classifier::new(rules, Vec::new()),
        );
        pipeline
            .ingest(InputRow::Clock(facts::ClockSegment {
                id: facts::ClockSegmentId(1),
                start_utc_ms: start,
                end_utc_ms: end,
                start_mono_ms: start,
                end_mono_ms: end,
            }))
            .expect("clock");
        for row in rows {
            pipeline.ingest(row).expect("input");
        }
        pipeline.finish_input();
        while !pipeline.advance() {}
        pipeline.into_segments()
    }
    fn fold(accumulator: &mut UnclassifiedAccumulator, derived: &DerivedSegments) {
        for segment in &derived.segments {
            accumulator.push(segment, &derived.facts);
        }
    }
    fn page(accumulator: &UnclassifiedAccumulator) -> (Vec<UnclassifiedItem>, bool) {
        accumulator
            .partial_items(
                ReferenceRange {
                    start_utc_ms: 0,
                    end_utc_ms: 2 * 86_400_000,
                },
                &QueryVersions("test".into()),
            )
            .expect("page")
    }
    fn domain(item: &UnclassifiedItem) -> &str {
        let WorkEntity::Website { domain } = &item.entity else {
            panic!("website entity")
        };
        domain
    }

    #[test]
    fn unclassified_websites_merge_across_browsers_days_and_keep_five_samples() {
        let mut rows = vec![
            foreground(1, Some("chrome.exe"), 0, 1_000),
            foreground(2, Some("firefox.exe"), 1_000, 2_000),
        ];
        for index in 0..4 {
            rows.push(web(1, index * 250, (index + 1) * 250, "GITHUB.COM."));
        }
        rows.push(web(2, 1_000, 2_000, "github.com"));
        let first = derive(rows, 0, 2_000);
        let next = 86_400_000;
        let second = derive(
            vec![
                foreground(3, None, next, next + 1_000),
                web(3, next, next + 1_000, "github.com"),
            ],
            next,
            next + 1_000,
        );
        let mut accumulator = UnclassifiedAccumulator::new(&request(None));
        fold(&mut accumulator, &first);
        assert_eq!(page(&accumulator).0[0].active_ms, 2_000);
        fold(&mut accumulator, &second);
        let (items, truncated) = page(&accumulator);
        assert!(!truncated);
        assert_eq!(items.len(), 1);
        assert_eq!(domain(&items[0]), "github.com");
        assert_eq!(items[0].active_ms, 3_000);
        assert_eq!(items[0].sample_ranges.len(), UNCLASSIFIED_MAX_SAMPLES);
        assert!(
            items[0]
                .sample_ranges
                .iter()
                .all(|sample| sample.start_utc_ms < next)
        );
        assert!(!format!("{accumulator:?}").contains("github.com"));
        let final_items: Vec<_> = accumulator
            .finish()
            .into_iter()
            .map(|group| {
                group
                    .into_item(
                        ReferenceRange {
                            start_utc_ms: 0,
                            end_utc_ms: 2 * next,
                        },
                        &QueryVersions("test".into()),
                    )
                    .expect("item")
            })
            .collect();
        assert_eq!(items, final_items);
    }

    #[test]
    fn unclassified_websites_exclude_conflicts_special_pages_idle_and_offline_pieces() {
        let annotation = |id: u32, kind, start, end| {
            InputRow::Annotation(QueryAnnotation {
                id: quartz_schema::annotations::AnnotationId(
                    format!("abcdef00-0000-4000-8000-{id:012x}")
                        .parse()
                        .expect("annotation"),
                ),
                kind,
                range: QueryRange { start, end },
                category: None,
            })
        };
        let derived = derive(
            vec![
                foreground(1, Some("chrome.exe"), 0, 1_000),
                web(1, 0, 200, "github.com"),
                web(1, 100, 150, "github.com"),
                web(1, 200, 300, "(internal)"),
                web(1, 300, 400, "(local-file)"),
                web(1, 400, 500, "https://invalid.example/path"),
                web(1, 600, 1_000, "github.com"),
                InputRow::Availability {
                    span: facts::FactSpan {
                        id: facts::FactId::from(2_i64),
                        segment: facts::ClockSegmentId(1),
                        start_utc_ms: 600,
                        end_utc_ms: 900,
                        start_mono_ms: 600,
                        end_mono_ms: 900,
                    },
                    state: facts::Availability::Idle,
                },
                annotation(
                    1,
                    quartz_schema::annotations::AnnotationKind::ActiveOverride,
                    700,
                    800,
                ),
                annotation(
                    2,
                    quartz_schema::annotations::AnnotationKind::OfflineActivity,
                    800,
                    900,
                ),
            ],
            0,
            1_000,
        );
        let mut accumulator = UnclassifiedAccumulator::new(&request(None));
        fold(&mut accumulator, &derived);
        let items = page(&accumulator).0;
        assert_eq!(items.len(), 2);
        assert_eq!(domain(&items[0]), "github.com");
        assert_eq!(items[0].active_ms, 350);
        assert_eq!(domain(&items[1]), LOCAL_FILE_BROWSER_DOMAIN);
        assert_eq!(items[1].active_ms, 100);
    }

    #[test]
    fn unclassified_local_file_matches_search_and_leaves_after_web_kind_classification() {
        let mut fixture = QueryFixture::new(2);
        fixture.insert_web_interval(
            1,
            1,
            0,
            WebIntervalEnd::Closed(1_000),
            Some(LOCAL_FILE_BROWSER_DOMAIN),
        );
        fixture.insert_web_interval(
            2,
            2,
            1_000,
            WebIntervalEnd::Closed(2_000),
            Some("github.com"),
        );
        let mut req = request(None);
        req.end_date = "2025-01-05".parse().expect("end");
        let QueryResponse::Unclassified(before) = fixture
            .run(QueryRequest::Unclassified(req.clone()))
            .expect("before")
        else {
            panic!("queue")
        };
        assert_eq!(before.items.len(), 2);
        assert!(
            before
                .items
                .iter()
                .any(|item| domain(item) == LOCAL_FILE_BROWSER_DOMAIN && item.active_ms == 1_000)
        );
        for search in ["file://", LOCAL_FILE_BROWSER_DOMAIN] {
            let mut filtered = req.clone();
            filtered.search = Some(search.into());
            let QueryResponse::Unclassified(found) = fixture
                .run(QueryRequest::Unclassified(filtered))
                .expect("search")
            else {
                panic!("queue")
            };
            assert_eq!(found.items.len(), 1, "search: {search}");
            assert_eq!(domain(&found.items[0]), LOCAL_FILE_BROWSER_DOMAIN);
        }
        let now = quartz_domain::capture::UtcInstant::try_from(0).expect("UTC");
        let mut registry =
            crate::rules::registry::RegistryShell::open(&mut fixture.store, now).expect("registry");
        registry
            .run(
                &mut fixture.store,
                now,
                quartz_domain::rules::registry::RegistryCommand::Apply {
                    key: "user.local-file".parse().expect("key"),
                    file: "local-file.toml".into(),
                    base_version: 0,
                    text: "format='quartz-rules/1'\n[set]\nkey='user.local-file'\nkind='classification'\nname='Local Files'\n[[rule]]\nid='local-file'\nlabel='Local files'\ncategory='builtin:learning'\nwhen=[{field='web.kind',op='equals',value='local_file'}]\n".into(),
                },
            )
            .expect("local-file rule");
        let QueryResponse::Unclassified(after) =
            fixture.run(QueryRequest::Unclassified(req)).expect("after")
        else {
            panic!("queue")
        };
        assert_eq!(after.items.len(), 1);
        assert_eq!(domain(&after.items[0]), "github.com");
    }

    #[test]
    fn unclassified_website_search_uses_ascii_and_unicode_and_domain_ties() {
        let domains = [
            "b.example",
            "a.example",
            "例子.测试",
            "docs.github.com",
            "github.com",
        ];
        let mut rows = Vec::new();
        let mut start = 0;
        for (index, domain) in domains.into_iter().enumerate() {
            let id = i64::try_from(index).expect("id") + 1;
            let end = start + if index == 0 { 200 } else { 100 };
            rows.push(foreground(id, Some("chrome.exe"), start, end));
            rows.push(web(id, start, end, domain));
            start = end;
        }
        let derived = derive(rows, 0, start);
        let mut accumulator = UnclassifiedAccumulator::new(&request(None));
        fold(&mut accumulator, &derived);
        assert_eq!(
            page(&accumulator).0.iter().map(domain).collect::<Vec<_>>(),
            vec![
                "b.example",
                "a.example",
                "docs.github.com",
                "github.com",
                "xn--fsqu00a.xn--0zwm56d"
            ]
        );
        for search in ["例子", "测试", "XN--FSQU00A"] {
            let mut accumulator = UnclassifiedAccumulator::new(&request(Some(search)));
            fold(&mut accumulator, &derived);
            let items = page(&accumulator).0;
            assert_eq!(items.len(), 1);
            assert_eq!(domain(&items[0]), "xn--fsqu00a.xn--0zwm56d");
        }
        let mut rejected = UnclassifiedAccumulator::new(&request(Some("chrome")));
        fold(&mut rejected, &derived);
        assert!(page(&rejected).0.is_empty());
        let evaluations = rejected.search_evaluations.get();
        fold(&mut rejected, &derived);
        assert_eq!(rejected.search_evaluations.get(), evaluations);
    }

    #[test]
    fn unclassified_website_top_page_preserves_sort_and_truncation() {
        let count = quartz_schema::query::UNCLASSIFIED_MAX_ITEMS + 2;
        let end = i64::try_from(count).expect("count") * 10;
        let mut rows = vec![foreground(1, Some("chrome.exe"), 0, end)];
        for index in 0..count {
            let start = i64::try_from(index).expect("index") * 10;
            rows.push(web(
                1,
                start,
                start + 10,
                &format!("site-{index:04}.example"),
            ));
        }
        let derived = derive(rows, 0, end);
        let mut accumulator = UnclassifiedAccumulator::new(&request(None));
        fold(&mut accumulator, &derived);
        let (items, truncated) = page(&accumulator);
        assert!(truncated);
        assert_eq!(items.len(), quartz_schema::query::UNCLASSIFIED_MAX_ITEMS);
        assert_eq!(domain(&items[0]), "site-0000.example");
        assert!(
            items
                .windows(2)
                .all(|pair| domain(&pair[0]) < domain(&pair[1]))
        );
        assert_eq!(accumulator.finish().len(), count);
    }

    #[test]
    fn unclassified_websites_read_without_domain_rules_stream_progress_and_leave_after_classification()
     {
        let mut fixture = QueryFixture::new(2);
        for index in 0..300 {
            fixture.insert_web_interval(
                1,
                1,
                index * 2,
                WebIntervalEnd::Closed(index * 2 + 2),
                Some("github.com"),
            );
        }
        fixture.insert_web_interval(1, 1, 600, WebIntervalEnd::Closed(1_000), Some("github.com"));
        fixture.insert_web_interval(
            2,
            2,
            1_000,
            WebIntervalEnd::Closed(2_000),
            Some("github.com"),
        );
        let mut request = request(None);
        request.end_date = "2025-01-05".parse().expect("end");
        let updates = Arc::new(Mutex::new(Vec::new()));
        let sink = ProgressSink::with_callback(
            1,
            {
                let updates = Arc::clone(&updates);
                Arc::new(move |progress| updates.lock().expect("progress").push(progress))
            },
            Arc::new(|| Duration::from_secs(1)),
            Duration::ZERO,
            Duration::ZERO,
        );
        let mut job = fixture
            .start(QueryRequest::Unclassified(request.clone()))
            .with_progress(sink);
        let response = loop {
            if let Some(QueryResponse::Unclassified(response)) = job.advance().expect("advance") {
                break response;
            }
        };
        assert!(job.web_read_batches() > 0);
        fixture
            .store
            .return_query_reader(job.finish().expect("finish"));
        assert_eq!(response.items.len(), 1);
        assert_eq!(response.items[0].active_ms, 2_000);
        let frames = updates.lock().expect("progress");
        assert_eq!(frames.len(), 2);
        for (index, frame) in frames.iter().enumerate() {
            assert_eq!(frame.done, u32::try_from(index + 1).expect("day"));
            assert_eq!(frame.total, 3);
            assert_eq!(frame.unclassified.as_deref(), Some(&response));
        }
        drop(frames);
        let now = quartz_domain::capture::UtcInstant::try_from(0).expect("UTC");
        let mut registry =
            crate::rules::registry::RegistryShell::open(&mut fixture.store, now).expect("registry");
        registry.run(&mut fixture.store, now, quartz_domain::rules::registry::RegistryCommand::Apply {
            key: "user.website".parse().expect("key"), file: "website.toml".into(), base_version: 0,
            text: "format='quartz-rules/1'\n[set]\nkey='user.website'\nkind='classification'\nname='Website'\n[[rule]]\nid='github'\nlabel='GitHub'\ncategory='builtin:learning'\nwhen=[{field='web.domain',op='domain_suffix',value='github.com'}]\n".into(),
        }).expect("website rule");
        let QueryResponse::Unclassified(classified) = fixture
            .run(QueryRequest::Unclassified(request))
            .expect("classified queue")
        else {
            panic!("queue")
        };
        assert!(classified.items.is_empty());
    }
}
