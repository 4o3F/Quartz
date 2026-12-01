use super::*;
use quartz_i18n::Language;
use strum::VariantArray;

#[test]
fn every_failure_kind_has_the_approved_severity_and_actions() {
    struct Case {
        kind: FailureKind,
        severity: Severity,
        actions: &'static [FailureAction],
    }
    use FailureAction::{CopyDetails, Exit, RetryConnection, RetryStartCore, StartCore};
    use FailureKind::{
        ConnectIo, ConnectTimeout, CoreNotRunning, CoreStartFailed, HandshakeRejected,
        IdentityRejected, InterfaceUnavailable, InvalidResponse, MigrationFailed, NewerDatabase,
        OtherSession, PipeBusy, VersionMismatch,
    };
    use Severity::{Recoverable, Unrecoverable};
    let cases = [
        Case {
            kind: CoreNotRunning,
            severity: Recoverable,
            actions: &[StartCore, RetryConnection],
        },
        Case {
            kind: PipeBusy,
            severity: Recoverable,
            actions: &[RetryConnection],
        },
        Case {
            kind: ConnectTimeout,
            severity: Recoverable,
            actions: &[RetryConnection],
        },
        Case {
            kind: ConnectIo,
            severity: Recoverable,
            actions: &[RetryConnection],
        },
        Case {
            kind: CoreStartFailed,
            severity: Recoverable,
            actions: &[RetryStartCore, Exit],
        },
        Case {
            kind: NewerDatabase,
            severity: Unrecoverable,
            actions: &[CopyDetails, Exit],
        },
        Case {
            kind: MigrationFailed,
            severity: Unrecoverable,
            actions: &[CopyDetails, Exit],
        },
        Case {
            kind: OtherSession,
            severity: Unrecoverable,
            actions: &[CopyDetails, Exit],
        },
        Case {
            kind: VersionMismatch,
            severity: Unrecoverable,
            actions: &[CopyDetails, Exit],
        },
        Case {
            kind: IdentityRejected,
            severity: Unrecoverable,
            actions: &[CopyDetails, Exit],
        },
        Case {
            kind: HandshakeRejected,
            severity: Unrecoverable,
            actions: &[CopyDetails, Exit],
        },
        Case {
            kind: InvalidResponse,
            severity: Unrecoverable,
            actions: &[CopyDetails, Exit],
        },
        Case {
            kind: InterfaceUnavailable,
            severity: Unrecoverable,
            actions: &[CopyDetails, Exit],
        },
    ];
    assert_eq!(
        cases.len(),
        FailureKind::VARIANTS.len(),
        "enumerate every failure kind"
    );
    for kind in FailureKind::VARIANTS {
        let case = cases
            .iter()
            .find(|case| case.kind == *kind)
            .expect("classification case");
        let failure = Failure::new(*kind);
        assert_eq!(failure.severity(), case.severity, "{kind:?}");
        assert_eq!(failure.actions(), case.actions, "{kind:?}");
        for language in [Language::SimplifiedChinese, Language::English] {
            let formatter = Formatter::new(language);
            let presentation = FailurePresentation::new(&failure, formatter);
            assert!(!presentation.title.is_empty());
            assert!(!presentation.message.is_empty());
            assert!(!presentation.copy_text().contains("ui.failure."));
            for action in presentation.actions {
                assert!(!action.label(formatter).contains("ui.failure."));
            }
        }
    }
}

#[test]
fn startup_codes_use_the_same_failure_model_and_keep_exact_backup_details() {
    for code in CoreErrorCode::VARIANTS {
        let failure = Failure::from_startup(CoreError::new(*code, vec![]));
        let expected = match code {
            CoreErrorCode::CoreStartFailed => FailureKind::CoreStartFailed,
            CoreErrorCode::NewerDatabase => FailureKind::NewerDatabase,
            CoreErrorCode::MigrationFailed => FailureKind::MigrationFailed,
            CoreErrorCode::OtherSession => FailureKind::OtherSession,
        };
        assert_eq!(failure.kind(), expected);
    }
    let backup = PathBuf::from("C:/数据/backup with spaces.db");
    let failure = Failure::from_startup(CoreError::new(
        CoreErrorCode::MigrationFailed,
        vec![backup.clone()],
    ));
    for language in [Language::SimplifiedChinese, Language::English] {
        let presentation = FailurePresentation::new(&failure, Formatter::new(language));
        assert!(presentation.details.contains(&DetailLine::Value {
            label: Formatter::new(language).text(Msg::CoreErrorBackups),
            value: backup.display().to_string()
        }));
        assert!(presentation.details.contains(&DetailLine::Command(
            "quartz restore-backup --yes \"C:/数据/backup with spaces.db\"".into()
        )));
        let copied = presentation.copy_text();
        assert!(copied.contains("C:/数据/backup with spaces.db"));
        assert!(copied.contains("quartz restore-backup"));
    }
    let unsafe_path = Failure::from_startup(CoreError::new(
        CoreErrorCode::MigrationFailed,
        vec![PathBuf::from("C:/a\"b.db")],
    ));
    assert!(
        !FailurePresentation::new(&unsafe_path, Formatter::new(Language::English))
            .details
            .iter()
            .any(|line| matches!(line, DetailLine::Command(_)))
    );
}

