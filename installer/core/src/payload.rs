// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use contracts::exports::ACTIVATE;

pub struct Payload {
    pub patch_dll: &'static [u8],
    pub proxy_dll: &'static [u8],
}

#[cfg(feature = "embed-payload")]
static EMBEDDED: Payload = Payload {
    patch_dll: include_bytes!(env!("BLACKOPS3PATCH_PATCH_DLL_PATH")),
    proxy_dll: include_bytes!(env!("BLACKOPS3PATCH_PROXY_DLL_PATH")),
};

pub fn embedded_payload() -> Option<&'static Payload> {
    #[cfg(feature = "embed-payload")]
    {
        Some(&EMBEDDED)
    }
    #[cfg(not(feature = "embed-payload"))]
    {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadDigests {
    pub patch: [u8; 32],
    pub proxy: [u8; 32],
}

fn compute_digests(p: &Payload) -> PayloadDigests {
    PayloadDigests {
        patch: contracts::sha256::sha256(p.patch_dll),
        proxy: contracts::sha256::sha256(p.proxy_dll),
    }
}

pub fn digests(p: &Payload) -> PayloadDigests {
    static EMBEDDED_DIGESTS: std::sync::OnceLock<PayloadDigests> = std::sync::OnceLock::new();
    match embedded_payload() {
        Some(e) if std::ptr::eq(p, e) => *EMBEDDED_DIGESTS.get_or_init(|| compute_digests(e)),
        _ => compute_digests(p),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadError {
    Unreadable(String),
    MissingExport(&'static str),
}

/// Runs before anything is written: the only point where refusing leaves nothing half-installed.
pub fn verify_payload(payload: &Payload) -> Result<usize, PayloadError> {
    let unreadable = |e: pe::Error| PayloadError::Unreadable(e.to_string());
    let image = pe::Pe::parse(payload.patch_dll, pe::Layout::File).map_err(unreadable)?;
    let exports = image.exports().map_err(unreadable)?;
    let resolvable = |e: &pe::Export| e.name == ACTIVATE.as_bytes() && e.rva != 0;
    if !exports.iter().any(resolvable) {
        return Err(PayloadError::MissingExport(ACTIVATE));
    }
    Ok(exports.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use contracts::exports::{ACTIVATE, PATCH_EXPORTS};
    use pe::Layout;
    use pe::test_image::{Spec, build};

    fn leak(v: Vec<u8>) -> &'static [u8] {
        Box::leak(v.into_boxed_slice())
    }

    fn dll_exporting(names: &[&str]) -> &'static [u8] {
        leak(test_support::dll_exporting(names))
    }

    #[test]
    fn the_staged_file_names_are_the_contracts() {
        use crate::devdump_guard::{STAGED_PATCH_DLL, STAGED_PROXY_DLL};
        assert_eq!(STAGED_PATCH_DLL, contracts::files::PATCH_DLL);
        assert_eq!(STAGED_PROXY_DLL, contracts::files::PROXY_DLL);
    }

    #[test]
    fn build_script_refuses_a_devdump_payload() {
        use crate::devdump_guard::{DEVDUMP_MARKER, has_devdump_marker};
        assert_eq!(DEVDUMP_MARKER, contracts::files::DEVDUMP_MARKER);
        let release = dll_exporting(&PATCH_EXPORTS);
        assert!(!has_devdump_marker(release));
        let mut dev = release.to_vec();
        dev.extend_from_slice(b"\0BO3P-DEVDUMP\0");
        assert!(has_devdump_marker(&dev));
        assert!(!has_devdump_marker(b""));
    }

    #[test]
    fn a_complete_patch_dll_passes_and_reports_its_export_count() {
        let p = Payload {
            patch_dll: dll_exporting(&PATCH_EXPORTS),
            proxy_dll: b"x",
        };
        assert_eq!(verify_payload(&p), Ok(PATCH_EXPORTS.len()));
    }

    #[test]
    fn a_missing_activation_export_is_named() {
        let p = Payload {
            patch_dll: dll_exporting(&["SomethingElse"]),
            proxy_dll: b"x",
        };
        assert_eq!(
            verify_payload(&p),
            Err(PayloadError::MissingExport(ACTIVATE))
        );
    }

    #[test]
    fn an_activation_export_with_rva_zero_is_missing() {
        let p = Payload {
            patch_dll: leak(
                build(
                    &Spec::with_exports(&[("SomethingElse", 0x1000), (ACTIVATE, 0)]),
                    Layout::File,
                )
                .bytes,
            ),
            proxy_dll: b"x",
        };
        assert_eq!(
            verify_payload(&p),
            Err(PayloadError::MissingExport(ACTIVATE))
        );
    }

    #[test]
    fn garbage_and_empty_payloads_are_unreadable_not_a_panic() {
        for bytes in [&b""[..], b"MZ", b"this is not an executable", &[0u8; 512]] {
            let p = Payload {
                patch_dll: bytes,
                proxy_dll: b"x",
            };
            assert!(
                matches!(verify_payload(&p), Err(PayloadError::Unreadable(_))),
                "{bytes:?}"
            );
        }
    }

    #[cfg(not(feature = "embed-payload"))]
    #[test]
    fn without_the_feature_there_is_no_payload() {
        assert!(embedded_payload().is_none());
    }

    #[cfg(feature = "embed-payload")]
    #[test]
    fn the_embedded_payload_verifies() {
        let p = embedded_payload().unwrap();
        assert!(verify_payload(p).unwrap() >= PATCH_EXPORTS.len());
        assert!(
            p.proxy_dll
                .windows(contracts::files::PROXY_MARKER.len())
                .any(|w| w == contracts::files::PROXY_MARKER)
        );
    }
}
