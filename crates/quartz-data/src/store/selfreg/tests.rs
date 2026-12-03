use super::*;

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
    use quartz_protocol::selfreg::{
        SelfregEventKind as K, SelfregEventPayload, SelfregHistoryResponse,
    };
    use std::collections::HashSet;
    use strum::VariantArray;

    // Exhaustive matches make new domain variants require a protocol coverage update.
    fn expected(event: &Event) -> K {
        match event {
            Event::Ctdp(event) => match event {
                ctdp::Event::ChainCreated { .. } => K::ChainCreated,
                ctdp::Event::ChainUpdated { .. } => K::ChainUpdated,
                ctdp::Event::ChainArchived { .. } => K::ChainArchived,
                ctdp::Event::ReservationCreated { .. } => K::ReservationCreated,
                ctdp::Event::ReservationUpdated { .. } => K::ReservationUpdated,
                ctdp::Event::ReservationArchived { .. } => K::ReservationArchived,
                ctdp::Event::SessionStarted { .. } => K::SessionStarted,
                ctdp::Event::SessionCompleted { .. } => K::SessionCompleted,
                ctdp::Event::SessionAbandoned { .. } => K::SessionAbandoned,
                ctdp::Event::ReservationMade { .. } => K::ReservationMade,
                ctdp::Event::ReservationAdvanced { .. } => K::ReservationAdvanced,
                ctdp::Event::ReservationFulfilled { .. } => K::ReservationFulfilled,
                ctdp::Event::ReservationExpired { .. } => K::ReservationExpired,
                ctdp::Event::ViolationSuspected { .. } => K::ViolationSuspected,
                ctdp::Event::JudgedFail { .. } => K::JudgedFail,
                ctdp::Event::JudgedAllow { .. } => K::JudgedAllow,
                ctdp::Event::ChainReset { .. } => K::ChainReset,
            },
            Event::Rsip(event) => match event {
                rsip::Event::PolicyGroupCreated { .. } => K::PolicyGroupCreated,
                rsip::Event::PolicyGroupMemberFailed { .. } => K::PolicyGroupMemberFailed,
                rsip::Event::PolicyGroupMemberRelit { .. } => K::PolicyGroupMemberRelit,
                rsip::Event::PolicyStrengthened { .. } => K::PolicyStrengthened,
                rsip::Event::PolicyFrozen { .. } => K::PolicyFrozen,
                rsip::Event::PolicyUnfrozen { .. } => K::PolicyUnfrozen,
                rsip::Event::PolicyStrengthReset { .. } => K::PolicyStrengthReset,
                rsip::Event::PolicyCreated { .. } => K::PolicyCreated,
                rsip::Event::PolicyUpdated { .. } => K::PolicyUpdated,
                rsip::Event::PolicyLit { .. } => K::PolicyLit,
                rsip::Event::PoliciesExtinguished { .. } => K::PoliciesExtinguished,
                rsip::Event::EvidenceRecorded { .. } => K::EvidenceRecorded,
                rsip::Event::SettlementDeferred { .. } => K::SettlementDeferred,
                rsip::Event::PolicySettled { .. } => K::PolicySettled,
            },
            Event::HistoryRedacted { .. } => K::HistoryRedacted,
        }
    }

    let history: SelfregHistoryResponse = serde_json::from_str(include_str!(
        "../../../../quartz-protocol/tests/fixtures/selfreg-history.json"
    ))
    .expect("history fixture");
    let mut covered = HashSet::new();
    for record in history.events {
        let event: Event =
            serde_json::from_value(record.payload.data).expect("stored domain event");
        let payload: SelfregEventPayload =
            serde_json::from_str(&encode(&event).expect("serialize stored event"))
                .expect("protocol payload");
        assert_eq!(payload.kind(), expected(&event), "{}", record.kind);
        assert_ne!(payload.kind(), K::Unknown, "{}", record.kind);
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
