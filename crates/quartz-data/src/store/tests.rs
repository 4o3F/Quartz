use super::*;
use diesel::prelude::*;
use diesel::{
    connection::SimpleConnection,
    sql_types::{Integer, Text},
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn empty() -> SqliteConnection {
    let mut conn = SqliteConnection::establish(":memory:").expect("open memory database");
    Migrations.apply_all(&mut conn).expect("apply schema v1");
    conn
}

#[test]
fn migrate_empty_and_reopen_without_another_backup() {
    let directory = tempfile::tempdir().expect("temporary data directory");
    drop(Store::open(&DataDirectory::new(directory.path())).expect("first startup"));
    let before = fs::read_dir(directory.path().join("backups"))
        .expect("backup directory")
        .count();
    drop(Store::open(&DataDirectory::new(directory.path())).expect("repeat startup"));
    assert_eq!(
        fs::read_dir(directory.path().join("backups"))
            .expect("backup directory")
            .count(),
        before
    );
}

#[test]
fn enum_labels_match_every_rust_enum_exactly() {
    #[derive(Debug, Queryable, PartialEq, Eq, PartialOrd, Ord)]
    struct EnumLabel {
        enum_name: String,
        code: i32,
        label: String,
    }
    impl EnumLabel {
        fn all<T: enums::IntegerCode>() -> Vec<Self> {
            T::VARIANTS
                .iter()
                .map(|value| Self {
                    enum_name: T::COLUMN.to_string(),
                    code: value.code(),
                    label: value.label().to_owned(),
                })
                .collect()
        }
    }

    use schema::enum_labels::dsl::{code, enum_labels, enum_name, label};
    let mut conn = empty();
    let mut actual = enum_labels
        .select((enum_name, code, label))
        .load::<EnumLabel>(&mut conn)
        .expect("read enum labels");
    let mut expected = [
        EnumLabel::all::<enums::RunEndReason>(),
        EnumLabel::all::<enums::ClockEndReason>(),
        EnumLabel::all::<enums::ApplicationKind>(),
        EnumLabel::all::<enums::IntervalKind>(),
        EnumLabel::all::<enums::NoForegroundReason>(),
        EnumLabel::all::<enums::TitleStatus>(),
        EnumLabel::all::<enums::CaptureLevel>(),
        EnumLabel::all::<enums::IntervalEndReason>(),
        EnumLabel::all::<enums::AvailabilityReason>(),
        EnumLabel::all::<enums::AvailabilityEndReason>(),
        EnumLabel::all::<enums::IdleException>(),
        EnumLabel::all::<enums::CategoryTendency>(),
        EnumLabel::all::<enums::RuleSetKind>(),
        EnumLabel::all::<enums::RuleSetSource>(),
        EnumLabel::all::<enums::AnnotationKind>(),
        EnumLabel::all::<enums::AnnotationLabelPreset>(),
        EnumLabel::all::<enums::DataSource>(),
        EnumLabel::all::<enums::GapReason>(),
        EnumLabel::all::<enums::TimedPolicyKind>(),
        EnumLabel::all::<enums::PrivacyMode>(),
        EnumLabel::all::<enums::ProtocolObjectKind>(),
        EnumLabel::all::<enums::ProtocolEventKind>(),
        EnumLabel::all::<enums::ProtocolEventSource>(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    actual.retain(|row| {
        expected
            .iter()
            .any(|known| known.enum_name == row.enum_name)
    });
    actual.sort();
    expected.sort();
    assert_eq!(
        actual, expected,
        "migration labels must match every retained Rust enum"
    );
}

#[test]
fn every_enum_code_round_trips() {
    fn check<T: enums::IntegerCode + std::fmt::Debug + PartialEq>() {
        for &value in T::VARIANTS {
            assert_eq!(
                T::try_from(value.code()).ok(),
                Some(value),
                "{} code {} must round-trip",
                T::COLUMN,
                value.code()
            );
        }
    }

    check::<enums::RunEndReason>();
    check::<enums::ClockEndReason>();
    check::<enums::ApplicationKind>();
    check::<enums::IntervalKind>();
    check::<enums::NoForegroundReason>();
    check::<enums::TitleStatus>();
    check::<enums::CaptureLevel>();
    check::<enums::IntervalEndReason>();
    check::<enums::AvailabilityReason>();
    check::<enums::AvailabilityEndReason>();
    check::<enums::IdleException>();
    check::<enums::CategoryTendency>();
    check::<enums::RuleSetKind>();
    check::<enums::RuleSetSource>();
    check::<enums::AnnotationKind>();
    check::<enums::AnnotationLabelPreset>();
    check::<enums::DataSource>();
    check::<enums::GapReason>();
    check::<enums::TimedPolicyKind>();
    check::<enums::PrivacyMode>();
    check::<enums::ProtocolObjectKind>();
    check::<enums::ProtocolEventKind>();
    check::<enums::ProtocolEventSource>();
}

#[test]
fn unknown_sql_code_returns_decode_enum_error() {
    let mut conn = empty();
    #[derive(Debug, QueryableByName)]
    struct Unknown {
        #[diesel(sql_type = Integer)]
        #[diesel(deserialize_as = crate::store::enums::SqlCode<enums::TitleStatus>)]
        _value: enums::TitleStatus,
    }
    for code in [i32::MIN, -1, 0, 999, i32::MAX] {
        let error = diesel::sql_query("SELECT ? AS _value")
            .bind::<Integer, _>(code)
            .get_result::<Unknown>(&mut conn)
            .expect_err("unknown enum code must fail through SQL decoding");
        let diesel::result::Error::DeserializationError(source) = error else {
            panic!("expected a deserialization error for {code}: {error}");
        };
        let cause = source
            .downcast_ref::<enums::DecodeEnumError>()
            .expect("SQL decoding must preserve DecodeEnumError");
        assert_eq!(
            cause.enum_name,
            <enums::TitleStatus as enums::EnumColumn>::COLUMN
        );
        assert_eq!(
            cause.to_string(),
            format!("unknown title_status code {code}")
        );
        assert_eq!(cause.code, code);
    }
}

#[test]
fn newer_database_is_refused_without_modifying_any_database_bytes() {
    let directory = tempfile::tempdir().expect("temporary data directory");
    drop(Store::open(&DataDirectory::new(directory.path())).expect("initial migration"));
    let path = directory.path().join("quartz.db");
    {
        let mut conn = SqliteConnection::establish(path.to_str().expect("database path"))
            .expect("open database");
        conn.batch_execute(
            "INSERT INTO __diesel_schema_migrations(version) VALUES ('99999999999999'); PRAGMA user_version = 17;",
        )
        .expect("simulate future migration");
    }
    let before = fs::read(&path).expect("database bytes");
    let error = Store::open(&DataDirectory::new(directory.path())).expect_err("future database");
    let OpenStoreError::NewerDatabase {
        version,
        supported,
        user_version,
    } = error
    else {
        panic!("expected future database: {error}");
    };
    assert_eq!(version, "99999999999999");
    assert_eq!(user_version, 17);
    assert_eq!(
        supported,
        Migrations
            .migrations()
            .expect("migrations")
            .last()
            .expect("last migration")
            .name()
            .version()
            .to_string()
    );
    assert_eq!(fs::read(&path).expect("unchanged database"), before);
}

#[derive(QueryableByName, Debug, PartialEq, Eq)]
struct SchemaEntry {
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Text)]
    sql: String,
}

#[test]
fn fixture_migrates_to_identical_schema_and_keeps_boundary_data() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let path = directory.path().join("quartz.db");
    fs::write(&path, include_bytes!("../../../../tests/fixtures/db/v1.db")).expect("copy fixture");
    drop(Store::open(&DataDirectory::new(directory.path())).expect("migrate fixture"));
    let mut fixture = ReadOnlyStore::connect(&path)
        .expect("open fixture")
        .connection;
    assert_eq!(
        ConnectionSql::new(&mut fixture).schema_entries(),
        ConnectionSql::new(&mut empty()).schema_entries()
    );
    use schema::capture_runs::dsl::capture_runs;
    let runs = capture_runs
        .select(rows::CaptureRunsRow::as_select())
        .load::<rows::CaptureRunsRow>(&mut fixture)
        .expect("read fixture run");
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].started_utc_ms, 1_794_873_600_000);
    assert_eq!(runs[0].end_reason, Some(enums::RunEndReason::UserExit));
    assert!(runs[1].ended_utc_ms.is_none());
    assert!(
        ConnectionSql::new(&mut fixture)
            .is_healthy()
            .expect("fixture integrity")
    );
}

