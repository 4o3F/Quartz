#![cfg_attr(
    not(test),
    expect(dead_code, reason = "reserved for E2 external admission")
)]

use crate::selfreg_external::crypto::{CryptoError, SecretKey, SecretProvider, wipe};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{
            BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, CRYPT_INTEGER_BLOB,
            CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    },
    core::PCWSTR,
};

#[derive(Debug, Default)]
pub(crate) struct WindowsSecrets;
struct LocalBlob(CRYPT_INTEGER_BLOB);
impl LocalBlob {
    fn bytes(&self) -> Result<&[u8], CryptoError> {
        if self.0.pbData.is_null() || self.0.cbData == 0 {
            return Err(CryptoError);
        }
        // SAFETY: 该内存仅在 Windows API 成功返回后接管，长度由同一次调用提供。
        Ok(unsafe { std::slice::from_raw_parts(self.0.pbData, self.0.cbData as usize) })
    }
}
impl Drop for LocalBlob {
    fn drop(&mut self) {
        if !self.0.pbData.is_null() {
            // SAFETY: LocalBlob 独占 API 分配的内存，释放前仍可写。
            let bytes =
                unsafe { std::slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize) };
            wipe(bytes);
            // SAFETY: CryptProtectData 和 CryptUnprotectData 的输出须使用 LocalFree 释放。
            let _ = unsafe { LocalFree(Some(HLOCAL(self.0.pbData.cast()))) };
        }
    }
}
impl SecretProvider for WindowsSecrets {
    fn generate(&mut self) -> Result<SecretKey, CryptoError> {
        let mut key = SecretKey::empty();
        // SAFETY: 切片指向完整可写的密钥缓冲区；系统 RNG 模式不使用算法句柄。
        unsafe { BCryptGenRandom(None, key.bytes_mut(), BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
            .ok()
            .map_err(|_| CryptoError)?;
        Ok(key)
    }
    fn protect(&self, key: &SecretKey) -> Result<Vec<u8>, CryptoError> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: 32,
            pbData: key.bytes().as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: 输入在调用期间有效且仅被读取，所有可选输入为空；未设置 LOCAL_MACHINE。
        unsafe {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|_| CryptoError)?;
        Ok(LocalBlob(output).bytes()?.to_vec())
    }
    fn unprotect(&self, protected: &[u8]) -> Result<SecretKey, CryptoError> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(protected.len()).map_err(|_| CryptoError)?,
            pbData: protected.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: 密文切片在调用期间有效，描述输出被禁用，输出仅在成功后接管。
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|_| CryptoError)?;
        let output = LocalBlob(output);
        let bytes = output.bytes()?;
        if bytes.len() != 32 {
            return Err(CryptoError);
        }
        let mut key = SecretKey::empty();
        key.bytes_mut().copy_from_slice(bytes);
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dpapi_current_user_round_trips_random_keys_and_rejects_corruption() {
        let mut secrets = WindowsSecrets;
        let first = secrets.generate().expect("random key");
        let second = secrets.generate().expect("second key");
        assert_ne!(first.bytes(), second.bytes());
        let protected = secrets.protect(&first).expect("protect");
        assert!(!protected.windows(32).any(|window| window == first.bytes()));
        assert_eq!(
            secrets.unprotect(&protected).expect("unprotect").bytes(),
            first.bytes()
        );
        let mut corrupt = protected;
        corrupt[0] ^= 1;
        assert!(secrets.unprotect(&corrupt).is_err());
        assert!(!format!("{first:?}").contains(&first.hex()));
    }
}
