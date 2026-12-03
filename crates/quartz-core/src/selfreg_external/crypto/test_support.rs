//! Deterministic secrets for core runtime tests.
use super::{CryptoError, SecretKey, SecretProvider};

#[derive(Debug, Default)]
pub struct FakeSecrets(u8);
impl SecretProvider for FakeSecrets {
    fn generate(&mut self) -> Result<SecretKey, CryptoError> {
        self.0 = self.0.wrapping_add(1);
        let mut key = SecretKey::empty();
        key.bytes_mut().fill(self.0);
        Ok(key)
    }
    fn protect(&self, key: &SecretKey) -> Result<Vec<u8>, CryptoError> {
        Ok(key.bytes().iter().map(|byte| byte ^ 0xa5).collect())
    }
    fn unprotect(&self, protected: &[u8]) -> Result<SecretKey, CryptoError> {
        if protected.len() != 32 {
            return Err(CryptoError);
        }
        let mut key = SecretKey::empty();
        for (byte, protected) in key.bytes_mut().iter_mut().zip(protected) {
            *byte = protected ^ 0xa5;
        }
        Ok(key)
    }
}
