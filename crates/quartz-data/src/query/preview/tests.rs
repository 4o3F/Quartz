use super::*;
use crate::budget::JsonBytes;
use crate::{
    query::QueryJob,
    store::query::test_support::{FIXTURE_DATE, QueryFixture, WebIntervalEnd},
};
use quartz_domain::capture::UtcInstant;
use serde_json::{Value, json};

struct Fixture {
    limits: crate::query::QueryLimits,
    facts: QueryFixture,
    registry: RegistryShell,
}
impl Fixture {
    fn new(count: i64) -> Self {
        let mut facts = QueryFixture::new(count);
        let registry = RegistryShell::open(&mut facts.store, UtcInstant::try_from(0).expect("UTC"))
            .expect("registry");
        Self {
            limits: crate::store::test_support::QUERY_LIMITS,
            facts,
            registry,
        }
    }
    fn text(kind: &str, rules: &str) -> String {
        format!(
            "format='quartz-rules/1'\n[set]\nkey='user.preview'\nkind='{kind}'\nname='Preview'\n{rules}"
        )
    }
    fn classification() -> &'static str {
        "[[rule]]\nid='first'\nlabel='First'\ncategory='builtin:learning'\nwhen=[{field='app.exe_name',op='starts_with',value='app-'}]\n[[rule]]\nid='shadowed'\nlabel='Shadowed'\ncategory='builtin:development'\nwhen=[{field='app.exe_name',op='starts_with',value='app-'}]\n"
    }
    fn privacy() -> &'static str {
        "[[rule]]\nid='one'\nlabel='One'\npreset='title_hidden'\nwhen=[{field='app.exe_name',op='starts_with',value='app-'}]\n[[rule]]\nid='two'\nlabel='Two'\npreset='title_hidden'\nwhen=[{field='app.exe_name',op='starts_with',value='app-'}]\n"
    }
    fn extraction() -> &'static str {
        "[[rule]]\nid='document'\nlabel='Document'\napp=[{field='app.exe_name',op='starts_with',value='app-'}]\npattern='private (?P<document>.+)'\n"
    }
    fn website() -> &'static str {
        "[[rule]]\nid='github'\nlabel='GitHub'\ncategory='builtin:learning'\nwhen=[{field='web.domain',op='domain_suffix',value='github.com'}]\n"
    }
    fn with_websites() -> Self {
        let mut fixture = Self::new(2);
        for (interval, start, end, domain) in [
            (1, 100, 400, "github.com"),
            (1, 400, 700, "other.example"),
            (1, 700, 900, "docs.github.com"),
            (2, 1_100, 1_500, "github.com"),
        ] {
            fixture.facts.insert_web_interval(
                1,
                interval,
                start,
                WebIntervalEnd::Closed(end),
                Some(domain),
            );
        }
        fixture
    }
    fn install_website(&mut self) {
        self.registry
            .run(
                &mut self.facts.store,
                UtcInstant::try_from(0).expect("UTC"),
                domain::registry::RegistryCommand::Apply {
                    key: "user.preview".parse().expect("key"),
                    file: "preview.toml".into(),
                    text: Self::text("classification", Self::website()),
                    base_version: 0,
                },
            )
            .expect("install website rule");
    }
    fn body(&self, op: &str, key: &str, text: &str) -> Value {
        let base = self
            .registry
            .snapshots()
            .load()
            .state()
            .sets()
            .get(&key.parse().expect("key"))
            .map_or(0, |entry| entry.current.version);
        json!({
            "mutation": {"op": op, "body": {"key": key, "base_version": base, "text": text}},
            "start_date": FIXTURE_DATE,
            "end_date": "2025-01-03",
        })
    }
    fn edit_body(&self, text: &str) -> Value {
        self.body("rule_sets.edit", "user.preview", text)
    }
    fn run(&mut self, body: Value) -> Result<wire::rules::RulesPreviewResponse, RunQueryError> {
        let request = preview_request(body)?;
        let mut reader = self.facts.store.take_query_reader();
        let mut job = match PreviewJob::start(self.limits, &mut reader, request, &self.registry) {
            Ok(job) => job,
            Err(error) => {
                if let Some(reader) = reader {
                    self.facts.store.return_query_reader(reader);
                }
                return Err(error);
            }
        };
        let result = loop {
            match job.advance() {
                Ok(Some(QueryResponse::Preview(response))) => break Ok(response),
                Ok(None) => {}
                Ok(Some(_)) => panic!("preview response"),
                Err(error) => break Err(error),
            }
        };
        self.facts.store.return_query_reader(job.finish()?);
        result
    }
    fn day_with_rules(&mut self, rules: Arc<RuleSnapshot>) -> wire::query::QueryDayResponse {
        let mut reader = self.facts.store.take_query_reader();
        let completed = QueryJob::start(
            self.limits,
            &mut reader,
            self.facts.request_day(),
            rules,
            || Ok(quartz_schema::state::Weekday::Monday),
        )
        .expect("query day start")
        .run_measured()
        .expect("query day");
        self.facts.store.return_query_reader(completed.reader);
        let QueryResponse::Day(day) = completed.response else {
            panic!("day")
        };
        day
    }
    fn day_category_totals(
        day: &wire::query::QueryDayResponse,
    ) -> Vec<wire::rules::PreviewCategoryRank> {
        let mut by_id: BTreeMap<Option<wire::query::CategoryId>, wire::rules::PreviewCategoryRank> =
            BTreeMap::new();
        for hour in &day.hours {
            for bucket in &hour.categories {
                if bucket.duration_ms > 0 {
                    by_id
                        .entry(bucket.category.id())
                        .or_insert_with(|| wire::rules::PreviewCategoryRank {
                            category: bucket.category.clone(),
                            active_ms: 0,
                        })
                        .active_ms += bucket.duration_ms;
                }
            }
        }
        let mut categories: Vec<_> = by_id.into_values().collect();
        categories.sort_by(|left, right| {
            right
                .active_ms
                .cmp(&left.active_ms)
                .then(left.category.id().cmp(&right.category.id()))
        });
        categories
    }
}