#[test]
fn migration_failure_rolls_back_its_transaction_and_backup_restores() {
    let directory = tempfile::tempdir().expect("data directory");
    drop(Store::open(&DataDirectory::new(directory.path())).expect("initial migration"));
    let path = directory.path().join("quartz.db");
    let mut conn = ReadOnlyStore::connect(&path)
        .expect("database before upgrade")
        .connection;
    let before = ConnectionSql::new(&mut conn).schema_entries();
    drop(conn);
    let mut rust = diesel_migrations::RustMigrationSource::new();
    rust.add_migration(
        "20990101000000",
        "successful",
        diesel_migrations::RustMigration::new(|conn: &mut SqliteConnection| {
            conn.batch_execute("CREATE TABLE successful_upgrade(id INTEGER);")
        }),
    )
    .expect("register successful migration");
    rust.add_migration("20990102000000", "broken", diesel_migrations::RustMigration::new(|conn: &mut SqliteConnection| conn.batch_execute("CREATE TABLE should_rollback(id INTEGER); INSERT INTO settings VALUES ('during-migration', '{}'); SELECT * FROM missing_table;"))).expect("register broken migration");
    struct WithRust(diesel_migrations::RustMigrationSource<SqliteConnection>);
    impl MigrationSource<diesel::sqlite::Sqlite> for WithRust {
        fn migrations(
            &self,
        ) -> diesel::migration::Result<
            Vec<Box<dyn diesel::migration::Migration<diesel::sqlite::Sqlite>>>,
        > {
            let mut migrations = Migrations.migrations()?;
            migrations.extend(self.0.migrations()?);
            Ok(migrations)
        }
    }
    let source = WithRust(rust);
    let error = Store::open_with_migrations(&DataDirectory::new(directory.path()), source)
        .expect_err("migration failure stops startup");
    let OpenStoreError::Migrate {
        backup,
        from_version,
        to_version,
        ..
    } = error
    else {
        panic!("expected migration error: {error}");
    };
    assert_eq!(from_version, "20990101000000");
    assert_eq!(to_version, "20990102000000");
    let mut failed = ReadOnlyStore::connect(&path)
        .expect("partially migrated database")
        .connection;
    let entries = ConnectionSql::new(&mut failed).schema_entries();
    assert!(entries.iter().any(|row| row.name == "successful_upgrade"));
    assert!(!entries.iter().any(|row| row.name == "should_rollback"));
    assert_eq!(
        ConnectionSql::new(&mut failed)
            .applied_versions()
            .expect("applied migrations")
            .len(),
        Migrations
            .migrations()
            .expect("registered migrations")
            .len()
            + 1
    );
    drop(failed);
    DataDirectory::new(directory.path())
        .restore_backup(&backup)
        .expect("restore pre-migration backup");
    let mut restored = ReadOnlyStore::connect(&path)
        .expect("restored database")
        .connection;
    assert_eq!(ConnectionSql::new(&mut restored).schema_entries(), before);
    assert!(
        ConnectionSql::new(&mut restored)
            .is_healthy()
            .expect("restored integrity")
    );
}

#[test]
fn readonly_connection_settings_and_uri_escaping() {
    let directory = tempfile::tempdir().expect("data directory");
    #[cfg(not(windows))]
    let nested = directory.path().join("data % # ? 中文");
    #[cfg(windows)]
    let nested = directory.path().join("data % # 中文");
    fs::create_dir(&nested).expect("special directory");
    let store = Store::open(&DataDirectory::new(&nested)).expect("special path startup");
    let mut reader = store.reader.expect("reader").connection;
    assert!(
        settings::Settings::new(&mut reader)
            .put_device_id("forbidden")
            .is_err()
    );
    #[derive(QueryableByName)]
    struct Setting {
        #[diesel(sql_type = Integer)]
        foreign_keys: i32,
    }
    assert_eq!(
        diesel::sql_query("PRAGMA foreign_keys")
            .get_result::<Setting>(&mut reader)
            .expect("foreign keys")
            .foreign_keys,
        1
    );
}

#[test]
fn checks_and_partial_indexes_enforce_open_intervals() {
    let mut conn = empty();
    conn.batch_execute("PRAGMA foreign_keys=ON; INSERT INTO capture_runs (id,device_id,win_session_id,app_version,started_utc_ms,confirmed_utc_ms) VALUES (1,'fixture',1,'0',0,0); INSERT INTO clock_segments (id,run_id,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES (1,1,0,0,0,0);").expect("parents");
    let insert = "INSERT INTO intervals(run_id,sequence,clock_segment_id,kind,title_status,capture_level,session_key,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(1,1,1,2,2,1,1,0,0,0,0)";
    conn.batch_execute(insert).expect("first open interval");
    assert!(
        conn.batch_execute(insert).is_err(),
        "one open interval per run"
    );
    assert!(
        conn.batch_execute("UPDATE intervals SET end_utc_ms=1")
            .is_err(),
        "closed rows have no confirmation"
    );
    assert!(
        conn.batch_execute("UPDATE intervals SET end_utc_ms=-1, confirmed_utc_ms=NULL")
            .is_err(),
        "end cannot precede start"
    );
    for view in [
        "intervals_v",
        "availability_intervals_v",
        "web_intervals_v",
        "capture_gaps_v",
        "annotations_v",
    ] {
        diesel::sql_query(format!("SELECT * FROM {view} LIMIT 1"))
            .execute(&mut conn)
            .expect("diagnostic view resolves");
    }
}

#[test]
fn released_migration_files_match_lock_and_no_migration_is_unlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lock = fs::read_to_string(root.join("migrations.lock")).expect("migration lock");
    let expected: BTreeMap<_, _> = lock
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| {
            let (hash, path) = line.split_once("  ").expect("sha256 and relative path");
            (path.to_owned(), hash.to_owned())
        })
        .collect();
    let mut actual = BTreeMap::new();
    for migration in fs::read_dir(root.join("migrations")).expect("migrations") {
        let migration = migration.expect("migration entry");
        for file in fs::read_dir(migration.path()).expect("migration files") {
            let file = file.expect("migration file");
            let path = file.path();
            assert!(path.is_file(), "migration entries must be files");
            let relative = path
                .strip_prefix(root)
                .expect("relative migration path")
                .to_str()
                .expect("Unicode migration name")
                .replace('\\', "/");
            actual.insert(
                relative,
                Sha256::digest(fs::read(path).expect("migration contents"))
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
            );
        }
    }
    assert_eq!(
        actual, expected,
        "released migration content and inventory are immutable"
    );
}

#[test]
fn prune_only_generated_backups_and_keep_two_newest() {
    let directory = tempfile::tempdir().expect("backup directory");
    let root = DataDirectory::new(directory.path());
    fs::create_dir_all(root.backups()).expect("backups directory");
    for name in [
        "pre-migrate-0--42.db",
        "pre-migrate-0-1.db",
        "pre-migrate-20261116000000-2.db",
        "pre-migrate-0-3.db",
        "manual.db",
        "manual-20261127T085340Z.db",
        "pre-migrate-not-generated.db",
    ] {
        fs::write(root.backups().join(name), []).expect("backup file");
    }
    root.prune_backups();
    assert!(!root.backups().join("pre-migrate-0--42.db").exists());
    assert!(!root.backups().join("pre-migrate-0-1.db").exists());
    assert!(
        root.backups()
            .join("pre-migrate-20261116000000-2.db")
            .exists()
    );
    assert!(root.backups().join("pre-migrate-0-3.db").exists());
    assert!(root.backups().join("manual-20261127T085340Z.db").exists());
    assert_eq!(fs::read_dir(root.backups()).expect("backups").count(), 5);
}

