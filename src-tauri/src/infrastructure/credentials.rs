use zeroize::Zeroizing;

#[cfg(windows)]
mod os {
    use super::Zeroizing;
    use std::{io, ptr};
    use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
    use windows_sys::Win32::Security::Credentials::*;

    fn target(name: &str) -> Vec<u16> {
        name.encode_utf16().chain([0]).collect()
    }

    fn missing() -> bool {
        io::Error::last_os_error().raw_os_error() == Some(ERROR_NOT_FOUND as i32)
    }

    pub fn read(name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, ()> {
        let mut result = ptr::null_mut();
        if unsafe { CredReadW(target(name).as_ptr(), CRED_TYPE_GENERIC, 0, &mut result) } == 0 {
            return if missing() { Ok(None) } else { Err(()) };
        }
        // Windows owns the returned blob until CredFree. Copy and clear the blob first.
        unsafe {
            let entry = &*result;
            let value = if entry.CredentialBlobSize == 0 || entry.CredentialBlob.is_null() {
                None
            } else {
                let bytes = std::slice::from_raw_parts_mut(
                    entry.CredentialBlob,
                    entry.CredentialBlobSize as usize,
                );
                let value = Zeroizing::new(bytes.to_vec());
                zeroize::Zeroize::zeroize(bytes);
                Some(value)
            };
            CredFree(result.cast());
            Ok(value)
        }
    }

    pub fn write(name: &str, bytes: &[u8]) -> Result<(), ()> {
        let mut target = target(name);
        let entry = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            CredentialBlobSize: bytes.len().try_into().map_err(|_| ())?,
            CredentialBlob: bytes.as_ptr().cast_mut(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        (unsafe { CredWriteW(&entry, 0) } != 0)
            .then_some(())
            .ok_or(())
    }

    pub fn remove(name: &str) -> Result<(), ()> {
        (unsafe { CredDeleteW(target(name).as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 || missing())
            .then_some(())
            .ok_or(())
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::Zeroizing;
    use secret_service::{blocking::SecretService, EncryptionType};
    use std::collections::HashMap;

    fn with_collection<T>(
        name: &str,
        operation: impl FnOnce(
            secret_service::blocking::Collection<'_>,
            HashMap<&str, &str>,
        ) -> Result<T, ()>,
    ) -> Result<T, ()> {
        let service = SecretService::connect(EncryptionType::Dh).map_err(|_| ())?;
        let collection = service.get_default_collection().map_err(|_| ())?;
        if collection.is_locked().map_err(|_| ())? {
            return Err(());
        }
        operation(
            collection,
            HashMap::from([
                ("application", "com.jvdub.agentic-command.tauri"),
                ("entry", name),
            ]),
        )
    }

    pub fn read(name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, ()> {
        with_collection(name, |collection, attributes| {
            let items = collection.search_items(attributes).map_err(|_| ())?;
            match items.as_slice() {
                [] => Ok(None),
                [item] if !item.is_locked().map_err(|_| ())? => item
                    .get_secret()
                    .map(|bytes| Some(Zeroizing::new(bytes)))
                    .map_err(|_| ()),
                _ => Err(()),
            }
        })
    }

    pub fn write(name: &str, bytes: &[u8]) -> Result<(), ()> {
        with_collection(name, |collection, attributes| {
            collection
                .create_item(
                    "Agentic Command LiteLLM connection",
                    attributes,
                    bytes,
                    true,
                    "application/json",
                )
                .map(|_| ())
                .map_err(|_| ())
        })
    }

    pub fn remove(name: &str) -> Result<(), ()> {
        with_collection(name, |collection, attributes| {
            for item in collection.search_items(attributes).map_err(|_| ())? {
                item.delete().map_err(|_| ())?;
            }
            Ok(())
        })
    }
}

pub(crate) use os::{read, remove, write};