#[test]
fn preview_uses_the_supplied_rule_budget_and_returns_its_reader() {
    let mut fixture = Fixture::new(0);
    fixture.limits.max_rule_response_bytes = 0;
    let text = Fixture::text("classification", Fixture::classification());
    let body = fixture.edit_body(&text);
    assert!(matches!(
        fixture.run(body),
        Err(RunQueryError::RejectQueryError {
            error: DataError {
                kind: DataErrorKind::BadRequest,
                ..
            }
        })
    ));
    let reader = fixture
        .facts
        .store
        .take_query_reader()
        .expect("returned reader");
    fixture.facts.store.return_query_reader(reader);
}

#[test]
fn production_and_draft_totals_equal_query_day() {
    let mut fixture = Fixture::new(4);
    fixture.facts.mask_idle(1000, 2000);
    fixture.facts.annotate(
        1,
        wire::annotations::AnnotationKind::OfflineActivity,
        1000,
        2000,
        Some(wire::BuiltinCategory::Learning),
    );
    fixture.facts.annotate(
        2,
        wire::annotations::AnnotationKind::CategoryOverride,
        2000,
        3000,
        Some(wire::BuiltinCategory::Development),
    );
    let text = Fixture::text("classification", Fixture::classification());
    let body = fixture.edit_body(&text);
    let draft = preview_request(body.clone())
        .expect("decode")
        .mutation
        .draft(&fixture.registry, fixture.limits.max_rule_response_bytes)
        .expect("draft");
    let before_day = fixture.day_with_rules(fixture.registry.snapshots().load());
    let after_day = fixture.day_with_rules(draft);
    let response = fixture.run(body).expect("preview");
    assert_eq!(
        response.totals.before.active_ms,
        before_day.metrics.active_ms
    );
    assert_eq!(response.totals.after.active_ms, after_day.metrics.active_ms);
    assert_eq!(
        response.totals.before.categories,
        Fixture::day_category_totals(&before_day)
    );
    assert_eq!(
        response.totals.after.categories,
        Fixture::day_category_totals(&after_day)
    );
    assert_eq!(response.document_change_count, 0);
    assert_eq!(response.further_hidden_count, 0);
    assert!(!response.samples_truncated);
}

