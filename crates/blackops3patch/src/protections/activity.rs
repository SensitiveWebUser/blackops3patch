// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

use logging::Level;

use super::InputClass;
use super::LOG_PERIOD_MS;
use super::SUMMARY_PERIOD_MS;
use super::Telemetry;
use super::claim_period;

static ACTED: AtomicU64 = AtomicU64::new(0);

const ROUTINE: [&str; 3] = ["NET-027", "STEAM-005", "STEAM-024"];

/// How often the patch blocked, fixed or recovered from bad input while the log was on.
pub fn acted_total() -> u64 {
    ACTED.load(Relaxed)
}

pub(super) fn add_to_total() {
    let _ = ACTED.fetch_add(1, Relaxed);
}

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
    pub passed: u32,
    pub acted: u32,
    pub would: u32,
    pub recorded: u32,
    pub blocked: u32,
    pub reasons: [u32; REASONS_MAX],
}

impl Snapshot {
    pub fn is_empty(&self) -> bool {
        self.checked() == 0
    }

    pub fn checked(&self) -> u32 {
        [self.acted, self.would, self.recorded]
            .into_iter()
            .fold(self.passed, u32::saturating_add)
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

/// Stops at the maximum instead of wrapping to 0.
#[inline]
pub fn bump(c: &AtomicU32) {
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

    /// Counts a verdict that another record has already added to the total.
    #[inline]
    pub fn count_again(&self, v: Verdict, t: &impl Telemetry) {
        match v {
            Verdict::Acted(code) => self.flagged(&self.acted, code, self.blocks(code), t),
            Verdict::Passed | Verdict::Would(_) => self.count(v, t),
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
    }

    #[inline]
    pub fn acted(&self, code: u8, t: &impl Telemetry) {
        if t.may_log() && !ROUTINE.contains(&self.id) {
            t.add_to_total();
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
    }

    fn read(&self, get: impl Fn(&AtomicU32) -> u32) -> Snapshot {
        Snapshot {
            passed: get(&self.passed),
            acted: get(&self.acted),
            would: get(&self.would),
            recorded: get(&self.recorded),
            blocked: get(&self.blocked),
            reasons: self.reasons.each_ref().map(get),
        }
    }

    fn peek(&self) -> Snapshot {
        self.read(|c| c.load(Relaxed))
    }

    pub fn take(&self) -> Snapshot {
        self.read(|c| c.swap(0, Relaxed))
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

pub const SINCE_TOGGLE: &str = " (counting since logging was turned on)";

/// A time window in whole seconds, at least 1.
pub fn window_secs(window_ms: u64) -> u64 {
    window_ms.saturating_add(500).saturating_div(1000).max(1)
}

/// Writes `a x3, b x2, +1 more`: the counts that are not 0, in order, naming at most `max`.
pub fn write_counts(
    out: &mut String,
    parts: impl Iterator<Item = (&'static str, u32)>,
    max: usize,
) {
    let mut more = 0usize;
    for (i, (name, n)) in parts.filter(|(_, n)| *n != 0).enumerate() {
        if i >= max {
            more = more.saturating_add(1);
            continue;
        }
        let _ = write!(out, "{}{name} x{n}", if i == 0 { "" } else { ", " });
    }
    if more != 0 {
        let _ = write!(out, ", +{more} more");
    }
}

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
    let secs = window_secs(window_ms);
    let _ = write!(
        out,
        "protect: {} last {secs}s: checked {}, passed {}",
        a.id,
        s.checked(),
        s.passed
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
    if !entries.is_empty() {
        out.push_str(" (");
        write_counts(out, entries.iter().copied(), LISTED_MAX);
        out.push(')');
    }
    if since_toggle {
        out.push_str(SINCE_TOGGLE);
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Turn {
    Unchanged,
    FirstOn,
    BackOn,
}

const SEEN_NONE: u8 = 0;
const SEEN_OFF: u8 = 1;
const SEEN_ON: u8 = 2;

#[derive(Default)]
pub struct LogSeen(AtomicU8);

impl LogSeen {
    pub const fn new() -> LogSeen {
        LogSeen(AtomicU8::new(SEEN_NONE))
    }

    /// `BackOn` only if logging was seen off before; on at the first call is `FirstOn`.
    pub fn turned(&self, on: bool) -> Turn {
        let now = if on { SEEN_ON } else { SEEN_OFF };
        match (on, self.0.swap(now, Relaxed)) {
            (false, _) | (true, SEEN_ON) => Turn::Unchanged,
            (true, SEEN_OFF) => Turn::BackOn,
            (true, _) => Turn::FirstOn,
        }
    }
}

struct Writer {
    next_emit_ms: AtomicU64,
    last_full_ms: AtomicU64,
    seen: LogSeen,
    quiet: fn(&str) -> bool,
    release: AtomicBool,
    last_release_ms: AtomicU64,
}

impl Writer {
    const fn new(quiet: fn(&str) -> bool) -> Writer {
        Writer {
            next_emit_ms: AtomicU64::new(0),
            last_full_ms: AtomicU64::new(0),
            seen: LogSeen::new(),
            quiet,
            release: AtomicBool::new(false),
            last_release_ms: AtomicU64::new(0),
        }
    }

    fn track(&self, table: &[&Activity], t: &impl Telemetry, now_ms: u64) -> bool {
        let on = t.may_log();
        let turn = self.seen.turned(on);
        if turn != Turn::Unchanged {
            let back_on = turn == Turn::BackOn;
            let shown = if back_on { TOGGLED } else { 0 };
            for a in table {
                if back_on {
                    let _ = a.take();
                }
                a.since_ms.store(now_ms, Relaxed);
                a.shown.store(shown, Relaxed);
            }
            self.next_emit_ms
                .store(now_ms.saturating_add(LOG_PERIOD_MS), Relaxed);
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
        if !claim_period(&self.next_emit_ms, now_ms, LOG_PERIOD_MS) {
            return;
        }
        let full = now_ms.saturating_sub(self.last_full_ms.load(Relaxed)) >= SUMMARY_PERIOD_MS;
        if full {
            self.last_full_ms.store(now_ms, Relaxed);
        }
        self.write(table, t, now_ms, full);
    }
}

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
    if !claim_period(&a.next_line_ms, now, EACH_LINE_PERIOD_MS) || !t.line_budget().take(now) {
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

super::class_names! {
    fn debug_server_class => ["debugger-server-disabled"];
    fn game_server_class => ["game-server-disabled"];
}

macro_rules! records {
    ($($name:ident = $id:literal, $kind:ident, $class:expr $(, blocks $codes:expr)?;)*) => {
        $(
            pub static $name: Activity =
                Activity::new($id, ActKind::$kind, $class)$(.with_blocks($codes))?;
        )*

        pub static TABLE: &[&Activity] = &[$(&$name),*];
    };
}

records! {
    NET_034 = "NET-034", Gate, class_name::<super::net::member_count::MemberCountClass>;
    NET_035 = "NET-035", Gate, class_name::<super::net::element_overflow::ElementOverflowClass>;
    NET_036 = "NET-036", Gate, class_name::<super::net::join_party::JoinPartyClass>;
    NET_037 = "NET-037", Gate, class_name::<super::net::lobby_state::LobbyStateClass>;
    NET_038 = "NET-038", Gate, class_name::<super::net::lobby_state::LobbyStateClass>;
    NET_039 = "NET-039", Gate, class_name::<super::net::heartbeat_nominees::HeartbeatNomineesClass>;
    NET_040 = "NET-040", Gate, class_name::<super::net::msg_type_range::MsgTypeRangeClass>;
    NET_041 = "NET-041", Gate,
        class_name::<super::net::host_disconnect_sender::HostDisconnectSenderClass>;
    NET_042 = "NET-042", Gate,
        class_name::<super::net::unvalidated_lobby_types::UnvalidatedLobbyTypesClass>;
    NET_043 = "NET-043", Gate,
        class_name::<super::net::null_session_lobby_type::NullSessionLobbyTypeClass>;
    STEAM_018 = "STEAM-018", Sanitize,
        class_name::<crate::game::server_command_text::ServercmdTextClass>;
    STEAM_019 = "STEAM-019", Gate, class_name::<super::steam::lui_model_spam::LuiModelSpamClass>;
    STEAM_020 = "STEAM-020", Gate,
        class_name::<super::steam::remote_video_url::RemoteVideoUrlClass>;
    STEAM_021 = "STEAM-021", Sanitize,
        class_name::<super::steam::demo_xanim_cap::DemoXanimCapClass>;
    NET_044 = "NET-044", Gate,
        class_name::<super::net::client_reliable_ack::ClientReliableAckClass>;
    STEAM_030 = "STEAM-030", Sanitize,
        class_name::<crate::game::sys_error_format::SysErrorFormatClass>;
    STEAM_024 = "STEAM-024", Gate, debug_server_class;
    STEAM_025 = "STEAM-025", Gate,
        class_name::<super::steam::paragon_icon_index::ParagonIconIndexClass>;
    STEAM_027 = "STEAM-027", Gate, class_name::<super::steam::native_load::NativeLoadClass>;
    STEAM_031 = "STEAM-031", Gate, class_name::<super::steam::require_path::RequirePathClass>;
    STEAM_032 = "STEAM-032", Gate, class_name::<super::steam::gs_p2p_oversize::GsP2pClass>;
    NET_045 = "NET-045", Drop, class_name::<netauth_engine::class::PeerAuthClass>;
    NET_046 = "NET-046", Gate, class_name::<super::net::configstring_index::ConfigStringIndexClass>;
    NET_047 = "NET-047", Gate, class_name::<super::net::server_dvar::ServerDvarClass>;
    STEAM_033 = "STEAM-033", Gate, class_name::<crate::lua::open_url::OpenUrlClass>;
    STEAM_034 = "STEAM-034", Gate, class_name::<super::steam::lui_notify_rate::LuiNotifyRateClass>;
    NET_048 = "NET-048", Gate, class_name::<super::net::client_disconnect::ClientDisconnectClass>;
    NET_049 = "NET-049", Gate, class_name::<super::net::voice_subpacket::VoiceSubpacketClass>;
    NET_050 = "NET-050", Gate, class_name::<super::net::reliable_data::ReliableDataClass>;
    NET_051 = "NET-051", Gate, class_name::<super::net::peer_info::PeerInfoClass>;
    NET_052 = "NET-052", Gate, class_name::<super::net::content_relay::ContentRelayClass>;
    NET_053 = "NET-053", Gate,
        class_name::<super::net::voice_subpacket_walk::VoiceSubpacketWalkClass>;
    NET_054 = "NET-054", Gate, class_name::<super::net::agreement_response::AgreementResponseClass>;
    NET_055 = "NET-055", Gate, class_name::<super::net::migrate_test::MigrateTestClass>;
    NET_056 = "NET-056", Gate, class_name::<super::net::migrate_start::MigrateStartClass>;
    STEAM_035 = "STEAM-035", Record, class_name::<super::steam::io_open::IoOpenClass>;
    STEAM_036 = "STEAM-036", Gate, class_name::<super::steam::io_popen::IoPopenClass>;
    STEAM_037 = "STEAM-037", Record, class_name::<super::steam::asset_stream::AssetStreamClass>;
    STEAM_038 = "STEAM-038", Gate, class_name::<super::steam::own_files::OwnFilesClass>;
    STEAM_039 = "STEAM-039", Sanitize, class_name::<super::steam::chunk_length::ChunkLengthClass>;
    STEAM_040 = "STEAM-040", Record, class_name::<super::steam::asset_pointer::AssetPointerClass>;
    STEAM_041 = "STEAM-041", Sanitize, class_name::<crate::game::misc_hooks::WrappedTextClass>;
    NET_057 = "NET-057", Gate, class_name::<super::net::connection_gate::ConnectionClass>;
    STEAM_042 = "STEAM-042", Gate, class_name::<super::steam::ticket_record::TicketRecordClass>;
    CFG_011 = "CFG-011", Gate, class_name::<crate::lua::mod_name::ModNameClass>;
    CFG_015 = "CFG-015", Gate, crate::game::campaign_fixes::gsc_class;
    EXC_001 = "EXC-001", Recover, no_class;
    EXC_002 = "EXC-002", Recover, no_class;
    EXC_003 = "EXC-003", Recover, no_class;
    EXC_004 = "EXC-004", Recover, no_class;
    EXC_005 = "EXC-005", Recover, no_class;
    EXC_006 = "EXC-006", Recover, no_class;
    EXC_007 = "EXC-007", Recover, no_class;
    EXC_008 = "EXC-008", Recover, no_class;
    EXC_009 = "EXC-009", Recover, no_class;
    EXC_010 = "EXC-010", Recover, no_class;
    EXC_011 = "EXC-011", Recover, no_class;
    EXC_012 = "EXC-012", Recover, no_class;
    EXC_013 = "EXC-013", Recover, no_class;
    EXC_014 = "EXC-014", Recover, no_class;
    EXC_015 = "EXC-015", Recover, no_class;
    EXC_016 = "EXC-016", Recover, no_class;
    EXC_017 = "EXC-017", Recover, no_class;
    EXC_018 = "EXC-018", Recover, no_class;
    EXC_020 = "EXC-020", Recover, no_class;
    NET_003 = "NET-003", Drop, crate::net::checksum::checksum_class;
    NET_005 = "NET-005", Gate, crate::net::package::package_class;
    NET_006 = "NET-006", Gate, crate::net::package::package_class;
    NET_007 = "NET-007", Gate, crate::net::package::package_class;
    NET_008 = "NET-008", Sanitize, crate::net::package::package_class;
    NET_009 = "NET-009", Gate, no_class;
    NET_010 = "NET-010", Sanitize, no_class;
    NET_011 = "NET-011", Drop, crate::net::p2p::p2p_class;
    NET_012 = "NET-012", Drop, crate::net::p2p::p2p_class;
    NET_013 = "NET-013", Drop, no_class;
    NET_015 = "NET-015", Drop, crate::net::instant::im_class;
    NET_016 = "NET-016", Drop, no_class;
    NET_017 = "NET-017", Drop, no_class;
    NET_018 = "NET-018", Drop, crate::net::info_response::info_response_class;
    NET_019 = "NET-019", Gate, no_class;
    NET_020 = "NET-020", Gate, no_class;
    NET_021 = "NET-021", Gate, crate::net::connectionless::connectionless_class;
    NET_022 = "NET-022", Sanitize, no_class;
    NET_023 = "NET-023", Sanitize,
        crate::net::menu::menu_args_class, blocks crate::net::menu::MENU_ARGS_BLOCKS;
    NET_024 = "NET-024", Sanitize, crate::net::menu::menu_event_class;
    NET_025 = "NET-025", Gate, crate::net::menu::menu_ban_class;
    NET_026 = "NET-026", Sanitize, no_class;
    NET_027 = "NET-027", Gate, game_server_class;
    STEAM_002 = "STEAM-002", Drop, crate::net::p2p::p2p_class;
    STEAM_004 = "STEAM-004", Gate, crate::steam::chat::chat_class;
    STEAM_005 = "STEAM-005", Sanitize, crate::steam::replace::lobby_type_class;
    STEAM_007 = "STEAM-007", Sanitize, crate::game::misc_hooks::directive_class;
    STEAM_008 = "STEAM-008", Sanitize, crate::game::misc_hooks::model_string_class;
    STEAM_009 = "STEAM-009", Gate, crate::game::misc_hooks::model_path_class;
    STEAM_010 = "STEAM-010", Gate, crate::game::misc_hooks::allocate_node_class;
    STEAM_011 = "STEAM-011", Gate, no_class;
    STEAM_012 = "STEAM-012", Gate, no_class;
    STEAM_013 = "STEAM-013", Gate, no_class;
    STEAM_014 = "STEAM-014", Gate, no_class;
    STEAM_015 = "STEAM-015", Gate, no_class;
    STEAM_016 = "STEAM-016", Sanitize, crate::game::misc_hooks::system_info_class;
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::protections::recording::{Recording, summary_of};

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
    fn only_logging_seen_off_before_counts_as_back_on() {
        let started_on = LogSeen::new();
        assert_eq!(started_on.turned(true), Turn::FirstOn);
        assert_eq!(started_on.turned(true), Turn::Unchanged);
        assert_eq!(started_on.turned(false), Turn::Unchanged);
        assert_eq!(started_on.turned(true), Turn::BackOn);
        let started_off = LogSeen::new();
        assert_eq!(started_off.turned(false), Turn::Unchanged);
        assert_eq!(started_off.turned(true), Turn::BackOn);
    }

    #[test]
    fn class_codes_and_names_are_pinned() {
        macro_rules! pinned {
            ($($t:ty { $($v:ident = $code:literal $name:literal),+ $(,)? })+) => { $(
                let want: &[(u8, &str)] = &[$(($code, $name)),+];
                let table: Vec<_> = <$t>::VARIANTS.iter().map(|c| (c.code(), c.name())).collect();
                assert_eq!(table, want, "{}", stringify!($t));
                codes_fit::<$t>();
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
                FragmentCommand = 13 "fragment-command",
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
        let t = Recording::quiet();
        a.passed(&t);
        a.acted(1, &t);
        assert_eq!(a.take().checked(), 0);
        t.may_log.set(true);
        a.passed(&t);
        let s = a.take();
        assert_eq!((s.checked(), s.passed, s.acted), (1, 1, 0));
    }

    #[test]
    fn acted_counts_reason_and_overflow_slot() {
        let a = record(ActKind::Gate);
        let t = Recording::new();
        a.acted(2, &t);
        a.acted(2, &t);
        a.acted(200, &t);
        let s = a.take();
        assert_eq!((s.checked(), s.passed, s.acted), (3, 0, 3));
        assert_eq!(s.reasons[2], 2);
        assert_eq!(s.reasons[REASONS_MAX - 1], 1);
    }

    #[test]
    fn take_resets() {
        let a = record(ActKind::Gate);
        let t = Recording::new();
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
        assert_eq!(
            summary_of(&a, &five_three_two()),
            "protect: NET-036 last 5s: checked 5, passed 3, blocked 2 (bad-count x2)"
        );
    }

    #[test]
    fn summary_verb_by_kind_and_other() {
        let mut s = five_three_two();
        s.reasons[REASONS_MAX - 1] = 1;
        s.reasons[7] = 1;
        assert_eq!(
            summary_of(&record(ActKind::Sanitize), &s),
            "protect: NET-036 last 5s: checked 5, passed 3, sanitized 2 (bad-count x2, other x2)"
        );
        let s = Snapshot {
            passed: 1,
            ..Snapshot::default()
        };
        assert_eq!(
            summary_of(&record(ActKind::Drop), &s),
            "protect: NET-036 last 5s: checked 1, passed 1"
        );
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
        let t = Recording::new();
        a.passed(&t);
        for _ in 0..3 {
            a.would(0, &t);
        }
        assert_eq!(
            summary_of(&a, &a.take()),
            "protect: STEAM-034 last 5s: checked 4, passed 1, would block 3 (lui-notify-rate x3)"
        );
    }

    #[test]
    fn summary_both_acted_and_would() {
        let mut s = five_three_two();
        s.would = 1;
        s.reasons[1] = 3;
        assert_eq!(
            summary_of(&record(ActKind::Sanitize), &s),
            "protect: NET-036 last 5s: checked 6, passed 3, sanitized 2, would sanitize 1 (bad-count x3)"
        );
    }

    #[test]
    fn worst_case_line_fits() {
        let s = Snapshot {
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
                "protections",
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
            acted: 45,
            ..Snapshot::default()
        };
        for (i, r) in s.reasons.iter_mut().take(9).enumerate() {
            *r = u32::try_from(i).unwrap() + 1;
        }
        assert_eq!(
            summary_of(&a, &s),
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
        let t = Recording::new();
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
                s.checked(),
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
        (
            Writer::new(|_| false),
            record(ActKind::Gate),
            Recording::new(),
        )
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
    fn a_check_that_only_passes_is_written_every_ten_minutes() {
        let (w, a, t) = (
            Writer::new(|_| true),
            record(ActKind::Gate),
            Recording::new(),
        );
        let table = [&a];
        w.emit(&table, &t, 0);
        a.passed(&t);
        w.emit(&table, &t, QUIET_PERIOD_MS - LOG_PERIOD_MS);
        assert!(t.lines().is_empty());
        w.emit(&table, &t, QUIET_PERIOD_MS);
        a.passed(&t);
        w.emit(&table, &t, QUIET_PERIOD_MS + LOG_PERIOD_MS);
        assert_eq!(
            t.lines(),
            ["protect: NET-036 last 600s: checked 1, passed 1"]
        );
    }

    #[test]
    fn off_writes_nothing() {
        let (w, a, t) = writer_fixture();
        let table = [&a];
        w.emit(&table, &t, 10_000);
        a.passed(&t);
        t.may_log.set(false);
        w.emit(&table, &t, 30_000);
        assert!(t.lines().is_empty());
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
        let t = Recording::quiet();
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
        let t = Recording::new();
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
        let t = Recording::new();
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
        assert_eq!((s.checked(), s.passed, s.acted), (3, 1, 2));
    }

    #[test]
    fn each_lines_share_one_budget_per_window() {
        let t = Recording::new();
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
            assert_eq!(
                (s.checked(), s.acted, s.reasons[1]),
                (1, 1, 1),
                "{}",
                a.id()
            );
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
            assert_eq!((s.checked(), s.passed), (2, 2), "{}", a.id());
        }
    }

    #[test]
    fn blocking_code_of_a_sanitize_record_reads_as_blocked() {
        let a = Activity::new("NET-036", ActKind::Sanitize, names).with_blocks(1 << 2);
        let t = Recording::new();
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
        assert_eq!((s.checked(), s.acted, s.blocked), (3, 2, 1));
        assert_eq!(
            summary_of(&a, &s),
            "protect: NET-036 last 5s: checked 3, passed 1, sanitized 1, blocked 1 (bad-count x1, other x1)"
        );
    }

    #[test]
    fn count_maps_each_verdict() {
        let a = record(ActKind::Gate);
        let t = Recording::new();
        a.count(Verdict::Passed, &t);
        a.count(Verdict::Acted(1), &t);
        a.count(Verdict::Would(1), &t);
        let s = a.take();
        assert_eq!((s.checked(), s.passed, s.acted, s.would), (3, 1, 1, 1));
        assert_eq!(s.reasons[1], 2);
    }

    #[test]
    fn a_verdict_counted_again_stays_out_of_the_total() {
        let (first, again) = (record(ActKind::Gate), record(ActKind::Gate));
        let t = Recording::new();
        for v in [Verdict::Passed, Verdict::Acted(1), Verdict::Would(1)] {
            first.count(v, &t);
            again.count_again(v, &t);
        }
        assert_eq!(first.take(), again.take());
        assert_eq!(t.total(), 1);
    }

    #[test]
    fn recover_kind_verbs() {
        let s = Snapshot {
            acted: 1,
            ..Snapshot::default()
        };
        assert_eq!(
            summary_of(&record(ActKind::Recover), &s),
            "protect: NET-036 last 5s: checked 1, passed 0, recovered 1"
        );
    }

    #[test]
    fn a_feature_that_stays_off_is_not_bad_input() {
        for id in ROUTINE {
            assert!(TABLE.iter().any(|a| a.id == id), "{id}");
        }
        let count = |id, t: &Recording| {
            let a = Activity::new(id, ActKind::Gate, no_class);
            a.acted(0, t);
            assert_eq!(a.take().acted, 1, "its own summary still has it");
        };
        let t = Recording::new();
        for id in ROUTINE {
            count(id, &t);
        }
        assert_eq!(t.total(), 0);
        count("TST-902", &t);
        assert_eq!(t.total(), 1);
    }

    #[test]
    fn a_check_that_only_passes_waits_for_the_end_of_a_match() {
        static QUIET: Activity = Activity::new("TST-900", ActKind::Gate, no_class);
        static LOUD: Activity = Activity::new("TST-901", ActKind::Gate, no_class);
        let table: [&Activity; 2] = [&QUIET, &LOUD];
        let w = Writer::new(|id| id == "TST-900");
        let t = Recording::new();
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
