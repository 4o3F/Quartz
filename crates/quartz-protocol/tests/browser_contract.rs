use quartz_protocol::{
    BROWSER_MAX_FRAME_LEN, Envelope, Op, RequestId, decode_json, encode_json_with_limit,
};
use quartz_schema::browser::{BrowserHostHello, BrowserStateRequest};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

#[derive(Deserialize)]
struct Contract {
    messages: Vec<ContractMessage>,
}

#[derive(Deserialize)]
struct ContractMessage {
    name: String,
    id: RequestId,
    op: String,
    body_json: String,
    json: String,
}

fn assert_body_encoding<T: DeserializeOwned + Serialize>(body: Value, vector: &ContractMessage) {
    let body: T = serde_json::from_value(body).expect("typed extension body");
    let encoded =
        encode_json_with_limit(&body, BROWSER_MAX_FRAME_LEN).expect("encode browser body");
    assert_eq!(
        decode_json::<Value>(&encoded).expect("encoded browser body JSON"),
        serde_json::from_str::<Value>(&vector.body_json).expect("fixture body JSON"),
        "{} body fields",
        vector.name,
    );
}

#[test]
fn browser_messages_match_shared_extension_contract() {
    let contract: Contract = serde_json::from_str(include_str!("fixtures/browser_contract.json"))
        .expect("shared browser contract");
    for vector in contract.messages {
        let wire: Value = serde_json::from_str(&vector.json).expect("fixture request JSON");
        assert_eq!(wire.get("t").expect("request discriminator"), "req");
        assert_eq!(
            wire.get("op").expect("request operation"),
            vector.op.as_str(),
        );
        let envelope: Envelope = decode_json(vector.json.as_bytes()).expect("extension envelope");
        let Envelope::Request(request) = &envelope else {
            panic!("{} must be a request", vector.name);
        };
        assert_eq!(request.id, vector.id, "{} request ID", vector.name);
        match vector.op.as_str() {
            // browser.hello is translated by quartz-host before reaching core.
            "browser.hello" => {
                assert_body_encoding::<BrowserHostHello>(request.body.clone(), &vector);
            }
            "browser.state" => {
                assert_eq!(request.op, Op::BrowserState);
                assert_body_encoding::<BrowserStateRequest>(request.body.clone(), &vector);
                let encoded = encode_json_with_limit(&envelope, BROWSER_MAX_FRAME_LEN)
                    .expect("encode browser request");
                assert_eq!(
                    decode_json::<Value>(&encoded).expect("encoded request JSON"),
                    wire,
                    "{} envelope fields",
                    vector.name,
                );
            }
            other => panic!("unknown contract operation: {other}"),
        }
    }
}
