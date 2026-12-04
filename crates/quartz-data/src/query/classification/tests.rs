use super::*;
use crate::query::tests::{categories, classified_window, classifier, edit_foreground};
use quartz_domain::{
    facts::ForegroundContent,
    rules::registry::{RegistryCommand, RegistryState, RuleRegistry},
};

fn foreground() -> Foreground {
    let crate::query::input::InputRow::Foreground(row) = classified_window(1, 0, 10, "code.exe")
    else {
        panic!("foreground fixture");
    };
    row
}

fn isolated_classifier(field: Field) -> Classifier {
    let categories = categories();
    let mut references = quartz_domain::rules::ReferenceCatalog::default();
    let learning = categories
        .iter()
        .find(|category| {
            category.builtin_key == Some(quartz_domain::categories::BuiltinCategory::Learning)
        })
        .expect("learning category");
    references.insert_category(&learning.uuid.0, Some("learning"), Some("Learning"));
    let mut registry = RuleRegistry::from_state(RegistryState::new(Default::default(), references))
        .expect("registry");
    let source = format!(
        "format='quartz-rules/1'\n[set]\nkey='user.single'\nkind='classification'\nname='Single field'\n[[rule]]\nid='match'\nlabel='Match field'\ncategory='Learning'\nwhen=[{{field='{}',op='contains',value='document'}}]",
        field.as_str()
    );
    let decision = registry
        .decide(RegistryCommand::Apply {
            key: "user.single".parse().expect("key"),
            file: "single.toml".into(),
            text: source,
            base_version: 0,
        })
        .into_parts();
    decision.reply.expect("install decision");
    registry
        .committed(decision.outcome.expect("write"))
        .expect("publish");
    Classifier::new(registry.snapshots().load(), categories)
}

#[test]
fn extraction_is_shared_by_application_title_and_snapshot_and_obeys_privacy() {
    let mut classifier = classifier(&[]);
    let mut row = foreground();
    edit_foreground(&mut row, CaptureLevel::Full, |content| {
        content.title = Some("● facts.rs - Quartz - Visual Studio Code".into());
    });
    let first = classifier.extract(&row).expect("full extraction");
    assert_eq!(first.fields.document.as_deref(), Some("facts.rs"));
    assert_eq!(first.fields.project.as_deref(), Some("Quartz"));
    assert_eq!(
        first.extractor_rule.as_deref(),
        Some("builtin.extraction/vscode-project@1")
    );
    assert!(first.fields.dirty);
    row.span.id.0 += 1;
    edit_foreground(&mut row, CaptureLevel::Full, |content| {
        content.window_class = Some("AnotherWindowClass".into());
    });
    assert!(Arc::ptr_eq(
        &first,
        &classifier.extract(&row).expect("same title")
    ));
    assert_eq!(classifier.extractions.len(), 1);
    edit_foreground(&mut row, CaptureLevel::Full, |content| {
        content.title_id = Some(TitleId(2));
        content.title = Some("other.rs - Quartz - Visual Studio Code".into());
    });
    assert!(!Arc::ptr_eq(
        &first,
        &classifier.extract(&row).expect("another title")
    ));
    assert_eq!(classifier.extractions.len(), 2);
    edit_foreground(&mut row, CaptureLevel::Full, |content| {
        Arc::make_mut(content.app.as_mut().expect("app")).id = ApplicationId(2);
    });
    classifier.extract(&row).expect("another app");
    assert_eq!(classifier.extractions.len(), 3);
    let mut another_query = crate::query::tests::classifier(&[]);
    assert!(!Arc::ptr_eq(
        &first,
        &another_query.extract(&foreground()).expect("new query")
    ));
    for level in [CaptureLevel::TitleHidden, CaptureLevel::Excluded] {
        let hidden = Foreground::new(
            row.span.clone(),
            row.kind.clone(),
            level,
            ForegroundContent {
                app: row.visible_app().cloned(),
                title: Some("private".into()),
                title_id: Some(TitleId(3)),
                ..Default::default()
            },
        );
        assert!(classifier.extract(&hidden).is_none());
    }
    assert_eq!(classifier.extractions.len(), 3);
}

