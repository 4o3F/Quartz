use super::*;
use crate::store::enums::ProtocolEventKind;
use diesel::{RunQueryDsl, SqliteConnection};
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::{
    ctdp,
    signal::{RequestId, UtcMillis},
};
use snafu::Snafu;

#[test]
fn payload_version_is_checked_before_decoding_event_shape() {
    assert!(matches!(
        decode::<Event>(r#"{"version":2}"#),
        Err(Error::UnsupportedVersion { version: 2 })
    ));
    assert!(matches!(
        decode::<Event>(r#"{"version":1,"data":null}"#),
        Err(Error::Json { .. })
    ));
    assert!(matches!(decode::<Event>(r#"{}"#), Err(Error::Json { .. })));
}

#[test]
fn versioned_receipt_round_trips() {
    let value = vec![1_i64, 2, 3];
    assert_eq!(
        decode::<Vec<i64>>(&encode(&value).expect("encode")).expect("decode"),
        value
    );
}

#[derive(Debug, Snafu)]
enum TransactionTestError {
    #[snafu(display("storage failed"))]
    Storage { source: Error },
    #[snafu(display("operation rejected"))]
    Rejected,
}

impl From<Error> for TransactionTestError {
    fn from(source: Error) -> Self {
        Self::Storage { source }
    }
}

#[test]
fn selfreg_handle_commits_receipts_and_rolls_back_operation_errors() {
    use crate::{data_directory::DataDirectory, store::Store};
    let directory = tempfile::tempdir().expect("isolated database");
    let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
    let committed: RequestId = "10000000-0000-4000-8000-000000000001"
        .parse()
        .expect("request");
    let rejected: RequestId = "10000000-0000-4000-8000-000000000002"
        .parse()
        .expect("request");
    let mut database = store.selfreg();
    database
        .immediate::<_, TransactionTestError>(|tx| {
            tx.insert_request(
                &committed,
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                UtcMillis::new(1),
                None,
            )?;
            tx.save_receipt(&committed, &vec![1_i64, 2])?;
            Ok(())
        })
        .expect("commit");
    let receipt = database
        .request(&committed)
        .expect("read")
        .expect("committed request");
    assert_eq!(
        decode::<Vec<i64>>(&receipt.receipt).expect("receipt"),
        vec![1, 2]
    );
    let result = database.immediate::<(), TransactionTestError>(|tx| {
        tx.insert_request(
            &rejected,
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            UtcMillis::new(2),
            None,
        )?;
        Err(TransactionTestError::Rejected)
    });
    assert!(matches!(result, Err(TransactionTestError::Rejected)));
    assert!(
        database
            .request(&rejected)
            .expect("read after rollback")
            .is_none()
    );
}

#[test]
fn selfreg_handle_maps_begin_failures_without_sql_error_bounds_on_the_caller() {
    use crate::{data_directory::DataDirectory, store::Store};
    let directory = tempfile::tempdir().expect("isolated database");
    let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
    store
        .selfreg()
        .transaction::<_, TransactionTestError>(|tx| {
            let mut nested = SelfregDb {
                access: SelfregTx {
                    connection: tx.connection,
                },
                pending_effects: &mut Default::default(),
            };
            let result = nested.immediate::<(), TransactionTestError>(|_| {
                panic!("nested IMMEDIATE transaction must reject before executing")
            });
            assert!(matches!(
                result,
                Err(TransactionTestError::Storage {
                    source: Error::Database {
                        source: diesel::result::Error::AlreadyInTransaction
                    }
                })
            ));
            Ok(())
        })
        .expect("outer transaction");
}

#[test]
fn selfreg_handle_maps_commit_failures_and_rolls_back_the_request() {
    use crate::{data_directory::DataDirectory, store::Store};
    use diesel::connection::SimpleConnection as _;
    let directory = tempfile::tempdir().expect("isolated database");
    let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
    let request: RequestId = "10000000-0000-4000-8000-000000000003"
        .parse()
        .expect("request");
    let mut database = store.selfreg();
    let result = database.immediate::<_, TransactionTestError>(|tx| {
        tx.connection
            .batch_execute("PRAGMA defer_foreign_keys=ON;")
            .map_err(Error::from)?;
        tx.insert_request(
            &request,
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            UtcMillis::new(3),
            Some(i64::MAX),
        )?;
        Ok(())
    });
    assert!(matches!(
        result,
        Err(TransactionTestError::Storage {
            source: Error::Database { .. }
        })
    ));
    assert!(
        database
            .request(&request)
            .expect("read after failed commit")
            .is_none()
    );
}

#[test]
fn policy_group_migration_preserves_event_foreign_keys_and_the_autoincrement_high_water_mark() {
    use diesel::{Connection, connection::SimpleConnection};
    let mut conn = SqliteConnection::establish(":memory:").expect("legacy database");
    conn.batch_execute("PRAGMA foreign_keys=ON;")
        .expect("foreign keys");
    for sql in [
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/migrations/20261116000000_schema_v1/up.sql"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/migrations/20261123000000_annotation_label_preset/up.sql"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/migrations/20261128000000_selfreg/up.sql"
        )),
    ] {
        conn.batch_execute(sql).expect("released migration");
    }
    conn.batch_execute("INSERT INTO protocol_objects(id,uuid,kind,name,config,created_utc_ms) VALUES(1,'00000000-0000-4000-8000-000000000001',1,'Chain','{\"version\":1}',0);
        INSERT INTO protocol_requests(uuid,request_hash,receipt,created_utc_ms) VALUES('10000000-0000-4000-8000-000000000001','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','{\"version\":1}',0);
        INSERT INTO protocol_events(id,uuid,request_uuid,object_id,kind,at_utc_ms,created_utc_ms,source,payload) VALUES(1,'20000000-0000-4000-8000-000000000001','10000000-0000-4000-8000-000000000001',1,14,0,0,1,'{\"version\":1}');
        INSERT INTO protocol_events(id,uuid,request_uuid,object_id,kind,at_utc_ms,created_utc_ms,source,ref_event_id,payload) VALUES(2,'20000000-0000-4000-8000-000000000002','10000000-0000-4000-8000-000000000001',1,16,1,1,1,1,'{\"version\":1}');
        INSERT INTO protocol_events(id,uuid,request_uuid,object_id,kind,at_utc_ms,created_utc_ms,source,payload) VALUES(9,'20000000-0000-4000-8000-000000000009','10000000-0000-4000-8000-000000000001',1,14,2,2,1,'{\"version\":1}'); DELETE FROM protocol_events WHERE id=9;").expect("legacy events");
    conn.batch_execute(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/migrations/20261129000000_selfreg_redaction/up.sql"
    )))
    .expect("redaction migration");
    conn.batch_execute(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/migrations/20261130000000_policy_protection/up.sql"
    )))
    .expect("protection migration");
    conn.batch_execute(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/migrations/20261130010000_policy_groups/up.sql"
    )))
    .expect("group migration");
    let refs = diesel::sql_query(
        "SELECT count(*) AS count FROM protocol_events WHERE id=2 AND ref_event_id=1",
    )
    .get_result::<Count>(&mut conn)
    .expect("reference");
    assert_eq!(refs.count, 1);
    conn.batch_execute("INSERT INTO protocol_events(uuid,request_uuid,object_id,kind,at_utc_ms,created_utc_ms,source,payload) VALUES('20000000-0000-4000-8000-000000000010','10000000-0000-4000-8000-000000000001',1,25,3,3,1,'{\"version\":1}');").expect("history redaction kind");
    let max = diesel::sql_query("SELECT max(id) AS count FROM protocol_events")
        .get_result::<Count>(&mut conn)
        .expect("high water mark");
    assert!(max.count > 9);
    conn.batch_execute("DELETE FROM protocol_events WHERE id=1;")
        .expect("delete old suspect");
    let refs = diesel::sql_query(
        "SELECT count(*) AS count FROM protocol_events WHERE id=2 AND ref_event_id IS NULL",
    )
    .get_result::<Count>(&mut conn)
    .expect("null reference");
    assert_eq!(refs.count, 1);
}

