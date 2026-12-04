use super::crypto::SecretKey;
#[cfg(any(test, feature = "test-support"))]
use super::uuid;
use super::{Error, Registry, SecretProvider, storage};
use hmac::{Hmac, KeyInit, Mac};
use quartz_domain::capture::MonoInstant;
#[cfg(any(test, feature = "test-support"))]
use quartz_domain::selfreg::signal::UtcMillis;
use quartz_schema as wire;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy)]
pub struct AuthTime {
    pub utc_ms: i64,
    pub mono: MonoInstant,
}
#[derive(Clone)]
pub struct VerifiedSignal {
    payload: wire::selfreg::ExternalSignal,
    pub(super) request_uuid: wire::selfreg::SelfregRequestUuid,
    hash: String,
    source_uuid: wire::selfreg::ExternalSourceId,
    source_id: i64,
    generation: i64,
    accepted_at: i64,
}
impl std::fmt::Debug for VerifiedSignal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerifiedSignal")
            .field("request_uuid", &self.request_uuid)
            .finish_non_exhaustive()
    }
}
impl VerifiedSignal {
    pub(crate) fn source(&self) -> quartz_domain::selfreg::signal::SignalSource {
        quartz_domain::selfreg::signal::SignalSource::External(self.source_uuid.0.clone().into())
    }
    pub(crate) fn request_uuid(&self) -> &wire::selfreg::SelfregRequestUuid {
        &self.request_uuid
    }
    pub(crate) fn hash(&self) -> &str {
        &self.hash
    }
    pub(crate) fn touch(&self, connection: &mut storage::SelfregTx<'_>) -> Result<(), Error> {
        connection.touch_external_source(self.source_id, self.accepted_at)?;
        Ok(())
    }
    pub(crate) fn validate(&self, connection: &mut storage::SelfregTx<'_>) -> Result<(), Error> {
        let source = connection
            .load_external_source(&self.source_uuid.to_string())?
            .filter(|source| {
                source.enabled && source.deleted.is_none() && source.generation == self.generation
            })
            .ok_or(Error::Rejected)?;
        let scopes: wire::selfreg::ExternalSourceScope =
            storage::decode(&source.scopes).map_err(|_| Error::Rejected)?;
        if !scopes.kinds.contains(&self.payload.signal_kind())
            || scope(&self.payload).is_some_and(|object| !scopes.objects.contains(object))
        {
            return Err(Error::Rejected);
        }
        Ok(())
    }
    pub(crate) fn expected_version(&self) -> wire::selfreg::SelfregVersion {
        match &self.payload {
            wire::selfreg::ExternalSignal::Start {
                expected_version, ..
            }
            | wire::selfreg::ExternalSignal::Reserve {
                expected_version, ..
            }
            | wire::selfreg::ExternalSignal::Immediate {
                expected_version, ..
            }
            | wire::selfreg::ExternalSignal::Report {
                expected_version, ..
            }
            | wire::selfreg::ExternalSignal::PolicyEvidence {
                expected_version, ..
            }
            | wire::selfreg::ExternalSignal::Heartbeat {
                expected_version, ..
            } => *expected_version,
        }
    }
    pub(crate) fn payload(&self) -> &wire::selfreg::ExternalSignal {
        &self.payload
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn previous_receipt(
        &self,
        connection: &mut storage::SelfregTx<'_>,
    ) -> Result<Option<wire::selfreg::SelfregReceipt>, Error> {
        super::previous(connection, &self.request_uuid, &self.hash)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn record(
        &self,
        connection: &mut storage::SelfregTx<'_>,
        receipt: &wire::selfreg::SelfregReceipt,
    ) -> Result<(), Error> {
        if receipt.request_uuid != self.request_uuid {
            return Err(Error::InvalidRequest);
        }
        let source = connection
            .load_external_source(&self.source_uuid.to_string())?
            .filter(|source| {
                source.enabled && source.deleted.is_none() && source.generation == self.generation
            })
            .ok_or(Error::Rejected)?;
        let scopes: wire::selfreg::ExternalSourceScope =
            storage::decode(&source.scopes).map_err(|_| Error::Rejected)?;
        if !scopes.kinds.contains(&self.payload.signal_kind())
            || scope(&self.payload).is_some_and(|object| !scopes.objects.contains(object))
        {
            return Err(Error::Rejected);
        }
        connection.insert_request(
            &uuid(&self.request_uuid),
            &self.hash,
            UtcMillis::new(self.accepted_at),
            Some(self.source_id),
        )?;
        connection.save_receipt(&uuid(&self.request_uuid), receipt)?;
        connection.touch_external_source(self.source_id, self.accepted_at)?;
        Ok(())
    }
}
#[derive(Deserialize)]
struct Identity<'a> {
    source_id: &'a str,
    request_uuid: &'a str,
}
pub fn mac(key: &SecretKey, path: &str, timestamp: &str, body: &str) -> Hmac<Sha256> {
    let mut padded = hmac::digest::Key::<Hmac<Sha256>>::default();
    padded[..32].copy_from_slice(key.bytes());
    let mut mac = Hmac::<Sha256>::new(&padded);
    super::crypto::wipe(&mut padded);
    for part in [
        b"POST\n".as_slice(),
        path.as_bytes(),
        b"\n",
        timestamp.as_bytes(),
        b"\n",
        body.as_bytes(),
    ] {
        mac.update(part);
    }
    mac
}
fn signature(value: &wire::selfreg::SignalSignature) -> [u8; 32] {
    fn nibble(value: u8) -> u8 {
        if value.is_ascii_digit() {
            value - b'0'
        } else {
            value - b'a' + 10
        }
    }
    let mut result = [0; 32];
    for (result, pair) in result
        .iter_mut()
        .zip(value.as_str().as_bytes().as_chunks::<2>().0)
    {
        *result = (nibble(pair[0]) << 4) | nibble(pair[1]);
    }
    result
}
fn scope(payload: &wire::selfreg::ExternalSignal) -> Option<&wire::selfreg::ProtocolObjectId> {
    match payload {
        wire::selfreg::ExternalSignal::Start { object, .. }
        | wire::selfreg::ExternalSignal::Reserve { object, .. }
        | wire::selfreg::ExternalSignal::Immediate { object, .. }
        | wire::selfreg::ExternalSignal::Report { object, .. }
        | wire::selfreg::ExternalSignal::PolicyEvidence { object, .. } => Some(object),
        wire::selfreg::ExternalSignal::Heartbeat { .. } => None,
    }
}
fn matches_op(payload: &wire::selfreg::ExternalSignal, op: quartz_protocol::Op) -> bool {
    matches!(
        (payload, op),
        (
            wire::selfreg::ExternalSignal::Start { .. },
            quartz_protocol::Op::SignalStart
        ) | (
            wire::selfreg::ExternalSignal::Reserve { .. },
            quartz_protocol::Op::SignalReserve
        ) | (
            wire::selfreg::ExternalSignal::Immediate { .. },
            quartz_protocol::Op::SignalImmediate
        ) | (
            wire::selfreg::ExternalSignal::Report { .. },
            quartz_protocol::Op::SignalReport
        ) | (
            wire::selfreg::ExternalSignal::PolicyEvidence { .. },
            quartz_protocol::Op::SignalPolicyEvidence
        ) | (
            wire::selfreg::ExternalSignal::Heartbeat { .. },
            quartz_protocol::Op::SignalHeartbeat
        )
    )
}
struct FrameBudget(usize);
impl std::io::Write for FrameBudget {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        if self.0 > quartz_protocol::MAX_FRAME_LEN - 128 {
            return Err(std::io::Error::other("signal frame exceeds limit"));
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl<C: SecretProvider> Registry<C> {
    pub fn verify(
        &mut self,
        connection: &mut storage::read::SelfregRead<'_>,
        op: quartz_protocol::Op,
        envelope: &wire::selfreg::SignedSignal,
        now: AuthTime,
    ) -> Result<VerifiedSignal, Error> {
        if envelope.body.len() > quartz_protocol::MAX_FRAME_LEN
            || serde_json::to_writer(FrameBudget(0), envelope).is_err()
        {
            return Err(Error::Rejected);
        }
        let path = op.signal_path().ok_or(Error::Rejected)?;
        let skew = i128::from(now.utc_ms) - i128::from(envelope.timestamp.unix_seconds()) * 1000;
        if skew.abs() > 300_000 {
            return Err(Error::Rejected);
        }
        let source = connection
            .load_external_source(&envelope.source_id.to_string())
            .map_err(|_| Error::Rejected)?;
        let protected = source
            .as_ref()
            .and_then(|source| source.protected.as_deref())
            .unwrap_or(&self.dummy);
        let key = self
            .crypto
            .unprotect(protected)
            .map_err(|_| Error::Rejected)?;
        mac(&key, path, envelope.timestamp.as_str(), &envelope.body)
            .verify_slice(&signature(&envelope.signature))
            .map_err(|_| Error::Rejected)?;
        let source = source
            .filter(|source| source.enabled && source.deleted.is_none())
            .ok_or(Error::Rejected)?;
        let identity: Identity<'_> =
            serde_json::from_str(&envelope.body).map_err(|_| Error::Rejected)?;
        if identity.source_id != envelope.source_id.to_string()
            || identity.request_uuid != envelope.request_uuid.to_string()
        {
            return Err(Error::Rejected);
        }
        let payload: wire::selfreg::ExternalSignal =
            serde_json::from_str(&envelope.body).map_err(|_| Error::Rejected)?;
        if !matches_op(&payload, op) {
            return Err(Error::Rejected);
        }
        if let wire::selfreg::ExternalSignal::Report { object, target, .. } = &payload {
            let (wire::selfreg::FocusActivityRef::Task { object: target, .. }
            | wire::selfreg::FocusActivityRef::Reservation { object: target, .. }) = target;
            if object != target {
                return Err(Error::Rejected);
            }
        }
        let scopes: wire::selfreg::ExternalSourceScope =
            storage::decode(&source.scopes).map_err(|_| Error::Rejected)?;
        if !scopes.kinds.contains(&payload.signal_kind())
            || scope(&payload).is_some_and(|object| !scopes.objects.contains(object))
        {
            return Err(Error::Rejected);
        }
        let rate: wire::selfreg::ExternalSourceRate =
            storage::decode(&source.rate).map_err(|_| Error::Rejected)?;
        if !self
            .buckets
            .entry(envelope.source_id.clone())
            .or_insert_with(|| super::rate::Bucket::new(rate.clone(), now.mono.get()))
            .admits(&rate, now.mono.get())
        {
            return Err(Error::RateLimited);
        }
        let bytes = serde_json::to_vec(&serde_json::json!({"op":op,"body":payload}))
            .map_err(|_| Error::Rejected)?;
        let hash = quartz_domain::text::encode_hex(&Sha256::digest(bytes));
        Ok(VerifiedSignal {
            payload,
            request_uuid: envelope.request_uuid.clone(),
            hash,
            source_uuid: envelope.source_id.clone(),
            source_id: source.id,
            generation: source.generation,
            accepted_at: now.utc_ms,
        })
    }
}
