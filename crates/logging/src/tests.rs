// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use super::*;
use crate::fake::{FakeClock, MemorySink, TS, TempDir};
use core::sync::atomic::AtomicBool;
use proptest::prelude::*;
use std::sync::Mutex as StdMutex;

fn clock() -> FakeClock {
    FakeClock {
        time: TS,
        thread: 4321,
    }
}

fn logger(max: u64) -> Logger<MemorySink, FakeClock> {
    Logger::new(MemorySink::default(), clock(), max)
}

fn sink<R>(l: &Logger<MemorySink, FakeClock>, f: impl FnOnce(&mut MemorySink) -> R) -> R {
    let mut st = l.state.lock().unwrap();
    f(&mut st.sink)
}

fn text(l: &Logger<MemorySink, FakeClock>) -> String {
    sink(l, |s| String::from_utf8(s.written.clone()).unwrap())
}

const HEAD: &str = "2026-11-14 13:05:22.123 ";
const OPENED: &str = "2026-11-14 13:05:22.123 LOG         log opened\r\n";

#[test]
fn line_format_snapshot() {
    let mut b = LineBuf::<LINE_MAX>::with_reserve(2);
    render_line(
        &mut b,
        TS,
        Level::Info,
        4321,
        "net",
        format_args!("invite: DROP accept from non-{}", "friend"),
    );
    assert_eq!(
        b.as_str(),
        "2026-11-14 13:05:22.123 INFO  t4321  net          invite: DROP accept from non-friend\r\n"
    );
}

#[test]
fn every_level_is_five_columns_and_long_fields_are_not_cut() {
    let render = |level, tid, module| {
        let mut b = LineBuf::<LINE_MAX>::with_reserve(2);
        render_line(&mut b, TS, level, tid, module, format_args!("m"));
        b.as_str().to_owned()
    };
    assert_eq!(
        render(Level::Error, 7, "m"),
        format!("{HEAD}ERROR t7     m            m\r\n")
    );
    assert_eq!(
        render(Level::Warn, 7, "m"),
        format!("{HEAD}WARN  t7     m            m\r\n")
    );
    assert_eq!(
        render(Level::Debug, 1234567, "steam::friends"),
        format!("{HEAD}DEBUG t1234567 steam::friends m\r\n")
    );
}

#[test]
fn a_long_message_gives_exactly_512_bytes_ending_in_dots_and_crlf() {
    let mut b = LineBuf::<LINE_MAX>::with_reserve(2);
    let long = "x".repeat(1000);
    render_line(&mut b, TS, Level::Info, 1, "net", format_args!("{long}"));
    assert_eq!(b.len(), LINE_MAX);
    assert!(b.as_str().ends_with("xxx...\r\n"));
}

#[test]
fn control_characters_cannot_forge_a_line() {
    let forged = "\r\n2026-01-01 00:00:00.000 INFO  t1     lifecycle::live protect: ...";
    let mut b = LineBuf::<LINE_MAX>::with_reserve(2);
    render_line(
        &mut b,
        TS,
        Level::Info,
        1,
        "net",
        format_args!("name={forged}"),
    );
    let line = b.as_str();
    assert_eq!(line.matches("\r\n").count(), 1, "{line:?}");
    assert!(line.ends_with("\r\n"));
    assert!(!line.trim_end_matches("\r\n").contains(['\r', '\n']));
    assert_eq!(
        line,
        format!(
            "{HEAD}INFO  t1     net          name=\\x0d\\x0a{}\r\n",
            &forged[2..]
        )
    );

    let mut b = LineBuf::<LINE_MAX>::with_reserve(2);
    render_line(
        &mut b,
        TS,
        Level::Info,
        1,
        "a\nb",
        format_args!("x\ty\u{1b}[2J\u{0}"),
    );
    assert_eq!(
        b.as_str(),
        format!("{HEAD}INFO  t1     a\\x0ab       x\ty\\x1b[2J\\x00\r\n")
    );

    let mut b = LineBuf::<LINE_MAX>::with_reserve(2);
    let long = "\n".repeat(400);
    render_line(&mut b, TS, Level::Info, 1, "net", format_args!("{long}"));
    assert_eq!(b.len(), LINE_MAX);
    assert!(b.as_str().ends_with("...\r\n"));
    assert_eq!(b.as_str().matches('\n').count(), 1);
}