#[test]
fn availability_and_web_open_indexes_and_range_checks() {
    let mut conn = empty();
    conn.batch_execute("PRAGMA foreign_keys=ON; INSERT INTO capture_runs (id,device_id,win_session_id,app_version,started_utc_ms,confirmed_utc_ms) VALUES (1,'fixture',1,'0',0,0); INSERT INTO clock_segments (id,run_id,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES (1,1,0,0,0,0);").expect("parents");
    let availability = "INSERT INTO availability_intervals(run_id,clock_segment_id,reason,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms,policy_version) VALUES(1,1,1,0,0,0,0,1)";
    conn.batch_execute(availability)
        .expect("first idle interval");
    assert!(
        conn.batch_execute(availability).is_err(),
        "one open interval for each availability reason"
    );
    conn.batch_execute(&availability.replace("VALUES(1,1,1,", "VALUES(1,1,2,"))
        .expect("simultaneous locked reason");
    conn.batch_execute("INSERT INTO intervals(id,run_id,sequence,clock_segment_id,kind,title_status,capture_level,session_key,start_utc_ms,start_mono_ms,confirmed_utc_ms,confirmed_mono_ms) VALUES(1,1,1,1,2,2,1,1,0,0,0,0); INSERT INTO browser_streams VALUES(1,'fixture','profile','extension',NULL,0,0);").expect("web parents");
    let web = "INSERT INTO web_intervals(stream_id,interval_id,start_utc_ms,confirmed_utc_ms,tab_title_status,link_status,web_level) VALUES(1,1,0,0,5,1,2)";
    conn.batch_execute(web).expect("first web interval");
    assert!(
        conn.batch_execute(web).is_err(),
        "one open web interval per stream"
    );
    assert!(
        conn.batch_execute("UPDATE web_intervals SET interval_id=999")
            .is_err(),
        "foreign keys enforced"
    );
    assert!(conn.batch_execute("INSERT INTO annotations(uuid,kind,start_utc_ms,end_utc_ms,created_utc_ms,updated_utc_ms) VALUES('invalid',5,1,1,0,0)").is_err(), "annotations require positive duration");
    assert!(conn.batch_execute("INSERT INTO deletion_barriers(start_utc_ms,end_utc_ms,scope,created_utc_ms) VALUES(1,0,'{}',0)").is_err(), "barriers require ordered bounds");
}

impl ConnectionSql<'_> {
    fn schema_entries(&mut self) -> Vec<SchemaEntry> {
        diesel::sql_query("SELECT name, sql FROM sqlite_schema WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' ORDER BY name").load(self.connection).expect("read schema")
    }
}

#[test]
fn timed_policy_constraints_enforce_scope_mode_order_and_foreign_keys() {
    use diesel::result::{DatabaseErrorKind, Error};
    let mut conn = empty();
    conn.batch_execute("PRAGMA foreign_keys = ON; INSERT INTO applications (id, identity_key, kind, exe_path, display_name, first_seen_utc_ms) VALUES (1, 'exe:test', 1, 'test', 'test', 0);").expect("application scope");
    for values in [
        "(1, NULL, NULL, 0, 100)",
        "(2, 3, NULL, 0, 100)",
        "(3, NULL, NULL, 0, 100)",
        "(4, NULL, 1, 0, 100)",
        "(5, NULL, 1, 0, 100)",
    ] {
        conn.batch_execute(&format!("INSERT INTO timed_policies VALUES {values}"))
            .expect("valid policy");
    }
    conn.batch_execute("DELETE FROM timed_policies")
        .expect("clear policies");
    for values in [
        "(2, NULL, NULL, 0, 100)",
        "(1, 1, NULL, 0, 100)",
        "(3, NULL, 1, 0, 100)",
        "(4, NULL, NULL, 0, 100)",
        "(5, NULL, NULL, 0, 100)",
        "(2, 4, NULL, 0, 100)",
        "(6, NULL, NULL, 0, 100)",
        "(1, NULL, NULL, 100, 0)",
        "(1, NULL, NULL, NULL, 100)",
        "(1, NULL, NULL, 0, NULL)",
    ] {
        let error = conn
            .batch_execute(&format!("INSERT INTO timed_policies VALUES {values}"))
            .expect_err("invalid policy");
        assert!(
            matches!(
                error,
                Error::DatabaseError(
                    DatabaseErrorKind::CheckViolation | DatabaseErrorKind::NotNullViolation,
                    _
                )
            ),
            "{values}: {error}"
        );
    }
    let error = conn
        .batch_execute("INSERT INTO timed_policies VALUES (4, NULL, 99, 0, 100)")
        .expect_err("unknown application");
    assert!(matches!(
        error,
        Error::DatabaseError(DatabaseErrorKind::ForeignKeyViolation, _)
    ));
}

#[test]
fn backup_names_round_trip_and_preserve_negative_timestamps() {
    let parsed = BackupName::parse("pre-migrate-20261116000000--42.db").expect("generated backup");
    assert_eq!(parsed.version, "20261116000000");
    assert_eq!(parsed.timestamp, -42);
    assert_eq!(parsed.to_string(), "pre-migrate-20261116000000--42.db");
    for name in [
        "manual.db",
        "pre-migrate--1.db",
        "pre-migrate-v1-1.db",
        "pre-migrate-0-overflow.db",
        "pre-migrate-0-9223372036854775808.db",
    ] {
        assert!(
            BackupName::parse(name).is_none(),
            "unrecognized backup {name}"
        );
    }
}

#[test]
fn sqlite_versions_compare_numerically_and_reject_malformed_components() {
    assert!("3.9.0".parse::<SqliteVersion>().expect("valid version") < SqliteVersion::MINIMUM);
    assert!("3.100.0".parse::<SqliteVersion>().expect("valid version") > SqliteVersion::MINIMUM);
    assert_eq!(
        "3.51.3".parse::<SqliteVersion>().expect("minimum version"),
        SqliteVersion::MINIMUM
    );
    for version in ["3.51", "3.51.3.1"] {
        assert!(
            matches!(
                version.parse::<SqliteVersion>(),
                Err(ParseSqliteVersionError::Components)
            ),
            "{version}"
        );
    }
    for version in ["3.no.3", "3.51.-1", "3.51.4294967296"] {
        assert!(
            matches!(
                version.parse::<SqliteVersion>(),
                Err(ParseSqliteVersionError::Integer { .. })
            ),
            "{version}"
        );
    }
}

#[test]
fn prune_backups_propagates_directory_read_failure() {
    let temporary = tempfile::tempdir().expect("temporary directory");
    let directory = DataDirectory::new(temporary.path());
    let error = directory
        .try_prune_backups()
        .expect_err("missing backup directory");
    assert!(
        matches!(error, PruneMigrationBackupsError::ReadDirectory { source } if source.kind() == std::io::ErrorKind::NotFound)
    );
}

struct RestoreFixture {
    directory: DataDirectory,
    backup: PathBuf,
    _temporary: tempfile::TempDir,
}
impl RestoreFixture {
    fn new() -> Self {
        let temporary = tempfile::tempdir().expect("isolated restore");
        let directory = DataDirectory::new(temporary.path());
        let backup = temporary.path().join("backup.db");
        let mut store = Store::open(&directory).expect("live store");
        store
            .test_metadata_write(versions::TestCommit::Commit)
            .expect("backup marker");
        ConnectionSql::new(&mut store.writer)
            .backup(backup.to_str().expect("backup path"))
            .expect("independent backup");
        drop(store.reader.take());
        assert!(
            ConnectionSql::new(&mut store.writer)
                .checkpoint()
                .expect("checkpoint fixture")
        );
        drop(store);
        Self {
            directory,
            backup,
            _temporary: temporary,
        }
    }
    fn assert_restored(&self) {
        let mut restored = Store::open(&self.directory).expect("restored store");
        assert_eq!(restored.rule_read_metadata().expect("backup marker"), 1);
        assert!(
            ConnectionSql::new(&mut restored.writer)
                .is_healthy()
                .expect("integrity")
        );
    }
    fn sidecar(&self, suffix: &str) -> PathBuf {
        let mut path = self.directory.database().into_os_string();
        path.push(suffix);
        PathBuf::from(path)
    }
}

#[test]
fn restore_rejects_unrelated_and_incomplete_databases_before_replacement() {
    let fixture = RestoreFixture::new();
    let original = fs::read(fixture.directory.database()).expect("live database");
    let input = fixture.backup.with_file_name("unrelated.db");
    fs::write(&input, []).expect("empty file");
    for sql in [
        "",
        "CREATE TABLE unrelated(id INTEGER)",
        "CREATE TABLE __diesel_schema_migrations(version TEXT PRIMARY KEY); INSERT INTO __diesel_schema_migrations VALUES ('20261116000000')",
    ] {
        if !sql.is_empty() {
            SqliteConnection::establish(input.to_str().expect("path"))
                .expect("open input")
                .batch_execute(sql)
                .expect("fixture");
        }
        assert!(matches!(
            fixture.directory.restore_backup(&input),
            Err(RestoreBackupError::InvalidBackup)
        ));
        assert!(!fixture.directory.staged_restore().exists());
        assert!(fs::read(fixture.directory.database()).expect("unchanged") == original);
    }
    let mut backup =
        SqliteConnection::establish(fixture.backup.to_str().expect("path")).expect("open backup");
    backup
        .batch_execute("DELETE FROM __diesel_schema_migrations WHERE version='20261123000000'")
        .expect("gap");
    drop(backup);
    assert!(matches!(
        fixture.directory.restore_backup(&fixture.backup),
        Err(RestoreBackupError::InvalidBackup)
    ));
    assert!(fs::read(fixture.directory.database()).expect("unchanged") == original);
}

