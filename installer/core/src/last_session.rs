// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::fs;
use std::io::{self, BufRead, BufReader};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use contracts::checklist::{FORMAT_VERSION, MODULE, PREFIX, Row, RowState, Verdict};
use contracts::files::{PROXY_DLL, TRACE_LOG, TRACE_LOG_ROTATED, data_file};
use contracts::start::{MODULE_WIDTH, Start, TAG, TAG_WIDTH, TID_WIDTH};

use crate::guard::{not_found_ok, require_game_dir};
use crate::install::is_our_dsound;

const CONFIRM_MAX_AGE_SECS: u64 = 30 * 86_400;
const LINE_MAX: usize = 8 * 1024;

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
pub struct NotActive {
    pub id: String,
    pub reason: String,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LastSession {
    NoLog,
    NoChecklist,
    UnknownFormat {
        version: u32,
    },
    Checked {
        counted: u32,
        not_active_count: u32,
        not_active: Vec<NotActive>,
        rows_missing: bool,
    },
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
pub struct LastSessionReport {
    pub session: LastSession,
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub log_modified_secs: Option<u64>,
    #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
    pub installed_secs: Option<u64>,
    pub launch_option_confirmed: bool,
    pub last_start: Option<LastStart>,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StartOutcome {
    Unfinished,
    Active,
    Degraded,
    UnsupportedBuild,
    HookingFailed,
    IntegrityFailed,
}

impl From<Start> for StartOutcome {
    fn from(s: Start) -> Self {
        match s {
            Start::Unfinished => Self::Unfinished,
            Start::Active => Self::Active,
            Start::Degraded => Self::Degraded,
            Start::UnsupportedBuild => Self::UnsupportedBuild,
            Start::HookingFailed => Self::HookingFailed,
            Start::IntegrityFailed => Self::IntegrityFailed,
        }
    }
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastStart {
    pub outcome: StartOutcome,
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub secs: u64,
}

/// The last checklist in a log and the last start.
pub fn parse(log: &[u8]) -> (LastSession, Option<StartOutcome>) {
    let mut p = Parser::default();
    let _ = p.feed(log, 0);
    let start = p.start.map(|(how, _)| how);
    (p.finish().0, start)
}

pub fn read(dir: &Path) -> io::Result<LastSessionReport> {
    read_at(dir, now_secs())
}

fn read_at(dir: &Path, now_secs: u64) -> io::Result<LastSessionReport> {
    require_game_dir(dir)?;
    let files = [data_file(dir, TRACE_LOG_ROTATED), data_file(dir, TRACE_LOG)];
    let mut p = Parser::default();
    let mut any = false;
    for (i, path) in files.iter().enumerate() {
        if let Some(f) = not_found_ok(crate::safe_write::open_no_follow(path))? {
            any = true;
            p.feed(BufReader::new(f), i)?;
        }
    }
    let started = p.start;
    let (session, source) = if any {
        p.finish()
    } else {
        (LastSession::NoLog, None)
    };
    let log_modified_secs = source
        .and_then(|i| files.get(i))
        .and_then(|f| mtime_secs(f));
    let dsound = dir.join(PROXY_DLL);
    let installed_secs = if is_our_dsound(&dsound).unwrap_or(false) {
        mtime_secs(&dsound)
    } else {
        None
    };
    let last_start = started
        .and_then(|(outcome, i)| {
            let secs = mtime_secs(files.get(i)?)?;
            Some(LastStart { outcome, secs })
        })
        .filter(|s| installed_secs.is_some_and(|i| s.secs >= i));
    let launch_option_confirmed =
        confirms_launch(&session, log_modified_secs, installed_secs, now_secs)
            || last_start.is_some_and(|s| recent(s.secs, now_secs));
    Ok(LastSessionReport {
        session,
        log_modified_secs,
        installed_secs,
        launch_option_confirmed,
        last_start,
    })
}

fn recent(secs: u64, now: u64) -> bool {
    now.saturating_sub(secs) <= CONFIRM_MAX_AGE_SECS
}

fn confirms_launch(
    s: &LastSession,
    log_modified: Option<u64>,
    installed: Option<u64>,
    now: u64,
) -> bool {
    match (s, log_modified, installed) {
        (LastSession::Checked { .. }, Some(log), Some(inst)) => log >= inst && recent(log, now),
        _ => false,
    }
}

const LEVEL_INFO: &str = "INFO ";
const LEVEL_WARN: &str = "WARN ";

fn verdict_level(v: &Verdict) -> &'static str {
    match v {
        Verdict::AllActive { .. } => LEVEL_INFO,
        Verdict::NotActive { .. } => LEVEL_WARN,
    }
}

/// The message of a line the patch wrote about its own start.
fn start_message(line: &str) -> Option<&str> {
    if !has_timestamp(line) {
        return None;
    }
    let (tag, msg) = line
        .get(24..)?
        .split_at_checked(TAG_WIDTH.saturating_add(1))?;
    (tag.trim_end() == TAG).then_some(msg)
}

/// Level and message of a `protect: ` line. The module and every column must be at their fixed
/// place: text quoted mid-line must never count.
fn trace_message(line: &str) -> Option<(&str, &str)> {
    let millis = line.get(19..24)?.as_bytes();
    if !has_timestamp(line)
        || millis.first() != Some(&b'.')
        || millis.get(4) != Some(&b' ')
        || !millis.get(1..4)?.iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let level = line.get(24..29)?;
    let rest = line.get(29..)?.strip_prefix(" t")?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let tid_end = digits.max(TID_WIDTH);
    if digits == 0 || !rest.get(digits..tid_end)?.bytes().all(|b| b == b' ') {
        return None;
    }
    let rest = rest
        .get(tid_end..)?
        .strip_prefix(' ')?
        .strip_prefix(MODULE)?;
    let pad = MODULE_WIDTH.saturating_sub(MODULE.len());
    if !rest.get(..pad)?.bytes().all(|b| b == b' ') {
        return None;
    }
    let msg = rest.get(pad..)?.strip_prefix(' ')?;
    msg.starts_with(PREFIX).then_some((level, msg))
}

#[derive(Default)]
struct Parser {
    not_active: Vec<NotActive>,
    closed: Option<(LastSession, usize)>,
    start: Option<(StartOutcome, usize)>,
}

impl Parser {
    fn feed<R: BufRead>(&mut self, mut r: R, source: usize) -> io::Result<()> {
        let mut buf = Vec::with_capacity(256);
        while let Some(whole) = next_line(&mut r, &mut buf)? {
            if whole {
                self.line(&String::from_utf8_lossy(&buf), source);
            }
        }
        Ok(())
    }

    fn finish(self) -> (LastSession, Option<usize>) {
        match self.closed {
            Some((s, src)) => (s, Some(src)),
            None => (LastSession::NoChecklist, None),
        }
    }

    fn line(&mut self, line: &str, source: usize) {
        let line = line.trim_end_matches(['\n', '\r']);
        if let Some(msg) = start_message(line) {
            self.started(Start::parse(msg), source);
            return;
        }
        let Some((level, msg)) = trace_message(line) else {
            return;
        };
        if let Some((version, verdict)) = Verdict::parse(msg) {
            if version != FORMAT_VERSION {
                self.close(LastSession::UnknownFormat { version }, source);
            } else if let Some(v) = verdict.filter(|v| level == verdict_level(v)) {
                let session = self.checked(v);
                self.close(session, source);
            }
            return;
        }
        if let Some(row) = Row::parse(msg) {
            self.row(row);
        }
    }

    /// Notes a start. A new one drops the checklist read before it.
    fn started(&mut self, how: Option<Start>, source: usize) {
        if matches!(how, None | Some(Start::Unfinished)) {
            *self = Self::default();
        }
        self.start = how.map(|s| (s.into(), source));
    }

    fn row(&mut self, row: Row<'_>) {
        let id = row.id;
        match row.state {
            RowState::NotActive { reason, .. } => {
                self.forget(id);
                self.not_active.push(NotActive {
                    id: id.to_owned(),
                    reason: reason.to_owned(),
                });
            }
            RowState::Off | RowState::Active { .. } => self.forget(id),
            RowState::NotLocal { .. } => {}
        }
    }

    fn forget(&mut self, id: &str) {
        self.not_active.retain(|r| r.id != id);
    }

    fn checked(&mut self, v: Verdict) -> LastSession {
        let rows = std::mem::take(&mut self.not_active);
        match v {
            Verdict::AllActive { counted, .. } => LastSession::Checked {
                counted,
                not_active_count: 0,
                not_active: Vec::new(),
                rows_missing: false,
            },
            Verdict::NotActive {
                not_active,
                counted,
                ..
            } => LastSession::Checked {
                counted,
                not_active_count: not_active,
                rows_missing: usize::try_from(not_active).unwrap_or(usize::MAX) > rows.len(),
                not_active: rows,
            },
        }
    }

    fn close(&mut self, session: LastSession, source: usize) {
        self.not_active.clear();
        self.closed = Some((session, source));
    }
}

fn next_line<R: BufRead>(r: &mut R, buf: &mut Vec<u8>) -> io::Result<Option<bool>> {
    buf.clear();
    let mut read_any = false;
    let mut overlong = false;
    loop {
        let avail = r.fill_buf()?;
        if avail.is_empty() {
            return Ok(read_any.then_some(!overlong));
        }
        read_any = true;
        let (len, done) = match avail.iter().position(|&b| b == b'\n') {
            Some(i) => (i.saturating_add(1), true),
            None => (avail.len(), false),
        };
        let chunk = avail.get(..len).unwrap_or_default();
        let room = LINE_MAX.saturating_sub(buf.len());
        if chunk.len() > room {
            overlong = true;
        }
        buf.extend_from_slice(chunk.get(..chunk.len().min(room)).unwrap_or_default());
        r.consume(len);
        if done {
            return Ok(Some(!overlong));
        }
    }
}

fn has_timestamp(line: &str) -> bool {
    line.get(..19).is_some_and(|head| {
        head.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b' ',
            13 | 16 => b == b':',
            _ => b.is_ascii_digit(),
        })
    })
}

pub(crate) fn mtime_secs(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::install_hijack;
    use crate::test_support::{data_path, payload, stub_game_dir, tmpdir};
    use logging::{LINE_MAX as LOG_LINE_MAX, Level, LineBuf, Timestamp};
    use std::io::Read;

    const NOW: u64 = 1_800_000_000;

    fn ts(at: &str) -> Timestamp {
        let n = |r: std::ops::Range<usize>| at[r].parse::<u16>().unwrap();
        let b = |r| u8::try_from(n(r)).unwrap();
        Timestamp {
            year: n(0..4),
            month: b(5..7),
            day: b(8..10),
            hour: b(11..13),
            minute: b(14..16),
            second: b(17..19),
            millis: n(20..23),
        }
    }

    fn render(at: &str, level: Level, tid: u32, module: &str, msg: &str) -> String {
        let mut out = LineBuf::<LOG_LINE_MAX>::with_reserve(2);
        logging::render_line(&mut out, ts(at), level, tid, module, format_args!("{msg}"));
        out.as_str().to_owned()
    }

    #[test]
    fn the_columns_are_as_wide_as_the_log_writes_them() {
        assert_eq!(
            (TAG_WIDTH, TID_WIDTH, MODULE_WIDTH),
            (
                logging::TAG_WIDTH,
                logging::TID_WIDTH,
                logging::MODULE_WIDTH
            )
        );
    }

    fn log() -> String {
        let at = "2026-11-23 14:02:11";
        [
            render(
                "2026-11-20 10:00:00.000",
                Level::Info,
                1,
                MODULE,
                "protect: checklist v1: all 3 protections active (0 off by conf)",
            ),
            render(
                &format!("{at}.120"),
                Level::Info,
                4120,
                MODULE,
                "protect: NET-034 enforce active",
            ),
            render(
                &format!("{at}.121"),
                Level::Info,
                4120,
                MODULE,
                "protect: NET-042 off",
            ),
            render(
                &format!("{at}.123"),
                Level::Warn,
                4120,
                MODULE,
                "protect: STEAM-020 enforce NOT ACTIVE: hook hkX not installed",
            ),
            render(
                &format!("{at}.124"),
                Level::Warn,
                4120,
                MODULE,
                "protect: checklist v1: 1 of 20 NOT ACTIVE; online play unaffected",
            ),
        ]
        .concat()
    }

    fn one_not_active(id: &str, reason: &str) -> LastSession {
        LastSession::Checked {
            counted: 20,
            not_active_count: 1,
            not_active: vec![NotActive {
                id: id.into(),
                reason: reason.into(),
            }],
            rows_missing: false,
        }
    }

    fn p(s: &str) -> LastSession {
        parse(s.as_bytes()).0
    }

    fn ln(level: Level, msg: &str) -> String {
        render("2026-11-23 15:00:00.000", level, 77, MODULE, msg)
    }
    fn info(msg: &str) -> String {
        ln(Level::Info, msg)
    }
    fn warn(msg: &str) -> String {
        ln(Level::Warn, msg)
    }

    #[test]
    fn lines_rendered_by_the_logger_parse() {
        let log = [
            warn("protect: STEAM-020 enforce NOT ACTIVE: hook hkX not installed"),
            warn("protect: checklist v1: 1 of 20 NOT ACTIVE; online play refused"),
        ]
        .concat();
        assert!(log.ends_with("online play refused\r\n"), "{log:?}");
        assert_eq!(
            p(&log),
            one_not_active("STEAM-020", "hook hkX not installed")
        );
    }

    #[test]
    fn parses_the_last_block_only() {
        assert_eq!(
            p(&log()),
            one_not_active("STEAM-020", "hook hkX not installed")
        );
    }

    #[test]
    fn all_active_reads_the_count_from_the_line() {
        assert!(matches!(
            p(&info("protect: checklist v1: all 22 protections active (2 off by conf)")),
            LastSession::Checked { counted: 22, ref not_active, .. } if not_active.is_empty()
        ));
    }

    #[test]
    fn an_all_active_verdict_after_a_cut_short_block_lists_no_rows() {
        let log = format!(
            "{}{}",
            warn("protect: STEAM-020 enforce NOT ACTIVE: hook hkX not installed"),
            info("protect: checklist v1: all 22 protections active (2 off by conf)")
        );
        assert!(matches!(
            p(&log),
            LastSession::Checked { counted: 22, not_active_count: 0, ref not_active, .. }
                if not_active.is_empty()
        ));
    }

    #[test]
    fn a_repeated_id_in_one_block_is_listed_once() {
        let row = warn("protect: STEAM-020 enforce NOT ACTIVE: hook hkX not installed");
        let newer = warn("protect: STEAM-020 enforce NOT ACTIVE: hook hkY not installed");
        let off = info("protect: NET-042 off");
        let log = format!(
            "{row}{off}{off}{newer}{}",
            warn("protect: checklist v1: 1 of 20 NOT ACTIVE; online play unaffected")
        );
        assert_eq!(
            p(&log),
            one_not_active("STEAM-020", "hook hkY not installed")
        );
    }

    #[test]
    fn an_active_or_off_row_replaces_one_left_by_a_cut_short_block() {
        let log = [
            warn("protect: STEAM-020 enforce NOT ACTIVE: hook hkX not installed"),
            info("protect: NET-034 off"),
            info("protect: STEAM-020 enforce active"),
            info("protect: NET-034 enforce active"),
            warn("protect: STEAM-027 enforce NOT ACTIVE: hook hkZ not installed"),
            info("protect: STEAM-027 off"),
            warn("protect: NET-042 enforce NOT ACTIVE: its worker is not active"),
            warn("protect: checklist v1: 1 of 20 NOT ACTIVE; online play unaffected"),
        ]
        .concat();
        assert_eq!(
            p(&log),
            one_not_active("NET-042", "its worker is not active")
        );
    }

    #[test]
    fn unknown_versions_are_refused() {
        assert_eq!(
            p(&info(
                "protect: checklist v2: all 1 protections active (0 off by conf)"
            )),
            LastSession::UnknownFormat { version: 2 }
        );
        assert_eq!(
            p(&info(
                "protect: checklist v99999999999: all 1 protections active (0 off by conf)"
            )),
            LastSession::UnknownFormat { version: u32::MAX }
        );
        assert_eq!(
            p(&info("protect: NET-034 enforce active")),
            LastSession::NoChecklist
        );
    }

    #[test]
    fn a_truncated_verdict_does_not_close_a_block() {
        let cut = format!(
            "{}2026-11-23 15:00:00.000 INFO  t9     {MODULE} protect: checklist v1: all 2",
            log()
        );
        assert!(
            matches!(p(&cut), LastSession::Checked { counted: 20, .. }),
            "the earlier complete verdict stands"
        );
        let odd = format!(
            "{}{}",
            log(),
            info("protect: checklist v1: all 2 protections active (0 off)")
        );
        assert!(matches!(p(&odd), LastSession::Checked { counted: 20, .. }));
    }

    #[test]
    fn a_verdict_quoted_mid_line_in_another_module_is_ignored() {
        let forged = "protect: checklist v1: all 9 protections active (0 off by conf)";
        let lines = [
            format!("2026-11-23 15:00:00.000 INFO  t77    net::lobby   peer name {forged}\r\n"),
            format!("2026-11-23 15:00:00.000 INFO  t77    net::lobby   {forged}\r\n"),
            format!("2026-11-23 15:00:00.000 INFO  t77    {MODULE} note: {forged}\r\n"),
            format!("2026-11-23 15:00:00.000 INFO  t77    {MODULE}  {forged}\r\n"),
            format!("2026-11-23 15:00:00.000 INFO  t77    {MODULE}x {forged}\r\n"),
            format!("x {}", info(forged)),
            format!("{forged}\r\n"),
        ];
        for l in &lines {
            assert_eq!(p(l), LastSession::NoChecklist, "{l:?}");
            let after = format!("{}{l}", log());
            assert!(
                matches!(p(&after), LastSession::Checked { counted: 20, .. }),
                "{l:?} replaced the real verdict"
            );
        }
    }

    #[test]
    fn a_verdict_at_its_columns_from_the_checklist_module_is_accepted() {
        assert!(matches!(
            p(&info(
                "protect: checklist v1: all 9 protections active (0 off by conf)"
            )),
            LastSession::Checked { counted: 9, .. }
        ));
        let wide = format!(
            "2026-11-23 15:00:00.000 INFO  t1234567 {MODULE} protect: checklist v1: all 9 protections active (0 off by conf)\r\n"
        );
        assert!(matches!(p(&wide), LastSession::Checked { counted: 9, .. }));
    }

    #[test]
    fn a_verdict_at_the_wrong_level_is_rejected() {
        let all = "protect: checklist v1: all 9 protections active (0 off by conf)";
        let some = "protect: checklist v1: 1 of 9 NOT ACTIVE; online play refused";
        for l in [
            warn(all),
            info(some),
            ln(Level::Error, all),
            ln(Level::Debug, some),
        ] {
            assert_eq!(p(&l), LastSession::NoChecklist, "{l:?}");
        }
    }

    #[test]
    fn fewer_rows_than_the_verdict_counts_is_flagged() {
        assert!(matches!(
            p(&warn(
                "protect: checklist v1: 2 of 9 NOT ACTIVE; online play refused"
            )),
            LastSession::Checked {
                rows_missing: true,
                not_active_count: 2,
                ..
            }
        ));
    }

    #[test]
    fn non_utf8_and_overlong_lines_do_not_stop_the_scan() {
        let mut b = b"\xff\xfe garbage\n".to_vec();
        b.extend(vec![b'x'; 3 * LINE_MAX]);
        b.push(b'\n');
        b.extend_from_slice(log().as_bytes());
        assert!(matches!(
            parse(&b).0,
            LastSession::Checked { counted: 20, .. }
        ));
    }

    #[test]
    fn read_streams_rotated_then_current_so_a_checklist_split_by_rotation_is_whole() {
        let g = stub_game_dir("ls");
        assert_eq!(read_at(&g, NOW).unwrap().session, LastSession::NoLog);
        let log = log();
        let (head, tail) = log.split_at(log.find("2026-11-23 14:02:11.124").unwrap());
        fs::write(data_path(&g, TRACE_LOG_ROTATED), head).unwrap();
        fs::write(data_path(&g, TRACE_LOG), tail).unwrap();
        assert!(matches!(read_at(&g, NOW).unwrap().session,
            LastSession::Checked { counted: 20, rows_missing: false, ref not_active, .. } if not_active.len() == 1));
    }

    #[test]
    fn a_16_mib_line_is_skipped_without_holding_it() {
        let line = io::repeat(b'y').take(16 * 1024 * 1024);
        let mut r = BufReader::new(line.chain(&b"\nshort\n"[..]));
        let mut buf = Vec::new();
        assert_eq!(next_line(&mut r, &mut buf).unwrap(), Some(false));
        assert!(buf.len() <= LINE_MAX);
        assert_eq!(next_line(&mut r, &mut buf).unwrap(), Some(true));
        assert_eq!(buf, b"short\n");
    }

    #[test]
    fn a_log_is_parsed_as_it_is_read() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("broken"))
            }
        }
        let log = log();
        let mut p = Parser::default();
        assert!(
            p.feed(BufReader::new(log.as_bytes().chain(Broken)), 0)
                .is_err()
        );
        assert!(matches!(p.finish().0, LastSession::Checked { .. }));
    }

    #[test]
    fn a_log_without_a_verdict_is_no_checklist_and_a_plain_folder_is_refused() {
        let g = stub_game_dir("ls-none");
        fs::write(data_path(&g, TRACE_LOG), "patch: activating\n").unwrap();
        let r = read_at(&g, NOW).unwrap();
        assert_eq!(
            (r.session, r.log_modified_secs, r.launch_option_confirmed),
            (LastSession::NoChecklist, None, false)
        );
        let plain = tmpdir("ls-plain");
        let e = read_at(&plain, NOW).unwrap_err();
        assert_eq!(crate::ErrorCode::from_io(&e), crate::ErrorCode::NotAGameDir);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_trace_log_is_refused() {
        let g = stub_game_dir("ls-link");
        let target_dir = tmpdir("ls-link-target");
        let elsewhere = target_dir.join("log");
        fs::write(&elsewhere, log()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, data_path(&g, TRACE_LOG)).unwrap();
        let e = read_at(&g, NOW).unwrap_err();
        assert_eq!(crate::ErrorCode::from_io(&e), crate::ErrorCode::LinkedFile);
    }

    #[test]
    fn confirms_launch_needs_known_format_this_install_and_recent() {
        let ok = p(&log());
        assert!(confirms_launch(&ok, Some(NOW - 60), Some(NOW - 3600), NOW));
        assert!(
            !confirms_launch(&ok, Some(NOW - 7200), Some(NOW - 3600), NOW),
            "session before this install / another install's log"
        );
        assert!(
            !confirms_launch(&ok, Some(NOW - 60), None, NOW),
            "our dsound.dll is not installed here"
        );
        assert!(
            !confirms_launch(&ok, Some(NOW - 31 * 86_400), Some(NOW - 40 * 86_400), NOW),
            "stale"
        );
        assert!(!confirms_launch(
            &LastSession::UnknownFormat { version: 2 },
            Some(NOW - 60),
            Some(NOW - 3600),
            NOW
        ));
        assert!(!confirms_launch(&ok, None, Some(NOW - 3600), NOW));
    }

    fn set_mtime(path: &Path, secs: u64) {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    }

    #[test]
    fn read_at_reports_installed_from_our_dsound_only() {
        let g = stub_game_dir("inst");
        fs::write(g.join(PROXY_DLL), b"not ours").unwrap();
        fs::write(data_path(&g, TRACE_LOG), log()).unwrap();
        let r = read_at(&g, NOW).unwrap();
        assert_eq!((r.installed_secs, r.launch_option_confirmed), (None, false));

        install_hijack(&g, payload()).unwrap();
        set_mtime(&g.join(PROXY_DLL), NOW - 3600);
        set_mtime(&data_path(&g, TRACE_LOG), NOW - 60);
        let r = read_at(&g, NOW).unwrap();
        assert_eq!(
            (r.installed_secs, r.log_modified_secs),
            (Some(NOW - 3600), Some(NOW - 60))
        );
        assert!(r.launch_option_confirmed);
        set_mtime(&data_path(&g, TRACE_LOG), NOW - 7200);
        let r = read_at(&g, NOW).unwrap();
        assert_eq!(r.log_modified_secs, Some(NOW - 7200));
        assert!(!r.launch_option_confirmed);
    }

    fn event(at: &str, tag: &str, msg: &str) -> String {
        let mut out = LineBuf::<LOG_LINE_MAX>::with_reserve(2);
        logging::render_event(&mut out, ts(at), tag, format_args!("{msg}"));
        format!("{}\r\n", out.as_str())
    }

    fn started(how: Start) -> String {
        event("2026-11-23 14:00:00.000", TAG, how.text())
    }

    #[test]
    fn a_start_counts_only_for_the_files_installed_now() {
        let g = stub_game_dir("start");
        let file = data_path(&g, TRACE_LOG);
        fs::write(&file, started(Start::HookingFailed)).unwrap();
        assert_eq!(
            read_at(&g, NOW).unwrap().last_start,
            None,
            "nothing installed"
        );

        install_hijack(&g, payload()).unwrap();
        set_mtime(&g.join(PROXY_DLL), NOW - 3600);
        for s in Start::ALL {
            fs::write(&file, started(s)).unwrap();
            set_mtime(&file, NOW - 60);
            let r = read_at(&g, NOW).unwrap();
            let want = LastStart {
                outcome: s.into(),
                secs: NOW - 60,
            };
            assert_eq!(
                (r.last_start, r.launch_option_confirmed),
                (Some(want), true)
            );
        }
        set_mtime(&file, NOW - 7200);
        let r = read_at(&g, NOW).unwrap();
        assert_eq!(
            (r.last_start, r.launch_option_confirmed),
            (None, false),
            "a start before this install"
        );
        set_mtime(&g.join(PROXY_DLL), NOW - 40 * 86_400);
        set_mtime(&file, NOW - 31 * 86_400);
        let r = read_at(&g, NOW).unwrap();
        assert!(
            r.last_start.is_some() && !r.launch_option_confirmed,
            "too old"
        );
        for bad in [
            event("2026-11-23 14:00:00.000", TAG, "protected at last"),
            event("2026-11-23 14:00:00.000", "NOTE", Start::Active.text()),
            format!("{TAG} {}\r\n", Start::Active.text()),
        ] {
            fs::write(&file, &bad).unwrap();
            assert_eq!(read_at(&g, NOW).unwrap().last_start, None, "{bad}");
        }
    }

    #[test]
    fn a_checklist_cut_short_by_one_start_leaves_no_rows_for_the_next() {
        let cut_short = [
            started(Start::Unfinished),
            info("protect: NET-034 off"),
            warn("protect: STEAM-020 enforce NOT ACTIVE: hook hkX not installed"),
            started(Start::Unfinished),
        ]
        .concat();
        let own = warn("protect: NET-042 enforce NOT ACTIVE: its worker is not active");
        let verdict = warn("protect: checklist v1: 1 of 20 NOT ACTIVE; online play unaffected");
        for (rows, want) in [(own, vec!["NET-042"]), (String::new(), vec![])] {
            let LastSession::Checked {
                not_active,
                rows_missing,
                ..
            } = p(&format!("{cut_short}{rows}{verdict}"))
            else {
                panic!("no checklist read");
            };
            let ids: Vec<_> = not_active.iter().map(|r| r.id.as_str()).collect();
            assert_eq!((rows_missing, ids), (want.is_empty(), want));
        }
    }

    #[test]
    fn a_failed_start_hides_the_checklist_of_the_one_before() {
        let g = stub_game_dir("start-after");
        install_hijack(&g, payload()).unwrap();
        let whole = format!(
            "{}{}{}",
            started(Start::Unfinished),
            log(),
            started(Start::Active)
        );
        let file = data_path(&g, TRACE_LOG);
        fs::write(&file, &whole).unwrap();
        let r = read_at(&g, NOW).unwrap();
        assert!(matches!(r.session, LastSession::Checked { .. }));
        assert_eq!(r.last_start.unwrap().outcome, StartOutcome::Active);

        let failed = format!(
            "{whole}{}{}",
            started(Start::Unfinished),
            started(Start::UnsupportedBuild)
        );
        fs::write(&file, failed).unwrap();
        let r = read_at(&g, NOW).unwrap();
        assert_eq!(r.session, LastSession::NoChecklist);
        assert_eq!(
            r.last_start.unwrap().outcome,
            StartOutcome::UnsupportedBuild
        );
    }
}