#[test]
fn classification_cache_uses_only_effective_field_dependencies() {
    for field in [
        Field::ExeName,
        Field::RawTitle,
        Field::NormalizedTitle,
        Field::Document,
        Field::Project,
        Field::Profile,
        Field::WindowClass,
        Field::Domain,
    ] {
        let mut classifier = isolated_classifier(field);
        let mut row = foreground();
        classifier.classify(&row, None, None);
        let key = classifier.cache.keys().next().expect("cache key");
        let needs_extraction = matches!(
            field,
            Field::NormalizedTitle | Field::Document | Field::Project | Field::Profile
        );
        assert_eq!(
            key.app.is_some(),
            field == Field::ExeName || needs_extraction
        );
        assert_eq!(
            key.title.is_some(),
            field == Field::RawTitle || needs_extraction
        );
        edit_foreground(&mut row, CaptureLevel::Full, |content| {
            content.title_id = Some(TitleId(2));
            content.title = Some("another document".into());
        });
        classifier.classify(&row, None, None);
        let title_entries = if field == Field::RawTitle || needs_extraction {
            2
        } else {
            1
        };
        assert_eq!(classifier.cache.len(), title_entries, "{field:?}");
        edit_foreground(&mut row, CaptureLevel::Full, |content| {
            content.window_class = Some("document".into());
        });
        let matched = classifier.classify(&row, None, None);
        assert_eq!(
            classifier.cache.len(),
            title_entries + usize::from(field == Field::WindowClass),
            "{field:?}"
        );
        if field == Field::WindowClass {
            assert!(matches!(
                classifier.result(matched).category,
                CategoryRef::Classified { .. }
            ));
            edit_foreground(&mut row, CaptureLevel::TitleHidden, |_| {});
            let matched = classifier.classify(&row, None, None);
            assert!(matches!(
                classifier.result(matched).category,
                CategoryRef::Classified { .. }
            ));
        }
        let entries = classifier.cache.len();
        let without_domain = classifier.classify(&row, None, None);
        let matching_domain = DomainName::parse("document.example").expect("matching domain");
        let other_domain = DomainName::parse("other.example").expect("another domain");
        let matched = classifier.classify(&row, None, Some(&matching_domain));
        let other = classifier.classify(&row, None, Some(&other_domain));
        if field == Field::Domain {
            assert!(matches!(
                classifier.result(matched).category,
                CategoryRef::Classified { .. }
            ));
            assert_eq!(classifier.result(other).category, CategoryRef::Unclassified);
            assert_eq!(
                classifier.result(without_domain).category,
                CategoryRef::Unclassified
            );
            assert_eq!(classifier.cache.len(), entries + 2);
            let normalized = DomainName::parse("DOCUMENT.EXAMPLE.").expect("equivalent domain");
            let repeated = classifier.classify(&row, None, Some(&normalized));
            assert_eq!(matched.0, repeated.0);
            assert_eq!(classifier.cache.len(), entries + 2);
            let debug = format!("{:?}", classifier.cache);
            assert!(!debug.contains(matching_domain.as_ascii()));
            assert!(!debug.contains(other_domain.as_ascii()));
            assert!(debug.contains("[redacted]"));
        } else {
            assert_eq!(matched.0, without_domain.0, "{field:?}");
            assert_eq!(other.0, without_domain.0, "{field:?}");
            assert_eq!(classifier.cache.len(), entries, "{field:?}");
            assert!(classifier.cache.keys().all(|key| key.domain.is_none()));
        }
        assert_eq!(classifier.classify(&row, None, None).0, without_domain.0);
        let entries = classifier.cache.len();
        edit_foreground(&mut row, CaptureLevel::Excluded, |_| {});
        let excluded = classifier.classify(&row, None, Some(&matching_domain));
        assert!(matches!(
            classifier.result(excluded).category,
            CategoryRef::Unclassified
        ));
        assert_eq!(classifier.cache.len(), entries);
    }
}