#[derive(diesel::QueryableByName)]
struct Count {
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    count: i64,
}

#[test]
fn selfreg_stored_evidence_round_trips_max_id_and_rejects_overflow_as_invalid_record() {
    use quartz_domain::selfreg::signal::{Evidence, FactId};
    let metadata: common::EventMetadata = serde_json::from_value(serde_json::json!({
        "object": "00000000-0000-4000-8000-000000000001",
        "context": {"at": 1, "logical_day": {"date": "2026-12-03", "start": 0, "end": 86_400_000}},
        "request_uuid": "00000000-0000-4000-8000-000000000002",
        "source": {"kind": "monitor"}, "signal_at": null, "configuration_version": 1
    }))
    .expect("event metadata");
    let maximum = FactId::new(i64::MAX);
    for evidence in [
        Evidence::FactRange {
            first: maximum,
            last: maximum,
        },
        Evidence::AvailabilityRange {
            first: maximum,
            last: maximum,
        },
    ] {
        let event = Event::Ctdp(ctdp::Event::ViolationSuspected {
            metadata: metadata.clone(),
            evidence,
            explanation: None,
        });
        let encoded = encode(&event).expect("encode stored event");
        let decoded: Event = decode(&encoded).expect("max SQLite ID in stored event");
        assert_eq!(decoded, event);
        assert_eq!(encode(&decoded).expect("reencode stored event"), encoded);
        for field in ["first", "last"] {
            for invalid in [
                serde_json::json!(9_223_372_036_854_775_808_u64),
                serde_json::json!(u64::MAX),
            ] {
                let mut value: serde_json::Value =
                    serde_json::from_str(&encoded).expect("stored JSON");
                value["data"]["event"]["evidence"][field] = invalid;
                assert!(matches!(
                    decode::<Event>(&value.to_string()),
                    Err(Error::InvalidRecord)
                ));
            }
            for malformed in [serde_json::json!(-1), serde_json::json!("malformed")] {
                let mut value: serde_json::Value =
                    serde_json::from_str(&encoded).expect("stored JSON");
                value["data"]["event"]["evidence"][field] = malformed;
                assert!(matches!(
                    decode::<Event>(&value.to_string()),
                    Err(Error::Json { .. })
                ));
            }
        }
    }
}

