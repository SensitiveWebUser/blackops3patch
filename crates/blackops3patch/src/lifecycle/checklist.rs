// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering};

use contracts::checklist::{FORMAT_VERSION, VERDICT_LEAD};
use logging::Level;

use crate::protections::Mode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Hook(&'static str),
    Patch(&'static str),
    ArxanBypass,
    ArxanUpkeep,
    AuthWorker,
    Watcher,
    Conf,
}

pub const PATCH_STEAM_SWAPS: &str = "steam-interface-swaps";
pub const PATCH_EXCEPTION_HOOK: &str = "exception-hook";
pub const PATCH_IAT_HOOK: &str = "fast-fail-iat-hook";
pub const PATCH_LOBBY_VMT: &str = "lobby-vmt";

pub const DVAR_PATCH_NAMES: [&str; 3] = [
    "ui_error_callstack_ship",
    "g_allowvote",
    "maxvoicepacketsperframe",
];

pub const RECORDED: [&str; 13] = [
    "sl-com-error-1",
    "sl-com-error-2",
    "readglob-movzx",
    "cmd-tokenize",
    "process-priority-1",
    "process-priority-2",
    "movzx-1",
    "movzx-2",
    DVAR_PATCH_NAMES[0],
    DVAR_PATCH_NAMES[1],
    DVAR_PATCH_NAMES[2],
    PATCH_LOBBY_VMT,
    crate::image_load_policy::PATCH_NAME,
];

pub struct InstallResults {
    applied: [AtomicBool; RECORDED.len()],
    image_policy_skipped: AtomicBool,
}

impl InstallResults {
    pub const fn new() -> Self {
        Self {
            applied: [const { AtomicBool::new(false) }; RECORDED.len()],
            image_policy_skipped: AtomicBool::new(false),
        }
    }

    fn slot(&self, name: &str) -> Option<&AtomicBool> {
        RECORDED
            .iter()
            .position(|&n| n == name)
            .and_then(|i| self.applied.get(i))
    }

    pub fn record(&self, name: &str, ok: bool) {
        if let Some(slot) = self.slot(name) {
            slot.store(ok, Ordering::Release);
        }
    }

    pub fn applied(&self, name: &str) -> bool {
        self.slot(name).is_some_and(|a| a.load(Ordering::Acquire))
    }

    pub fn record_image_policy_skipped(&self) {
        self.image_policy_skipped.store(true, Ordering::Release);
    }

    pub fn image_policy_skipped(&self) -> bool {
        self.image_policy_skipped.load(Ordering::Acquire)
    }
}

impl Default for InstallResults {
    fn default() -> Self {
        Self::new()
    }
}

pub static INSTALL_RESULTS: InstallResults = InstallResults::new();

use Part::{ArxanBypass, ArxanUpkeep, AuthWorker, Conf, Hook, Patch, Watcher};

const EXC_HOOK: Part = Patch(PATCH_EXCEPTION_HOOK);
const STEAM_SWAPS: Part = Patch(PATCH_STEAM_SWAPS);
const IMAGE_POLICY: Part = Patch(crate::image_load_policy::PATCH_NAME);
const NATIVE_LOADS: &[Part] = &[Hook("hkHks_PackageLoadlib"), Hook("hkHks_RequireCLoader")];
const LOBBY_READ: &[Part] = &[Hook("hkLobbyMsgRW_PrepReadMsg")];
const INSTANT: &[Part] = &[Hook("hkdwInstantDispatchMessage")];
const MENU_BOTH: &[Part] = &[
    Hook("hkCMD_MenuResponse_f"),
    Hook("hkCMD_MenuResponseCached_f"),
];

pub static NEEDS: &[(&str, &[Part])] = &[
    ("CFG-001", &[Conf]),
    ("CFG-002", &[Conf]),
    ("CFG-003", &[Conf]),
    ("CFG-004", &[Conf]),
    ("CFG-005", &[Conf]),
    ("CFG-007", &[Watcher]),
    ("CFG-008", &[Conf]),
    ("CFG-011", NATIVE_LOADS),
    ("CFG-015", &[Hook("hkScr_GscObjLink")]),
    ("CFG-016", &[Watcher]),
    ("CFG-017", &[IMAGE_POLICY]),
    ("EXC-001", &[EXC_HOOK]),
    ("EXC-002", &[EXC_HOOK]),
    ("EXC-003", &[EXC_HOOK]),
    ("EXC-004", &[EXC_HOOK]),
    ("EXC-005", &[EXC_HOOK]),
    ("EXC-006", &[EXC_HOOK]),
    ("EXC-007", &[EXC_HOOK]),
    ("EXC-008", &[EXC_HOOK]),
    ("EXC-009", &[EXC_HOOK]),
    ("EXC-010", &[EXC_HOOK]),
    ("EXC-011", &[EXC_HOOK]),
    ("EXC-012", &[EXC_HOOK]),
    ("EXC-013", &[EXC_HOOK]),
    ("EXC-014", &[EXC_HOOK]),
    ("EXC-015", &[EXC_HOOK]),
    ("EXC-016", &[EXC_HOOK]),
    ("EXC-017", &[EXC_HOOK]),
    ("EXC-018", &[EXC_HOOK]),
    ("EXC-019", &[EXC_HOOK]),
    ("EXC-020", &[EXC_HOOK]),
    ("EXC-021", &[EXC_HOOK]),
    ("EXC-022", &[EXC_HOOK]),
    ("EXC-023", &[EXC_HOOK]),
    ("EXC-028", &[Conf]),
    ("EXC-029", &[Conf]),
    ("EXC-031", &[Conf]),
    (
        "EXC-033",
        &[Patch("g_allowvote"), Patch("maxvoicepacketsperframe")],
    ),
    ("EXC-034", &[Conf]),
    (
        "EXC-035",
        &[Patch("sl-com-error-1"), Patch("sl-com-error-2")],
    ),
    ("EXC-036", &[Patch("readglob-movzx")]),
    ("EXC-037", &[Patch("cmd-tokenize")]),
    ("EXC-038", &[Patch("movzx-1"), Patch("movzx-2")]),
    ("EXC-039", &[ArxanBypass]),
    ("EXC-040", &[ArxanBypass, ArxanUpkeep]),
    ("NET-003", &[Hook("hkSys_VerifyPacketChecksum")]),
    ("NET-005", &[Hook("hkLobbyMsgRW_PackageInt")]),
    ("NET-006", &[Hook("hkLobbyMsgRW_PackageUInt")]),
    ("NET-007", &[Hook("hkLobbyMsgRW_PackageUInt")]),
    ("NET-008", &[Hook("hkLobbyMsgRW_PackageUChar")]),
    (
        "NET-009",
        &[
            Hook("hkLobbyMsgRW_PrintMessage"),
            Hook("hkLobbyMsgRW_PrintDebugMessage"),
        ],
    ),
    ("NET-010", &[Hook("hkLobbyTypes_GetMsgTypeName")]),
    ("NET-011", &[STEAM_SWAPS]),
    ("NET-012", &[STEAM_SWAPS]),
    ("NET-013", INSTANT),
    ("NET-015", INSTANT),
    ("NET-016", INSTANT),
    ("NET-017", INSTANT),
    ("NET-018", INSTANT),
    ("NET-019", &[Patch(PATCH_LOBBY_VMT), Watcher]),
    (
        "NET-020",
        &[
            Hook("hkLiveInvites_AcceptInvite"),
            Hook("hkLiveInvites_JoinMessageAction"),
            Hook("hkLiveInvites_SendJoinInfo"),
        ],
    ),
    ("NET-021", &[Hook("hkCL_ConnectionlessCMD")]),
    ("NET-022", &[Hook("hkCL_GetConfigString")]),
    ("NET-023", MENU_BOTH),
    ("NET-024", &[Hook("hkCMD_MenuResponseCached_f")]),
    ("NET-025", MENU_BOTH),
    ("NET-026", &[Hook("hkLivePresence_Serialize")]),
    ("NET-027", &[Hook("hkLiveSteam_InitServer")]),
    (
        "NET-034",
        &[
            Hook("hkLobbyMsgRW_PackageInt"),
            Hook("hkLobbyMsgRW_PackageUInt"),
            Hook("hkLobbyMsgRW_PackageUChar"),
        ],
    ),
    ("NET-035", &[Hook("hkLobbyMsgRW_PackageElement")]),
    ("NET-036", LOBBY_READ),
    ("NET-037", LOBBY_READ),
    ("NET-038", LOBBY_READ),
    ("NET-039", LOBBY_READ),
    ("NET-040", LOBBY_READ),
    ("NET-041", &[Hook("hkLobbyMsg_HostDisconnect")]),
    ("NET-048", &[Hook("hkLobbyMsg_ClientDisconnect")]),
    ("NET-049", &[Hook("hkVoicePacketProcess")]),
    (
        "NET-050",
        &[
            Hook("hkLobbyMsg_ReliableData"),
            Hook("hkLobbyHost_RemoveMember"),
        ],
    ),
    ("NET-051", &[Hook("hkLobbyMsg_PeerInfo")]),
    ("NET-052", &[Hook("hkLobbyMsg_ClientContent")]),
    ("NET-042", LOBBY_READ),
    (
        "NET-043",
        &[
            Hook("hkLobbyMsgRW_PackageInt"),
            Hook("hkLobbyMsgRW_PackageUInt"),
        ],
    ),
    ("NET-044", &[Hook("hkSV_ExecuteClientMessage")]),
    ("NET-045", &[AuthWorker]),
    ("NET-046", &[Hook("hkCL_StoreConfigString")]),
    ("NET-047", &[Hook("hkDvar_SetFromStringByName")]),
    ("NET-053", &[Hook("hkVoicePacketDispatch")]),
    ("NET-054", &[Hook("hkLobbyMsg_AgreementResponse")]),
    ("NET-055", &[Hook("hkLobbyMsg_MigrateTest")]),
    ("NET-056", &[Hook("hkLobbyMsg_MigrateStart")]),
    ("STEAM-001", &[STEAM_SWAPS]),
    ("STEAM-002", &[STEAM_SWAPS]),
    ("STEAM-003", &[STEAM_SWAPS]),
    ("STEAM-004", &[STEAM_SWAPS]),
    ("STEAM-005", &[STEAM_SWAPS]),
    ("STEAM-006", &[EXC_HOOK, Patch(PATCH_IAT_HOOK)]),
    (
        "STEAM-007",
        &[Hook("hkSEH_ReplaceDirectiveInStringWithBinding")],
    ),
    ("STEAM-008", &[Hook("hkUI_DoModelStringReplacement")]),
    (
        "STEAM-009",
        &[
            Hook("hkUI_Model_GetModelFromPath_0"),
            Hook("hkUI_Model_GetModelFromPath"),
            Hook("hkUI_Model_CreateModelFromPath"),
        ],
    ),
    ("STEAM-010", &[Hook("hkUI_Model_AllocateNode")]),
    ("STEAM-011", &[Hook("hkflsomeWeirdCharacterIndex")]),
    ("STEAM-012", &[Hook("hkqmemcpy")]),
    ("STEAM-013", &[Hook("hkMods_SubscribeUGC")]),
    ("STEAM-014", &[Hook("hkExecLuaCMD")]),
    ("STEAM-015", &[Hook("hkUI_BrowserOpen")]),
    ("STEAM-016", &[Hook("hkLive_SystemInfo")]),
    ("STEAM-018", &[Hook("hkCG_LocalizeMessageFormatter")]),
    ("STEAM-019", &[Hook("hkCG_ParseLUINotify")]),
    ("STEAM-034", &[Hook("hkCG_ParseLUINotify")]),
    (
        "STEAM-020",
        &[Hook("hkClientCommand"), Hook("hkCinematic_StartPlayback")],
    ),
    ("STEAM-021", &[Hook("hkDemo_AddXAnim")]),
    ("STEAM-030", &[Hook("hkSys_Error")]),
    ("STEAM-024", &[Hook("hkHavokVisualDebugger_serve")]),
    (
        "STEAM-025",
        &[
            Hook("hkParagonIcon_GetImage"),
            Hook("hkParagonIcon_GetName"),
        ],
    ),
    ("STEAM-027", NATIVE_LOADS),
    (
        "STEAM-031",
        &[
            Hook("hkHks_RequireCLoader"),
            Hook("hkHks_PackageLuaLoader"),
            Hook("hkHks_PackageCLoader"),
            Hook("hkHks_PackageCRootLoader"),
            Hook("hkHks_ExpandPathTemplate"),
        ],
    ),
    ("STEAM-032", &[Hook("hkLiveSteam_GsP2pPump")]),
    ("STEAM-033", &[Hook("hkEngine_OpenURL")]),
    (
        "STEAM-035",
        &[Hook("hkHks_IoFileOpen"), Hook("hkHks_IoLines")],
    ),
    ("STEAM-036", &[Hook("hkHks_IoProcessOpen")]),
    ("STEAM-037", &[Hook("hkLoad_Stream")]),
    (
        "STEAM-038",
        &[
            Hook("hkHks_IoFileOpen"),
            Hook("hkHks_IoLines"),
            Hook("hkHks_ProfileMemoryStats"),
            Hook("hkHks_ProfileGraphHeap"),
        ],
    ),
    ("STEAM-039", &[Hook("hkFastfile_ChunkUnpack")]),
    (
        "STEAM-040",
        &[Hook("hkLoad_ResolveAddress"), Hook("hkLoad_ResolveAlias")],
    ),
    (
        "STEAM-041",
        &[Hook("hkCon_PrintText"), Hook("hkUI_CountTextLines")],
    ),
    ("NET-057", &[STEAM_SWAPS]),
    ("STEAM-042", &[STEAM_SWAPS]),
];

pub struct World<'a> {
    pub hook_live: &'a dyn Fn(&str) -> bool,
    pub hook_status: &'a dyn Fn(&str) -> Option<i32>,
    pub patch_ok: &'a dyn Fn(&str) -> bool,
    pub image_policy_skipped: bool,
    pub arxan_ok: bool,
    pub arxan_pending: bool,
    pub auth: Result<(), &'a crate::report::AuthDown>,
    pub watcher_ok: bool,
    pub mode: &'a dyn Fn(&str) -> Option<Mode>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    pub counted: usize,
    pub not_active: usize,
    pub off: usize,
    pub online_refused: bool,
}