#[test]
fn shadowed_rules_distinguish_condition_matches_from_effective_time() {
    let mut fixture = Fixture::new(4);
    fixture.facts.mask_idle(1000, 2000);
    let body = fixture.edit_body(&Fixture::text("classification", Fixture::classification()));
    let response = fixture.run(body).expect("classification preview");
    let first = response
        .rules
        .iter()
        .find(|row| row.rule == "user.preview/first@1")
        .expect("first");
    let shadowed = response
        .rules
        .iter()
        .find(|row| row.rule == "user.preview/shadowed@1")
        .expect("shadowed");
    assert_eq!(first.matched_count, 4);
    assert_eq!(first.matched_ms, 4000);
    assert_eq!(first.effective_ms, 3000);
    assert_eq!(shadowed.matched_count, 4);
    assert_eq!(shadowed.matched_ms, 4000);
    assert_eq!(shadowed.effective_ms, 0);

    let rules = format!(
        "{}{}",
        Fixture::extraction(),
        Fixture::extraction().replace("id='document'", "id='shadowed'")
    );
    let response = fixture
        .run(fixture.edit_body(&Fixture::text("extraction", &rules)))
        .expect("extraction preview");
    let selected = response
        .rules
        .iter()
        .find(|row| row.rule == "user.preview/document@1")
        .expect("selected");
    let shadowed = response
        .rules
        .iter()
        .find(|row| row.rule == "user.preview/shadowed@1")
        .expect("shadowed");
    assert_eq!(selected.matched_ms, 4000);
    assert_eq!(selected.effective_ms, 3000);
    assert_eq!(shadowed.matched_ms, 4000);
    assert_eq!(shadowed.effective_ms, 0);
    assert_eq!(response.document_change_count, 3);
}

#[test]
fn annotation_override_takes_precedence_over_rule_effective_time() {
    let mut fixture = Fixture::new(4);
    fixture.facts.annotate(
        1,
        wire::annotations::AnnotationKind::CategoryOverride,
        1000,
        3000,
        Some(wire::BuiltinCategory::Development),
    );
    let body = fixture.edit_body(&Fixture::text("classification", Fixture::classification()));
    let response = fixture.run(body).expect("preview");
    let first = response
        .rules
        .iter()
        .find(|row| row.rule == "user.preview/first@1")
        .expect("first");
    assert_eq!(first.matched_count, 4);
    assert_eq!(first.matched_ms, 4000);
    assert_eq!(first.effective_ms, 2000);
}

fn learning_ms(totals: &wire::rules::RulePreviewSideTotals) -> i64 {
    totals
        .categories
        .iter()
        .filter(|row| {
            matches!(&row.category, wire::query::CategoryRef::Classified { category } if category.builtin_key == Some(wire::BuiltinCategory::Learning))
        })
        .map(|row| row.active_ms)
        .sum()
}

#[test]
fn website_rule_addition_shares_boundaries_with_a_domainless_before_snapshot() {
    let mut fixture = Fixture::with_websites();
    let body = fixture.edit_body(&Fixture::text("classification", Fixture::website()));
    let before = fixture.registry.snapshots().load();
    let after = preview_request(body.clone())
        .expect("request")
        .mutation
        .draft(&fixture.registry, fixture.limits.max_rule_response_bytes)
        .expect("draft");
    assert!(
        !before
            .classification()
            .fields()
            .any(|field| field == domain::Field::Domain)
    );
    assert!(
        after
            .classification()
            .fields()
            .any(|field| field == domain::Field::Domain)
    );
    let before_day = fixture.day_with_rules(before);
    let after_day = fixture.day_with_rules(after);
    let response = fixture.run(body).expect("website preview");
    assert_eq!(
        response.totals.before.categories,
        Fixture::day_category_totals(&before_day)
    );
    assert_eq!(
        response.totals.after.categories,
        Fixture::day_category_totals(&after_day)
    );
    assert_eq!(response.totals.before.active_ms, 2_000);
    assert_eq!(response.totals.after.active_ms, 2_000);
    assert_eq!(learning_ms(&response.totals.before), 0);
    assert_eq!(learning_ms(&response.totals.after), 900);
    let rule = response
        .rules
        .iter()
        .find(|rule| rule.rule == "user.preview/github@1")
        .expect("website rule");
    assert_eq!(
        (rule.matched_count, rule.matched_ms, rule.effective_ms),
        (3, 900, 900)
    );
    assert_eq!(
        response
            .samples
            .iter()
            .map(|sample| (
                sample.start_utc_ms - fixture.facts.start,
                sample.end_utc_ms - fixture.facts.start
            ))
            .collect::<Vec<_>>(),
        vec![(100, 400), (700, 900), (1_100, 1_500)]
    );
    for sample in &response.samples {
        assert!(matches!(
            sample.before,
            wire::rules::RulePreviewOutput::Classification {
                category: wire::query::CategoryRef::Unclassified
            }
        ));
        assert!(
            matches!(&sample.after, wire::rules::RulePreviewOutput::Classification { category: wire::query::CategoryRef::Classified { category } } if category.builtin_key == Some(wire::BuiltinCategory::Learning))
        );
    }
}

