use super::*;
use clap::Parser;
use quartz_core::selfreg_external::{self as external, AuthTime};
use quartz_domain::capture::MonoInstant;
const SOURCE: &str = "10000000-0000-0000-0000-000000000001";
const OBJECT: &str = "20000000-0000-0000-0000-000000000001";
const UUID: &str = "30000000-0000-0000-0000-000000000001";
fn parse(kind: &str, extra: &[&str]) -> SignalCommand {
    let mut args = vec![
        "quartz",
        "signal",
        kind,
        "--source",
        SOURCE,
        "--secret-file",
        "-",
    ];
    args.extend(extra);
    let args = crate::Args::try_parse_from(args).expect("arguments");
    let Some(crate::Command::Cli(crate::CliCommand::Signal(command))) = args.command else {
        panic!("signal command");
    };
    *command
}
#[test]
fn arguments_require_a_secret_file_and_an_appropriate_object() {
    for (kind, extra) in [
        ("start", vec!["--chain", OBJECT]),
        ("reserve", vec!["--chain", OBJECT]),
        ("immediate", vec!["--chain", OBJECT]),
        ("report", vec!["--chain", OBJECT]),
        (
            "policy-evidence",
            vec!["--policy", OBJECT, "--suggestion", "unsatisfied"],
        ),
        ("heartbeat", vec![]),
    ] {
        assert_eq!(parse(kind, &extra).secret_file, PathBuf::from("-"));
    }
    for args in [
        vec![
            "quartz", "signal", "start", "--source", SOURCE, "--chain", OBJECT,
        ],
        vec![
            "quartz",
            "signal",
            "report",
            "--source",
            SOURCE,
            "--secret-file",
            "-",
        ],
        vec![
            "quartz",
            "signal",
            "heartbeat",
            "--source",
            SOURCE,
            "--secret-file",
            "-",
            "--secret",
            "plaintext",
        ],
    ] {
        assert!(crate::Args::try_parse_from(args).is_err());
    }
    let mut help = Vec::new();
    <crate::Args as clap::CommandFactory>::command()
        .find_subcommand_mut("signal")
        .expect("signal help")
        .write_long_help(&mut help)
        .expect("help");
    let help = String::from_utf8(help).expect("utf8");
    assert!(
        help.contains("AutoHotkey") && help.contains("Task Scheduler") && help.contains("stdin")
    );
}
#[test]
fn secret_input_accepts_hex_with_line_endings_and_rejects_other_data() {
    let text = "12".repeat(32);
    let key = read_secret(format!("{text}\r\n").as_bytes()).expect("secret");
    assert_eq!(key.hex(), text);
    assert!(!format!("{key:?}").contains(&text));
    for text in [
        "12".repeat(31),
        "zz".repeat(32),
        "12".repeat(100),
        format!("{}{}", "12".repeat(32), " ".repeat(200)),
    ] {
        assert!(matches!(
            read_secret(text.as_bytes()),
            Err(Error::InvalidSecret)
        ));
    }
}
#[test]
fn every_payload_is_constructed_without_connecting_to_a_pipe() {
    let context = |target| BuildContext {
        now_ms: 1000,
        uuid: UUID.parse().expect("uuid"),
        version: wire::selfreg::SelfregVersion(7),
        target,
    };
    let start = parse(
        "start",
        &[
            "--chain",
            OBJECT,
            "--at",
            "900",
            "--goal",
            "Practice",
            "--unit-type",
            "running",
        ],
    );
    let payload = start.build(&context(None)).expect("start");
    assert!(matches!(
        payload,
        wire::selfreg::ExternalSignal::Start {
            at: 900,
            unit_type: Some(_),
            ..
        }
    ));
    let reserve = parse("reserve", &["--chain", OBJECT, "--count", "4"]);
    assert!(
        matches!(reserve.build(&context(None)).expect("reserve"),wire::selfreg::ExternalSignal::Reserve { count:Some(n),.. } if n.get()==4)
    );
    let target = wire::selfreg::FocusActivityRef::Reservation {
        object: OBJECT.parse().expect("id"),
        generation: wire::selfreg::ChainGeneration(2),
        stage: 1,
    };
    let immediate = parse("immediate", &["--chain", OBJECT]);
    assert!(matches!(
        immediate.build(&context(Some(target))).expect("immediate"),
        wire::selfreg::ExternalSignal::Immediate {
            stage: 1,
            generation: wire::selfreg::ChainGeneration(2),
            ..
        }
    ));
    let target = wire::selfreg::FocusActivityRef::Task {
        object: OBJECT.parse().expect("id"),
        generation: wire::selfreg::ChainGeneration(0),
        session_uuid: UUID.parse().expect("uuid"),
    };
    assert!(matches!(
        parse("report", &["--chain", OBJECT])
            .build(&context(Some(target)))
            .expect("report"),
        wire::selfreg::ExternalSignal::Report { .. }
    ));
    assert!(matches!(
        parse(
            "policy-evidence",
            &["--policy", OBJECT, "--suggestion", "unsatisfied"]
        )
        .build(&context(None))
        .expect("evidence"),
        wire::selfreg::ExternalSignal::PolicyEvidence {
            suggestion: wire::selfreg::ExternalPolicySuggestion::Unsatisfied,
            ..
        }
    ));
    assert!(matches!(
        parse("heartbeat", &[])
            .build(&context(None))
            .expect("heartbeat"),
        wire::selfreg::ExternalSignal::Heartbeat { .. }
    ));
    assert!(
        parse("report", &["--chain", OBJECT])
            .build(&context(None))
            .is_err()
    );
    assert!(
        parse(
            "start",
            &[
                "--chain",
                OBJECT,
                "--evidence-json",
                "{\"kind\":\"present\",\"title\":\"private\"}"
            ]
        )
        .build(&context(None))
        .is_err()
    );
}
#[test]
fn cli_signatures_are_accepted_by_e1_and_tampered_bodies_are_rejected() {
    let directory = tempfile::tempdir().expect("directory");
    let mut store =
        quartz_data::store::Store::open(&quartz_data::DataDirectory::new(directory.path()))
            .expect("store");
    let mut registry =
        external::Registry::new(crate::platform::windows::dpapi::WindowsSecrets).expect("registry");
    let create:wire::selfreg::SignalSourcesCreateRequest=serde_json::from_value(json!({"request_uuid":UUID,"expected_version":0,"name":"CLI","scopes":{"kinds":["start"],"objects":[OBJECT]},"rate":{"max_requests":10,"window_seconds":60}})).expect("source request");
    let outcome = registry
        .create(&mut store.selfreg(), &create, 1000)
        .expect("source");
    let mut command = parse("start", &["--chain", OBJECT]);
    command.source = outcome.receipt.source_id;
    let key = read_secret(outcome.secret.expect("secret").0.as_bytes()).expect("key");
    let context = BuildContext {
        now_ms: 1000,
        uuid: random_uuid().expect("random uuid"),
        version: wire::selfreg::SelfregVersion(0),
        target: None,
    };
    let body = command.build(&context).expect("payload");
    let mut envelope = sign(wire::Op::SignalStart, &body, 1000, &key).expect("signed");
    let now = AuthTime {
        utc_ms: 1000,
        mono: MonoInstant::from_millis(1000),
    };
    registry
        .verify(
            &mut store.selfreg().read(),
            wire::Op::SignalStart,
            &envelope,
            now,
        )
        .expect("E1 accepts CLI signature");
    envelope.body.push(' ');
    assert!(matches!(
        registry.verify(
            &mut store.selfreg().read(),
            wire::Op::SignalStart,
            &envelope,
            now
        ),
        Err(external::Error::Rejected)
    ));
}
