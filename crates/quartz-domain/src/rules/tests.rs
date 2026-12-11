use super::registry::PrecedentBinding;
use super::*;
use crate::{domain_name::DomainName, text::NfcText};
use std::collections::BTreeMap;

fn catalog() -> ReferenceCatalog {
    let mut catalog = ReferenceCatalog::default();
    for builtin in crate::categories::BuiltinCategory::ALL {
        let name = (builtin == crate::categories::BuiltinCategory::Development).then_some("开发");
        catalog.insert_category(
            &crate::categories::builtin_uuid(builtin).0,
            Some(builtin.key()),
            name,
        );
    }
    catalog
}
fn user(source: &str) -> RuleSet {
    RuleSet::parse(
        "test.toml",
        source,
        ParseContext {
            origin: RuleOrigin::User,
            references: &catalog(),
        },
    )
    .expect("valid test rule set")
}
fn privacy(key: &str, parent: Option<&str>, rules: &str) -> RuleSet {
    let parent = parent
        .map(|p| format!("parent = '{p}'\n"))
        .unwrap_or_default();
    user(&format!(
        "format = 'quartz-rules/1'\n[set]\nkey = '{key}'\nkind = 'privacy'\nname = 'Test'\n{parent}{rules}"
    ))
}
fn rule(id: &str) -> String {
    format!(
        "\n[[rule]]\nid = '{id}'\nlabel = 'Hide'\nwhen = [{{ field = 'title.raw', op = 'contains', value = 'secret' }}]\npreset = 'title_hidden'\n"
    )
}
fn installed(set: RuleSet) -> InstalledSet {
    InstalledSet {
        set,
        version: 1,
        enabled: Enablement::Enabled,
        sibling_order: 0,
    }
}
fn overlay(target: &str) -> String {
    format!(
        "\n[[override]]\ntarget = '{target}'\nlabel = 'Private'\nwhen = [{{ field = 'title.raw', op = 'contains', value = 'secret' }}]\npreset = 'private_window'\n"
    )
}