#[test]
fn website_rule_disable_and_delete_read_the_before_only_domain_dependency() {
    for op in ["rule_sets.set_enabled", "rule_sets.delete"] {
        let mut fixture = Fixture::with_websites();
        fixture.install_website();
        let before = fixture.registry.snapshots().load();
        let mut mutation = json!({"key": "user.preview", "base_version": 1});
        if op == "rule_sets.set_enabled" {
            mutation["enabled"] = json!(false);
        }
        let body = json!({
            "mutation": {"op": op, "body": mutation},
            "start_date": FIXTURE_DATE,
            "end_date": "2025-01-03",
        });
        let after = preview_request(body.clone())
            .expect("request")
            .mutation
            .draft(&fixture.registry, fixture.limits.max_rule_response_bytes)
            .expect("draft");
        assert!(
            before
                .classification()
                .fields()
                .any(|field| field == domain::Field::Domain)
        );
        assert!(
            !after
                .classification()
                .fields()
                .any(|field| field == domain::Field::Domain)
        );
        let before_day = fixture.day_with_rules(before.clone());
        let after_day = fixture.day_with_rules(after);
        let response = fixture.run(body).expect("website removal preview");
        assert_eq!(response.totals.before.active_ms, 2_000);
        assert_eq!(response.totals.after.active_ms, 2_000);
        assert_eq!(learning_ms(&response.totals.before), 900);
        assert_eq!(learning_ms(&response.totals.after), 0);
        assert_eq!(
            response.totals.before.categories,
            Fixture::day_category_totals(&before_day)
        );
        assert_eq!(
            response.totals.after.categories,
            Fixture::day_category_totals(&after_day)
        );
        assert!(
            !response
                .rules
                .iter()
                .any(|rule| rule.rule.starts_with("user.preview/github@"))
        );
        assert!(Arc::ptr_eq(&before, &fixture.registry.snapshots().load()));
    }
}

#[test]
fn website_rule_shadowing_and_category_override_preserve_match_time() {
    let mut fixture = Fixture::with_websites();
    let winner = Fixture::website()
        .replace("id='github'", "id='winner'")
        .replace("builtin:learning", "builtin:development");
    let text = Fixture::text("classification", &format!("{winner}{}", Fixture::website()));
    let response = fixture
        .run(fixture.edit_body(&text))
        .expect("shadowed website preview");
    let shadowed = response
        .rules
        .iter()
        .find(|rule| rule.rule == "user.preview/github@1")
        .expect("shadowed website rule");
    assert_eq!(shadowed.matched_ms, 900);
    assert_eq!(shadowed.effective_ms, 0);
    let winner = response
        .rules
        .iter()
        .find(|rule| rule.rule == "user.preview/winner@1")
        .expect("winning website rule");
    assert_eq!(winner.effective_ms, 900);

    fixture.facts.annotate(
        1,
        wire::annotations::AnnotationKind::CategoryOverride,
        200,
        800,
        Some(wire::BuiltinCategory::Development),
    );
    let response = fixture
        .run(fixture.edit_body(&Fixture::text("classification", Fixture::website())))
        .expect("manual category preview");
    let rule = response
        .rules
        .iter()
        .find(|rule| rule.rule == "user.preview/github@1")
        .expect("website rule");
    assert_eq!(rule.matched_ms, 900);
    assert_eq!(rule.effective_ms, 600);
    assert_eq!(learning_ms(&response.totals.after), 600);
}

#[test]
fn website_preview_restarts_paged_web_reads_after_an_empty_logical_day() {
    let mut fixture = Fixture::new(1);
    for index in 0..300 {
        fixture.facts.insert_web_interval(
            1,
            1,
            index * 2,
            WebIntervalEnd::Closed(index * 2 + 2),
            Some(if index % 2 == 0 {
                "github.com"
            } else {
                "other.example"
            }),
        );
    }
    let mut body = fixture.edit_body(&Fixture::text("classification", Fixture::website()));
    body["start_date"] = json!("2025-01-01");
    let response = fixture.run(body).expect("two-day website preview");
    assert_eq!(response.totals.before.active_ms, 1_000);
    assert_eq!(response.totals.after.active_ms, 1_000);
    assert_eq!(learning_ms(&response.totals.before), 0);
    assert_eq!(learning_ms(&response.totals.after), 300);
    let rule = response
        .rules
        .iter()
        .find(|rule| rule.rule == "user.preview/github@1")
        .expect("website rule");
    assert_eq!(
        (rule.matched_count, rule.matched_ms, rule.effective_ms),
        (150, 300, 300)
    );
    assert!(response.samples_truncated);
}

