use super::*;
use crate::{data_directory::DataDirectory, store::Store};
use diesel::{
    Connection, QueryableByName, RunQueryDsl, SqliteConnection, connection::SimpleConnection,
    sql_types::BigInt,
};
use quartz_domain::rules::registry::{RegistryCommand, RuleRegistry};
use quartz_schema::selfreg::ChainId;
use std::sync::Arc;

fn now() -> UtcInstant {
    UtcInstant::try_from(42).expect("test UTC")
}
fn source(key: &str, id: &str) -> String {
    format!(
        "format='quartz-rules/1'\n[set]\nkey='{key}'\nkind='precedent'\nname='Machine precedents'\nprecedent={{chain_id=1,chain_generation=0}}\n[[rule]]\nid='{id}'\nlabel='Allowed activity'\nwhen=[{{field='app.exe_name',op='equals',value='{id}.exe'}}]\n"
    )
}
fn machine_rule(id: &str) -> Rule {
    RuleSet::parse(
        "rule.toml",
        &source("user.rule-input", id),
        ParseContext {
            origin: RuleOrigin::User,
            references: &rules::ReferenceCatalog::default(),
        },
    )
    .expect("machine rule")
    .content
    .rule
    .remove(0)
}
#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    count: i64,
}
fn count(connection: &mut SqliteConnection, table: &str) -> i64 {
    diesel::sql_query(format!("SELECT COUNT(*) AS count FROM {table}"))
        .get_result::<Count>(connection)
        .expect("row count")
        .count
}
fn adjudication(
    connection: &mut SqliteConnection,
    object: i64,
) -> Result<(), diesel::result::Error> {
    connection.batch_execute(&format!(
        "INSERT INTO protocol_requests(uuid,request_hash,receipt,created_utc_ms) VALUES('00000000-0000-0000-0000-000000000011','{}','{{\"version\":1}}',42);
         INSERT INTO protocol_events(uuid,request_uuid,object_id,kind,at_utc_ms,created_utc_ms,source,payload) VALUES('00000000-0000-0000-0000-000000000012','00000000-0000-0000-0000-000000000011',{object},16,42,42,1,'{{\"version\":1}}');",
        "0".repeat(64)
    ))
}
struct Fixture {
    _directory: tempfile::TempDir,
    store: Store,
    shell: RegistryShell,
    connection: SqliteConnection,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("isolated protocol database");
        let data = DataDirectory::new(directory.path());
        let mut store = Store::open(&data).expect("store");
        store.seed_categories().expect("categories");
        let shell = RegistryShell::open(&mut store, now()).expect("registry");
        let mut connection = SqliteConnection::establish(data.database().to_str().expect("path"))
            .expect("caller connection");
        connection.batch_execute("PRAGMA foreign_keys=ON; INSERT INTO protocol_objects(id,uuid,kind,name,config,created_utc_ms) VALUES(1,'00000000-0000-0000-0000-000000000001',1,'Main','{\"version\":1}',0);").expect("chain");
        Self {
            _directory: directory,
            store,
            shell,
            connection,
        }
    }
    fn append(&mut self, generation: i64, id: &str) -> PrecedentRuleRef {
        let prepared = self
            .shell
            .append_precedent_rule(ChainId(1), generation, machine_rule(id))
            .expect("prepare append");
        let reference = prepared.reference().clone();
        let executed = self
            .store
            .rule_transaction(|transaction| prepared.execute(transaction, now()))
            .expect("commit append");
        executed.publish().expect("publish committed append");
        reference
    }
}