#[test]
fn builtin_privacy_is_valid_and_all_language_variants_are_present() {
    let set = RuleSet::parse(
        "builtin-privacy.toml",
        BUILTIN_PRIVACY,
        ParseContext {
            origin: RuleOrigin::Builtin,
            references: &catalog(),
        },
    )
    .expect("valid embedded privacy rules");
    assert_eq!(set.header.key, "builtin.privacy");
    assert_eq!(set.content.rule.len(), 12);
    let compiled = Resolution::resolve(&[installed(set)], RuleKind::Privacy)
        .effective
        .compile()
        .expect("compile builtin");
    for (exe, class, title) in [
        ("msedge.exe", "Chrome_WidgetWin_1", "Page - InPrivate"),
        ("chrome.exe", "Chrome_WidgetWin_1", "新建无痕窗口"),
        ("chrome.exe", "Chrome_WidgetWin_1", "Incognito"),
        ("firefox.exe", "MozillaWindowClass", "页面 - 隐私浏览"),
        (
            "firefox.exe",
            "MozillaWindowClass",
            "Page - Private Browsing",
        ),
    ] {
        let snapshot = FieldSnapshot {
            text: BTreeMap::from([
                (Field::ExeName, NfcText::new(exe)),
                (Field::WindowClass, NfcText::new(class)),
                (Field::RawTitle, NfcText::new(title)),
            ]),
            domain: None,
        };
        assert_eq!(
            compiled.evaluate(&snapshot).privacy.web,
            WebAction::None,
            "{exe} {title}"
        );
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtractionFixture {
    exe: Option<String>,
    title: Option<String>,
    language: String,
    display_name: Option<String>,
    document: Option<String>,
    project: Option<String>,
    profile: Option<String>,
    dirty: bool,
    normalized_title: Option<String>,
    status: String,
    extractor_rule: Option<String>,
}

#[test]
fn builtin_extraction_matches_multilingual_fixtures_and_rejects_lookalikes() {
    let set = RuleSet::parse(
        "builtin-extraction.toml",
        BUILTIN_EXTRACTION,
        ParseContext {
            origin: RuleOrigin::Builtin,
            references: &catalog(),
        },
    )
    .expect("valid embedded extraction rules");
    set.validate_compilation().expect("bounded builtin regexes");
    let fixtures: Vec<ExtractionFixture> = serde_json::from_str(include_str!(
        "../../tests/fixtures/rules/builtin-extraction.json"
    ))
    .expect("extraction fixtures");
    for rule in &set.content.rule {
        let metadata = rule.builtin.as_ref().expect("builtin metadata");
        assert_eq!(metadata.verified, Some(false), "no live app verification");
        assert!(metadata.detector.is_some(), "detector for {}", rule.id);
        assert!(metadata.label_key.is_some(), "label for {}", rule.id);
        for language in ["zh-CN", "en"] {
            assert!(metadata.languages.iter().any(|value| value == language));
            let explanation = format!("builtin.extraction/{}@1", rule.id);
            assert!(
                fixtures.iter().any(|fixture| fixture.language == language
                    && fixture.extractor_rule.as_deref() == Some(&explanation)),
                "{} needs a {language} fixture",
                rule.id
            );
        }
    }
    let compiled = Resolution::resolve(&[installed(set)], RuleKind::Extraction)
        .effective
        .compile()
        .expect("compile builtin extraction");
    assert!(compiled.fields().all(super::model::field_is_app));
    for fixture in fixtures {
        let mut snapshot = FieldSnapshot::default();
        for (field, value) in [
            (Field::ExeName, &fixture.exe),
            (Field::RawTitle, &fixture.title),
            (Field::DisplayName, &fixture.display_name),
        ] {
            if let Some(value) = value {
                snapshot.text.insert(field, NfcText::new(value));
            }
        }
        let expected_status = match fixture.status.as_str() {
            "extracted" => ExtractionStatus::Extracted,
            "fallback" => ExtractionStatus::Fallback,
            "empty" => ExtractionStatus::Empty,
            "unknown" => ExtractionStatus::Unknown,
            value => panic!("invalid fixture status {value}"),
        };
        let result = compiled.evaluate(&snapshot);
        let direct = compiled.extract(&snapshot);
        assert_eq!(Some(&direct.fields), result.extraction.as_ref());
        assert_eq!(direct.extractor_rule, result.selected);
        assert_eq!(
            result.selected, fixture.extractor_rule,
            "provenance for {:?}: {:?}",
            fixture.exe, fixture.title
        );
        assert_eq!(
            result.extraction,
            Some(Extraction {
                document: fixture.document,
                project: fixture.project,
                profile: fixture.profile,
                dirty: fixture.dirty,
                normalized_title: fixture.normalized_title,
                status: expected_status,
            }),
            "outputs for {:?}: {:?}",
            fixture.exe,
            fixture.title
        );
    }
}
#[test]
fn user_files_reject_every_builtin_only_key() {
    for key in [
        "detector = 'builtin.browser_private'",
        "languages = ['en']",
        "verified = true",
        "label_key = 'privacy.label.private_window'",
    ] {
        let source = format!(
            "{}\n{key}\n",
            include_str!("../../tests/fixtures/rules/value.toml")
                .replace("value = \"\"", "value = \"secret\"")
        );
        let diagnostics = RuleSet::parse(
            "user.toml",
            &source,
            ParseContext {
                origin: RuleOrigin::User,
                references: &catalog(),
            },
        )
        .expect_err("builtin-only key")
        .into_diagnostics();
        assert!(
            diagnostics.iter().any(|d| d.code == DiagnosticCode::Key),
            "{key}"
        );
    }
}
#[test]
fn every_error_code_has_a_failing_fixture() {
    let fixtures = [
        ("format", DiagnosticCode::Format),
        ("key", DiagnosticCode::Key),
        ("set", DiagnosticCode::Set),
        ("parent", DiagnosticCode::Parent),
        ("target", DiagnosticCode::Target),
        ("conflict", DiagnosticCode::Conflict),
        ("field", DiagnosticCode::Field),
        ("op", DiagnosticCode::Op),
        ("value", DiagnosticCode::Value),
        ("regex", DiagnosticCode::Regex),
        ("ref", DiagnosticCode::Ref),
        ("dup", DiagnosticCode::Dup),
    ];
    for (name, code) in fixtures {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/rules/{name}.toml"));
        let source = std::fs::read_to_string(&path).expect("fixture exists");
        let diagnostics = match RuleSet::parse(
            &path.to_string_lossy(),
            &source,
            ParseContext {
                origin: RuleOrigin::User,
                references: &catalog(),
            },
        ) {
            Err(error) => error.into_diagnostics(),
            Ok(set) => {
                let mut sets = vec![installed(set)];
                if code == DiagnosticCode::Conflict {
                    sets.push(installed(privacy("user.root", None, &rule("one"))));
                    sets.push(installed(privacy(
                        "user.sibling",
                        Some("user.root"),
                        "[[disable]]\ntarget = 'user.root/one'\n",
                    )));
                }
                Resolution::resolve(&sets, RuleKind::Privacy).diagnostics
            }
        };
        assert!(
            diagnostics.iter().any(|d| d.code == code),
            "{name}: {diagnostics:?}"
        );
        assert!(
            diagnostics
                .iter()
                .all(|d| d.location.line > 0 && d.location.column > 0)
        );
    }
}
#[test]
fn diagnostics_collect_independent_failures_and_exact_unicode_locations() {
    let source = "format = 'quartz-rules/1'\n[set]\nkey = 'user.test'\nkind = 'privacy'\nname = '测试'\n[[rule]]\nid = 'a'\nlabel = '中文'; bad = 1\n";
    // TOML syntax errors use the parser's byte span without interpreting its message.
    let error = RuleSet::parse(
        "unicode.toml",
        source,
        ParseContext {
            origin: RuleOrigin::User,
            references: &catalog(),
        },
    )
    .expect_err("syntax error");
    assert_eq!(error.diagnostics()[0].location.line, 8);
    let source = source.replace("label = '中文'; bad = 1", "label = '中文'\npriority = 1001\nbad = 1\nwhen = [{ field = 'app.nope', op = 'nope', value = '' }]\npreset = 'wrong'");
    let errors = RuleSet::parse(
        "unicode.toml",
        &source,
        ParseContext {
            origin: RuleOrigin::User,
            references: &catalog(),
        },
    )
    .expect_err("many independent errors")
    .into_diagnostics();
    for code in [
        DiagnosticCode::Key,
        DiagnosticCode::Field,
        DiagnosticCode::Op,
        DiagnosticCode::Value,
    ] {
        assert!(errors.iter().any(|d| d.code == code), "{errors:?}");
    }
    let unknown = errors
        .iter()
        .find(|d| d.path == "rule[0].bad")
        .expect("unknown key diagnostic");
    assert_eq!((unknown.location.line, unknown.location.column), (10, 1));
    assert_eq!(&source[unknown.location.bytes.clone()], "bad");
    let field = errors
        .iter()
        .find(|d| d.code == DiagnosticCode::Field)
        .expect("field diagnostic");
    assert_eq!(&source[field.location.bytes.clone()], "'app.nope'");
}
#[test]
fn specification_examples_validate_current_capabilities() {
    let specification = include_str!("../../../../docs/rules/rule-format.md");
    let section = specification
        .split("## 5. 示例")
        .nth(1)
        .expect("examples section")
        .split("## 6. 版本")
        .next()
        .expect("section end");
    let mut count = 0;
    for block in section.split("```toml\n").skip(1) {
        let source = block.split("```").next().expect("example body");
        RuleSet::parse(
            "spec.toml",
            source,
            ParseContext {
                origin: RuleOrigin::User,
                references: &catalog(),
            },
        )
        .expect("supported specification example");
        count += 1;
    }
    assert_eq!(count, 2);
    for unknown_kind in ["script", "future"] {
        let source = format!(
            "format = 'quartz-rules/1'\n[set]\nkey = 'user.future'\nname = 'Future'\nkind = '{unknown_kind}'\n"
        );
        assert!(
            RuleSet::parse(
                "future.toml",
                &source,
                ParseContext {
                    origin: RuleOrigin::User,
                    references: &catalog()
                }
            )
            .expect_err("unknown rule kind")
            .diagnostics()
            .iter()
            .any(|d| d.code == DiagnosticCode::Set && d.path == "set.kind"),
            "{unknown_kind}"
        );
    }
}
#[test]
fn self_regulation_skill_policy_check_examples_parse() {
    let guide = include_str!(
        "../../../../docs/mcp/skills/quartz-self-regulation/references/policy-design.md"
    );
    let mut count = 0;
    for block in guide.split("```toml\n").skip(1) {
        let source = block.split("```").next().expect("example body");
        let set = RuleSet::parse(
            "policy-design.toml",
            source,
            ParseContext {
                origin: RuleOrigin::User,
                references: &catalog(),
            },
        )
        .expect("supported policy-design example");
        assert_eq!(set.header.kind, RuleKind::PolicyCheck);
        count += 1;
    }
    assert_eq!(count, 4);
}
#[test]
fn ancestors_only_and_sibling_conflicts() {
    let root = installed(privacy("user.root", None, &rule("one")));
    let child = installed(privacy(
        "user.child",
        Some("user.root"),
        &overlay("user.root/one"),
    ));
    let leaf = installed(privacy(
        "user.leaf",
        Some("user.child"),
        "[[disable]]\ntarget = 'user.root/one'\n",
    ));
    let resolved = Resolution::resolve(&[root.clone(), child.clone(), leaf], RuleKind::Privacy);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
    assert!(resolved.effective.rules.is_empty());
    assert_eq!(resolved.effective.suppressed.len(), 2);
    let sibling = installed(privacy(
        "user.sibling",
        Some("user.root"),
        "[[disable]]\ntarget = 'user.root/one'\n",
    ));
    assert!(
        Resolution::resolve(&[root, child, sibling], RuleKind::Privacy)
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::Conflict)
    );
    let own = installed(privacy(
        "user.own",
        None,
        &(rule("one") + &overlay("user.own/one")),
    ));
    assert!(
        Resolution::resolve(&[own], RuleKind::Privacy)
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::Target)
    );
}
#[test]
fn cycles_missing_parents_and_mixed_kinds_are_reported() {
    let a = installed(privacy("user.a", Some("user.b"), &rule("a")));
    let b = installed(privacy("user.b", Some("user.a"), &rule("b")));
    assert_eq!(
        Resolution::resolve(&[a, b], RuleKind::Privacy)
            .diagnostics
            .iter()
            .filter(|d| d.code == DiagnosticCode::Parent)
            .count(),
        2
    );
    let mut parent = installed(privacy("user.parent", None, &rule("a")));
    parent.set.header.kind = RuleKind::Extraction;
    let child = installed(privacy("user.child", Some("user.parent"), &rule("b")));
    assert!(
        Resolution::resolve(&[parent, child], RuleKind::Privacy)
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::Set)
    );
}
#[test]
fn priority_depth_preorder_and_hash_reversion() {
    let mut root = installed(privacy(
        "user.root",
        None,
        &(rule("first")
            + &rule("high").replace("label = 'Hide'", "label = 'Hide'\npriority = 100")),
    ));
    let child = installed(privacy("user.child", Some("user.root"), &rule("child")));
    let mut sibling = installed(privacy("user.sibling", Some("user.root"), &rule("sibling")));
    sibling.sibling_order = 1;
    let sets = vec![root.clone(), child, sibling];
    let effective = Resolution::resolve(&sets, RuleKind::Privacy).effective;
    assert_eq!(
        effective
            .rules
            .iter()
            .map(|r| r.rule.id.as_str())
            .collect::<Vec<_>>(),
        ["high", "child", "sibling", "first"]
    );
    let hash = effective.version_hash.clone();
    let mut changed = sets.clone();
    changed[1].sibling_order = 2;
    assert_ne!(
        hash,
        Resolution::resolve(&changed, RuleKind::Privacy)
            .effective
            .version_hash
    );
    changed = sets.clone();
    changed[0].enabled = Enablement::Disabled;
    assert!(
        Resolution::resolve(&changed, RuleKind::Privacy)
            .effective
            .rules
            .is_empty()
    );
    assert_ne!(
        hash,
        Resolution::resolve(&changed, RuleKind::Privacy)
            .effective
            .version_hash
    );
    changed = sets.clone();
    changed[0].set.content.rule.swap(0, 1);
    assert_ne!(
        hash,
        Resolution::resolve(&changed, RuleKind::Privacy)
            .effective
            .version_hash
    );
    root.set.content.rule[0].label = Some("Edited".into());
    changed[0] = root;
    assert_ne!(
        hash,
        Resolution::resolve(&changed, RuleKind::Privacy)
            .effective
            .version_hash
    );
    assert_eq!(
        hash,
        Resolution::resolve(&sets, RuleKind::Privacy)
            .effective
            .version_hash
    );
}
#[test]
fn content_hash_ignores_toml_layout_and_normalizes_idn() {
    let source = include_str!("../../tests/fixtures/rules/value.toml")
        .replace("value = \"\"", "value = \"secret\"");
    let one = user(&source);
    let two = user(&format!(
        "# comment\n{}",
        source.replace("name = \"Fixture\"", "name='Fixture'")
    ));
    assert_eq!(one.content.content_hash(), two.content.content_hash());
    assert_eq!(one.content.content_hash().as_str().len(), 64);
}
fn evaluate_condition(
    field: &str,
    op: &str,
    value: &str,
    extra: &str,
    snapshot: &FieldSnapshot,
) -> Evaluation {
    let source = format!(
        "[[rule]]\nid='one'\nlabel='Hide'\nwhen=[{{field='{field}',op='{op}',value='{value}'{extra}}}]\npreset='title_hidden'\n"
    );
    Resolution::resolve(
        &[installed(privacy("user.test", None, &source))],
        RuleKind::Privacy,
    )
    .effective
    .compile()
    .expect("compile")
    .evaluate(snapshot)
}
#[test]
fn literal_operators_fold_multilingual_text_and_respect_case() {
    let snapshot = FieldSnapshot {
        text: BTreeMap::from([(Field::RawTitle, NfcText::new("ＶＳ Straße 中文 e\u{301}"))]),
        domain: None,
    };
    for (op, value) in [
        ("contains", "strasse"),
        ("starts_with", "vs"),
        ("ends_with", "É"),
        ("contains", "中文"),
        ("equals", "vs STRASSE 中文 é"),
    ] {
        assert_eq!(
            evaluate_condition("title.raw", op, value, "", &snapshot)
                .privacy
                .window_title,
            Action::Drop,
            "{op}: {value}"
        );
    }
    assert_eq!(
        evaluate_condition(
            "title.raw",
            "starts_with",
            "vs",
            ",case_sensitive=true",
            &snapshot
        )
        .privacy
        .window_title,
        Action::Keep
    );
    assert_eq!(
        evaluate_condition(
            "title.raw",
            "ends_with",
            "é",
            ",case_sensitive=true",
            &snapshot
        )
        .privacy
        .window_title,
        Action::Drop
    );
}
#[test]
fn regex_uses_nfc_and_its_own_case_flag() {
    let snapshot = FieldSnapshot {
        text: BTreeMap::from([(Field::RawTitle, NfcText::new("CAFÉ"))]),
        domain: None,
    };
    assert_eq!(
        evaluate_condition("title.raw", "regex", "café", "", &snapshot)
            .privacy
            .window_title,
        Action::Keep
    );
    assert_eq!(
        evaluate_condition(
            "title.raw",
            "regex",
            "(?i)café",
            ",case_sensitive=true",
            &snapshot
        )
        .privacy
        .window_title,
        Action::Drop
    );
}
#[test]
fn domains_are_idna_normalized_and_suffixes_have_label_boundaries() {
    let exact = FieldSnapshot {
        text: BTreeMap::new(),
        domain: Some(DomainName::parse("例子.测试").expect("valid IDN")),
    };
    for op in ["equals", "contains", "starts_with", "ends_with"] {
        assert_eq!(
            evaluate_condition("web.domain", op, "例子.测试", "", &exact)
                .privacy
                .window_title,
            Action::Drop,
            "{op}"
        );
    }
    for (domain, action) in [
        ("www.xn--fsqu00a.xn--0zwm56d", Action::Drop),
        ("not例子.测试", Action::Keep),
    ] {
        let snapshot = FieldSnapshot {
            text: BTreeMap::new(),
            domain: Some(DomainName::parse(domain).expect("valid IDN")),
        };
        assert_eq!(
            evaluate_condition("web.domain", "domain_suffix", "例子.测试", "", &snapshot)
                .privacy
                .window_title,
            action
        );
    }
}
#[test]
fn missing_fields_negation_and_match_any() {
    let snapshot = FieldSnapshot::default();
    assert_eq!(
        evaluate_condition("title.raw", "contains", "x", "", &snapshot)
            .privacy
            .window_title,
        Action::Keep
    );
    let output = evaluate_condition("title.raw", "contains", "x", ",negate=true", &snapshot);
    assert_eq!(output.privacy.window_title, Action::Drop);
    assert!(!output.rules[0].conditions[0].present);
}
#[test]
fn regex_syntax_memory_and_utf16_input_limits() {
    for pattern in [r"(?=x)", r"(x)\1", r"\w{10000}"] {
        let source = format!(
            "[[rule]]\nid='one'\nlabel='Hide'\nwhen=[{{field='title.raw',op='regex',value='{pattern}'}}]\npreset='title_hidden'"
        );
        let source = format!(
            "format='quartz-rules/1'\n[set]\nkey='user.test'\nkind='privacy'\nname='Test'\n{source}"
        );
        assert!(
            RuleSet::parse(
                "regex.toml",
                &source,
                ParseContext {
                    origin: RuleOrigin::User,
                    references: &catalog()
                }
            )
            .expect_err("unsafe expression")
            .diagnostics()
            .iter()
            .any(|d| d.code == DiagnosticCode::Regex),
            "{pattern}"
        );
    }
    let snapshot = FieldSnapshot {
        text: BTreeMap::from([(
            Field::RawTitle,
            NfcText::new(&format!("{}secret", "😀".repeat(2048))),
        )]),
        domain: None,
    };
    assert_eq!(
        evaluate_condition("title.raw", "contains", "secret", "", &snapshot)
            .privacy
            .window_title,
        Action::Keep
    );
    assert_eq!(
        evaluate_condition("title.raw", "regex", "secret", "", &snapshot)
            .privacy
            .window_title,
        Action::Keep
    );
}
#[test]
fn extraction_and_shadowed_classification_have_structured_explanations() {
    let source = "format='quartz-rules/1'\n[set]\nkey='user.extract'\nkind='extraction'\nname='Extract'\n[[rule]]\nid='code'\nlabel='Code title'\napp=[{field='app.exe_name',op='equals',value='code.exe'}]\npattern='^(?P<dirty>● )?(?P<document>.+?) - (?P<project>.+?) - Visual Studio Code$'\n";
    let snapshot = FieldSnapshot {
        text: BTreeMap::from([
            (Field::ExeName, NfcText::new("CODE.EXE")),
            (
                Field::RawTitle,
                NfcText::new("● main.rs - Quartz - Visual Studio Code"),
            ),
        ]),
        domain: None,
    };
    let extracted = Resolution::resolve(&[installed(user(source))], RuleKind::Extraction)
        .effective
        .compile()
        .expect("compile")
        .evaluate(&snapshot);
    assert_eq!(
        extracted.extraction.expect("captured fields"),
        Extraction {
            document: Some("main.rs".into()),
            project: Some("Quartz".into()),
            profile: None,
            dirty: true,
            normalized_title: Some("main.rs - Quartz".into()),
            status: ExtractionStatus::Extracted,
        }
    );
    let source = include_str!("../../tests/fixtures/rules/ref.toml")
        .replace("Missing category", "builtin:development");
    let source = format!(
        "{source}{}",
        source
            .split("[[rule]]")
            .nth(1)
            .map(|rule| format!("[[rule]]{}", rule.replace("id = \"one\"", "id = \"two\"")))
            .expect("rule")
    );
    let snapshot = FieldSnapshot {
        text: BTreeMap::from([(Field::RawTitle, NfcText::new("secret"))]),
        domain: None,
    };
    let output = Resolution::resolve(&[installed(user(&source))], RuleKind::Classification)
        .effective
        .compile()
        .expect("compile")
        .evaluate(&snapshot);
    assert_eq!(
        output.category_uuid.as_deref(),
        Some(
            crate::categories::builtin_uuid(crate::categories::BuiltinCategory::Development)
                .0
                .as_str()
        )
    );
    assert!(matches!(
        output.rules[1].status,
        RuleStatus::Shadowed {
            reason: ShadowReason::Order,
            ..
        }
    ));
}

