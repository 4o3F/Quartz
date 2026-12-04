use super::*;
use crate::selfreg::{ctdp, rsip};

#[derive(Serialize, Deserialize)]
struct StoredPayload<T> {
    version: u32,
    data: StoredProtocolEvent<T>,
}

#[derive(Serialize, Deserialize)]
struct StoredProtocolEvent<T> {
    protocol: String,
    event: T,
}

#[test]
fn stored_ctdp_event_with_logical_day_round_trips_byte_identically() {
    let stored = r#"{"version":1,"data":{"protocol":"ctdp","event":{"kind":"chain_archived","metadata":{"object":"10000000-0000-0000-0000-000000000001","context":{"at":1709164800000,"logical_day":{"date":"2024-02-29","start":1709164800000,"end":1709251200000}},"request_uuid":"20000000-0000-0000-0000-000000000001","source":{"kind":"user"},"signal_at":null,"configuration_version":2}}}}"#;
    let event: StoredPayload<ctdp::Event> =
        serde_json::from_str(stored).expect("decode stored CTDP event");
    assert_eq!(
        event.data.event.metadata().context.logical_day.date,
        Date::new(2024, 2, 29).expect("leap day")
    );
    assert_eq!(
        serde_json::to_vec(&event).expect("encode CTDP event"),
        stored.as_bytes()
    );
}

#[test]
fn stored_rsip_event_with_two_logical_days_round_trips_byte_identically() {
    let stored = r#"{"version":1,"data":{"protocol":"rsip","event":{"kind":"settlement_deferred","metadata":{"object":"30000000-0000-0000-0000-000000000001","context":{"at":1709251200000,"logical_day":{"date":"2024-03-01","start":1709251200000,"end":1709337600000}},"request_uuid":"40000000-0000-0000-0000-000000000001","source":{"kind":"user"},"signal_at":null,"configuration_version":2,"generation":1,"state_version":3},"day":{"date":"2024-02-29","start":1709164800000,"end":1709251200000}}}}"#;
    let event: StoredPayload<rsip::Event> =
        serde_json::from_str(stored).expect("decode stored RSIP event");
    let rsip::Event::SettlementDeferred { metadata, day } = &event.data.event else {
        panic!("expected stored settlement");
    };
    assert!(day.date < metadata.common.context.logical_day.date);
    assert_eq!(
        serde_json::to_vec(&event).expect("encode RSIP event"),
        stored.as_bytes()
    );
}

#[test]
fn logical_day_rejects_invalid_calendar_dates_during_deserialization() {
    for date in ["1970-02-30", "2023-02-29", "2024-13-01", "not-a-date"] {
        let stored = format!(r#"{{"date":"{date}","start":0,"end":86400000}}"#);
        assert!(
            serde_json::from_str::<LogicalDay>(&stored).is_err(),
            "date {date}"
        );
    }
}

#[test]
fn context_validates_half_open_boundaries_and_protocol_error_categories() {
    let mut context = Context {
        at: UtcMillis::new(10),
        logical_day: LogicalDay {
            date: Date::new(1970, 1, 1).expect("date"),
            start: UtcMillis::new(10),
            end: UtcMillis::new(20),
        },
    };
    assert_eq!(context.validate(), Ok(()));
    context.at = UtcMillis::new(19);
    assert_eq!(context.validate(), Ok(()));
    for at in [9, 20] {
        context.at = UtcMillis::new(at);
        assert_eq!(context.validate(), Err(ValidationError::InvalidContext));
    }
    for end in [9, 10] {
        context.logical_day.end = UtcMillis::new(end);
        assert_eq!(context.validate(), Err(ValidationError::InvalidLogicalDay));
        assert_eq!(
            context.validate().map_err(ctdp::Error::from),
            Err(ctdp::Error::Event {
                source: crate::selfreg::ctdp::EventError::InvalidContext
            })
        );
        assert_eq!(
            context.validate().map_err(rsip::Error::from),
            Err(rsip::Error::InvalidLogicalDay)
        );
    }
}
