//! External signal signing, authentication, source registration, and secret providers.

pub use crate::selfreg_external::crypto::{
    CreateSecrets, CryptoError, SecretKey, SecretProvider, wipe,
};
pub use crate::selfreg_external::{
    AuthTime, Error, Registry, SecretOutcome, SignError, SourceReceipt, activity, sign,
};

pub use crate::selfreg_external::auth::VerifiedSignal;
