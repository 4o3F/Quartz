use super::{CATEGORY_UUID, Fixture};
use crate::core::app::MainCommand;
use quartz_data::rules::registry::RegistryShell;
use quartz_domain::capture::UtcInstant;

#[test]
fn committed_category_is_immediately_usable_and_archive_retains_existing_references() {
    use quartz_protocol::{ErrorKind, Op};
    let mut fixture = Fixture::new();
    fixture
        .ipc(Op::CategoriesCreate, fixture.category_body())
        .expect("create");
    fixture
        .import_category("user.by-name", "研究")
        .expect("import new name immediately");
    fixture
        .import_category("user.by-uuid", CATEGORY_UUID)
        .expect("import new UUID immediately");
    let annotation = serde_json::json!({"entities":[{"uuid":"00000000-0000-4000-8000-000000000200","kind":"offline_activity","start_utc_ms":0,"end_utc_ms":1000,"category":{"kind":"uuid","uuid":CATEGORY_UUID}}]});
    let saved = fixture
        .ipc(Op::AnnotationsCreate, annotation.clone())
        .expect("annotate new category immediately");
    let rule_hashes = fixture
        .database
        .registry
        .snapshots()
        .load()
        .hashes()
        .clone();
    fixture
        .ipc(
            Op::CategoriesArchive,
            serde_json::json!({"uuid":CATEGORY_UUID,"archived":true}),
        )
        .expect("archive");
    assert_eq!(
        fixture.database.registry.snapshots().load().hashes(),
        &rule_hashes
    );
    fixture
        .import_category("user.archived-name", "研究")
        .expect_err("new rule rejects archived name");
    fixture
        .import_category("user.archived-uuid", CATEGORY_UUID)
        .expect_err("new rule rejects archived UUID");
    let mut rejected = annotation.clone();
    rejected["entities"][0]["uuid"] = serde_json::json!("00000000-0000-4000-8000-000000000201");
    assert_eq!(
        fixture
            .ipc(Op::AnnotationsCreate, rejected)
            .expect_err("new annotation rejects archive")
            .kind,
        ErrorKind::BadRequest
    );
    assert_eq!(
        fixture
            .ipc(Op::AnnotationsCreate, annotation)
            .expect("load original annotation by retry"),
        saved
    );
    let stored = fixture
        .database
        .store
        .rule_sets()
        .load()
        .expect("retained rule history");
    assert!(
        stored
            .sets()
            .contains_key(&"user.by-name".parse().expect("key"))
    );
    assert!(
        stored
            .sets()
            .contains_key(&"user.by-uuid".parse().expect("key"))
    );
    let builtin = quartz_domain::categories::builtin_uuid(
        quartz_domain::categories::BuiltinCategory::Development,
    );
    fixture
        .ipc(
            Op::CategoriesArchive,
            serde_json::json!({"uuid":builtin.0,"archived":true}),
        )
        .expect("archive builtin");
    let reopened = RegistryShell::open(
        &mut fixture.database.store,
        UtcInstant::try_from(0).expect("UTC"),
    )
    .expect("restart retains rules including archived builtin references");
    assert_eq!(reopened.snapshots().load().hashes(), &rule_hashes);
    assert!(
        !reopened
            .core()
            .state()
            .references()
            .resolve_category("builtin:development")
            .is_ok()
    );
    assert!(
        !reopened
            .core()
            .state()
            .references()
            .resolve_category(CATEGORY_UUID)
            .is_ok()
    );
    fixture
        .ipc(
            Op::CategoriesArchive,
            serde_json::json!({"uuid":CATEGORY_UUID,"archived":false}),
        )
        .expect("restore");
    fixture
        .import_category("user.restored", "研究")
        .expect("restored name immediately available");
}

#[test]
fn committed_day_offset_wakes_main_once_and_updates_query_versions() {
    let mut fixture = Fixture::new();
    fixture
        .database
        .publish_versions()
        .expect("initial versions");
    fixture
        .database
        .store
        .test_day_offset_write(240)
        .expect("committed offset");
    fixture
        .database
        .publish_versions()
        .expect("publish changed offset");
    assert!(matches!(
        fixture._commands.try_recv().expect("main notified"),
        MainCommand::DayOffsetChanged { offset } if offset.minutes() == 240
    ));
    fixture
        .database
        .publish_versions()
        .expect("unchanged versions");
    assert!(
        fixture._commands.try_recv().is_err(),
        "unchanged offset does not notify main"
    );
    fixture
        .database
        .store
        .test_day_offset_write(0)
        .expect("restore midnight");
    fixture
        .database
        .publish_versions()
        .expect("publish restored offset");
    assert!(matches!(
        fixture._commands.try_recv().expect("main notified"),
        MainCommand::DayOffsetChanged { offset } if offset == quartz_data::query::calendar::DayStartOffset::MIDNIGHT
    ));
}
