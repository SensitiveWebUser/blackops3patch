// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{CStr, c_char, c_void};

use crate::hooks::Hook;
use crate::net::auth::sender::{Sender, SenderScope};
use crate::protections::Decision;
use crate::protections::sites::{ConfigStringInput, ConnectionlessInput};
use crate::protections::{Telemetry, activity};
use contracts::conf::until_nul;

pub use game_data::netproto::connectionless::CLIENT_ACCEPTS as LEGIT_PACKETS;

pub use game_data::netproto::configstring::PRELOAD as SCRUB_INDEX;

use game_data::netproto::connectionless::{REQUEST_STATS, REQUEST_STATS_NL, SERVER_TO_CLIENT};
use game_data::netproto::session_mode;

pub fn is_campaign(mode: Option<&CStr>, ieq: &impl Fn(&CStr, &CStr) -> bool) -> bool {
    mode.is_some_and(|m| ieq(m, session_mode::CAMPAIGN))
}

/// `true` = pass to the original, `false` = dropped (the hook returns 1). `ieq` is
/// `I_stricmp(a, b) == 0`; `gate` is asked first and a Block is a drop.
pub fn connectionless_allowed(
    cmd: &CStr,
    mode: Option<&CStr>,
    ieq: impl Fn(&CStr, &CStr) -> bool,
    gate: impl FnOnce(&ConnectionlessInput<'_>) -> Decision,
) -> bool {
    if gate(&ConnectionlessInput { cmd }) == Decision::Block {
        return false;
    }
    if is_campaign(mode, &ieq) && (ieq(cmd, REQUEST_STATS) || ieq(cmd, REQUEST_STATS_NL)) {
        return true;
    }
    let bytes = cmd.to_bytes();
    LEGIT_PACKETS.contains(&bytes)
}

pub const CONNECTIONLESS_NOT_ALLOWED: u8 = 0;
pub const CONNECTIONLESS_NOT_FROM_EXEMPT: u8 = 1;

crate::protections::class_names! {
    pub fn connectionless_class => [
        "connectionless-not-allowed",
        "connectionless-not-from-exempt-server",
    ];
}

pub fn report_connectionless(refused: Option<u8>, t: &impl Telemetry) {
    activity::NET_021.count(
        refused.map_or(activity::Verdict::Passed, activity::Verdict::Acted),
        t,
    );
}

/// The exempt address's command must also pass the general allowlist.
pub fn exempt_narrowing_allows(from_exempt: bool, cmd: &CStr) -> bool {
    !from_exempt || SERVER_TO_CLIENT.contains(&cmd.to_bytes())
}

/// Runs the command without the sender of a message this thread assembled before it.
pub fn without_a_sender<R>(run: impl FnOnce() -> R) -> R {
    let _sender = SenderScope::new(Sender::Unknown);
    run()
}

/// `true` runs the original; `false` is the hook's drop. No command (`None`) is dropped uncounted;
/// the mode is read before the gate, and `from_exempt` only once the allowlist passed.
pub fn connectionless_cmd<'m>(
    cmd: Option<&CStr>,
    mode: impl FnOnce() -> Option<&'m CStr>,
    ieq: impl Fn(&CStr, &CStr) -> bool,
    gate: impl FnOnce(&ConnectionlessInput<'_>) -> Decision,
    from_exempt: impl FnOnce() -> bool,
    t: &impl Telemetry,
) -> bool {
    let Some(cmd) = cmd else {
        return false;
    };
    if !connectionless_allowed(cmd, mode(), ieq, gate) {
        report_connectionless(Some(CONNECTIONLESS_NOT_ALLOWED), t);
        return false;
    }
    if !exempt_narrowing_allows(from_exempt(), cmd) {
        report_connectionless(Some(CONNECTIONLESS_NOT_FROM_EXEMPT), t);
        return false;
    }
    report_connectionless(None, t);
    true
}

pub fn mspreload_match(s: &[u8]) -> bool {
    const NEEDLE: &[u8; 9] = b"mspreload";
    let s = until_nul(s);
    s.get(..NEEDLE.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(NEEDLE))
}

/// Outside campaign the scrub index is read twice: once to inspect, once to return. A Block scrubs
/// any index in any mode. `campaign` is asked only for the scrub index.
pub fn get_config_string<R>(
    index: i32,
    campaign: impl FnOnce() -> bool,
    mut original: impl FnMut(i32) -> R,
    is_mspreload: impl Fn(&R) -> bool,
    store_empty: impl FnOnce(i32),
    gate: impl FnOnce(&ConfigStringInput) -> Decision,
    t: &impl Telemetry,
) -> R {
    if gate(&ConfigStringInput { index }) == Decision::Block {
        store_empty(index);
        return original(index);
    }
    if index == SCRUB_INDEX && !campaign() {
        let first = original(index);
        let preload = is_mspreload(&first);
        activity::NET_022.count(activity::verdict(!preload, 0), t);
        if preload {
            store_empty(index);
        }
    }
    original(index)
}

pub type ConnectionlessFn = unsafe extern "system" fn(i32, *mut c_void, *mut c_void) -> u8;
pub type GetConfigStringFn = unsafe extern "system" fn(i32) -> *const c_char;
pub type StoreConfigStringFn = unsafe extern "system" fn(i32, *const c_char) -> *const c_char;

/// The current command's argument count and argument list. The list is read only when `argc > 0`
/// (signed), as the game does.
pub fn arg_frame(
    mem: &impl game_data::Memory,
    args: usize,
) -> Result<(i32, Option<usize>), game_data::Unreadable> {
    use game_data::MemoryExt;
    use game_data::layout::cmd_args;
    let nesting = mem.i32(args)? as isize as usize;
    let argc = mem.i32(
        args.wrapping_add(cmd_args::ARGC)
            .wrapping_add(cmd_args::ARGC_STRIDE.wrapping_mul(nesting)),
    )?;
    if argc <= 0 {
        return Ok((argc, None));
    }
    let argv = mem.ptr(
        args.wrapping_add(cmd_args::ARGV)
            .wrapping_add(cmd_args::ARGV_STRIDE.wrapping_mul(nesting)),
    )?;
    Ok((argc, Some(argv)))
}

/// `Cmd_Argv(0)` from the game's command-argument block, 0 when there is no argument.
pub fn current_command_in(
    mem: &impl game_data::Memory,
    args: usize,
) -> Result<usize, game_data::Unreadable> {
    use game_data::MemoryExt;
    match arg_frame(mem, args)? {
        (_, Some(argv)) => mem.ptr(argv),
        (_, None) => Ok(0),
    }
}

pub static CL_CONNECTIONLESS_CMD: Hook<ConnectionlessFn> = Hook::new(
    "hkCL_ConnectionlessCMD",
    game_data::addr::CL_CONNECTIONLESS_CMD,
)
.protective();
pub static CL_GET_CONFIG_STRING: Hook<GetConfigStringFn> = Hook::new(
    "hkCL_GetConfigString",
    game_data::addr::CL_GET_CONFIG_STRING,
)
.protective();

#[cfg(windows)]
pub use sys::{hk_cl_connectionless_cmd, hk_cl_get_config_string};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_fn;
    use crate::net::live;
    use crate::protections::{LiveTelemetry, sites};
    use game_data::addr;

    /// `None` for no command. Borrowed from `_call`, a local of the hook: the tokenizer's string
    /// is valid only during the hook call.
    fn current_command(_call: &()) -> Option<&CStr> {
        let (mem, args) = live::command_args()?;
        let cmd = current_command_in(&mem, args).unwrap_or(0) as *const c_char;
        // SAFETY: Cmd_Argv strings are NUL-terminated buffers of the game's tokenizer.
        (!cmd.is_null()).then(|| unsafe { CStr::from_ptr(cmd) })
    }

    /// # Safety
    /// `from` is null or readable for one `netadr`.
    unsafe fn from_exempt(from: *mut c_void) -> bool {
        if from.is_null() {
            return false;
        }
        // SAFETY: non-null and readable for one `netadr`, per the caller.
        let raw = unsafe {
            from.cast::<[u8; game_data::layout::netadr::SIZE]>()
                .read_unaligned()
        };
        crate::net::auth::dedicated::exempt_raw(&raw)
    }

    // NET-021: Unknown out-of-band commands.
    pub unsafe extern "system" fn hk_cl_connectionless_cmd(
        client_num: i32,
        from: *mut c_void,
        msg: *mut c_void,
    ) -> u8 {
        let call = ();
        let pass = connectionless_cmd(
            current_command(&call),
            live::session_mode,
            live::stricmp_eq,
            |i| sites::connectionless_cmd(i, &LiveTelemetry),
            // SAFETY: the game's `netadr` for this packet, or null.
            || unsafe { from_exempt(from) },
            &LiveTelemetry,
        );
        if !pass {
            return 1;
        }
        match CL_CONNECTIONLESS_CMD.original() {
            // SAFETY: trampoline call with the game's own arguments.
            Some(original) => without_a_sender(|| unsafe { original(client_num, from, msg) }),
            None => 1,
        }
    }

    // NET-022: A server forcing a content preload.
    pub unsafe extern "system" fn hk_cl_get_config_string(index: i32) -> *const c_char {
        let Some(original) = CL_GET_CONFIG_STRING.original() else {
            return c"".as_ptr();
        };
        get_config_string(
            index,
            || is_campaign(live::session_mode(), &live::stricmp_eq),
            // SAFETY: trampoline call with the game's own argument.
            |i| unsafe { original(i) },
            |&s| {
                // SAFETY: config strings are NUL-terminated game strings (null checked here).
                !s.is_null() && mspreload_match(unsafe { CStr::from_ptr(s) }.to_bytes())
            },
            |i| {
                // SAFETY: CL_STORE_CONFIG_STRING is `const char*(int, const char*)`.
                let store = unsafe { game_fn::<StoreConfigStringFn>(addr::CL_STORE_CONFIG_STRING) };
                if let Some(store) = store {
                    // SAFETY: the game copies the (static, empty) string.
                    unsafe { store(i, c"".as_ptr()) };
                }
            },
            |i| sites::get_config_string(i, &LiveTelemetry),
            &LiveTelemetry,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::same_text;
    use core::cell::Cell;
    use std::ffi::CString;

    #[test]
    fn connectionless_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = (activity::NET_021.take(), activity::NET_022.take());
        let hook = |cmd: Option<&CStr>, exempt: bool| {
            connectionless_cmd(
                cmd,
                || None,
                same_text,
                |_| Decision::Continue,
                || exempt,
                &t,
            )
        };
        assert!(hook(Some(c"print"), false));
        assert!(!hook(Some(c"ping"), true));
        assert!(!hook(Some(c"rcon"), false));
        assert!(!hook(None, false));
        let s = activity::NET_021.take();
        assert_eq!(
            (s.checked(), s.passed, s.acted, s.reasons[0], s.reasons[1]),
            (3, 1, 2, 1, 1),
            "no command is not counted"
        );
        for value in [&b"mp_mapname"[..], b"mp_other", b"mspreload x"] {
            let _ = get_config_string(
                SCRUB_INDEX,
                || false,
                |_| value.to_vec(),
                |r: &Vec<u8>| mspreload_match(r),
                |_| {},
                |_| Decision::Continue,
                &t,
            );
        }
        let _ = get_config_string(
            7,
            || false,
            |_| b"mspreload".to_vec(),
            |r: &Vec<u8>| mspreload_match(r),
            |_| {},
            |_| Decision::Continue,
            &t,
        );
        assert_eq!(
            counts(&activity::NET_022),
            (3, 2, 1, 0),
            "only scrub indices"
        );
        assert_eq!(connectionless_class(0), Some("connectionless-not-allowed"));
        assert!(t.lines().is_empty());
    }

    #[test]
    fn exempt_connectionless_narrowed() {
        let allowed = |c: &CStr, exempt: bool| {
            connectionless_allowed(c, None, same_text, |_| Decision::Continue)
                && exempt_narrowing_allows(exempt, c)
        };
        for c in [
            c"LM",
            c"infoResponse",
            c"ping",
            c"pinga",
            c"statresponse",
            c"cfl",
        ] {
            assert!(allowed(c, false), "{c:?}");
            assert!(!allowed(c, true), "{c:?}");
        }
        for c in [
            c"connectResponse",
            c"statusResponse",
            c"error",
            c"disconnect",
            c"print",
            c"steamAuthReq",
            c"keyAuthorize",
            c"fastrestart",
            c"connectResponseMigration",
            c"loadingnewmap",
        ] {
            assert!(allowed(c, true), "{c:?}");
        }
        for c in [
            c"rcon",
            c"relay",
            c"loadoutResponse",
            c"connectresponse",
            c"print ",
            c"",
        ] {
            assert!(!exempt_narrowing_allows(true, c), "{c:?}");
        }
    }

    #[test]
    fn connectionless_cmd_order() {
        use crate::protections::CountOnly;
        let log = core::cell::RefCell::new(Vec::new());
        let run = |cmd: Option<&CStr>, block: bool, exempt: bool| {
            log.borrow_mut().clear();
            let got = connectionless_cmd(
                cmd,
                || {
                    log.borrow_mut().push("mode");
                    Some(c"MP")
                },
                same_text,
                |_| {
                    log.borrow_mut().push("gate");
                    if block {
                        Decision::Block
                    } else {
                        Decision::Continue
                    }
                },
                || {
                    log.borrow_mut().push("exempt");
                    exempt
                },
                &CountOnly,
            );
            (got, log.borrow().clone())
        };
        assert_eq!(run(None, false, false), (false, vec![]));
        assert_eq!(
            run(Some(c"ping"), true, false),
            (false, vec!["mode", "gate"])
        );
        assert_eq!(
            run(Some(c"rcon"), false, false),
            (false, vec!["mode", "gate"])
        );
        assert_eq!(
            run(Some(c"ping"), false, true),
            (false, vec!["mode", "gate", "exempt"])
        );
        assert_eq!(
            run(Some(c"ping"), false, false),
            (true, vec!["mode", "gate", "exempt"])
        );
        assert_eq!(
            run(Some(c"print"), false, true),
            (true, vec!["mode", "gate", "exempt"])
        );
    }

    #[test]
    fn a_connectionless_message_has_no_known_sender() {
        use crate::net::auth::sender;
        for before in [Sender::Peer(5), Sender::Local, Sender::Unknown] {
            sender::set(before);
            assert_eq!(without_a_sender(sender::current), Sender::Unknown);
            assert_eq!(sender::current(), before);
        }
    }

    #[test]
    fn connectionless_cmd_passes_the_mode_to_the_allowlist() {
        use crate::protections::CountOnly;
        let run = |mode: Option<&'static CStr>| {
            connectionless_cmd(
                Some(c"requeststats"),
                || mode,
                same_text,
                |_| Decision::Continue,
                || false,
                &CountOnly,
            )
        };
        assert!(run(Some(c"CP")));
        assert!(!run(Some(c"MP")));
        assert!(!run(None));
    }

    fn args_world(nesting: i32, argc: i32) -> game_data::memory::fake::FakeMemory {
        use game_data::layout::cmd_args;
        const ARGV: usize = 0x5000_0000;
        let n = usize::try_from(nesting).unwrap();
        let mut m = game_data::memory::fake::FakeMemory::new();
        m.map(ARGS_AT, &nesting.to_le_bytes());
        let argc_at = cmd_args::ARGC + cmd_args::ARGC_STRIDE * n;
        m.map(ARGS_AT + argc_at, &argc.to_le_bytes());
        let argv_at = cmd_args::ARGV + cmd_args::ARGV_STRIDE * n;
        m.map(ARGS_AT + argv_at, &ARGV.to_le_bytes());
        m.map(ARGV, &CMD.to_le_bytes());
        m
    }
    const ARGS_AT: usize = 0x4000_0000;
    const CMD: usize = 0x6000_0000;

    #[test]
    fn current_command_reads_argv0_only_when_argc_is_positive() {
        for nesting in [0, 1, 3] {
            assert_eq!(
                current_command_in(&args_world(nesting, 1), ARGS_AT),
                Ok(CMD),
                "nesting {nesting}"
            );
            assert_eq!(
                current_command_in(&args_world(nesting, 4), ARGS_AT),
                Ok(CMD)
            );
            for argc in [0, -1, i32::MIN] {
                assert_eq!(
                    current_command_in(&args_world(nesting, argc), ARGS_AT),
                    Ok(0),
                    "nesting {nesting} argc {argc}"
                );
            }
        }
    }

    #[test]
    fn current_command_with_argc_zero_does_not_touch_argv() {
        let mut m = game_data::memory::fake::FakeMemory::new();
        let mut block = vec![0u8; game_data::layout::cmd_args::ARGC + 4];
        block[..4].copy_from_slice(&0i32.to_le_bytes());
        m.map(ARGS_AT, &block);
        assert_eq!(current_command_in(&m, ARGS_AT), Ok(0));
    }

    fn allowed(cmd: &str, mode: Option<&str>) -> bool {
        let c = CString::new(cmd).unwrap();
        let m = mode.map(|m| CString::new(m).unwrap());
        connectionless_allowed(&c, m.as_deref(), same_text, |_| Decision::Continue)
    }

    #[test]
    fn connectionless_cmd_gate_block_takes_existing_drop_path() {
        let seen = Cell::new(false);
        let no_cmp = |_: &CStr, _: &CStr| -> bool { panic!("allowlist must not run") };
        assert!(!connectionless_allowed(
            c"connectResponse",
            Some(c"CP"),
            no_cmp,
            |i| {
                seen.set(i.cmd == c"connectResponse");
                Decision::Block
            }
        ));
        assert!(seen.get());
    }

    #[test]
    fn connectionless_allowlist_rows() {
        assert!(allowed("connectResponse", Some("MP")));
        assert!(!allowed("connectresponse", Some("MP")));
        assert!(allowed("cfl", None));
        assert!(!allowed("ping ", Some("MP")));
        assert!(!allowed("rcon", Some("MP")));
        assert!(allowed("requeststats", Some("CP")));
        assert!(allowed("requeststats", Some("cp")));
        assert!(allowed("REQUESTSTATS\n", Some("CP")));
        assert!(!allowed("requeststats", Some("MP")));
        assert!(!allowed("requeststats", None));
    }

    #[test]
    fn every_legit_packet_passes_in_any_mode_and_nothing_near_it_does() {
        for p in LEGIT_PACKETS {
            let s = core::str::from_utf8(p).unwrap();
            assert!(allowed(s, None), "{s}");
            assert!(allowed(s, Some("ZM")), "{s}");
            assert!(!allowed(&format!("{s}x"), Some("MP")), "{s}x");
            let truncated = &s[..s.len() - 1];
            if !LEGIT_PACKETS.contains(&truncated.as_bytes()) {
                assert!(!allowed(truncated, Some("MP")), "{s} truncated");
            }
        }
        assert!(!allowed("", Some("MP")));
    }

    #[test]
    fn mspreload_prefix_rule() {
        assert!(mspreload_match(b"mspreload"));
        assert!(mspreload_match(b"MSPreload foo"));
        assert!(mspreload_match(b"MSPRELOAD x"));
        assert!(!mspreload_match(b"mspreloa"));
        assert!(!mspreload_match(b"xmspreload"));
        assert!(!mspreload_match(b""));
        assert!(!mspreload_match(b"msp\0reload"));
    }

    fn cfg(index: i32, campaign: bool, s: Option<&'static str>) -> (bool, usize) {
        let calls = Cell::new(0usize);
        let stored = Cell::new(false);
        let r = get_config_string(
            index,
            || campaign,
            |_| {
                calls.set(calls.get() + 1);
                s
            },
            |r| r.is_some_and(|t| mspreload_match(t.as_bytes())),
            |i| {
                assert_eq!(i, index);
                stored.set(true)
            },
            |_| Decision::Continue,
            &crate::protections::CountOnly,
        );
        assert_eq!(r, s);
        (stored.get(), calls.get())
    }

    #[test]
    fn get_config_string_gate_block_takes_existing_drop_path() {
        for (index, campaign) in [
            (SCRUB_INDEX, false),
            (SCRUB_INDEX + 1, false),
            (SCRUB_INDEX, true),
        ] {
            let order = core::cell::RefCell::new(Vec::new());
            let r = get_config_string(
                index,
                || campaign,
                |_| {
                    order.borrow_mut().push("original");
                    ""
                },
                |_| panic!("mspreload test must not run"),
                |i| {
                    assert_eq!(i, index);
                    order.borrow_mut().push("store")
                },
                |i| {
                    assert_eq!(i.index, index);
                    Decision::Block
                },
                &crate::protections::CountOnly,
            );
            assert_eq!(r, "");
            assert_eq!(*order.borrow(), ["store", "original"], "{index} {campaign}");
        }
    }

    #[test]
    fn mspreload_configstring_rows() {
        let i = SCRUB_INDEX;
        assert_eq!(cfg(i, false, Some("mspreload")), (true, 2));
        assert_eq!(cfg(i, false, Some("MSPreload foo")), (true, 2));
        assert_eq!(cfg(i, false, Some("mspreloa")), (false, 2));
        assert_eq!(cfg(i, false, Some("xmspreload")), (false, 2));
        assert_eq!(cfg(i + 1, false, Some("mspreload")), (false, 1));
        assert_eq!(cfg(i - 1, false, Some("mspreload")), (false, 1));
        assert_eq!(cfg(i, true, Some("mspreload")), (false, 1));
        assert_eq!(cfg(i, false, None), (false, 2));
    }

    #[test]
    fn the_mode_is_asked_only_for_the_scrub_index() {
        let asked = |index, decision| {
            let asked = Cell::new(false);
            let r = get_config_string(
                index,
                || {
                    asked.set(true);
                    true
                },
                |i| i,
                |_| panic!("no scrub in campaign"),
                |_| {},
                |_| decision,
                &crate::protections::CountOnly,
            );
            assert_eq!(r, index);
            asked.get()
        };
        assert!(asked(SCRUB_INDEX, Decision::Continue));
        assert!(!asked(SCRUB_INDEX, Decision::Block));
        for index in [0, SCRUB_INDEX - 1, SCRUB_INDEX + 1, i32::MIN, i32::MAX] {
            assert!(!asked(index, Decision::Continue), "{index}");
        }
    }

    #[test]
    fn a_preload_string_is_emptied_before_the_returning_call() {
        let index = SCRUB_INDEX;
        let held = Cell::new("mspreload");
        let order = core::cell::RefCell::new(Vec::new());
        let r = get_config_string(
            index,
            || false,
            |_| {
                order.borrow_mut().push("original");
                held.get()
            },
            |r| mspreload_match(r.as_bytes()),
            |i| {
                assert_eq!(i, index);
                order.borrow_mut().push("store");
                held.set("");
            },
            |_| Decision::Continue,
            &crate::protections::CountOnly,
        );
        assert_eq!(r, "", "{index}");
        assert_eq!(
            *order.borrow(),
            ["original", "store", "original"],
            "{index}"
        );
    }

    #[test]
    fn campaign_needs_a_mode() {
        assert!(is_campaign(Some(c"cp"), &same_text));
        assert!(!is_campaign(Some(c"CPX"), &same_text));
        assert!(!is_campaign(None, &same_text));
    }

    use proptest::prelude::{Just, any, prop_oneof};
    use proptest::strategy::Strategy as _;

    fn command() -> impl proptest::strategy::Strategy<Value = Vec<u8>> {
        let junk = || proptest::collection::vec(1u8..=255, 1..8);
        prop_oneof![
            4 => proptest::sample::select(LEGIT_PACKETS.to_vec()).prop_map(<[u8]>::to_vec),
            2 => (proptest::sample::select(LEGIT_PACKETS.to_vec()), junk())
                .prop_map(|(p, j)| [p, &j].concat()),
            2 => (junk(), proptest::sample::select(LEGIT_PACKETS.to_vec()))
                .prop_map(|(j, p)| [&j, p].concat()),
            2 => proptest::collection::vec(1u8..=255, 0..4096),
        ]
    }

    proptest::proptest! {
        #[test]
        fn connectionless_allowed_never_panics(cmd in command()) {
            let c = CString::new(cmd).unwrap();
            let legit = LEGIT_PACKETS.contains(&c.to_bytes());
            let _ = connectionless_allowed(&c, Some(c"CP"), same_text, |_| Decision::Continue);
            proptest::prop_assert_eq!(
                connectionless_allowed(&c, None, same_text, |_| Decision::Continue),
                legit
            );
            proptest::prop_assert!(!connectionless_allowed(&c, Some(c"MP"), same_text, |_| Decision::Block));
            let _ = is_campaign(Some(&c), &same_text);
        }

        #[test]
        fn mspreload_match_never_panics(
            head in proptest::option::of("(?i)mspreload"),
            tail in proptest::collection::vec(proptest::num::u8::ANY, 0..4096),
        ) {
            let s = [head.unwrap_or_default().as_bytes(), &tail].concat();
            let want = s.get(..9).is_some_and(|h| h.eq_ignore_ascii_case(b"mspreload"));
            proptest::prop_assert_eq!(mspreload_match(&s), want);
        }

        #[test]
        fn get_config_string_never_panics(
            index in prop_oneof![Just(SCRUB_INDEX), any::<i32>()],
            campaign: bool,
            block: bool,
            preload: bool,
            s in proptest::collection::vec(proptest::num::u8::ANY, 0..4096),
        ) {
            let s = if preload { [&b"MsPreLoad"[..], &s].concat() } else { s };
            let calls = Cell::new(0usize);
            let stored = Cell::new(0usize);
            let _ = get_config_string(
                index,
                || campaign,
                |_| {
                    calls.set(calls.get() + 1);
                    &s[..]
                },
                |r| mspreload_match(r),
                |_| stored.set(stored.get() + 1),
                |_| if block { Decision::Block } else { Decision::Continue },
                &crate::protections::CountOnly,
            );
            if !block && !campaign && index == SCRUB_INDEX {
                proptest::prop_assert_eq!(calls.get(), 2);
                proptest::prop_assert_eq!(stored.get(), usize::from(mspreload_match(&s)));
            }
            if block {
                proptest::prop_assert_eq!(stored.get(), 1);
            }
        }
    }
}
