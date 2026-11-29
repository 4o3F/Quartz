use super::{AUMID, CLSID};
use std::path::Path;
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_UNSUPPORTED_TYPE},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
            RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW,
        },
    },
    core::{Error, PCWSTR, Result},
};

pub(super) trait Registry {
    fn read(&mut self, path: &str, name: &str) -> Result<Option<String>>;
    fn write(&mut self, path: &str, name: &str, value: &str) -> Result<()>;
}

pub(super) fn repair(registry: &mut impl Registry, executable: &Path) -> Result<()> {
    let executable = executable
        .to_str()
        .filter(|s| !s.contains(['"', '\0']))
        .ok_or_else(|| Error::from_hresult(windows::core::HRESULT(0x80070057u32 as i32)))?;
    let app = format!(r"Software\Classes\AppUserModelId\{AUMID}");
    let server = format!(r"Software\Classes\CLSID\{CLSID}\LocalServer32");
    let command = format!("\"{executable}\" -Embedding");
    for (path, name, value) in [
        (app.as_str(), "DisplayName", "Quartz"),
        (app.as_str(), "IconUri", executable),
        (app.as_str(), "CustomActivator", CLSID),
        (server.as_str(), "", command.as_str()),
    ] {
        if registry.read(path, name)?.as_deref() != Some(value) {
            registry.write(path, name, value)?;
        }
    }
    Ok(())
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

pub(super) struct WindowsRegistry;
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: This guard owns the handle returned by RegCreateKeyExW.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}
impl Registry for WindowsRegistry {
    fn read(&mut self, path: &str, name: &str) -> Result<Option<String>> {
        let path = wide(path);
        let name = wide(name);
        let mut bytes = 0;
        // SAFETY: Both names are terminated; the first call only measures the value.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                PCWSTR(name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut bytes),
            )
        };
        if result == ERROR_FILE_NOT_FOUND || result == ERROR_UNSUPPORTED_TYPE {
            return Ok(None);
        }
        result.ok()?;
        if bytes > 65536 || bytes % 2 != 0 {
            return Err(Error::from_hresult(windows::core::HRESULT(
                0x8007000du32 as i32,
            )));
        }
        let mut buffer = vec![0u16; bytes as usize / 2];
        // SAFETY: The buffer contains the measured byte capacity and remains live for the call.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                PCWSTR(name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        }
        .ok()?;
        buffer.truncate(bytes as usize / 2);
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        String::from_utf16(&buffer)
            .map(Some)
            .map_err(|_| Error::from_hresult(windows::core::HRESULT(0x8007000du32 as i32)))
    }
    fn write(&mut self, path: &str, name: &str, value: &str) -> Result<()> {
        let path = wide(path);
        let name = wide(name);
        let mut key = HKEY::default();
        // SAFETY: Names are terminated and key receives a uniquely owned registry handle.
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            )
        }
        .ok()?;
        let key = Key(key);
        let bytes: Vec<_> = wide(value).into_iter().flat_map(u16::to_le_bytes).collect();
        // SAFETY: The key is live and bytes contains a terminated UTF-16 REG_SZ payload.
        unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&bytes)) }.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct MemoryRegistry {
        values: BTreeMap<(String, String), String>,
        writes: usize,
    }
    impl Registry for MemoryRegistry {
        fn read(&mut self, path: &str, name: &str) -> Result<Option<String>> {
            Ok(self.values.get(&(path.into(), name.into())).cloned())
        }
        fn write(&mut self, path: &str, name: &str, value: &str) -> Result<()> {
            self.writes += 1;
            self.values.insert((path.into(), name.into()), value.into());
            Ok(())
        }
    }
    #[test]
    fn registration_is_idempotent_and_repairs_moved_executable_paths() {
        let mut registry = MemoryRegistry::default();
        repair(&mut registry, Path::new(r"C:\Quartz\quartz.exe")).expect("register");
        assert_eq!(registry.writes, 4);
        repair(&mut registry, Path::new(r"C:\Quartz\quartz.exe")).expect("repeat");
        assert_eq!(registry.writes, 4);
        repair(&mut registry, Path::new(r"D:\新位置\Quartz App\quartz.exe")).expect("repair");
        assert_eq!(registry.writes, 6);
        assert!(
            registry
                .values
                .values()
                .any(|value| value == "\"D:\\新位置\\Quartz App\\quartz.exe\" -Embedding")
        );
        assert!(registry.values.values().any(|value| value == CLSID));
    }
}