#[test]
fn offline_and_version_mismatch_have_exact_text_in_both_languages() {
    for language in [Language::SimplifiedChinese, Language::English] {
        let formatter = Formatter::new(language);
        let offline =
            FailurePresentation::new(&Failure::new(FailureKind::CoreNotRunning), formatter);
        let expected = match language {
            Language::SimplifiedChinese => "Quartz 核心未运行",
            Language::English => "The Quartz core isn’t running",
            #[cfg(debug_assertions)]
            Language::PseudoEnglish => unreachable!("production languages only"),
        };
        assert_eq!(offline.title, expected);
        let mismatch = Failure::from_connection(&CallCoreError::Protocol {
            kind: ErrorKind::ProtoMismatch {
                supported: ProtoRange::new(
                    quartz_protocol::ProtoVersion(2),
                    quartz_protocol::ProtoVersion(3),
                )
                .expect("range"),
                core_version: CoreVersion("2.0".into()),
            },
        });
        let presentation = FailurePresentation::new(&mismatch, formatter);
        let expected = match language {
            Language::SimplifiedChinese => "核心与界面版本不一致",
            Language::English => "Core and UI versions don’t match",
            #[cfg(debug_assertions)]
            Language::PseudoEnglish => unreachable!("production languages only"),
        };
        assert_eq!(presentation.title, expected);
        assert!(presentation.copy_text().contains("2.0"));
        assert!(presentation.copy_text().contains("2–3"));
    }
}

#[cfg(debug_assertions)]
#[test]
fn pseudo_locale_uses_the_same_screen_model() {
    for kind in FailureKind::VARIANTS {
        let formatter = Formatter::new(Language::PseudoEnglish);
        let presentation = FailurePresentation::new(&Failure::new(*kind), formatter);
        assert!(presentation.title.starts_with('['));
        assert!(presentation.message.starts_with('['));
        for action in presentation.actions {
            assert!(action.label(formatter).starts_with('['));
        }
    }
}

#[test]
fn initial_details_expansion_covers_every_kind() {
    use DetailsExpansion::{Collapsed, Expanded};
    use FailureKind::{
        ConnectIo, ConnectTimeout, CoreNotRunning, CoreStartFailed, HandshakeRejected,
        IdentityRejected, InterfaceUnavailable, InvalidResponse, MigrationFailed, NewerDatabase,
        OtherSession, PipeBusy, VersionMismatch,
    };
    struct ExpansionCase {
        kind: FailureKind,
        expansion: DetailsExpansion,
    }
    let cases = [
        ExpansionCase {
            kind: CoreNotRunning,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: PipeBusy,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: ConnectTimeout,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: ConnectIo,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: CoreStartFailed,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: MigrationFailed,
            expansion: Expanded,
        },
        ExpansionCase {
            kind: NewerDatabase,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: VersionMismatch,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: OtherSession,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: IdentityRejected,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: HandshakeRejected,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: InvalidResponse,
            expansion: Collapsed,
        },
        ExpansionCase {
            kind: InterfaceUnavailable,
            expansion: Collapsed,
        },
    ];
    assert_eq!(cases.len(), FailureKind::VARIANTS.len());
    for &kind in FailureKind::VARIANTS {
        let expected = cases
            .iter()
            .find(|case| case.kind == kind)
            .expect("every kind");
        assert_eq!(kind.details_expansion(), expected.expansion, "{kind:?}");
    }
}