#[test]
fn restore_accepts_an_older_quartz_schema() {
    let fixture = RestoreFixture::new();
    fs::write(
        &fixture.backup,
        include_bytes!("../../../../tests/fixtures/db/v1.db"),
    )
    .expect("v1");
    fixture
        .directory
        .restore_backup(&fixture.backup)
        .expect("restore v1");
    let mut store = Store::open(&fixture.directory).expect("upgrade v1");
    assert_eq!(
        schema::capture_runs::table
            .count()
            .get_result::<i64>(&mut store.writer)
            .expect("runs"),
        2
    );
}

#[test]
fn restore_replaces_not_a_database() {
    let fixture = RestoreFixture::new();
    fs::write(fixture.directory.database(), b"not a database").expect("corrupt file");
    fixture
        .directory
        .restore_backup(&fixture.backup)
        .expect("restore invalid header");
    fixture.assert_restored();
}

#[test]
fn restore_replaces_corrupt_btree() {
    let fixture = RestoreFixture::new();
    let mut bytes = fs::read(fixture.directory.database()).expect("database bytes");
    // The first b-tree page starts after SQLite's 100-byte database header.
    const FIRST_BTREE_HEADER: usize = 100;
    bytes[FIRST_BTREE_HEADER] = 0;
    fs::write(fixture.directory.database(), bytes).expect("corrupt b-tree");
    fixture
        .directory
        .restore_backup(&fixture.backup)
        .expect("restore corrupt b-tree");
    fixture.assert_restored();
}

#[test]
fn restore_removes_surviving_committed_wal_when_main_is_missing() {
    let fixture = RestoreFixture::new();
    let mut live = Store::open(&fixture.directory).expect("live store");
    live.test_metadata_write(versions::TestCommit::Commit)
        .expect("newer marker in WAL");
    let wal = fs::read(fixture.sidecar("-wal")).expect("committed WAL");
    let shm = fs::read(fixture.sidecar("-shm")).expect("shared memory");
    drop(live);
    fs::remove_file(fixture.directory.database()).expect("missing main");
    fs::write(fixture.sidecar("-wal"), wal).expect("surviving WAL");
    fs::write(fixture.sidecar("-shm"), shm).expect("surviving SHM");
    fixture
        .directory
        .restore_backup(&fixture.backup)
        .expect("restore without main");
    assert!(
        !fixture.sidecar("-wal").exists(),
        "old WAL must be gone before opening the replacement"
    );
    assert!(
        !fixture.sidecar("-shm").exists(),
        "old SHM must be gone before opening the replacement"
    );
    fixture.assert_restored();
}

#[test]
fn restore_refuses_busy_live_database_and_keeps_committed_data() {
    let fixture = RestoreFixture::new();
    let mut live = Store::open(&fixture.directory).expect("live store");
    let mut snapshot = live.take_query_reader().expect("reader").snapshot();
    snapshot.begin().expect("hold read lock");
    live.test_metadata_write(versions::TestCommit::Commit)
        .expect("new live data");
    assert!(matches!(
        fixture.directory.restore_backup(&fixture.backup),
        Err(RestoreBackupError::Busy)
    ));
    assert!(fixture.directory.database().exists());
    assert_eq!(live.rule_read_metadata().expect("live data retained"), 2);
    snapshot.finish().expect("release reader");
}

#[test]
fn restore_refuses_idle_wal_connection_and_keeps_live_database() {
    let fixture = RestoreFixture::new();
    let mut live = Store::open(&fixture.directory).expect("live connection");
    live.test_metadata_write(versions::TestCommit::Commit)
        .expect("newer live data");
    assert!(matches!(
        fixture.directory.restore_backup(&fixture.backup),
        Err(RestoreBackupError::Busy)
    ));
    assert_eq!(live.rule_read_metadata().expect("live data"), 2);
}

#[test]
fn restore_refuses_locked_corrupt_database() {
    let fixture = RestoreFixture::new();
    let corrupt = b"not a SQLite database";
    fs::write(fixture.directory.database(), corrupt).expect("corrupt live database");
    let locked = restore::RestoreDatabase::prepare(&fixture.directory.database())
        .expect("hold corrupt file lock");
    assert!(matches!(
        fixture.directory.restore_backup(&fixture.backup),
        Err(RestoreBackupError::Busy)
    ));
    assert!(
        fs::read(fixture.directory.database()).expect("original file retained") == corrupt,
        "busy restore must retain corrupt file"
    );
    drop(locked);
    fixture
        .directory
        .restore_backup(&fixture.backup)
        .expect("restore after lock released");
    fixture.assert_restored();
}

#[test]
fn restore_sidecar_cleanup_failure_keeps_old_and_staged_database() {
    let fixture = RestoreFixture::new();
    let original = fs::read(fixture.directory.database()).expect("original database");
    // A directory at the sidecar path makes removal fail on both Windows and Unix.
    fs::create_dir(fixture.sidecar("-wal")).expect("block sidecar deletion");
    assert!(fixture.directory.restore_backup(&fixture.backup).is_err());
    assert!(
        fs::read(fixture.directory.database()).expect("original database retained") == original,
        "failed restore must retain original file"
    );
    assert!(
        fixture.directory.staged_restore().is_file(),
        "synced replacement remains available"
    );
}

#[test]
fn restore_removes_surviving_hot_journal_when_main_is_missing() {
    const FIXTURE_ROWS: usize = 16;
    const PAYLOAD_BYTES: usize = 4096;
    const CACHE_PAGES: usize = 1;
    const JOURNAL_MAGIC: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];
    let fixture = RestoreFixture::new();
    let mut live =
        SqliteConnection::establish(fixture.directory.database().to_str().expect("live path"))
            .expect("rollback-mode database");
    live.batch_execute(&format!("PRAGMA journal_mode = DELETE; PRAGMA synchronous = FULL; PRAGMA cache_size = {CACHE_PAGES}; PRAGMA cache_spill = ON; CREATE TABLE journal_fixture (payload BLOB NOT NULL)")).expect("rollback journal setup");
    for _ in 0..FIXTURE_ROWS {
        live.batch_execute(&format!(
            "INSERT INTO journal_fixture VALUES (zeroblob({PAYLOAD_BYTES}))"
        ))
        .expect("pages to spill");
    }
    live.batch_execute(&format!("BEGIN IMMEDIATE; UPDATE settings SET value = '2' WHERE key = 'metadata_version'; UPDATE journal_fixture SET payload = randomblob({PAYLOAD_BYTES})")).expect("spill uncommitted pages and sync journal");
    let journal = fs::read(fixture.sidecar("-journal")).expect("hot rollback journal");
    assert!(
        journal.starts_with(&JOURNAL_MAGIC),
        "fixture must have a synced hot journal header"
    );
    live.batch_execute("ROLLBACK")
        .expect("release fixture connection");
    drop(live);
    fs::remove_file(fixture.directory.database()).expect("missing main database");
    fs::write(fixture.sidecar("-journal"), journal).expect("surviving hot journal");
    fixture
        .directory
        .restore_backup(&fixture.backup)
        .expect("restore without main");
    assert!(
        !fixture.sidecar("-journal").exists(),
        "stale rollback journal must be removed before opening the replacement"
    );
    fixture.assert_restored();
}

