use super::*;
use crate::store::capture::test_support::at;
use crate::store::identifiers::{ColumnName, TableName};
use crate::store::schema::{availability_intervals, intervals};
use quartz_domain::capture::*;
use quartz_domain::rules::registry::{RegistryState, RuleRegistry};
use std::collections::BTreeSet;

#[test]
fn integer_decode_errors_keep_typed_width_schema_context_and_display() {
    let context = RowContext::new(Some(7));
    let unsigned = context
        .unsigned(-1, intervals::sequence)
        .expect_err("negative unsigned ID");
    assert!(matches!(unsigned, DecodeCaptureRowError::Integer {
        target: errors::IntegerTarget::U64, field, value: -1, ..
    } if field.table == TableName::of(intervals::table)
        && field.column == ColumnName::of(intervals::sequence) && field.row_id == Some(7)));
    assert_eq!(
        unsigned.to_string(),
        "invalid integer -1 at intervals.sequence (row 7); expected u64"
    );
    let invalid_version = i64::from(u32::MAX) + 1;
    let version = context
        .policy_version(invalid_version, availability_intervals::policy_version)
        .expect_err("policy version exceeds u32");
    assert!(matches!(version, DecodeCaptureRowError::Integer {
        target: errors::IntegerTarget::U32, field, value, ..
    } if value == invalid_version
        && field.table == TableName::of(availability_intervals::table)
        && field.column == ColumnName::of(availability_intervals::policy_version)));
    assert_eq!(
        version.to_string(),
        format!(
            "invalid integer {invalid_version} at availability_intervals.policy_version (row 7); expected u32"
        )
    );
}
#[test]
fn repeated_write_loss_while_stopped_does_not_emit_recursive_recovery_batches() {
    let rules = RuleRegistry::from_state(RegistryState::default())
        .expect("rules")
        .snapshots();
    let started = CaptureCore::start(RunId::new(1), at(0)).expect("core");
    let startup_batch = started.step.batch.expect("startup batch");
    let mut core = started.core;
    let _ = core
        .step(CaptureInput {
            at: at(0),
            rules: rules.load(),
            event: CaptureEvent::Session(SessionStatus::Ready(BTreeSet::from([
                StopReason::Locked,
            ]))),
        })
        .expect("locked session");
    for _ in 0..2 {
        let loss = core
            .step(CaptureInput {
                at: at(1),
                rules: rules.load(),
                event: CaptureEvent::PersistenceGap {
                    reason: GapReason::WriteQueueOverload,
                    lost_through: at(1),
                },
            })
            .expect("bounded loss feedback");
        assert!(
            loss.writes.is_empty(),
            "loss feedback cannot depend on free queue capacity"
        );
    }
    let progress = core
        .step(CaptureInput {
            at: at(1),
            rules: rules.load(),
            event: CaptureEvent::Committed(startup_batch),
        })
        .expect("durable prefix releases capacity");
    assert!(progress.writes.iter().any(|write| matches!(write, CaptureWrite::OpenAvailability(row) if row.reason == AvailabilityReason::Stopped(StopReason::Locked))));
}
