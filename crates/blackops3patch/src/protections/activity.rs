// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

use logging::Level;

use super::InputClass;
use super::LOG_PERIOD_MS;
use super::SUMMARY_PERIOD_MS;
use super::Telemetry;

static ACTED: AtomicU64 = AtomicU64::new(0);

/// These switch a feature of the game off, or set a lobby up, each time the game itself asks.
const ROUTINE: [&str; 3] = ["NET-027", "STEAM-005", "STEAM-024"];

/// How often the patch blocked, fixed or recovered from bad input while the log was on.
pub fn acted_total() -> u64 {
    ACTED.load(Relaxed)
}

/// How long a stable check that only ever passes may go without a line.
pub const QUIET_PERIOD_MS: u64 = SUMMARY_PERIOD_MS.saturating_mul(10);

pub const REASONS_MAX: usize = 16;

const OTHER: usize = REASONS_MAX - 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActKind {
    Gate,
    Sanitize,
    Drop,
    Recover,
    Record,
}

impl ActKind {
    fn verb(self, would: bool) -> &'static str {
        let (acted, would_act) = match self {
            ActKind::Gate => ("blocked", "would block"),
            ActKind::Sanitize => ("sanitized", "would sanitize"),
            ActKind::Drop => ("dropped", "would drop"),
            ActKind::Recover => ("recovered", "would recover"),
            ActKind::Record => ("recorded", "recorded"),
        };
        if would { would_act } else { acted }
    }
}

#[derive(Debug)]
pub struct Activity {
    id: &'static str,
    kind: ActKind,
    class_name: fn(u8) -> Option<&'static str>,
    checked: AtomicU32,
    passed: AtomicU32,
    acted: AtomicU32,
    would: AtomicU32,
    recorded: AtomicU32,
    reasons: [AtomicU32; REASONS_MAX],
    blocks: u16,
    blocked: AtomicU32,
    next_line_ms: AtomicU64,
    since_ms: AtomicU64,
    shown: AtomicU32,
}

const TOGGLED: u32 = 1 << 31;
const SHAPE_PASSED: u32 = 1;
const SHAPE_OWN: u32 = 1 << 1;
const SHAPE_BLOCKED: u32 = 1 << 2;
const SHAPE_WOULD: u32 = 1 << 3;
const SHAPE_RECORDED: u32 = 1 << 4;
const SHAPE_REASONS_SHIFT: u32 = 5;
const _: () = assert!(SHAPE_REASONS_SHIFT as usize + REASONS_MAX < 31);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Passed,
    Acted(u8),
    Would(u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Snapshot {
    pub checked: u32,
    pub passed: u32,
    pub acted: u32,
    pub would: u32,
    pub recorded: u32,
    pub blocked: u32,
    pub reasons: [u32; REASONS_MAX],
}

impl Snapshot {
    pub fn is_empty(&self) -> bool {
        self.checked == 0
            && self.passed == 0
            && self.acted == 0
            && self.would == 0
            && self.recorded == 0
    }

    pub fn shape(&self) -> u32 {
        let blocked = self.blocked.min(self.acted);
        let mut bits = 0;
        for (bit, n) in [
            (SHAPE_PASSED, self.passed),
            (SHAPE_OWN, self.acted.saturating_sub(blocked)),
            (SHAPE_BLOCKED, blocked),
            (SHAPE_WOULD, self.would),
            (SHAPE_RECORDED, self.recorded),
        ] {
            if n != 0 {
                bits |= bit;
            }
        }
        for (i, &n) in (0u32..).zip(&self.reasons) {
            if n != 0 {
                bits |= 1u32.wrapping_shl(SHAPE_REASONS_SHIFT.saturating_add(i));
            }
        }
        bits
    }
}

/// Saturates instead of wrapping, so a flooded counter never reads as quiet.
#[inline]
fn bump(c: &AtomicU32) {
    let _ = c.try_update(Relaxed, Relaxed, |n| n.checked_add(1));
}

impl Activity {
    pub const fn new(
        id: &'static str,
        kind: ActKind,
        class_name: fn(u8) -> Option<&'static str>,
    ) -> Activity {
        Activity {
            id,
            kind,
            class_name,
            checked: AtomicU32::new(0),
            passed: AtomicU32::new(0),
            acted: AtomicU32::new(0),
            would: AtomicU32::new(0),
            recorded: AtomicU32::new(0),
            reasons: [const { AtomicU32::new(0) }; REASONS_MAX],
            blocks: 0,
            blocked: AtomicU32::new(0),
            next_line_ms: AtomicU64::new(0),
            since_ms: AtomicU64::new(0),
            shown: AtomicU32::new(0),
        }
    }

    pub const fn with_blocks(mut self, codes: u16) -> Activity {
        self.blocks = codes;
        self
    }

    fn blocks(&self, code: u8) -> bool {
        self.kind != ActKind::Gate
            && u32::from(code) < u16::BITS
            && self.blocks.wrapping_shr(u32::from(code)) & 1 != 0
    }

    fn verb_for(&self, code: u8, would: bool) -> &'static str {
        let kind = if self.blocks(code) {
            ActKind::Gate
        } else {
            self.kind
        };
        kind.verb(would)
    }

    #[cfg(test)]
    pub fn id(&self) -> &'static str {
        self.id
    }

    #[cfg(test)]
    pub fn kind(&self) -> ActKind {
        self.kind
    }

    pub fn class_name(&self, code: u8) -> Option<&'static str> {
        (self.class_name)(code)
    }

    #[inline]
    pub fn count(&self, v: Verdict, t: &impl Telemetry) {
        match v {
            Verdict::Passed => self.passed(t),
            Verdict::Acted(code) => self.acted(code, t),
            Verdict::Would(code) => self.would(code, t),
        }
    }

    pub fn each(&self, what: &str, v: Verdict, t: &impl Telemetry) {
        self.count(v, t);
        each_line(self, what, v, t);
    }

    #[inline]
    pub fn passed(&self, t: &impl Telemetry) {
        if !t.may_log() {
            return;
        }
        bump(&self.passed);
        bump(&self.checked);
    }

    #[inline]
    pub fn acted(&self, code: u8, t: &impl Telemetry) {
        if t.may_log() && !ROUTINE.contains(&self.id) {
            let _ = ACTED.fetch_add(1, Relaxed);
        }
        self.flagged(&self.acted, code, self.blocks(code), t);
    }

    #[inline]
    pub fn would(&self, code: u8, t: &impl Telemetry) {
        self.flagged(&self.would, code, false, t);
    }

    #[inline]
    pub fn recorded(&self, code: u8, t: &impl Telemetry) {
        self.flagged(&self.recorded, code, false, t);
    }

    #[inline]
    fn flagged(&self, outcome: &AtomicU32, code: u8, refused: bool, t: &impl Telemetry) {
        if !t.may_log() {
            return;
        }
        if refused {
            bump(&self.blocked);
        }
        bump(outcome);
        let slot = usize::from(code).min(OTHER);
        if let Some(r) = self.reasons.get(slot) {
            bump(r);
        }
        bump(&self.checked);
    }

    fn peek(&self) -> Snapshot {
        let mut s = Snapshot {
            checked: self.checked.load(Relaxed),
            passed: self.passed.load(Relaxed),
            acted: self.acted.load(Relaxed),
            would: self.would.load(Relaxed),
            recorded: self.recorded.load(Relaxed),
            blocked: self.blocked.load(Relaxed),
            ..Snapshot::default()
        };
        for (out, r) in s.reasons.iter_mut().zip(&self.reasons) {
            *out = r.load(Relaxed);
        }
        s
    }

    /// Reads and resets. Parts are swapped before `checked` (the reverse of bumping), so a racing
    /// check is never lost, only split across windows.
    pub fn take(&self) -> Snapshot {
        let mut s = Snapshot {
            passed: self.passed.swap(0, Relaxed),
            acted: self.acted.swap(0, Relaxed),
            would: self.would.swap(0, Relaxed),
            recorded: self.recorded.swap(0, Relaxed),
            blocked: self.blocked.swap(0, Relaxed),
            ..Snapshot::default()
        };
        for (out, r) in s.reasons.iter_mut().zip(&self.reasons) {
            *out = r.swap(0, Relaxed);
        }
        s.checked = self.checked.swap(0, Relaxed);
        s
    }
}

pub trait ClassTable: InputClass {
    const VARIANTS: &'static [Self];
}

pub fn class_name<C: ClassTable>(code: u8) -> Option<&'static str> {
    C::VARIANTS
        .iter()
        .find(|c| c.code() == code)
        .map(|c| c.name())
}

pub fn named(names: &'static [&'static str], code: u8) -> Option<&'static str> {
    names
        .get(usize::from(code))
        .copied()
        .filter(|_| usize::from(code) < OTHER)
}

