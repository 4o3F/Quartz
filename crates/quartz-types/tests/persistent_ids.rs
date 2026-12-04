use quartz_types::{ApplicationId, CategoryId, CategoryUuid, ClockSegmentId};

#[test]
fn numeric_ids_preserve_signed_json_and_debug() {
    for value in [i64::MIN, -1, 0, 1, i64::MAX] {
        let json = value.to_string();
        let app: ApplicationId = serde_json::from_str(&json).expect("application identity");
        let clock: ClockSegmentId = serde_json::from_str(&json).expect("clock identity");
        let category: CategoryId = serde_json::from_str(&json).expect("category identity");
        assert_eq!(app, ApplicationId(value));
        assert_eq!(clock, ClockSegmentId(value));
        assert_eq!(category, CategoryId(value));
        assert_eq!(
            serde_json::to_string(&app).expect("encode application"),
            json
        );
        assert_eq!(serde_json::to_string(&clock).expect("encode clock"), json);
        assert_eq!(
            serde_json::to_string(&category).expect("encode category"),
            json
        );
        assert_eq!(format!("{app:?}"), format!("ApplicationId({value})"));
        assert_eq!(format!("{clock:?}"), format!("ClockSegmentId({value})"));
        assert_eq!(format!("{category:?}"), format!("CategoryId({value})"));
    }
    for json in [
        "9223372036854775808",
        "-9223372036854775809",
        "1.0",
        "\"1\"",
        "null",
    ] {
        assert!(
            serde_json::from_str::<ApplicationId>(json).is_err(),
            "{json}"
        );
        assert!(
            serde_json::from_str::<ClockSegmentId>(json).is_err(),
            "{json}"
        );
        assert!(serde_json::from_str::<CategoryId>(json).is_err(), "{json}");
    }
}

#[test]
fn category_uuid_preserves_stored_text_and_debug() {
    for text in [
        "",
        "71f5a800-423a-4000-8000-000000000001",
        "legacy-category",
    ] {
        let json = serde_json::to_string(text).expect("encode stored category UUID");
        let uuid: CategoryUuid = serde_json::from_str(&json).expect("category UUID");
        assert_eq!(uuid, CategoryUuid(text.into()));
        assert_eq!(
            serde_json::to_string(&uuid).expect("encode category UUID"),
            json
        );
        assert_eq!(format!("{uuid:?}"), format!("CategoryUuid({text:?})"));
    }
}
