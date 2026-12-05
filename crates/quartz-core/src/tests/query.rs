use quartz_data::store::test_support as fixtures;
use quartz_data::store::test_support::query::QueryFixture;
use quartz_protocol::ErrorKind;
#[test]
fn write_failures_log_typed_causes_without_user_content() {
    use std::io::{Read, Seek};
    let mut fixture = QueryFixture::new(0);
    let mut registry = quartz_data::rules::registry::RegistryShell::open(
        &mut fixture.store,
        quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
    )
    .expect("registry");
    fixtures::reject_private_content_writes(&mut fixture.store).expect("inject failures");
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
            crate::ipc::test_support::write(op, body)
                .expect("decode")
                .execute(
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
    use std::io::{Read, Seek};
    enum Fault {
        DanglingCategory,
        MissingWrittenRow,
    }
    for fault in [Fault::DanglingCategory, Fault::MissingWrittenRow] {
        let mut fixture = QueryFixture::new(0);
        let mut registry = quartz_data::rules::registry::RegistryShell::open(
            &mut fixture.store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry");
        let request = quartz_schema::annotations::AnnotationsCreateRequest {
            entities: vec![quartz_schema::annotations::CreateAnnotation {
                uuid: quartz_schema::annotations::AnnotationId(
                    "abcdef00-0000-4000-8000-000000000001"
                        .parse()
                        .expect("UUID"),
                ),
                kind: quartz_schema::annotations::AnnotationKind::Note,
                values: quartz_schema::annotations::AnnotationValues {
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
                    .create_annotations(
                        crate::persistence::dispatch::input::StoreInput::from(request.clone()).0,
                        now,
                    )
                    .expect("existing annotation");
                fixtures::break_annotation_category(&mut fixture.store)
                    .expect("dangling category fixture");
                1
            }
            Fault::MissingWrittenRow => {
                fixtures::remove_written_annotations(&mut fixture.store)
                    .expect("remove inserted row");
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
            crate::ipc::test_support::write(
                quartz_protocol::Op::AnnotationsCreate,
                serde_json::to_value(request).expect("request"),
            )
            .expect("decode")
            .execute(&mut fixture.store, now, None, &mut registry)
        })
        .expect_err("stored invariant");
        assert_eq!(error.kind, ErrorKind::Internal);
        assert_eq!(
            fixtures::annotation_count(&mut fixture.store).expect("rows after rollback"),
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
