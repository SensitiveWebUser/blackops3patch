// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::CStr;

use crate::hooks::Hook;
use crate::protections::activity::{self, Verdict};
use crate::protections::sites::MenuResponseInput;
use crate::protections::{Decision, Telemetry};

pub use game_data::caps::MENU_BUF as BUF;
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
const BUF_I32: i32 = BUF as i32;
const _: () = assert!(BUF_I32 >= 0 && BUF_I32 as usize == BUF);
pub use game_data::caps::EVENT_STRING_COUNT as EVENT_LIMIT;
pub use game_data::caps::MAX_MENU_INDEX;
use game_data::netproto::menu_response::{self, ARGC, MENU_INDEX_ARG, RESPONSE_ARG, SERVER_ID_ARG};
use game_data::netproto::session_mode;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Variant {
    Plain,
    Cached,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuAction {
    Ignored,
    Script,
    TempBan(i32),
}

pub trait MenuGame {
    fn argc(&self) -> i32;
    fn server_id(&self) -> i32;
    fn argv(&self, i: i32, out: &mut [u8; BUF]);
    fn script_menu_name(&self, idx: i32) -> Option<&CStr>;
    fn event_string(&self, idx: i32) -> Option<&CStr>;
    fn session_mode(&self) -> Option<&CStr>;
    fn stricmp_eq(&self, a: &CStr, b: &CStr) -> bool;
    fn is_host(&self) -> bool;
    fn run_script(&mut self, response: &CStr, menu: &CStr);
    fn add_command(&mut self, command: &CStr);
}

pub fn msvc_atoi(s: &[u8]) -> i32 {
    let s = super::until_nul(s);
    let mut it = s
        .iter()
        .copied()
        .skip_while(|b| matches!(b, b' ' | 0x09..=0x0D))
        .peekable();
    let negative = match it.peek() {
        Some(b'-') => {
            it.next();
            true
        }
        Some(b'+') => {
            it.next();
            false
        }
        _ => false,
    };
    let mut acc: i32 = 0;
    let mut overflow = false;
    for b in it.take_while(u8::is_ascii_digit) {
        let d = i32::from(b.wrapping_sub(b'0'));
        match acc.checked_mul(10).and_then(|v| v.checked_sub(d)) {
            Some(v) if !overflow => acc = v,
            _ => overflow = true,
        }
    }
    match (negative, overflow) {
        (true, true) => i32::MIN,
        (false, true) => i32::MAX,
        (true, false) => acc,
        (false, false) => acc.checked_neg().unwrap_or(i32::MAX),
    }
}

pub fn temp_ban_command(client: i32) -> [u8; 32] {
    use std::io::Write as _;
    let mut out = [0u8; 32];
    let _ = writeln!(&mut out[..31], "tempBanClient {client}");
    out
}

const MENU_ARGC: u8 = 0;
const MENU_SERVER_ID: u8 = 1;
const MENU_INDEX: u8 = 2;
const MENU_ARGS_CLASSES: [&str; 3] = [
    "menu-response-argument-count",
    "menu-response-server-id",
    "menu-response-menu-index",
];

pub const MENU_ARGS_BLOCKS: u16 = 1 << MENU_SERVER_ID;

pub fn menu_args_class(code: u8) -> Option<&'static str> {
    activity::named(&MENU_ARGS_CLASSES, code)
}

const MENU_EVENT_CLASSES: [&str; 1] = ["menu-response-event-index"];

pub fn menu_event_class(code: u8) -> Option<&'static str> {
    activity::named(&MENU_EVENT_CLASSES, code)
}

const MENU_BAN_CLASSES: [&str; 1] = ["menu-response-host-command"];

pub fn menu_ban_class(code: u8) -> Option<&'static str> {
    activity::named(&MENU_BAN_CLASSES, code)
}

#[derive(Clone, Copy, Default)]
struct MenuSeen {
    args: Option<Verdict>,
    event: Option<Verdict>,
    ban: Option<Verdict>,
}

