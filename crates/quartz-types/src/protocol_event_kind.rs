use num_enum::{IntoPrimitive, TryFromPrimitive};
use serde::{Deserialize, Serialize};
use strum::{IntoStaticStr, VariantArray};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    IntoPrimitive,
    TryFromPrimitive,
    VariantArray,
    IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[repr(i32)]
pub enum ProtocolEventKind {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selfreg_event_codes_and_tags_preserve_stored_bytes() {
        let cases = [
            (ProtocolEventKind::ChainCreated, 1, "chain_created"),
            (ProtocolEventKind::ChainUpdated, 2, "chain_updated"),
            (ProtocolEventKind::ChainArchived, 3, "chain_archived"),
            (
                ProtocolEventKind::ReservationCreated,
                4,
                "reservation_created",
            ),
            (
                ProtocolEventKind::ReservationUpdated,
                5,
                "reservation_updated",
            ),
            (
                ProtocolEventKind::ReservationArchived,
                6,
                "reservation_archived",
            ),
            (ProtocolEventKind::SessionStarted, 7, "session_started"),
            (ProtocolEventKind::SessionCompleted, 8, "session_completed"),
            (ProtocolEventKind::SessionAbandoned, 9, "session_abandoned"),
            (ProtocolEventKind::ReservationMade, 10, "reservation_made"),
            (
                ProtocolEventKind::ReservationAdvanced,
                11,
                "reservation_advanced",
            ),
            (
                ProtocolEventKind::ReservationFulfilled,
                12,
                "reservation_fulfilled",
            ),
            (
                ProtocolEventKind::ReservationExpired,
                13,
                "reservation_expired",
            ),
            (
                ProtocolEventKind::ViolationSuspected,
                14,
                "violation_suspected",
            ),
            (ProtocolEventKind::JudgedFail, 15, "judged_fail"),
            (ProtocolEventKind::JudgedAllow, 16, "judged_allow"),
            (ProtocolEventKind::ChainReset, 17, "chain_reset"),
            (ProtocolEventKind::PolicyCreated, 18, "policy_created"),
            (ProtocolEventKind::PolicyUpdated, 19, "policy_updated"),
            (ProtocolEventKind::PolicyLit, 20, "policy_lit"),
            (
                ProtocolEventKind::PoliciesExtinguished,
                21,
                "policies_extinguished",
            ),
            (ProtocolEventKind::EvidenceRecorded, 22, "evidence_recorded"),
            (
                ProtocolEventKind::SettlementDeferred,
                23,
                "settlement_deferred",
            ),
            (ProtocolEventKind::PolicySettled, 24, "policy_settled"),
            (ProtocolEventKind::HistoryRedacted, 25, "history_redacted"),
            (
                ProtocolEventKind::PolicyStrengthened,
                26,
                "policy_strengthened",
            ),
            (ProtocolEventKind::PolicyFrozen, 27, "policy_frozen"),
            (ProtocolEventKind::PolicyUnfrozen, 28, "policy_unfrozen"),
            (
                ProtocolEventKind::PolicyStrengthReset,
                29,
                "policy_strength_reset",
            ),
            (
                ProtocolEventKind::PolicyGroupCreated,
                30,
                "policy_group_created",
            ),
            (
                ProtocolEventKind::PolicyGroupMemberFailed,
                31,
                "policy_group_member_failed",
            ),
            (
                ProtocolEventKind::PolicyGroupMemberRelit,
                32,
                "policy_group_member_relit",
            ),
        ];
        assert_eq!(cases.len(), ProtocolEventKind::VARIANTS.len());
        for (kind, code, tag) in cases {
            assert_eq!(i32::from(kind), code, "{kind:?}");
            assert_eq!(ProtocolEventKind::try_from(code), Ok(kind));
            assert_eq!(<&str>::from(kind), tag);
            let json = format!("\"{tag}\"");
            assert_eq!(
                serde_json::to_string(&kind).expect("serialize event kind"),
                json
            );
            assert_eq!(
                serde_json::from_str::<ProtocolEventKind>(&json).expect("decode event tag"),
                kind,
            );
        }
        for code in [i32::MIN, -1, 0, 33, i32::MAX] {
            assert!(ProtocolEventKind::try_from(code).is_err(), "{code}");
        }
        assert!(serde_json::from_str::<ProtocolEventKind>(r#""future""#).is_err());
    }
}
