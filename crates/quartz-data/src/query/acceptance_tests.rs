//! Query extraction cache acceptance tests.
use super::classification::{Classifier, ExtractedTitle};
use super::tests::{categories, classified_window, edit_foreground};
use crate::store::query::test_support::QueryFixture;
use quartz_domain::{
    facts::{ApplicationId, CaptureLevel, Foreground, TitleId},
    rules::{Field, FieldSnapshot, registry::RuleSnapshot},
};
use std::sync::Arc;
fn direct_extract(rules: &RuleSnapshot, row: &Foreground) -> Option<ExtractedTitle> {
    if !Classifier::accepts_extraction(row) {
        return None;
    }
    let fields = FieldSnapshot::from_foreground(
        row,
        rules
            .extraction()
            .fields()
            .chain([Field::RawTitle, Field::DisplayName]),
        None,
    );
    Some(rules.extraction().extract(&fields))
}
#[test]
fn extraction_cache_matches_direct_computation() {
    let mut fixture = QueryFixture::new(0);
    let rules = fixture.rules();
    let mut cached = Classifier::new(rules.clone(), categories());

    struct RowSpec {
        app_id: i64,
        exe: &'static str,
        display_name: &'static str,
        title_id: Option<i64>,
        title: Option<&'static str>,
        level: CaptureLevel,
    }
    let specs = [
        RowSpec {
            app_id: 1,
            exe: "code.exe",
            display_name: "Visual Studio Code",
            title_id: Some(1),
            title: Some("main.rs - Quartz - Visual Studio Code"),
            level: CaptureLevel::Full,
        },
        // Exact repeat of (app_id, title_id, level) exercises the extraction cache hit path.
        RowSpec {
            app_id: 1,
            exe: "code.exe",
            display_name: "Visual Studio Code",
            title_id: Some(1),
            title: Some("main.rs - Quartz - Visual Studio Code"),
            level: CaptureLevel::Full,
        },
        RowSpec {
            app_id: 1,
            exe: "code.exe",
            display_name: "Visual Studio Code",
            title_id: Some(2),
            title: Some("● main.rs - Quartz - Visual Studio Code"),
            level: CaptureLevel::Full,
        },
        RowSpec {
            app_id: 2,
            exe: "winword.exe",
            display_name: "Word",
            title_id: Some(3),
            title: Some("Spec.docx - Microsoft Word"),
            level: CaptureLevel::Full,
        },
        RowSpec {
            app_id: 3,
            exe: "chrome.exe",
            display_name: "Google Chrome",
            title_id: Some(4),
            title: Some("Docs - Google Chrome - Work"),
            level: CaptureLevel::Full,
        },
        RowSpec {
            app_id: 4,
            exe: "windowsterminal.exe",
            display_name: "Windows Terminal",
            title_id: Some(5),
            title: Some("nvim Cargo.toml - Windows Terminal"),
            level: CaptureLevel::Full,
        },
        RowSpec {
            app_id: 4,
            exe: "windowsterminal.exe",
            display_name: "Windows Terminal",
            title_id: Some(6),
            title: Some("pwsh"),
            level: CaptureLevel::Full,
        },
        RowSpec {
            app_id: 5,
            exe: "custom-notes.exe",
            display_name: "Custom Notes",
            title_id: Some(7),
            title: Some("Design Notes - Custom Notes"),
            level: CaptureLevel::Full,
        },
        RowSpec {
            app_id: 5,
            exe: "custom-notes.exe",
            display_name: "Custom Notes",
            title_id: Some(8),
            title: Some(""),
            level: CaptureLevel::Full,
        },
        RowSpec {
            app_id: 5,
            exe: "custom-notes.exe",
            display_name: "Custom Notes",
            title_id: None,
            title: None,
            level: CaptureLevel::Full,
        },
        RowSpec {
            app_id: 1,
            exe: "code.exe",
            display_name: "Visual Studio Code",
            title_id: Some(1),
            title: Some("main.rs - Quartz - Visual Studio Code"),
            level: CaptureLevel::TitleHidden,
        },
        RowSpec {
            app_id: 1,
            exe: "code.exe",
            display_name: "Visual Studio Code",
            title_id: Some(1),
            title: Some("main.rs - Quartz - Visual Studio Code"),
            level: CaptureLevel::Excluded,
        },
    ];

    let rows: Vec<Foreground> = specs
        .iter()
        .enumerate()
        .map(|(index, spec)| {
            let id = i64::try_from(index + 1).expect("row id");
            let crate::query::input::InputRow::Foreground(mut row) =
                classified_window(id, id * 10, id * 10 + 10, spec.exe)
            else {
                panic!("classified_window returns Foreground");
            };
            edit_foreground(&mut row, spec.level, |content| {
                let app = Arc::make_mut(content.app.as_mut().expect("app"));
                app.id = ApplicationId(spec.app_id);
                app.display_name = spec.display_name.into();
                content.title_id = spec.title_id.map(TitleId);
                content.title = spec.title.map(str::to_owned);
            });
            row
        })
        .collect();

    let first = cached
        .extract(&rows[0])
        .expect("initial VS Code extraction");
    let repeated = cached.extract(&rows[1]).expect("cached VS Code extraction");
    assert!(
        Arc::ptr_eq(&first, &repeated),
        "repeated (app, title_id, level) must hit the query-scoped extraction cache"
    );
    assert_eq!(
        Some((*first).clone()),
        direct_extract(&rules, &rows[0]),
        "first cached extraction must match direct RuleSnapshot computation"
    );

    for (index, row) in rows.iter().enumerate() {
        let got = cached.extract(row).map(|value| (*value).clone());
        let expected = direct_extract(&rules, row);
        assert_eq!(got, expected, "row {index} mismatch before daily reset");
    }

    cached.reset_day();
    for (index, row) in rows.iter().enumerate() {
        let got = cached.extract(row).map(|value| (*value).clone());
        let expected = direct_extract(&rules, row);
        assert_eq!(got, expected, "row {index} mismatch after daily reset");
    }
}