#[test]
fn timestamp_fields_are_zero_padded() {
    let ts = Timestamp {
        year: 7,
        month: 1,
        day: 2,
        hour: 3,
        minute: 4,
        second: 5,
        millis: 6,
    };
    let mut b = LineBuf::<LINE_MAX>::with_reserve(2);
    render_line(&mut b, ts, Level::Info, 1, "a", format_args!(""));
    assert!(b.as_str().starts_with("0007-01-02 03:04:05.006 INFO "));
}

#[test]
fn the_first_line_opens_the_file_after_a_session_marker() {
    let l = logger(MAX_BYTES);
    l.emit(Level::Info, "net", format_args!("hello {}", 1));
    assert_eq!(
        text(&l),
        format!("{OPENED}{HEAD}INFO  t4321  net          hello 1\r\n")
    );
    l.emit(Level::Warn, "net", format_args!("again"));
    assert_eq!(sink(&l, |s| s.opens), 1);
    assert!(text(&l).ends_with("WARN  t4321  net          again\r\n"));
}

#[test]
fn the_session_marker_carries_the_banner() {
    let l = logger(MAX_BYTES);
    l.set_banner(format_args!(
        "blackops3patch {}, build {}, wine {}",
        "0.0.1", "September2026", "no"
    ));
    l.emit(Level::Info, "x", format_args!("y"));
    assert!(text(&l).starts_with(
        "2026-11-14 13:05:22.123 LOG         log opened (blackops3patch 0.0.1, build September2026, wine no)\r\n"
    ));
}

#[test]
fn close_releases_the_file_and_the_next_line_reopens_with_a_new_marker() {
    let l = logger(MAX_BYTES);
    l.emit(Level::Info, "a", format_args!("1"));
    l.close();
    assert_eq!(sink(&l, |s| (s.open, s.closes)), (false, 1));
    l.emit(Level::Info, "a", format_args!("2"));
    assert_eq!(sink(&l, |s| s.opens), 2);
    assert_eq!(text(&l).matches("log opened").count(), 2);
}

#[test]
fn rotation_happens_before_a_line_would_cross_the_bound() {
    let line_len = format!("{HEAD}INFO  t4321  a            0123456789\r\n").len() as u64;
    let marker = OPENED.len() as u64;
    let l = logger(marker + 2 * line_len);
    for _ in 0..2 {
        l.emit(Level::Info, "a", format_args!("0123456789"));
    }
    assert_eq!(sink(&l, |s| s.rotations), 0);
    assert_eq!(text(&l).len() as u64, marker + 2 * line_len);
    l.emit(Level::Info, "a", format_args!("0123456789"));
    assert_eq!(sink(&l, |s| s.rotations), 1);
    assert_eq!(text(&l).len() as u64, marker + line_len);
    assert!(text(&l).starts_with(OPENED));
    assert_eq!(sink(&l, |s| s.previous.len()) as u64, marker + 2 * line_len);
}

#[test]
fn an_oversized_existing_file_is_rotated_on_open() {
    let l = logger(1024);
    sink(&l, |s| s.written = vec![b'z'; 1024]);
    l.emit(Level::Info, "a", format_args!("b"));
    assert_eq!(sink(&l, |s| s.rotations), 1);
    assert!(text(&l).starts_with(OPENED));
}

#[test]
fn a_failed_open_drops_the_line_and_the_next_written_line_reports_it() {
    let l = logger(MAX_BYTES);
    sink(&l, |s| s.fail_open = true);
    l.emit(Level::Info, "a", format_args!("lost 1"));
    l.emit(Level::Info, "a", format_args!("lost 2"));
    assert_eq!(text(&l), "");
    sink(&l, |s| s.fail_open = false);
    l.emit(Level::Info, "a", format_args!("kept"));
    assert_eq!(
        text(&l),
        format!(
            "{OPENED}{HEAD}WARN  t4321  logging      logging: 2 line(s) dropped\r\n{HEAD}INFO  t4321  a            kept\r\n"
        )
    );
    l.emit(Level::Info, "a", format_args!("next"));
    assert_eq!(text(&l).matches("dropped").count(), 1);
}

