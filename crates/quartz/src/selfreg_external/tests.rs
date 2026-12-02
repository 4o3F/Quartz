use super::auth::mac;
use super::crypto::SecretKey;
use super::*;
use diesel::{RunQueryDsl, connection::SimpleConnection};
use hmac::Mac;
use quartz_domain::capture::MonoInstant;
use serde_json::json;
use std::num::NonZeroU32;

#[cfg(windows)]
type Secrets = crate::platform::windows::dpapi::WindowsSecrets;
#[cfg(not(windows))]
#[derive(Default)]
struct Secrets(u8);
#[cfg(not(windows))]
impl super::crypto::SecretProvider for Secrets {
    fn generate(&mut self) -> Result<SecretKey, CryptoError> {
        self.0 = self.0.wrapping_add(1);
        let mut key = SecretKey::empty();
        key.bytes_mut().fill(self.0);
        Ok(key)
    }
    fn protect(&self, key: &SecretKey) -> Result<Vec<u8>, CryptoError> {
        Ok(key.bytes().iter().map(|byte| byte ^ 0xa5).collect())
    }
    fn unprotect(&self, protected: &[u8]) -> Result<SecretKey, CryptoError> {
        if protected.len() != 32 {
            return Err(CryptoError);
        }
        let mut key = SecretKey::empty();
        for (byte, protected) in key.bytes_mut().iter_mut().zip(protected) {
            *byte = protected ^ 0xa5;
        }
        Ok(key)
    }
}
fn request(n: u64) -> wire::selfreg::SelfregRequestUuid {
    format!("00000000-0000-0000-0000-{n:012x}")
        .parse()
        .expect("uuid")
}
fn object(n: u64) -> wire::selfreg::ProtocolObjectId {
    format!("10000000-0000-0000-0000-{n:012x}")
        .parse()
        .expect("object")
}
fn time(seconds: i64) -> AuthTime {
    AuthTime {
        utc_ms: seconds * 1000,
        mono: MonoInstant::from_millis(u64::try_from(seconds * 1000).expect("mono")),
    }
}
fn key(hex: &str) -> SecretKey {
    let mut key = SecretKey::empty();
    for (output, input) in key
        .bytes_mut()
        .iter_mut()
        .zip(hex.as_bytes().as_chunks::<2>().0)
    {
        let digit = |value: u8| {
            if value.is_ascii_digit() {
                value - b'0'
            } else {
                value - b'a' + 10
            }
        };
        *output = (digit(input[0]) << 4) | digit(input[1]);
    }
    key
}
fn signed(
    source: &wire::selfreg::ExternalSourceId,
    secret: &str,
    uuid: u64,
    kind: &str,
    stamp: i64,
    object: Option<wire::selfreg::ProtocolObjectId>,
) -> wire::selfreg::SignedSignal {
    let mut body = json!({"kind":kind,"source_id":source,"request_uuid":request(uuid),"expected_version":0,"object":object,"at":1000,"evidence":{"kind":"present"}});
    if kind == "report" {
        body["target"] = json!({"kind":"task","object":body["object"],"generation":0,"session_uuid":request(20)});
    }
    if kind == "policy_evidence" {
        body["suggestion"] = json!("unsatisfied");
    }
    let body = serde_json::to_string_pretty(&body).expect("body");
    sign_raw(
        source,
        secret,
        request(uuid),
        stamp,
        &format!("/signal/{kind}"),
        body,
    )
}
fn sign_raw(
    source: &wire::selfreg::ExternalSourceId,
    secret: &str,
    request_uuid: wire::selfreg::SelfregRequestUuid,
    stamp: i64,
    path: &str,
    body: String,
) -> wire::selfreg::SignedSignal {
    let timestamp = wire::selfreg::SignalTimestamp::try_from(stamp.to_string()).expect("timestamp");
    let digest = mac(&key(secret), path, timestamp.as_str(), &body)
        .finalize()
        .into_bytes();
    wire::selfreg::SignedSignal {
        source_id: source.clone(),
        timestamp,
        request_uuid,
        body,
        signature: wire::selfreg::SignalSignature::try_from(quartz_domain::text::encode_hex(
            &digest,
        ))
        .expect("signature"),
    }
}
fn create_request(max: u32) -> wire::selfreg::SignalSourcesCreateRequest {
    wire::selfreg::SignalSourcesCreateRequest {
        request_uuid: request(1),
        expected_version: wire::selfreg::SELFREG_CREATE_VERSION,
        name: "Detector".to_owned(),
        scopes: wire::selfreg::ExternalSourceScope {
            kinds: vec![
                wire::selfreg::ExternalSignalKind::Start,
                wire::selfreg::ExternalSignalKind::Report,
                wire::selfreg::ExternalSignalKind::PolicyEvidence,
                wire::selfreg::ExternalSignalKind::Heartbeat,
            ],
            objects: vec![object(1)],
        },
        rate: wire::selfreg::ExternalSourceRate {
            max_requests: NonZeroU32::new(max).expect("rate"),
            window_seconds: NonZeroU32::new(60).expect("window"),
        },
    }
}
struct Fixture {
    store: crate::store::Store,
    registry: Registry<Secrets>,
    source: wire::selfreg::ExternalSourceId,
    secret: String,
    _directory: tempfile::TempDir,
}
impl Fixture {
    fn new(max: u32) -> Self {
        let directory = tempfile::tempdir().expect("database");
        let mut store =
            crate::store::Store::open(&crate::data_directory::DataDirectory::new(directory.path()))
                .expect("store");
        let mut registry = Registry::new(Secrets::default()).expect("registry");
        let create = create_request(max);
        let result = store
            .with_selfreg_writer(|conn| registry.create(conn, &create, 1_000_000))
            .expect("source");
        Self {
            source: result.receipt.source_id,
            secret: result.secret.expect("one-time secret").0,
            store,
            registry,
            _directory: directory,
        }
    }
    fn verify(
        &mut self,
        op: wire::Op,
        envelope: &wire::selfreg::SignedSignal,
        now: AuthTime,
    ) -> Result<VerifiedSignal, Error> {
        self.store
            .with_selfreg_writer(|conn| self.registry.verify(conn, op, envelope, now))
    }
    fn heartbeat(
        &mut self,
        envelope: &wire::selfreg::SignedSignal,
        now: AuthTime,
    ) -> Result<wire::selfreg::SelfregReceipt, Error> {
        self.store
            .with_selfreg_writer(|conn| self.registry.heartbeat(conn, envelope, now))
    }
    fn update(
        &mut self,
        enabled: Option<bool>,
        scopes: Option<wire::selfreg::ExternalSourceScope>,
    ) -> SourceReceipt {
        let update = wire::selfreg::SignalSourcesUpdateRequest {
            request_uuid: request(90),
            expected_version: wire::selfreg::SelfregVersion(0),
            source_id: self.source.clone(),
            expected_generation: wire::selfreg::ExternalSourceGeneration(1),
            name: None,
            enabled,
            scopes,
            rate: None,
        };
        self.store
            .with_selfreg_writer(|conn| self.registry.update(conn, &update, 1_001_000))
            .expect("update")
    }
}
#[test]
fn valid_signature_preserves_payload_and_uses_only_external_signal_kinds() {
    let mut fixture = Fixture::new(100);
    for (kind, op) in [
        ("start", wire::Op::SignalStart),
        ("report", wire::Op::SignalReport),
        ("policy_evidence", wire::Op::SignalPolicyEvidence),
    ] {
        let message = signed(
            &fixture.source,
            &fixture.secret,
            2,
            kind,
            1000,
            Some(object(1)),
        );
        let verified = fixture.verify(op, &message, time(1000)).expect("verified");
        assert_eq!(
            verified.payload().signal_kind(),
            match kind {
                "start" => wire::selfreg::ExternalSignalKind::Start,
                "report" => wire::selfreg::ExternalSignalKind::Report,
                _ => wire::selfreg::ExternalSignalKind::PolicyEvidence,
            }
        );
        assert!(!format!("{verified:?}").contains(&fixture.secret));
    }
}
#[test]
fn tampering_body_path_timestamp_and_source_id_is_uniformly_rejected() {
    let mut fixture = Fixture::new(100);
    let valid = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "start",
        1000,
        Some(object(1)),
    );
    let mut cases = Vec::new();
    let mut body = valid.clone();
    body.body.push(' ');
    cases.push((wire::Op::SignalStart, body));
    cases.push((wire::Op::SignalReserve, valid.clone()));
    let mut stamp = valid.clone();
    stamp.timestamp = wire::selfreg::SignalTimestamp::try_from("1001".to_owned()).expect("stamp");
    cases.push((wire::Op::SignalStart, stamp));
    let mut source = valid.clone();
    source.source_id = "00000000-0000-0000-0000-000000000099"
        .parse()
        .expect("source");
    cases.push((wire::Op::SignalStart, source));
    let mut identity = valid.clone();
    identity.request_uuid = request(99);
    cases.push((wire::Op::SignalStart, identity));
    for (op, message) in cases {
        assert!(matches!(
            fixture.verify(op, &message, time(1000)),
            Err(Error::Rejected)
        ));
    }
}
#[test]
fn timestamp_window_includes_both_300_second_boundaries() {
    let mut fixture = Fixture::new(100);
    for (stamp, pass) in [(700, true), (1300, true), (699, false), (1301, false)] {
        let message = signed(
            &fixture.source,
            &fixture.secret,
            2,
            "start",
            stamp,
            Some(object(1)),
        );
        assert_eq!(
            fixture
                .verify(wire::Op::SignalStart, &message, time(1000))
                .is_ok(),
            pass
        );
    }
    let message = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "start",
        700,
        Some(object(1)),
    );
    assert!(matches!(
        fixture.verify(
            wire::Op::SignalStart,
            &message,
            AuthTime {
                utc_ms: 1_000_001,
                mono: MonoInstant::from_millis(1_000_001)
            }
        ),
        Err(Error::Rejected)
    ));
}
#[test]
fn rotation_invalidates_old_keys_and_retries_never_return_a_secret() {
    let mut fixture = Fixture::new(100);
    let rotate = wire::selfreg::SignalSourcesRotateRequest {
        request_uuid: request(3),
        expected_version: wire::selfreg::SelfregVersion(0),
        source_id: fixture.source.clone(),
        expected_generation: wire::selfreg::ExternalSourceGeneration(1),
    };
    let result = fixture
        .store
        .with_selfreg_writer(|conn| fixture.registry.rotate(conn, &rotate, 1_001_000))
        .expect("rotate");
    assert_eq!(result.receipt.generation.0, 2);
    let secret = result.secret.expect("new secret").0;
    assert_ne!(secret, fixture.secret);
    assert!(
        fixture
            .store
            .with_selfreg_writer(|conn| fixture.registry.rotate(conn, &rotate, 1_002_000))
            .expect("retry")
            .secret
            .is_none()
    );
    let old = signed(
        &fixture.source,
        &fixture.secret,
        4,
        "start",
        1001,
        Some(object(1)),
    );
    assert!(matches!(
        fixture.verify(wire::Op::SignalStart, &old, time(1001)),
        Err(Error::Rejected)
    ));
    let new = signed(&fixture.source, &secret, 4, "start", 1001, Some(object(1)));
    fixture
        .verify(wire::Op::SignalStart, &new, time(1001))
        .expect("new key");
}
#[test]
fn disabled_deleted_unknown_and_corrupted_credentials_share_the_same_error() {
    let mut fixture = Fixture::new(100);
    let valid = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "start",
        1000,
        Some(object(1)),
    );
    fixture.update(Some(false), None);
    let disabled = fixture
        .verify(wire::Op::SignalStart, &valid, time(1000))
        .expect_err("disabled")
        .protocol_error();
    let delete = wire::selfreg::SignalSourcesDeleteRequest {
        request_uuid: request(4),
        expected_version: wire::selfreg::SelfregVersion(0),
        source_id: fixture.source.clone(),
        expected_generation: wire::selfreg::ExternalSourceGeneration(1),
    };
    fixture
        .store
        .with_selfreg_writer(|conn| fixture.registry.delete(conn, &delete, 1_001_000))
        .expect("delete");
    assert_eq!(
        fixture
            .verify(wire::Op::SignalStart, &valid, time(1000))
            .expect_err("deleted")
            .protocol_error(),
        disabled
    );
    let mut unknown = valid;
    unknown.source_id = "00000000-0000-0000-0000-000000000099"
        .parse()
        .expect("uuid");
    assert_eq!(
        fixture
            .verify(wire::Op::SignalStart, &unknown, time(1000))
            .expect_err("unknown")
            .protocol_error(),
        disabled
    );
    assert_eq!(
        serde_json::to_value(disabled).expect("error"),
        json!({"code":"signal_rejected"})
    );
    let mut corrupt = Fixture::new(100);
    corrupt.store.with_selfreg_writer(|conn| {
        let mut source = storage::load_external_source(conn, &corrupt.source.to_string())
            .expect("load")
            .expect("source");
        source.protected = Some(vec![1, 2, 3]);
        storage::update_external_source(conn, &source).expect("corrupt ciphertext");
    });
    let message = signed(
        &corrupt.source,
        &corrupt.secret,
        2,
        "start",
        1000,
        Some(object(1)),
    );
    assert!(matches!(
        corrupt.verify(wire::Op::SignalStart, &message, time(1000)),
        Err(Error::Rejected)
    ));
}
#[test]
fn scope_restrictions_and_report_target_cannot_be_bypassed() {
    let mut fixture = Fixture::new(100);
    let wrong = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "start",
        1000,
        Some(object(2)),
    );
    assert!(matches!(
        fixture.verify(wire::Op::SignalStart, &wrong, time(1000)),
        Err(Error::Rejected)
    ));
    let wrong = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "reserve",
        1000,
        Some(object(1)),
    );
    assert!(matches!(
        fixture.verify(wire::Op::SignalReserve, &wrong, time(1000)),
        Err(Error::Rejected)
    ));
    let valid = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "report",
        1000,
        Some(object(1)),
    );
    let mut body: serde_json::Value = serde_json::from_str(&valid.body).expect("body");
    body["target"]["object"] = json!(object(2));
    let wrong = sign_raw(
        &fixture.source,
        &fixture.secret,
        request(2),
        1000,
        "/signal/report",
        body.to_string(),
    );
    assert!(matches!(
        fixture.verify(wire::Op::SignalReport, &wrong, time(1000)),
        Err(Error::Rejected)
    ));
}
#[test]
fn rate_limits_follow_monotonic_time_without_polling() {
    let mut fixture = Fixture::new(1);
    let valid = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "start",
        1000,
        Some(object(1)),
    );
    fixture
        .verify(wire::Op::SignalStart, &valid, time(1000))
        .expect("first");
    assert!(matches!(
        fixture.verify(wire::Op::SignalStart, &valid, time(1000)),
        Err(Error::RateLimited)
    ));
    fixture
        .verify(
            wire::Op::SignalStart,
            &valid,
            AuthTime {
                utc_ms: 1_000_000,
                mono: MonoInstant::from_millis(1_060_000),
            },
        )
        .expect("refill uses mono");
}
#[test]
fn heartbeat_replay_does_not_advance_last_seen_and_auth_is_checked_again() {
    let mut fixture = Fixture::new(100);
    let first = signed(&fixture.source, &fixture.secret, 2, "heartbeat", 1000, None);
    let receipt = fixture.heartbeat(&first, time(1000)).expect("heartbeat");
    let retry = signed(&fixture.source, &fixture.secret, 2, "heartbeat", 1001, None);
    assert_eq!(
        fixture.heartbeat(&retry, time(1001)).expect("retry"),
        receipt
    );
    let source = fixture
        .store
        .with_selfreg_writer(|conn| {
            storage::load_external_source(conn, &fixture.source.to_string())
        })
        .expect("load")
        .expect("row");
    assert_eq!(source.last_seen, Some(1_000_000));
    let mut changed: serde_json::Value = serde_json::from_str(&retry.body).expect("body");
    changed["at"] = json!(2000);
    let changed = sign_raw(
        &fixture.source,
        &fixture.secret,
        request(2),
        1001,
        "/signal/heartbeat",
        changed.to_string(),
    );
    assert!(matches!(
        fixture.heartbeat(&changed, time(1001)),
        Err(Error::RequestConflict)
    ));
    fixture.update(Some(false), None);
    assert!(matches!(
        fixture.heartbeat(&retry, time(1001)),
        Err(Error::Rejected)
    ));
}

