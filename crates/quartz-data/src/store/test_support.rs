//! Stored-data setup and write fault injection for integration tests.

use super::{
    Store,
    categories::ExecuteCategoryCommandError,
    rules::ExecuteRuleWritesError,
    schema::{categories, rule_sets},
};
use diesel::{ExpressionMethods, QueryDsl, RunQueryDsl, connection::SimpleConnection};
use quartz_domain::{categories::CategoryUuid, rules::RuleSetKey};

/// Writes a stored name directly so tests can exercise legacy category values.
///
/// # Errors
/// Returns the database error if the update fails.
pub fn set_category_name(
    store: &mut Store,
    uuid: &CategoryUuid,
    name: &str,
) -> Result<(), ExecuteCategoryCommandError> {
    diesel::update(categories::table.filter(categories::uuid.eq(&uuid.0)))
        .set(categories::name.eq(name))
        .execute(&mut store.writer)?;
    Ok(())
}

/// Installs a trigger that aborts revision inserts for the selected rule set.
///
/// # Errors
/// Returns the database error if the rule set is absent or the trigger cannot be created.
pub fn reject_rule_revisions(
    store: &mut Store,
    key: &RuleSetKey,
) -> Result<(), ExecuteRuleWritesError> {
    let id = rule_sets::table
        .filter(rule_sets::key.eq(key.as_str()))
        .select(rule_sets::id)
        .first::<Option<i64>>(&mut store.writer)?
        .ok_or(ExecuteRuleWritesError::MissingId)?;
    store.writer.batch_execute(&format!(
        "CREATE TRIGGER reject_rule_revision BEFORE INSERT ON rule_set_versions \
         WHEN NEW.set_id={id} BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;"
    ))?;
    Ok(())
}

/// Removes the revision-insert failure so the same request can be retried.
///
/// # Errors
/// Returns the database error if the trigger cannot be removed.
pub fn allow_rule_revisions(store: &mut Store) -> Result<(), ExecuteRuleWritesError> {
    store
        .writer
        .batch_execute("DROP TRIGGER reject_rule_revision")?;
    Ok(())
}

/// Installs a trigger that aborts settings inserts so tests can force a failed settings write.
///
/// # Errors
/// Returns the database error if the trigger cannot be created.
pub fn reject_settings_writes(
    store: &mut Store,
) -> Result<(), super::settings::AccessSettingError> {
    store.writer.batch_execute(
        "CREATE TRIGGER fail_settings BEFORE INSERT ON settings \
         BEGIN SELECT RAISE(ABORT, 'test setting failure'); END;",
    )?;
    Ok(())
}

/// Stored capture fixtures for persistence integration tests.
pub mod capture;

/// Rejects note and category inserts with a private error message for log-redaction tests.
pub fn reject_private_content_writes(
    store: &mut Store,
) -> Result<(), super::capture::ExecuteCaptureBatchError> {
    store.writer.batch_execute("CREATE TRIGGER reject_note BEFORE INSERT ON annotations BEGIN SELECT RAISE(ABORT, 'private user content'); END; CREATE TRIGGER reject_category BEFORE INSERT ON categories BEGIN SELECT RAISE(ABORT, 'private user content'); END;")?;
    Ok(())
}
/// Creates a dangling category reference to exercise stored annotation validation.
pub fn break_annotation_category(
    store: &mut Store,
) -> Result<(), super::capture::ExecuteCaptureBatchError> {
    store.writer.batch_execute("PRAGMA foreign_keys=OFF; UPDATE annotations SET category_id=9223372036854775807; PRAGMA foreign_keys=ON;")?;
    Ok(())
}
/// Removes inserted annotations before they can be reloaded by the write path.
pub fn remove_written_annotations(
    store: &mut Store,
) -> Result<(), super::capture::ExecuteCaptureBatchError> {
    store.writer.batch_execute("CREATE TRIGGER remove_written_annotation AFTER INSERT ON annotations BEGIN DELETE FROM annotations WHERE id=NEW.id; END;")?;
    Ok(())
}
/// Counts annotations after a failed write transaction.
pub fn annotation_count(
    store: &mut Store,
) -> Result<i64, super::capture::ExecuteCaptureBatchError> {
    Ok(super::schema::annotations::table
        .count()
        .get_result(&mut store.writer)?)
}

pub use super::query::test_support as query;
pub use super::rows::{IntervalsRow, WebIntervalsRow};

pub use super::data::test_support as data;

/// Fixed historical query limits used by storage fixtures independently of IPC configuration.
pub const QUERY_LIMITS: crate::query::QueryLimits = crate::query::QueryLimits {
    max_response_bytes: 1024 * 1024 - 256,
    max_rule_response_bytes: 200 * 1024,
    max_document_reference_bytes: 1024 * 1024,
};
