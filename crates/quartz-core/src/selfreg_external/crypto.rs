use snafu::Snafu;
use std::{
    fmt,
    sync::atomic::{Ordering, compiler_fence},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("credential protection failed"))]
pub struct CryptoError;

pub struct SecretKey([u8; 32]);
impl SecretKey {
    pub fn from_hex(value: &str) -> Result<Self, CryptoError> {
        if value.len() != 64
            || !value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(CryptoError);
        }
        let mut key = Self::empty();
        let digit = |b: u8| {
            if b.is_ascii_digit() {
                b - b'0'
            } else {
                b - b'a' + 10
            }
        };
        for (b, pair) in key
            .bytes_mut()
            .iter_mut()
            .zip(value.as_bytes().as_chunks::<2>().0)
        {
            *b = digit(pair[0]) * 16 + digit(pair[1]);
        }
        Ok(key)
    }
    pub fn empty() -> Self {
        Self([0; 32])
    }
    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
    /// Provides the writable key buffer for random generation and decryption.
    pub fn bytes_mut(&mut self) -> &mut [u8; 32] {
        &mut self.0
    }
    pub fn hex(&self) -> String {
        quartz_domain::text::encode_hex(&self.0)
    }
}
impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey([redacted])")
    }
}
impl Drop for SecretKey {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}
pub fn wipe(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: byte 是切片内独占且有效的单字节地址。
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}
pub trait SecretProvider {
    fn generate(&mut self) -> Result<SecretKey, CryptoError>;
    fn protect(&self, key: &SecretKey) -> Result<Vec<u8>, CryptoError>;
    fn unprotect(&self, protected: &[u8]) -> Result<SecretKey, CryptoError>;
}

/// Constructs a fresh secrets provider when the external registry is first needed.
pub type CreateSecrets = Box<dyn Fn() -> Box<dyn SecretProvider + Send> + Send>;

impl<T: SecretProvider + ?Sized> SecretProvider for Box<T> {
    fn generate(&mut self) -> Result<SecretKey, CryptoError> {
        (**self).generate()
    }
    fn protect(&self, key: &SecretKey) -> Result<Vec<u8>, CryptoError> {
        (**self).protect(key)
    }
    fn unprotect(&self, protected: &[u8]) -> Result<SecretKey, CryptoError> {
        (**self).unprotect(protected)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
