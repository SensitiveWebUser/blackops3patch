// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub(crate) const STAGED_PATCH_DLL: &str = "blackops3patch.dll";
pub(crate) const STAGED_PROXY_DLL: &str = "dsound.dll";

pub(crate) const DEVDUMP_MARKER: &[u8] = b"BO3P-DEVDUMP";

pub(crate) fn has_devdump_marker(image: &[u8]) -> bool {
    image
        .windows(DEVDUMP_MARKER.len())
        .any(|w| w == DEVDUMP_MARKER)
}
