//! Secrets in the operating system's own store, never in a file of ours.
//!
//! A secret is a small blob found by `(service, account)`. macOS keeps it in the login
//! Keychain; Windows keeps it in Credential Manager as a generic credential named
//! `service/account`, readable only by the signed-in user.

use anyhow::Result;

/// The saved secret, or None when there is none (or the store refuses to give it).
pub fn get(service: &str, account: &str) -> Option<Vec<u8>> {
    imp::get(service, account)
}

/// Is a secret saved? Never loads it, so macOS has nothing to ask about: for anything that only shows
/// "a key is saved", such as the Settings page, which looks every few seconds.
pub fn exists(service: &str, account: &str) -> bool {
    imp::exists(service, account)
}

/// Save (or replace) a secret.
pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<()> {
    imp::set(service, account, secret)
}

/// Forget a secret. Not having one is not an error.
pub fn delete(service: &str, account: &str) {
    imp::delete(service, account)
}

/// Remove every credential under our service, including dynamically named connector
/// tokens (connector/<id>/<NAME>), even when their database row has already gone.
pub fn wipe_all() -> Result<()> {
    imp::wipe_service("Marsmelo")
}

/// The secret as text.
pub fn get_string(service: &str, account: &str) -> Option<String> {
    get(service, account).and_then(|b| String::from_utf8(b).ok())
}

/// What the Windows credential target for a secret is called ("Marsmelo/remote-pairing").
/// Pure, so it is testable on every OS.
pub fn target_name(service: &str, account: &str) -> String {
    format!("{service}/{account}")
}

/// Windows Credential Manager refuses blobs over 2560 bytes (5 * 512).
pub const WINDOWS_MAX_BLOB: usize = 2560;

#[cfg(target_os = "macos")]
mod imp {
    use anyhow::{Result, anyhow};

    pub fn get(service: &str, account: &str) -> Option<Vec<u8>> {
        security_framework::passwords::get_generic_password(service, account).ok()
    }

    pub fn exists(service: &str, account: &str) -> bool {
        use security_framework::item::{ItemClass, ItemSearchOptions};
        // Attributes only: reading them is not guarded, reading the password is.
        ItemSearchOptions::new().class(ItemClass::generic_password()).service(service).account(account).load_attributes(true).search().is_ok_and(|v| !v.is_empty())
    }

    pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<()> {
        security_framework::passwords::set_generic_password(service, account, secret)
            .map_err(|e| anyhow!("could not save it in the Keychain: {e}"))
    }

    pub fn wipe_service(service: &str) -> Result<()> {
        use security_framework::item::{ItemClass, ItemSearchOptions};
        // SecItemDelete matches the entire service without loading any password data.
        match ItemSearchOptions::new().class(ItemClass::generic_password()).service(service).delete() {
            Ok(()) => Ok(()),
            Err(e) if e.code() == -25300 => Ok(()), // errSecItemNotFound
            Err(e) => Err(anyhow!("could not clear the Keychain: {e}")),
        }
    }

    pub fn delete(service: &str, account: &str) {
        let _ = security_framework::passwords::delete_generic_password(service, account);
    }
}

#[cfg(windows)]
mod imp {
    use super::{WINDOWS_MAX_BLOB, target_name};
    use anyhow::{Result, anyhow, bail};
    use windows::Win32::Security::Credentials::{
        CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree, CredReadW, CredWriteW,
    };
    use windows::core::{PCWSTR, PWSTR};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn get(service: &str, account: &str) -> Option<Vec<u8>> {
        let target = wide(&target_name(service, account));
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut cred).ok()?;
            if cred.is_null() {
                return None;
            }
            let c = &*cred;
            let bytes = if c.CredentialBlob.is_null() || c.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec()
            };
            CredFree(cred as *const _);
            Some(bytes)
        }
    }

    /// Credential Manager never asks, so looking is enough.
    pub fn exists(service: &str, account: &str) -> bool {
        get(service, account).is_some_and(|b| !b.is_empty())
    }

    pub fn set(service: &str, account: &str, secret: &[u8]) -> Result<()> {
        if secret.len() > WINDOWS_MAX_BLOB {
            bail!("that is too long for Windows Credential Manager ({} bytes, the limit is {WINDOWS_MAX_BLOB})", secret.len());
        }
        let mut target = wide(&target_name(service, account));
        let mut user = wide(account);
        let mut blob = secret.to_vec();
        let cred = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: PWSTR(user.as_mut_ptr()),
            ..Default::default()
        };
        unsafe { CredWriteW(&cred, 0) }.map_err(|e| anyhow!("could not save it in Windows Credential Manager: {e}"))
    }

    pub fn wipe_service(service: &str) -> Result<()> {
        use windows::Win32::Foundation::ERROR_NOT_FOUND;
        let filter = wide(&format!("{service}/*"));
        let mut count = 0;
        let mut credentials = std::ptr::null_mut();
        unsafe {
            if let Err(e) = CredEnumerateW(PCWSTR(filter.as_ptr()), None, &mut count, &mut credentials) {
                return if e.code() == ERROR_NOT_FOUND.to_hresult() {
                    Ok(())
                } else {
                    Err(anyhow!("could not enumerate Marsmelo credentials: {e}"))
                };
            }
            // Only use credential names; never inspect credential blobs.
            let mut result = Ok(());
            for i in 0..count as usize {
                let c = &**credentials.add(i);
                if c.Type == CRED_TYPE_GENERIC
                    && let Err(e) = CredDeleteW(PCWSTR(c.TargetName.0), CRED_TYPE_GENERIC, None)
                    && e.code() != ERROR_NOT_FOUND.to_hresult()
                {
                    result = Err(anyhow!("could not clear Windows Credential Manager: {e}"));
                }
            }
            CredFree(credentials as *const _);
            result
        }
    }

    pub fn delete(service: &str, account: &str) {
        let target = wide(&target_name(service, account));
        let _ = unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) };
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use anyhow::{Result, bail};

    pub fn exists(_: &str, _: &str) -> bool {
        false
    }
    pub fn get(_: &str, _: &str) -> Option<Vec<u8>> {
        None
    }
    pub fn set(_: &str, _: &str, _: &[u8]) -> Result<()> {
        bail!("secret storage is only available on macOS and Windows")
    }
    pub fn delete(_: &str, _: &str) {}
    pub fn wipe_service(_: &str) -> Result<()> { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_names_are_stable() {
        // Windows credentials saved by one build must be found by the next.
        assert_eq!(target_name("Marsmelo", "remote-pairing"), "Marsmelo/remote-pairing");
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    #[test]
    fn a_missing_secret_is_none() {
        assert!(get("Marsmelo-test-nothing-here", "nobody").is_none());
        delete("Marsmelo-test-nothing-here", "nobody"); // never panics
    }
}
