// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use super::*;
use core::cell::Cell;

#[derive(Clone, Copy)]
struct ProbeClass;

impl InputClass for ProbeClass {
    fn name(self) -> &'static str {
        "probe"
    }
    fn code(self) -> u8 {
        0
    }
}

std::thread_local! {
    static INSPECTED: Cell<u32> = const { Cell::new(0) };
}

static PROBE_SWITCH: Switch = Switch::new("PRB-001", Stage::Beta, Mode::Observe, Lock::Free);

struct Probe;

impl Protection for Probe {
    const ID: &'static str = "PRB-001";
    type Input<'a> = [u8];
    type Class = ProbeClass;

    fn switch() -> &'static Switch {
        &PROBE_SWITCH
    }

    fn inspect(input: &[u8]) -> Option<Evidence<ProbeClass>> {
        INSPECTED.with(|n| n.set(n.get() + 1));
        match input {
            [1] => Some(Evidence {
                class: ProbeClass,
                value: None,
            }),
            [2] => Some(Evidence {
                class: ProbeClass,
                value: Some(19),
            }),
            _ => None,
        }
    }
}

fn inspected() -> u32 {
    INSPECTED.with(Cell::get)
}

use super::recording::Recording;

fn probe(mode: Mode) -> Switch {
    let sw = Switch::new("PRB-001", Stage::Beta, Mode::Observe, Lock::Free);
    let _ = sw.set(mode);
    sw
}

#[test]
fn effective_table() {
    use Lock::{Enforce as LE, Free};
    use Mode::{Enforce, Observe, Off};
    use Stage::{Beta, Stable};
    let modes = [None, Some(Off), Some(Observe), Some(Enforce)];
    for stage in [Stable, Beta] {
        for default in [Off, Observe, Enforce] {
            for lock in [LE, Free] {
                for beta in modes {
                    for by_id in modes {
                        let allows = |m: Mode| match lock {
                            LE => m == Enforce,
                            Free => true,
                        };
                        let mut want = (default, None);
                        let seen = if stage == Beta { beta } else { None };
                        for step in [seen, by_id].into_iter().flatten() {
                            want = if allows(step) {
                                (step, None)
                            } else {
                                (want.0, Some(step))
                            };
                        }
                        if !allows(want.0) {
                            want.0 = Enforce;
                        }
                        assert_eq!(
                            effective(stage, default, lock, beta, by_id),
                            want,
                            "{stage:?} {default:?} {lock:?} {beta:?} {by_id:?}"
                        );
                    }
                }
            }
        }
    }
    assert_eq!(
        effective(Beta, Observe, Free, Some(Enforce), None),
        (Enforce, None)
    );
    assert_eq!(
        effective(Stable, Enforce, LE, None, Some(Off)),
        (Enforce, Some(Off))
    );
    assert_eq!(
        effective(Stable, Enforce, Free, Some(Off), None),
        (Enforce, None)
    );
    assert_eq!(
        effective(Beta, Observe, Free, Some(Enforce), Some(Off)),
        (Off, None)
    );
}

#[test]
fn off_skips_inspect() {
    let sw = probe(Mode::Off);
    let t = Recording::new();
    let before = inspected();
    assert_eq!(check::<Probe>(&sw, &[1], &t), Decision::Continue);
    assert_eq!(inspected(), before);
    assert_eq!(sw.fired(), 0);
    assert!(t.lines().is_empty());
}

#[test]
fn observe_continues_and_logs_would_block() {
    let sw = probe(Mode::Observe);
    let t = Recording::new();
    assert_eq!(check::<Probe>(&sw, &[0], &t), Decision::Continue);
    assert!(t.lines().is_empty());
    assert_eq!(check::<Probe>(&sw, &[1], &t), Decision::Continue);
    assert_eq!(sw.fired(), 1);
    assert_eq!(
        t.entries(),
        vec![(
            Level::Info,
            "protect: PRB-001 observe: would block class=probe (fired 1)".to_string()
        )]
    );
}

