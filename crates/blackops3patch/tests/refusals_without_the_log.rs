// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[cfg(windows)]
#[test]
fn a_refusal_is_kept_for_a_crash_entry_while_the_log_is_off() {
    use blackops3patch::journal::{Refused, live::refused};

    static KIND: Refused = Refused::new("TST-001", "test");
    let kept = || {
        let mut lines = Vec::new();
        logging::each_recent(|l| lines.push(String::from_utf8_lossy(l).into_owned()));
        lines
    };
    logging::install(blackops3patch::log_target());
    assert!(!logging::enabled());

    refused(&KIND, || "peer 1".into(), true, || "a stranger");
    let lines = kept();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("peer 1: a stranger (TST-001)"),
        "{lines:?}"
    );
}