#[test]
fn hmac_matches_independent_framing_vector_and_rejects_wrong_signed_path() {
    let digest = mac(&key(&"11".repeat(32)), "/signal/heartbeat", "1000", "{}")
        .finalize()
        .into_bytes();
    assert_eq!(
        quartz_domain::text::encode_hex(&digest),
        "2a218e34fd7773edb079f34f43c8117795718f2eeaddaa2edbbc613c8621e3f1"
    );
    let mut fixture = Fixture::new(100);
    let valid = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "start",
        1000,
        Some(object(1)),
    );
    let wrong = sign_raw(
        &fixture.source,
        &fixture.secret,
        request(2),
        1000,
        "/signal/reserve",
        valid.body,
    );
    assert!(matches!(
        fixture.verify(wire::Op::SignalStart, &wrong, time(1000)),
        Err(Error::Rejected)
    ));
}

#[test]
fn database_rows_and_public_views_never_contain_plaintext_keys() {
    #[derive(diesel::QueryableByName)]
    struct TextRow {
        #[diesel(sql_type = diesel::sql_types::Text)]
        value: String,
    }
    let mut fixture = Fixture::new(100);
    let raw = key(&fixture.secret);
    fixture.store.with_selfreg_writer(|conn| {
        let record = storage::load_external_source(conn, &fixture.source.to_string())
            .expect("load").expect("row");
        let cipher = record.protected.as_ref().expect("ciphertext");
        assert!(!cipher.windows(32).any(|bytes| bytes == raw.bytes()));
        assert!(!cipher.windows(64).any(|bytes| bytes == fixture.secret.as_bytes()));
        let rows = diesel::sql_query("SELECT uuid || name || scopes || rate_limit AS value FROM external_sources UNION ALL SELECT uuid || request_hash || receipt AS value FROM protocol_requests")
            .load::<TextRow>(conn).expect("scan stored rows");
        for row in rows {
            assert!(!row.value.contains(&fixture.secret));
            assert!(!row.value.as_bytes().windows(32).any(|bytes| bytes == raw.bytes()));
        }
        let list = fixture.registry.list(conn, &wire::selfreg::SignalSourcesListRequest {
            after: None, limit: None,
        }).expect("list");
        let view = serde_json::to_string(&list).expect("view");
        assert!(!view.contains(&fixture.secret));
        assert!(!view.contains("secret_protected"));
        assert!(!format!("{record:?}").contains(&fixture.secret));
    });
    let repeated = fixture
        .store
        .with_selfreg_writer(|conn| {
            fixture
                .registry
                .create(conn, &create_request(100), 1_001_000)
        })
        .expect("retry create");
    assert_eq!(repeated.receipt.source_id, fixture.source);
    assert!(repeated.secret.is_none());
    let mut changed = create_request(100);
    changed.name = "Changed".to_owned();
    assert!(matches!(
        fixture
            .store
            .with_selfreg_writer(|conn| fixture.registry.create(conn, &changed, 1_001_000)),
        Err(Error::RequestConflict)
    ));
}

