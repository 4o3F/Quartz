use quartz_protocol::{Op, client_request::CoreRequest};
use quartz_schema::browser::BrowserKind;
use quartz_schema::browser_hosts::{
    BrowserHostConnection, BrowserHostEntry, BrowserHostRegistration, BrowserHostsStatusRequest,
    BrowserHostsStatusResponse,
};
use serde::Serialize;

fn snapshot<T: serde::de::DeserializeOwned + Serialize>(value: &serde_json::Value) {
    let decoded: T = serde_json::from_value(value.clone()).expect("typed browser_hosts wire value");
    assert_eq!(
        serde_json::to_value(decoded).expect("browser_hosts JSON"),
        *value
    );
}

#[test]
fn browser_hosts_wire_snapshots_cover_status_request_and_response() {
    let wire: serde_json::Value = serde_json::from_str(include_str!("fixtures/browser_hosts.json"))
        .expect("browser_hosts wire snapshots");
    snapshot::<BrowserHostsStatusRequest>(&wire["status_request"]);
    snapshot::<BrowserHostsStatusResponse>(&wire["status_response"]);

    assert_eq!(BrowserHostsStatusRequest::OP, Op::BrowserHostsStatus);

    let decoded: BrowserHostsStatusResponse =
        BrowserHostsStatusRequest::response(wire["status_response"].clone())
            .expect("status response");
    assert_eq!(
        decoded.hosts,
        vec![
            BrowserHostEntry {
                browser: BrowserKind::Chrome,
                registration: BrowserHostRegistration::Registered,
                connected: BrowserHostConnection::Connected,
            },
            BrowserHostEntry {
                browser: BrowserKind::Edge,
                registration: BrowserHostRegistration::NeedsRepair,
                connected: BrowserHostConnection::Disconnected,
            },
            BrowserHostEntry {
                browser: BrowserKind::Firefox,
                registration: BrowserHostRegistration::HostMissing,
                connected: BrowserHostConnection::Disconnected,
            },
        ]
    );

    assert!(
        serde_json::from_value::<BrowserHostsStatusRequest>(serde_json::json!({"extra": true}))
            .is_err()
    );
}