#[test]
fn privacy_merges_strict_actions_and_explains_field_sources() {
    let excluded = PrivacyAction {
        app: Action::Drop,
        window_title: Action::Keep,
        web: WebAction::Full,
    };
    assert_eq!(
        PrivacyAction::default().merge(excluded),
        PrivacyAction {
            app: Action::Drop,
            window_title: Action::Drop,
            web: WebAction::None
        }
    );
    let mut set = privacy("user.test", None, &rule("one"));
    set.content.rule[0].body = RuleBody::Privacy {
        action: excluded,
        mode: MatchMode::All,
        when: vec![Condition {
            field: Field::RawTitle,
            op: Operator::Contains,
            value: "secret".into(),
            case: CaseSensitivity::Folded,
            negate: false,
        }],
    };
    let snapshot = FieldSnapshot {
        text: BTreeMap::from([(Field::RawTitle, NfcText::new("secret"))]),
        domain: None,
    };
    let result = Resolution::resolve(&[installed(set)], RuleKind::Privacy)
        .effective
        .compile()
        .expect("compile")
        .evaluate(&snapshot);
    assert_eq!(result.privacy.web, WebAction::None);
    assert_eq!(
        result.privacy_sources.app.as_deref(),
        Some("user.test/one@1")
    );
    assert_eq!(result.privacy_sources.web, result.privacy_sources.app);
    let snapshot = FieldSnapshot {
        domain: Some(DomainName::parse("bank.example").expect("valid domain")),
        text: BTreeMap::new(),
    };
    assert_eq!(
        evaluate_condition("web.domain", "equals", "bank.example", "", &snapshot)
            .privacy
            .web,
        WebAction::DomainOnly
    );
}
#[test]
fn interleaved_rule_and_override_entries_preserve_source_order() {
    let root = installed(privacy("user.root", None, &rule("one")));
    let first = installed(privacy(
        "user.child",
        Some("user.root"),
        &(overlay("user.root/one") + &rule("two")),
    ));
    let second = installed(privacy(
        "user.child",
        Some("user.root"),
        &(rule("two") + &overlay("user.root/one")),
    ));
    let a = Resolution::resolve(&[root.clone(), first], RuleKind::Privacy).effective;
    let b = Resolution::resolve(&[root, second], RuleKind::Privacy).effective;
    assert_eq!(a.rules[0].rule.id, "one");
    assert_eq!(b.rules[0].rule.id, "two");
    assert_ne!(a.version_hash, b.version_hash);
}

