use base64::Engine as _;

const DPAPI_PREFIX: &str = "dpapi:";
const PLAIN_FALLBACK_PREFIX: &str = "b64:";
#[cfg(windows)]
const ENTROPY: &[u8] = b"RadioApp.Studio.StreamSecret.v26";

/// Protects secrets identically to C# `SecretProtector`:
/// - On Windows: Win32 DPAPI (`CryptProtectData` / `CryptUnprotectData`, CurrentUser scope) with exact entropy
///   `RadioApp.Studio.StreamSecret.v26`, seamlessly decrypting existing C# `settings.json` secrets!
/// - On Linux Debian: `b64:` fallback encoding.
pub fn protect_secret(plain_text: &str) -> String {
    if plain_text.is_empty() {
        return String::new();
    }
    let raw = plain_text.as_bytes();
    #[cfg(windows)]
    {
        if let Some(enc) = dpapi_protect(raw) {
            return format!(
                "{DPAPI_PREFIX}{}",
                base64::engine::general_purpose::STANDARD.encode(enc)
            );
        }
    }
    format!(
        "{PLAIN_FALLBACK_PREFIX}{}",
        base64::engine::general_purpose::STANDARD.encode(raw)
    )
}

pub fn unprotect_secret(protected_text: &str) -> String {
    if protected_text.is_empty() {
        return String::new();
    }
    if let Some(rest) = protected_text.strip_prefix(DPAPI_PREFIX) {
        if let Ok(data) = base64::engine::general_purpose::STANDARD.decode(rest) {
            #[cfg(windows)]
            {
                if let Some(dec) = dpapi_unprotect(&data) {
                    return String::from_utf8(dec).unwrap_or_default();
                }
            }
            let _ = data;
        }
        return String::new();
    }
    if let Some(rest) = protected_text.strip_prefix(PLAIN_FALLBACK_PREFIX) {
        if let Ok(data) = base64::engine::general_purpose::STANDARD.decode(rest) {
            return String::from_utf8(data).unwrap_or_default();
        }
        return String::new();
    }
    protected_text.to_string()
}

#[cfg(windows)]
fn dpapi_protect(data: &[u8]) -> Option<Vec<u8>> {
    use std::ptr;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: ENTROPY.len() as u32,
        pbData: ENTROPY.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };

    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            ptr::null(),
            &entropy_blob,
            ptr::null_mut(),
            ptr::null(),
            0,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pbData.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let result = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pbData as _);
    }
    Some(result)
}

#[cfg(windows)]
fn dpapi_unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use std::ptr;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: ENTROPY.len() as u32,
        pbData: ENTROPY.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };

    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            ptr::null_mut(),
            &entropy_blob,
            ptr::null_mut(),
            ptr::null(),
            0,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pbData.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let result = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pbData as _);
    }
    Some(result)
}