#[test]
fn builtin_application_results_reuse_classification_while_every_title_is_extracted() {
    let mut classifier = classifier(&[
        "format='quartz-rules/1'\n[set]\nkey='user.web'\nkind='classification'\nname='Website'\nparent='builtin.classification'\n[[rule]]\nid='browser'\nlabel='Browser website'\npriority=80\ncategory='builtin:learning'\nwhen=[{field='app.exe_name',op='equals',value='firefox.exe'},{field='web.domain',op='domain_suffix',value='github.com'}]",
    ]);
    let first_domain = DomainName::parse("document.example").expect("first domain");
    let second_domain = DomainName::parse("other.example").expect("second domain");
    let mut row = foreground();
    let first = classifier.extract(&row).expect("first extraction");
    let first_result = classifier.classify(&row, Some(&first), Some(&first_domain));
    edit_foreground(&mut row, CaptureLevel::Full, |content| {
        content.title_id = Some(TitleId(2));
        content.title = Some("another document".into());
    });
    let second = classifier.extract(&row).expect("second extraction");
    let second_result = classifier.classify(&row, Some(&second), Some(&second_domain));
    assert_eq!(first_result.0, second_result.0);
    assert_eq!(
        classifier.classify(&row, Some(&second), None).0,
        second_result.0
    );
    assert!(classifier.required_fields.contains(&Field::Domain));
    assert!(classifier.cache.keys().all(|key| key.domain.is_none()));
    assert_eq!(classifier.extractions.len(), 2);
    assert_eq!(
        classifier.cache.len(),
        1,
        "document rules for another application do not add a title dependency"
    );
    assert!(!Arc::ptr_eq(&first, &second));
    assert!(
        classifier.classifiers[&Some(ApplicationId(1))]
            .classifier
            .fields()
            .next()
            .is_none()
    );
}

#[test]
fn daily_reset_releases_results_and_retains_application_plans() {
    const TITLES_PER_DAY: i64 = 4100;
    const DAYS: i64 = 3;
    let mut classifier = isolated_classifier(Field::RawTitle);
    let mut row = foreground();
    for day in 0..DAYS {
        for title in 0..TITLES_PER_DAY {
            edit_foreground(&mut row, CaptureLevel::Full, |content| {
                content.title_id = Some(TitleId(day * TITLES_PER_DAY + title));
                content.title = Some(format!("document {day} {title}").into());
            });
            let extraction = classifier.extract(&row).expect("visible extraction");
            let id = classifier.classify(&row, Some(&extraction), None);
            assert!(matches!(
                classifier.result(id).category,
                CategoryRef::Classified { .. }
            ));
        }
        assert_eq!(
            classifier.extractions.len(),
            usize::try_from(TITLES_PER_DAY).expect("title count")
        );
        assert!(!classifier.cache.is_empty());
        classifier.reset_day();
        assert!(classifier.extractions.is_empty());
        let daily_titles = usize::try_from(TITLES_PER_DAY).expect("title count");
        assert!(classifier.extractions.capacity() < daily_titles);
        assert!(classifier.cache.capacity() < daily_titles);
        assert!(classifier.results.capacity() < daily_titles);
        assert_eq!(classifier.extractors.len(), 1);
        assert_eq!(classifier.classifiers.len(), 1);
        assert!(classifier.cache.is_empty());
        assert_eq!(classifier.results.len(), 1);
    }
}