#[test]
fn privacy_redacts_hidden_title_samples_and_counts_further_hidden_facts() {
    let mut fixture = Fixture::new(4);
    fixture.facts.mask_idle(1000, 2000);
    let privacy_body = fixture.edit_body(&Fixture::text("privacy", Fixture::privacy()));
    let privacy = fixture.run(privacy_body).expect("privacy preview");
    assert_eq!(privacy.further_hidden_count, 4);
    assert_eq!(privacy.totals.before, privacy.totals.after);
    assert!(
        !serde_json::to_string(&privacy.samples)
            .expect("privacy samples")
            .contains("private title fixture")
    );

    let mut hidden_fixture = Fixture::new(4);
    hidden_fixture.facts.hide_titles();
    let hidden_privacy = hidden_fixture
        .run(hidden_fixture.edit_body(&Fixture::text("privacy", Fixture::privacy())))
        .expect("already hidden titles");
    assert_eq!(hidden_privacy.further_hidden_count, 0);
    assert!(
        !serde_json::to_string(&hidden_privacy.samples)
            .expect("hidden samples")
            .contains("private title fixture")
    );
    let extraction = hidden_fixture
        .run(hidden_fixture.edit_body(&Fixture::text("extraction", Fixture::extraction())))
        .expect("extraction on hidden titles");
    assert!(extraction.samples.is_empty());
    assert_eq!(extraction.document_change_count, 0);
}

#[test]
fn seven_day_bound_and_invalid_dates_are_enforced() {
    let mut fixture = Fixture::new(4);
    let text = Fixture::text("classification", Fixture::classification());
    let mut seven_days = fixture.edit_body(&text);
    seven_days["start_date"] = json!("2024-12-27");
    seven_days["end_date"] = json!("2025-01-03");
    let response = fixture.run(seven_days).expect("seven logical days");
    assert_eq!(response.totals.after.active_ms, 4000);

    for (start, end) in [
        ("2025-01-02", "2025-01-02"),
        ("2025-01-03", "2025-01-02"),
        ("2024-12-26", "2025-01-03"),
    ] {
        let mut bad = fixture.edit_body(&text);
        bad["start_date"] = json!(start);
        bad["end_date"] = json!(end);
        assert_eq!(
            fixture.run(bad).expect_err("invalid range").kind(),
            DataErrorKind::InvalidRange
        );
    }
}

#[test]
fn rules_text_import_mutation_evaluates_without_persisting() {
    let mut fixture = Fixture::new(4);
    let before = fixture.registry.snapshots().load();
    let body = fixture.body(
        "rules_text.import",
        "user.imported",
        &Fixture::text("classification", Fixture::classification())
            .replace("user.preview", "user.imported"),
    );
    let response = fixture.run(body).expect("import preview");
    let rule = response
        .rules
        .iter()
        .find(|row| row.rule == "user.imported/first@1")
        .expect("imported rule");
    assert_eq!(rule.effective_ms, 4000);
    assert!(Arc::ptr_eq(&before, &fixture.registry.snapshots().load()));
}

#[test]
fn website_rules_text_import_previews_shared_web_pieces_without_persisting() {
    let mut fixture = Fixture::with_websites();
    let before = fixture.registry.snapshots().load();
    let body = fixture.body(
        "rules_text.import",
        "user.imported",
        &Fixture::text("classification", Fixture::website())
            .replace("user.preview", "user.imported"),
    );
    let response = fixture.run(body).expect("website import preview");
    assert_eq!(learning_ms(&response.totals.before), 0);
    assert_eq!(learning_ms(&response.totals.after), 900);
    let rule = response
        .rules
        .iter()
        .find(|rule| rule.rule == "user.imported/github@1")
        .expect("imported website rule");
    assert_eq!(rule.matched_ms, 900);
    assert_eq!(rule.effective_ms, 900);
    assert!(Arc::ptr_eq(&before, &fixture.registry.snapshots().load()));
    let reopened = RegistryShell::open(
        &mut fixture.facts.store,
        UtcInstant::try_from(0).expect("UTC"),
    )
    .expect("reload persisted rules");
    assert!(
        !reopened
            .snapshots()
            .load()
            .state()
            .sets()
            .contains_key(&"user.imported".parse().expect("key"))
    );
}

