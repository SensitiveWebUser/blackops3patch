// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use crate::fake::{FakeClock, NullSink, TS, TempDir};
use std::hint::black_box;
use std::time::Instant;

fn time(name: &str, iters: u32, mut f: impl FnMut()) {
    for _ in 0..iters / 10 {
        f();
    }
    let start = Instant::now();
    for _ in 0..iters {
        f();
    }
    let per_ns = start.elapsed().as_secs_f64() * 1e9 / f64::from(iters);
    println!("{name:<44} {per_ns:>9.2} ns/call");
}

#[test]
#[ignore = "benchmark"]
fn bench_render_line() {
    time("render_line (typical hook line)", 2_000_000, || {
        let mut b = LineBuf::<LINE_MAX>::with_reserve(2);
        render_line(
            &mut b,
            black_box(TS),
            Level::Info,
            black_box(4321),
            black_box("net::prefix"),
            format_args!("drop: bad prefix from {:016X}", black_box(0x0110_0001u64)),
        );
        black_box(b.as_bytes());
    });
    time("render_line (prefix only)", 2_000_000, || {
        let mut b = LineBuf::<LINE_MAX>::with_reserve(2);
        render_line(
            &mut b,
            black_box(TS),
            Level::Info,
            black_box(4321),
            black_box("net"),
            format_args!(""),
        );
        black_box(b.as_bytes());
    });
}

#[test]
#[ignore = "benchmark"]
fn bench_emit_without_io() {
    let l = Logger::new(NullSink, FakeClock::default(), u64::MAX);
    time("Logger::emit (null sink)", 2_000_000, || {
        l.emit(
            Level::Info,
            "net",
            format_args!("lobby: accepted {}", black_box(7)),
        );
    });
    time("Logger::try_emit (null sink)", 2_000_000, || {
        black_box(l.try_emit(
            Level::Error,
            "crash",
            format_args!("fatal {}", black_box(7)),
        ));
    });
}

#[test]
#[ignore = "benchmark"]
fn bench_emit_to_a_file() {
    let dir = TempDir::new("bench");
    let l = Logger::new(
        FileSink::new(dir.path(), "trace.log", "trace.log.1"),
        FakeClock::default(),
        MAX_BYTES,
    );
    time(
        "Logger::emit (FileSink, one write per line)",
        200_000,
        || {
            l.emit(
                Level::Info,
                "net",
                format_args!("lobby: accepted {}", black_box(7)),
            );
        },
    );
    l.close();
}

#[test]
#[ignore = "benchmark"]
fn bench_disabled_macro() {
    let _g = crate::tests::GLOBAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    set_enabled(false);
    time("info!(..) while disabled", 50_000_000, || {
        crate::info!("never formatted {}", black_box(1));
    });
}

#[test]
#[ignore = "benchmark"]
fn bench_head() {
    time("head::Head::new (timestamp, level, tid)", 5_000_000, || {
        black_box(
            head::Head::new(black_box(TS), Level::Info, black_box(4321))
                .as_str()
                .len(),
        );
    });
}