#[test]
fn extraction_fallback_only_strips_the_app_suffix() {
    let compiled = Resolution::resolve(&[], RuleKind::Extraction)
        .effective
        .compile()
        .expect("empty extractor");
    let snapshot = FieldSnapshot {
        text: BTreeMap::from([
            (Field::RawTitle, NfcText::new("Report (2026) - Editor")),
            (Field::DisplayName, NfcText::new("Editor")),
        ]),
        domain: None,
    };
    let output = compiled
        .evaluate(&snapshot)
        .extraction
        .expect("generic fallback");
    assert_eq!(output.document.as_deref(), Some("Report (2026)"));
    assert_eq!(output.normalized_title, output.document);
    assert_eq!(output.status, ExtractionStatus::Fallback);
    assert_eq!(
        compiled
            .evaluate(&FieldSnapshot::default())
            .extraction
            .expect("unknown input")
            .status,
        ExtractionStatus::Unknown
    );
    let snapshot = FieldSnapshot {
        text: BTreeMap::from([(Field::RawTitle, NfcText::new(""))]),
        domain: None,
    };
    assert_eq!(
        compiled
            .evaluate(&snapshot)
            .extraction
            .expect("empty input")
            .status,
        ExtractionStatus::Empty
    );
}
#[test]
fn privacy_label_sources_prefer_users_independent_of_priority() {
    let mut builtin = privacy("user.builtin", None, &rule("one"));
    builtin.header.key = "builtin.test".into();
    builtin.content.rule[0].priority = 1000;
    builtin.content.rule[0].builtin = Some(BuiltinMetadata {
        detector: None,
        languages: Vec::new(),
        verified: None,
        label_key: Some("privacy.label.private_window".into()),
    });
    let user = privacy("user.preference", None, &rule("one"));
    let snapshot = FieldSnapshot {
        text: BTreeMap::from([(Field::RawTitle, NfcText::new("secret"))]),
        domain: None,
    };
    let output = Resolution::resolve(&[installed(builtin), installed(user)], RuleKind::Privacy)
        .effective
        .compile()
        .expect("compile privacy")
        .evaluate(&snapshot);
    assert_eq!(
        output.privacy_sources.window_title.as_deref(),
        Some("user.preference/one@1")
    );
}

#[test]
fn builtin_classification_validates_and_matches_only_current_fields_and_known_categories() {
    let set = RuleSet::parse(
        "builtin-classification.toml",
        BUILTIN_CLASSIFICATION,
        ParseContext {
            origin: RuleOrigin::Builtin,
            references: &catalog(),
        },
    )
    .expect("valid embedded classification");
    assert_eq!(set.content.rule.len(), 53);
    for rule in &set.content.rule {
        let RuleBody::Classification { category, when, .. } = &rule.body else {
            panic!("classification body");
        };
        assert!(
            crate::categories::BuiltinCategory::ALL
                .into_iter()
                .any(|builtin| crate::categories::builtin_uuid(builtin) == category.uuid)
        );
        assert!(when.iter().all(|condition| matches!(
            condition.field,
            Field::IdentityKey
                | Field::ExeName
                | Field::DisplayName
                | Field::RawTitle
                | Field::Document
        )));
    }
    let effective = Resolution::resolve(&[installed(set)], RuleKind::Classification)
        .effective
        .compile()
        .expect("compiled classification");
    for exe in [
        "code.exe",
        "CODE.EXE",
        "ＷＩＮＷＯＲＤ.exe",
        "msedge.exe",
        "unknown.exe",
    ] {
        let fields = FieldSnapshot {
            text: BTreeMap::from([(Field::ExeName, NfcText::new(exe))]),
            domain: None,
        };
        let fast = effective.classify(&fields);
        let explained = effective.evaluate(&fields);
        assert_eq!(
            fast.as_ref().map(|matched| matched.rule.as_str()),
            explained.selected.as_deref(),
            "{exe}"
        );
        assert_eq!(
            fast.as_ref().map(|matched| matched.category.0.as_str()),
            explained.category_uuid.as_deref(),
            "{exe}"
        );
    }
    for field in ["app.name", "web.tab_title", "browser.profile_label"] {
        let source = format!(
            "format='quartz-rules/1'\n[set]\nkey='user.future'\nkind='classification'\nname='Future'\n[[rule]]\nid='future'\nlabel='Future'\ncategory='builtin:learning'\nwhen=[{{field='{field}',op='equals',value='example'}}]"
        );
        let error = RuleSet::parse(
            "future.toml",
            &source,
            ParseContext {
                origin: RuleOrigin::User,
                references: &catalog(),
            },
        )
        .expect_err("unavailable field");
        assert!(
            error
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.code == DiagnosticCode::Field),
            "{field}"
        );
    }
}

