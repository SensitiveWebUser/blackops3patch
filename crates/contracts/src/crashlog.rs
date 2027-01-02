// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const ENTRY_LEAD: &str = "Crash log v";
pub const ENTRY_LEAD_UNVERSIONED: &str = "Crash log ";
pub const FORMAT_VERSION: u32 = 2;

pub const EXCEPTION: &str = "Exception: ";
pub const MODULE: &str = "Module: ";
pub const CULPRIT: &str = "Likely culprit: ";
pub const CULPRIT_NONE: &str = "none found";
pub const CULPRIT_UNCHECKED: &str = "unknown, not every module could be checked";
pub const SCRIPT: &str = "Script error: ";
pub const SCRIPT_CLIENT: &str = "Client";
pub const SCRIPT_SERVER: &str = "Server";
pub const SCRIPT_MESSAGE: &str = "Script message: ";
pub const PANIC: &str = "panic: ";
pub const FIRED: &str = "protections fired:";
pub const RECENT: &str = "just before:";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_the_published_form() {
        assert_eq!(ENTRY_LEAD, "Crash log v");
        assert_eq!(FORMAT_VERSION, 2);
        assert_eq!(MODULE, "Module: ");
        assert_eq!(CULPRIT, "Likely culprit: ");
    }
}