#[test]
fn enforce_blocks_and_logs_blocked() {
    let sw = probe(Mode::Enforce);
    let t = Recording::new();
    assert_eq!(check::<Probe>(&sw, &[0], &t), Decision::Continue);
    assert_eq!(check::<Probe>(&sw, &[1], &t), Decision::Block);
    assert_eq!(sw.fired(), 1);
    assert_eq!(
        t.lines(),
        vec!["protect: PRB-001 enforce: blocked class=probe (fired 1)"]
    );
}

fn probe_evidence() -> Option<Evidence<ProbeClass>> {
    Some(Evidence {
        class: ProbeClass,
        value: Some(19),
    })
}

#[test]
fn sanitize_enforce_applies_and_logs_sanitized() {
    let sw = probe(Mode::Enforce);
    let t = Recording::new();
    assert!(sanitized(&sw, probe_evidence(), &t));
    assert_eq!(sw.fired(), 1);
    assert_eq!(
        t.lines(),
        vec!["protect: PRB-001 enforce: sanitized class=probe value=19 (fired 1)"]
    );
}

#[test]
fn sanitize_observe_does_not_apply_and_logs_would_sanitize() {
    let sw = probe(Mode::Observe);
    let t = Recording::new();
    assert!(!sanitized(&sw, probe_evidence(), &t));
    assert_eq!(sw.fired(), 1);
    assert_eq!(
        t.lines(),
        vec!["protect: PRB-001 observe: would sanitize class=probe value=19 (fired 1)"]
    );
}

#[test]
fn sanitize_unaltered_output_applies_without_counting() {
    let sw = probe(Mode::Enforce);
    let t = Recording::new();
    assert!(sanitized::<ProbeClass>(&sw, None, &t));
    assert_eq!(sw.fired(), 0);
    assert!(t.lines().is_empty());
}

#[test]
fn sanitize_off_applies_no_bound_and_reports_nothing() {
    let sw = probe(Mode::Off);
    let t = Recording::new();
    assert!(!sanitized(&sw, probe_evidence(), &t));
    assert_eq!(sw.fired(), 0);
    assert!(t.lines().is_empty());
}

#[test]
fn sanitize_locked_switch_always_applies() {
    let sw = Switch::new("PRB-002", Stage::Stable, Mode::Enforce, Lock::Enforce);
    let _ = sw.set(Mode::Off);
    let _ = sw.set(Mode::Observe);
    let t = Recording::new();
    assert!(sanitized(&sw, probe_evidence(), &t));
}

const UNINSPECTED: Evidence<ProbeClass> = Evidence {
    class: ProbeClass,
    value: None,
};

#[test]
fn uninspectable_enforce_blocks() {
    let sw = probe(Mode::Enforce);
    let t = Recording::new();
    assert_eq!(uninspectable(&sw, UNINSPECTED, &t), Decision::Block);
    assert_eq!(sw.fired(), 1);
    assert_eq!(
        t.lines(),
        vec!["protect: PRB-001 enforce: blocked class=probe (fired 1)"]
    );
}

#[test]
fn uninspectable_observe_continues() {
    let sw = probe(Mode::Observe);
    let t = Recording::new();
    assert_eq!(uninspectable(&sw, UNINSPECTED, &t), Decision::Continue);
    assert_eq!(
        t.lines(),
        vec!["protect: PRB-001 observe: would block class=probe (fired 1)"]
    );
}

#[test]
fn uninspectable_off_is_silent() {
    let sw = probe(Mode::Off);
    let t = Recording::new();
    assert_eq!(uninspectable(&sw, UNINSPECTED, &t), Decision::Continue);
    assert_eq!(sw.fired(), 0);
    assert!(t.lines().is_empty());
}