fn browser_foreground(level: crate::facts::CaptureLevel) -> crate::facts::Foreground {
    use crate::facts::{
        ApplicationId, ApplicationRef, ClockSegmentId, FactId, FactSpan, Foreground,
        ForegroundContent, ForegroundKind, TitleId,
    };
    Foreground::new(
        FactSpan {
            id: FactId::from(1_i64),
            segment: ClockSegmentId(1),
            start_utc_ms: 0,
            end_utc_ms: 1_000,
            start_mono_ms: 0,
            end_mono_ms: 1_000,
        },
        ForegroundKind::Window,
        level,
        ForegroundContent {
            app: Some(
                ApplicationRef {
                    id: ApplicationId(1),
                    identity_key: r"exe:c:\firefox.exe".into(),
                    exe_name: Some("firefox.exe".into()),
                    display_name: "Firefox".into(),
                    aumid: None,
                }
                .into(),
            ),
            title: Some("Retained window title".into()),
            title_id: Some(TitleId(1)),
            ..Default::default()
        },
    )
}

#[test]
fn classification_rejects_unsupported_web_fields_at_their_source_positions() {
    for field in ["web.tab_title", "browser.profile_label"] {
        let source = format!(
            "format='quartz-rules/1'\n[set]\nkey='user.web'\nkind='classification'\nname='Website'\n[[rule]]\nid='web'\nlabel='Website'\ncategory='builtin:learning'\nwhen=[{{field='{field}',op='equals',value='example'}}]"
        );
        let error = RuleSet::parse(
            "web.toml",
            &source,
            ParseContext {
                origin: RuleOrigin::User,
                references: &catalog(),
            },
        )
        .expect_err("unsupported classification field");
        let diagnostic = &error.diagnostics()[0];
        assert_eq!(diagnostic.code, DiagnosticCode::Field, "{field}");
        assert_eq!(diagnostic.path, "rule[0].when[0].field", "{field}");
        assert_eq!(
            (diagnostic.location.line, diagnostic.location.column),
            (10, 14)
        );
        assert_eq!(
            &source[diagnostic.location.bytes.clone()],
            format!("'{field}'")
        );
        assert_eq!(
            diagnostic.message, "field is not supported in classification rules",
            "{field}"
        );
    }
}

#[test]
fn foreground_domain_snapshot_projects_retained_fields_and_redacts_domains() {
    use crate::facts::CaptureLevel;
    let domain = DomainName::parse("例子.测试").expect("IDNA domain");
    assert_eq!(domain.as_ascii(), "xn--fsqu00a.xn--0zwm56d");
    let extraction = Extraction {
        document: Some("Retained document".into()),
        project: None,
        profile: None,
        dirty: false,
        normalized_title: Some("Retained window title".into()),
        status: ExtractionStatus::Extracted,
    };
    for level in [
        CaptureLevel::Full,
        CaptureLevel::TitleHidden,
        CaptureLevel::Excluded,
    ] {
        let row = browser_foreground(level);
        let fields = FieldSnapshot::from_foreground_with_domain(
            &row,
            [
                Field::ExeName,
                Field::RawTitle,
                Field::Document,
                Field::Domain,
            ],
            Some(&extraction),
            Some(&domain),
        );
        assert_eq!(fields.domain.is_some(), level != CaptureLevel::Excluded);
        assert_eq!(
            fields.text.contains_key(&Field::RawTitle),
            level == CaptureLevel::Full
        );
        assert_eq!(
            fields.text.contains_key(&Field::Document),
            level == CaptureLevel::Full
        );
        assert!(!fields.text.contains_key(&Field::Domain));
        let debug = format!("{fields:?}");
        assert!(!debug.contains(domain.as_ascii()));
        assert!(!debug.contains("例子.测试"));
        assert!(
            FieldSnapshot::from_foreground_with_domain(&row, [Field::ExeName], None, Some(&domain))
                .domain
                .is_none(),
            "unrequested domains remain absent"
        );
        assert!(
            FieldSnapshot::from_foreground(&row, [Field::Domain], None)
                .domain
                .is_none()
        );
    }
}