#[test]
fn label_preset_migration_converts_only_legacy_rest_notes() {
    use diesel::sql_types::Nullable;
    use enums::IntegerCode;
    #[derive(Debug, QueryableByName)]
    struct MigratedAnnotation {
        #[diesel(sql_type = Nullable<Text>)]
        label: Option<String>,
        #[diesel(sql_type = Nullable<Text>)]
        note: Option<String>,
        #[diesel(sql_type = Nullable<Integer>)]
        label_preset: Option<i32>,
    }
    let directory = tempfile::tempdir().expect("legacy database directory");
    let path = directory.path().join("quartz.db");
    fs::write(&path, include_bytes!("../../../../tests/fixtures/db/v1.db"))
        .expect("legacy database");
    let rest = "\u{4f11}\u{606f}";
    let mut legacy = SqliteConnection::establish(path.to_str().expect("database path"))
        .expect("legacy connection");
    legacy
        .batch_execute("DELETE FROM annotations;")
        .expect("empty legacy annotations");
    let kinds = [
        enums::AnnotationKind::Note,
        enums::AnnotationKind::Note,
        enums::AnnotationKind::Note,
        enums::AnnotationKind::Note,
        enums::AnnotationKind::CategoryOverride,
        enums::AnnotationKind::OfflineActivity,
        enums::AnnotationKind::ActiveOverride,
        enums::AnnotationKind::DismissedAway,
    ];
    for (index, kind) in kinds.iter().enumerate() {
        let identity = index + 1;
        let label = if identity == 3 { "custom" } else { rest };
        let note = match identity {
            2 => Some("user note"),
            4 => Some(""),
            _ => None,
        };
        diesel::sql_query("INSERT INTO annotations(uuid,kind,start_utc_ms,end_utc_ms,label,note,created_utc_ms,updated_utc_ms) VALUES (?, ?, 0, 1000, ?, ?, 10, 20)")
            .bind::<Text, _>(format!("legacy-{identity}"))
            .bind::<Integer, _>(kind.code())
            .bind::<Text, _>(label)
            .bind::<Nullable<Text>, _>(note)
            .execute(&mut legacy).expect("legacy annotation");
    }
    drop(legacy);
    drop(Store::open(&DataDirectory::new(directory.path())).expect("migrate legacy annotations"));
    let mut migrated = ReadOnlyStore::connect(&path)
        .expect("migrated connection")
        .connection;
    let rows = diesel::sql_query("SELECT label, note, label_preset FROM annotations ORDER BY uuid")
        .load::<MigratedAnnotation>(&mut migrated)
        .expect("read migrated annotations");
    assert_eq!(rows.len(), 8);
    assert_eq!(
        rows[0].label_preset,
        Some(enums::AnnotationLabelPreset::Rest.code())
    );
    assert_eq!(rows[0].label, None);
    assert_eq!(rows[0].note, None);
    for (index, row) in rows.iter().enumerate().skip(1) {
        assert_eq!(row.label_preset, None);
        assert_eq!(
            row.label.as_deref(),
            Some(if index == 2 { "custom" } else { rest })
        );
        assert_eq!(
            row.note.as_deref(),
            match index {
                1 => Some("user note"),
                3 => Some(""),
                _ => None,
            }
        );
    }
    #[derive(QueryableByName)]
    struct PresetLabel {
        #[diesel(sql_type = Text)]
        label_preset_label: String,
    }
    let view =
        diesel::sql_query("SELECT label_preset_label FROM annotations_v WHERE uuid = 'legacy-1'")
            .get_result::<PresetLabel>(&mut migrated)
            .expect("diagnostic preset name");
    assert_eq!(
        view.label_preset_label,
        enums::AnnotationLabelPreset::Rest.label()
    );
}

#[test]
fn label_preset_check_rejects_non_note_kinds_and_unknown_codes() {
    use enums::IntegerCode;
    let mut conn = empty();
    for kind in [
        enums::AnnotationKind::CategoryOverride,
        enums::AnnotationKind::OfflineActivity,
        enums::AnnotationKind::ActiveOverride,
        enums::AnnotationKind::DismissedAway,
    ] {
        let result = diesel::sql_query("INSERT INTO annotations(uuid,kind,start_utc_ms,end_utc_ms,created_utc_ms,updated_utc_ms,label_preset) VALUES ('invalid', ?, 0, 100, 0, 0, ?)")
            .bind::<Integer, _>(kind.code())
            .bind::<Integer, _>(enums::AnnotationLabelPreset::Rest.code())
            .execute(&mut conn);
        assert!(
            matches!(
                result,
                Err(diesel::result::Error::DatabaseError(
                    diesel::result::DatabaseErrorKind::CheckViolation,
                    _
                ))
            ),
            "{kind:?}"
        );
    }
    for code in [i32::MIN, -1, 0, 2, i32::MAX] {
        let result = diesel::sql_query("INSERT INTO annotations(uuid,kind,start_utc_ms,end_utc_ms,created_utc_ms,updated_utc_ms,label_preset) VALUES ('invalid', ?, 0, 100, 0, 0, ?)")
            .bind::<Integer, _>(enums::AnnotationKind::Note.code())
            .bind::<Integer, _>(code)
            .execute(&mut conn);
        assert!(
            matches!(
                result,
                Err(diesel::result::Error::DatabaseError(
                    diesel::result::DatabaseErrorKind::CheckViolation,
                    _
                ))
            ),
            "unknown preset {code}"
        );
    }
}

fn protocol_uuid(value: i64) -> String {
    format!("00000000-0000-0000-0000-{value:012x}")
}

fn protocol_object(
    conn: &mut SqliteConnection,
    id: i64,
    kind: enums::ProtocolObjectKind,
    parent: Option<i64>,
) {
    diesel::insert_into(schema::protocol_objects::table)
        .values(rows::ProtocolObjectsRow {
            id: Some(id),
            uuid: protocol_uuid(id),
            kind,
            name: format!("object {id}"),
            config: "{\"version\":1}".to_owned(),
            parent_id: parent,
            created_utc_ms: 0,
            archived: 0,
        })
        .execute(conn)
        .expect("protocol object");
}

fn protocol_request(conn: &mut SqliteConnection, id: i64) {
    diesel::insert_into(schema::protocol_requests::table)
        .values(rows::ProtocolRequestsRow {
            uuid: protocol_uuid(id),
            request_hash: "a".repeat(64),
            receipt: "{\"version\":1}".to_owned(),
            created_utc_ms: 0,
            external_source_id: None,
        })
        .execute(conn)
        .expect("protocol request");
}

fn protocol_event(
    id: i64,
    object: i64,
    kind: enums::ProtocolEventKind,
    day: Option<&str>,
) -> rows::ProtocolEventsRow {
    rows::ProtocolEventsRow {
        id: Some(id),
        uuid: protocol_uuid(id + 1000),
        request_uuid: protocol_uuid(100),
        object_id: object,
        kind,
        at_utc_ms: -id,
        created_utc_ms: 0,
        source: enums::ProtocolEventSource::User,
        external_source_id: None,
        ref_event_id: None,
        logical_date: day.map(str::to_owned),
        payload: "{\"version\":1}".to_owned(),
        evidence_deleted: 0,
    }
}

fn protocol_fixture() -> SqliteConnection {
    let mut conn = empty();
    conn.batch_execute("PRAGMA foreign_keys=ON;")
        .expect("foreign keys");
    protocol_object(&mut conn, 1, enums::ProtocolObjectKind::Chain, None);
    protocol_object(
        &mut conn,
        2,
        enums::ProtocolObjectKind::Reservation,
        Some(1),
    );
    protocol_object(&mut conn, 3, enums::ProtocolObjectKind::Policy, None);
    protocol_object(&mut conn, 4, enums::ProtocolObjectKind::Policy, Some(3));
    protocol_request(&mut conn, 100);
    conn
}

#[test]
fn selfreg_migration_keeps_protocol_tables_empty_when_disabled() {
    let directory = tempfile::tempdir().expect("data directory");
    let store = Store::open(&DataDirectory::new(directory.path())).expect("startup");
    let mut conn = store.reader.expect("reader").connection;
    assert_eq!(
        schema::protocol_objects::table
            .count()
            .get_result::<i64>(&mut conn)
            .expect("objects"),
        0
    );
    assert_eq!(
        schema::protocol_events::table
            .count()
            .get_result::<i64>(&mut conn)
            .expect("events"),
        0
    );
    assert_eq!(
        schema::protocol_requests::table
            .count()
            .get_result::<i64>(&mut conn)
            .expect("requests"),
        0
    );
    assert_eq!(
        schema::external_sources::table
            .count()
            .get_result::<i64>(&mut conn)
            .expect("sources"),
        0
    );
}

