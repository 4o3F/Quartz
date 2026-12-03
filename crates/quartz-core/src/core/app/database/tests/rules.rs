use super::Fixture;
use std::sync::Arc;

#[test]
fn privacy_edits_save_and_take_effect_without_preview() {
    let mut fixture = Fixture::new();
    let before = fixture.database.registry.snapshots().load();
    let text = Fixture::rule_text("user.privacy", "privacy", "builtin.privacy")
        + "[[rule]]\nid='hide'\nlabel='Hide'\npreset='title_hidden'\nwhen=[{field='app.exe_name',op='equals',value='secret.exe'}]\n";
    let saved = fixture
        .ipc(
            quartz_protocol::Op::RuleSetsEdit,
            serde_json::json!({"key":"user.privacy","base_version":0,"text":text}),
        )
        .expect("privacy edit saves without receipt");
    assert_eq!(
        saved["sets"],
        serde_json::json!([{"key":"user.privacy","version":1,"deleted":false}])
    );
    fixture.take_rule_publication();
    assert!(
        fixture
            ._versions
            .updates
            .has_changed()
            .expect("version publisher")
    );
    let after = fixture.database.registry.snapshots().load();
    assert_ne!(before.hashes().privacy, after.hashes().privacy);
    let mut fields = quartz_domain::rules::FieldSnapshot::default();
    fields.text.insert(
        quartz_domain::rules::Field::ExeName,
        quartz_domain::text::NfcText::new("secret.exe"),
    );
    assert_eq!(
        after.privacy().evaluate(&fields).privacy.window_title,
        quartz_domain::rules::Action::Drop
    );
}

impl Fixture {
    fn rule_digest(&mut self) -> quartz_protocol::query::QueryVersions {
        crate::rules::read::ReadInputs {
            snapshot: self.database.registry.snapshots().load(),
            metadata_version: self.database.store.rule_read_metadata().expect("metadata"),
        }
        .versions()
    }
    fn assert_rule_failure(
        &mut self,
        op: quartz_protocol::Op,
        body: serde_json::Value,
        kind: quartz_protocol::ErrorKind,
    ) {
        let snapshot = self.database.registry.snapshots().load();
        let stored = self
            .database
            .store
            .rule_sets()
            .load()
            .expect("stored rules");
        let digest = self.rule_digest();
        assert_eq!(
            self.ipc(op, body).expect_err("rejected mutation").kind,
            kind
        );
        assert!(Arc::ptr_eq(
            &snapshot,
            &self.database.registry.snapshots().load()
        ));
        let after = self
            .database
            .store
            .rule_sets()
            .load()
            .expect("unchanged rules");
        assert_eq!(after.sets.len(), stored.sets.len());
        for (key, before) in stored.sets {
            let after = &after.sets[&key];
            assert_eq!(after.current.set, before.current.set);
            assert_eq!(after.current.version, before.current.version);
            assert_eq!(after.current.enabled, before.current.enabled);
            assert_eq!(after.current.sibling_order, before.current.sibling_order);
            assert_eq!(after.deletion, before.deletion);
            assert_eq!(after.versions, before.versions);
        }
        assert_eq!(self.rule_digest(), digest);
        assert!(self._feedback.is_empty());
        assert!(!self._versions.updates.has_changed().expect("publisher"));
    }
    fn save_rule(&mut self, key: &str, kind: &str, parent: &str) {
        self.ipc(
            quartz_protocol::Op::RuleSetsEdit,
            serde_json::json!({"key":key,"base_version":0,"text":Self::rule_text(key,kind,parent)}),
        )
        .expect("save set");
        self.take_rule_publication();
        self._versions.updates.borrow_and_update();
    }
}
#[test]
fn failed_rule_transactions_roll_back_and_publish_nothing() {
    use diesel::{Connection, connection::SimpleConnection};
    use quartz_protocol::{ErrorKind, Op};
    let mut fixture = Fixture::new();
    fixture.save_rule("user.a", "classification", "builtin.classification");
    fixture.subscribe_category_day();
    let path = fixture._directory.path().join("quartz.db");
    let mut connection =
        diesel::sqlite::SqliteConnection::establish(path.to_str().expect("database path"))
            .expect("isolated connection");
    connection.batch_execute("CREATE TRIGGER reject_rule_revision BEFORE INSERT ON rule_set_versions WHEN NEW.set_id=(SELECT id FROM rule_sets WHERE key='user.a') BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;").expect("fail revision insert");
    fixture.assert_rule_failure(
        Op::RuleSetsSetEnabled,
        serde_json::json!({"key":"user.a","base_version":1,"enabled":false}),
        ErrorKind::Internal,
    );
    connection
        .batch_execute("DROP TRIGGER reject_rule_revision")
        .expect("restore writes");
    fixture
        .ipc(
            Op::RuleSetsSetEnabled,
            serde_json::json!({"key":"user.a","base_version":1,"enabled":false}),
        )
        .expect("retry uncommitted request");
    fixture.take_rule_publication();
}
#[test]
fn classification_commits_publish_once_and_toggle_effective_subtrees() {
    use quartz_domain::rules::{Field, FieldSnapshot};
    use quartz_protocol::Op;
    let mut fixture = Fixture::new();
    fixture.save_rule("user.parent", "classification", "builtin.classification");
    let text = Fixture::rule_text("user.child", "classification", "user.parent")
        + "[[rule]]\nid='test'\nlabel='Test'\ncategory='builtin:learning'\nwhen=[{field='app.exe_name',op='equals',value='test.exe'}]\n";
    fixture.subscribe_category_day();
    let before = fixture.database.registry.snapshots().load();
    fixture
        .ipc(
            Op::RuleSetsEdit,
            serde_json::json!({"key":"user.child","base_version":0,"text":text}),
        )
        .expect("child classification");
    fixture.take_rule_publication();
    fixture.assert_category_publication();
    let snapshot = fixture.database.registry.snapshots().load();
    assert_ne!(snapshot.epoch(), before.epoch());
    assert_eq!(
        fixture
            .database
            .store
            .rule_sets()
            .load()
            .expect("commit visible")
            .sets[&"user.child".parse().expect("key")]
            .current
            .version,
        1
    );
    let fields = FieldSnapshot {
        text: std::collections::BTreeMap::from([(
            Field::ExeName,
            quartz_domain::text::NfcText::new("test.exe"),
        )]),
        domain: None,
    };
    assert!(snapshot.classification().classify(&fields).is_some());
    fixture
        .ipc(
            Op::RuleSetsSetEnabled,
            serde_json::json!({"key":"user.parent","base_version":1,"enabled":false}),
        )
        .expect("disable parent");
    fixture.take_rule_publication();
    fixture.assert_category_publication();
    assert!(
        fixture
            .database
            .registry
            .snapshots()
            .load()
            .classification()
            .classify(&fields)
            .is_none()
    );
    fixture
        .ipc(
            Op::RuleSetsSetEnabled,
            serde_json::json!({"key":"user.parent","base_version":2,"enabled":true}),
        )
        .expect("enable parent");
    fixture.take_rule_publication();
    fixture.assert_category_publication();
    assert!(
        fixture
            .database
            .registry
            .snapshots()
            .load()
            .classification()
            .classify(&fields)
            .is_some()
    );
}