#[test]
fn precedent_and_adjudication_commit_together_before_publication() {
    let mut fixture = Fixture::new();
    let snapshots = fixture.shell.snapshots();
    let before = snapshots.load();
    let initial = count(&mut fixture.connection, "rule_set_versions");
    let prepared = fixture
        .shell
        .append_precedent_rule(ChainId(1), 0, machine_rule("first"))
        .expect("pure preparation");
    let reference = prepared.reference().clone();
    assert_eq!(reference.version.get(), 1);
    assert_eq!(count(&mut fixture.connection, "rule_set_versions"), initial);
    assert!(Arc::ptr_eq(&before, &snapshots.load()));
    let executed = fixture
        .connection
        .transaction::<_, ExecutePrecedentWritesError, _>(|connection| {
            let executed = prepared.execute(&mut RuleSetTransaction::new(connection), now())?;
            adjudication(connection, 1)?;
            assert!(Arc::ptr_eq(&before, &snapshots.load()));
            Ok(executed)
        })
        .expect("outer transaction commit");
    assert!(Arc::ptr_eq(&before, &snapshots.load()));
    assert_eq!(count(&mut fixture.connection, "protocol_events"), 1);
    assert_eq!(
        count(&mut fixture.connection, "rule_set_versions"),
        initial + 1
    );
    let result = executed.publish().expect("post-commit publication");
    assert!(result.event.is_some());
    assert_eq!(snapshots.load().epoch().get(), before.epoch().get() + 1);
    let stored = fixture.store.rule_sets().load().expect("persisted rules");
    let entry = &stored
        .sets()
        .get(reference.target.set_key())
        .expect("retained rule set");
    assert_eq!(
        entry.current.set.header.precedent,
        Some(PrecedentBinding::new(ChainId(1), 0).expect("binding"))
    );
    assert_eq!(entry.versions[&1].created_utc_ms, Some(42));
    assert_eq!(
        entry.current.set.content.rule[0].id,
        reference.target.rule_id().as_str()
    );
}

#[test]
fn outer_rollback_removes_rule_event_and_receipt_without_publication() {
    let mut fixture = Fixture::new();
    let snapshots = fixture.shell.snapshots();
    let before = snapshots.load();
    let initial = count(&mut fixture.connection, "rule_set_versions");
    let prepared = fixture
        .shell
        .append_precedent_rule(ChainId(1), 0, machine_rule("first"))
        .expect("prepare");
    let result: Result<ExecutedRules<'_>, ExecutePrecedentWritesError> =
        fixture.connection.transaction(|connection| {
            let _executed = prepared.execute(&mut RuleSetTransaction::new(connection), now())?;
            adjudication(connection, 1)?;
            Err(diesel::result::Error::RollbackTransaction.into())
        });
    assert!(result.is_err());
    drop(result);
    assert!(Arc::ptr_eq(&before, &snapshots.load()));
    assert_eq!(count(&mut fixture.connection, "rule_set_versions"), initial);
    assert_eq!(count(&mut fixture.connection, "protocol_events"), 0);
    assert_eq!(count(&mut fixture.connection, "protocol_requests"), 0);
    let retried = fixture.append(0, "first");
    assert_eq!(retried.version.get(), 1);
}

#[test]
fn execution_failure_rolls_back_prior_adjudication_and_keeps_the_old_snapshot() {
    let mut fixture = Fixture::new();
    let reference = fixture.append(0, "first");
    let snapshots = fixture.shell.snapshots();
    let before = snapshots.load();
    let initial = count(&mut fixture.connection, "rule_set_versions");
    fixture.connection.batch_execute("CREATE TRIGGER fail_precedent_revision BEFORE INSERT ON rule_set_versions WHEN NEW.set_id IN (SELECT id FROM rule_sets WHERE kind=4) BEGIN SELECT RAISE(ABORT,'injected append failure'); END;").expect("failure injection");
    let prepared = fixture
        .shell
        .append_precedent_rule(ChainId(1), 0, machine_rule("second"))
        .expect("prepare successor");
    let result = fixture
        .connection
        .transaction::<_, ExecutePrecedentWritesError, _>(|connection| {
            adjudication(connection, 1)?;
            prepared.execute(&mut RuleSetTransaction::new(connection), now())
        });
    assert!(result.is_err());
    drop(result);
    assert!(Arc::ptr_eq(&before, &snapshots.load()));
    assert_eq!(count(&mut fixture.connection, "rule_set_versions"), initial);
    assert_eq!(count(&mut fixture.connection, "protocol_events"), 0);
    assert_eq!(count(&mut fixture.connection, "protocol_requests"), 0);
    assert_eq!(
        fixture
            .store
            .rule_sets()
            .load()
            .expect("old state")
            .sets()
            .get(reference.target.set_key())
            .expect("retained rule set")
            .current
            .version,
        1
    );
}

#[test]
fn commit_failure_discards_the_executed_plan_without_publication() {
    let mut fixture = Fixture::new();
    let snapshots = fixture.shell.snapshots();
    let before = snapshots.load();
    let initial = count(&mut fixture.connection, "rule_set_versions");
    let prepared = fixture
        .shell
        .append_precedent_rule(ChainId(1), 0, machine_rule("first"))
        .expect("prepare");
    let result = fixture
        .connection
        .transaction::<_, ExecutePrecedentWritesError, _>(|connection| {
            connection.batch_execute("PRAGMA defer_foreign_keys=ON;")?;
            let executed = prepared.execute(&mut RuleSetTransaction::new(connection), now())?;
            adjudication(connection, 999)?;
            Ok(executed)
        });
    assert!(result.is_err(), "deferred foreign key fails at commit");
    drop(result);
    assert!(Arc::ptr_eq(&before, &snapshots.load()));
    assert_eq!(count(&mut fixture.connection, "rule_set_versions"), initial);
    assert_eq!(count(&mut fixture.connection, "protocol_events"), 0);
    assert_eq!(count(&mut fixture.connection, "protocol_requests"), 0);
}