#[test]
fn selfreg_event_kind_covers_every_stored_domain_variant() {
    use quartz_schema::selfreg::{SelfregEventPayload, SelfregHistoryResponse};
    use std::collections::HashSet;
    use strum::VariantArray;

    let history: SelfregHistoryResponse = serde_json::from_str(include_str!(
        "../../../../quartz-protocol/tests/fixtures/selfreg-history.json"
    ))
    .expect("history fixture");
    let mut covered = HashSet::new();
    for record in history.events {
        // Payload data is a serde_json::Value whose key order follows the
        // `preserve_order` feature (toggled by workspace feature unification).
        let before = serde_json::to_value(&record.payload).expect("fixture payload value");
        let event: Event =
            serde_json::from_value(record.payload.data).expect("stored domain event");
        let payload: SelfregEventPayload =
            serde_json::from_str(&encode(&event).expect("serialize stored event"))
                .expect("protocol payload");
        assert_eq!(payload.kind(), Some(event.kind()), "{}", record.kind);
        assert_eq!(
            serde_json::to_value(&payload).expect("encoded payload value"),
            before,
            "{}",
            record.kind
        );
        assert_eq!(<&str>::from(event.kind()), record.kind);
        covered.insert(<&str>::from(event.kind()));
    }
    assert_eq!(
        covered,
        ProtocolEventKind::VARIANTS
            .iter()
            .map(|kind| <&str>::from(*kind))
            .collect(),
        "fixture must exercise every stored event kind"
    );
}

