// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::io;
use std::path::Path;

use contracts::crashlog as fmt;
use contracts::files::{CRASH_LOG, data_file};
use contracts::version::VERSION_FULL;

use crate::guard::{not_found_ok, require_game_dir};

pub const READ_BYTES: u64 = 256 * 1024;
pub const MAX_ENTRIES: usize = 50;
pub const FIELD_MAX: usize = 400;

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashEntry {
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub time_secs: Option<u64>,
    pub version: Option<String>,
    pub code: Option<String>,
    pub exception: Option<String>,
    pub module: Option<String>,
    pub culprit: Option<String>,
    pub script: Option<String>,
    pub script_message: Option<String>,
    pub panic: Option<String>,
    pub fired: Option<String>,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashLogReport {
    pub entries: Vec<CrashEntry>,
    pub more: bool,
}

pub fn read(dir: &Path) -> io::Result<CrashLogReport> {
    require_game_dir(dir)?;
    let path = data_file(dir, CRASH_LOG);
    let Some(text) = not_found_ok(crate::diagnostics::read_tail(&path, READ_BYTES))? else {
        return Ok(CrashLogReport::default());
    };
    let cut = std::fs::metadata(&path).is_ok_and(|m| m.len() > READ_BYTES);
    let mut report = parse(&text);
    report.more |= cut;
    Ok(report)
}

pub fn parse(text: &str) -> CrashLogReport {
    let mut entries: Vec<CrashEntry> = Vec::new();
    let mut open = false;
    let mut legacy = false;
    let mut prev: &str = "";
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix(fmt::ENTRY_LEAD) {
            entries.push(start(prev, versioned_time(rest)));
            open = true;
            legacy = false;
        } else if let Some(rest) = line.strip_prefix(fmt::ENTRY_LEAD_UNVERSIONED) {
            entries.push(start(prev, legacy_time(rest)));
            open = true;
            legacy = true;
        } else if line.is_empty() {
            open &= legacy;
        } else if let Some(rest) = line.strip_prefix(fmt::PANIC) {
            if !open || legacy {
                entries.push(start(prev, None));
                open = false;
            }
            set(&mut entries, |e| &mut e.panic, rest);
        } else if let Some(rest) = line.strip_prefix("Script Exception Type: ") {
            let mut e = start(prev, None);
            e.script = Some(
                if rest.starts_with("Client") {
                    "Client"
                } else {
                    "Server"
                }
                .into(),
            );
            e.script_message = rest.split_once("Error Message: ").map(|(_, m)| clip(m));
            entries.push(e);
            open = false;
        } else if let Some((_, m)) = line
            .strip_prefix("\t at: ")
            .and_then(|r| r.split_once("Error Message: "))
        {
            if let Some(e) = entries.last_mut().filter(|e| e.script.is_some()) {
                e.script_message.get_or_insert_with(|| clip(m));
            }
        } else if open {
            field(&mut entries, line, legacy);
        }
        prev = line;
    }
    let more = entries.len() > MAX_ENTRIES;
    entries.reverse();
    entries.truncate(MAX_ENTRIES);
    CrashLogReport { entries, more }
}

fn start(prev: &str, time_secs: Option<u64>) -> CrashEntry {
    let lead = VERSION_FULL.split(' ').next().unwrap_or("blackops3patch");
    CrashEntry {
        time_secs,
        version: prev
            .strip_prefix(lead)
            .and_then(|v| v.strip_prefix(' '))
            .map(clip),
        ..CrashEntry::default()
    }
}

fn versioned_time(rest: &str) -> Option<u64> {
    let (_version, rest) = rest.split_once(' ')?;
    let digits = rest.split(' ').next()?;
    digits.parse().ok()
}

fn legacy_time(rest: &str) -> Option<u64> {
    let digits = rest.get(..16)?;
    u64::from_str_radix(digits, 16).ok()
}

fn clip(s: &str) -> String {
    s.chars().take(FIELD_MAX).collect()
}

fn set(entries: &mut [CrashEntry], slot: fn(&mut CrashEntry) -> &mut Option<String>, value: &str) {
    if let Some(e) = entries.last_mut() {
        *slot(e) = Some(clip(value));
    }
}

