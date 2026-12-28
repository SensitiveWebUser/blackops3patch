// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::fs;
use std::io::{self, BufRead, BufReader};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use contracts::checklist::{FORMAT_VERSION, MODULE, VERDICT_LEAD};
use contracts::files::{PROXY_DLL, TRACE_LOG, TRACE_LOG_ROTATED, data_file};
use contracts::protect::SUMMARY_MODULE;
use contracts::start::{Start, TAG, TAG_WIDTH};

use crate::guard::{not_found_ok, require_game_dir};
use crate::install::is_our_dsound;
use crate::labs::BetaId;

pub const CONFIRM_MAX_AGE_SECS: u64 = 30 * 86_400;
pub const LINE_MAX: usize = 8 * 1024;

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
        at: Option<String>,
        counted: u32,
        off: u32,
        not_active_count: u32,
        not_active: Vec<NotActive>,
        online_refused: bool,
        rows_missing: bool,
    },
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct BetaActivity {
    pub id: BetaId,
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub blocked: u64,
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub would: u64,
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub recorded: u64,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
pub struct LastSessionReport {
    pub session: LastSession,
    pub beta_activity: Vec<BetaActivity>,
    /// Whether that start counted at all: it does so only with the debug log on.
    pub activity_counted: bool,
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

#[cfg(test)]
pub fn parse<R: BufRead>(lines: R) -> LastSession {
    let mut p = Parser::default();
    let _ = p.feed(lines, 0);
    p.finish().0
}

#[cfg(test)]
pub fn parse_activity<R: BufRead>(lines: R) -> Vec<BetaActivity> {
    let mut p = Parser::default();
    let _ = p.feed(lines, 0);
    p.finish().2
}

pub fn read(dir: &Path) -> io::Result<LastSessionReport> {
    read_at(dir, now_secs())
}

pub fn read_at(dir: &Path, now_secs: u64) -> io::Result<LastSessionReport> {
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
    let activity_counted = p.counted;
    let (session, source, beta_activity) = if any {
        p.finish()
    } else {
        (LastSession::NoLog, None, Vec::new())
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
        beta_activity,
        activity_counted,
        log_modified_secs,
        installed_secs,
        launch_option_confirmed,
        last_start,
    })
}

fn recent(secs: u64, now: u64) -> bool {
    now.saturating_sub(secs) <= CONFIRM_MAX_AGE_SECS
}

pub fn confirms_launch(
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

enum Verdict {
    AllActive {
        counted: u32,
        off: u32,
    },
    NotActive {
        not_active: u32,
        counted: u32,
        online_refused: bool,
    },
}

impl Verdict {
    fn level(&self) -> &'static str {
        match self {
            Verdict::AllActive { .. } => LEVEL_INFO,
            Verdict::NotActive { .. } => LEVEL_WARN,
        }
    }
}

const LEVEL_INFO: &str = "INFO ";
const LEVEL_WARN: &str = "WARN ";
const TID_WIDTH: usize = 5;
const MODULE_WIDTH: usize = 12;

/// The message of a line the patch wrote about its own start.
fn start_message(line: &str) -> Option<&str> {
    timestamp(line)?;
    let (tag, msg) = line
        .get(24..)?
        .split_at_checked(TAG_WIDTH.saturating_add(1))?;
    (tag.trim_end() == TAG).then_some(msg)
}

/// Level and message of a `protect: ` line from exactly `module`, every column at its fixed place,
/// so text quoted mid-line can never forge one.
fn trace_message<'a>(line: &'a str, module: &str) -> Option<(&'a str, &'a str)> {
    timestamp(line)?;
    let millis = line.get(19..24)?.as_bytes();
    if millis.first() != Some(&b'.')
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
        .strip_prefix(module)?;
    let pad = MODULE_WIDTH.saturating_sub(module.len());
    if !rest.get(..pad)?.bytes().all(|b| b == b' ') {
        return None;
    }
    let msg = rest.get(pad..)?.strip_prefix(' ')?;
    msg.starts_with("protect: ").then_some((level, msg))
}

#[derive(Clone, Copy, Default)]
struct Counts {
    blocked: u64,
    would: u64,
    recorded: u64,
}

#[derive(Default)]
struct Parser {
    not_active: Vec<NotActive>,
    off_ids: Vec<String>,
    closed: Option<(LastSession, usize)>,
    activity: [Option<Counts>; BetaId::ALL.len()],
    start: Option<(StartOutcome, usize)>,
    /// A checklist with its active rows is written only with the debug log on.
    active_rows: bool,
    counted: bool,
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