#[test]
fn invalid_rule_text_returns_bounded_structured_diagnostics_without_publishing() {
    use crate::rules::MAX_RULE_RESPONSE_BYTES;
    use quartz_protocol::{ErrorKind, Op, rules::MAX_RULE_DIAGNOSTICS};
    let mut fixture = Fixture::new();
    let snapshot = fixture.database.registry.snapshots().load();
    let mut text = Fixture::rule_text("user.invalid", "classification", "builtin.classification");
    for index in 0..=MAX_RULE_DIAGNOSTICS {
        text.push_str(&format!("[[rule]]\nid='rule{index}'\nlabel='Rule'\ncategory='builtin:learning'\nwhen=[{{field='unavailable',op='equals',value='fixture-private-marker'}}]\n"));
    }
    let error = fixture
        .ipc(
            Op::RuleSetsEdit,
            serde_json::json!({"key":"user.invalid","base_version":0,"text":text}),
        )
        .expect_err("invalid fields");
    let wire = serde_json::to_vec(&error).expect("error frame");
    assert!(wire.len() <= MAX_RULE_RESPONSE_BYTES);
    assert!(
        !String::from_utf8(wire)
            .expect("JSON")
            .contains("fixture-private-marker")
    );
    let ErrorKind::RuleValidationFailed {
        diagnostics,
        truncated,
    } = error.kind
    else {
        panic!("structured diagnostics required")
    };
    assert_eq!(diagnostics.len(), MAX_RULE_DIAGNOSTICS);
    assert!(truncated);
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code == "E-RULE-FIELD"
                && diagnostic.location.is_some()
                && diagnostic.params.is_empty())
    );
    assert!(Arc::ptr_eq(
        &snapshot,
        &fixture.database.registry.snapshots().load()
    ));
    assert!(fixture._feedback.is_empty());
}