// NET-023: Bad menu-response arguments or IDs.
// NET-024: Menu event index outside its table.
// NET-025: A player who is not the host ending the game or killing the server.
/// `client_num` is `*(i32*)ent`. `gate` is asked before any argument is read; a Block is `Ignored`.
pub fn menu_response_decision(
    v: Variant,
    client_num: i32,
    g: &mut impl MenuGame,
    gate: impl FnOnce(&MenuResponseInput) -> Decision,
    t: &impl Telemetry,
) -> MenuAction {
    let mut seen = MenuSeen::default();
    let action = decide(v, client_num, g, gate, &mut seen);
    let what = match v {
        Variant::Plain => "menu response",
        Variant::Cached => "cached menu response",
    };
    for (a, v) in [
        (&activity::NET_023, seen.args),
        (&activity::NET_024, seen.event),
        (&activity::NET_025, seen.ban),
    ] {
        if let Some(v) = v {
            a.each(what, v, t);
        }
    }
    action
}

fn decide(
    v: Variant,
    client_num: i32,
    g: &mut impl MenuGame,
    gate: impl FnOnce(&MenuResponseInput) -> Decision,
    seen: &mut MenuSeen,
) -> MenuAction {
    if gate(&MenuResponseInput {
        variant: v,
        client_num,
    }) == Decision::Block
    {
        return MenuAction::Ignored;
    }
    let mut mres = [0u8; BUF];
    let mut menu_name = [0u8; BUF];

    if g.argc() != ARGC {
        seen.args = Some(Verdict::Acted(MENU_ARGC));
        copy_cstr(&mut mres, Some(menu_response::BAD));
    } else {
        g.argv(SERVER_ID_ARG, &mut menu_name);
        terminate(&mut menu_name);
        if msvc_atoi(&menu_name) != g.server_id() {
            seen.args = Some(Verdict::Acted(MENU_SERVER_ID));
            return MenuAction::Ignored;
        }
        g.argv(MENU_INDEX_ARG, &mut menu_name);
        terminate(&mut menu_name);
        let menu_index = msvc_atoi(&menu_name);
        if menu_index.cast_unsigned() > MAX_MENU_INDEX {
            seen.args = Some(Verdict::Acted(MENU_INDEX));
            menu_name = [0; BUF];
        } else {
            seen.args = Some(Verdict::Passed);
            let name = g.script_menu_name(menu_index);
            copy_cstr(&mut menu_name, name);
        }
        g.argv(RESPONSE_ARG, &mut mres);
        terminate(&mut mres);
        if v == Variant::Cached {
            let event = msvc_atoi(&mres).cast_unsigned();
            if event >= EVENT_LIMIT {
                seen.event = Some(Verdict::Acted(0));
                copy_cstr(&mut mres, Some(menu_response::BAD));
            } else {
                seen.event = Some(Verdict::Passed);
                let name = g.event_string(event.cast_signed());
                copy_cstr(&mut mres, name);
            }
        }
    }

    let response = as_cstr(&mres);
    let menu = as_cstr(&menu_name);
    let is = |lit: &CStr| g.stricmp_eq(response, lit);

    if is(menu_response::BAD_SPAWN) {
        return MenuAction::Ignored;
    }
    let campaign = g
        .session_mode()
        .is_some_and(|m| g.stricmp_eq(m, session_mode::CAMPAIGN));
    let kill = is(menu_response::KILL_SERVER);
    let end_game = is(menu_response::END_GAME);
    let end_round = is(menu_response::END_ROUND);

    if client_num != 0 {
        let restart_zm = is(menu_response::RESTART_LEVEL_ZM);
        if kill || restart_zm || (!campaign && (end_game || end_round)) {
            seen.ban = Some(Verdict::Acted(0));
            return temp_ban(g, client_num);
        }
    }
    let campaign_transition = campaign && (end_game || end_round);
    if (!kill && !end_game && !end_round) || campaign_transition || g.is_host() {
        seen.ban = Some(Verdict::Passed);
        g.run_script(response, menu);
        MenuAction::Script
    } else {
        seen.ban = Some(Verdict::Acted(0));
        temp_ban(g, client_num)
    }
}

fn temp_ban(g: &mut impl MenuGame, client: i32) -> MenuAction {
    let cmd = temp_ban_command(client);
    g.add_command(as_cstr(&cmd));
    MenuAction::TempBan(client)
}

