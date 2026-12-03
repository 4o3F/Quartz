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