#[test]
fn an_event_reports_the_events_dropped_before_it() {
    let l = logger(MAX_BYTES);
    sink(&l, |s| s.fail_open = true);
    l.event("START", format_args!("lost 1"));
    l.event("START", format_args!("lost 2"));
    sink(&l, |s| s.fail_open = false);
    l.event("START", format_args!("kept"));
    l.event("START", format_args!("next"));
    assert_eq!(
        text(&l),
        format!(
            "{OPENED}{HEAD}WARN  t4321  logging      logging: 2 line(s) dropped\r\n{HEAD}START       kept\r\n{HEAD}START       next\r\n"
        )
    );
}

#[test]
fn a_failed_rotation_drops_the_line_rather_than_growing_past_the_bound() {
    let l = logger(256);
    l.emit(Level::Info, "a", format_args!("first"));
    let size = text(&l).len();
    sink(&l, |s| s.fail_rotate = true);
    l.emit(Level::Info, "a", format_args!("{}", "y".repeat(200)));
    assert_eq!(sink(&l, |s| s.rotations), 0);
    assert!(text(&l).len() <= size);
    assert!(l.pending_dropped.load(Ordering::Relaxed) >= 1);
}

#[test]
fn a_blocked_rotation_is_tried_once_a_second() {
    let mut l = logger(256);
    l.emit(Level::Info, "a", format_args!("first"));
    sink(&l, |s| s.fail_rotate = true);
    let long = "y".repeat(200);
    for _ in 0..50 {
        l.emit(Level::Info, "a", format_args!("{long}"));
    }
    assert_eq!(sink(&l, |s| s.opens), 1);
    l.clock.time.second += 1;
    for _ in 0..50 {
        l.emit(Level::Info, "a", format_args!("{long}"));
    }
    assert_eq!(sink(&l, |s| s.opens), 2);
    assert_eq!(text(&l).matches("log opened").count(), 1);
    assert!(text(&l).ends_with("logging: 50 line(s) dropped\r\n"));
    assert_eq!(l.pending_dropped.load(Ordering::Relaxed), 50);

    sink(&l, |s| s.fail_rotate = false);
    l.rest();
    l.emit(Level::Info, "a", format_args!("kept"));
    assert_eq!(sink(&l, |s| s.rotations), 1);
    assert!(text(&l).contains("logging: 50 line(s) dropped"));
    assert!(text(&l).ends_with("kept\r\n"));
}

#[test]
fn a_failed_open_is_tried_once_for_each_line() {
    let l = logger(MAX_BYTES);
    sink(&l, |s| s.fail_open = true);
    l.emit(Level::Info, "a", format_args!("lost 1"));
    let before = sink(&l, |s| s.refused);
    l.emit(Level::Info, "a", format_args!("lost 2"));
    assert_eq!(sink(&l, |s| s.refused), before + 1);
}

#[test]
fn a_failed_append_is_counted() {
    let l = logger(MAX_BYTES);
    l.emit(Level::Info, "a", format_args!("ok"));
    sink(&l, |s| s.fail_append = true);
    l.emit(Level::Info, "a", format_args!("lost"));
    assert_eq!(l.pending_dropped.load(Ordering::Relaxed), 1);
}

#[test]
fn a_failed_first_append_leaves_the_version_line_to_the_next_write() {
    let l = logger(MAX_BYTES);
    sink(&l, |s| s.fail_append = true);
    l.emit(Level::Info, "a", format_args!("lost"));
    sink(&l, |s| s.fail_append = false);
    assert!(!l.try_emit(Level::Error, "panic", format_args!("not open yet")));
    l.emit(Level::Info, "a", format_args!("kept"));
    assert_eq!(
        text(&l),
        format!(
            "{OPENED}{HEAD}WARN  t4321  logging      logging: 1 line(s) dropped\r\n{HEAD}INFO  t4321  a            kept\r\n"
        )
    );
}

#[test]
fn try_emit_writes_only_to_an_already_open_file() {
    let l = logger(MAX_BYTES);
    assert!(!l.try_emit(Level::Error, "panic", format_args!("x")));
    assert_eq!(sink(&l, |s| s.opens), 0);
    l.emit(Level::Info, "a", format_args!("open"));
    assert!(l.try_emit(Level::Error, "panic", format_args!("boom")));
    assert!(text(&l).ends_with("ERROR t4321  panic        boom\r\n"));
}

#[test]
fn try_emit_never_waits_for_the_lock() {
    let l = logger(MAX_BYTES);
    l.emit(Level::Info, "a", format_args!("open"));
    let guard = l.state.lock().unwrap();
    assert!(!l.try_emit(Level::Error, "panic", format_args!("x")));
    drop(guard);
    assert!(l.try_emit(Level::Error, "panic", format_args!("y")));
}