fn field(entries: &mut [CrashEntry], line: &str, legacy: bool) {
    let Some(e) = entries.last_mut() else {
        return;
    };
    if let Some(rest) = line.strip_prefix(fmt::EXCEPTION) {
        let (code, name) = rest.split_once(' ').unwrap_or((rest, ""));
        e.code = Some(clip(code));
        e.exception = (!name.is_empty()).then(|| clip(name));
    } else if let Some(rest) = line.strip_prefix(fmt::MODULE) {
        let name = if legacy { basename(rest) } else { rest };
        e.module = Some(clip(name));
    } else if let Some(rest) = line.strip_prefix(fmt::CULPRIT) {
        e.culprit = Some(clip(rest));
    } else if let Some(rest) = line.strip_prefix(fmt::SCRIPT) {
        e.script = Some(clip(rest));
    } else if let Some(rest) = line.strip_prefix(fmt::SCRIPT_MESSAGE) {
        e.script_message = Some(clip(rest));
    } else if let Some(rest) = line.strip_prefix(fmt::FIRED) {
        e.fired = Some(clip(rest.trim_start()));
    } else if legacy
        && let Some(offset) = legacy_offset(line)
        && let Some(m) = e.module.as_mut().filter(|m| !m.contains('+'))
    {
        *m = clip(&format!("{m}+0x{offset}"));
    }
}