#[test]
fn uninspectable_logs_once_per_period() {
    let sw = probe(Mode::Enforce);
    let t = Recording::new();
    for ms in 0..10 {
        t.now.set(ms);
        assert_eq!(uninspectable(&sw, UNINSPECTED, &t), Decision::Block);
    }
    assert_eq!(t.lines().len(), 1);
}

#[test]
fn fire_storm_logs_once_per_period_with_suppressed_count() {
    let sw = probe(Mode::Enforce);
    let t = Recording::new();
    for ms in 0..100 {
        t.now.set(ms);
        assert_eq!(check::<Probe>(&sw, &[1], &t), Decision::Block);
    }
    assert_eq!(
        t.lines(),
        vec!["protect: PRB-001 enforce: blocked class=probe (fired 1)"]
    );
    t.now.set(5_000);
    assert_eq!(check::<Probe>(&sw, &[1], &t), Decision::Block);
    assert_eq!(
        t.lines().last().map(String::as_str),
        Some("protect: PRB-001 enforce: blocked class=probe (fired 101, 99 not logged)")
    );
    assert_eq!(t.lines().len(), 2);
    t.now.set(10_000);
    let _ = check::<Probe>(&sw, &[1], &t);
    assert_eq!(
        t.lines().last().map(String::as_str),
        Some("protect: PRB-001 enforce: blocked class=probe (fired 102)")
    );
}

#[test]
fn a_full_receive_call_of_peer_auth_fires_logs_once() {
    use netauth_engine::class::PeerAuthClass;

    use crate::protections::net::peer_auth::PeerAuth;
    let sw = Switch::new("TST-945", Stage::Stable, Mode::Enforce, Lock::Enforce);
    let t = Recording::new();
    t.now.set(1_000);
    let n = netauth::limits::RECV_RETRY_MAX;
    for i in 0..n {
        let class = if i % 2 == 0 {
            PeerAuthClass::DatagramNoSession
        } else {
            PeerAuthClass::DatagramTag
        };
        assert_eq!(check::<PeerAuth>(&sw, &class, &t), Decision::Block);
    }
    assert_eq!(sw.fired() as usize, n);
    assert_eq!(t.lines().len(), 1);
}

#[test]
fn log_due_boundaries() {
    assert!(log_due(0, 0));
    assert!(!log_due(4_999, 5_000));
    assert!(log_due(5_000, 5_000));
    assert!(log_due(u64::MAX, u64::MAX));
}

#[test]
fn locked_switch_ignores_set() {
    let sw = Switch::new("NET-001", Stage::Stable, Mode::Enforce, Lock::Enforce);
    assert_eq!(
        sw.set(Mode::Off),
        SetOutcome::Refused {
            wanted: Mode::Off,
            kept: Mode::Enforce
        }
    );
    assert_eq!(sw.mode(), Mode::Enforce);
    assert_eq!(sw.set(Mode::Enforce), SetOutcome::Unchanged);
    sw.mode.store(Mode::Off as u8, Relaxed);
    assert_eq!(sw.mode(), Mode::Enforce);

    let free = Switch::new("NET-003", Stage::Beta, Mode::Observe, Lock::Free);
    assert_eq!(free.set(Mode::Observe), SetOutcome::Unchanged);
    assert_eq!(
        free.set(Mode::Off),
        SetOutcome::Changed {
            from: Mode::Observe,
            to: Mode::Off
        }
    );
    assert_eq!(free.mode(), Mode::Off);
}

#[test]
fn count_only_never_logs() {
    let sw = probe(Mode::Enforce);
    assert!(!CountOnly.may_log());
    for _ in 0..3 {
        assert_eq!(check::<Probe>(&sw, &[1], &CountOnly), Decision::Block);
    }
    assert_eq!(sw.fired(), 3);
    let t = Recording::new();
    let _ = check::<Probe>(&sw, &[1], &t);
    assert_eq!(
        t.lines(),
        vec!["protect: PRB-001 enforce: blocked class=probe (fired 4)"]
    );

    let quiet = Recording::quiet();
    let _ = check::<Probe>(&sw, &[1], &quiet);
    assert!(quiet.lines().is_empty());
    assert_eq!(sw.fired(), 5);
}

