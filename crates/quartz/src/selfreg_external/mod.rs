pub(crate) mod auth;
pub(crate) mod crypto;
mod rate;
#[cfg(test)]
mod tests;

use crate::store::selfreg::{self as storage, ExternalSourceRecord};
pub(crate) use auth::{AuthTime, VerifiedSignal};
use crypto::{CryptoError, SecretProvider};
use diesel::SqliteConnection;
use quartz_domain::selfreg::signal::{RequestId, UtcMillis};
use quartz_protocol as wire;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use snafu::Snafu;
use std::collections::BTreeMap;

#[derive(Debug, Snafu)]
#[snafu(module)]
pub(crate) enum Error {
    #[snafu(display("signal_rejected"))]
    Rejected,
    #[snafu(display("signal_rate_limited"))]
    RateLimited,
    #[snafu(display("request_conflict"))]
    RequestConflict,
    #[snafu(display("request_deleted"))]
    RequestDeleted,
    #[snafu(display("version_conflict"))]
    VersionConflict { expected: u64, current: u64 },
    #[snafu(display("source generation changed"))]
    GenerationConflict { current: u64 },
    #[snafu(display("external source not found"))]
    NotFound,
    #[snafu(display("invalid external source configuration"))]
    InvalidRequest,
    #[snafu(display("source generation exhausted"))]
    VersionExhausted,
    #[snafu(display("external source storage failed"))]
    Storage { source: storage::Error },
    #[snafu(display("external source transaction failed"))]
    Database { source: diesel::result::Error },
    #[snafu(display("credential protection failed"))]
    Crypto { source: CryptoError },
}
impl From<storage::Error> for Error {
    fn from(source: storage::Error) -> Self {
        Self::Storage { source }
    }
}
impl From<diesel::result::Error> for Error {
    fn from(source: diesel::result::Error) -> Self {
        Self::Database { source }
    }
}
impl From<CryptoError> for Error {
    fn from(source: CryptoError) -> Self {
        Self::Crypto { source }
    }
}
impl Error {
    pub(crate) fn protocol_error(&self) -> wire::ProtocolError {
        use wire::ErrorKind as K;
        wire::ProtocolError::new(match self {
            Self::Rejected => K::SignalRejected,
            Self::RateLimited => K::SignalRateLimited,
            Self::RequestConflict => K::RequestConflict,
            Self::RequestDeleted => K::RequestDeleted,
            Self::VersionConflict { expected, current } => K::VersionConflict {
                expected_version: wire::selfreg::SelfregVersion(*expected),
                current_version: wire::selfreg::SelfregVersion(*current),
            },
            Self::GenerationConflict { current } => K::SelfregStale {
                current_version: wire::selfreg::SelfregVersion(*current),
            },
            Self::NotFound | Self::InvalidRequest => K::BadRequest,
            Self::VersionExhausted => K::VersionExhausted,
            Self::Storage { .. } | Self::Database { .. } | Self::Crypto { .. } => K::Internal,
        })
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SourceReceipt {
    pub source_id: wire::selfreg::ExternalSourceId,
    pub generation: wire::selfreg::ExternalSourceGeneration,
    pub receipt: wire::selfreg::SelfregReceipt,
}
#[derive(Debug)]
pub(crate) struct SecretOutcome {
    pub receipt: SourceReceipt,
    pub secret: Option<wire::selfreg::OneTimeSourceSecret>,
}
pub(crate) struct Registry<C: SecretProvider> {
    crypto: C,
    dummy: Vec<u8>,
    buckets: BTreeMap<wire::selfreg::ExternalSourceId, rate::Bucket>,
}
impl<C: SecretProvider> std::fmt::Debug for Registry<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalRegistry")
            .field("buckets", &self.buckets.len())
            .finish_non_exhaustive()
    }
}
fn uuid(value: &wire::selfreg::SelfregRequestUuid) -> RequestId {
    value.to_string().parse().expect("wire uuid is canonical")
}
fn hash(op: wire::Op, body: &impl Serialize) -> Result<String, Error> {
    let bytes = serde_json::to_vec(&serde_json::json!({"op":op,"body":body}))
        .map_err(|source| storage::Error::Json { source })?;
    Ok(quartz_domain::text::encode_hex(&Sha256::digest(bytes)))
}
fn version(connection: &mut SqliteConnection) -> Result<u64, Error> {
    u64::try_from(storage::last_event_id(connection)?).map_err(|_| Error::InvalidRequest)
}
fn check_version(
    connection: &mut SqliteConnection,
    expected: wire::selfreg::SelfregVersion,
) -> Result<(), Error> {
    let current = version(connection)?;
    if current != expected.0 {
        return Err(Error::VersionConflict {
            expected: expected.0,
            current,
        });
    }
    Ok(())
}
fn previous<T: serde::de::DeserializeOwned>(
    connection: &mut SqliteConnection,
    request: &wire::selfreg::SelfregRequestUuid,
    hash: &str,
) -> Result<Option<T>, Error> {
    let Some(previous) = storage::request(connection, &uuid(request))? else {
        return Ok(None);
    };
    if previous.hash != hash {
        return Err(Error::RequestConflict);
    }
    storage::decode(&previous.receipt)
        .map(Some)
        .map_err(|_| Error::RequestDeleted)
}
fn receipt(
    connection: &mut SqliteConnection,
    id: wire::selfreg::ExternalSourceId,
    generation: i64,
    request: wire::selfreg::SelfregRequestUuid,
    hash: &str,
    now: i64,
) -> Result<SourceReceipt, Error> {
    let value = SourceReceipt {
        source_id: id,
        generation: wire::selfreg::ExternalSourceGeneration(
            u64::try_from(generation).map_err(|_| Error::InvalidRequest)?,
        ),
        receipt: wire::selfreg::SelfregReceipt {
            request_uuid: request.clone(),
            event_ids: Vec::new(),
            state_version: wire::selfreg::SelfregVersion(version(connection)?),
        },
    };
    storage::insert_request(connection, &uuid(&request), hash, UtcMillis::new(now), None)?;
    storage::save_receipt(connection, &uuid(&request), &value)?;
    Ok(value)
}
fn load(
    connection: &mut SqliteConnection,
    id: &wire::selfreg::ExternalSourceId,
    expected: wire::selfreg::ExternalSourceGeneration,
) -> Result<ExternalSourceRecord, Error> {
    let source = storage::load_external_source(connection, &id.to_string())?
        .filter(|source| source.deleted.is_none())
        .ok_or(Error::NotFound)?;
    let current = u64::try_from(source.generation).map_err(|_| Error::InvalidRequest)?;
    if current != expected.0 {
        return Err(Error::GenerationConflict { current });
    }
    Ok(source)
}
pub(crate) fn public(source: ExternalSourceRecord) -> Result<wire::selfreg::ExternalSource, Error> {
    Ok(wire::selfreg::ExternalSource {
        id: source.uuid.parse().map_err(|_| Error::InvalidRequest)?,
        name: source.name,
        scopes: storage::decode(&source.scopes)?,
        rate: storage::decode(&source.rate)?,
        enabled: source.enabled,
        generation: wire::selfreg::ExternalSourceGeneration(
            u64::try_from(source.generation).map_err(|_| Error::InvalidRequest)?,
        ),
        created_at: source.created,
        rotated_at: source.rotated,
        last_seen: source.last_seen,
    })
}
impl<C: SecretProvider> Registry<C> {
    pub(crate) fn new(mut crypto: C) -> Result<Self, Error> {
        let key = crypto.generate()?;
        let dummy = crypto.protect(&key)?;
        Ok(Self {
            crypto,
            dummy,
            buckets: BTreeMap::new(),
        })
    }
    #[cfg(test)]
    pub(crate) fn list(
        &self,
        connection: &mut SqliteConnection,
        request: &wire::selfreg::SignalSourcesListRequest,
    ) -> Result<wire::selfreg::SignalSourcesListResponse, Error> {
        list_sources(connection, request)
    }
    pub(crate) fn create(
        &mut self,
        connection: &mut SqliteConnection,
        request: &wire::selfreg::SignalSourcesCreateRequest,
        now: i64,
    ) -> Result<SecretOutcome, Error> {
        let hash = hash(wire::Op::SignalSourcesCreate, request)?;
        connection.immediate_transaction(|connection| {
            if let Some(receipt) = previous(connection, &request.request_uuid, &hash)? {
                return Ok(SecretOutcome {
                    receipt,
                    secret: None,
                });
            }
            if request.expected_version != wire::selfreg::SELFREG_CREATE_VERSION
                || request.name.trim().is_empty()
            {
                return Err(Error::InvalidRequest);
            }
            let random = self.crypto.generate()?;
            let mut bytes = [0u8; 16];
            bytes.copy_from_slice(&random.bytes()[..16]);
            bytes[6] = (bytes[6] & 0x0f) | 0x40;
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            let id = quartz_domain::text::encode_hex(&bytes);
            let id: wire::selfreg::ExternalSourceId = format!(
                "{}-{}-{}-{}-{}",
                &id[..8],
                &id[8..12],
                &id[12..16],
                &id[16..20],
                &id[20..]
            )
            .parse()
            .expect("random uuid");
            let key = self.crypto.generate()?;
            storage::insert_external_source(
                connection,
                &ExternalSourceRecord {
                    id: 0,
                    uuid: id.to_string(),
                    name: request.name.clone(),
                    protected: Some(self.crypto.protect(&key)?),
                    generation: 1,
                    scopes: storage::encode(&request.scopes)?,
                    rate: storage::encode(&request.rate)?,
                    enabled: true,
                    created: now,
                    rotated: None,
                    last_seen: None,
                    deleted: None,
                },
            )?;
            let receipt = receipt(connection, id, 1, request.request_uuid.clone(), &hash, now)?;
            Ok(SecretOutcome {
                receipt,
                secret: Some(wire::selfreg::OneTimeSourceSecret(key.hex())),
            })
        })
    }
    pub(crate) fn update(
        &mut self,
        connection: &mut SqliteConnection,
        request: &wire::selfreg::SignalSourcesUpdateRequest,
        now: i64,
    ) -> Result<SourceReceipt, Error> {
        let hash = hash(wire::Op::SignalSourcesUpdate, request)?;
        connection.immediate_transaction(|connection| {
            if let Some(receipt) = previous(connection, &request.request_uuid, &hash)? {
                return Ok(receipt);
            }
            check_version(connection, request.expected_version)?;
            let mut source = load(connection, &request.source_id, request.expected_generation)?;
            if let Some(name) = &request.name {
                if name.trim().is_empty() {
                    return Err(Error::InvalidRequest);
                }
                source.name = name.clone();
            }
            if let Some(enabled) = request.enabled {
                source.enabled = enabled;
            }
            if let Some(scopes) = &request.scopes {
                source.scopes = storage::encode(scopes)?;
            }
            if let Some(rate) = &request.rate {
                source.rate = storage::encode(rate)?;
            }
            storage::update_external_source(connection, &source)?;
            receipt(
                connection,
                request.source_id.clone(),
                source.generation,
                request.request_uuid.clone(),
                &hash,
                now,
            )
        })
    }
    pub(crate) fn rotate(
        &mut self,
        connection: &mut SqliteConnection,
        request: &wire::selfreg::SignalSourcesRotateRequest,
        now: i64,
    ) -> Result<SecretOutcome, Error> {
        let hash = hash(wire::Op::SignalSourcesRotate, request)?;
        connection.immediate_transaction(|connection| {
            if let Some(receipt) = previous(connection, &request.request_uuid, &hash)? {
                return Ok(SecretOutcome {
                    receipt,
                    secret: None,
                });
            }
            check_version(connection, request.expected_version)?;
            let mut source = load(connection, &request.source_id, request.expected_generation)?;
            let key = self.crypto.generate()?;
            source.protected = Some(self.crypto.protect(&key)?);
            source.generation = source
                .generation
                .checked_add(1)
                .ok_or(Error::VersionExhausted)?;
            source.rotated = Some(now);
            storage::update_external_source(connection, &source)?;
            Ok(SecretOutcome {
                receipt: receipt(
                    connection,
                    request.source_id.clone(),
                    source.generation,
                    request.request_uuid.clone(),
                    &hash,
                    now,
                )?,
                secret: Some(wire::selfreg::OneTimeSourceSecret(key.hex())),
            })
        })
    }
    pub(crate) fn delete(
        &mut self,
        connection: &mut SqliteConnection,
        request: &wire::selfreg::SignalSourcesDeleteRequest,
        now: i64,
    ) -> Result<SourceReceipt, Error> {
        let hash = hash(wire::Op::SignalSourcesDelete, request)?;
        let outcome = connection.immediate_transaction(|connection| {
            if let Some(receipt) = previous(connection, &request.request_uuid, &hash)? {
                return Ok(receipt);
            }
            check_version(connection, request.expected_version)?;
            let mut source = load(connection, &request.source_id, request.expected_generation)?;
            source.enabled = false;
            source.protected = None;
            source.deleted = Some(now);
            source.name = "[deleted]".to_owned();
            source.scopes = storage::encode(&wire::selfreg::ExternalSourceScope {
                kinds: Vec::new(),
                objects: Vec::new(),
            })?;
            source.rate = "{\"version\":1,\"data\":null}".to_owned();
            source.rotated = None;
            source.last_seen = None;
            storage::update_external_source(connection, &source)?;
            receipt(
                connection,
                request.source_id.clone(),
                source.generation,
                request.request_uuid.clone(),
                &hash,
                now,
            )
        })?;
        self.buckets.remove(&request.source_id);
        Ok(outcome)
    }
    #[cfg(test)]
    pub(crate) fn heartbeat(
        &mut self,
        connection: &mut SqliteConnection,
        envelope: &wire::selfreg::SignedSignal,
        now: AuthTime,
    ) -> Result<wire::selfreg::SelfregReceipt, Error> {
        connection.immediate_transaction(|connection| {
            let verified: VerifiedSignal =
                self.verify(connection, wire::Op::SignalHeartbeat, envelope, now)?;
            if let Some(receipt) = verified.previous_receipt(connection)? {
                return Ok(receipt);
            }
            let receipt = wire::selfreg::SelfregReceipt {
                request_uuid: verified.request_uuid.clone(),
                event_ids: Vec::new(),
                state_version: wire::selfreg::SelfregVersion(version(connection)?),
            };
            verified.record(connection, &receipt)?;
            Ok(receipt)
        })
    }
}

