// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub(crate) fn is_build_id(id: &str) -> bool {
    let hex = id.strip_suffix("-dirty").unwrap_or(id);
    id == "unknown"
        || (hex.len() == 12
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}