#[test]
fn value_is_rendered_only_when_some() {
    let sw = probe(Mode::Observe);
    let t = Recording::new();
    let _ = check::<Probe>(&sw, &[2], &t);
    assert_eq!(
        t.lines(),
        vec!["protect: PRB-001 observe: would block class=probe value=19 (fired 1)"]
    );
}

#[test]
fn decision_and_short_circuits() {
    let called = Cell::new(false);
    let d = Decision::Block.and(|| {
        called.set(true);
        Decision::Continue
    });
    assert_eq!(d, Decision::Block);
    assert!(!called.get());
    assert_eq!(Decision::Continue.and(|| Decision::Block), Decision::Block);
    assert_eq!(
        Decision::Continue.and(|| Decision::Continue),
        Decision::Continue
    );
}

use contracts::protect::parse_overrides;

fn apply(reg: &[&Switch], conf: &[u8], t: &Recording) {
    apply_overrides(reg, &parse_overrides(conf), t);
}

#[test]
fn apply_logs_change_refusal_and_bad_value_texts() {
    let a = Switch::new("NET-034", Stage::Beta, Mode::Observe, Lock::Free);
    let b = Switch::new("NET-012", Stage::Stable, Mode::Enforce, Lock::Enforce);
    let t = Recording::new();
    apply(
        &[&a, &b],
        b"protection.NET-034=enforce\nprotection.NET-012=off\n",
        &t,
    );
    assert_eq!(
        t.entries(),
        vec![
            (
                Level::Info,
                "protect: NET-034 mode observe -> enforce (conf)".to_string()
            ),
            (
                Level::Warn,
                "protect: NET-012 is locked to enforce; protection.NET-012=off ignored".to_string()
            ),
        ]
    );
    assert_eq!(b.mode(), Mode::Enforce);

    let t = Recording::new();
    apply(
        &[&a],
        b"protection.NET-034=observe\nprotection.NET-034=hunter2\n",
        &t,
    );
    assert_eq!(
        t.lines(),
        vec![
            "protect: NET-034 mode enforce -> observe (conf)",
            "protect: protection.NET-034 has an unrecognised value; mode is observe",
        ]
    );
    assert!(!t.lines().concat().contains("hunter2"));
}

#[test]
fn a_bad_value_never_ends_enforcement() {
    let a = Switch::new("NET-034", Stage::Beta, Mode::Observe, Lock::Free);
    let t = Recording::new();
    for (good, bad) in [
        (
            "protection.NET-034=enforce\n",
            "protection.NET-034=enforec\n",
        ),
        ("protection.beta=enforce\n", "protection.beta=enforec\n"),
        (
            "protection.NET-034=enforce\n",
            "protection.beta=off\nprotection.NET-034=enforec\n",
        ),
    ] {
        apply(&[&a], good.as_bytes(), &t);
        assert_eq!(a.mode(), Mode::Enforce, "{good}");
        apply(&[&a], bad.as_bytes(), &t);
        assert_eq!(a.mode(), Mode::Enforce, "{bad}");
        apply(&[&a], b"", &t);
        assert_eq!(a.mode(), Mode::Observe, "deleting the line still resets it");
    }
}

#[test]
fn a_bad_value_yields_to_any_valid_line_for_that_protection() {
    let a = Switch::new("NET-034", Stage::Beta, Mode::Observe, Lock::Free);
    let t = Recording::new();
    for conf in [
        "protection.NET-034=off\nprotection.NET-034=junk\n",
        "protection.beta=off\nprotection.beta=junk\n",
        "protection.beta=junk\nprotection.NET-034=off\n",
    ] {
        apply(&[&a], b"protection.NET-034=enforce\n", &t);
        apply(&[&a], conf.as_bytes(), &t);
        assert_eq!(a.mode(), Mode::Off, "{conf}");
    }
}