fn copy_cstr(dst: &mut [u8; BUF], src: Option<&CStr>) {
    *dst = [0; BUF];
    let src = src.map_or(&[][..], CStr::to_bytes);
    let n = src.len().min(BUF.wrapping_sub(1));
    if let (Some(d), Some(s)) = (dst.get_mut(..n), src.get(..n)) {
        d.copy_from_slice(s);
    }
}

fn terminate(buf: &mut [u8; BUF]) {
    if let Some(last) = buf.last_mut() {
        *last = 0;
    }
}

fn as_cstr(buf: &[u8]) -> &CStr {
    CStr::from_bytes_until_nul(buf).unwrap_or(c"")
}

pub type MenuResponseFn = unsafe extern "system" fn(*mut u8);

pub static CMD_MENU_RESPONSE: Hook<MenuResponseFn> =
    Hook::new("hkCMD_MenuResponse_f", game_data::addr::CMD_MENU_RESPONSE_F).protective();
pub static CMD_MENU_RESPONSE_CACHED: Hook<MenuResponseFn> = Hook::new(
    "hkCMD_MenuResponseCached_f",
    game_data::addr::CMD_MENU_RESPONSE_CACHED_F,
)
.protective();

#[cfg(windows)]
pub use sys::{hk_cmd_menu_response, hk_cmd_menu_response_cached};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_fn;
    use crate::net::live;
    use core::ffi::{c_char, c_void};
    use game_data::addr;

    type ArgvBufferFn = unsafe extern "system" fn(i32, *mut c_char, i32);
    type NameForIndexFn = unsafe extern "system" fn(i32, i32) -> *const c_char;
    type IsHostFn = unsafe extern "system" fn(i32) -> u8;
    type ScrAddStringFn = unsafe extern "system" fn(i32, *const c_char);
    type ScrExecEntThreadFn = unsafe extern "system" fn(*mut c_void, *mut c_void, i32) -> i32;
    type ScrFreeThreadFn = unsafe extern "system" fn(i32, i32);
    type CbufAddTextFn = unsafe extern "system" fn(i32, *const c_char, i32) -> u8;

    struct Live {
        ent: *mut u8,
    }

    fn name(rva: game_data::Rva, idx: i32) -> Option<&'static CStr> {
        // SAFETY: BG_Cache_Get*NameForIndex is `const char*(int, int)`.
        let f = unsafe { game_fn::<NameForIndexFn>(rva) }?;
        // SAFETY: game call with an index the caller bounds-checked.
        let p = unsafe { f(0, idx) };
        // SAFETY: a static NUL-terminated string in the game's cache, or null.
        (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) })
    }

    impl MenuGame for Live {
        fn argc(&self) -> i32 {
            let Some(game) = crate::state::GAME.get() else {
                return 0;
            };
            let nesting = crate::net::live::read_game_i32(addr::SV_CMD_NESTING);
            let base = game.addr(addr::SV_CMD_ARGC);
            let at = base.wrapping_add(4usize.wrapping_mul(nesting as isize as usize));
            // SAFETY: the game's own argc array indexed by its own nesting level.
            unsafe { (at as *const i32).read_unaligned() }
        }
        fn server_id(&self) -> i32 {
            crate::net::live::read_game_i32(addr::SV_SERVER_ID)
        }
        fn argv(&self, i: i32, out: &mut [u8; BUF]) {
            // SAFETY: SV_CMD_ARGV_BUFFER is `void(int, char*, int)`.
            if let Some(f) = unsafe { game_fn::<ArgvBufferFn>(addr::SV_CMD_ARGV_BUFFER) } {
                // SAFETY: `out` holds BUF bytes.
                unsafe { f(i, out.as_mut_ptr().cast(), BUF_I32) };
            }
        }
        fn script_menu_name(&self, idx: i32) -> Option<&CStr> {
            name(addr::BG_CACHE_GET_SCRIPT_MENU_NAME_FOR_INDEX, idx)
        }
        fn event_string(&self, idx: i32) -> Option<&CStr> {
            name(addr::BG_CACHE_GET_EVENT_STRING_NAME_FOR_INDEX, idx)
        }
        fn session_mode(&self) -> Option<&CStr> {
            live::session_mode()
        }
        fn stricmp_eq(&self, a: &CStr, b: &CStr) -> bool {
            live::stricmp_eq(a, b)
        }
        fn is_host(&self) -> bool {
            // SAFETY: LOBBY_HOST_IS_HOST is `bool(int)`.
            match unsafe { game_fn::<IsHostFn>(addr::LOBBY_HOST_IS_HOST) } {
                // SAFETY: game call.
                Some(f) => unsafe { f(1) != 0 },
                None => false,
            }
        }
        fn run_script(&mut self, response: &CStr, menu: &CStr) {
            // SAFETY: each RVA names the declared signature.
            let (Some(add), Some(exec), Some(free)) = (unsafe {
                (
                    game_fn::<ScrAddStringFn>(addr::SCR_ADD_STRING),
                    game_fn::<ScrExecEntThreadFn>(addr::SCR_EXEC_ENT_THREAD),
                    game_fn::<ScrFreeThreadFn>(addr::SCR_FREE_THREAD),
                )
            }) else {
                return;
            };
            let Some(game) = crate::state::GAME.get() else {
                return;
            };
            // SAFETY: the menu-response script function pointer global.
            let script = unsafe {
                (game.addr(addr::MENU_RESPONSE_SCRIPT_FN) as *const *mut c_void).read_unaligned()
            };
            // SAFETY: the game's script VM calls, in the game's order, on the entity it handed us.
            unsafe {
                add(0, response.as_ptr());
                add(0, menu.as_ptr());
                let t = exec(self.ent.cast(), script, 2);
                free(0, t);
            }
        }
        fn add_command(&mut self, command: &CStr) {
            // SAFETY: CBUF_ADD_TEXT is `bool(int, const char*, int)`.
            if let Some(f) = unsafe { game_fn::<CbufAddTextFn>(addr::CBUF_ADD_TEXT) } {
                // SAFETY: the game copies the NUL-terminated command.
                unsafe { f(0, command.as_ptr(), 0) };
            }
        }
    }

    fn run(v: Variant, ent: *mut u8) {
        if ent.is_null() {
            return;
        }
        // SAFETY: the gentity the game dispatches the command for; its first i32 is the client.
        let cn = unsafe { ent.cast::<i32>().read_unaligned() };
        let _ = menu_response_decision(
            v,
            cn,
            &mut Live { ent },
            |i| crate::protections::sites::menu_response(i, &crate::protections::LiveTelemetry),
            &crate::protections::LiveTelemetry,
        );
    }

    pub unsafe extern "system" fn hk_cmd_menu_response(ent: *mut u8) {
        run(Variant::Plain, ent);
    }

    pub unsafe extern "system" fn hk_cmd_menu_response_cached(ent: *mut u8) {
        run(Variant::Cached, ent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    const S: i32 = 4242;

    struct Fake {
        argc: i32,
        args: [String; 4],
        mode: Option<CString>,
        host: bool,
        name5: Option<CString>,
        events: Vec<(i32, Option<CString>)>,
        out: Vec<String>,
    }

    impl Fake {
        fn new(argc: i32, a1: &str, a2: &str, a3: &str, mode: Option<&str>, host: bool) -> Self {
            Self {
                argc,
                args: ["cmd".into(), a1.into(), a2.into(), a3.into()],
                mode: mode.map(|m| CString::new(m).unwrap()),
                host,
                name5: Some(CString::new("name5").unwrap()),
                events: vec![(7, Some(CString::new("endgame").unwrap()))],
                out: vec![],
            }
        }
    }

    impl MenuGame for Fake {
        fn argc(&self) -> i32 {
            self.argc
        }
        fn server_id(&self) -> i32 {
            S
        }
        fn argv(&self, i: i32, out: &mut [u8; BUF]) {
            let s = self.args[i as usize].as_bytes();
            out.fill(0xEE);
            out[..s.len()].copy_from_slice(s);
            out[s.len()] = 0;
        }
        fn script_menu_name(&self, idx: i32) -> Option<&CStr> {
            assert!((0..=63).contains(&idx), "index {idx} must be bounded first");
            if idx == 5 {
                self.name5.as_deref()
            } else {
                Some(c"other")
            }
        }
        fn event_string(&self, idx: i32) -> Option<&CStr> {
            assert!((0..256).contains(&idx));
            self.events
                .iter()
                .find(|e| e.0 == idx)
                .and_then(|e| e.1.as_deref())
        }
        fn session_mode(&self) -> Option<&CStr> {
            self.mode.as_deref()
        }
        fn stricmp_eq(&self, a: &CStr, b: &CStr) -> bool {
            crate::net::ascii_stricmp_eq(a.to_bytes(), b.to_bytes())
        }
        fn is_host(&self) -> bool {
            self.host
        }
        fn run_script(&mut self, r: &CStr, m: &CStr) {
            self.out.push(format!(
                "script({},{})",
                r.to_str().unwrap(),
                m.to_str().unwrap()
            ));
        }
        fn add_command(&mut self, c: &CStr) {
            self.out.push(format!("cbuf({:?})", c.to_str().unwrap()));
        }
    }

    fn run(v: Variant, f: &mut Fake, cn: i32) -> Vec<String> {
        let _ = menu_response_decision(
            v,
            cn,
            f,
            |_| Decision::Continue,
            &crate::protections::CountOnly,
        );
        f.out.clone()
    }

    #[test]
    fn menu_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        for a in [&activity::NET_023, &activity::NET_024, &activity::NET_025] {
            let _ = a.take();
        }
        let mut f = Fake::new(4, &S.to_string(), "5", "7", Some("MP"), false);
        let a = menu_response_decision(Variant::Cached, 2, &mut f, |_| Decision::Continue, &t);
        assert!(matches!(a, MenuAction::TempBan(2)), "{a:?}");
        t.now.set(1_000);
        let mut f = Fake::new(3, "", "", "", Some("MP"), false);
        let a = menu_response_decision(Variant::Plain, 2, &mut f, |_| Decision::Continue, &t);
        assert_eq!(a, MenuAction::Script);
        t.now.set(2_000);
        let mut f = Fake::new(4, &(S + 1).to_string(), "5", "7", Some("MP"), false);
        let a = menu_response_decision(Variant::Plain, 2, &mut f, |_| Decision::Continue, &t);
        assert_eq!(a, MenuAction::Ignored);
        let s = activity::NET_023.take();
        assert_eq!((s.checked, s.passed, s.acted, s.blocked), (3, 1, 2, 1));
        let mut summary = String::new();
        assert!(activity::render_summary(
            &activity::NET_023,
            &s,
            5000,
            false,
            &mut summary
        ));
        assert!(summary.contains("sanitized 1, blocked 1"), "{summary}");
        assert_eq!(counts(&activity::NET_024), (1, 1, 0, 0));
        assert_eq!(counts(&activity::NET_025), (2, 1, 1, 0));
        assert_eq!(
            t.lines(),
            [
                "protect: NET-023 checked cached menu response: passed",
                "protect: NET-024 checked cached menu response: passed",
                "protect: NET-025 checked cached menu response: blocked \
                 (menu-response-host-command)",
                "protect: NET-023 checked menu response: sanitized \
                 (menu-response-argument-count)",
                "protect: NET-025 checked menu response: passed",
                "protect: NET-023 checked menu response: blocked \
                 (menu-response-server-id)",
            ]
        );
    }

    #[test]
    fn menu_response_gate_block_takes_existing_drop_path() {
        let mut f = Fake::new(3, "", "", "", Some("MP"), false);
        let seen = core::cell::Cell::new(None);
        let a = menu_response_decision(
            Variant::Cached,
            2,
            &mut f,
            |i| {
                seen.set(Some((i.variant, i.client_num)));
                Decision::Block
            },
            &crate::protections::CountOnly,
        );
        assert_eq!(a, MenuAction::Ignored);
        assert!(f.out.is_empty(), "{:?}", f.out);
        assert_eq!(seen.get(), Some((Variant::Cached, 2)));
    }

    #[test]
    fn cached_index_zero_names_the_table_entry_not_the_client_text() {
        let mp = Some("MP");
        for (menu, response) in [("mymenu", "myresponse"), ("0", "killserverpc")] {
            assert_eq!(
                run(
                    Variant::Cached,
                    &mut Fake::new(4, &s(S), menu, response, mp, false),
                    1
                ),
                ["script(,other)"],
                "{menu} {response}"
            );
        }
    }

    fn s(x: i32) -> String {
        x.to_string()
    }

    #[test]
    fn menu_response_rows() {
        use Variant::Plain as P;
        let mp = Some("MP");
        assert_eq!(
            run(P, &mut Fake::new(3, "", "", "", mp, false), 2),
            ["script(bad,)"]
        );
        assert!(run(P, &mut Fake::new(4, &s(S + 1), "", "", mp, false), 2).is_empty());
        assert!(run(P, &mut Fake::new(4, &s(S), "5", "badspawn", mp, false), 2).is_empty());
        assert_eq!(
            run(P, &mut Fake::new(4, &s(S), "5", "endgame", mp, true), 2),
            ["cbuf(\"tempBanClient 2\\n\")"]
        );
        assert_eq!(
            run(
                P,
                &mut Fake::new(4, &s(S), "5", "endgame", Some("CP"), false),
                2
            ),
            ["script(endgame,name5)"]
        );
        assert_eq!(
            run(P, &mut Fake::new(4, &s(S), "5", "EndRound", mp, false), 0),
            ["cbuf(\"tempBanClient 0\\n\")"]
        );
        assert_eq!(
            run(P, &mut Fake::new(4, &s(S), "5", "endround", mp, true), 0),
            ["script(endround,name5)"]
        );
        assert_eq!(
            run(
                P,
                &mut Fake::new(4, &s(S), "5", "killserverpc", Some("CP"), true),
                3
            ),
            ["cbuf(\"tempBanClient 3\\n\")"]
        );
        assert_eq!(
            run(
                P,
                &mut Fake::new(4, &s(S), "5", "restart_level_zm", Some("ZM"), true),
                3
            ),
            ["cbuf(\"tempBanClient 3\\n\")"]
        );
        assert_eq!(
            run(
                P,
                &mut Fake::new(4, &s(S), "5", "restart_level_zm", Some("ZM"), false),
                0
            ),
            ["script(restart_level_zm,name5)"]
        );
        assert_eq!(
            run(P, &mut Fake::new(4, &s(S), "63", "x", mp, false), 1),
            ["script(x,other)"]
        );
        assert_eq!(
            run(P, &mut Fake::new(4, &s(S), "64", "x", mp, false), 1),
            ["script(x,)"]
        );
        assert_eq!(
            run(P, &mut Fake::new(4, &s(S), "-1", "x", mp, false), 1),
            ["script(x,)"]
        );
    }

    #[test]
    fn cached_menu_response_rows() {
        use Variant::Cached as C;
        let mp = Some("MP");
        assert_eq!(
            run(C, &mut Fake::new(4, &s(S), "5", "300", mp, false), 1),
            ["script(bad,name5)"]
        );
        assert_eq!(
            run(C, &mut Fake::new(4, &s(S), "5", "-1", mp, false), 1),
            ["script(bad,name5)"]
        );
        assert_eq!(
            run(C, &mut Fake::new(4, &s(S), "5", "7", mp, false), 1),
            ["cbuf(\"tempBanClient 1\\n\")"]
        );
        let mut f = Fake::new(4, &s(S), "5", "7", mp, false);
        f.events = vec![(7, None)];
        assert_eq!(run(C, &mut f, 1), ["script(,name5)"]);
        assert_eq!(
            run(C, &mut Fake::new(2, "", "", "", mp, false), 1),
            ["script(bad,)"]
        );
    }

    #[test]
    fn null_menu_name_is_empty() {
        let mut f = Fake::new(4, &s(S), "5", "x", Some("MP"), false);
        f.name5 = None;
        assert_eq!(run(Variant::Plain, &mut f, 1), ["script(x,)"]);
    }

    #[test]
    fn host_slot_kill_while_not_host_is_temp_banned() {
        assert_eq!(
            run(
                Variant::Plain,
                &mut Fake::new(4, &s(S), "5", "killserverpc", Some("MP"), false),
                0
            ),
            ["cbuf(\"tempBanClient 0\\n\")"]
        );
        assert_eq!(
            run(
                Variant::Plain,
                &mut Fake::new(4, &s(S), "5", "killserverpc", Some("MP"), true),
                0
            ),
            ["script(killserverpc,name5)"]
        );
    }

    #[test]
    fn long_menu_names_are_truncated() {
        let mut f = Fake::new(4, &s(S), "5", "x", Some("MP"), false);
        f.name5 = Some(CString::new(vec![b'a'; 3000]).unwrap());
        assert_eq!(
            run(Variant::Plain, &mut f, 1),
            [format!("script(x,{})", "a".repeat(1023))]
        );
    }

    #[test]
    fn msvc_atoi_semantics() {
        assert_eq!(msvc_atoi(b"42"), 42);
        assert_eq!(msvc_atoi(b"  \t\n\x0b\x0c\r-17xyz"), -17);
        assert_eq!(msvc_atoi(b"+5"), 5);
        assert_eq!(msvc_atoi(b"x5"), 0);
        assert_eq!(msvc_atoi(b""), 0);
        assert_eq!(msvc_atoi(b"-"), 0);
        assert_eq!(msvc_atoi(b"2147483647"), i32::MAX);
        assert_eq!(msvc_atoi(b"2147483648"), i32::MAX);
        assert_eq!(msvc_atoi(b"99999999999999999999999"), i32::MAX);
        assert_eq!(msvc_atoi(b"-2147483648"), i32::MIN);
        assert_eq!(msvc_atoi(b"-2147483649"), i32::MIN);
        assert_eq!(msvc_atoi(b"12\x0034"), 12);
        assert_eq!(msvc_atoi(b"00012"), 12);
    }

    #[test]
    fn temp_ban_command_format() {
        let c = temp_ban_command(-2147483648);
        assert_eq!(
            CStr::from_bytes_until_nul(&c).unwrap(),
            c"tempBanClient -2147483648\n"
        );
        let c = temp_ban_command(17);
        assert_eq!(
            CStr::from_bytes_until_nul(&c).unwrap(),
            c"tempBanClient 17\n"
        );
    }

    proptest::proptest! {
        #[test]
        fn atoi_never_panics(b in proptest::collection::vec(proptest::num::u8::ANY, 0..4096)) {
            let _ = msvc_atoi(&b);
        }
    }

    use proptest::prelude::{Just, any, prop_oneof};
    use proptest::strategy::Strategy as _;

    proptest::proptest! {
        #[test]
        fn menu_response_decision_never_panics(
            argc in prop_oneof![8 => Just(4i32), 1 => -2i32..6],
            a1 in prop_oneof![8 => Just(S.to_string()), 1 => "[ -~]{0,4096}"],
            a2 in prop_oneof![
                6 => (-70i32..300).prop_map(|n| n.to_string()),
                1 => any::<i32>().prop_map(|n| n.to_string()),
                1 => "[ -~]{0,4096}",
            ],
            a3 in prop_oneof![
                4 => (-5i32..300).prop_map(|n| n.to_string()),
                3 => proptest::sample::select(vec![
                    "badspawn", "killserverpc", "endgame", "endround", "restart_level_zm",
                ]).prop_map(str::to_owned),
                1 => "[ -~]{0,4096}",
            ],
            cn: i32,
            host: bool,
            v: bool,
            mode in proptest::option::of(proptest::sample::select(vec!["CP", "MP", "ZM", "cp"])),
        ) {
            let cut = |s: &str| s[..s.len().min(BUF - 1)].to_owned();
            let mut f = Fake::new(argc, &cut(&a1), &cut(&a2), &cut(&a3), mode, host);
            let variant = if v { Variant::Plain } else { Variant::Cached };
            let r = menu_response_decision(variant, cn, &mut f, |_| Decision::Continue, &crate::protections::CountOnly);
            if argc == 4 && msvc_atoi(cut(&a1).as_bytes()) != S {
                proptest::prop_assert_eq!(r, MenuAction::Ignored);
            }
            if let MenuAction::TempBan(c) = r {
                proptest::prop_assert_eq!(c, cn);
            }
        }

        #[test]
        fn temp_ban_command_never_panics(client: i32) {
            let _ = temp_ban_command(client);
        }
    }
}