    fn finish(self) -> (LastSession, Option<usize>, Vec<BetaActivity>) {
        match self.closed {
            Some((s, src)) => {
                let activity = BetaId::ALL
                    .into_iter()
                    .zip(self.activity)
                    .filter_map(|(id, c)| {
                        c.map(|c| BetaActivity {
                            id,
                            blocked: c.blocked,
                            would: c.would,
                            recorded: c.recorded,
                        })
                    })
                    .collect();
                (s, Some(src), activity)
            }
            None => (LastSession::NoChecklist, None, Vec::new()),
        }
    }

    fn line(&mut self, line: &str, source: usize) {
        let line = line.trim_end_matches(['\n', '\r']);
        if let Some(msg) = start_message(line) {
            self.started(Start::parse(msg), source);
            return;
        }
        let Some((level, msg)) = trace_message(line, MODULE) else {
            if let Some((LEVEL_INFO, msg)) = trace_message(line, SUMMARY_MODULE) {
                self.summary(msg);
            }
            return;
        };
        if let Some((version, rest)) = verdict_version(msg) {
            if version != FORMAT_VERSION {
                self.close(LastSession::UnknownFormat { version }, source);
            } else if let Some(v) = parse_verdict(rest).filter(|v| level == v.level()) {
                let session = self.checked(v, timestamp(line));
                self.close(session, source);
            }
            return;
        }
        self.row(msg.get("protect: ".len()..).unwrap_or_default());
    }

    /// A new start makes the checklist before it history.
    fn started(&mut self, how: Option<Start>, source: usize) {
        if matches!(how, None | Some(Start::Unfinished)) {
            self.closed = None;
            self.activity = Default::default();
            self.active_rows = false;
            self.counted = false;
        }
        self.start = how.map(|s| (s.into(), source));
    }

    fn row(&mut self, body: &str) {
        let Some((id, rest)) = body.split_once(' ') else {
            return;
        };
        if !is_id(id) {
            return;
        }
        if rest == "off" {
            self.forget(id);
            self.off_ids.push(id.to_owned());
        } else if let Some((_mode, reason)) = rest.split_once(" NOT ACTIVE: ") {
            self.forget(id);
            self.not_active.push(NotActive {
                id: id.to_owned(),
                reason: reason.to_owned(),
            });
        } else if rest.ends_with(" active") {
            self.forget(id);
            self.active_rows = true;
        }
    }

    fn summary(&mut self, msg: &str) {
        let Some((id, rest)) = msg
            .strip_prefix("protect: ")
            .and_then(|b| b.split_once(' '))
        else {
            return;
        };
        let Some(slot) = BetaId::ALL
            .iter()
            .position(|b| b.as_str() == id)
            .and_then(|i| self.activity.get_mut(i))
        else {
            return;
        };
        let Some((secs, rest)) = rest.strip_prefix("last ").and_then(|r| r.split_once("s: "))
        else {
            return;
        };
        let counts = rest.split_once(" (").map_or(rest, |(c, _)| c);
        let mut parts = counts.split(", ");
        let lead = parts.next().and_then(|p| p.strip_prefix("checked "));
        let passed = parts.next().and_then(|p| p.strip_prefix("passed "));
        if number(secs).is_none()
            || lead.and_then(count).is_none()
            || passed.and_then(count).is_none()
        {
            return;
        }
        let sums = slot.get_or_insert_default();
        for part in parts {
            for (verb, sum) in [
                ("blocked ", &mut sums.blocked),
                ("would block ", &mut sums.would),
                ("recorded ", &mut sums.recorded),
            ] {
                if let Some(n) = part.strip_prefix(verb).and_then(count) {
                    *sum = sum.saturating_add(n);
                }
            }
        }
    }

    fn forget(&mut self, id: &str) {
        self.not_active.retain(|r| r.id != id);
        self.off_ids.retain(|o| o != id);
    }

    fn checked(&mut self, v: Verdict, at: Option<String>) -> LastSession {
        let rows = std::mem::take(&mut self.not_active);
        match v {
            Verdict::AllActive { counted, off } => LastSession::Checked {
                at,
                counted,
                off,
                not_active_count: 0,
                not_active: Vec::new(),
                online_refused: false,
                rows_missing: false,
            },
            Verdict::NotActive {
                not_active,
                counted,
                online_refused,
            } => LastSession::Checked {
                at,
                counted,
                off: u32::try_from(self.off_ids.len()).unwrap_or(u32::MAX),
                not_active_count: not_active,
                rows_missing: usize::try_from(not_active).unwrap_or(usize::MAX) > rows.len(),
                not_active: rows,
                online_refused,
            },
        }
    }