#[test]
fn a_locked_beta_refusal_names_the_beta_key() {
    let a = Switch::new("NET-040", Stage::Beta, Mode::Enforce, Lock::Enforce);
    let t = Recording::new();
    apply(&[&a], b"protection.beta=off\n", &t);
    assert_eq!(
        t.lines(),
        vec!["protect: NET-040 is locked to enforce; protection.beta=off ignored"]
    );
}

#[test]
fn bad_beta_value_logs_and_keeps_an_earlier_line_or_the_default() {
    let a = Switch::new("NET-034", Stage::Beta, Mode::Observe, Lock::Free);
    let t = Recording::new();
    apply(&[&a], b"protection.beta=nonsense\n", &t);
    assert_eq!(
        t.lines(),
        vec![
            "protect: protection.beta has an unrecognised value; ignored, but no beta leaves enforce for it"
        ]
    );
    assert_eq!(a.mode(), Mode::Observe);
    let t = Recording::new();
    apply(
        &[&a],
        b"protection.beta=off\nprotection.beta=nonsense\n",
        &t,
    );
    assert_eq!(
        t.lines(),
        vec![
            "protect: NET-034 mode observe -> off (conf)",
            "protect: protection.beta has an unrecognised value; kept off",
        ]
    );
}

#[test]
fn unknown_id_logs_at_debug_only() {
    let a = Switch::new("NET-034", Stage::Beta, Mode::Observe, Lock::Free);
    let t = Recording::new();
    apply(
        &[&a],
        b"protection.LOB-001=off\nprotection.LOB-002=wat\nprotection.junk=1\n",
        &t,
    );
    let lines = t.entries();
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|(l, _)| *l == Level::Debug), "{lines:?}");
    assert_eq!(a.mode(), Mode::Observe);
}

#[test]
fn removing_a_line_reverts_to_default_on_reload() {
    let a = Switch::new("NET-034", Stage::Beta, Mode::Observe, Lock::Free);
    let t = Recording::new();
    apply(&[&a], b"protection.NET-034=off\n", &t);
    assert_eq!(a.mode(), Mode::Off);
    apply(&[&a], b"playername=x\n", &t);
    assert_eq!(a.mode(), Mode::Observe);
    assert_eq!(
        t.lines().last().unwrap(),
        "protect: NET-034 mode off -> observe (conf)"
    );
    let t = Recording::new();
    apply(&[&a], b"playername=x\n", &t);
    assert!(t.lines().is_empty());
}

#[test]
fn beta_applies_only_to_beta_and_a_per_id_line_wins() {
    let beta = Switch::new("NET-034", Stage::Beta, Mode::Observe, Lock::Free);
    let beta2 = Switch::new("NET-035", Stage::Beta, Mode::Observe, Lock::Free);
    let stable = Switch::new("NET-036", Stage::Stable, Mode::Enforce, Lock::Free);
    apply(
        &[&beta, &beta2, &stable],
        b"protection.beta=off\nprotection.net-035=enforce\n",
        &Recording::new(),
    );
    assert_eq!(
        (beta.mode(), beta2.mode(), stable.mode()),
        (Mode::Off, Mode::Enforce, Mode::Enforce)
    );
}

#[test]
fn modes_line_lists_only_unlocked() {
    let locked = Switch::new("NET-001", Stage::Stable, Mode::Enforce, Lock::Enforce);
    let a = Switch::new("NET-034", Stage::Beta, Mode::Observe, Lock::Free);
    let b = Switch::new("NET-035", Stage::Beta, Mode::Off, Lock::Free);
    let c = Switch::new("NET-036", Stage::Stable, Mode::Enforce, Lock::Free);
    let mut s = String::new();
    modes_line(&[&locked, &a, &b, &c], &mut s).unwrap();
    assert_eq!(
        s,
        "protect: modes NET-034=observe(beta) NET-035=off(beta) NET-036=enforce"
    );
    let mut s = String::new();
    modes_line(&[&locked], &mut s).unwrap();
    assert_eq!(s, "protect: modes none");
    let mut s = String::new();
    modes_line(registry::REGISTRY, &mut s).unwrap();
    for sw in registry::REGISTRY {
        assert_eq!(
            s.contains(&format!(" {}=", sw.id())),
            sw.lock() != Lock::Enforce,
            "{}",
            sw.id()
        );
    }
}

