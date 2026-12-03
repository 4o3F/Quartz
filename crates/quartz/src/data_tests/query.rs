use crate::store::query::test_support::QueryFixture;
use diesel::prelude::*;
use quartz_data::store::schema::annotations;
use quartz_protocol::ErrorKind;
#[test]
fn write_failures_log_typed_causes_without_user_content() {
    use crate::persistence::dispatch::WriteRequest;
    use diesel::connection::SimpleConnection;
    use std::io::{Read, Seek};
    let mut fixture = QueryFixture::new(0);
    let mut registry = crate::rules::registry::RegistryShell::open(
        &mut fixture.store,
        quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
    )
    .expect("registry");
    fixture.store.writer.batch_execute("CREATE TRIGGER reject_note BEFORE INSERT ON annotations BEGIN SELECT RAISE(ABORT, 'private user content'); END; CREATE TRIGGER reject_category BEFORE INSERT ON categories BEGIN SELECT RAISE(ABORT, 'private user content'); END;").expect("inject failures");
    let mut log = tempfile::tempfile().expect("log");
    let subscriber = tracing::Dispatch::new(
        tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(log.try_clone().expect("writer")))
            .finish(),
    );
    let bodies = [
        (
            quartz_protocol::Op::AnnotationsCreate,
            serde_json::json!({"entities":[{"uuid":"abcdef00-0000-4000-8000-000000000001","kind":"note","start_utc_ms":fixture.start,"end_utc_ms":fixture.start+1,"note":"private user content"}]}),
        ),
        (
            quartz_protocol::Op::CategoriesCreate,
            serde_json::json!({"entity":{"uuid":"abcdef00-0000-4000-8000-000000000002","name":"private user content","color":"neutral","tendency":"neutral"}}),
        ),
    ];
    for (op, body) in bodies {
        let error = tracing::dispatcher::with_default(&subscriber, || {
            WriteRequest::decode(op, body).expect("decode").execute(
                &mut fixture.store,
                quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
                None,
                &mut registry,
            )
        })
        .expect_err("injected failure");
        assert_eq!(error.kind, ErrorKind::Internal);
    }
    log.rewind().expect("rewind");
    let mut text = String::new();
    log.read_to_string(&mut text).expect("log text");
    assert_eq!(
        text.lines().count(),
        2,
        "each failed write logs one safe diagnostic: {text}"
    );
    assert!(text.contains("Database"), "typed database cause: {text}");
    assert!(!text.contains("private user content"));
}
#[test]
fn broken_annotation_storage_invariants_return_internal_and_log_safe_causes() {
    use crate::persistence::dispatch::WriteRequest;
    use diesel::connection::SimpleConnection;
    use std::io::{Read, Seek};
    enum Fault {
        DanglingCategory,
        MissingWrittenRow,
    }
    for fault in [Fault::DanglingCategory, Fault::MissingWrittenRow] {
        let mut fixture = QueryFixture::new(0);
        let mut registry = crate::rules::registry::RegistryShell::open(
            &mut fixture.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry");
        let request = quartz_protocol::annotations::AnnotationsCreateRequest {
            entities: vec![quartz_protocol::annotations::CreateAnnotation {
                uuid: quartz_protocol::annotations::AnnotationId(
                    "abcdef00-0000-4000-8000-000000000001"
                        .parse()
                        .expect("UUID"),
                ),
                kind: quartz_protocol::annotations::AnnotationKind::Note,
                values: quartz_protocol::annotations::AnnotationValues {
                    start_utc_ms: fixture.start,
                    end_utc_ms: fixture.start + 1,
                    category: None,
                    label_preset: None,
                    label: None,
                    note: Some("private invariant fixture".into()),
                },
            }],
        };
        let now = quartz_domain::capture::UtcInstant::try_from(0).expect("UTC");
        let expected_rows = match fault {
            Fault::DanglingCategory => {
                fixture
                    .store
                    .create_annotations(request.clone(), now)
                    .expect("existing annotation");
                fixture.store.writer.batch_execute("PRAGMA foreign_keys=OFF; UPDATE annotations SET category_id=9223372036854775807; PRAGMA foreign_keys=ON;").expect("dangling category fixture");
                1
            }
            Fault::MissingWrittenRow => {
                fixture.store.writer.batch_execute("CREATE TRIGGER remove_written_annotation AFTER INSERT ON annotations BEGIN DELETE FROM annotations WHERE id=NEW.id; END;").expect("remove inserted row");
                0
            }
        };
        fixture.store.take_committed_versions();
        let mut log = tempfile::tempfile().expect("isolated log");
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(log.try_clone().expect("writer")))
            .finish();
        let error = tracing::subscriber::with_default(subscriber, || {
            WriteRequest::decode(
                quartz_protocol::Op::AnnotationsCreate,
                serde_json::to_value(request).expect("request"),
            )
            .expect("decode")
            .execute(&mut fixture.store, now, None, &mut registry)
        })
        .expect_err("stored invariant");
        assert_eq!(error.kind, ErrorKind::Internal);
        assert_eq!(
            annotations::table
                .count()
                .get_result::<i64>(&mut fixture.store.writer)
                .expect("rows after rollback"),
            expected_rows
        );
        let changes = fixture.store.take_committed_versions();
        assert!(changes.facts.is_empty() && changes.metadata_version.is_none());
        log.rewind().expect("rewind");
        let mut text = String::new();
        log.read_to_string(&mut text).expect("diagnostic");
        assert_eq!(text.lines().count(), 1);
        assert!(
            text.contains("StoredAnnotation"),
            "typed storage invariant diagnostic: {text}"
        );
        assert!(!text.contains("private invariant fixture"));
    }
}