#[test]
fn enablement_publishes_only_changed_committed_versions_and_preserves_setting_bytes() {
    use crate::{
        data_directory::DataDirectory,
        store::{Store, schema::settings},
    };
    use diesel::{ExpressionMethods, QueryDsl};
    let directory = tempfile::tempdir().expect("database");
    let data = DataDirectory::new(directory.path());
    let mut store = Store::open(&data).expect("store");
    let before = store.selfreg_metadata_version().expect("metadata version");
    store.take_committed_versions();
    for (mode, encoded, changed) in [
        (Enablement::Enabled, "true", false),
        (Enablement::Disabled, "false", true),
        (Enablement::Disabled, "false", false),
    ] {
        store.set_selfreg_enabled(mode).expect("set enablement");
        let bytes = settings::table
            .filter(settings::key.eq("selfreg.enabled"))
            .select(settings::value)
            .first::<String>(&mut store.writer)
            .expect("stored boolean");
        assert_eq!(bytes.as_bytes(), encoded.as_bytes());
        let versions = store.take_committed_versions();
        assert_eq!(versions.metadata_version, changed.then_some(before + 1));
        assert!(versions.facts.is_empty());
    }
    assert_eq!(
        store.selfreg_metadata_version().expect("version"),
        before + 1
    );
    drop(store);
    let mut reopened = Store::open(&data).expect("reopen");
    assert!(!reopened.selfreg_enabled().expect("persisted enablement"));
    assert_eq!(
        reopened
            .selfreg_metadata_version()
            .expect("persisted version"),
        before + 1
    );
}

#[test]
fn enablement_rolls_back_with_failed_versioning_and_keeps_prior_committed_effects() {
    use crate::{
        data_directory::DataDirectory,
        store::{Store, settings::Settings},
    };
    let directory = tempfile::tempdir().expect("database");
    let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
    store
        .set_selfreg_enabled(Enablement::Disabled)
        .expect("disable");
    let committed = store.selfreg_metadata_version().expect("committed version");
    Settings::new(&mut store.writer)
        .put_metadata_version(i64::MAX)
        .expect("exhaust version");
    assert!(store.set_selfreg_enabled(Enablement::Enabled).is_err());
    assert!(!store.selfreg_enabled().expect("rolled back enablement"));
    assert_eq!(
        store.selfreg_metadata_version().expect("unchanged version"),
        i64::MAX
    );
    assert_eq!(
        store.take_committed_versions().metadata_version,
        Some(committed)
    );
    assert!(store.take_committed_versions().metadata_version.is_none());
}

#[test]
fn enablement_overwrites_corrupt_values_and_publishes_the_repair() {
    use crate::{
        data_directory::DataDirectory,
        store::{Store, schema::settings},
    };
    use diesel::{ExpressionMethods, QueryDsl};
    let directory = tempfile::tempdir().expect("database");
    let mut store = Store::open(&DataDirectory::new(directory.path())).expect("store");
    store
        .set_selfreg_enabled(Enablement::Disabled)
        .expect("disable");
    let before = store.selfreg_metadata_version().expect("version");
    store.take_committed_versions();
    diesel::update(settings::table.filter(settings::key.eq("selfreg.enabled")))
        .set(settings::value.eq("invalid JSON"))
        .execute(&mut store.writer)
        .expect("corrupt setting");
    store
        .set_selfreg_enabled(Enablement::Enabled)
        .expect("replace corrupt setting");
    assert!(store.selfreg_enabled().expect("repaired setting"));
    assert_eq!(
        store.take_committed_versions().metadata_version,
        Some(before + 1)
    );
}