#[test]
fn protocol_rule_previews_are_rejected_before_taking_the_reader() {
    let mut fixture = Fixture::new(1);
    let before = fixture.registry.snapshots().load();
    for (kind, rules) in [
        (
            "precedent",
            "precedent={chain_id=1,chain_generation=0}\n[[rule]]\nid='allowed'\nlabel='Allowed activity'\nwhen=[{field='app.exe_name',op='equals',value='editor.exe'}]\n",
        ),
        (
            "policy_check",
            "[[rule]]\nid='first'\nlabel='First activity'\npredicate={kind='active_time',edge='first',comparison='before',time='09:00'}\n",
        ),
    ] {
        let text = Fixture::text(kind, rules);
        domain::RuleSet::parse(
            "preview.toml",
            &text,
            domain::ParseContext {
                origin: domain::RuleOrigin::User,
                references: before.state().references(),
            },
        )
        .expect("valid protocol rules");
        for operation in ["rule_sets.edit", "rules_text.import"] {
            let request = preview_request(fixture.body(operation, "user.preview", &text))
                .expect("preview request");
            let mut reader = fixture.facts.store.take_query_reader();
            let error = PreviewJob::start(
                crate::store::test_support::QUERY_LIMITS,
                &mut reader,
                request,
                &fixture.registry,
            )
            .expect_err("protocol previews are unsupported");
            assert!(matches!(error, RunQueryError::RejectQueryError {
                    error: DataError { kind: DataErrorKind::BadRequest, msg: Some(ref message) }
                } if message == "previews for precedent and policy_check rules are not supported"));
            fixture
                .facts
                .store
                .return_query_reader(reader.expect("rejected preview retains the reader"));
            assert!(Arc::ptr_eq(&before, &fixture.registry.snapshots().load()));
        }
    }
}

#[test]
fn oversized_or_capped_samples_truncate_and_set_flag_without_error() {
    let mut fixture = Fixture::new(60);
    let capped = fixture
        .run(fixture.edit_body(&Fixture::text("classification", Fixture::classification())))
        .expect("capped preview");
    assert_eq!(capped.samples.len(), wire::rules::PREVIEW_MAX_SAMPLES);
    assert!(capped.samples_truncated);

    let mut small = Fixture::new(4);
    let mut response = small
        .run(small.edit_body(&Fixture::text("extraction", Fixture::extraction())))
        .expect("extraction preview");
    assert_eq!(response.samples.len(), 4);
    assert!(!response.samples_truncated);
    let huge =
        "x".repeat(crate::store::test_support::QUERY_LIMITS.max_document_reference_bytes / 4);
    for sample in &mut response.samples {
        if let wire::rules::RulePreviewOutput::Extraction { extraction } = &mut sample.after {
            extraction.document = Some(huge.clone());
        }
    }
    let fitted = fit_preview_response(
        response,
        crate::store::test_support::QUERY_LIMITS.max_response_bytes,
    )
    .expect("frame fit");
    assert!(fitted.samples_truncated);
    assert!(fitted.samples.len() < 4);
    let encoded = serde_json::to_vec(&fitted).expect("bounded preview JSON");
    assert!(encoded.len() <= crate::store::test_support::QUERY_LIMITS.max_response_bytes);
}

fn preview_request(body: Value) -> Result<PreviewRequest, DataError> {
    let request: wire::rules::RulesPreviewRequest =
        serde_json::from_value(body).map_err(|_| DataError::new(DataErrorKind::BadRequest))?;
    request.try_into()
}

#[test]
fn preview_job_uses_the_supplied_response_budget() {
    let mut fixture = Fixture::new(4);
    let body = fixture.edit_body(&Fixture::text("extraction", Fixture::extraction()));
    let full = fixture.run(body.clone()).expect("full preview");
    assert!(!full.samples.is_empty());
    let budget = JsonBytes::measure(&full).expect("encoded preview") - 1;
    fixture.limits.max_response_bytes = budget;
    let fitted = fixture.run(body).expect("bounded preview");
    assert!(fitted.samples_truncated);
    assert!(fitted.samples.len() < full.samples.len());
    assert!(JsonBytes::measure(&fitted).expect("encoded bounded preview") <= budget);
    assert_eq!(fitted.totals, full.totals);
    assert_eq!(fitted.document_change_count, full.document_change_count);
}
