//! Start with Windows, through the per-user `Run` registry key.
//!
//! Windows' own Startup apps page (in Settings and Task Manager) turns an
//! entry off by writing a flag under `StartupApproved` instead of removing
//! the `Run` value. Both are read, so the tray menu agrees with Windows, and
//! turning it on again clears that flag.

use windows::Win32::Foundation::{E_FAIL, ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::core::{Error, HSTRING, Result};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE: &str = "FloatingIsland";

/// Where the entry lives; tests point this at a scratch key.
struct Keys {
    run: HSTRING,
    approved: HSTRING,
    value: HSTRING,
}

impl Keys {
    fn system() -> Self {
        Self {
            run: RUN.into(),
            approved: APPROVED.into(),
            value: VALUE.into(),
        }
    }
}

/// Whether the island starts with Windows.
pub fn is_enabled() -> bool {
    is_enabled_in(&Keys::system())
}

/// Turns starting with Windows on (for this executable) or off.
pub fn set_enabled(on: bool) -> Result<()> {
    let exe = std::env::current_exe().map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    set_enabled_in(&Keys::system(), on, &format!("\"{}\"", exe.display()))
}

fn is_enabled_in(keys: &Keys) -> bool {
    // SAFETY: size-only query of a value under HKCU.
    let exists = unsafe {
        let mut size = 0u32;
        RegGetValueW(
            HKEY_CURRENT_USER,
            &keys.run,
            &keys.value,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    }
    .is_ok();
    exists && approved(read_binary(&keys.approved, &keys.value).as_deref())
}

fn set_enabled_in(keys: &Keys, on: bool, command: &str) -> Result<()> {
    if on {
        let data: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
        // SAFETY: `data` is a NUL-terminated UTF-16 string of the given size.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &keys.run,
                &keys.value,
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        }
        .ok()?;
    } else {
        delete(&keys.run, &keys.value)?;
    }
    // Clears "disabled" from Windows' Startup apps page, or a stale flag.
    delete(&keys.approved, &keys.value)
}

/// Deletes a value; a value that doesn't exist is not an error.
fn delete(key: &HSTRING, value: &HSTRING) -> Result<()> {
    // SAFETY: deletes one value under HKCU.
    let result: WIN32_ERROR = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, value) };
    if result == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        result.ok()
    }
}

/// Reads a binary value, or `None` if it doesn't exist.
fn read_binary(key: &HSTRING, value: &HSTRING) -> Option<Vec<u8>> {
    // SAFETY: first asks for the size, then reads into a buffer of that size.
    unsafe {
        let mut size = 0u32;
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        )
        .ok()
        .ok()?;
        let mut data = vec![0u8; size as usize];
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
        data.truncate(size as usize);
        Some(data)
    }
}

/// `StartupApproved` flags start with an even byte when the entry is on and
/// an odd one when the user turned it off. No flag means on.
fn approved(flag: Option<&[u8]>) -> bool {
    flag.and_then(|bytes| bytes.first())
        .is_none_or(|first| first % 2 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    #[test]
    fn approved_flag() {
        assert!(approved(None));
        assert!(approved(Some(&[])));
        assert!(approved(Some(&[2, 0, 0, 0])));
        assert!(!approved(Some(&[3, 0, 0, 0])));
    }

    #[test]
    fn round_trip_in_a_scratch_key() {
        let root = format!(r"Software\FloatingIslandTest-{}", std::process::id());
        let keys = Keys {
            run: format!(r"{root}\Run").into(),
            approved: format!(r"{root}\Approved").into(),
            value: VALUE.into(),
        };
        // Deletes the scratch key even if an assertion fails.
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                // SAFETY: deletes only the scratch key made by this test.
                unsafe {
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0));
                }
            }
        }
        let _cleanup = Cleanup(root.clone());

        assert!(!is_enabled_in(&keys));
        set_enabled_in(&keys, true, r#""C:\app.exe""#).unwrap();
        assert!(is_enabled_in(&keys));

        // The user turns it off in Windows' Startup apps page.
        let off = [3u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        // SAFETY: writes a small binary value under the scratch key.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &keys.approved,
                &keys.value,
                REG_BINARY.0,
                Some(off.as_ptr().cast()),
                off.len() as u32,
            )
        }
        .ok()
        .unwrap();
        assert!(!is_enabled_in(&keys));

        // Turning it on from the tray clears that flag.
        set_enabled_in(&keys, true, r#""C:\app.exe""#).unwrap();
        assert!(is_enabled_in(&keys));

        set_enabled_in(&keys, false, "").unwrap();
        assert!(!is_enabled_in(&keys));
        // Turning off twice is fine.
        set_enabled_in(&keys, false, "").unwrap();
    }
}
