//! Versioned storage payload encoding and validation.
use super::Error;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const PAYLOAD_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct Envelope<T> {
    version: u32,
    data: T,
}

pub fn encode<T: Serialize>(data: &T) -> Result<String, Error> {
    Ok(serde_json::to_string(&Envelope {
        version: PAYLOAD_VERSION,
        data,
    })?)
}

pub fn decode<T: DeserializeOwned>(json: &str) -> Result<T, Error> {
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    let header: Header = serde_json::from_str(json)?;
    if header.version != PAYLOAD_VERSION {
        return Err(Error::UnsupportedVersion {
            version: header.version,
        });
    }
    match serde_json::from_str::<Envelope<T>>(json) {
        Ok(envelope) => Ok(envelope.data),
        Err(source) => {
            // Serde erases conversion error types. Inspect failed evidence values
            // to distinguish an invalid SQLite identity from other JSON errors.
            if source.is_data() {
                let envelope: Envelope<serde_json::Value> = serde_json::from_str(json)?;
                let evidence = envelope.data.pointer("/event/evidence");
                if let Some(evidence) = evidence
                    && matches!(
                        evidence.get("kind").and_then(|kind| kind.as_str()),
                        Some("fact_range" | "availability_range")
                    )
                    && ["first", "last"].into_iter().any(|field| {
                        evidence
                            .get(field)
                            .and_then(|value| value.as_u64())
                            .is_some_and(|id| quartz_domain::facts::FactId::try_from(id).is_err())
                    })
                {
                    return Err(Error::InvalidRecord);
                }
            }
            Err(Error::Json { source })
        }
    }
}