#[test]
fn try_emit_refuses_a_line_that_would_need_a_rotation() {
    let first = format!("{HEAD}INFO  t4321  a            \r\n").len() as u64;
    let l = logger(OPENED.len() as u64 + first + 10);
    l.emit(Level::Info, "a", format_args!(""));
    assert_eq!(sink(&l, |s| s.rotations), 0);
    let before = text(&l);
    assert!(!l.try_emit(Level::Error, "panic", format_args!("x")));
    assert_eq!(text(&l), before);
    assert_eq!(sink(&l, |s| s.rotations), 0);
}

#[test]
fn concurrent_emitters_never_interleave_within_a_line() {
    let l: &'static Logger<MemorySink, FakeClock> = Box::leak(Box::new(logger(MAX_BYTES)));
    let threads: Vec<_> = (0..8)
        .map(|t| {
            std::thread::spawn(move || {
                for i in 0..200 {
                    l.emit(Level::Debug, "t", format_args!("thread {t} line {i} end"));
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let all = text(l);
    let lines: Vec<&str> = all.split_terminator("\r\n").collect();
    assert_eq!(lines.len(), 1 + 8 * 200);
    for line in &lines[1..] {
        assert!(line.contains("DEBUG t4321  t            thread "));
        assert!(line.ends_with(" end"));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn the_file_never_exceeds_its_bound_and_every_line_ends_in_crlf(
        msgs in proptest::collection::vec(".{0,700}", 1..60),
        max in 1024u64..8192,
    ) {
        let l = logger(max);
        for m in &msgs {
            l.emit(Level::Info, "p", format_args!("{m}"));
            let (cur, prev) = sink(&l, |s| (s.written.clone(), s.previous.clone()));
            prop_assert!(cur.len() as u64 <= max);
            prop_assert!(prev.len() as u64 <= max);
            prop_assert!(cur.ends_with(b"\r\n"));
            for line in cur.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
                prop_assert!(line.len() < LINE_MAX);
                prop_assert!(line.ends_with(b"\r"));
            }
        }
    }
}

pub(crate) static GLOBAL: StdMutex<()> = StdMutex::new(());

#[derive(Default)]
struct Probe {
    lines: StdMutex<Vec<(Level, &'static str, String)>>,
    closes: AtomicU32,
    rests: AtomicU32,
    reopens: AtomicU32,
    noted: AtomicU32,
    reenter: AtomicBool,
    refuse: AtomicBool,
}

impl Target for Probe {
    fn emit(&self, level: Level, module: &'static str, args: fmt::Arguments<'_>) {
        self.lines
            .lock()
            .unwrap()
            .push((level, module, args.to_string()));
        if self.reenter.load(Ordering::Relaxed) {
            crate::info!("nested");
            emergency(Level::Error, "nested", format_args!("nested emergency"));
        }
    }
    fn try_emit(&self, level: Level, module: &'static str, args: fmt::Arguments<'_>) -> bool {
        if self.refuse.load(Ordering::Relaxed) {
            return false;
        }
        self.lines
            .lock()
            .unwrap()
            .push((level, module, format!("!{args}")));
        true
    }
    fn event(&self, tag: &'static str, args: fmt::Arguments<'_>) {
        self.lines
            .lock()
            .unwrap()
            .push((Level::Info, tag, args.to_string()));
    }
    fn now(&self) -> Timestamp {
        TS
    }
    fn close(&self) {
        self.closes.fetch_add(1, Ordering::Relaxed);
    }
    fn rest(&self) {
        self.rests.fetch_add(1, Ordering::Relaxed);
    }
    fn reopen_if_missing(&self) {
        self.reopens.fetch_add(1, Ordering::Relaxed);
    }
    fn note_dropped(&self) {
        self.noted.fetch_add(1, Ordering::Relaxed);
    }
}

fn probe() -> &'static Probe {
    static P: std::sync::OnceLock<&'static Probe> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        let p: &'static Probe = Box::leak(Box::default());
        install(p);
        p
    })
}

fn global() -> (std::sync::MutexGuard<'static, ()>, &'static Probe) {
    let g = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
    let p = probe();
    p.lines.lock().unwrap().clear();
    p.reenter.store(false, Ordering::Relaxed);
    p.refuse.store(false, Ordering::Relaxed);
    ENABLED.store(false, Ordering::Relaxed);
    (g, p)
}

fn taken(p: &Probe) -> Vec<(Level, &'static str, String)> {
    core::mem::take(&mut *p.lines.lock().unwrap())
}

#[test]
fn short_module_strips_the_crate_name() {
    assert_eq!(short_module("blackops3patch::net::prefix"), "net::prefix");
    assert_eq!(short_module("blackops3patch"), "blackops3patch");
}

#[test]
fn disabled_macro_does_not_evaluate_arguments() {
    let (_g, p) = global();
    let mut evaluated = false;
    let mut touch = || {
        evaluated = true;
        1
    };
    info!("x={}", touch());
    assert!(!evaluated);
    assert!(taken(p).is_empty());
}

#[test]
fn always_writes_while_logging_is_off() {
    let (_g, p) = global();
    always!(Level::Info, "x");
    assert_eq!(taken(p), vec![(Level::Info, "tests", "x".to_owned())]);
}

#[test]
fn rest_reaches_the_target_only_while_logging_is_off() {
    let (_g, p) = global();
    let before = p.rests.load(Ordering::Relaxed);
    rest();
    assert_eq!(p.rests.load(Ordering::Relaxed), before + 1);
    set_enabled(true);
    rest();
    assert_eq!(p.rests.load(Ordering::Relaxed), before + 1);
}

#[test]
fn enabled_macros_reach_the_target_with_level_and_short_module() {
    let (_g, p) = global();
    set_enabled(true);
    assert!(enabled());
    error!("e {}", 1);
    warn!("w");
    info!("i");
    debug!("d");
    let got = taken(p);
    assert_eq!(
        got,
        vec![
            (Level::Error, "tests", "e 1".to_owned()),
            (Level::Warn, "tests", "w".to_owned()),
            (Level::Info, "tests", "i".to_owned()),
            (Level::Debug, "tests", "d".to_owned()),
        ]
    );
}

#[test]
fn disabling_closes_the_file_so_the_user_can_delete_it() {
    let (_g, p) = global();
    set_enabled(true);
    let before = p.closes.load(Ordering::Relaxed);
    set_enabled(false);
    assert_eq!(p.closes.load(Ordering::Relaxed), before + 1);
    set_enabled(false);
    assert_eq!(p.closes.load(Ordering::Relaxed), before + 1);
    info!("off");
    assert!(taken(p).is_empty());
}

#[test]
fn a_nested_log_call_on_the_same_thread_is_dropped_and_counted() {
    let (_g, p) = global();
    set_enabled(true);
    p.reenter.store(true, Ordering::Relaxed);
    let noted = p.noted.load(Ordering::Relaxed);
    info!("outer");
    let got = taken(p);
    assert_eq!(got, vec![(Level::Info, "tests", "outer".to_owned())]);
    assert_eq!(p.noted.load(Ordering::Relaxed), noted + 2);
    p.reenter.store(false, Ordering::Relaxed);
    info!("after");
    assert_eq!(taken(p).len(), 1);
}

#[test]
fn emergency_uses_the_non_blocking_path_and_counts_a_refusal() {
    let (_g, p) = global();
    emergency(Level::Error, "panic", format_args!("while off"));
    assert!(
        taken(p).is_empty(),
        "detail lines are opt-in even for panics"
    );
    set_enabled(true);
    emergency(Level::Error, "panic", format_args!("boom {}", 7));
    assert_eq!(
        taken(p),
        vec![(Level::Error, "panic", "!boom 7".to_owned())]
    );
    p.refuse.store(true, Ordering::Relaxed);
    let noted = p.noted.load(Ordering::Relaxed);
    emergency(Level::Error, "panic", format_args!("refused"));
    assert!(taken(p).is_empty());
    assert_eq!(p.noted.load(Ordering::Relaxed), noted + 1);
}

#[test]
fn a_second_install_is_ignored() {
    let (_g, p) = global();
    static OTHER: std::sync::LazyLock<Probe> = std::sync::LazyLock::new(Probe::default);
    let other: &'static Probe = &OTHER;
    install(other);
    set_enabled(true);
    info!("to the first");
    assert_eq!(taken(p).len(), 1);
    assert!(other.lines.lock().unwrap().is_empty());
}

#[test]
fn reopen_if_missing_reaches_the_installed_target() {
    let (_g, p) = global();
    let before = p.reopens.load(Ordering::Relaxed);
    reopen_if_missing();
    assert_eq!(p.reopens.load(Ordering::Relaxed), before + 1);
}

fn file_logger(dir: &TempDir) -> Logger<FileSink, FakeClock> {
    Logger::new(
        FileSink::new(dir.path(), "trace.log", "trace.log.1"),
        clock(),
        MAX_BYTES,
    )
}

fn net_line(m: &str) -> String {
    format!("{HEAD}INFO  t4321  net          {m}\r\n")
}

#[test]
fn a_log_moved_while_open_is_started_again() {
    let dir = TempDir::new("moved");
    let l = file_logger(&dir);
    let path = dir.path().join("trace.log");
    l.emit(Level::Info, "net", format_args!("one"));
    l.reopen_if_missing();
    l.emit(Level::Info, "net", format_args!("two"));
    let first = format!("{OPENED}{}{}", net_line("one"), net_line("two"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), first);

    let moved = dir.path().join("moved.log");
    std::fs::rename(&path, &moved).unwrap();
    l.reopen_if_missing();
    l.emit(Level::Info, "net", format_args!("three"));
    assert_eq!(std::fs::read_to_string(&moved).unwrap(), first);
    let second = format!("{OPENED}{}", net_line("three"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), second);
}

#[test]
fn a_log_deleted_while_open_is_started_again() {
    let dir = TempDir::new("deleted");
    let l = file_logger(&dir);
    let path = dir.path().join("trace.log");
    l.emit(Level::Info, "net", format_args!("one"));
    std::fs::remove_file(&path).unwrap();
    if std::fs::File::open(&path).is_ok() {
        assert!(
            std::env::var_os("CI").is_none(),
            "a deleted open file can still be opened"
        );
        eprintln!("skipped: a deleted open file can still be opened");
        return;
    }
    l.reopen_if_missing();
    l.emit(Level::Info, "net", format_args!("two"));
    let again = format!("{OPENED}{}", net_line("two"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), again);
}

#[test]
fn file_logger_end_to_end_rotates_and_bounds_both_files() {
    let dir = TempDir::new("e2e");
    let l = Logger::new(
        FileSink::new(dir.path(), "trace.log", "trace.log.1"),
        clock(),
        4096,
    );
    for i in 0..200 {
        l.emit(Level::Info, "e2e", format_args!("line {i}"));
    }
    let cur = std::fs::read(dir.path().join("trace.log")).unwrap();
    let prev = std::fs::read(dir.path().join("trace.log.1")).unwrap();
    assert!(cur.len() <= 4096 && prev.len() <= 4096);
    assert!(String::from_utf8(cur).unwrap().ends_with("line 199\r\n"));
    l.close();
}

#[test]
fn an_event_line_has_its_tag_where_a_detail_line_has_its_level() {
    let l = logger(MAX_BYTES);
    l.event("START", format_args!("protected\r\nforged"));
    assert_eq!(
        text(&l),
        format!("{OPENED}{HEAD}START       protected\\x0d\\x0aforged\r\n")
    );
}

#[test]
fn a_rested_file_continues_without_a_second_opening_line() {
    let l = logger(MAX_BYTES);
    l.event("START", format_args!("one"));
    l.rest();
    assert!(!sink(&l, |s| s.open));
    l.event("START", format_args!("two"));
    assert_eq!(text(&l).matches("log opened").count(), 1);
}

#[test]
fn a_log_deleted_while_rested_is_started_again() {
    let dir = TempDir::new("rested");
    let l = file_logger(&dir);
    let path = dir.path().join("trace.log");
    l.event("START", format_args!("one"));
    l.rest();
    std::fs::remove_file(&path).unwrap();
    l.event("START", format_args!("two"));
    let again = format!("{OPENED}{HEAD}START       two\r\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), again);
}

#[test]
fn events_are_written_while_logging_is_off_and_details_are_not() {
    let (_g, p) = global();
    event("START", format_args!("shown"));
    detail_event("BLOCKED", format_args!("remembered"));
    assert_eq!(taken(p), vec![(Level::Info, "START", "shown".to_owned())]);
    let mut recent = Vec::new();
    each_recent(|b| recent.push(String::from_utf8_lossy(b).into_owned()));
    assert!(recent.iter().any(|l| l.ends_with("remembered")));
    set_enabled(true);
    detail_event("BLOCKED", format_args!("now written"));
    assert_eq!(taken(p).len(), 1);
}