#[test]
fn failed_receipts_roll_back_registration_rotation_and_heartbeat() {
    let mut fixture = Fixture::new(100);
    fixture.store.with_selfreg_writer(|conn| conn.batch_execute(
        "CREATE TRIGGER reject_external_receipts BEFORE INSERT ON protocol_requests BEGIN SELECT RAISE(ABORT, 'receipt failure'); END;"
    ).expect("inject failure"));
    let mut create = create_request(100);
    create.request_uuid = request(5);
    assert!(
        fixture
            .store
            .with_selfreg_writer(|conn| fixture.registry.create(conn, &create, 1_001_000))
            .is_err()
    );
    let rotate = wire::selfreg::SignalSourcesRotateRequest {
        request_uuid: request(3),
        expected_version: wire::selfreg::SelfregVersion(0),
        source_id: fixture.source.clone(),
        expected_generation: wire::selfreg::ExternalSourceGeneration(1),
    };
    assert!(
        fixture
            .store
            .with_selfreg_writer(|conn| fixture.registry.rotate(conn, &rotate, 1_001_000))
            .is_err()
    );
    let message = signed(&fixture.source, &fixture.secret, 2, "heartbeat", 1000, None);
    assert!(fixture.heartbeat(&message, time(1000)).is_err());
    fixture.store.with_selfreg_writer(|conn| {
        let sources = storage::list_external_sources(conn, None, 100).expect("sources");
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].generation, 1);
        assert_eq!(sources[0].last_seen, None);
        for id in [2, 3, 5] {
            assert!(
                storage::request(conn, &uuid(&request(id)))
                    .expect("request")
                    .is_none()
            );
        }
        conn.batch_execute("DROP TRIGGER reject_external_receipts")
            .expect("remove failure");
    });
    fixture
        .heartbeat(&message, time(1000))
        .expect("old key still works after rollback");
}