#[test]
fn generations_create_distinct_sets_and_append_preserves_history() {
    let mut fixture = Fixture::new();
    let old = fixture.append(0, "first");
    let new = fixture.append(1, "first");
    let appended = fixture.append(0, "second");
    assert_ne!(old.target.set_key(), new.target.set_key());
    assert_eq!(old.target.set_key(), appended.target.set_key());
    assert_eq!(old.version.get(), 1);
    assert_eq!(new.version.get(), 1);
    assert_eq!(appended.version.get(), 2);
    let state = fixture.store.rule_sets().load().expect("retained state");
    let old_set = &state
        .sets()
        .get(old.target.set_key())
        .expect("retained rule set");
    assert_eq!(old_set.versions[&1].content.rule.len(), 1);
    assert_eq!(old_set.versions[&2].content.rule.len(), 2);
    assert_eq!(
        state
            .sets()
            .get(new.target.set_key())
            .expect("retained rule set")
            .current
            .set
            .header
            .precedent,
        Some(PrecedentBinding::new(ChainId(1), 1).expect("binding"))
    );
}

#[test]
fn append_reuses_an_existing_bound_set_with_a_custom_key() {
    let mut fixture = Fixture::new();
    let set = RuleSet::parse(
        "legacy.toml",
        &source("user.legacy-precedents", "first"),
        ParseContext {
            origin: RuleOrigin::User,
            references: &rules::ReferenceCatalog::default(),
        },
    )
    .expect("custom precedent set");
    let core =
        RuleRegistry::from_state(fixture.store.rule_sets().load().expect("state")).expect("core");
    let decision = core.decide_precedent_append(set, 0).into_parts();
    decision.reply.expect("custom set decision");
    fixture
        .store
        .rule_transaction(|transaction| transaction.execute_precedent(&decision.writes, 0))
        .expect("persist existing set");
    fixture.shell = RegistryShell::open(&mut fixture.store, now()).expect("reload existing set");
    let reference = fixture.append(0, "second");
    assert_eq!(
        reference.target.set_key().as_str(),
        "user.legacy-precedents"
    );
    assert_eq!(reference.version.get(), 2);
}

#[test]
fn invalid_inputs_and_generic_kind_four_writes_are_rejected_without_changes() {
    let mut fixture = Fixture::new();
    let snapshots = fixture.shell.snapshots();
    let before = snapshots.load();
    let initial = count(&mut fixture.connection, "rule_set_versions");
    assert!(matches!(
        fixture
            .shell
            .append_precedent_rule(ChainId(0), 0, machine_rule("one")),
        Err(PreparePrecedentError::Binding { .. })
    ));
    let mut wrong = machine_rule("one");
    wrong.body = RuleBody::Extraction {
        app: Vec::new(),
        pattern: "test".into(),
    };
    assert!(matches!(
        fixture.shell.append_precedent_rule(ChainId(1), 0, wrong),
        Err(PreparePrecedentError::RuleKind)
    ));
    let mut invalid = machine_rule("one");
    invalid.priority = 1001;
    assert!(matches!(
        fixture.shell.append_precedent_rule(ChainId(1), 0, invalid),
        Err(PreparePrecedentError::Parse { .. })
    ));
    let error = fixture
        .shell
        .prepare(RegistryCommand::Apply {
            key: "user.generic".parse().expect("key"),
            file: "generic.toml".into(),
            text: source("user.generic", "first"),
            base_version: 0,
        })
        .expect_err("generic precedent entry forbidden");
    assert!(matches!(error, RunRegistryCommandError::Decide { .. }));
    assert_eq!(count(&mut fixture.connection, "rule_set_versions"), initial);
    assert!(Arc::ptr_eq(&before, &snapshots.load()));
    fixture.append(0, "first");
    assert!(matches!(
        fixture
            .shell
            .append_precedent_rule(ChainId(1), 0, machine_rule("first")),
        Err(PreparePrecedentError::Parse { .. })
    ));
}