#[test]
fn hot_reload_on_for_a_skipped_hook_logs_restart_needed() {
    let a = Switch::new("NET-050", Stage::Beta, Mode::Off, Lock::Free);
    let b = Switch::new("NET-051", Stage::Beta, Mode::Off, Lock::Free);
    a.mark_hook_skipped();
    let t = Recording::new();
    apply(
        &[&a, &b],
        b"protection.NET-050=observe\nprotection.NET-051=enforce\n",
        &t,
    );
    assert_eq!(
        t.lines(),
        vec![
            "protect: NET-050 mode off -> observe (conf)",
            "protect: NET-050 needs a restart: its hook was not installed",
            "protect: NET-051 mode off -> enforce (conf)",
        ]
    );
    let t = Recording::new();
    apply(&[&a], b"protection.NET-050=enforce\n", &t);
    assert_eq!(
        t.lines(),
        vec!["protect: NET-050 mode observe -> enforce (conf)"]
    );
}

const fn probe_record(kind: activity::ActKind) -> activity::Activity {
    fn names(_: u8) -> Option<&'static str> {
        Some("probe")
    }
    activity::Activity::new("PRB-001", kind, names)
}

#[test]
fn check_counts_pass_and_block_through_switch_activity() {
    static REC: activity::Activity = probe_record(activity::ActKind::Gate);
    let sw = probe(Mode::Enforce).with_activity(&REC);
    let t = Recording::new();
    assert_eq!(check::<Probe>(&sw, &[0], &t), Decision::Continue);
    assert_eq!(check::<Probe>(&sw, &[1], &t), Decision::Block);
    let s = REC.take();
    assert_eq!((s.checked, s.passed, s.acted), (2, 1, 1));
    assert_eq!(s.reasons[usize::from(ProbeClass.code())], 1);
    let _ = sw.set(Mode::Off);
    let _ = check::<Probe>(&sw, &[0], &t);
    let _ = check::<Probe>(&sw, &[1], &t);
    assert_eq!(REC.take(), activity::Snapshot::default());
}

#[test]
fn observe_fire_counts_would_not_acted() {
    static REC: activity::Activity = probe_record(activity::ActKind::Gate);
    let sw = probe(Mode::Observe).with_activity(&REC);
    let t = Recording::new();
    assert_eq!(check::<Probe>(&sw, &[1], &t), Decision::Continue);
    assert_eq!(uninspectable(&sw, UNINSPECTED, &t), Decision::Continue);
    let s = REC.take();
    assert_eq!((s.checked, s.acted, s.would), (2, 0, 2));
    assert_eq!(s.reasons[usize::from(ProbeClass.code())], 2);
}

#[test]
fn sanitize_counts_would_under_observe_and_acted_under_enforce() {
    static REC: activity::Activity = probe_record(activity::ActKind::Sanitize);
    let t = Recording::new();
    let sw = probe(Mode::Observe).with_activity(&REC);
    assert!(!sanitized(&sw, probe_evidence(), &t));
    let _ = sw.set(Mode::Enforce);
    assert!(sanitized(&sw, probe_evidence(), &t));
    assert!(sanitized::<ProbeClass>(&sw, None, &t));
    let s = REC.take();
    assert_eq!((s.checked, s.passed, s.acted, s.would), (3, 1, 1, 1));
}

#[test]
fn summary_lines_are_logged_under_the_module_the_installer_reads() {
    assert_eq!(
        logging::short_module(LIVE_LOG_MODULE),
        contracts::protect::SUMMARY_MODULE
    );
}
