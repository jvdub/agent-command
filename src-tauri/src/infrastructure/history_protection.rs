use std::path::Path;

#[cfg(windows)]
pub struct HistoryProtection;

#[cfg(windows)]
impl HistoryProtection {
    pub fn open(_: &Path, _: bool) -> Option<Self> {
        Some(Self)
    }

    pub fn protect(&self, session_id: u32, output: &[u8]) -> Option<Vec<u8>> {
        dpapi(session_id, output, true)
    }

    pub fn unprotect(&self, session_id: u32, ciphertext: &[u8]) -> Option<Vec<u8>> {
        dpapi(session_id, ciphertext, false)
    }
}

#[cfg(windows)]
fn dpapi(session_id: u32, bytes: &[u8], protect: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().ok()?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let purpose = format!("com.jvdub.agentic-command.tauri/history/v1/{session_id}");
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: purpose.len().try_into().ok()?,
        pbData: purpose.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let result = unsafe {
        if protect {
            CryptProtectData(
                &input,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if result == 0 || output.pbData.is_null() {
        return None;
    }
    let copy = unsafe {
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = bytes.to_vec();
        if !protect {
            bytes.fill(0);
        }
        LocalFree(output.pbData.cast());
        copy
    };
    Some(copy)
}

#[cfg(target_os = "linux")]
pub struct HistoryProtection(chacha20poly1305::XChaCha20Poly1305);

#[cfg(target_os = "linux")]
impl HistoryProtection {
    pub fn open(profile: &Path, create: bool) -> Option<Self> {
        use chacha20poly1305::KeyInit;
        use secret_service::{blocking::SecretService, EncryptionType};
        use std::collections::HashMap;
        use zeroize::Zeroizing;

        let profile = profile.canonicalize().ok()?;
        let attributes = HashMap::from([
            ("application", "com.jvdub.agentic-command.tauri"),
            ("profile", profile.to_str()?),
            ("purpose", "terminal-history-v1"),
        ]);
        let service = SecretService::connect(EncryptionType::Dh).ok()?;
        let collection = service.get_default_collection().ok()?;
        if collection.is_locked().ok()? {
            return None;
        }
        let items = collection.search_items(attributes.clone()).ok()?;
        let mut key = Zeroizing::new([0u8; 32]);
        match items.as_slice() {
            [item] if !item.is_locked().ok()? => {
                let stored = Zeroizing::new(item.get_secret().ok()?);
                if stored.len() != key.len() {
                    return None;
                }
                key.copy_from_slice(&stored);
            }
            [] if create => {
                getrandom::fill(&mut *key).ok()?;
                collection
                    .create_item(
                        "Agentic Command terminal history",
                        attributes,
                        &*key,
                        false,
                        "application/octet-stream",
                    )
                    .ok()?;
            }
            _ => return None,
        }
        chacha20poly1305::XChaCha20Poly1305::new_from_slice(&*key)
            .ok()
            .map(Self)
    }

    pub fn protect(&self, session_id: u32, output: &[u8]) -> Option<Vec<u8>> {
        use chacha20poly1305::aead::{Aead, Payload};
        let mut nonce = [0u8; 24];
        getrandom::fill(&mut nonce).ok()?;
        let ciphertext = self
            .0
            .encrypt(
                &nonce.into(),
                Payload {
                    msg: output,
                    aad: &session_id.to_le_bytes(),
                },
            )
            .ok()?;
        let mut encoded = nonce.to_vec();
        encoded.extend(ciphertext);
        Some(encoded)
    }

    pub fn unprotect(&self, session_id: u32, ciphertext: &[u8]) -> Option<Vec<u8>> {
        use chacha20poly1305::aead::{Aead, Payload};
        let (nonce, message) = ciphertext.split_at_checked(24)?;
        let nonce: &[u8; 24] = nonce.try_into().ok()?;
        self.0
            .decrypt(
                nonce.into(),
                Payload {
                    msg: message,
                    aad: &session_id.to_le_bytes(),
                },
            )
            .ok()
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub struct HistoryProtection;

#[cfg(not(any(windows, target_os = "linux")))]
impl HistoryProtection {
    pub fn open(_: &Path, _: bool) -> Option<Self> {
        None
    }

    pub fn protect(&self, _: u32, _: &[u8]) -> Option<Vec<u8>> {
        None
    }

    pub fn unprotect(&self, _: u32, _: &[u8]) -> Option<Vec<u8>> {
        None
    }
}