#[test]
fn authenticated_proofs_cannot_be_used_after_rotation_or_scope_revocation() {
    let mut fixture = Fixture::new(100);
    let message = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "start",
        1000,
        Some(object(1)),
    );
    let verified = fixture
        .verify(wire::Op::SignalStart, &message, time(1000))
        .expect("verified");
    fixture.update(
        None,
        Some(wire::selfreg::ExternalSourceScope {
            kinds: vec![],
            objects: vec![],
        }),
    );
    let receipt = wire::selfreg::SelfregReceipt {
        request_uuid: request(2),
        event_ids: vec![],
        state_version: wire::selfreg::SelfregVersion(0),
    };
    assert!(matches!(
        fixture
            .store
            .with_selfreg_writer(|conn| verified.record(conn, &receipt)),
        Err(Error::Rejected)
    ));
    let mut fixture = Fixture::new(100);
    let message = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "start",
        1000,
        Some(object(1)),
    );
    let verified = fixture
        .verify(wire::Op::SignalStart, &message, time(1000))
        .expect("verified");
    let rotate = wire::selfreg::SignalSourcesRotateRequest {
        request_uuid: request(3),
        expected_version: wire::selfreg::SelfregVersion(0),
        source_id: fixture.source.clone(),
        expected_generation: wire::selfreg::ExternalSourceGeneration(1),
    };
    fixture
        .store
        .with_selfreg_writer(|conn| fixture.registry.rotate(conn, &rotate, 1_001_000))
        .expect("rotate");
    assert!(matches!(
        fixture
            .store
            .with_selfreg_writer(|conn| verified.record(conn, &receipt)),
        Err(Error::Rejected)
    ));
}

