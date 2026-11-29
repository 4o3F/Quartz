use super::*;

#[test]
fn payload_version_is_checked_before_decoding_event_shape() {
    assert!(matches!(
        decode::<Event>(r#"{"version":2}"#),
        Err(Error::UnsupportedVersion { version: 2 })
    ));
    assert!(matches!(
        decode::<Event>(r#"{"version":1,"data":null}"#),
        Err(Error::Json { .. })
    ));
    assert!(matches!(decode::<Event>(r#"{}"#), Err(Error::Json { .. })));
}

#[test]
fn versioned_receipt_round_trips() {
    let value = vec![1_i64, 2, 3];
    assert_eq!(
        decode::<Vec<i64>>(&encode(&value).expect("encode")).expect("decode"),
        value
    );
}