fn basename(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn legacy_offset(line: &str) -> Option<String> {
    let (_, rest) = line.split_once("]Exception at (")?;
    let hex = rest.get(..16)?;
    let v = u64::from_str_radix(hex, 16).ok()?;
    Some(format!("{v:x}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{data_path, stub_game_dir, tmpdir};

    const V2: &str = "blackops3patch 1.2.3\r\n\
Crash log v2 1795609387 (2026-11-25 12:23:07 UTC)\r\n\
Exception: C0000005 access violation\r\n\
Module: BlackOps3.exe+0x1234567\r\n\
Likely culprit: injected.dll+0xabc\r\n\
protections fired: NET-034=3\r\n\
\r\n";

    #[test]
    fn a_versioned_entry_is_read_into_fields() {
        let r = parse(V2);
        assert!(!r.more);
        assert_eq!(
            r.entries,
            vec![CrashEntry {
                time_secs: Some(1_795_609_387),
                version: Some("1.2.3".into()),
                code: Some("C0000005".into()),
                exception: Some("access violation".into()),
                module: Some("BlackOps3.exe+0x1234567".into()),
                culprit: Some("injected.dll+0xabc".into()),
                fired: Some("NET-034=3".into()),
                ..CrashEntry::default()
            }]
        );
    }

    #[test]
    fn newest_first_and_unknown_lines_skipped() {
        let text = format!(
            "session: something\r\ninstall: 3 hooks\r\n{V2}recovery: EXC-001 x first recovered\r\n\
blackops3patch 1.2.4\r\nCrash log v2 1795609999 (x)\r\nException: C00000FD stack overflow\r\n\
Module: unknown at 0x7ff0\r\nLikely culprit: none found\r\nNOTE: devdump build.\r\nGame: 0000000140000000\r\n\
[000000000014FE00] 1111111111111111 2222222222222222\r\nFuture label: x\r\n\r\n\
Module: after the blank line\r\n"
        );
        let r = parse(&text);
        assert_eq!(r.entries.len(), 2);
        let newest = &r.entries[0];
        assert_eq!(newest.time_secs, Some(1_795_609_999));
        assert_eq!(newest.version.as_deref(), Some("1.2.4"));
        assert_eq!(newest.module.as_deref(), Some("unknown at 0x7ff0"));
        assert_eq!(newest.culprit.as_deref(), Some("none found"));
        assert_eq!(r.entries[1].time_secs, Some(1_795_609_387));
    }

    #[test]
    fn script_and_panic_entries() {
        let text = "blackops3patch 1.2.3\r\nCrash log v2 10 (x)\r\nScript error: Client\r\n\
Script message: Invalid opcode\r\n\r\n\
blackops3patch 1.2.3\r\nCrash log v2 11 (x)\r\npanic: src/x.rs:42: boom\r\n\r\n";
        let r = parse(text);
        assert_eq!(r.entries.len(), 2);
        assert_eq!(r.entries[0].panic.as_deref(), Some("src/x.rs:42: boom"));
        assert_eq!(r.entries[0].time_secs, Some(11));
        assert_eq!(r.entries[1].script.as_deref(), Some("Client"));
        assert_eq!(
            r.entries[1].script_message.as_deref(),
            Some("Invalid opcode")
        );
    }

    #[test]
    fn old_format_entries() {
        let text = "blackops3patch 1.0.0\r\nCrash log 0000000069167100\r\n\r\n\
NOTE: the [address] lines below are raw stack memory.\r\n\r\n\
Game: 0000000140000000\r\n\
Module: C:\\Users\\Jane Doe\\Games\\BlackOps3.exe\r\n\
[0000000140000000]Exception at (0000000001234567) (RIP:0000000141234567) (Rsp: 000000000014FE00)\r\n\
[000000000014FE00] 1111111111111111 2222222222222222\r\n\r\n\r\n\
blackops3patch 1.0.0\r\npanic: src/y.rs:1: bad\r\n\
Script Exception Type: ServerScript Fatal Exception at : 0000000142345678\r\n\t at: (null)+42345678Error Message: oops\r\n";
        let r = parse(text);
        assert_eq!(r.entries.len(), 3);
        let crash = &r.entries[2];
        assert_eq!(crash.time_secs, Some(0x6916_7100));
        assert_eq!(crash.module.as_deref(), Some("BlackOps3.exe+0x1234567"));
        assert_eq!(crash.code, None);
        assert_eq!(crash.culprit, None);
        assert_eq!(crash.panic, None, "the panic is its own entry");
        assert_eq!(r.entries[1].panic.as_deref(), Some("src/y.rs:1: bad"));
        assert_eq!(r.entries[1].version.as_deref(), Some("1.0.0"));
        assert_eq!(r.entries[1].time_secs, None);
        assert_eq!(r.entries[0].script.as_deref(), Some("Server"));
        assert_eq!(r.entries[0].script_message.as_deref(), Some("oops"));
        assert!(!format!("{r:?}").contains("Jane"));
    }

    #[test]
    fn hostile_input_is_bounded() {
        assert_eq!(parse("").entries, vec![]);
        let junk = "Crash log v\r\nCrash log vX Y\r\nCrash log \r\nCrash log zz\r\nException: \r\nModule: \u{FFFD}\r\n";
        let r = parse(junk);
        assert_eq!(r.entries.len(), 4);
        assert!(r.entries.iter().all(|e| e.time_secs.is_none()));
        let long = format!("Crash log v2 1 (x)\r\nModule: {}\r\n", "é".repeat(10_000));
        assert_eq!(
            parse(&long).entries[0]
                .module
                .as_ref()
                .unwrap()
                .chars()
                .count(),
            FIELD_MAX
        );
        let old = format!(
            "Crash log 0000000065000000\nModule: {}\n[0]Exception at (0000000000000010) x\n",
            "m".repeat(FIELD_MAX)
        );
        assert_eq!(
            parse(&old).entries[0].module.as_ref().unwrap().len(),
            FIELD_MAX
        );
        let many: String = (0..MAX_ENTRIES + 5)
            .map(|i| format!("Crash log v2 {i} (x)\r\n\r\n"))
            .collect();
        let r = parse(&many);
        assert!(r.more);
        assert_eq!(r.entries.len(), MAX_ENTRIES);
        assert_eq!(r.entries[0].time_secs, Some((MAX_ENTRIES + 4) as u64));
    }

    #[test]
    fn read_from_the_game_folder() {
        let g = stub_game_dir("crashlog");
        assert_eq!(read(&g).unwrap(), CrashLogReport::default());
        std::fs::write(data_path(&g, CRASH_LOG), V2).unwrap();
        assert_eq!(read(&g).unwrap().entries.len(), 1);
        let big = format!("{}\r\n{V2}", "x".repeat(READ_BYTES as usize));
        std::fs::write(data_path(&g, CRASH_LOG), big).unwrap();
        let r = read(&g).unwrap();
        assert!(r.more);
        assert_eq!(r.entries.len(), 1);
        assert!(read(&tmpdir("crashlog-plain")).is_err());
    }
}
