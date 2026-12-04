//! Runtime, persistence, and IPC integration tests.

mod acceptance;
mod capture;
mod data;
mod query;
mod rules;
mod startup;

mod ipc_selfreg;
mod runtime;
mod selfreg;
mod title_retention;

/// Signs a fixture signal with the same canonical JSON and timestamp used by the protocol.
#[cfg(windows)]
fn sign_signal(
    op: quartz_protocol::Op,
    payload: &quartz_protocol::selfreg::ExternalSignal,
    now_ms: i64,
    key: &crate::selfreg_external::crypto::SecretKey,
) -> Result<quartz_protocol::selfreg::SignedSignal, serde_json::Error> {
    use hmac::Mac;
    let body = serde_json::to_string(payload)?;
    let value = serde_json::to_value(payload)?;
    let timestamp: quartz_protocol::selfreg::SignalTimestamp = now_ms
        .div_euclid(1000)
        .to_string()
        .try_into()
        .expect("fixture timestamp");
    let signature = quartz_domain::text::encode_hex(
        &crate::selfreg_external::auth::mac(
            key,
            op.signal_path().expect("signal operation"),
            timestamp.as_str(),
            &body,
        )
        .finalize()
        .into_bytes(),
    );
    Ok(quartz_protocol::selfreg::SignedSignal {
        source_id: serde_json::from_value(
            value.get("source_id").expect("source identity").clone(),
        )?,
        request_uuid: serde_json::from_value(
            value.get("request_uuid").expect("request identity").clone(),
        )?,
        body,
        timestamp,
        signature: signature.try_into().expect("MAC signature"),
    })
}
