use quartz_protocol::{Hello, Op, client_request::CoreRequest};
use quartz_schema::browser::{
    BROWSER_TITLE_MAX_UTF16_UNITS, BrowserHostHello, BrowserStateRequest, INTERNAL_BROWSER_DOMAIN,
    LOCAL_FILE_BROWSER_DOMAIN, MAX_DOMAIN_LABEL_LEN, MAX_DOMAIN_LEN,
};
use quartz_schema::status::AcceptedBody;
use serde::Serialize;

#[test]
fn browser_constants_match_shared_extension_contract() {
    let contract: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/browser_contract.json"))
            .expect("shared browser contract");
    assert_eq!(
        serde_json::json!({
            "proto_version": quartz_protocol::PROTOCOL_VERSION,
            "max_title_utf16_units": BROWSER_TITLE_MAX_UTF16_UNITS,
            "internal_domain": INTERNAL_BROWSER_DOMAIN,
            "local_file_domain": LOCAL_FILE_BROWSER_DOMAIN,
            "max_domain_len": MAX_DOMAIN_LEN,
            "max_domain_label_len": MAX_DOMAIN_LABEL_LEN,
        }),
        *contract.get("constants").expect("contract constants"),
    );
}

fn snapshot<T: serde::de::DeserializeOwned + Serialize>(value: &serde_json::Value) {
    let decoded: T = serde_json::from_value(value.clone()).expect("typed browser wire value");
    assert_eq!(serde_json::to_value(decoded).expect("browser JSON"), *value);
}

#[test]
fn browser_wire_snapshots_cover_hello_state_and_stream() {
    let wire: serde_json::Value = serde_json::from_str(include_str!("fixtures/browser.json"))
        .expect("browser wire snapshots");
    snapshot::<Hello>(&wire["core_hello"]);
    snapshot::<BrowserHostHello>(&wire["host_hello"]);
    snapshot::<BrowserStateRequest>(&wire["state_focused"]);
    snapshot::<BrowserStateRequest>(&wire["state_unfocused"]);
    snapshot::<BrowserStateRequest>(&wire["state_minimized"]);
    snapshot::<BrowserStateRequest>(&wire["state_internal"]);
    snapshot::<BrowserStateRequest>(&wire["state_local_file"]);
    snapshot::<AcceptedBody>(&wire["accepted"]);
    snapshot::<quartz_schema::status::BrowserStream>(&wire["stream"]);
    assert_eq!(BrowserStateRequest::OP, Op::BrowserState);
}