#[test]
fn foreground_domain_classification_matches_prepared_snapshots_and_explanations() {
    use crate::facts::CaptureLevel;
    let cases = [
        ("domain_suffix", "github.com", Some("GITHUB.COM."), true),
        ("domain_suffix", "github.com", Some("www.github.com"), true),
        ("domain_suffix", "github.com", Some("evilgithub.com"), false),
        (
            "domain_suffix",
            "github.com",
            Some("github.com.evil"),
            false,
        ),
        ("domain_suffix", "github.com", None, false),
        ("domain_suffix", "例子.测试", Some("子.例子.测试"), true),
        (
            "domain_suffix",
            "例子.测试",
            Some("www.xn--fsqu00a.xn--0zwm56d"),
            true,
        ),
        ("domain_suffix", "例子.测试", Some("evil例子.测试"), false),
        ("equals", "例子.测试", Some("xn--fsqu00a.xn--0zwm56d"), true),
        ("equals", "github.com", Some("www.github.com"), false),
        (
            "regex",
            r"\Awww\.github\.com\z",
            Some("WWW.GITHUB.COM"),
            true,
        ),
    ];
    for mode in ["all", "any"] {
        for app_matches in [false, true] {
            let exe = if app_matches {
                "firefox.exe"
            } else {
                "other.exe"
            };
            for negate in [false, true] {
                for (op, value, input, positive_match) in cases {
                    let source = format!(
                        r"format='quartz-rules/1'
[set]
key='user.website'
kind='classification'
name='Website'
[[rule]]
id='website'
label='Website'
category='builtin:learning'
priority=60
match='{mode}'
when=[{{field='app.exe_name',op='equals',value='{exe}'}},{{field='web.domain',op='{op}',value='{value}',negate={negate}}}]
[[rule]]
id='fallback'
label='Application fallback'
category='builtin:development'
when=[{{field='app.exe_name',op='equals',value='firefox.exe'}}]
"
                    );
                    let compiled =
                        Resolution::resolve(&[installed(user(&source))], RuleKind::Classification)
                            .effective
                            .compile()
                            .expect("domain classification compiles");
                    let domain = input.map(|value| DomainName::parse(value).expect("valid domain"));
                    let domain_matches = positive_match != negate;
                    let website_matches = if mode == "all" {
                        app_matches && domain_matches
                    } else {
                        app_matches || domain_matches
                    };
                    let selected = if website_matches {
                        "user.website/website@1"
                    } else {
                        "user.website/fallback@1"
                    };
                    for level in [CaptureLevel::Full, CaptureLevel::TitleHidden] {
                        let row = browser_foreground(level);
                        let app = FieldSnapshot::from_foreground(&row, [Field::ExeName], None);
                        let prepared = compiled.prepare_classifier(&app);
                        let fields = FieldSnapshot::from_foreground_with_domain(
                            &row,
                            compiled.fields(),
                            None,
                            domain.as_ref(),
                        );
                        let direct =
                            compiled.classify_foreground_with_domain(&row, None, domain.as_ref());
                        let explained = compiled.evaluate(&fields);
                        assert_eq!(direct, compiled.classify(&fields));
                        assert_eq!(direct, prepared.classify(&fields));
                        assert_eq!(
                            direct,
                            prepared.classify_foreground_with_domain(&row, None, domain.as_ref())
                        );
                        assert_eq!(
                            direct.as_ref().map(|matched| matched.rule.as_str()),
                            Some(selected)
                        );
                        assert_eq!(explained.selected.as_deref(), Some(selected));
                        assert_eq!(
                            direct.as_ref().map(|matched| matched.category.0.as_str()),
                            explained.category_uuid.as_deref()
                        );
                        if domain.is_none() {
                            assert_eq!(direct, compiled.classify_foreground(&row, None));
                            assert_eq!(direct, prepared.classify_foreground(&row, None));
                            assert!(!explained.rules[0].conditions[1].present);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn first_match_classification_preserves_explained_literal_regex_and_missing_field_semantics() {
    let values = [
        None,
        Some("CAFÉ"),
        Some("Ｃａｆｅ\u{301} notes"),
        Some("other"),
    ];
    for operator in [
        Operator::Equals,
        Operator::Contains,
        Operator::StartsWith,
        Operator::EndsWith,
        Operator::Regex,
    ] {
        for case in [CaseSensitivity::Sensitive, CaseSensitivity::Folded] {
            for negate in [false, true] {
                let set = user(&format!(
                    r#"format='quartz-rules/1'
[set]
key='user.comparison'
kind='classification'
name='Comparison'
[[rule]]
id='comparison'
label='Compare a title'
category='builtin:learning'
when=[{{field='title.raw',op='{}',value='Café',case_sensitive={},negate={}}}]
"#,
                    operator.as_str(),
                    case == CaseSensitivity::Sensitive,
                    negate
                ));
                let compiled = Resolution::resolve(&[installed(set)], RuleKind::Classification)
                    .effective
                    .compile()
                    .expect("compiled rule");
                for value in values {
                    let mut fields = FieldSnapshot::default();
                    if let Some(value) = value {
                        fields.text.insert(Field::RawTitle, NfcText::new(value));
                    }
                    let fast = compiled.classify(&fields);
                    let explained = compiled.evaluate(&fields);
                    assert_eq!(
                        fast.as_ref().map(|matched| matched.rule.as_str()),
                        explained.selected.as_deref(),
                        "{operator:?} {case:?} negate={negate} value={value:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn prepared_extraction_preserves_naive_results_over_fixtures_and_randomized_titles() {
    let builtin = RuleSet::parse(
        "builtin.toml",
        BUILTIN_EXTRACTION,
        ParseContext {
            origin: RuleOrigin::Builtin,
            references: &catalog(),
        },
    )
    .expect("builtin extraction");
    let overlay = user(
        r"format='quartz-rules/1'
[set]
key='user.prepared'
kind='extraction'
name='Mixed app selectors'
parent='builtin.extraction'
[[rule]]
id='display'
label='Display name and negation'
priority=60
app=[{field='app.display_name',op='contains',value='Editor'},{field='app.exe_name',op='equals',value='blocked.exe',negate=true}]
pattern='\A(?P<document>.+) : (?P<project>.*)\z'
[[rule]]
id='missing'
label='Absent executable'
app=[{field='app.exe_name',op='contains',value='.exe',negate=true}]
pattern='\A(?P<profile>.*)\z'
[[override]]
target='builtin.extraction/vscode-project'
label='Override with a regex app predicate'
app=[{field='app.exe_name',op='regex',value='(?i)\Acode\.exe\z'}]
pattern='\A(?P<dirty>● )?(?P<document>.+) : (?P<project>.*)\z'
[[disable]]
target='builtin.extraction/office-word'
",
    );
    let fixtures: Vec<ExtractionFixture> = serde_json::from_str(include_str!(
        "../../tests/fixtures/rules/builtin-extraction.json"
    ))
    .expect("fixtures");
    for sets in [
        vec![installed(builtin.clone())],
        vec![installed(builtin), installed(overlay)],
    ] {
        let compiled = Resolution::resolve(&sets, RuleKind::Extraction)
            .effective
            .compile()
            .expect("compiled extraction");
        for fixture in &fixtures {
            let mut fields = FieldSnapshot::default();
            for field in [Field::ExeName, Field::DisplayName, Field::RawTitle] {
                let value = match field {
                    Field::ExeName => fixture.exe.as_deref(),
                    Field::DisplayName => fixture.display_name.as_deref(),
                    _ => fixture.title.as_deref(),
                };
                if let Some(value) = value {
                    fields.text.insert(field, NfcText::new(value));
                }
            }
            let expected = compiled.extract(&fields);
            let prepared = compiled
                .prepare_extractor(&fields)
                .extract(fixture.title.as_deref());
            assert_eq!(prepared, expected, "fixture extraction differs");
        }
        // A deterministic generator makes corpus failures reproducible without an extra crate.
        const TITLE_COUNT: usize = 2_048;
        const SEED: u64 = 0x51c0_6a27_013f_8d92;
        const MULTIPLIER: u64 = 6_364_136_223_846_793_005;
        const INCREMENT: u64 = 1_442_695_040_888_963_407;
        let fragments = [
            "",
            " : ",
            " - ",
            "● ",
            "é",
            "e\u{301}",
            "报告",
            "\r\n",
            "😀",
            "Visual Studio Code",
            " - Windows Terminal",
            " - Google Chrome - Work",
        ];
        let mut state = SEED;
        for index in 0..TITLE_COUNT {
            let mut title = String::new();
            for _ in 0..fragments.len() {
                state = state.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT);
                let position = usize::try_from(
                    state % u64::try_from(fragments.len()).expect("fragment count"),
                )
                .expect("fragment index");
                title.push_str(fragments[position]);
            }
            if index == 0 {
                title = "e\u{301}😀".repeat(super::model::MAX_TEXT_UTF16);
            }
            for exe in [
                None,
                Some("code.exe"),
                Some("ＣＯＤＥ.exe"),
                Some("idea64.exe"),
                Some("windowsterminal.exe"),
                Some("chrome.exe"),
                Some("blocked.exe"),
            ] {
                let mut fields = FieldSnapshot::default();
                if let Some(exe) = exe {
                    fields.text.insert(Field::ExeName, NfcText::new(exe));
                }
                fields
                    .text
                    .insert(Field::DisplayName, NfcText::new("Editor"));
                if index != 1 {
                    fields.text.insert(Field::RawTitle, NfcText::new(&title));
                }
                let prepared = compiled
                    .prepare_extractor(&fields)
                    .extract((index != 1).then_some(title.as_str()));
                assert_eq!(
                    prepared,
                    compiled.extract(&fields),
                    "random corpus index {index}, executable {exe:?}"
                );
            }
        }
    }
}

#[test]
fn prepared_classification_preserves_all_any_order_negation_and_missing_fields() {
    for mode in ["all", "any"] {
        let source = format!(
            r"format='quartz-rules/1'
[set]
key='user.partial'
kind='classification'
name='Application specialization'
[[rule]]
id='early'
label='Mixed application and document conditions'
category='builtin:learning'
priority=60
match='{mode}'
when=[{{field='doc.document',op='equals',value='hit'}},{{field='app.exe_name',op='equals',value='code.exe'}}]
[[rule]]
id='title'
label='Missing titles and application exclusions'
category='builtin:communication'
when=[{{field='app.exe_name',op='equals',value='blocked.exe',negate=true}},{{field='title.raw',op='equals',value='hit',negate=true}}]
[[rule]]
id='application'
label='Application result before later title rules'
category='builtin:development'
when=[{{field='app.display_name',op='contains',value='Editor'}}]
[[rule]]
id='late'
label='Window class'
category='builtin:system'
when=[{{field='window.class',op='equals',value='Editor'}}]
"
        );
        let compiled = Resolution::resolve(&[installed(user(&source))], RuleKind::Classification)
            .effective
            .compile()
            .expect("compiled classification");
        for exe in [
            None,
            Some("code.exe"),
            Some("blocked.exe"),
            Some("other.exe"),
        ] {
            for title in [None, Some(""), Some("hit"), Some("miss")] {
                for document in [None, Some(""), Some("hit"), Some("miss")] {
                    for display in [None, Some("Editor"), Some("Viewer")] {
                        let mut fields = FieldSnapshot::default();
                        for field in [
                            Field::ExeName,
                            Field::RawTitle,
                            Field::Document,
                            Field::DisplayName,
                            Field::WindowClass,
                        ] {
                            let value = match field {
                                Field::ExeName => exe,
                                Field::RawTitle => title,
                                Field::Document => document,
                                Field::DisplayName => display,
                                _ => display,
                            };
                            if let Some(value) = value {
                                fields.text.insert(field, NfcText::new(value));
                            }
                        }
                        let prepared = compiled.prepare_classifier(&fields);
                        assert_eq!(
                            prepared.classify(&fields),
                            compiled.classify(&fields),
                            "mode={mode}, executable={exe:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn canonical_export_preserves_builtin_headers_metadata_and_contents() {
    for source in [BUILTIN_CLASSIFICATION, BUILTIN_EXTRACTION, BUILTIN_PRIVACY] {
        let context = ParseContext {
            origin: RuleOrigin::Builtin,
            references: &catalog(),
        };
        let set = RuleSet::parse("builtin.toml", source, context).expect("builtin");
        let text = set.canonical_text();
        let parsed = RuleSet::parse("export.toml", &text, context).expect("canonical builtin");
        assert_eq!(parsed.header, set.header);
        assert_eq!(parsed.content, set.content);
        assert_eq!(parsed.canonical_text(), text);
        assert!(!text.contains("builtin:"));
    }
}

#[test]
fn canonical_export_preserves_overlays_source_order_and_escaped_text() {
    let mut set = privacy(
        "user.roundtrip",
        Some("builtin.privacy"),
        &format!(
            "{}\n[[disable]]\ntarget='builtin.privacy/browser-private-edge'\nreason='Unused'\n{}{}",
            rule("local"),
            overlay("builtin.privacy/browser-private-chrome"),
            rule("last")
        ),
    );
    set.header.name = "集合 \"quoted\" \\ \n \t \u{0} \u{7f} 😀".into();
    set.header.description = Some("Description\r\n中文".into());
    let text = set.canonical_text();
    let parsed = user(&text);
    assert_eq!(parsed.header, set.header);
    assert_eq!(parsed.content, set.content);
    assert_eq!(parsed.canonical_text(), text);
}

fn protocol_source(kind: &str, entries: &str) -> String {
    let binding = if kind == "precedent" {
        "precedent={chain_id=1,chain_generation=0}\n"
    } else {
        ""
    };
    format!(
        "format='quartz-rules/1'\n[set]\nkey='user.protocol'\nkind='{kind}'\nname='Protocol'\n{binding}{entries}"
    )
}
fn precedent_entry(id: &str) -> String {
    format!(
        "[[rule]]\nid='{id}'\nlabel='Allowed activity'\nwhen=[{{field='app.exe_name',op='equals',value='editor.exe'}}]\n"
    )
}

#[test]
fn protocol_families_round_trip_text_json_and_compiled_conditions() {
    for (kind, entries) in [
        ("precedent", precedent_entry("one")),
        (
            "policy_check",
            format!(
                "{}predicate={{kind='duration_limit',start='09:00',end='17:00',max_duration_ms=60000}}\n",
                precedent_entry("one")
            ),
        ),
    ] {
        let set = user(&protocol_source(kind, &entries));
        let text = set.canonical_text();
        assert_eq!(user(&text).canonical_text(), text);
        assert_eq!(user(&text).content, set.content);
        let header: SetHeader =
            serde_json::from_str(&serde_json::to_string(&set.header).expect("header JSON"))
                .expect("header round trip");
        assert_eq!(header, set.header);
        let content: Content =
            serde_json::from_str(&set.content.canonical_json()).expect("content round trip");
        assert_eq!(content, set.content);
        set.validate_compilation().expect("protocol compilation");
        let family = set.header.kind;
        let resolution = Resolution::resolve(&[installed(set)], family);
        assert!(resolution.diagnostics.is_empty());
        let compiled = resolution.effective.compile().expect("effective compile");
        let mut snapshot = FieldSnapshot::default();
        snapshot
            .text
            .insert(Field::ExeName, NfcText::new("EDITOR.EXE"));
        let result = compiled.evaluate(&snapshot);
        if family == RuleKind::Precedent {
            assert!(result.selected.is_some());
        } else {
            assert!(result.selected.is_none());
            assert_eq!(result.rules[0].status, RuleStatus::AwaitingPolicyEvaluation);
        }
    }
}

#[test]
fn precedent_binding_preserves_integer_json_and_validation() {
    let json = r#"{"chain_id":9223372036854775807,"chain_generation":7}"#;
    let binding: PrecedentBinding = serde_json::from_str(json).expect("valid chain binding");
    assert_eq!(
        serde_json::to_string(&binding).expect("encode binding"),
        json
    );
    for json in [
        r#"{"chain_id":0,"chain_generation":0}"#,
        r#"{"chain_id":-1,"chain_generation":0}"#,
        r#"{"chain_id":9223372036854775808,"chain_generation":0}"#,
        r#"{"chain_id":1,"chain_generation":-1}"#,
    ] {
        assert!(
            serde_json::from_str::<PrecedentBinding>(json).is_err(),
            "{json}"
        );
    }
}

#[test]
fn precedent_bindings_and_overlays_have_fixed_validation_codes() {
    let base = protocol_source("precedent", &precedent_entry("one"));
    let cases = [
        (
            base.replace("precedent={chain_id=1,chain_generation=0}\n", ""),
            DiagnosticCode::Ref,
        ),
        (
            base.replace("chain_id=1", "chain_id=0"),
            DiagnosticCode::Ref,
        ),
        (
            base.replace("chain_generation=0", "chain_generation=-1"),
            DiagnosticCode::Ref,
        ),
        (
            base.replace("kind='precedent'", "kind='privacy'"),
            DiagnosticCode::Ref,
        ),
        (
            base.replace("name='Protocol'", "name='Protocol'\nparent='user.parent'"),
            DiagnosticCode::Conflict,
        ),
        (
            format!("{base}[[disable]]\ntarget='user.parent/one'\n"),
            DiagnosticCode::Conflict,
        ),
        (
            base.replace(
                "[[rule]]\nid='one'",
                "[[override]]\ntarget='user.parent/one'",
            ),
            DiagnosticCode::Conflict,
        ),
        (
            base.replace("app.exe_name", "activity"),
            DiagnosticCode::Field,
        ),
    ];
    for (source, expected) in cases {
        let error = RuleSet::parse(
            "invalid.toml",
            &source,
            ParseContext {
                origin: RuleOrigin::User,
                references: &catalog(),
            },
        )
        .expect_err("invalid precedent");
        assert!(
            error
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.code == expected),
            "{source}: {error:?}"
        );
    }
}

#[test]
fn policy_predicate_shapes_validate_and_remain_pending_without_a_query() {
    let predicates = [
        "{kind='duration_limit',start='23:00',end='01:00',max_duration_ms=1}",
        "{kind='duration_limit',start='00:00',end='23:59',max_duration_ms=0}",
        "{kind='anchor_absence',anchor='wake',within_minutes=30}",
        "{kind='active_time',edge='first',comparison='before',time='09:30'}",
        "{kind='active_time',edge='last',comparison='after',time='21:00'}",
        "{kind='continuous_limit',max_duration_ms=1800000}",
        "{kind='continuous_limit',max_duration_ms=0,max_gap_ms=0}",
        "{kind='continuous_limit',start='09:00',end='18:00',max_duration_ms=1800000,max_gap_ms=120000}",
        "{kind='continuous_limit',start='23:00',end='06:00',max_duration_ms=600000}",
    ];
    for predicate in predicates {
        let entry = format!("{}predicate={predicate}\n", precedent_entry("check"));
        let set = user(&protocol_source("policy_check", &entry));
        let text = set.canonical_text();
        assert_eq!(user(&text).canonical_text(), text);
        let result = Resolution::resolve(&[installed(set)], RuleKind::PolicyCheck)
            .effective
            .compile()
            .expect("compiled policy")
            .evaluate(&FieldSnapshot::default());
        assert_eq!(result.rules[0].status, RuleStatus::AwaitingPolicyEvaluation);
        assert_eq!(result.selected, None);
    }
    let entry = "[[rule]]\nid='first'\nlabel='First activity'\npredicate={kind='active_time',edge='first',comparison='before',time='09:30'}\n";
    let set = user(&protocol_source("policy_check", entry));
    assert_eq!(user(&set.canonical_text()).content, set.content);
    let entry = "[[rule]]\nid='cont'\nlabel='Max continuous'\npredicate={kind='continuous_limit',max_duration_ms=5400000,max_gap_ms=60000}\n";
    let set = user(&protocol_source("policy_check", entry));
    assert_eq!(user(&set.canonical_text()).content, set.content);
    for predicate in [
        "{kind='duration_limit',start='09:00',end='09:00',max_duration_ms=1}",
        "{kind='duration_limit',start='9:00',end='17:00',max_duration_ms=1}",
        "{kind='duration_limit',start='09:00',end='17:00',max_duration_ms=-1}",
        "{kind='anchor_absence',anchor='wake',within_minutes=0}",
        "{kind='anchor_absence',anchor='',within_minutes=1}",
        "{kind='active_time',edge='middle',comparison='before',time='09:30'}",
        "{kind='active_time',edge='last',comparison='before',time='24:00'}",
        "{kind='active_time',edge='last',comparison='before',time='09:30',unknown=1}",
        "{kind='continuous_limit',start='09:00',max_duration_ms=1000}",
        "{kind='continuous_limit',end='18:00',max_duration_ms=1000}",
        "{kind='continuous_limit',start='09:00',end='09:00',max_duration_ms=1000}",
        "{kind='continuous_limit',start='9:00',end='18:00',max_duration_ms=1000}",
        "{kind='continuous_limit',max_duration_ms=-1}",
        "{kind='continuous_limit',max_duration_ms=1000,max_gap_ms=-1}",
    ] {
        let entry = format!("{}predicate={predicate}\n", precedent_entry("check"));
        let error = RuleSet::parse(
            "invalid.toml",
            &protocol_source("policy_check", &entry),
            ParseContext {
                origin: RuleOrigin::User,
                references: &catalog(),
            },
        )
        .expect_err("invalid predicate");
        assert!(
            error
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.code == DiagnosticCode::Value),
            "{predicate}"
        );
    }
}

#[test]
fn constructed_protocol_contents_cannot_bypass_compilation_validation() {
    let mut set = user(&protocol_source("precedent", &precedent_entry("one")));
    if let RuleBody::Precedent { when, .. } = &mut set.content.rule[0].body {
        when[0].field = Field::Activity;
    }
    assert!(matches!(
        set.validate_compilation(),
        Err(CompileRulesError::KindMismatch)
    ));
    let mut policy = user(&protocol_source(
        "policy_check",
        &format!(
            "{}predicate={{kind='anchor_absence',anchor='wake',within_minutes=1}}",
            precedent_entry("one")
        ),
    ));
    if let RuleBody::PolicyCheck {
        predicate: registry::PolicyPredicate::AnchorAbsence { within_minutes, .. },
        ..
    } = &mut policy.content.rule[0].body
    {
        *within_minutes = 0;
    }
    assert!(matches!(
        policy.validate_compilation(),
        Err(CompileRulesError::KindMismatch)
    ));
}

#[test]
fn precedent_caps_round_trip_normalize_and_affect_hash_without_changing_old_entries() {
    let entry = precedent_entry("capped");
    let plain = user(&protocol_source("precedent", &entry));
    let empty = user(&protocol_source(
        "precedent",
        &format!("{entry}caps={{}}\n"),
    ));
    assert_eq!(plain.content, empty.content);
    assert!(!plain.canonical_text().contains("caps"));
    for caps in [
        "{continuous_ms=60000}",
        "{cumulative_ms=120000}",
        "{continuous_ms=60000,cumulative_ms=120000}",
    ] {
        let set = user(&protocol_source(
            "precedent",
            &format!("{entry}caps={caps}\n"),
        ));
        let text = set.canonical_text();
        let again = user(&text);
        assert_eq!(again.content, set.content);
        assert_eq!(again.canonical_text(), text);
        assert_ne!(set.content.content_hash(), plain.content.content_hash());
        let stored = serde_json::to_string(&set.content).expect("stored content");
        assert_eq!(
            serde_json::from_str::<Content>(&stored).expect("round trip"),
            set.content
        );
    }
    let old = serde_json::to_value(&plain.content).expect("old content");
    assert!(!old.to_string().contains("caps"));
    assert_eq!(
        serde_json::from_value::<Content>(old).expect("legacy content"),
        plain.content
    );
    for caps in [
        "{continuous_ms=0}",
        "{cumulative_ms=-1}",
        "{continuous_ms=1,unknown=2}",
        "{continuous_ms=1.5}",
    ] {
        let result = RuleSet::parse(
            "invalid.toml",
            &protocol_source("precedent", &format!("{entry}caps={caps}\n")),
            ParseContext {
                origin: RuleOrigin::User,
                references: &catalog(),
            },
        );
        assert!(
            result
                .expect_err("invalid caps")
                .diagnostics()
                .iter()
                .any(|d| d.code == DiagnosticCode::Value)
        );
    }
}

#[test]
fn web_kind_field_validates_equals_only_and_matches_classification_and_privacy() {
    let invalid_op = RuleSet::parse(
        "bad-op.toml",
        "format='quartz-rules/1'\n[set]\nkey='user.web-kind-op'\nkind='classification'\nname='Bad op'\n[[rule]]\nid='r'\nlabel='Bad op'\ncategory='builtin:learning'\nwhen=[{field='web.kind',op='contains',value='local_file'}]\n",
        ParseContext {
            origin: RuleOrigin::User,
            references: &catalog(),
        },
    )
    .expect_err("non-equals operator must be rejected");
    assert!(
        invalid_op
            .diagnostics()
            .iter()
            .any(|d| d.code == DiagnosticCode::Op)
    );

    let invalid_value = RuleSet::parse(
        "bad-val.toml",
        "format='quartz-rules/1'\n[set]\nkey='user.web-kind-val'\nkind='classification'\nname='Bad value'\n[[rule]]\nid='r'\nlabel='Bad value'\ncategory='builtin:learning'\nwhen=[{field='web.kind',op='equals',value='file'}]\n",
        ParseContext {
            origin: RuleOrigin::User,
            references: &catalog(),
        },
    )
    .expect_err("unknown web.kind enum value must be rejected");
    assert!(
        invalid_value
            .diagnostics()
            .iter()
            .any(|d| d.code == DiagnosticCode::Value)
    );

    let set = user(
        "format='quartz-rules/1'\n[set]\nkey='user.web-kind'\nkind='classification'\nname='Local files'\n[[rule]]\nid='local'\nlabel='Local files'\ncategory='builtin:learning'\nwhen=[{field='web.kind',op='equals',value='local_file'}]\n",
    );
    let compiled = Resolution::resolve(&[installed(set)], RuleKind::Classification)
        .effective
        .compile()
        .expect("compiled web.kind classification rule");
    let row = crate::facts::Foreground::new(
        crate::facts::FactSpan {
            id: crate::facts::FactId::from(1_i64),
            segment: crate::facts::ClockSegmentId(1),
            start_utc_ms: 0,
            end_utc_ms: 1_000,
            start_mono_ms: 0,
            end_mono_ms: 1_000,
        },
        crate::facts::ForegroundKind::Window,
        crate::facts::CaptureLevel::Full,
        crate::facts::ForegroundContent::default(),
    );
    assert!(
        compiled
            .classify_foreground_with_web(&row, None, None, Some(WebPageKind::LocalFile))
            .is_some()
    );
    assert!(
        compiled
            .classify_foreground_with_web(&row, None, None, Some(WebPageKind::Internal))
            .is_none()
    );
    assert!(
        compiled
            .classify_foreground_with_web(&row, None, None, None)
            .is_none()
    );

    let privacy = user(
        "format='quartz-rules/1'\n[set]\nkey='user.web-kind-privacy'\nkind='privacy'\nname='Hide local file titles'\n[[rule]]\nid='hide-local'\nlabel='Hide local file titles'\npreset='title_hidden'\nwhen=[{field='web.kind',op='equals',value='local_file'}]\n",
    );
    let compiled_privacy = Resolution::resolve(&[installed(privacy)], RuleKind::Privacy)
        .effective
        .compile()
        .expect("compiled web.kind privacy rule");
    assert!(compiled_privacy.requires_web_privacy());
}