pub(crate) fn list_sources(
    connection: &mut SqliteConnection,
    request: &wire::selfreg::SignalSourcesListRequest,
) -> Result<wire::selfreg::SignalSourcesListResponse, Error> {
    let limit = request.limit.map_or(100, |limit| limit.get().min(1000));
    let after = request.after.as_ref().map(ToString::to_string);
    let mut sources = storage::list_external_sources(connection, after.as_deref(), limit + 1)?
        .into_iter()
        .map(public)
        .collect::<Result<Vec<_>, _>>()?;
    let next = if sources.len() > limit as usize {
        sources.truncate(limit as usize);
        sources.last().map(|source| source.id.clone())
    } else {
        None
    };
    Ok(wire::selfreg::SignalSourcesListResponse {
        sources,
        next,
        version: wire::selfreg::SelfregVersion(version(connection)?),
    })
}

#[cfg(windows)]
pub(crate) type PlatformSecrets = crate::platform::windows::dpapi::WindowsSecrets;
#[cfg(all(not(windows), test))]
#[derive(Debug, Default)]
pub(crate) struct PlatformSecrets(u8);
#[cfg(all(not(windows), test))]
impl SecretProvider for PlatformSecrets {
    fn generate(&mut self) -> Result<crypto::SecretKey, CryptoError> {
        self.0 = self.0.wrapping_add(1);
        let mut key = crypto::SecretKey::empty();
        key.bytes_mut().fill(self.0);
        Ok(key)
    }
    fn protect(&self, key: &crypto::SecretKey) -> Result<Vec<u8>, CryptoError> {
        Ok(key.bytes().iter().map(|b| b ^ 0xa5).collect())
    }
    fn unprotect(&self, protected: &[u8]) -> Result<crypto::SecretKey, CryptoError> {
        if protected.len() != 32 {
            return Err(CryptoError);
        }
        let mut key = crypto::SecretKey::empty();
        for (b, p) in key.bytes_mut().iter_mut().zip(protected) {
            *b = p ^ 0xa5;
        }
        Ok(key)
    }
}