pub fn is_active_row(line: &str) -> bool {
    line.ends_with(" active")
}

pub fn render(world: &World<'_>, out: &mut impl FnMut(Level, fmt::Arguments<'_>)) -> Verdict {
    render_rows(NEEDS, world, out)
}

pub fn patches_missing(patch_ok: &dyn Fn(&str) -> bool) -> Vec<&'static str> {
    let parts = NEEDS.iter().flat_map(|(_, parts)| parts.iter());
    parts
        .filter_map(|p| match *p {
            Part::Patch(n) if n != crate::image_load_policy::PATCH_NAME => Some(n),
            _ => None,
        })
        .filter(|n| RECORDED.contains(n) && !patch_ok(n))
        .collect()
}

fn first_missing(parts: &[Part], world: &World<'_>) -> Option<Missing> {
    parts.iter().find_map(|p| match *p {
        Part::Hook(h) if !(world.hook_live)(h) => Some(Missing::Hook(h, (world.hook_status)(h))),
        Part::Patch(n) if !(world.patch_ok)(n) => Some(Missing::Patch(n)),
        Part::ArxanBypass if !world.arxan_ok => Some(Missing::Patch(ARXAN_BYPASS)),
        Part::AuthWorker => world.auth.err().map(|&d| Missing::Auth(d)),
        Part::ArxanUpkeep if world.arxan_pending && !world.watcher_ok => Some(Missing::Watcher),
        Part::Watcher if !world.watcher_ok => Some(Missing::Watcher),
        _ => None,
    })
}

