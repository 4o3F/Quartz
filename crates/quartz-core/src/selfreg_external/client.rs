use super::{auth::mac, crypto::SecretKey};
use hmac::Mac;
use quartz_schema as wire;
use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(module)]
pub enum SignError {
    #[snafu(display("invalid signal arguments"))]
    Arguments,
    #[snafu(display("could not encode signal payload"))]
    Json { source: serde_json::Error },
    #[snafu(display("signal timestamp is outside the supported range"))]
    Clock,
}

pub fn sign(
    op: quartz_protocol::Op,
    payload: &wire::selfreg::ExternalSignal,
    now_ms: i64,
    key: &SecretKey,
) -> Result<wire::selfreg::SignedSignal, SignError> {
    let body = serde_json::to_string(payload).map_err(|source| SignError::Json { source })?;
    let (source_id, request_uuid) = match payload {
        wire::selfreg::ExternalSignal::Start {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::Reserve {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::Immediate {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::Report {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::PolicyEvidence {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::Heartbeat {
            source_id,
            request_uuid,
            ..
        } => (source_id, request_uuid),
    };
    let timestamp: wire::selfreg::SignalTimestamp = now_ms
        .div_euclid(1000)
        .to_string()
        .try_into()
        .map_err(|_| SignError::Clock)?;
    let signature = quartz_domain::text::encode_hex(
        &mac(
            key,
            op.signal_path().ok_or(SignError::Arguments)?,
            timestamp.as_str(),
            &body,
        )
        .finalize()
        .into_bytes(),
    );
    Ok(wire::selfreg::SignedSignal {
        source_id: source_id.clone(),
        request_uuid: request_uuid.clone(),
        body,
        timestamp,
        signature: signature.try_into().map_err(|_| SignError::Arguments)?,
    })
}
pub fn activity(
    state: &wire::selfreg::FocusObjectState,
) -> Option<wire::selfreg::FocusActivityRef> {
    let object = match &state.definition {
        wire::selfreg::FocusDefinitionView::Chain { definition } => &definition.id,
        wire::selfreg::FocusDefinitionView::Reservation { definition } => &definition.id,
    };
    let task = |task: &wire::selfreg::FocusTaskState| wire::selfreg::FocusActivityRef::Task {
        object: object.clone(),
        generation: state.generation,
        session_uuid: task.session_uuid.clone(),
    };
    let reservation =
        |r: &wire::selfreg::FocusReservationState| wire::selfreg::FocusActivityRef::Reservation {
            object: object.clone(),
            generation: r.generation,
            stage: r.stage,
        };
    match &state.phase {
        wire::selfreg::FocusPhase::Running { task: t } => Some(task(t)),
        wire::selfreg::FocusPhase::Waiting { reservation: r } => Some(reservation(r)),
        wire::selfreg::FocusPhase::AwaitingJudgment { active } => Some(match active {
            wire::selfreg::FocusActivity::Task { task: t } => task(t),
            wire::selfreg::FocusActivity::Reservation { reservation: r } => reservation(r),
        }),
        wire::selfreg::FocusPhase::Ready => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn activity_preserves_task_and_reservation_identity_in_every_phase() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../quartz-protocol/tests/fixtures/selfreg-responses.json"
        )))
        .expect("responses");
        for (name, active_key) in [
            ("focus_get", "task"),
            ("focus_get_reservation", "reservation"),
        ] {
            let mut state: wire::selfreg::FocusObjectState =
                serde_json::from_value(fixture[name]["state"].clone()).expect("state");
            let active = fixture[name]["state"]["phase"][active_key].clone();
            let object = fixture[name]["state"]["definition"]["definition"]["id"].clone();
            let expected = if active_key == "task" {
                json!({"kind":"task", "object":object, "generation":state.generation, "session_uuid":active["session_uuid"]})
            } else {
                json!({"kind":"reservation", "object":object, "generation":active["generation"], "stage":active["stage"]})
            };
            assert_eq!(
                serde_json::to_value(activity(&state)).expect("activity"),
                expected
            );
            state.phase = serde_json::from_value(json!({"kind":"awaiting_judgment", "active":{"kind":active_key, active_key:active}})).expect("pending phase");
            assert_eq!(
                serde_json::to_value(activity(&state)).expect("pending activity"),
                expected
            );
            state.phase = wire::selfreg::FocusPhase::Ready;
            assert!(activity(&state).is_none());
        }
    }
}