#[inline]
pub fn verdict(ok: bool, code: u8) -> Verdict {
    if ok {
        Verdict::Passed
    } else {
        Verdict::Acted(code)
    }
}

pub fn no_class(_code: u8) -> Option<&'static str> {
    None
}

const LISTED_MAX: usize = 5;

pub fn render_summary(
    a: &Activity,
    s: &Snapshot,
    window_ms: u64,
    since_toggle: bool,
    out: &mut String,
) -> bool {
    if s.is_empty() {
        return false;
    }
    let secs = window_ms.saturating_add(500).saturating_div(1000).max(1);
    let checked = [s.acted, s.would, s.recorded]
        .into_iter()
        .fold(s.passed, u32::saturating_add);
    let _ = write!(
        out,
        "protect: {} last {secs}s: checked {checked}, passed {}",
        a.id, s.passed
    );
    let blocked = s.blocked.min(s.acted);
    let own = s.acted.saturating_sub(blocked);
    if own != 0 {
        let _ = write!(out, ", {} {own}", a.kind.verb(false));
    }
    if blocked != 0 {
        let _ = write!(out, ", {} {blocked}", ActKind::Gate.verb(false));
    }
    if s.would != 0 {
        let _ = write!(out, ", {} {}", a.kind.verb(true), s.would);
    }
    if s.recorded != 0 {
        let _ = write!(out, ", {} {}", ActKind::Record.verb(false), s.recorded);
    }
    let mut entries: [(&'static str, u32); REASONS_MAX] = [("", 0); REASONS_MAX];
    let mut len = 0usize;
    let mut other = 0u32;
    for (code, &n) in s.reasons.iter().enumerate() {
        if n == 0 {
            continue;
        }
        let name = u8::try_from(code)
            .ok()
            .filter(|_| code != OTHER)
            .and_then(a.class_name);
        match (name, entries.get_mut(len)) {
            (Some(name), Some(slot)) => {
                *slot = (name, n);
                len = len.saturating_add(1);
            }
            _ => other = other.saturating_add(n),
        }
    }
    if other != 0
        && let Some(slot) = entries.get_mut(len)
    {
        *slot = ("other", other);
        len = len.saturating_add(1);
    }
    let entries = entries.get_mut(..len).unwrap_or_default();
    entries.sort_by_key(|e| core::cmp::Reverse(e.1));
    for (i, (name, n)) in entries.iter().take(LISTED_MAX).enumerate() {
        out.push_str(if i == 0 { " (" } else { ", " });
        let _ = write!(out, "{name} x{n}");
    }
    let more = entries.len().saturating_sub(LISTED_MAX);
    if more != 0 {
        let _ = write!(out, ", +{more} more");
    }
    if !entries.is_empty() {
        out.push(')');
    }
    if since_toggle {
        out.push_str(" (counting since logging was turned on)");
    }
    true
}

const SEEN_NONE: u8 = 0;
const SEEN_OFF: u8 = 1;
const SEEN_ON: u8 = 2;

struct Writer {
    last_emit_ms: AtomicU64,
    last_full_ms: AtomicU64,
    seen: AtomicU8,
    /// Whether this check may go quiet while it only passes.
    quiet: fn(&str) -> bool,
    release: AtomicBool,
    last_release_ms: AtomicU64,
}

impl Writer {
    const fn new(quiet: fn(&str) -> bool) -> Writer {
        Writer {
            last_emit_ms: AtomicU64::new(0),
            last_full_ms: AtomicU64::new(0),
            seen: AtomicU8::new(SEEN_NONE),
            quiet,
            release: AtomicBool::new(false),
            last_release_ms: AtomicU64::new(0),
        }
    }

    fn track(&self, table: &[&Activity], t: &impl Telemetry, now_ms: u64) -> bool {
        let on = t.may_log();
        let prev = self.seen.swap(if on { SEEN_ON } else { SEEN_OFF }, Relaxed);
        if on && prev != SEEN_ON {
            let shown = if prev == SEEN_OFF { TOGGLED } else { 0 };
            for a in table {
                if prev == SEEN_OFF {
                    let _ = a.take();
                }
                a.since_ms.store(now_ms, Relaxed);
                a.shown.store(shown, Relaxed);
            }
            self.last_emit_ms.store(now_ms, Relaxed);
            self.last_full_ms.store(now_ms, Relaxed);
            self.last_release_ms.store(now_ms, Relaxed);
        }
        on
    }

    fn write(&self, table: &[&Activity], t: &impl Telemetry, now_ms: u64, full: bool) {
        let mut line = String::new();
        let due = now_ms.saturating_sub(self.last_release_ms.load(Relaxed)) >= QUIET_PERIOD_MS;
        let release = self.release.swap(false, Relaxed) || due;
        if release {
            self.last_release_ms.store(now_ms, Relaxed);
        }
        for a in table {
            let shape = a.peek().shape();
            if !release && shape == SHAPE_PASSED && (self.quiet)(a.id) {
                continue;
            }
            let full = full || release;
            if shape == 0 || (!full && shape == a.shown.load(Relaxed) & !TOGGLED) {
                continue;
            }
            let s = a.take();
            if s.is_empty() {
                continue;
            }
            let since = a.since_ms.swap(now_ms, Relaxed);
            let toggled = a.shown.swap(s.shape(), Relaxed) & TOGGLED != 0;
            line.clear();
            if render_summary(a, &s, now_ms.saturating_sub(since), toggled, &mut line) {
                t.log(Level::Info, format_args!("{line}"));
            }
        }
    }

    fn emit(&self, table: &[&Activity], t: &impl Telemetry, now_ms: u64) {
        if !self.track(table, t, now_ms) {
            return;
        }
        let last = self.last_emit_ms.load(Relaxed);
        if now_ms.saturating_sub(last) < LOG_PERIOD_MS {
            return;
        }
        if self
            .last_emit_ms
            .compare_exchange(last, now_ms, Relaxed, Relaxed)
            .is_err()
        {
            return;
        }
        let full = now_ms.saturating_sub(self.last_full_ms.load(Relaxed)) >= SUMMARY_PERIOD_MS;
        if full {
            self.last_full_ms.store(now_ms, Relaxed);
        }
        self.write(table, t, now_ms, full);
    }

    #[cfg(test)]
    fn flush(&self, table: &[&Activity], t: &impl Telemetry, now_ms: u64) {
        if !self.track(table, t, now_ms) {
            return;
        }
        self.last_emit_ms.store(now_ms, Relaxed);
        self.last_full_ms.store(now_ms, Relaxed);
        self.write(table, t, now_ms, true);
    }
}

/// Betas keep their counts coming: the installer and testers read them.
fn stable(id: &str) -> bool {
    !super::registry::REGISTRY
        .iter()
        .any(|sw| sw.id() == id && sw.stage() == super::Stage::Beta)
}

static WRITER: Writer = Writer::new(stable);

/// The next summary includes the checks that only passed, such as at the end of a match.
pub fn release_quiet() {
    WRITER.release.store(true, Relaxed);
}

pub fn emit_all(t: &impl Telemetry, now_ms: u64) {
    WRITER.emit(TABLE, t, now_ms);
}

pub const EACH_LINE_PERIOD_MS: u64 = 1_000;

pub const EACH_WINDOW_LINES: u32 = 16;

#[derive(Debug, Default)]
pub struct LineBudget(AtomicU64);

const BUDGET_COUNT_BITS: u32 = 16;
const BUDGET_COUNT_MASK: u64 = (1 << BUDGET_COUNT_BITS) - 1;

impl LineBudget {
    pub const fn new() -> LineBudget {
        LineBudget(AtomicU64::new(0))
    }

    pub fn take(&self, now_ms: u64) -> bool {
        let now = now_ms & (u64::MAX >> BUDGET_COUNT_BITS);
        self.0
            .try_update(Relaxed, Relaxed, |w| {
                let start = w.wrapping_shr(BUDGET_COUNT_BITS);
                let used = w & BUDGET_COUNT_MASK;
                if now.saturating_sub(start) >= LOG_PERIOD_MS {
                    Some(now.wrapping_shl(BUDGET_COUNT_BITS) | 1)
                } else if used < u64::from(EACH_WINDOW_LINES) {
                    used.checked_add(1).map(|u| (w & !BUDGET_COUNT_MASK) | u)
                } else {
                    None
                }
            })
            .is_ok()
    }
}

pub static EACH_BUDGET: LineBudget = LineBudget::new();

pub fn each_line(a: &Activity, what: &str, v: Verdict, t: &impl Telemetry) {
    if !t.may_log() {
        return;
    }
    let now = t.now_ms();
    let next = a.next_line_ms.load(Relaxed);
    if now < next
        || a.next_line_ms
            .compare_exchange(
                next,
                now.saturating_add(EACH_LINE_PERIOD_MS),
                Relaxed,
                Relaxed,
            )
            .is_err()
    {
        return;
    }
    if !t.line_budget().take(now) {
        return;
    }
    let (verb, code) = match v {
        Verdict::Passed => {
            t.log(
                Level::Info,
                format_args!("protect: {} checked {what}: passed", a.id),
            );
            return;
        }
        Verdict::Acted(code) => (a.verb_for(code, false), code),
        Verdict::Would(code) => (a.verb_for(code, true), code),
    };
    match a.class_name(code) {
        Some(class) => t.log(
            Level::Info,
            format_args!("protect: {} checked {what}: {verb} ({class})", a.id),
        ),
        None => t.log(
            Level::Info,
            format_args!("protect: {} checked {what}: {verb}", a.id),
        ),
    }
}

pub static NET_034: Activity = Activity::new(
    "NET-034",
    ActKind::Gate,
    class_name::<super::net::member_count::MemberCountClass>,
);
pub static NET_035: Activity = Activity::new(
    "NET-035",
    ActKind::Gate,
    class_name::<super::net::element_overflow::ElementOverflowClass>,
);
pub static NET_036: Activity = Activity::new(
    "NET-036",
    ActKind::Gate,
    class_name::<super::net::join_party::JoinPartyClass>,
);
pub static NET_037: Activity = Activity::new(
    "NET-037",
    ActKind::Gate,
    class_name::<super::net::lobby_state::LobbyStateClass>,
);
pub static NET_038: Activity = Activity::new(
    "NET-038",
    ActKind::Gate,
    class_name::<super::net::lobby_state::LobbyStateClass>,
);
pub static NET_039: Activity = Activity::new(
    "NET-039",
    ActKind::Gate,
    class_name::<super::net::heartbeat_nominees::HeartbeatNomineesClass>,
);
pub static NET_040: Activity = Activity::new(
    "NET-040",
    ActKind::Gate,
    class_name::<super::net::msg_type_range::MsgTypeRangeClass>,
);
pub static NET_041: Activity = Activity::new(
    "NET-041",
    ActKind::Gate,
    class_name::<super::net::host_disconnect_sender::HostDisconnectSenderClass>,
);
pub static NET_048: Activity = Activity::new(
    "NET-048",
    ActKind::Gate,
    class_name::<super::net::client_disconnect::ClientDisconnectClass>,
);
pub static NET_049: Activity = Activity::new(
    "NET-049",
    ActKind::Gate,
    class_name::<super::net::voice_subpacket::VoiceSubpacketClass>,
);
pub static NET_050: Activity = Activity::new(
    "NET-050",
    ActKind::Gate,
    class_name::<super::net::reliable_data::ReliableDataClass>,
);
pub static NET_051: Activity = Activity::new(
    "NET-051",
    ActKind::Gate,
    class_name::<super::net::peer_info::PeerInfoClass>,
);
pub static NET_052: Activity = Activity::new(
    "NET-052",
    ActKind::Gate,
    class_name::<super::net::content_relay::ContentRelayClass>,
);
pub static NET_053: Activity = Activity::new(
    "NET-053",
    ActKind::Gate,
    class_name::<super::net::voice_subpacket_walk::VoiceSubpacketWalkClass>,
);
pub static NET_054: Activity = Activity::new(
    "NET-054",
    ActKind::Gate,
    class_name::<super::net::agreement_response::AgreementResponseClass>,
);
pub static NET_055: Activity = Activity::new(
    "NET-055",
    ActKind::Gate,
    class_name::<super::net::migrate_test::MigrateTestClass>,
);
pub static NET_056: Activity = Activity::new(
    "NET-056",
    ActKind::Gate,
    class_name::<super::net::migrate_start::MigrateStartClass>,
);
pub static NET_042: Activity = Activity::new(
    "NET-042",
    ActKind::Gate,
    class_name::<super::net::unvalidated_lobby_types::UnvalidatedLobbyTypesClass>,
);
pub static NET_043: Activity = Activity::new(
    "NET-043",
    ActKind::Gate,
    class_name::<super::net::null_session_lobby_type::NullSessionLobbyTypeClass>,
);
pub static STEAM_018: Activity = Activity::new(
    "STEAM-018",
    ActKind::Sanitize,
    class_name::<crate::game::server_command_text::ServercmdTextClass>,
);
pub static STEAM_019: Activity = Activity::new(
    "STEAM-019",
    ActKind::Gate,
    class_name::<super::steam::lui_model_spam::LuiModelSpamClass>,
);
pub static STEAM_034: Activity = Activity::new(
    "STEAM-034",
    ActKind::Gate,
    class_name::<super::steam::lui_notify_rate::LuiNotifyRateClass>,
);
pub static STEAM_020: Activity = Activity::new(
    "STEAM-020",
    ActKind::Gate,
    class_name::<super::steam::remote_video_url::RemoteVideoUrlClass>,
);
pub static STEAM_021: Activity = Activity::new(
    "STEAM-021",
    ActKind::Sanitize,
    class_name::<super::steam::demo_xanim_cap::DemoXanimCapClass>,
);
pub static NET_044: Activity = Activity::new(
    "NET-044",
    ActKind::Gate,
    class_name::<super::net::client_reliable_ack::ClientReliableAckClass>,
);
pub static STEAM_030: Activity = Activity::new(
    "STEAM-030",
    ActKind::Sanitize,
    class_name::<crate::game::sys_error_format::SysErrorFormatClass>,
);
pub static STEAM_024: Activity = Activity::new("STEAM-024", ActKind::Gate, |c| {
    named(&["debugger-server-disabled"], c)
});
pub static STEAM_025: Activity = Activity::new(
    "STEAM-025",
    ActKind::Gate,
    class_name::<super::steam::paragon_icon_index::ParagonIconIndexClass>,
);
pub static STEAM_027: Activity = Activity::new(
    "STEAM-027",
    ActKind::Gate,
    class_name::<super::steam::native_load::NativeLoadClass>,
);
pub static STEAM_031: Activity = Activity::new(
    "STEAM-031",
    ActKind::Gate,
    class_name::<super::steam::require_path::RequirePathClass>,
);
pub static STEAM_032: Activity = Activity::new(
    "STEAM-032",
    ActKind::Gate,
    class_name::<super::steam::gs_p2p_oversize::GsP2pClass>,
);
pub static NET_045: Activity = Activity::new(
    "NET-045",
    ActKind::Drop,
    class_name::<netauth_engine::class::PeerAuthClass>,
);
pub static NET_046: Activity = Activity::new(
    "NET-046",
    ActKind::Gate,
    class_name::<super::net::configstring_index::ConfigStringIndexClass>,
);
pub static NET_047: Activity = Activity::new(
    "NET-047",
    ActKind::Gate,
    class_name::<super::net::server_dvar::ServerDvarClass>,
);
pub static STEAM_033: Activity = Activity::new(
    "STEAM-033",
    ActKind::Gate,
    class_name::<crate::lua::open_url::OpenUrlClass>,
);
pub static STEAM_035: Activity = Activity::new(
    "STEAM-035",
    ActKind::Record,
    class_name::<super::steam::io_open::IoOpenClass>,
);
pub static STEAM_036: Activity = Activity::new(
    "STEAM-036",
    ActKind::Gate,
    class_name::<super::steam::io_popen::IoPopenClass>,
);
pub static STEAM_037: Activity = Activity::new(
    "STEAM-037",
    ActKind::Record,
    class_name::<super::steam::asset_stream::AssetStreamClass>,
);
pub static STEAM_038: Activity = Activity::new(
    "STEAM-038",
    ActKind::Gate,
    class_name::<super::steam::own_files::OwnFilesClass>,
);
pub static STEAM_039: Activity = Activity::new(
    "STEAM-039",
    ActKind::Sanitize,
    class_name::<super::steam::chunk_length::ChunkLengthClass>,
);
pub static STEAM_040: Activity = Activity::new(
    "STEAM-040",
    ActKind::Record,
    class_name::<super::steam::asset_pointer::AssetPointerClass>,
);
pub static STEAM_041: Activity = Activity::new(
    "STEAM-041",
    ActKind::Sanitize,
    class_name::<crate::game::misc_hooks::WrappedTextClass>,
);
pub static NET_057: Activity = Activity::new(
    "NET-057",
    ActKind::Gate,
    class_name::<super::net::connection_gate::ConnectionClass>,
);
pub static STEAM_042: Activity = Activity::new(
    "STEAM-042",
    ActKind::Gate,
    class_name::<super::steam::ticket_record::TicketRecordClass>,
);

pub static CFG_011: Activity = Activity::new(
    "CFG-011",
    ActKind::Gate,
    crate::lua::mod_name::mod_name_class,
);
pub static CFG_015: Activity = Activity::new(
    "CFG-015",
    ActKind::Gate,
    crate::game::campaign_fixes::gsc_class,
);
pub static EXC_001: Activity = Activity::new("EXC-001", ActKind::Recover, no_class);
pub static EXC_002: Activity = Activity::new("EXC-002", ActKind::Recover, no_class);
pub static EXC_003: Activity = Activity::new("EXC-003", ActKind::Recover, no_class);
pub static EXC_004: Activity = Activity::new("EXC-004", ActKind::Recover, no_class);
pub static EXC_005: Activity = Activity::new("EXC-005", ActKind::Recover, no_class);
pub static EXC_006: Activity = Activity::new("EXC-006", ActKind::Recover, no_class);
pub static EXC_007: Activity = Activity::new("EXC-007", ActKind::Recover, no_class);
pub static EXC_008: Activity = Activity::new("EXC-008", ActKind::Recover, no_class);
pub static EXC_009: Activity = Activity::new("EXC-009", ActKind::Recover, no_class);
pub static EXC_010: Activity = Activity::new("EXC-010", ActKind::Recover, no_class);
pub static EXC_011: Activity = Activity::new("EXC-011", ActKind::Recover, no_class);
pub static EXC_012: Activity = Activity::new("EXC-012", ActKind::Recover, no_class);
pub static EXC_013: Activity = Activity::new("EXC-013", ActKind::Recover, no_class);
pub static EXC_014: Activity = Activity::new("EXC-014", ActKind::Recover, no_class);
pub static EXC_015: Activity = Activity::new("EXC-015", ActKind::Recover, no_class);
pub static EXC_016: Activity = Activity::new("EXC-016", ActKind::Recover, no_class);
pub static EXC_017: Activity = Activity::new("EXC-017", ActKind::Recover, no_class);
pub static EXC_018: Activity = Activity::new("EXC-018", ActKind::Recover, no_class);
pub static EXC_020: Activity = Activity::new("EXC-020", ActKind::Recover, no_class);
pub static NET_003: Activity = Activity::new(
    "NET-003",
    ActKind::Drop,
    crate::net::checksum::checksum_class,
);
pub static NET_005: Activity =
    Activity::new("NET-005", ActKind::Gate, crate::net::package::package_class);
pub static NET_006: Activity =
    Activity::new("NET-006", ActKind::Gate, crate::net::package::package_class);
pub static NET_007: Activity =
    Activity::new("NET-007", ActKind::Gate, crate::net::package::package_class);
pub static NET_008: Activity = Activity::new(
    "NET-008",
    ActKind::Sanitize,
    crate::net::package::package_class,
);
pub static NET_009: Activity = Activity::new("NET-009", ActKind::Gate, no_class);
pub static NET_010: Activity = Activity::new("NET-010", ActKind::Sanitize, no_class);
pub static NET_011: Activity = Activity::new("NET-011", ActKind::Drop, crate::net::p2p::p2p_class);
pub static NET_012: Activity = Activity::new("NET-012", ActKind::Drop, crate::net::p2p::p2p_class);
pub static NET_013: Activity = Activity::new("NET-013", ActKind::Drop, no_class);
pub static NET_015: Activity =
    Activity::new("NET-015", ActKind::Drop, crate::net::instant::im_class);
pub static NET_016: Activity = Activity::new("NET-016", ActKind::Drop, no_class);
pub static NET_017: Activity = Activity::new("NET-017", ActKind::Drop, no_class);
pub static NET_018: Activity = Activity::new(
    "NET-018",
    ActKind::Drop,
    crate::net::info::info_response_class,
);
pub static NET_019: Activity = Activity::new("NET-019", ActKind::Gate, no_class);
pub static NET_020: Activity = Activity::new("NET-020", ActKind::Gate, no_class);
pub static NET_021: Activity = Activity::new(
    "NET-021",
    ActKind::Gate,
    crate::net::connectionless::connectionless_class,
);
pub static NET_022: Activity = Activity::new("NET-022", ActKind::Sanitize, no_class);
pub static NET_023: Activity = Activity::new(
    "NET-023",
    ActKind::Sanitize,
    crate::net::menu::menu_args_class,
)
.with_blocks(crate::net::menu::MENU_ARGS_BLOCKS);
pub static NET_024: Activity = Activity::new(
    "NET-024",
    ActKind::Sanitize,
    crate::net::menu::menu_event_class,
);
pub static NET_025: Activity =
    Activity::new("NET-025", ActKind::Gate, crate::net::menu::menu_ban_class);
pub static NET_026: Activity = Activity::new("NET-026", ActKind::Sanitize, no_class);
pub static NET_027: Activity = Activity::new("NET-027", ActKind::Gate, |c| {
    named(&["game-server-disabled"], c)
});
pub static STEAM_002: Activity =
    Activity::new("STEAM-002", ActKind::Drop, crate::net::p2p::p2p_class);
pub static STEAM_004: Activity =
    Activity::new("STEAM-004", ActKind::Gate, crate::steam::chat::chat_class);
pub static STEAM_005: Activity = Activity::new(
    "STEAM-005",
    ActKind::Sanitize,
    crate::steam::replace::lobby_type_class,
);
pub static STEAM_007: Activity = Activity::new(
    "STEAM-007",
    ActKind::Sanitize,
    crate::game::misc_hooks::directive_class,
);
pub static STEAM_008: Activity = Activity::new(
    "STEAM-008",
    ActKind::Sanitize,
    crate::game::misc_hooks::model_string_class,
);
pub static STEAM_009: Activity = Activity::new(
    "STEAM-009",
    ActKind::Gate,
    crate::game::misc_hooks::model_path_class,
);
pub static STEAM_010: Activity = Activity::new(
    "STEAM-010",
    ActKind::Gate,
    crate::game::misc_hooks::allocate_node_class,
);
pub static STEAM_011: Activity = Activity::new("STEAM-011", ActKind::Gate, no_class);
pub static STEAM_012: Activity = Activity::new("STEAM-012", ActKind::Gate, no_class);
pub static STEAM_013: Activity = Activity::new("STEAM-013", ActKind::Gate, no_class);
pub static STEAM_014: Activity = Activity::new("STEAM-014", ActKind::Gate, no_class);
pub static STEAM_015: Activity = Activity::new("STEAM-015", ActKind::Gate, no_class);
pub static STEAM_016: Activity = Activity::new(
    "STEAM-016",
    ActKind::Sanitize,
    crate::game::misc_hooks::system_info_class,
);

pub static TABLE: &[&Activity] = &[
    &NET_034, &NET_035, &NET_036, &NET_037, &NET_038, &NET_039, &NET_040, &NET_041, &NET_042,
    &NET_043, &STEAM_018, &STEAM_019, &STEAM_020, &STEAM_021, &NET_044, &STEAM_030, &STEAM_024,
    &STEAM_025, &STEAM_027, &STEAM_031, &STEAM_032, &NET_045, &NET_046, &NET_047, &STEAM_033,
    &STEAM_034, &NET_048, &NET_049, &NET_050, &NET_051, &NET_052, &NET_053, &NET_054, &NET_055,
    &NET_056, &STEAM_035, &STEAM_036, &STEAM_037, &STEAM_038, &STEAM_039, &STEAM_040, &STEAM_041,
    &NET_057, &STEAM_042, &CFG_011, &CFG_015, &EXC_001, &EXC_002, &EXC_003, &EXC_004, &EXC_005,
    &EXC_006, &EXC_007, &EXC_008, &EXC_009, &EXC_010, &EXC_011, &EXC_012, &EXC_013, &EXC_014,
    &EXC_015, &EXC_016, &EXC_017, &EXC_018, &EXC_020, &NET_003, &NET_005, &NET_006, &NET_007,
    &NET_008, &NET_009, &NET_010, &NET_011, &NET_012, &NET_013, &NET_015, &NET_016, &NET_017,
    &NET_018, &NET_019, &NET_020, &NET_021, &NET_022, &NET_023, &NET_024, &NET_025, &NET_026,
    &NET_027, &STEAM_002, &STEAM_004, &STEAM_005, &STEAM_007, &STEAM_008, &STEAM_009, &STEAM_010,
    &STEAM_011, &STEAM_012, &STEAM_013, &STEAM_014, &STEAM_015, &STEAM_016,
];

#[cfg(test)]
mod tests {
    use super::*;

    use crate::protections::recording::Recording;

    fn fake(may_log: bool) -> Recording {
        let t = Recording::new();
        t.may_log.set(may_log);
        t
    }

    fn codes_fit<C: ClassTable>() {
        for (i, c) in C::VARIANTS.iter().enumerate() {
            assert!(usize::from(c.code()) <= REASONS_MAX - 2, "{}", c.name());
            assert_eq!(class_name::<C>(c.code()), Some(c.name()));
            for d in C::VARIANTS.iter().skip(i + 1) {
                assert_ne!(c.code(), d.code(), "{} and {}", c.name(), d.name());
            }
        }
    }
    #[test]
    fn class_codes_fit() {
        macro_rules! codes_fit_all {
            ($($t:ty),* $(,)?) => { $( codes_fit::<$t>(); )* };
        }
        use crate::protections::{net, steam};
        codes_fit_all!(
            crate::game::misc_hooks::WrappedTextClass,
            crate::game::server_command_text::ServercmdTextClass,
            crate::game::sys_error_format::SysErrorFormatClass,
            net::client_reliable_ack::ClientReliableAckClass,
            net::connection_gate::ConnectionClass,
            net::element_overflow::ElementOverflowClass,
            net::heartbeat_nominees::HeartbeatNomineesClass,
            net::host_disconnect_sender::HostDisconnectSenderClass,
            net::join_party::JoinPartyClass,
            net::unvalidated_lobby_types::UnvalidatedLobbyTypesClass,
            net::lobby_state::LobbyStateClass,
            net::member_count::MemberCountClass,
            net::msg_type_range::MsgTypeRangeClass,
            net::null_session_lobby_type::NullSessionLobbyTypeClass,
            netauth_engine::class::PeerAuthClass,
            steam::asset_pointer::AssetPointerClass,
            steam::asset_stream::AssetStreamClass,
            steam::chunk_length::ChunkLengthClass,
            steam::demo_xanim_cap::DemoXanimCapClass,
            steam::gs_p2p_oversize::GsP2pClass,
            steam::io_open::IoOpenClass,
            steam::io_popen::IoPopenClass,
            steam::lui_model_spam::LuiModelSpamClass,
            steam::lui_notify_rate::LuiNotifyRateClass,
            steam::native_load::NativeLoadClass,
            steam::own_files::OwnFilesClass,
            steam::paragon_icon_index::ParagonIconIndexClass,
            steam::remote_video_url::RemoteVideoUrlClass,
            steam::require_path::RequirePathClass,
            steam::ticket_record::TicketRecordClass,
            net::configstring_index::ConfigStringIndexClass,
            net::server_dvar::ServerDvarClass,
            crate::lua::open_url::OpenUrlClass,
            net::reliable_data::ReliableDataClass,
        );
    }

    #[test]
    fn class_codes_and_names_are_pinned() {
        macro_rules! pinned {
            ($($t:ty { $($v:ident = $code:literal $name:literal),+ $(,)? })+) => { $(
                let want: &[(u8, &str)] = &[$(($code, $name)),+];
                let table: Vec<_> = <$t>::VARIANTS.iter().map(|c| (c.code(), c.name())).collect();
                assert_eq!(table, want, "{}", stringify!($t));
                $( assert_eq!((<$t>::$v.code(), <$t>::$v.name()), ($code, $name)); )+
            )+ };
        }
        pinned! {
            crate::game::misc_hooks::WrappedTextClass {
                Console = 0 "console-text-broken-escape",
                CountedLines = 1 "counted-text-broken-escape",
            }
            crate::game::server_command_text::ServercmdTextClass {
                HostMessageText = 0 "host-message-text",
            }
            crate::game::sys_error_format::SysErrorFormatClass {
                ErrorTextAsFormat = 0 "error-text-as-format",
            }
            crate::lua::mod_name::ModNameClass {
                Unreadable = 0 "mod-name-unreadable",
                Unterminated = 1 "mod-name-unterminated",
                Unsafe = 2 "mod-name-unsafe",
            }
            crate::lua::open_url::OpenUrlClass {
                Missing = 0 "open-url-missing",
                NotWeb = 1 "open-url-not-web",
                Malformed = 2 "open-url-malformed",
                Declined = 3 "open-url-declined",
            }
            crate::protections::net::agreement_response::AgreementResponseClass {
                ForAnother = 0 "agreement-response-for-another",
            }
            crate::protections::net::client_disconnect::ClientDisconnectClass {
                DisconnectOfAnother = 0 "client-disconnect-of-another",
            }
            crate::protections::net::client_reliable_ack::ClientReliableAckClass {
                OutOfWindow = 0 "reliable-ack-out-of-window",
            }
            crate::protections::net::configstring_index::ConfigStringIndexClass {
                IndexOutOfRange = 0 "configstring-index-oob",
            }
            crate::protections::net::content_relay::ContentRelayClass {
                RelayFromNonHost = 0 "content-relay-from-non-host",
            }
            crate::protections::net::element_overflow::ElementOverflowClass {
                ElementAfterOverflow = 0 "element-after-overflow",
            }
            crate::protections::net::heartbeat_nominees::HeartbeatNomineesClass {
                OversizedNominees = 0 "heartbeat-oversized-nominees",
                Unavailable = 14 "inspector-unavailable",
            }
            crate::protections::net::host_disconnect_sender::HostDisconnectSenderClass {
                NonHostSender = 0 "host-disconnect-from-non-host",
            }
            crate::protections::net::join_party::JoinPartyClass {
                OversizedMembers = 0 "join-party-oversized-members",
                ElementWithoutMembers = 1 "join-party-element-without-members",
                ElementOverflow = 2 "join-party-element-overflow",
                ShortList = 3 "join-party-short-list",
                Malformed = 4 "join-party-malformed",
                Unavailable = 14 "inspector-unavailable",
            }
            crate::protections::net::lobby_state::LobbyStateClass {
                OversizedClients = 0 "lobby-state-oversized-clients",
                OversizedVotes = 1 "lobby-state-oversized-votes",
                ElementCountMismatch = 2 "lobby-state-element-count-mismatch",
                ShortList = 3 "lobby-state-short-list",
                NomineeOverflow = 4 "lobby-state-nominee-overflow",
                Malformed = 5 "lobby-state-malformed",
                ClientVoteCount = 6 "lobby-state-client-vote-count",
                Unavailable = 14 "inspector-unavailable",
            }
            crate::protections::net::member_count::MemberCountClass {
                OversizedMemberCount = 0 "oversized-member-count",
                NegativeCount = 1 "negative-count",
            }
            crate::protections::net::migrate_start::MigrateStartClass {
                NotAMember = 0 "migrate-start-to-non-member",
            }
            crate::protections::net::migrate_test::MigrateTestClass {
                AckForAnother = 0 "migrate-test-ack-for-another",
            }
            crate::protections::net::msg_type_range::MsgTypeRangeClass {
                UnknownType = 0 "unknown-lobby-msg-type",
            }
            crate::protections::net::null_session_lobby_type::NullSessionLobbyTypeClass {
                NullSessionLobbyType = 0 "null-session-lobby-type",
            }
            netauth_engine::class::PeerAuthClass {
                DatagramLength = 0 "datagram-length",
                DatagramNoSession = 1 "datagram-no-session",
                DatagramTag = 2 "datagram-tag",
                DatagramReplay = 3 "datagram-replay",
                DatagramIdentity = 4 "datagram-identity",
                ImTrailerMissing = 5 "im-trailer-missing",
                ImNoSession = 6 "im-no-session",
                ImTag = 7 "im-tag",
                ImReplay = 8 "im-replay",
                ImIdentity = 9 "im-identity",
                HandshakeMalformed = 10 "handshake-malformed",
                HandshakeConfirm = 11 "handshake-confirm",
                HandshakeRate = 12 "handshake-rate",
            }
            crate::protections::net::peer_info::PeerInfoClass {
                WriteOfAnother = 0 "peer-info-write-of-another",
            }
            crate::protections::net::reliable_data::ReliableDataClass {
                NonLeaderDisconnect = 0 "reliable-data-non-leader-disconnect",
                NonLeaderActivity = 1 "reliable-data-non-leader-activity",
                NonLeaderPlatformSession = 2 "reliable-data-non-leader-platform-session",
            }
            crate::protections::net::server_dvar::ServerDvarClass {
                Protected = 0 "server-dvar-protected",
                Create = 1 "server-dvar-create",
                Persisted = 2 "server-dvar-persisted",
            }
            crate::protections::net::unvalidated_lobby_types::UnvalidatedLobbyTypesClass {
                UnvalidatedType = 0 "unvalidated-lobby-msg-type",
            }
            crate::protections::net::voice_subpacket::VoiceSubpacketClass {
                ZeroLength = 0 "voice-subpacket-zero-length",
            }
            crate::protections::net::voice_subpacket_walk::VoiceSubpacketWalkClass {
                PastDeclared = 0 "voice-subpackets-past-declared-size",
                TalkerOutOfRange = 1 "voice-talker-out-of-range",
            }
            crate::protections::steam::asset_pointer::AssetPointerClass {
                UnknownBlock = 0 "asset-pointer-unknown-block",
                NoBlock = 1 "asset-pointer-no-block",
                PastBlockEnd = 2 "asset-pointer-past-block-end",
            }
            crate::protections::steam::asset_stream::AssetStreamClass {
                NegativeSize = 0 "asset-load-negative-size",
                NoBlock = 1 "asset-load-no-block",
                OutsideBlock = 2 "asset-load-outside-block",
                PastBlockEnd = 3 "asset-load-past-block-end",
                DeferredFull = 4 "asset-load-deferred-full",
            }
            crate::protections::steam::chunk_length::ChunkLengthClass {
                Stored = 0 "chunk-stored-length",
                Unpacked = 1 "chunk-unpacked-length",
                Ring = 2 "chunk-past-ring",
            }
            crate::protections::steam::demo_xanim_cap::DemoXanimCapClass {
                ListFull = 0 "demo-xanim-list-full",
            }
            crate::protections::net::connection_gate::ConnectionClass {
                Stranger = 0 "session-stranger",
                NotAPlayer = 1 "session-not-a-player",
                AuthUnavailable = 2 "session-auth-unavailable",
                LockBusy = 3 "session-lock-busy",
            }
            crate::protections::steam::ticket_record::TicketRecordClass {
                Short = 0 "ticket-record-short",
                Length = 1 "ticket-record-length",
            }
            crate::protections::steam::gs_p2p_oversize::GsP2pClass {
                Oversize = 0 "gs-p2p-oversize",
            }
            crate::protections::steam::io_open::IoOpenClass {
                ReadGame = 0 "io-read-game",
                ReadPatch = 1 "io-read-patch",
                ReadElsewhere = 2 "io-read-elsewhere",
                WriteGame = 3 "io-write-game",
                WritePatch = 4 "io-write-patch",
                WriteElsewhere = 5 "io-write-elsewhere",
                AppendGame = 6 "io-append-game",
                AppendPatch = 7 "io-append-patch",
                AppendElsewhere = 8 "io-append-elsewhere",
                UpdateGame = 9 "io-update-game",
                UpdatePatch = 10 "io-update-patch",
                UpdateElsewhere = 11 "io-update-elsewhere",
                Unclassified = 12 "io-open-unclassified",
            }
            crate::protections::steam::io_popen::IoPopenClass {
                ProgramStart = 0 "io-popen",
            }
            crate::protections::steam::lui_model_spam::LuiModelSpamClass {
                ArgCount = 0 "lui-notify-arg-count",
            }
            crate::protections::steam::lui_notify_rate::LuiNotifyRateClass {
                Rate = 0 "lui-notify-rate",
            }
            crate::protections::steam::native_load::NativeLoadClass {
                Unapproved = 0 "native-load-unapproved",
                Denied = 1 "native-load-denied",
                Unidentified = 2 "native-load-unidentified",
            }
            crate::protections::steam::own_files::OwnFilesClass {
                Write = 0 "own-file-write",
                ConfRead = 1 "own-conf-read",
                Unresolved = 2 "own-file-unresolved",
            }
            crate::protections::steam::paragon_icon_index::ParagonIconIndexClass {
                IdOutOfRange = 0 "paragon-icon-id-range",
                NoRecord = 1 "paragon-icon-no-record",
                PastEnd = 2 "paragon-icon-past-end",
            }
            crate::protections::steam::remote_video_url::RemoteVideoUrlClass {
                RemoteVideoStart = 0 "remote-video-start",
                RemoteUrl = 1 "cinematic-url",
            }
            crate::protections::steam::require_path::RequirePathClass {
                Overlong = 0 "require-path-overlong",
            }
        }
    }

    #[test]
    fn every_record_names_only_codes_that_fit() {
        for a in TABLE {
            for code in u8::try_from(OTHER).unwrap()..=u8::MAX {
                assert_eq!(a.class_name(code), None, "{} names code {code}", a.id());
            }
            let names: Vec<_> = (0..u8::try_from(OTHER).unwrap())
                .filter_map(|c| a.class_name(c))
                .collect();
            for (i, n) in names.iter().enumerate() {
                assert!(!names[i + 1..].contains(n), "{} names {n} twice", a.id());
            }
        }
    }

    #[test]
    fn table_matches_registry() {
        let reg: Vec<_> = crate::protections::registry::REGISTRY
            .iter()
            .filter(|sw| sw.activity().is_some())
            .collect();
        assert!(TABLE.len() >= reg.len());
        for (a, sw) in TABLE.iter().zip(reg) {
            assert_eq!(a.id(), sw.id());
            assert!(
                sw.activity().is_some_and(|l| core::ptr::eq(l, *a)),
                "{}",
                sw.id()
            );
        }
        for (i, a) in TABLE.iter().enumerate() {
            assert!(
                TABLE.iter().skip(i + 1).all(|b| b.id() != a.id()),
                "{} twice",
                a.id()
            );
        }
    }

    #[test]
    fn inspector_unavailable_reads_back_under_each_owner() {
        use crate::protections::net::lobby_inspect::InspectorUnavailable;
        for a in [&NET_036, &NET_037, &NET_038, &NET_039] {
            assert_eq!(
                (a.class_name)(InspectorUnavailable.code()),
                Some(InspectorUnavailable.name()),
                "{}",
                a.id()
            );
        }
    }

    fn names(code: u8) -> Option<&'static str> {
        match code {
            1 => Some("bad-count"),
            _ => None,
        }
    }

    fn record(kind: ActKind) -> Activity {
        Activity::new("NET-036", kind, names)
    }

    #[test]
    fn counts_only_while_logging() {
        let a = record(ActKind::Gate);
        let t = fake(false);
        a.passed(&t);
        a.acted(1, &t);
        assert_eq!(a.take().checked, 0);
        t.may_log.set(true);
        a.passed(&t);
        let s = a.take();
        assert_eq!((s.checked, s.passed, s.acted), (1, 1, 0));
    }

    #[test]
    fn acted_counts_reason_and_overflow_slot() {
        let a = record(ActKind::Gate);
        let t = fake(true);
        a.acted(2, &t);
        a.acted(2, &t);
        a.acted(200, &t);
        let s = a.take();
        assert_eq!((s.checked, s.passed, s.acted), (3, 0, 3));
        assert_eq!(s.reasons[2], 2);
        assert_eq!(s.reasons[REASONS_MAX - 1], 1);
    }

    #[test]
    fn take_resets() {
        let a = record(ActKind::Gate);
        let t = fake(true);
        a.passed(&t);
        a.acted(1, &t);
        let _ = a.take();
        assert_eq!(a.take(), Snapshot::default());
    }

    #[test]
    fn no_traffic_no_line() {
        let a = record(ActKind::Gate);
        let mut out = String::new();
        assert!(!render_summary(
            &a,
            &Snapshot::default(),
            5000,
            true,
            &mut out
        ));
        assert!(out.is_empty());
    }

    fn five_three_two() -> Snapshot {
        let mut s = Snapshot {
            checked: 5,
            passed: 3,
            acted: 2,
            ..Snapshot::default()
        };
        s.reasons[1] = 2;
        s
    }

    #[test]
    fn summary_line_exact() {
        let a = record(ActKind::Gate);
        let mut out = String::new();
        assert!(render_summary(&a, &five_three_two(), 5000, false, &mut out));
        assert_eq!(
            out,
            "protect: NET-036 last 5s: checked 5, passed 3, blocked 2 (bad-count x2)"
        );
    }

    #[test]
    fn summary_verb_by_kind_and_other() {
        let mut s = five_three_two();
        s.reasons[REASONS_MAX - 1] = 1;
        s.reasons[7] = 1;
        let mut out = String::new();
        assert!(render_summary(
            &record(ActKind::Sanitize),
            &s,
            5000,
            false,
            &mut out
        ));
        assert_eq!(
            out,
            "protect: NET-036 last 5s: checked 5, passed 3, sanitized 2 (bad-count x2, other x2)"
        );
        let mut out = String::new();
        let s = Snapshot {
            checked: 1,
            passed: 1,
            ..Snapshot::default()
        };
        assert!(render_summary(
            &record(ActKind::Drop),
            &s,
            5000,
            false,
            &mut out
        ));
        assert_eq!(out, "protect: NET-036 last 5s: checked 1, passed 1");
    }

    fn lui_names(code: u8) -> Option<&'static str> {
        match code {
            0 => Some("lui-notify-rate"),
            _ => None,
        }
    }

    #[test]
    fn summary_line_exact_observe_only() {
        let a = Activity::new("STEAM-034", ActKind::Gate, lui_names);
        let t = fake(true);
        a.passed(&t);
        for _ in 0..3 {
            a.would(0, &t);
        }
        let mut out = String::new();
        assert!(render_summary(&a, &a.take(), 5000, false, &mut out));
        assert_eq!(
            out,
            "protect: STEAM-034 last 5s: checked 4, passed 1, would block 3 (lui-notify-rate x3)"
        );
    }

    #[test]
    fn summary_both_acted_and_would() {
        let mut s = five_three_two();
        s.checked = 6;
        s.would = 1;
        s.reasons[1] = 3;
        let mut out = String::new();
        assert!(render_summary(
            &record(ActKind::Sanitize),
            &s,
            5000,
            false,
            &mut out
        ));
        assert_eq!(
            out,
            "protect: NET-036 last 5s: checked 6, passed 3, sanitized 2, would sanitize 1 (bad-count x3)"
        );
    }

    #[test]
    fn renders_when_only_parts_are_counted() {
        let s = Snapshot {
            acted: 1,
            ..Snapshot::default()
        };
        let mut out = String::new();
        assert!(render_summary(
            &record(ActKind::Gate),
            &s,
            5000,
            false,
            &mut out
        ));
        assert_eq!(
            out,
            "protect: NET-036 last 5s: checked 1, passed 0, blocked 1"
        );
    }

    #[test]
    fn worst_case_line_fits() {
        let s = Snapshot {
            checked: u32::MAX,
            passed: u32::MAX,
            acted: u32::MAX,
            would: u32::MAX,
            recorded: u32::MAX,
            blocked: u32::MAX,
            reasons: [u32::MAX; REASONS_MAX],
        };
        for a in TABLE {
            let mut out = String::new();
            assert!(render_summary(a, &s, u64::MAX, true, &mut out));
            let mut line = logging::LineBuf::<{ logging::LINE_MAX }>::with_reserve(2);
            logging::render_line(
                &mut line,
                logging::Timestamp::default(),
                Level::Info,
                u32::MAX,
                contracts::protect::SUMMARY_MODULE,
                format_args!("{out}"),
            );
            assert!(line.as_str().ends_with(&format!("{out}\r\n")), "{out}");
        }
    }

    #[test]
    fn long_reason_list_is_capped() {
        let names = |code: u8| -> Option<&'static str> {
            ["c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8"]
                .get(usize::from(code))
                .copied()
        };
        let a = Activity::new("TST-001", ActKind::Gate, names);
        let mut s = Snapshot {
            checked: 45,
            acted: 45,
            ..Snapshot::default()
        };
        for (i, r) in s.reasons.iter_mut().take(9).enumerate() {
            *r = u32::try_from(i).unwrap() + 1;
        }
        let mut out = String::new();
        assert!(render_summary(&a, &s, 5000, false, &mut out));
        assert_eq!(
            out,
            "protect: TST-001 last 5s: checked 45, passed 0, blocked 45 \
             (c8 x9, c7 x8, c6 x7, c5 x6, c4 x5, +4 more)"
        );
    }

    #[test]
    fn since_toggle_suffix() {
        let a = record(ActKind::Gate);
        let mut out = String::new();
        assert!(render_summary(&a, &five_three_two(), 5000, true, &mut out));
        assert!(out.ends_with("(bad-count x2) (counting since logging was turned on)"));
    }

    #[test]
    fn counters_saturate() {
        let a = record(ActKind::Gate);
        let t = fake(true);
        a.checked.store(u32::MAX, Relaxed);
        a.passed.store(u32::MAX, Relaxed);
        a.acted.store(u32::MAX, Relaxed);
        a.would.store(u32::MAX, Relaxed);
        a.recorded.store(u32::MAX, Relaxed);
        a.reasons[1].store(u32::MAX, Relaxed);
        a.passed(&t);
        a.acted(1, &t);
        a.would(1, &t);
        a.recorded(1, &t);
        let s = a.take();
        assert_eq!(
            [
                s.checked,
                s.passed,
                s.acted,
                s.would,
                s.recorded,
                s.reasons[1]
            ],
            [u32::MAX; 6]
        );
    }

    fn writer_fixture() -> (Writer, Activity, Recording) {
        (Writer::new(|_| false), record(ActKind::Gate), fake(true))
    }

    #[test]
    fn emit_all_respects_the_period() {
        let (w, a, t) = writer_fixture();
        let table = [&a];
        w.emit(&table, &t, 10_000);
        a.passed(&t);
        w.emit(&table, &t, 11_000);
        assert!(t.lines().is_empty(), "inside the first window");
        w.emit(&table, &t, 15_000);
        assert_eq!(t.lines().len(), 1);
        a.acted(1, &t);
        w.emit(&table, &t, 16_000);
        assert_eq!(t.lines().len(), 1, "one second after a write");
        w.emit(&table, &t, 20_000);
        assert_eq!(t.lines().len(), 2);
    }

    #[test]
    fn a_steady_record_waits_for_the_minute_and_keeps_its_counts() {
        let (w, a, t) = writer_fixture();
        let quiet = Activity::new("NET-041", ActKind::Gate, names);
        let table = [&a, &quiet];
        w.emit(&table, &t, 0);
        a.acted(1, &t);
        w.emit(&table, &t, 5_000);
        assert_eq!(
            t.lines(),
            ["protect: NET-036 last 5s: checked 1, passed 0, blocked 1 (bad-count x1)"]
        );
        let mut now = 5_000;
        for _ in 0..22 {
            now += LOG_PERIOD_MS;
            a.acted(1, &t);
            w.emit(&table, &t, now);
            if now == SUMMARY_PERIOD_MS {
                assert_eq!(
                    t.lines()[1],
                    "protect: NET-036 last 55s: checked 11, passed 0, blocked 11 (bad-count x11)"
                );
            }
        }
        assert_eq!(now, 2 * SUMMARY_PERIOD_MS - LOG_PERIOD_MS);
        assert_eq!(t.lines().len(), 2, "{:#?}", t.lines());
        now += LOG_PERIOD_MS;
        a.acted(1, &t);
        w.emit(&table, &t, now);
        assert_eq!(
            t.lines()[2],
            "protect: NET-036 last 60s: checked 12, passed 0, blocked 12 (bad-count x12)"
        );
        assert_eq!(t.lines().len(), 3);
    }

    #[test]
    fn a_new_reason_shows_on_the_next_tick() {
        let (w, a, t) = writer_fixture();
        let table = [&a];
        w.emit(&table, &t, 0);
        a.acted(1, &t);
        w.emit(&table, &t, 5_000);
        a.acted(1, &t);
        w.emit(&table, &t, 10_000);
        assert_eq!(t.lines().len(), 1);
        a.acted(1, &t);
        a.acted(3, &t);
        w.emit(&table, &t, 15_000);
        assert_eq!(
            t.lines()[1],
            "protect: NET-036 last 10s: checked 3, passed 0, blocked 3 (bad-count x2, other x1)"
        );
        a.acted(1, &t);
        w.emit(&table, &t, 20_000);
        assert_eq!(
            t.lines().len(),
            3,
            "a reason that went quiet is a change too"
        );
    }

    #[test]
    fn a_session_that_starts_with_logging_on_has_no_suffix() {
        let (w, a, t) = writer_fixture();
        let table = [&a];
        w.emit(&table, &t, 10_000);
        a.passed(&t);
        w.emit(&table, &t, 15_000);
        let lines = t.lines();
        assert_eq!(lines.len(), 1);
        assert!(!lines[0].contains("counting since"), "{}", lines[0]);
    }

    #[test]
    fn toggle_marks_the_first_summary() {
        let (w, a, t) = writer_fixture();
        let table = [&a];
        t.may_log.set(false);
        w.emit(&table, &t, 10_000);
        t.may_log.set(true);
        w.emit(&table, &t, 12_000);
        a.passed(&t);
        w.emit(&table, &t, 17_000);
        a.passed(&t);
        w.emit(&table, &t, 22_000);
        assert_eq!(t.lines().len(), 1, "the same shape waits for the minute");
        w.emit(&table, &t, 12_000 + SUMMARY_PERIOD_MS);
        let lines = t.lines();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("(counting since logging was turned on)"));
        assert!(!lines[1].contains("counting since"));
        assert!(lines[1].contains("last 55s: checked 1,"), "{}", lines[1]);
    }

    #[test]
    fn counts_from_before_an_off_period_are_not_reported_after_it() {
        let (w, a, t) = writer_fixture();
        let table = [&a];
        w.emit(&table, &t, 10_000);
        for _ in 0..7 {
            a.passed(&t);
        }
        t.may_log.set(false);
        w.emit(&table, &t, 12_000);
        t.may_log.set(true);
        w.emit(&table, &t, 13_000);
        a.passed(&t);
        w.emit(&table, &t, 18_000);
        let lines = t.lines();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("checked 1, passed 1"), "{}", lines[0]);
        assert!(lines[0].contains("counting since"));
    }

    #[test]
    fn off_writes_nothing() {
        let (w, a, t) = writer_fixture();
        let table = [&a];
        w.emit(&table, &t, 10_000);
        t.may_log.set(false);
        w.emit(&table, &t, 30_000);
        w.flush(&table, &t, 31_000);
        assert!(t.lines().is_empty());
    }

    #[test]
    fn flush_ignores_the_period_and_states_its_window() {
        let (w, a, t) = writer_fixture();
        let table = [&a];
        w.emit(&table, &t, 10_000);
        a.passed(&t);
        w.flush(&table, &t, 12_400);
        assert_eq!(t.lines().len(), 1);
        assert!(t.lines()[0].contains("last 2s:"), "{}", t.lines()[0]);
        w.flush(&table, &t, 13_000);
        assert_eq!(t.lines().len(), 1, "nothing counted since");
    }

    #[test]
    fn window_is_rounded_seconds_never_zero() {
        let a = record(ActKind::Gate);
        let s = five_three_two();
        for (ms, want) in [
            (0, "last 1s:"),
            (499, "last 1s:"),
            (1500, "last 2s:"),
            (5000, "last 5s:"),
        ] {
            let mut out = String::new();
            assert!(render_summary(&a, &s, ms, false, &mut out));
            assert!(out.contains(want), "{ms}: {out}");
        }
    }

    #[test]
    fn quiet_records_write_no_line() {
        let (w, a, t) = writer_fixture();
        let table = [&a];
        w.emit(&table, &t, 0);
        w.emit(&table, &t, 5_000);
        assert!(t.lines().is_empty());
    }

    #[test]
    fn each_line_only_while_logging() {
        let a = record(ActKind::Gate);
        let t = fake(false);
        each_line(&a, "handshake", Verdict::Passed, &t);
        assert!(t.lines().is_empty());
        t.may_log.set(true);
        each_line(&a, "handshake", Verdict::Passed, &t);
        assert_eq!(
            t.lines(),
            vec!["protect: NET-036 checked handshake: passed"]
        );
    }

    #[test]
    fn each_line_outcome_words() {
        let t = fake(true);
        for (kind, v, want) in [
            (ActKind::Gate, Verdict::Acted(1), "blocked (bad-count)"),
            (ActKind::Gate, Verdict::Would(1), "would block (bad-count)"),
            (
                ActKind::Sanitize,
                Verdict::Acted(1),
                "sanitized (bad-count)",
            ),
            (ActKind::Gate, Verdict::Acted(3), "blocked"),
        ] {
            each_line(&record(kind), "join", v, &t);
            let line = t.entries.borrow_mut().pop().unwrap().1;
            assert_eq!(line, format!("protect: NET-036 checked join: {want}"));
        }
    }

    #[test]
    fn each_line_is_rate_limited_per_record_and_still_counted() {
        let a = record(ActKind::Gate);
        let t = fake(true);
        t.now.set(10_000);
        a.each("join", Verdict::Passed, &t);
        t.now.set(10_999);
        a.each("join", Verdict::Acted(1), &t);
        assert_eq!(t.lines().len(), 1);
        let other = Activity::new("NET-041", ActKind::Gate, names);
        other.each("join", Verdict::Passed, &t);
        assert_eq!(t.lines().len(), 2, "the limit is per record");
        t.now.set(11_000);
        a.each("join", Verdict::Acted(1), &t);
        assert_eq!(t.lines().len(), 3);
        let s = a.take();
        assert_eq!((s.checked, s.passed, s.acted), (3, 1, 2));
    }

    #[test]
    fn each_lines_share_one_budget_per_window() {
        let t = fake(true);
        t.now.set(50_000);
        let ids: Vec<&'static str> = (0..30)
            .map(|i| &*String::leak(format!("TST-{i:03}")))
            .collect();
        let records: Vec<Activity> = ids
            .iter()
            .map(|id| Activity::new(id, ActKind::Gate, names))
            .collect();
        for a in &records {
            a.each("join", Verdict::Acted(1), &t);
        }
        assert_eq!(t.lines().len(), EACH_WINDOW_LINES as usize);
        for a in &records {
            let s = a.take();
            assert_eq!((s.checked, s.acted, s.reasons[1]), (1, 1, 1), "{}", a.id());
        }
        t.now.set(52_000);
        for a in &records {
            a.each("join", Verdict::Passed, &t);
        }
        assert_eq!(t.lines().len(), EACH_WINDOW_LINES as usize);
        t.now.set(55_000);
        for a in &records {
            a.each("join", Verdict::Passed, &t);
        }
        assert_eq!(t.lines().len(), 2 * EACH_WINDOW_LINES as usize);
        for a in &records {
            let s = a.take();
            assert_eq!((s.checked, s.passed), (2, 2), "{}", a.id());
        }
    }

    #[test]
    fn blocking_code_of_a_sanitize_record_reads_as_blocked() {
        let a = Activity::new("NET-036", ActKind::Sanitize, names).with_blocks(1 << 2);
        let t = fake(true);
        a.each("join", Verdict::Acted(2), &t);
        t.now.set(EACH_LINE_PERIOD_MS);
        a.each("join", Verdict::Acted(1), &t);
        assert_eq!(
            t.lines(),
            vec![
                "protect: NET-036 checked join: blocked",
                "protect: NET-036 checked join: sanitized (bad-count)",
            ]
        );
        a.passed(&t);
        let s = a.take();
        assert_eq!((s.checked, s.acted, s.blocked), (3, 2, 1));
        let mut out = String::new();
        assert!(render_summary(&a, &s, 5000, false, &mut out));
        assert_eq!(
            out,
            "protect: NET-036 last 5s: checked 3, passed 1, sanitized 1, blocked 1 (bad-count x1, other x1)"
        );
    }

    #[test]
    fn count_maps_each_verdict() {
        let a = record(ActKind::Gate);
        let t = fake(true);
        a.count(Verdict::Passed, &t);
        a.count(Verdict::Acted(1), &t);
        a.count(Verdict::Would(1), &t);
        let s = a.take();
        assert_eq!((s.checked, s.passed, s.acted, s.would), (3, 1, 1, 1));
        assert_eq!(s.reasons[1], 2);
    }

    #[test]
    fn recover_kind_verbs() {
        let mut out = String::new();
        let s = Snapshot {
            checked: 1,
            acted: 1,
            ..Snapshot::default()
        };
        assert!(render_summary(
            &record(ActKind::Recover),
            &s,
            5000,
            false,
            &mut out
        ));
        assert_eq!(
            out,
            "protect: NET-036 last 5s: checked 1, passed 0, recovered 1"
        );
    }

    #[test]
    fn a_feature_that_stays_off_is_not_bad_input() {
        for id in ROUTINE {
            assert!(TABLE.iter().any(|a| a.id == id), "{id}");
        }
        let count = |id| {
            let a = Activity::new(id, ActKind::Gate, no_class);
            let t = fake(true);
            a.acted(0, &t);
            assert_eq!(a.take().acted, 1, "its own summary still has it");
        };
        let _one = crate::protections::recording::serial();
        let before = acted_total();
        ROUTINE.into_iter().for_each(count);
        count("TST-902");
        assert!(acted_total() > before);
    }

    #[test]
    fn a_check_that_only_passes_waits_for_the_end_of_a_match() {
        static QUIET: Activity = Activity::new("TST-900", ActKind::Gate, no_class);
        static LOUD: Activity = Activity::new("TST-901", ActKind::Gate, no_class);
        let table: [&Activity; 2] = [&QUIET, &LOUD];
        let w = Writer::new(|id| id == "TST-900");
        let t = fake(true);
        w.emit(&table, &t, 0);
        QUIET.passed(&t);
        LOUD.passed(&t);
        w.emit(&table, &t, SUMMARY_PERIOD_MS);
        let first = t.entries.take();
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(first[0].1.contains("TST-901"));
        QUIET.passed(&t);
        w.release.store(true, Relaxed);
        w.emit(&table, &t, SUMMARY_PERIOD_MS + LOG_PERIOD_MS);
        let end = t.entries.take();
        assert_eq!(end.len(), 1, "{end:?}");
        assert!(
            end[0].1.contains("TST-900 last 65s: checked 2, passed 2"),
            "{end:?}"
        );
        QUIET.passed(&t);
        QUIET.acted(0, &t);
        w.emit(&table, &t, SUMMARY_PERIOD_MS + 2 * LOG_PERIOD_MS);
        assert!(
            t.lines()[0].contains("blocked 1"),
            "a block is never held back"
        );
    }
}