#[test]
fn selfreg_migration_preserves_existing_rule_sets_and_versions() {
    let mut conn = SqliteConnection::establish(":memory:").expect("legacy connection");
    conn.batch_execute(include_str!(
        "../../migrations/20261116000000_schema_v1/up.sql"
    ))
    .expect("schema v1");
    conn.batch_execute(include_str!(
        "../../migrations/20261123000000_annotation_label_preset/up.sql"
    ))
    .expect("schema v2");
    conn.batch_execute("PRAGMA foreign_keys=ON; INSERT INTO rule_sets(id,key,kind,source,name,sibling_order,current_version,created_utc_ms) VALUES(1,'user.example',1,2,'example',0,1,42); INSERT INTO rule_set_versions(set_id,version,content,content_hash,created_utc_ms) VALUES(1,1,'{}','legacy-hash',42);").expect("existing rules");
    conn.transaction::<_, diesel::result::Error, _>(|conn| {
        conn.batch_execute(include_str!(
            "../../migrations/20261128000000_selfreg/up.sql"
        ))
    })
    .expect("selfreg migration");
    conn.transaction::<_, diesel::result::Error, _>(|conn| {
        conn.batch_execute(include_str!(
            "../../migrations/20261129000000_selfreg_redaction/up.sql"
        ))
    })
    .expect("redaction migration");
    conn.transaction::<_, diesel::result::Error, _>(|conn| {
        conn.batch_execute(include_str!(
            "../../migrations/20261130000000_policy_protection/up.sql"
        ))
    })
    .expect("policy protection migration");
    conn.transaction::<_, diesel::result::Error, _>(|conn| {
        conn.batch_execute(include_str!(
            "../../migrations/20261130010000_policy_groups/up.sql"
        ))
    })
    .expect("policy group migration");
    conn.transaction::<_, diesel::result::Error, _>(|conn| {
        conn.batch_execute(include_str!(
            "../../migrations/20261204000000_evidence_deleted/up.sql"
        ))
    })
    .expect("evidence deletion migration");
    let rule = schema::rule_sets::table
        .select(rows::RuleSetsRow::as_select())
        .first::<rows::RuleSetsRow>(&mut conn)
        .expect("retained rule");
    assert_eq!(
        (rule.key.as_str(), rule.created_utc_ms, rule.current_version),
        ("user.example", 42, 1)
    );
    let version = schema::rule_set_versions::table
        .select(rows::RuleSetVersionsRow::as_select())
        .first::<rows::RuleSetVersionsRow>(&mut conn)
        .expect("retained version");
    assert_eq!(
        (version.content.as_str(), version.content_hash.as_str()),
        ("{}", "legacy-hash")
    );
    let owner = schema::rule_sets::table
        .select(rows::RuleSetChainRow::as_select())
        .first::<rows::RuleSetChainRow>(&mut conn)
        .expect("empty chain ownership");
    assert_eq!(owner.chain_generation, None);
    assert_eq!(
        ConnectionSql::new(&mut conn)
            .schema_entries()
            .into_iter()
            .filter(|e| !e.name.starts_with("__diesel"))
            .collect::<Vec<_>>(),
        ConnectionSql::new(&mut empty())
            .schema_entries()
            .into_iter()
            .filter(|e| !e.name.starts_with("__diesel"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn selfreg_objects_enforce_parent_kinds_cycles_json_and_closed_values() {
    let mut conn = protocol_fixture();
    for statement in [
        "UPDATE protocol_objects SET parent_id=3 WHERE id=2",
        "UPDATE protocol_objects SET parent_id=1 WHERE id=3",
        "UPDATE protocol_objects SET parent_id=4 WHERE id=3",
        "UPDATE protocol_objects SET parent_id=3 WHERE id=3",
        "UPDATE protocol_objects SET kind=3 WHERE id=1",
        "UPDATE protocol_objects SET parent_id=NULL WHERE id=2",
        "UPDATE protocol_objects SET parent_id=999 WHERE id=4",
        "UPDATE protocol_objects SET kind=0 WHERE id=1",
        "UPDATE protocol_objects SET archived=2 WHERE id=1",
        "UPDATE protocol_objects SET uuid='not-a-uuid' WHERE id=1",
        "UPDATE protocol_objects SET name=' ' WHERE id=1",
        "UPDATE protocol_objects SET config='{}' WHERE id=1",
        "UPDATE protocol_objects SET config='[]' WHERE id=1",
        "UPDATE protocol_objects SET config='invalid' WHERE id=1",
        "UPDATE protocol_objects SET config='{\"version\":0}' WHERE id=1",
        "UPDATE protocol_objects SET config='{\"version\":1.5}' WHERE id=1",
    ] {
        assert!(
            conn.batch_execute(statement).is_err(),
            "must reject {statement}"
        );
    }
    conn.batch_execute("UPDATE protocol_objects SET parent_id=NULL WHERE id=4; UPDATE protocol_objects SET parent_id=4 WHERE id=3;").expect("legal reparenting");
    let objects = schema::protocol_objects::table
        .select(rows::ProtocolObjectsRow::as_select())
        .load::<rows::ProtocolObjectsRow>(&mut conn)
        .expect("typed objects");
    assert_eq!(objects.len(), 4);
}

#[test]
fn selfreg_precedent_ownership_is_unique_per_chain_generation() {
    let mut conn = protocol_fixture();
    let insert = "INSERT INTO rule_sets(id,key,kind,source,name,sibling_order,current_version,chain_id,chain_generation,created_utc_ms) VALUES(10,'user.precedent',4,2,'precedent',0,1,1,0,0)";
    conn.batch_execute(insert).expect("first chain generation");
    conn.batch_execute(
        &insert
            .replace("10,'user.precedent'", "11,'user.next'")
            .replace("1,0,0)", "1,1,0)"),
    )
    .expect("next generation");
    for statement in [
        "UPDATE rule_sets SET chain_generation=NULL WHERE id=10",
        "UPDATE rule_sets SET chain_generation=-1 WHERE id=10",
        "UPDATE rule_sets SET chain_generation=0.5 WHERE id=10",
        "UPDATE rule_sets SET chain_id=NULL WHERE id=10",
        "UPDATE rule_sets SET chain_id=999 WHERE id=10",
        "UPDATE rule_sets SET chain_id=3 WHERE id=10",
        "UPDATE rule_sets SET chain_generation=1 WHERE id=10",
        "UPDATE rule_sets SET kind=5 WHERE id=10",
        "UPDATE protocol_objects SET kind=3 WHERE id=1",
        "UPDATE protocol_objects SET id=99 WHERE id=1",
        "DELETE FROM protocol_objects WHERE id=1",
    ] {
        assert!(
            conn.batch_execute(statement).is_err(),
            "must reject {statement}"
        );
    }
    conn.batch_execute("UPDATE rule_sets SET chain_id=2 WHERE id=10; UPDATE rule_sets SET deleted_utc_ms=1 WHERE id=10;").expect("reservation chain owner and deletion");
    assert!(
        conn.batch_execute(
            &insert
                .replace("10,'user.precedent'", "12,'user.duplicate'")
                .replace("1,0,0)", "2,0,0)")
        )
        .is_err(),
        "deleted generations remain unique"
    );
    conn.batch_execute(
        "UPDATE rule_sets SET kind=5,chain_id=NULL,chain_generation=NULL WHERE id=10;",
    )
    .expect("policy check has no chain generation");
    let owner = schema::rule_sets::table
        .filter(schema::rule_sets::id.eq(11))
        .select(rows::RuleSetChainRow::as_select())
        .first::<rows::RuleSetChainRow>(&mut conn)
        .expect("owner projection");
    assert_eq!((owner.chain_id, owner.chain_generation), (Some(1), Some(1)));
}

#[test]
fn selfreg_policy_day_indexes_reject_duplicates_and_invalid_dates() {
    use enums::ProtocolEventKind::{
        PolicyGroupCreated, PolicyGroupMemberFailed, PolicyGroupMemberRelit, PolicyLit,
        PolicySettled,
    };
    let mut conn = protocol_fixture();
    let first = protocol_event(1, 3, PolicyLit, Some("2026-11-28"));
    diesel::insert_into(schema::protocol_events::table)
        .values(first)
        .execute(&mut conn)
        .expect("first light");
    for event in [
        protocol_event(2, 4, PolicyLit, Some("2026-11-28")),
        protocol_event(2, 4, PolicyLit, None),
        protocol_event(2, 4, PolicyGroupCreated, Some("2026-11-28")),
        protocol_event(2, 4, PolicyGroupMemberRelit, Some("2026-11-28")),
        protocol_event(2, 4, PolicyGroupCreated, None),
        protocol_event(2, 4, PolicyGroupMemberFailed, None),
        protocol_event(2, 4, PolicySettled, None),
        protocol_event(2, 4, PolicyLit, Some("2026-02-30")),
        protocol_event(2, 4, PolicyLit, Some("2026-13-01")),
        protocol_event(2, 4, PolicyLit, Some("2026-1-01")),
        protocol_event(2, 4, PolicyLit, Some("2026-11-28extra")),
    ] {
        assert!(
            diesel::insert_into(schema::protocol_events::table)
                .values(event.clone())
                .execute(&mut conn)
                .is_err(),
            "must reject {event:?}"
        );
    }
    for event in [
        protocol_event(2, 4, PolicyLit, Some("2026-11-29")),
        protocol_event(3, 3, PolicySettled, Some("2026-11-28")),
        protocol_event(4, 4, PolicySettled, Some("2026-11-28")),
    ] {
        diesel::insert_into(schema::protocol_events::table)
            .values(event)
            .execute(&mut conn)
            .expect("different day or policy");
    }
    assert!(
        diesel::insert_into(schema::protocol_events::table)
            .values(protocol_event(5, 3, PolicySettled, Some("2026-11-28")))
            .execute(&mut conn)
            .is_err(),
        "single settlement per policy per day"
    );
    assert!(
        diesel::insert_into(schema::protocol_events::table)
            .values(protocol_event(
                5,
                3,
                PolicyGroupMemberFailed,
                Some("2026-11-28")
            ))
            .execute(&mut conn)
            .is_err(),
        "member failure shares the final settlement index"
    );
    let events = schema::protocol_events::table
        .order(schema::protocol_events::id)
        .select(rows::ProtocolEventsRow::as_select())
        .load::<rows::ProtocolEventsRow>(&mut conn)
        .expect("ordered events");
    assert!(
        events
            .windows(2)
            .all(|pair| pair[0].at_utc_ms > pair[1].at_utc_ms),
        "UTC rollback does not affect sequence"
    );
    conn.batch_execute("DELETE FROM protocol_events WHERE id=4;")
        .expect("delete latest event");
    let mut event = protocol_event(5, 4, PolicySettled, Some("2026-11-28"));
    event.id = None;
    let id = diesel::insert_into(schema::protocol_events::table)
        .values(event)
        .returning(schema::protocol_events::id)
        .get_result::<Option<i64>>(&mut conn)
        .expect("next event id");
    assert_eq!(id, Some(5), "deleted event ids are never reused");
}

#[test]
fn selfreg_external_ciphertext_and_foreign_keys_preserve_history() {
    let mut conn = protocol_fixture();
    let source = rows::ExternalSourcesRow {
        id: Some(1),
        uuid: protocol_uuid(200),
        name: "detector".to_owned(),
        secret_protected: Some(vec![1, 2, 3, 4]),
        key_generation: 1,
        scopes: "{\"version\":1}".to_owned(),
        rate_limit: "{\"version\":1}".to_owned(),
        enabled: 1,
        created_utc_ms: 0,
        rotated_utc_ms: None,
        last_seen_utc_ms: None,
        deleted_utc_ms: None,
    };
    diesel::insert_into(schema::external_sources::table)
        .values(&source)
        .execute(&mut conn)
        .expect("protected key blob");
    for statement in [
        "UPDATE external_sources SET secret_protected='plaintext' WHERE id=1",
        "UPDATE external_sources SET secret_protected=X'' WHERE id=1",
        "UPDATE external_sources SET secret_protected=NULL WHERE id=1",
        "UPDATE external_sources SET enabled=2 WHERE id=1",
        "UPDATE external_sources SET key_generation=0 WHERE id=1",
        "UPDATE external_sources SET key_generation=1.5 WHERE id=1",
        "UPDATE external_sources SET scopes='{}' WHERE id=1",
        "UPDATE external_sources SET rate_limit='invalid' WHERE id=1",
        "UPDATE external_sources SET deleted_utc_ms=1,enabled=0 WHERE id=1",
    ] {
        assert!(
            conn.batch_execute(statement).is_err(),
            "must reject {statement}"
        );
    }
    conn.batch_execute("UPDATE protocol_requests SET external_source_id=1;")
        .expect("request origin");
    let mut first = protocol_event(1, 1, enums::ProtocolEventKind::ViolationSuspected, None);
    first.source = enums::ProtocolEventSource::External;
    first.external_source_id = Some(1);
    diesel::insert_into(schema::protocol_events::table)
        .values(first)
        .execute(&mut conn)
        .expect("external evidence");
    let mut second = protocol_event(2, 1, enums::ProtocolEventKind::JudgedAllow, None);
    second.ref_event_id = Some(1);
    diesel::insert_into(schema::protocol_events::table)
        .values(second)
        .execute(&mut conn)
        .expect("user judgment");
    for statement in [
        "DELETE FROM protocol_requests",
        "DELETE FROM protocol_objects WHERE id=1",
        "UPDATE protocol_events SET object_id=999 WHERE id=1",
        "UPDATE protocol_events SET request_uuid='missing' WHERE id=1",
        "UPDATE protocol_events SET ref_event_id=999 WHERE id=2",
        "UPDATE protocol_events SET external_source_id=999 WHERE id=1",
        "UPDATE protocol_events SET source=1 WHERE id=1",
        "UPDATE protocol_events SET source=6 WHERE id=2",
        "UPDATE protocol_events SET payload='{}' WHERE id=1",
        "UPDATE protocol_events SET payload='invalid' WHERE id=1",
        "UPDATE protocol_events SET kind=0 WHERE id=1",
        "UPDATE protocol_events SET source=7 WHERE id=2",
    ] {
        assert!(
            conn.batch_execute(statement).is_err(),
            "must reject {statement}"
        );
    }
    conn.batch_execute("UPDATE external_sources SET secret_protected=X'05060708',key_generation=2,rotated_utc_ms=1 WHERE id=1;").expect("rotation fields");
    let protected = schema::external_sources::table
        .select(rows::ExternalSourcesRow::as_select())
        .first::<rows::ExternalSourcesRow>(&mut conn)
        .expect("typed protected source");
    assert_eq!(protected.secret_protected, Some(vec![5, 6, 7, 8]));
    conn.batch_execute(
        "UPDATE external_sources SET secret_protected=NULL,enabled=0,deleted_utc_ms=2 WHERE id=1;",
    )
    .expect("clear deleted credential");
    assert!(
        conn.batch_execute("UPDATE external_sources SET enabled=1 WHERE id=1")
            .is_err(),
        "deleted source cannot be enabled"
    );
    conn.batch_execute("DELETE FROM external_sources;")
        .expect("source deletion");
    let event = schema::protocol_events::table
        .filter(schema::protocol_events::id.eq(1))
        .select(rows::ProtocolEventsRow::as_select())
        .first::<rows::ProtocolEventsRow>(&mut conn)
        .expect("retained evidence");
    assert_eq!(event.source, enums::ProtocolEventSource::External);
    assert_eq!(event.external_source_id, None);
    let request = schema::protocol_requests::table
        .select(rows::ProtocolRequestsRow::as_select())
        .first::<rows::ProtocolRequestsRow>(&mut conn)
        .expect("retained receipt");
    assert_eq!(request.external_source_id, None);
    conn.batch_execute("DELETE FROM protocol_events WHERE id=1;")
        .expect("event deletion");
    let reference = schema::protocol_events::table
        .select(schema::protocol_events::ref_event_id)
        .first::<Option<i64>>(&mut conn)
        .expect("remaining judgment");
    assert_eq!(reference, None);
}

#[test]
fn selfreg_requests_checks_and_failed_transaction_do_not_leave_partial_writes() {
    let mut conn = protocol_fixture();
    for statement in [
        "UPDATE protocol_requests SET uuid='bad'",
        "UPDATE protocol_requests SET request_hash='bad'",
        "UPDATE protocol_requests SET receipt='{}'",
        "UPDATE protocol_requests SET receipt='null'",
        "UPDATE protocol_requests SET receipt='invalid'",
        "INSERT INTO protocol_requests SELECT * FROM protocol_requests",
    ] {
        assert!(
            conn.batch_execute(statement).is_err(),
            "must reject {statement}"
        );
    }
    let events = schema::protocol_events::table;
    diesel::insert_into(events)
        .values(protocol_event(
            1,
            3,
            enums::ProtocolEventKind::PolicyLit,
            Some("2026-11-28"),
        ))
        .execute(&mut conn)
        .expect("initial event");
    let before = events
        .count()
        .get_result::<i64>(&mut conn)
        .expect("event count");
    let result = conn.transaction::<_, diesel::result::Error, _>(|conn| {
        let request = rows::ProtocolRequestsRow {
            uuid: protocol_uuid(101),
            request_hash: "b".repeat(64),
            receipt: "{\"version\":1}".to_owned(),
            created_utc_ms: 0,
            external_source_id: None,
        };
        diesel::insert_into(schema::protocol_requests::table)
            .values(request)
            .execute(conn)?;
        let mut event = protocol_event(
            2,
            4,
            enums::ProtocolEventKind::PolicyLit,
            Some("2026-11-28"),
        );
        event.request_uuid = protocol_uuid(101);
        diesel::insert_into(events).values(event).execute(conn)
    });
    assert!(
        result.is_err(),
        "duplicate logical-day light rolls back entire request"
    );
    assert_eq!(
        schema::protocol_requests::table
            .count()
            .get_result::<i64>(&mut conn)
            .expect("receipt count"),
        1
    );
    assert_eq!(
        events
            .count()
            .get_result::<i64>(&mut conn)
            .expect("event count"),
        before
    );
    assert!(
        ConnectionSql::new(&mut conn)
            .is_healthy()
            .expect("foreign keys and integrity")
    );
}

#[test]
fn selfreg_unknown_enum_codes_fail_through_sql_decoding() {
    #[derive(Debug, QueryableByName)]
    struct ObjectKind {
        #[diesel(sql_type=Integer)]
        value: enums::ProtocolObjectKind,
    }
    #[derive(Debug, QueryableByName)]
    struct EventKind {
        #[diesel(sql_type=Integer)]
        #[diesel(deserialize_as = enums::SqlCode<enums::ProtocolEventKind>)]
        value: enums::ProtocolEventKind,
    }
    #[derive(Debug, QueryableByName)]
    struct EventSource {
        #[diesel(sql_type=Integer)]
        value: enums::ProtocolEventSource,
    }
    let mut conn = empty();
    for code in [-1, 0, 999] {
        let query = || diesel::sql_query("SELECT ? AS value").bind::<Integer, _>(code);
        assert!(matches!(
            query().get_result::<ObjectKind>(&mut conn),
            Err(diesel::result::Error::DeserializationError(_))
        ));
        let error = query()
            .get_result::<EventKind>(&mut conn)
            .expect_err("unknown event kind");
        let diesel::result::Error::DeserializationError(source) = error else {
            panic!("expected event kind deserialization error: {error}");
        };
        let cause = source
            .downcast_ref::<enums::DecodeEnumError>()
            .expect("typed event kind error");
        assert_eq!(cause.enum_name, enums::StoredEnumName::ProtocolEventsKind);
        assert_eq!(cause.code, code);
        assert_eq!(
            cause.to_string(),
            format!("unknown protocol_events.kind code {code}")
        );
        assert!(matches!(
            query().get_result::<EventSource>(&mut conn),
            Err(diesel::result::Error::DeserializationError(_))
        ));
    }
    let object = diesel::sql_query("SELECT 1 AS value")
        .get_result::<ObjectKind>(&mut conn)
        .expect("known object kind");
    let event = diesel::sql_query("SELECT 20 AS value")
        .get_result::<EventKind>(&mut conn)
        .expect("known light kind");
    let source = diesel::sql_query("SELECT 6 AS value")
        .get_result::<EventSource>(&mut conn)
        .expect("known external source");
    assert_eq!(object.value, enums::ProtocolObjectKind::Chain);
    assert_eq!(event.value, enums::ProtocolEventKind::PolicyLit);
    assert_eq!(source.value, enums::ProtocolEventSource::External);
}

#[test]
fn leaf_sql_codes_match_original_schema_codes() {
    use super::enums::{IntegerCode, SqlCode, SqlOptionalCode};
    macro_rules! check {
        ($name:ident { $($variant:ident = $code:literal),+ $(,)? }) => {{
            use super::enums::$name;
            use strum::VariantArray;
            #[derive(Debug, diesel::QueryableByName)]
            struct Required {
                #[diesel(sql_type = diesel::sql_types::Integer)]
                value: SqlCode<$name>,
            }
            #[derive(Debug, diesel::QueryableByName)]
            struct Optional {
                #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Integer>)]
                value: SqlOptionalCode<$name>,
            }
            let mut conn = empty();
            let cases = [$(($name::$variant, $code)),+];
            assert_eq!(cases.len(), $name::VARIANTS.len());
            for (value, old_code) in cases {
                assert_eq!(value.code(), old_code, "{value:?}");
                assert_eq!(
                    serde_json::to_value(value).expect("serialize leaf label"),
                    serde_json::Value::String(value.label().to_owned()),
                );
                let encoded: i32 = diesel::select(
                    diesel::expression::AsExpression::<Integer>::as_expression(SqlCode(value)),
                )
                .get_result(&mut conn)
                .expect("encode leaf code");
                assert_eq!(encoded, old_code);
                let decoded = diesel::sql_query("SELECT ? AS value")
                    .bind::<Integer, _>(old_code)
                    .get_result::<Required>(&mut conn)
                    .expect("decode leaf code");
                assert_eq!(decoded.value.0, value);
                let optional = diesel::sql_query("SELECT ? AS value")
                    .bind::<diesel::sql_types::Nullable<Integer>, _>(SqlOptionalCode(Some(value)))
                    .get_result::<Optional>(&mut conn)
                    .expect("optional leaf code");
                assert_eq!(optional.value.0, Some(value));
            }
            let absent = diesel::sql_query("SELECT ? AS value")
                .bind::<diesel::sql_types::Nullable<Integer>, _>(SqlOptionalCode::<$name>(None))
                .get_result::<Optional>(&mut conn)
                .expect("nullable leaf code");
            assert_eq!(absent.value.0, None);
        }};
    }
    check!(RunEndReason { Shutdown = 1, UserExit = 2, CrashRecovered = 3, Update = 4 });
    check!(ClockEndReason { TimeChange = 1, Resume = 2, Drift = 3, RunEnd = 4, CrashRecovered = 5 });
    check!(NoForegroundReason { Empty = 1, UnknownDesktop = 2 });
    check!(TitleStatus { Ok = 1, Empty = 2, Unreadable = 3, Truncated = 4, Redacted = 5, Purged = 6 });
    check!(CaptureLevel { Full = 1, TitleHidden = 2, Excluded = 3 });
    check!(IntervalEndReason { Switch = 1, Title = 2, NoForeground = 3, Locked = 4, Suspended = 5, Paused = 6, Disconnected = 7, Shutdown = 8, CrashRecovered = 9, ClockJump = 10, MidnightSplit = 11, PolicyChanged = 12, CaptureGap = 13 });
    check!(AvailabilityReason { Idle = 1, Locked = 2, Disconnected = 3, Suspended = 4, Paused = 5 });
    check!(AvailabilityEndReason { Resumed = 1, Shutdown = 2, CrashRecovered = 3, ClockJump = 4, MidnightSplit = 5, PolicyChanged = 6 });
    check!(IdleException { KeepTiming = 1, AppExempt = 2, Audible = 3 });
    check!(CategoryTendency { Focus = 1, Neutral = 2, Distraction = 3 });
    check!(AnnotationKind { CategoryOverride = 1, OfflineActivity = 2, ActiveOverride = 3, DismissedAway = 4, Note = 5 });
    check!(AnnotationLabelPreset { Rest = 1 });
    check!(GapReason { EventOverload = 1, WriteQueueOverload = 2, DatabaseError = 3 });
    check!(TimedPolicyKind { Pause = 1, Privacy = 2, KeepTiming = 3, AppExemption = 4, Audible = 5 });
    check!(PrivacyMode { Normal = 1, Private = 2, NoTitles = 3 });
    check!(RuleSetKind { Classification = 1, Extraction = 2, Privacy = 3, Precedent = 4, PolicyCheck = 5 });
    check!(RuleSetSource { Builtin = 1, User = 2 });
    check!(ProtocolEventKind {
        ChainCreated = 1,
        ChainUpdated = 2,
        ChainArchived = 3,
        ReservationCreated = 4,
        ReservationUpdated = 5,
        ReservationArchived = 6,
        SessionStarted = 7,
        SessionCompleted = 8,
        SessionAbandoned = 9,
        ReservationMade = 10,
        ReservationAdvanced = 11,
        ReservationFulfilled = 12,
        ReservationExpired = 13,
        ViolationSuspected = 14,
        JudgedFail = 15,
        JudgedAllow = 16,
        ChainReset = 17,
        PolicyCreated = 18,
        PolicyUpdated = 19,
        PolicyLit = 20,
        PoliciesExtinguished = 21,
        EvidenceRecorded = 22,
        SettlementDeferred = 23,
        PolicySettled = 24,
        HistoryRedacted = 25,
        PolicyStrengthened = 26,
        PolicyFrozen = 27,
        PolicyUnfrozen = 28,
        PolicyStrengthReset = 29,
        PolicyGroupCreated = 30,
        PolicyGroupMemberFailed = 31,
        PolicyGroupMemberRelit = 32,
    });
}

#[test]
fn write_wait_limit_returns_previous_limit_and_bounds_sqlite_timeout() {
    #[derive(diesel::QueryableByName)]
    struct BusyTimeout {
        #[diesel(sql_type = Integer)]
        timeout: i32,
    }
    let directory = tempfile::tempdir().expect("temporary data directory");
    let mut store = Store::open(&DataDirectory::new(directory.path())).expect("open store");
    let limit = std::time::Duration::from_millis(123);
    assert_eq!(store.limit_write_wait(limit), std::time::Duration::MAX);
    let timeout = diesel::sql_query("PRAGMA busy_timeout")
        .get_result::<BusyTimeout>(&mut store.writer)
        .expect("read limited timeout");
    assert_eq!(timeout.timeout, 123);
    assert_eq!(store.limit_write_wait(std::time::Duration::MAX), limit);
    let timeout = diesel::sql_query("PRAGMA busy_timeout")
        .get_result::<BusyTimeout>(&mut store.writer)
        .expect("read normal timeout");
    assert_eq!(timeout.timeout, 2000);
}
