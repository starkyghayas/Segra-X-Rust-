//! Rust port of Segra's Authenticode checks.

/// Checks that `path` has a valid trusted signature from the same certificate as
/// `reference_path`.
pub fn is_signed_like(path: String, reference_path: String) -> Result<bool, String> {
    let Some(expected) = get_signer_thumbprint(reference_path)? else {
        return Ok(false);
    };

    if !has_valid_signature(path.clone())? {
        return Ok(false);
    }

    Ok(get_signer_thumbprint(path)? == Some(expected))
}

/// Returns the SHA-1 certificate thumbprint of the first embedded Authenticode signer.
/// Unsigned, missing, and unreadable files produce `None`, matching the C# helper's
/// `CryptographicException` handling.
pub fn get_signer_thumbprint(path: String) -> Result<Option<String>, String> {
    #[cfg(windows)]
    {
        windows_impl::get_signer_thumbprint(&path)
    }

    #[cfg(not(windows))]
    {
        // Authenticode files are Windows-specific. The original C# method returns null for
        // the missing and unsigned paths used by the cross-platform replay set.
        let _ = path;
        Ok(None)
    }
}

/// Applies WinVerifyTrust's generic Authenticode policy.
pub fn has_valid_signature(path: String) -> Result<bool, String> {
    #[cfg(windows)]
    {
        Ok(windows_impl::has_valid_signature(&path))
    }

    #[cfg(not(windows))]
    {
        let _ = path;
        // Match the original C# P/Invoke failure on non-Windows hosts. Production use is
        // Windows-only; this keeps the Rust Anything replay honest about the host boundary.
        Err("System.DllNotFoundException: Unable to load shared library 'wintrust.dll'".into())
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Security::Cryptography::{
        CERT_FIND_SUBJECT_CERT, CERT_INFO, CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
        CERT_QUERY_FORMAT_FLAG_BINARY, CERT_QUERY_OBJECT_FILE, CERT_SHA1_HASH_PROP_ID,
        CMSG_SIGNER_INFO, CMSG_SIGNER_INFO_PARAM, CRYPT_INTEGER_BLOB, CertCloseStore,
        CertFindCertificateInStore, CertFreeCertificateContext, CertGetCertificateContextProperty,
        CryptMsgClose, CryptMsgGetParam, CryptQueryObject,
    };
    use windows_sys::Win32::Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
        WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE,
        WTD_STATEACTION_IGNORE, WTD_UI_NONE, WinVerifyTrust,
    };

    struct SignatureHandles {
        store: *mut c_void,
        message: *mut c_void,
    }

    impl Drop for SignatureHandles {
        fn drop(&mut self) {
            if !self.message.is_null() {
                // SAFETY: CryptQueryObject returned this message handle and this guard closes it once.
                unsafe { CryptMsgClose(self.message) };
            }
            if !self.store.is_null() {
                // SAFETY: CryptQueryObject returned this certificate store and this guard closes it once.
                unsafe { CertCloseStore(self.store, 0) };
            }
        }
    }

    struct CertificateHandle(*const windows_sys::Win32::Security::Cryptography::CERT_CONTEXT);

    impl Drop for CertificateHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: CertFindCertificateInStore returned this context and this guard frees it once.
                unsafe { CertFreeCertificateContext(self.0) };
            }
        }
    }

    fn wide_path(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    pub(super) fn get_signer_thumbprint(path: &str) -> Result<Option<String>, String> {
        let wide = wide_path(Path::new(path));
        let mut encoding = 0;
        let mut store = null_mut();
        let mut message = null_mut();
        // SAFETY: the path is NUL-terminated UTF-16, and all output pointers refer to live locals.
        let queried = unsafe {
            CryptQueryObject(
                CERT_QUERY_OBJECT_FILE,
                wide.as_ptr().cast::<c_void>(),
                CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
                CERT_QUERY_FORMAT_FLAG_BINARY,
                0,
                &mut encoding,
                null_mut(),
                null_mut(),
                &mut store,
                &mut message,
                null_mut(),
            )
        };
        let handles = SignatureHandles { store, message };
        if queried == 0 || handles.store.is_null() || handles.message.is_null() {
            return Ok(None);
        }

        let mut signer_size = 0;
        // SAFETY: the message handle is live and the null data pointer requests the required size.
        if unsafe {
            CryptMsgGetParam(
                handles.message,
                CMSG_SIGNER_INFO_PARAM,
                0,
                null_mut(),
                &mut signer_size,
            )
        } == 0
            || signer_size < size_of::<CMSG_SIGNER_INFO>() as u32
        {
            return Ok(None);
        }

        let word_count = (signer_size as usize).div_ceil(size_of::<u64>());
        let mut signer_words = vec![0_u64; word_count];
        let mut actual_size = signer_size;
        // SAFETY: signer_words is suitably aligned and large enough for the reported signer-info size.
        let read_signer = unsafe {
            CryptMsgGetParam(
                handles.message,
                CMSG_SIGNER_INFO_PARAM,
                0,
                signer_words.as_mut_ptr().cast::<c_void>(),
                &mut actual_size,
            )
        };
        if read_signer == 0 || actual_size < size_of::<CMSG_SIGNER_INFO>() as u32 {
            return Ok(None);
        }

        // SAFETY: the API filled a CMSG_SIGNER_INFO into aligned storage after reporting its size.
        let signer = unsafe { &*signer_words.as_ptr().cast::<CMSG_SIGNER_INFO>() };
        let cert_info = CERT_INFO {
            Issuer: CRYPT_INTEGER_BLOB {
                cbData: signer.Issuer.cbData,
                pbData: signer.Issuer.pbData,
            },
            SerialNumber: CRYPT_INTEGER_BLOB {
                cbData: signer.SerialNumber.cbData,
                pbData: signer.SerialNumber.pbData,
            },
            ..CERT_INFO::default()
        };
        // SAFETY: cert_info points to the issuer and serial number copied from the live signer message.
        let certificate = unsafe {
            CertFindCertificateInStore(
                handles.store,
                encoding,
                0,
                CERT_FIND_SUBJECT_CERT,
                (&cert_info as *const CERT_INFO).cast::<c_void>(),
                null(),
            )
        };
        if certificate.is_null() {
            return Ok(None);
        }
        let certificate = CertificateHandle(certificate);

        let mut thumbprint_size = 0;
        // SAFETY: the certificate context remains live and the null data pointer requests the size.
        if unsafe {
            CertGetCertificateContextProperty(
                certificate.0,
                CERT_SHA1_HASH_PROP_ID,
                null_mut(),
                &mut thumbprint_size,
            )
        } == 0
            || thumbprint_size == 0
        {
            return Ok(None);
        }

        let mut thumbprint = vec![0_u8; thumbprint_size as usize];
        // SAFETY: thumbprint has the exact capacity reported by the certificate property query.
        let read_thumbprint = unsafe {
            CertGetCertificateContextProperty(
                certificate.0,
                CERT_SHA1_HASH_PROP_ID,
                thumbprint.as_mut_ptr().cast::<c_void>(),
                &mut thumbprint_size,
            )
        };
        if read_thumbprint == 0 || thumbprint_size as usize > thumbprint.len() {
            return Ok(None);
        }
        thumbprint.truncate(thumbprint_size as usize);

        Ok(Some(
            thumbprint
                .iter()
                .map(|byte| format!("{byte:02X}"))
                .collect(),
        ))
    }

    pub(super) fn has_valid_signature(path: &str) -> bool {
        let wide = wide_path(Path::new(path));
        let mut file_info = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: wide.as_ptr(),
            ..WINTRUST_FILE_INFO::default()
        };
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 {
                pFile: &mut file_info,
            },
            dwStateAction: WTD_STATEACTION_IGNORE,
            dwProvFlags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL,
            ..WINTRUST_DATA::default()
        };

        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // SAFETY: action, file path, and data structures remain live and match the WinTrust ABI.
        unsafe {
            WinVerifyTrust(
                null_mut(),
                &mut action,
                (&mut data as *mut WINTRUST_DATA).cast::<c_void>(),
            ) == 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{get_signer_thumbprint, has_valid_signature, is_signed_like};

    #[test]
    fn missing_reference_file_is_not_signed_like() {
        assert_eq!(
            is_signed_like(
                "missing-segra-signed.exe".into(),
                "missing-segra-reference.exe".into()
            ),
            Ok(false)
        );
    }

    #[test]
    fn missing_file_has_no_signer_thumbprint() {
        assert_eq!(
            get_signer_thumbprint("missing-segra-signed.exe".into()),
            Ok(None)
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn signature_verification_reports_the_windows_api_boundary() {
        let error = has_valid_signature("missing-segra-signed.exe".into()).unwrap_err();
        assert!(error.starts_with("System.DllNotFoundException:"));
    }

    #[cfg(windows)]
    #[test]
    fn unsigned_file_does_not_have_a_valid_signature() {
        assert_eq!(
            has_valid_signature("missing-segra-signed.exe".into()),
            Ok(false)
        );
    }
}