#[test]
fn oversized_frames_and_signed_adjudications_or_titles_are_rejected() {
    let mut fixture = Fixture::new(100);
    let valid = signed(
        &fixture.source,
        &fixture.secret,
        2,
        "start",
        1000,
        Some(object(1)),
    );
    for body in [
        "x".repeat(wire::MAX_FRAME_LEN),
        {
            let mut body: serde_json::Value = serde_json::from_str(&valid.body).expect("body");
            body["kind"] = json!("adjudicate_failure");
            body.to_string()
        },
        {
            let mut body: serde_json::Value = serde_json::from_str(&valid.body).expect("body");
            body["evidence"]["title"] = json!("private title");
            body.to_string()
        },
    ] {
        let message = sign_raw(
            &fixture.source,
            &fixture.secret,
            request(2),
            1000,
            "/signal/start",
            body,
        );
        assert!(matches!(
            fixture.verify(wire::Op::SignalStart, &message, time(1000)),
            Err(Error::Rejected)
        ));
    }
    assert!(fixture.registry.buckets.is_empty());
}

#[test]
fn management_version_conflicts_and_deletion_preserve_tombstones() {
    let mut fixture = Fixture::new(100);
    let mut delete = wire::selfreg::SignalSourcesDeleteRequest {
        request_uuid: request(4),
        expected_version: wire::selfreg::SelfregVersion(1),
        source_id: fixture.source.clone(),
        expected_generation: wire::selfreg::ExternalSourceGeneration(1),
    };
    let error = fixture
        .store
        .with_selfreg_writer(|conn| fixture.registry.delete(conn, &delete, 1_001_000))
        .expect_err("stale version");
    assert_eq!(
        serde_json::to_value(error.protocol_error()).expect("error"),
        json!({"code":"version_conflict","expected_version":1,"current_version":0})
    );
    delete.expected_version = wire::selfreg::SelfregVersion(0);
    delete.expected_generation = wire::selfreg::ExternalSourceGeneration(2);
    assert!(matches!(
        fixture
            .store
            .with_selfreg_writer(|conn| fixture.registry.delete(conn, &delete, 1_001_000)),
        Err(Error::GenerationConflict { current: 1 })
    ));
    delete.expected_generation = wire::selfreg::ExternalSourceGeneration(1);
    let message = signed(&fixture.source, &fixture.secret, 2, "heartbeat", 1000, None);
    fixture.heartbeat(&message, time(1000)).expect("heartbeat");
    fixture.store.with_selfreg_writer(|conn| {
        fixture
            .registry
            .delete(conn, &delete, 1_001_000)
            .expect("delete");
        let record = storage::load_external_source(conn, &fixture.source.to_string())
            .expect("load")
            .expect("tombstone");
        assert!(record.protected.is_none());
        assert!(!record.enabled);
        assert_eq!(record.deleted, Some(1_001_000));
        assert_eq!(record.last_seen, None);
        let scopes: wire::selfreg::ExternalSourceScope =
            storage::decode(&record.scopes).expect("scopes");
        assert!(scopes.kinds.is_empty() && scopes.objects.is_empty());
        let list = fixture
            .registry
            .list(
                conn,
                &wire::selfreg::SignalSourcesListRequest {
                    after: None,
                    limit: None,
                },
            )
            .expect("list");
        assert!(list.sources.is_empty());
        #[derive(diesel::QueryableByName)]
        struct Reference {
            #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::BigInt>)]
            external_source_id: Option<i64>,
        }
        let reference =
            diesel::sql_query("SELECT external_source_id FROM protocol_requests WHERE uuid = ?")
                .bind::<diesel::sql_types::Text, _>(request(2).to_string())
                .get_result::<Reference>(conn)
                .expect("source reference");
        assert!(reference.external_source_id.is_none());
    });
}