    fn close(&mut self, session: LastSession, source: usize) {
        self.not_active.clear();
        self.off_ids.clear();
        self.activity = Default::default();
        self.counted = std::mem::take(&mut self.active_rows);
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

fn verdict_version(msg: &str) -> Option<(u32, &str)> {
    let rest = msg.strip_prefix(VERDICT_LEAD)?;
    let (n, rest) = rest.split_once(": ")?;
    Some((digits(n)?.parse().unwrap_or(u32::MAX), rest))
}

fn parse_verdict(rest: &str) -> Option<Verdict> {
    if let Some(r) = rest.strip_prefix("all ") {
        let (counted, r) = r.split_once(" protections active (")?;
        let off = r.strip_suffix(" off by conf)")?;
        return Some(Verdict::AllActive {
            counted: number(counted)?,
            off: number(off)?,
        });
    }
    let (not_active, r) = rest.split_once(" of ")?;
    let (counted, r) = r.split_once(" NOT ACTIVE; online play ")?;
    let online_refused = match r {
        "refused" => true,
        "unaffected" => false,
        _ => return None,
    };
    Some(Verdict::NotActive {
        not_active: number(not_active)?,
        counted: number(counted)?,
        online_refused,
    })
}

fn digits(s: &str) -> Option<&str> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then_some(s)
}

fn number(s: &str) -> Option<u32> {
    digits(s)?.parse().ok()
}

fn count(s: &str) -> Option<u64> {
    Some(digits(s)?.parse().unwrap_or(u64::MAX))
}

fn is_id(s: &str) -> bool {
    s.split_once('-').is_some_and(|(a, n)| {
        !a.is_empty()
            && a.bytes().all(|b| b.is_ascii_uppercase())
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
    })
}

fn timestamp(line: &str) -> Option<String> {
    let head = line.get(..19)?;
    let ok = head.bytes().enumerate().all(|(i, b)| match i {
        4 | 7 => b == b'-',
        10 => b == b' ',
        13 | 16 => b == b':',
        _ => b.is_ascii_digit(),
    });
    ok.then(|| head.to_owned())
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
    use std::io::Write;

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

    fn p(s: &str) -> LastSession {
        parse(s.as_bytes())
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

    fn sum(msg: &str) -> String {
        render(
            "2026-11-23 15:00:05.000",
            Level::Info,
            88,
            SUMMARY_MODULE,
            msg,
        )
    }

    #[test]
    fn lines_rendered_by_the_logger_parse() {
        let log = [
            warn("protect: STEAM-020 enforce NOT ACTIVE: hook hkX not installed"),
            warn("protect: checklist v1: 1 of 20 NOT ACTIVE; online play refused"),
            sum("protect: NET-042 last 5s: checked 4, passed 1, would block 3"),
        ]
        .concat();
        assert!(log.ends_with("would block 3\r\n"), "{log:?}");
        assert_eq!(
            p(&log),
            LastSession::Checked {
                at: Some("2026-11-23 15:00:00".into()),
                counted: 20,
                off: 0,
                not_active_count: 1,
                not_active: vec![NotActive {
                    id: "STEAM-020".into(),
                    reason: "hook hkX not installed".into()
                }],
                online_refused: true,
                rows_missing: false,
            }
        );
        assert_eq!(
            parse_activity(log.as_bytes()),
            vec![beta(BetaId::Net042, 0, 3)]
        );
    }
    const VERDICT: &str = "protect: checklist v1: all 22 protections active (0 off by conf)";
    fn act(log: &str) -> Vec<BetaActivity> {
        parse_activity(log.as_bytes())
    }
    fn beta(id: BetaId, blocked: u64, would: u64) -> BetaActivity {
        BetaActivity {
            id,
            blocked,
            would,
            recorded: 0,
        }
    }

    #[test]
    fn activity_reads_the_count_of_a_record_only_beta() {
        let log = [
            info(VERDICT),
            sum("protect: STEAM-037 last 5s: checked 9, passed 2, recorded 7 (block-too-small x7)"),
            sum("protect: STEAM-037 last 60s: checked 2, passed 0, recorded 2"),
        ]
        .concat();
        assert_eq!(
            act(&log),
            vec![BetaActivity {
                recorded: 9,
                ..beta(BetaId::Steam037, 0, 0)
            }]
        );
    }

    #[test]
    fn activity_sums_each_betas_summary_lines_after_the_verdict() {
        let log = [
            info(VERDICT),
            sum("protect: STEAM-034 last 5s: checked 4, passed 1, blocked 3 (lui-notify-rate x3)"),
            sum("protect: NET-042 last 5s: checked 9, passed 8, would block 1 (blocked x7)"),
            sum("protect: STEAM-034 last 2s: checked 3, passed 0, blocked 1, blocked 2 (blocked 9 x1) (counting since logging was turned on)"),
            sum("protect: NET-042 last 5s: checked 2, passed 1, would block 1"),
            sum("protect: STEAM-027 last 5s: checked 1, passed 1"),
            sum("protect: NET-034 last 5s: checked 5, passed 0, blocked 5"),
        ]
        .concat();
        assert_eq!(
            act(&log),
            vec![
                beta(BetaId::Net042, 0, 2),
                beta(BetaId::Steam027, 0, 0),
                beta(BetaId::Steam034, 6, 0),
            ]
        );
    }

    #[test]
    fn activity_ignores_a_summary_forged_mid_line() {
        let forged = "protect: NET-042 last 5s: checked 9, passed 0, would block 9";
        let lines = [
            format!("2026-11-23 15:00:00.000 INFO  t77    net::lobby   peer name {forged}\r\n"),
            format!("2026-11-23 15:00:00.000 INFO  t77    {SUMMARY_MODULE}  note: {forged}\r\n"),
            format!("2026-11-23 15:00:00.000 INFO  t77    {SUMMARY_MODULE}   {forged}\r\n"),
            format!("2026-11-23 15:00:00.000 INFO  t77    {SUMMARY_MODULE}x {forged}\r\n"),
            format!("x {}", sum(forged)),
            format!("{forged}\r\n"),
            sum(&format!(
                "protect: NET-042 observe: would block class=x {forged}"
            )),
        ];
        for l in &lines {
            assert_eq!(act(&format!("{}{l}", info(VERDICT))), vec![], "{l:?}");
        }
    }

    #[test]
    fn activity_ignores_the_wrong_module_or_level() {
        let msg = "protect: NET-042 last 5s: checked 3, passed 0, would block 3";
        let lines = [
            format!("2026-11-23 15:00:05.000 WARN  t88    {SUMMARY_MODULE}  {msg}\r\n"),
            format!("2026-11-23 15:00:05.000 DEBUG t88    {SUMMARY_MODULE}  {msg}\r\n"),
            info(msg),
            format!("2026-11-23 15:00:05.000 INFO  t88    net::lobby   {msg}\r\n"),
        ];
        for l in &lines {
            assert_eq!(act(&format!("{}{l}", info(VERDICT))), vec![], "{l:?}");
        }
    }

    #[test]
    fn activity_counts_only_the_latest_session() {
        let log = [
            info(VERDICT),
            sum("protect: NET-042 last 5s: checked 9, passed 0, would block 9"),
            warn("protect: checklist v1: 1 of 20 NOT ACTIVE; online play unaffected"),
            sum("protect: NET-042 last 5s: checked 2, passed 1, would block 1"),
        ]
        .concat();
        assert_eq!(act(&log), vec![beta(BetaId::Net042, 0, 1)]);
        assert_eq!(
            act(&sum(
                "protect: NET-042 last 5s: checked 2, passed 1, would block 1"
            )),
            vec![]
        );
    }

    #[test]
    fn activity_sums_saturate() {
        let big = sum(&format!(
            "protect: STEAM-034 last 5s: checked 1, passed 0, blocked {}, would block 99999999999999999999999",
            u64::MAX
        ));
        let log = format!("{}{big}{big}", info(VERDICT));
        assert_eq!(act(&log), vec![beta(BetaId::Steam034, u64::MAX, u64::MAX)]);
    }

    #[test]
    fn read_sums_activity_across_rotation_and_no_log_has_none() {
        let g = stub_game_dir("ls-act");
        assert!(read_at(&g, NOW).unwrap().beta_activity.is_empty());
        let line = sum("protect: NET-042 last 5s: checked 2, passed 1, would block 1");
        fs::write(
            data_path(&g, TRACE_LOG_ROTATED),
            format!("{}{line}", info(VERDICT)),
        )
        .unwrap();
        fs::write(data_path(&g, TRACE_LOG), &line).unwrap();
        assert_eq!(
            read_at(&g, NOW).unwrap().beta_activity,
            vec![beta(BetaId::Net042, 0, 2)]
        );
    }

    #[test]
    fn parses_the_last_block_only() {
        assert_eq!(
            p(&log()),
            LastSession::Checked {
                at: Some("2026-11-23 14:02:11".into()),
                counted: 20,
                off: 1,
                not_active_count: 1,
                not_active: vec![NotActive {
                    id: "STEAM-020".into(),
                    reason: "hook hkX not installed".into()
                }],
                online_refused: false,
                rows_missing: false,
            }
        );
    }

    #[test]
    fn all_active_reads_the_counts_from_the_line() {
        assert!(matches!(
            p(&info("protect: checklist v1: all 22 protections active (2 off by conf)")),
            LastSession::Checked { counted: 22, off: 2, ref not_active, at: Some(_), .. } if not_active.is_empty()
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
            LastSession::Checked { counted: 22, off: 2, not_active_count: 0, ref not_active, .. }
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
            LastSession::Checked {
                at: Some("2026-11-23 15:00:00".into()),
                counted: 20,
                off: 1,
                not_active_count: 1,
                not_active: vec![NotActive {
                    id: "STEAM-020".into(),
                    reason: "hook hkY not installed".into()
                }],
                online_refused: false,
                rows_missing: false,
            }
        );
    }

    #[test]
    fn an_active_row_replaces_one_left_by_a_cut_short_block() {
        let log = [
            warn("protect: STEAM-020 enforce NOT ACTIVE: hook hkX not installed"),
            info("protect: NET-034 off"),
            info("protect: STEAM-020 enforce active"),
            info("protect: NET-034 enforce active"),
            warn("protect: NET-042 enforce NOT ACTIVE: its worker is not active"),
            warn("protect: checklist v1: 1 of 20 NOT ACTIVE; online play unaffected"),
        ]
        .concat();
        assert_eq!(
            p(&log),
            LastSession::Checked {
                at: Some("2026-11-23 15:00:00".into()),
                counted: 20,
                off: 0,
                not_active_count: 1,
                not_active: vec![NotActive {
                    id: "NET-042".into(),
                    reason: "its worker is not active".into()
                }],
                online_refused: false,
                rows_missing: false,
            }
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
                online_refused: true,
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
            parse(&b[..]),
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
    fn read_handles_a_16_mib_log_without_holding_it() {
        let g = stub_game_dir("ls-big");
        let mut big = fs::File::create(data_path(&g, TRACE_LOG)).unwrap();
        for _ in 0..(16 * 1024 * 1024 / 64) {
            big.write_all(&[b'y'; 63]).unwrap();
            big.write_all(b"\n").unwrap();
        }
        big.write_all(log().as_bytes()).unwrap();
        drop(big);
        assert!(matches!(
            read_at(&g, NOW).unwrap().session,
            LastSession::Checked { .. }
        ));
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
    fn a_start_with_the_debug_log_off_counted_nothing() {
        let g = stub_game_dir("start-counted");
        let at = "2026-11-23 14:00:00.000";
        let line = |m: &str| render(at, Level::Info, 1, MODULE, m);
        let file = data_path(&g, TRACE_LOG);
        let off = format!("{}{}", started(Start::Unfinished), line(VERDICT));
        fs::write(&file, &off).unwrap();
        let r = read_at(&g, NOW).unwrap();
        assert!(matches!(r.session, LastSession::Checked { .. }));
        assert!(!r.activity_counted);
        let row = line("protect: NET-034 enforce active");
        fs::write(&file, format!("{off}{row}{}", line(VERDICT))).unwrap();
        assert!(
            read_at(&g, NOW).unwrap().activity_counted,
            "turned on later"
        );
        fs::write(&file, format!("{off}{row}{}{off}", line(VERDICT))).unwrap();
        assert!(!read_at(&g, NOW).unwrap().activity_counted);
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

    #[test]
    fn beta_activity_json_round_trips() {
        let all: Vec<BetaActivity> = BetaId::ALL
            .iter()
            .zip(1u64..)
            .map(|(&id, n)| BetaActivity {
                recorded: n + 1,
                ..beta(id, n << 40, n)
            })
            .collect();
        let json = serde_json::to_string(&all).unwrap();
        assert!(json.starts_with(
            r#"[{"id":"NET-042","blocked":1099511627776,"would":1,"recorded":2},{"id":"STEAM-027","#
        ));
        let back: Vec<BetaActivity> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, all);
        for b in &all {
            let one = serde_json::to_value(b).unwrap();
            assert_eq!(one["id"], b.id.as_str());
            assert_eq!(one.as_object().unwrap().len(), 4);
        }
    }
}