const ARXAN_BYPASS: &str = "arxan-bypass";

#[derive(Clone, Copy)]
enum Missing {
    Hook(&'static str, Option<i32>),
    Patch(&'static str),
    Auth(crate::report::AuthDown),
    Watcher,
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Missing::Hook(h, Some(s)) => write!(f, "hook {h} not installed (MH_STATUS={s})"),
            Missing::Hook(h, None) => write!(f, "hook {h} not installed"),
            Missing::Patch(n) => write!(f, "patch {n} not applied"),
            Missing::Watcher => f.write_str("config watcher not running"),
            Missing::Auth(d) => write!(
                f,
                "peer authentication not running ({})",
                crate::report::AuthDownReason(d)
            ),
        }
    }
}

fn render_rows(
    rows: &[(&str, &[Part])],
    world: &World<'_>,
    out: &mut impl FnMut(Level, fmt::Arguments<'_>),
) -> Verdict {
    let mut v = Verdict {
        online_refused: world.auth.is_err(),
        ..Verdict::default()
    };
    for &(id, parts) in rows {
        let mode = (world.mode)(id).unwrap_or(Mode::Enforce);
        let m = mode.as_str();
        if mode == Mode::Off {
            v.off = v.off.saturating_add(1);
            out(Level::Info, format_args!("protect: {id} off"));
            continue;
        }
        if world.image_policy_skipped && parts.contains(&IMAGE_POLICY) {
            out(
                Level::Info,
                format_args!("protect: {id} {m} skipped: game or patch folder is not local"),
            );
            continue;
        }
        v.counted = v.counted.saturating_add(1);
        match first_missing(parts, world) {
            None => out(Level::Info, format_args!("protect: {id} {m} active")),
            Some(why) => {
                v.not_active = v.not_active.saturating_add(1);
                out(
                    Level::Warn,
                    format_args!("protect: {id} {m} NOT ACTIVE: {why}"),
                );
            }
        }
    }
    if v.not_active == 0 {
        out(
            Level::Info,
            format_args!(
                "{VERDICT_LEAD}{FORMAT_VERSION}: all {} protections active ({} off by conf)",
                v.counted, v.off
            ),
        );
    } else {
        out(
            Level::Warn,
            format_args!(
                "{VERDICT_LEAD}{FORMAT_VERSION}: {} of {} NOT ACTIVE; online play {}",
                v.not_active,
                v.counted,
                if v.online_refused {
                    "refused"
                } else {
                    "unaffected"
                }
            ),
        );
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::AuthDown;

    struct Lines(Vec<(Level, String)>);

    fn run(rows: &[(&str, &[Part])], w: &World<'_>) -> (Verdict, Vec<String>) {
        let mut lines = Lines(Vec::new());
        let v = render_rows(rows, w, &mut |l, a| lines.0.push((l, a.to_string())));
        (v, lines.0.into_iter().map(|(_, s)| s).collect())
    }

    fn world<'a>(
        live: &'a dyn Fn(&str) -> bool,
        status: &'a dyn Fn(&str) -> Option<i32>,
        patch: &'a dyn Fn(&str) -> bool,
        auth: Result<(), &'a AuthDown>,
        mode: &'a dyn Fn(&str) -> Option<Mode>,
    ) -> World<'a> {
        World {
            hook_live: live,
            hook_status: status,
            patch_ok: patch,
            image_policy_skipped: false,
            arxan_ok: true,
            arxan_pending: true,
            auth,
            watcher_ok: true,
            mode,
        }
    }

    const ROWS: &[(&str, &[Part])] = &[
        ("TST-001", &[Part::Hook("hkA")]),
        ("TST-002", &[Part::Hook("hkA"), Part::Hook("hkB")]),
        ("TST-003", &[Part::Patch("p1")]),
        ("TST-004", &[Part::AuthWorker]),
        ("TST-005", &[Part::Conf]),
        ("TST-006", &[Part::ArxanBypass]),
    ];

    #[test]
    fn all_live_reads_all_active() {
        let (v, lines) = run(
            ROWS,
            &world(&|_| true, &|_| None, &|_| true, Ok(()), &|_| None),
        );
        assert_eq!(
            lines,
            [
                "protect: TST-001 enforce active",
                "protect: TST-002 enforce active",
                "protect: TST-003 enforce active",
                "protect: TST-004 enforce active",
                "protect: TST-005 enforce active",
                "protect: TST-006 enforce active",
                "protect: checklist v1: all 6 protections active (0 off by conf)",
            ]
        );
        assert_eq!(
            v,
            Verdict {
                counted: 6,
                not_active: 0,
                off: 0,
                online_refused: false
            }
        );
    }

    #[test]
    fn missing_hook_reads_not_active_with_status() {
        let (v, lines) = run(
            &ROWS[..1],
            &world(&|_| false, &|_| Some(9), &|_| true, Ok(()), &|_| None),
        );
        assert_eq!(
            lines[0],
            "protect: TST-001 enforce NOT ACTIVE: hook hkA not installed (MH_STATUS=9)"
        );
        assert_eq!(v.not_active, 1);
    }

    #[test]
    fn missing_hook_without_status_names_the_hook() {
        let (_, lines) = run(
            &ROWS[..1],
            &world(&|_| false, &|_| None, &|_| true, Ok(()), &|_| None),
        );
        assert_eq!(
            lines[0],
            "protect: TST-001 enforce NOT ACTIVE: hook hkA not installed"
        );
    }

    #[test]
    fn one_of_two_hooks_missing_is_not_active() {
        let (v, lines) = run(
            &ROWS[1..2],
            &world(&|n| n == "hkA", &|_| Some(3), &|_| true, Ok(()), &|_| None),
        );
        assert_eq!(
            lines[0],
            "protect: TST-002 enforce NOT ACTIVE: hook hkB not installed (MH_STATUS=3)"
        );
        assert_eq!(v.not_active, 1);
    }

    #[test]
    fn mode_off_reads_off_and_is_not_counted() {
        let mode = |id: &str| match id {
            "TST-001" => Some(Mode::Off),
            "TST-002" => Some(Mode::Observe),
            _ => None,
        };
        let (v, lines) = run(
            &ROWS[..2],
            &world(&|n| n != "hkA", &|_| None, &|_| true, Ok(()), &mode),
        );
        assert_eq!(lines[0], "protect: TST-001 off");
        assert!(lines[1].starts_with("protect: TST-002 observe NOT ACTIVE"));
        assert_eq!(
            v,
            Verdict {
                counted: 1,
                not_active: 1,
                off: 1,
                online_refused: false
            }
        );
    }

    #[test]
    fn auth_worker_down_names_the_reason() {
        let down = AuthDown::Worker;
        let (v, lines) = run(
            &ROWS[3..4],
            &world(&|_| true, &|_| None, &|_| true, Err(&down), &|_| None),
        );
        assert_eq!(
            lines[0],
            "protect: TST-004 enforce NOT ACTIVE: peer authentication not running (handshake worker not started)"
        );
        assert!(v.online_refused);
        let down = AuthDown::Hooks(crate::hooks::MissingHooks(0b11));
        let (_, lines) = run(
            &ROWS[3..4],
            &world(&|_| true, &|_| None, &|_| true, Err(&down), &|_| None),
        );
        assert_eq!(
            lines[0],
            format!(
                "protect: TST-004 enforce NOT ACTIVE: peer authentication not running (2 of {} auth hooks not running)",
                crate::hooks::AUTH_SET.len()
            )
        );
    }

    #[test]
    fn failed_patch_reads_not_active() {
        let (v, lines) = run(
            &ROWS[2..3],
            &world(&|_| true, &|_| None, &|_| false, Ok(()), &|_| None),
        );
        assert_eq!(
            lines[0],
            "protect: TST-003 enforce NOT ACTIVE: patch p1 not applied"
        );
        assert_eq!(v.not_active, 1);
        let w = World {
            arxan_ok: false,
            ..world(&|_| true, &|_| None, &|_| true, Ok(()), &|_| None)
        };
        let (_, lines) = run(&ROWS[5..], &w);
        assert_eq!(
            lines[0],
            "protect: TST-006 enforce NOT ACTIVE: patch arxan-bypass not applied"
        );
    }

    #[test]
    fn verdict_line_exact() {
        let off = |id: &str| (id == "TST-005").then_some(Mode::Off);
        let (_, lines) = run(ROWS, &world(&|_| true, &|_| None, &|_| true, Ok(()), &off));
        assert_eq!(
            lines.last().unwrap(),
            "protect: checklist v1: all 5 protections active (1 off by conf)"
        );
        let down = AuthDown::Steam;
        let (_, lines) = run(
            ROWS,
            &world(&|n| n != "hkB", &|_| None, &|_| true, Err(&down), &|_| None),
        );
        assert_eq!(
            lines.last().unwrap(),
            "protect: checklist v1: 2 of 6 NOT ACTIVE; online play refused"
        );
        let (_, lines) = run(
            ROWS,
            &world(&|n| n != "hkB", &|_| None, &|_| true, Ok(()), &|_| None),
        );
        assert_eq!(
            lines.last().unwrap(),
            "protect: checklist v1: 1 of 6 NOT ACTIVE; online play unaffected"
        );
    }

    #[test]
    fn levels_follow_the_outcome() {
        let mut got = Vec::new();
        let w = world(&|n| n != "hkB", &|_| None, &|_| true, Ok(()), &|_| None);
        render_rows(&ROWS[..2], &w, &mut |l, _| got.push(l));
        assert_eq!(got, [Level::Info, Level::Warn, Level::Warn]);
    }

    #[test]
    fn needs_has_one_row_per_id() {
        let mut ids: Vec<&str> = NEEDS.iter().map(|(id, _)| *id).collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n);
        assert!(n > 100, "{n}");
    }

    #[test]
    fn needs_names_only_real_parts() {
        let hooks: Vec<&str> = crate::hooks::table::all()
            .iter()
            .map(crate::hooks::Entry::name)
            .collect();
        for (id, parts) in NEEDS {
            assert!(!parts.is_empty(), "{id}");
            for p in *parts {
                match p {
                    Part::Hook(h) => assert!(hooks.contains(h), "{id}: {h}"),
                    Part::Patch(n) => assert!(
                        RECORDED.contains(n)
                            || [PATCH_STEAM_SWAPS, PATCH_EXCEPTION_HOOK, PATCH_IAT_HOOK]
                                .contains(n),
                        "{id}: {n}"
                    ),
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn every_line_fits_a_log_line() {
        let down = AuthDown::Filters(21);
        let mut longest = 0;
        let w = world(
            &|_| false,
            &|_| Some(i32::MIN),
            &|_| false,
            Err(&down),
            &|_| None,
        );
        render(&w, &mut |_, a| longest = longest.max(a.to_string().len()));
        assert!(longest > 0 && longest <= 512, "{longest}");
    }

    #[test]
    fn watcher_not_running_reads_not_active() {
        let rows: &[(&str, &[Part])] = &[("TST-007", &[Part::Conf, Part::Watcher])];
        let w = World {
            watcher_ok: false,
            ..world(&|_| true, &|_| None, &|_| true, Ok(()), &|_| None)
        };
        let (v, lines) = run(rows, &w);
        assert_eq!(
            lines[0],
            "protect: TST-007 enforce NOT ACTIVE: config watcher not running"
        );
        assert_eq!(v.not_active, 1);
    }

    #[test]
    fn recorded_names_are_the_install_data() {
        let patches: Vec<&str> = game_data::patches::MEMORY_PATCHES
            .iter()
            .map(|p| p.name)
            .collect();
        let dvars: Vec<&str> = crate::lifecycle::writes::DVAR_WRITES
            .iter()
            .map(|w| w.name.to_str().unwrap())
            .collect();
        assert_eq!(DVAR_PATCH_NAMES[..], dvars[..]);
        let mut want = patches;
        want.extend(dvars);
        want.push(PATCH_LOBBY_VMT);
        want.push(crate::image_load_policy::PATCH_NAME);
        assert_eq!(RECORDED[..], want[..]);
    }

    #[test]
    fn install_results_start_unapplied_and_keep_what_is_recorded() {
        let r = InstallResults::new();
        assert!(RECORDED.iter().all(|n| !r.applied(n)));
        r.record("g_allowvote", true);
        assert!(r.applied("g_allowvote"));
        r.record("g_allowvote", false);
        assert!(!r.applied("g_allowvote"));
        r.record("not-a-patch", true);
        assert!(!r.applied("not-a-patch"));
    }
}