#[test]
fn domain_cache_resets_daily_and_reuses_foreground_extraction() {
    let mut classifier = isolated_classifier(Field::Domain);
    let row = foreground();
    let matching = DomainName::parse("document.example").expect("matching domain");
    let other = DomainName::parse("other.example").expect("another domain");
    for _ in 0..3 {
        let extraction = classifier.extract(&row).expect("foreground extraction");
        for (domain, classified) in [
            (None, false),
            (Some(&matching), true),
            (Some(&other), false),
        ] {
            let id = classifier.classify(&row, Some(&extraction), domain);
            assert_eq!(
                matches!(
                    classifier.result(id).category,
                    CategoryRef::Classified { .. }
                ),
                classified
            );
            assert!(Arc::ptr_eq(
                &extraction,
                &classifier.extract(&row).expect("same extraction")
            ));
        }
        assert_eq!(classifier.cache.len(), 3);
        assert_eq!(classifier.extractions.len(), 1);
        assert_eq!(classifier.extractors.len(), 1);
        assert_eq!(classifier.classifiers.len(), 1);
        classifier.reset_day();
        assert!(classifier.cache.is_empty());
        assert!(classifier.extractions.is_empty());
        assert_eq!(classifier.extractors.len(), 1);
        assert_eq!(classifier.classifiers.len(), 1);
        assert_eq!(classifier.results.len(), 1);
    }
}

#[test]
fn parsed_domains_share_normalized_values_within_a_day_and_reset_between_days() {
    let mut classifier = isolated_classifier(Field::Domain);
    let host: Arc<str> = "DOCUMENT.example.".into();
    let first = classifier.parse_domain(&host).expect("valid domain");
    assert_eq!(first.as_ascii(), "document.example");
    for host in [
        "invalid domain",
        quartz_schema::browser::INTERNAL_BROWSER_DOMAIN,
        quartz_schema::browser::LOCAL_FILE_BROWSER_DOMAIN,
    ] {
        assert!(classifier.parse_domain(&Arc::from(host)).is_none());
        assert!(classifier.parse_domain(&Arc::from(host)).is_none());
    }
    let second = classifier
        .parse_domain(&Arc::from(host.as_ref()))
        .expect("cached domain");
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(classifier.domains.0.len(), 4);
    classifier.reset_day();
    assert!(classifier.domains.0.is_empty());
    assert_eq!(
        classifier.parse_domain(&host).as_deref(),
        Some(first.as_ref())
    );
    let debug = format!("{classifier:?}");
    assert!(!debug.contains(host.as_ref()));
    assert!(!debug.contains(first.as_ascii()));
}

#[test]
#[ignore = "offline classification micro-measurement"]
fn classification_micro_measurement() {
    use std::{hint::black_box, time::Instant};
    const ROWS: i64 = 200_000;
    let mut row = foreground();
    let mut classifier = classifier(&[]);
    let start = Instant::now();
    for _ in 0..ROWS {
        black_box(classifier.classify(black_box(&row), None, None));
    }
    eprintln!(
        "micro classification_hit_ms={:.3}",
        start.elapsed().as_secs_f64() * 1000.0
    );
    let start = Instant::now();
    for _ in 0..ROWS {
        black_box(classifier.extract(black_box(&row)));
    }
    eprintln!(
        "micro extraction_hit_ms={:.3}",
        start.elapsed().as_secs_f64() * 1000.0
    );
    let extraction = classifier.extract(&row).expect("extracted title");
    let start = Instant::now();
    for _ in 0..ROWS {
        black_box(crate::query::documents::DocumentIdentity::from_extraction(
            quartz_schema::query::ApplicationId(1),
            black_box(&extraction.fields),
        ));
    }
    eprintln!(
        "micro document_identity_ms={:.3}",
        start.elapsed().as_secs_f64() * 1000.0
    );
    let start = Instant::now();
    for id in 0..ROWS {
        edit_foreground(&mut row, CaptureLevel::Full, |content| {
            content.title_id = Some(TitleId(id))
        });
        black_box(classifier.extract(black_box(&row)));
        if id % 1000 == 0 {
            classifier.reset_day();
        }
    }
    eprintln!(
        "micro extraction_miss_ms={:.3}",
        start.elapsed().as_secs_f64() * 1000.0
    );
}
