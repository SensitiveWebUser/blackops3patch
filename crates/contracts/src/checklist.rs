// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const VERDICT_LEAD: &str = "protect: checklist v";
pub const FORMAT_VERSION: u32 = 1;
pub const MODULE: &str = "lifecycle::live";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lead_and_version_are_the_published_form() {
        assert_eq!(VERDICT_LEAD, "protect: checklist v");
        assert_eq!(FORMAT_VERSION, 1);
        assert_eq!(MODULE, "lifecycle::live");
    }

    #[test]
    fn module_differs_from_the_summary_module() {
        assert_ne!(MODULE, crate::protect::SUMMARY_MODULE);
    }
}