#[test]
fn copied_diagnostics_contain_the_message_code_values_and_exact_command_without_titles() {
    let path = PathBuf::from(r"C:\Users\someone\a very long directory\升级前备份.db");
    let failure = Failure::from_startup(CoreError::new(CoreErrorCode::MigrationFailed, vec![path]));
    for &language in Language::ALL {
        let mut presentation = FailurePresentation::new(&failure, Formatter::new(language));
        presentation.title = "DO NOT COPY A WINDOW TITLE".into();
        let text = presentation.copy_text();
        assert!(text.starts_with(&presentation.message));
        assert!(text.contains("migration_failed"));
        assert!(text.contains(r"C:\Users\someone\a very long directory\升级前备份.db"));
        assert!(text.contains(
            r#"quartz restore-backup --yes "C:\Users\someone\a very long directory\升级前备份.db""#
        ));
        assert!(!text.contains("DO NOT COPY A WINDOW TITLE"));
        assert!(!text.contains("<br>"));
    }
}

#[test]
fn restore_commands_and_warning_create_no_empty_value_groups() {
    let lines = vec![
        DetailLine::Value {
            label: "code".into(),
            value: "migration_failed".into(),
        },
        DetailLine::Value {
            label: "backup".into(),
            value: "backup.db".into(),
        },
        DetailLine::Command("restore backup.db".into()),
        DetailLine::Command("restore another.db".into()),
        DetailLine::Text("Restoring replaces the database".into()),
    ];
    let groups = DetailLine::grouped(lines);
    assert_eq!(groups.len(), 4);
    assert!(matches!(groups.first(), Some(DetailGroup::Values(values)) if values.len() == 2));
    assert!(matches!(groups.last(), Some(DetailGroup::Text(_))));
    let Some(DetailGroup::Values(values)) = groups.first() else {
        panic!("leading value group");
    };
    assert_eq!(values.first().expect("code row").label, "code");
    assert_eq!(values.first().expect("code row").value, "migration_failed");
    assert!(DetailLine::grouped(Vec::new()).is_empty());
}

#[test]
fn startup_diagnostics_render_in_design_order_and_are_copied() {
    let mut error = CoreError::new(
        CoreErrorCode::MigrationFailed,
        vec![PathBuf::from("backup.db")],
    );
    error.diagnostics.migration_from = Some("14".into());
    error.diagnostics.migration_to = Some("15".into());
    let presentation = FailurePresentation::new(
        &Failure::from_startup(error),
        Formatter::new(Language::SimplifiedChinese),
    );
    assert!(
        matches!(presentation.details.get(1), Some(DetailLine::Value { value, .. }) if value == "v14 → v15")
    );
    let text = presentation.copy_text();
    assert!(text.contains("迁移: v14 → v15"));
    assert!(text.find("v14 → v15") < text.find("backup.db"));

    let mut error = CoreError::new(CoreErrorCode::NewerDatabase, vec![]);
    error.diagnostics.database_version = Some("17".into());
    error.diagnostics.supported_version = Some("15".into());
    error.diagnostics.user_version = Some(17);
    let text = FailurePresentation::new(
        &Failure::from_startup(error),
        Formatter::new(Language::English),
    )
    .copy_text();
    assert!(text.contains("Database: v17\nSupported: v15\nSQLite user_version: 17"));
    let mut error = CoreError::new(CoreErrorCode::OtherSession, vec![]);
    error.diagnostics.session_id = Some(2);
    let failure = Failure::from_startup(error.clone());
    assert!(
        FailurePresentation::new(&failure, Formatter::new(Language::English))
            .copy_text()
            .contains("Session: 2")
    );
    error.diagnostics.session_name = Some("lin@DESKTOP-Q7".into());
    assert!(
        FailurePresentation::new(
            &Failure::from_startup(error),
            Formatter::new(Language::English)
        )
        .copy_text()
        .contains("Session: 2 (lin@DESKTOP-Q7)")
    );
}

#[cfg(windows)]
#[test]
fn child_exit_status_reaches_copied_details() {
    for (code, expected) in [
        (1, "Exit code: 1"),
        (-1_073_741_515, concat!("Exit code: 0x", "C0000135")),
    ] {
        let failure =
            Failure::from_start(&crate::link::StartCoreError::Exited { code: Some(code) });
        assert_eq!(failure.kind(), FailureKind::CoreStartFailed);
        assert!(
            FailurePresentation::new(&failure, Formatter::new(Language::English))
                .copy_text()
                .contains(expected)
        );
    }
}
