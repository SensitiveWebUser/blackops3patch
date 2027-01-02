// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;
use core::marker::PhantomData;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicPtr, Ordering};

use game_data::{Game, Rva};

pub mod mh;
pub mod table;
#[cfg(windows)]
#[cfg(test)]
mod unwind_tests;

pub use mh::MhStatus;

use crate::protections::{Mode, Switch};

pub unsafe trait FnPtr: Copy + Send + Sync + 'static {
    fn as_raw(self) -> *mut c_void;
    /// # Safety
    /// `p` must be a callable entry point with exactly this signature.
    unsafe fn from_raw(p: NonNull<c_void>) -> Self;
}

/// Detour that jumps to the original, for a target that must never be called from this DLL.
/// `$gate` returns the address to jump to, or 0 to skip; integer args only.
#[cfg(windows)]
macro_rules! tail_jump_detour {
    ($(#[$m:meta])* $vis:vis fn $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)? => $gate:path) => {
        $(#[$m])*
        #[unsafe(naked)]
        $vis unsafe extern "system" fn $name($($arg: $ty),*) $(-> $ret)? {
            core::arch::naked_asm!(
                ".seh_proc {stub}",
                "push rcx",
                ".seh_pushreg rcx",
                "push rdx",
                ".seh_pushreg rdx",
                "push r8",
                ".seh_pushreg r8",
                "push r9",
                ".seh_pushreg r9",
                "sub rsp, 0x28",
                ".seh_stackalloc 0x28",
                ".seh_endprologue",
                "call {gate}",
                "add rsp, 0x28",
                "pop r9",
                "pop r8",
                "pop rdx",
                "pop rcx",
                "test rax, rax",
                "jz 2f",
                "jmp rax",
                "2:",
                "ret",
                ".seh_endproc",
                stub = sym $name,
                gate = sym $gate,
            )
        }
    };
}
#[cfg(windows)]
pub(crate) use tail_jump_detour;

/// Detour whose `$body` also gets the game's return address, as a fourth argument. It must
/// push nothing: the body reads the game's own frame above it. Three integer args only.
#[cfg(windows)]
macro_rules! caller_aware_detour {
    ($(#[$m:meta])* $vis:vis fn $name:ident($a:ident: $A:ty, $b:ident: $B:ty, $c:ident: $C:ty) -> $R:ty => $body:path) => {
        $(#[$m])*
        #[unsafe(naked)]
        $vis unsafe extern "system" fn $name($a: $A, $b: $B, $c: $C) -> $R {
            core::arch::naked_asm!("mov r9, [rsp]", "jmp {body}", body = sym $body)
        }
    };
}
#[cfg(windows)]
pub(crate) use caller_aware_detour;

macro_rules! impl_fn_ptr {
    ($($a:ident),*) => {
        // SAFETY: an `unsafe extern "system" fn` pointer is a non-null, pointer-sized Copy value.
        unsafe impl<R: 'static, $($a: 'static),*> FnPtr for unsafe extern "system" fn($($a),*) -> R {
            fn as_raw(self) -> *mut c_void {
                self as *mut c_void
            }
            unsafe fn from_raw(p: NonNull<c_void>) -> Self {
                // SAFETY: caller guarantees the signature; fn and data pointers match on x64.
                unsafe { core::mem::transmute_copy::<*mut c_void, Self>(&p.as_ptr()) }
            }
        }
    };
}

impl_fn_ptr!();
impl_fn_ptr!(A1);
impl_fn_ptr!(A1, A2);
impl_fn_ptr!(A1, A2, A3);
impl_fn_ptr!(A1, A2, A3, A4);
impl_fn_ptr!(A1, A2, A3, A4, A5);
impl_fn_ptr!(A1, A2, A3, A4, A5, A6);
impl_fn_ptr!(A1, A2, A3, A4, A5, A6, A7);
impl_fn_ptr!(A1, A2, A3, A4, A5, A6, A7, A8, A9);

pub struct Hook<F: FnPtr> {
    name: &'static str,
    target: Rva,
    protective: bool,
    trampoline: AtomicPtr<c_void>,
    _f: PhantomData<F>,
}

impl<F: FnPtr> Hook<F> {
    pub const fn new(name: &'static str, target: Rva) -> Self {
        Self {
            name,
            target,
            protective: false,
            trampoline: AtomicPtr::new(core::ptr::null_mut()),
            _f: PhantomData,
        }
    }

    pub const fn protective(mut self) -> Self {
        self.protective = true;
        self
    }

    pub fn original(&self) -> Option<F> {
        let p = NonNull::new(self.trampoline.load(Ordering::Acquire))?;
        // SAFETY: only `publish` and `stand_in` store here, each a function of type F.
        Some(unsafe { F::from_raw(p) })
    }

    /// Lets `f` stand in for the original until the guard is dropped.
    #[cfg(test)]
    pub fn stand_in(&self, f: F) -> StandIn<'_> {
        self.trampoline.store(f.as_raw(), Ordering::Release);
        StandIn(&self.trampoline)
    }
}

#[cfg(test)]
#[must_use]
pub struct StandIn<'a>(&'a AtomicPtr<c_void>);

#[cfg(test)]
impl Drop for StandIn<'_> {
    fn drop(&mut self) {
        self.0.store(core::ptr::null_mut(), Ordering::Release);
    }
}

pub trait Slot: Sync {
    fn name(&self) -> &'static str;
    fn target(&self) -> Rva;
    fn protective(&self) -> bool;
    /// # Safety
    /// `trampoline` must be null or the MinHook trampoline for this slot's target.
    unsafe fn publish(&self, trampoline: *mut c_void);
}

impl<F: FnPtr> Slot for Hook<F> {
    fn name(&self) -> &'static str {
        self.name
    }
    fn target(&self) -> Rva {
        self.target
    }
    fn protective(&self) -> bool {
        self.protective
    }
    unsafe fn publish(&self, trampoline: *mut c_void) {
        self.trampoline.store(trampoline, Ordering::Release);
    }
}

pub struct Entry {
    slot: &'static dyn Slot,
    detour: *mut c_void,
    gate: &'static [&'static Switch],
}

#[cfg(test)]
impl Entry {
    pub fn name(&self) -> &'static str {
        self.slot.name()
    }
    pub fn protective(&self) -> bool {
        self.slot.protective()
    }
}

pub fn entry<F: FnPtr>(hook: &'static Hook<F>, detour: F) -> Entry {
    Entry {
        slot: hook,
        detour: detour.as_raw(),
        gate: &[],
    }
}

pub fn entry_gated<F: FnPtr>(
    hook: &'static Hook<F>,
    detour: F,
    gate: &'static [&'static Switch],
) -> Entry {
    Entry {
        gate,
        ..entry(hook, detour)
    }
}

pub trait Engine {
    /// # Safety
    /// `target` must be the entry of a function in executable memory of this process, and
    /// `detour` a function with the same signature and calling convention.
    unsafe fn create(
        &mut self,
        target: usize,
        detour: *mut c_void,
    ) -> Result<*mut c_void, MhStatus>;
    fn enable_all(&mut self) -> Result<(), MhStatus>;
    /// `Ok` when the hook was enabled already.
    fn enable(&mut self, target: usize) -> Result<(), MhStatus>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub name: &'static str,
    pub protective: bool,
    pub works: bool,
    pub failed: Option<MhStatus>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub created: usize,
    pub failed: usize,
    pub enable: Option<Result<(), MhStatus>>,
    pub attempted: Vec<Attempt>,
}

impl Report {
    /// All of them unless `enable_all` succeeded.
    pub fn protective_not_live(&self) -> usize {
        self.not_live().count()
    }

    pub fn not_live(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.attempted
            .iter()
            .filter(|a| a.protective && !self.running(a))
            .map(|a| a.name)
    }

    pub fn is_live(&self, name: &str) -> bool {
        self.attempted
            .iter()
            .any(|a| a.name == name && a.protective && self.running(a))
    }

    pub fn runs(&self, name: &str) -> bool {
        self.attempted
            .iter()
            .any(|a| a.name == name && self.running(a))
    }

    fn running(&self, a: &Attempt) -> bool {
        a.works && matches!(self.enable, Some(Ok(())))
    }

    pub fn status(&self, name: &str) -> Option<MhStatus> {
        self.attempted
            .iter()
            .find(|a| a.name == name)
            .and_then(|a| a.failed)
            .or(match self.enable {
                Some(Err(s)) => Some(s),
                _ => None,
            })
    }

    pub fn mark_not_live(&mut self, name: &str) -> bool {
        self.attempted
            .iter_mut()
            .find(|a| a.name == name && a.protective)
            .is_some_and(|a| core::mem::replace(&mut a.works, false))
    }
}

pub const AUTH_SET: [&str; 10] = [
    "hkNET_SendPacket",
    "hkNET_GetPacket",
    "hkNET_FragmentSend",
    "hkNET_FragmentAssemble",
    "hkNET_BundleSend",
    "hkdwInstantSendMessage",
    "hkP2PSendInstant",
    "hkdwInstantDispatchMessage",
    "hkSys_VerifyPacketChecksum",
    "hkLobbyMsgRW_PrepWriteMsg",
];

pub const ONLINE_EXTRA: [&str; 41] = [
    "hkLobbyMsgRW_PrepReadMsg",
    "hkLobbyMsgRW_PackageInt",
    "hkLobbyMsgRW_PackageUInt",
    "hkLobbyMsgRW_PackageUChar",
    "hkLobbyMsgRW_PackageElement",
    "hkLobbyMsg_HostDisconnect",
    "hkLobbyTypes_GetMsgTypeName",
    "hkCL_ConnectionlessCMD",
    "hkCL_GetConfigString",
    "hkCL_StoreConfigString",
    "hkVoicePacketProcess",
    "hkVoicePacketDispatch",
    "hkLiveSteam_GsP2pPump",
    "hkSV_ExecuteClientMessage",
    "hkCMD_MenuResponse_f",
    "hkCMD_MenuResponseCached_f",
    "hkCG_LocalizeMessageFormatter",
    "hkClientCommand",
    "hkSys_Error",
    "hkParagonIcon_GetImage",
    "hkParagonIcon_GetName",
    "hkMods_SubscribeUGC",
    "hkSEH_ReplaceDirectiveInStringWithBinding",
    "hkUI_DoModelStringReplacement",
    "hkCon_PrintText",
    "hkCG_ParseLUINotify",
    "hkLobbyMsgRW_PrintMessage",
    "hkLobbyMsgRW_PrintDebugMessage",
    "hkLivePresence_Serialize",
    "hkLiveInvites_AcceptInvite",
    "hkLiveInvites_SendJoinInfo",
    "hkLiveInvites_JoinMessageAction",
    "hkExecLuaCMD",
    "hkUI_BrowserOpen",
    "hkCinematic_StartPlayback",
    "hkUI_Model_GetModelFromPath_0",
    "hkUI_Model_GetModelFromPath",
    "hkUI_Model_CreateModelFromPath",
    "hkUI_Model_AllocateNode",
    "hkflsomeWeirdCharacterIndex",
    "hkqmemcpy",
];

pub const ONLINE_PATCHES: [&str; 3] = ["sl-com-error-1", "sl-com-error-2", "cmd-tokenize"];

pub const ONLINE_FILTERS: usize = ONLINE_EXTRA.len() + ONLINE_PATCHES.len();

#[cfg(test)]
pub fn online_set() -> impl Iterator<Item = &'static str> {
    AUTH_SET.into_iter().chain(ONLINE_EXTRA)
}

pub fn online_extras_missing(is_live: impl Fn(&str) -> bool) -> usize {
    ONLINE_EXTRA.iter().filter(|n| !is_live(n)).count()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingHooks(pub u16);

impl MissingHooks {
    pub fn count(self) -> u32 {
        self.0.count_ones()
    }
}

const _: () = assert!(AUTH_SET.len() <= u16::BITS as usize);

pub fn auth_set_complete(is_live: impl Fn(&str) -> bool) -> Result<(), MissingHooks> {
    let missing = AUTH_SET
        .iter()
        .enumerate()
        .filter(|(_, name)| !is_live(name))
        .fold(0u16, |m, (i, _)| m | 1u16.wrapping_shl(i as u32));
    if missing == 0 {
        Ok(())
    } else {
        Err(MissingHooks(missing))
    }
}

/// Creates every entry (log-and-continue) and publishes its trampoline, then enables them all at
/// once. If that fails it enables them one by one, and the report still says it failed.
///
/// # Safety
/// Each entry's target must be a game function with the hook's signature, unless `engine` touches
/// no memory.
pub unsafe fn install(engine: &mut impl Engine, game: &Game, entries: &[Entry]) -> Report {
    let mut report = Report::default();
    let mut targets = Vec::new();
    for e in entries {
        if !e.gate.is_empty() && e.gate.iter().all(|sw| sw.mode() == Mode::Off) {
            for sw in e.gate {
                sw.mark_hook_skipped();
                logging::info!("hook: SKIPPED {} ({} off)", e.slot.name(), sw.id());
            }
            continue;
        }
        let target = game.addr(e.slot.target());
        // SAFETY: target per this fn's contract; `entry` type-checked the detour.
        let created = unsafe { engine.create(target, e.detour) };
        report.attempted.push(Attempt {
            name: e.slot.name(),
            protective: e.slot.protective(),
            works: created.is_ok(),
            failed: created.err(),
        });
        match created {
            Ok(trampoline) => {
                // SAFETY: `trampoline` is what MinHook created for this slot's target.
                unsafe { e.slot.publish(trampoline) };
                report.created = report.created.saturating_add(1);
                targets.push((e.slot.name(), target));
            }
            Err(s) => {
                logging::warn!("hook: FAILED {} (MH_STATUS={})", e.slot.name(), s.0);
                report.failed = report.failed.saturating_add(1);
            }
        }
    }
    let enabled = engine.enable_all();
    if let Err(s) = enabled {
        logging::warn!("hook: MH_EnableHook FAILED (MH_STATUS={})", s.0);
        for (name, target) in targets {
            if let Err(s) = engine.enable(target) {
                logging::warn!("hook: NOT ENABLED {name} (MH_STATUS={})", s.0);
            }
        }
    }
    report.enable = Some(enabled);
    report
}

/// # Safety
/// `rva` must name a function with signature F on the detected build.
pub unsafe fn game_fn<F: FnPtr>(rva: Rva) -> Option<F> {
    let p = game_ptr(rva)?;
    // SAFETY: `rva` names a function with signature `F` by this function's contract.
    Some(unsafe { F::from_raw(p) })
}

/// # Safety
/// A non-zero `addr` must be a function with `F`'s signature.
pub unsafe fn fn_at<F: FnPtr>(addr: usize) -> Option<F> {
    let p = NonNull::new(addr as *mut c_void)?;
    // SAFETY: a non-zero `addr` is a function with signature `F` by this function's contract.
    Some(unsafe { F::from_raw(p) })
}

/// # Safety
/// `iface` is null or a live C++ interface, and `F` is the signature of its virtual method `index`.
pub unsafe fn interface_method<F: FnPtr>(iface: usize, index: usize) -> Option<F> {
    if iface == 0 {
        return None;
    }
    // SAFETY: word 0 of a live C++ interface is its vtable.
    let vtable = unsafe { (iface as *const usize).read() };
    let slot = index.checked_mul(8).and_then(|at| vtable.checked_add(at))?;
    // SAFETY: `slot` is entry `index` of that vtable.
    let f = unsafe { (slot as *const usize).read() };
    // SAFETY: that entry is a function with signature `F`.
    unsafe { fn_at(f) }
}

pub fn game_ptr(rva: Rva) -> Option<NonNull<c_void>> {
    ptr_on(crate::state::GAME.get(), rva)
}

/// `None` before the game is known, and on an unknown build.
fn ptr_on(game: Option<&Game>, rva: Rva) -> Option<NonNull<c_void>> {
    let game = game.filter(|g| g.build.is_some())?;
    NonNull::new(game.addr(rva) as *mut c_void)
}

#[cfg(test)]
impl Report {
    pub fn with_protective(
        created: usize,
        failed: usize,
        protective: &[(&'static str, bool)],
    ) -> Self {
        Self {
            created,
            failed,
            enable: Some(Ok(())),
            attempted: protective
                .iter()
                .map(|&(name, created)| Attempt {
                    name,
                    protective: true,
                    works: created,
                    failed: (!created).then_some(MhStatus(5)),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::switch;

    type F0 = unsafe extern "system" fn() -> i32;
    type F1 = unsafe extern "system" fn(u32) -> u32;

    unsafe extern "system" fn d0() -> i32 {
        0
    }
    unsafe extern "system" fn d1(x: u32) -> u32 {
        x
    }
    unsafe extern "system" fn real1(x: u32) -> u32 {
        x.wrapping_add(1)
    }

    struct FakeEngine {
        created: Vec<(usize, *mut c_void)>,
        fail: Vec<(usize, MhStatus)>,
        enable: Result<(), MhStatus>,
        enabled: usize,
        tried: Vec<usize>,
        trampoline: *mut c_void,
    }

    impl FakeEngine {
        fn new() -> Self {
            Self {
                created: Vec::new(),
                fail: Vec::new(),
                enable: Ok(()),
                enabled: 0,
                tried: Vec::new(),
                trampoline: real1 as F1 as *mut c_void,
            }
        }
    }

    impl Engine for FakeEngine {
        unsafe fn create(
            &mut self,
            target: usize,
            detour: *mut c_void,
        ) -> Result<*mut c_void, MhStatus> {
            if let Some((_, s)) = self.fail.iter().find(|(t, _)| *t == target) {
                return Err(*s);
            }
            self.created.push((target, detour));
            Ok(self.trampoline)
        }
        fn enable_all(&mut self) -> Result<(), MhStatus> {
            self.enabled += 1;
            self.enable
        }
        fn enable(&mut self, target: usize) -> Result<(), MhStatus> {
            self.tried.push(target);
            self.enable
        }
    }

    const GAME: Game = Game {
        base: 0x1000,
        build: None,
    };

    fn run(e: &mut FakeEngine, entries: &[Entry]) -> Report {
        // SAFETY: the fake engine touches no memory.
        unsafe { install(e, &GAME, entries) }
    }

    #[test]
    fn create_publishes_a_callable_trampoline_and_enables_once() {
        static H: Hook<F1> = Hook::new("hkOne", Rva(0x10));
        static H0: Hook<F0> = Hook::new("hkZero", Rva(0x20));
        assert!(H.original().is_none());
        let mut e = FakeEngine::new();
        let r = run(&mut e, &[entry(&H, d1), entry(&H0, d0)]);
        assert_eq!(
            r,
            Report {
                created: 2,
                failed: 0,
                enable: Some(Ok(())),
                attempted: vec![
                    Attempt {
                        name: "hkOne",
                        protective: false,
                        works: true,
                        failed: None
                    },
                    Attempt {
                        name: "hkZero",
                        protective: false,
                        works: true,
                        failed: None
                    },
                ],
            }
        );
        assert_eq!(e.created[0], (0x1010, d1 as F1 as *mut c_void));
        assert_eq!(e.created[1].0, 0x1020);
        assert_eq!((e.enabled, e.tried.len()), (1, 0));
        let orig = H.original().unwrap();
        // SAFETY: the fake trampoline is `real1`, which has signature F1.
        assert_eq!(unsafe { orig(41) }, 42);
    }

    #[test]
    fn an_optional_failure_is_counted_and_the_rest_still_install() {
        static A: Hook<F1> = Hook::new("hkA", Rva(0x10));
        static B: Hook<F1> = Hook::new("hkB", Rva(0x20));
        static C: Hook<F1> = Hook::new("hkC", Rva(0x30));
        let mut e = FakeEngine::new();
        e.fail.push((0x1020, MhStatus(7)));
        let r = run(&mut e, &[entry(&A, d1), entry(&B, d1), entry(&C, d1)]);
        assert_eq!((r.created, r.failed), (2, 1));
        assert_eq!(r.enable, Some(Ok(())));
        assert!(B.original().is_none());
        assert!(C.original().is_some());
        assert!(r.runs("hkA") && r.runs("hkC") && !r.runs("hkB"));
        assert_eq!(r.status("hkB"), Some(MhStatus(7)));
        assert_eq!(r.status("hkA"), None);
    }

    #[test]
    fn every_hook_state_answers_as_pinned() {
        static P: Hook<F1> = Hook::new("hkPinned", Rva(0x10)).protective();
        static C: Hook<F1> = Hook::new("hkPinned", Rva(0x10));
        const FAIL: Option<MhStatus> = Some(MhStatus(7));
        const OFF: Option<MhStatus> = Some(MhStatus(10));
        const T: bool = true;
        const F: bool = false;
        let rows = [
            ((T, T, F), F, (T, T, F, None), OFF),
            ((T, T, T), T, (F, F, T, None), OFF),
            ((T, F, F), F, (F, F, T, FAIL), FAIL),
            ((T, F, T), F, (F, F, T, FAIL), FAIL),
            ((F, T, F), F, (F, T, F, None), OFF),
            ((F, T, T), F, (F, T, F, None), OFF),
            ((F, F, F), F, (F, F, F, FAIL), FAIL),
            ((F, F, T), F, (F, F, F, FAIL), FAIL),
        ];
        for ((protective, created, marked), was, enabled, status_off) in rows {
            let case = format!("protective={protective} created={created} marked={marked}");
            let mut e = FakeEngine::new();
            if !created {
                e.fail.push((0x1010, MhStatus(7)));
            }
            let slot = if protective { &P } else { &C };
            let mut r = run(&mut e, &[entry(slot, d1)]);
            assert_eq!(marked && r.mark_not_live("hkPinned"), was, "{case}");
            let answers = |r: &Report| {
                let not_live: Vec<_> = r.not_live().collect();
                assert_eq!(r.protective_not_live(), not_live.len());
                assert!(not_live.is_empty() || not_live == ["hkPinned"]);
                (
                    r.is_live("hkPinned"),
                    r.runs("hkPinned"),
                    !not_live.is_empty(),
                    r.status("hkPinned"),
                )
            };
            assert_eq!(answers(&r), enabled, "{case}");
            assert!(!r.is_live("hkNeverSeen") && !r.runs("hkNeverSeen"));
            r.enable = Some(Err(MhStatus(10)));
            assert_eq!(answers(&r), (F, F, protective, status_off), "{case}");
            r.enable = None;
            assert_eq!(answers(&r), (F, F, protective, enabled.3), "{case}");
        }
    }

    #[test]
    fn fake_engine_never_sees_gated_off_entry() {
        static SW: Switch = switch("TST-901", Mode::Off);
        static GATE: &[&Switch] = &[&SW];
        static A: Hook<F1> = Hook::new("hkGatedOff", Rva(0x10));
        static B: Hook<F1> = Hook::new("hkPlain", Rva(0x20));
        let mut e = FakeEngine::new();
        let r = run(&mut e, &[entry_gated(&A, d1, GATE), entry(&B, d1)]);
        assert_eq!(e.created.len(), 1);
        assert_eq!(e.created[0].0, 0x1020);
        assert!(A.original().is_none());
        assert_eq!((r.created, r.failed), (1, 0));
        assert!(SW.hook_skipped());
    }

    #[test]
    fn gated_enforce_entry_is_created() {
        static SW: Switch = Switch::new(
            "TST-902",
            crate::protections::Stage::Stable,
            Mode::Enforce,
            crate::protections::Lock::Enforce,
        );
        static GATE: &[&Switch] = &[&SW];
        static A: Hook<F1> = Hook::new("hkGatedOn", Rva(0x10));
        let mut e = FakeEngine::new();
        let r = run(&mut e, &[entry_gated(&A, d1, GATE)]);
        assert_eq!(e.created.len(), 1);
        assert_eq!(r.created, 1);
        assert!(A.original().is_some());
        assert!(!SW.hook_skipped());
    }

    #[test]
    fn a_shared_gate_skips_only_when_every_switch_is_off() {
        static ONE: Switch = switch("TST-904", Mode::Off);
        static TWO: Switch = switch("TST-905", Mode::Observe);
        static BOTH: &[&Switch] = &[&ONE, &TWO];
        static A: Hook<F1> = Hook::new("hkShared", Rva(0x10));
        let mut e = FakeEngine::new();
        let r = run(&mut e, &[entry_gated(&A, d1, BOTH)]);
        assert_eq!(r.created, 1);
        assert!(!ONE.hook_skipped() && !TWO.hook_skipped());
        let _ = TWO.set(Mode::Off);
        let mut e = FakeEngine::new();
        let r = run(&mut e, &[entry_gated(&A, d1, BOTH)]);
        assert_eq!((r.created, e.created.len()), (0, 0));
        assert!(ONE.hook_skipped() && TWO.hook_skipped());
    }

    #[test]
    fn one_failed_protective_create_is_reported_by_name() {
        static P: Hook<F1> = Hook::new("hkNetA", Rva(0x10)).protective();
        static Q: Hook<F1> = Hook::new("hkNetB", Rva(0x20)).protective();
        static C: Hook<F1> = Hook::new("hkCosmeticA", Rva(0x30));
        let mut e = FakeEngine::new();
        e.fail.push((0x1010, MhStatus(7)));
        let r = run(&mut e, &[entry(&P, d1), entry(&Q, d1), entry(&C, d1)]);
        assert_eq!((r.created, r.failed), (2, 1));
        assert_eq!(r.protective_not_live(), 1);
        let s = crate::report::degraded_summary(&r, true, true, true)
            .expect("a protective create failed");
        assert_eq!(s.protective_names(), ["hkNetA"]);
    }

    #[test]
    fn an_interface_method_is_read_from_its_own_slot() {
        type Answer = unsafe extern "system" fn(usize) -> u8;
        unsafe extern "system" fn seven(_: usize) -> u8 {
            7
        }
        let vtable = [0, seven as Answer as usize];
        let object = [vtable.as_ptr() as usize];
        let iface = object.as_ptr() as usize;
        // SAFETY: null, or an object whose vtable has both slots; slot 1 has this signature.
        let method = |iface, index| unsafe { interface_method::<Answer>(iface, index) };
        assert!(method(0, 1).is_none());
        assert!(method(iface, 0).is_none());
        // SAFETY: the stand-in reads nothing.
        assert_eq!(method(iface, 1).map(|f| unsafe { f(iface) }), Some(7));
    }

    #[test]
    fn cosmetic_failure_only_is_not_protective() {
        static P: Hook<F1> = Hook::new("hkNetC", Rva(0x10)).protective();
        static C: Hook<F1> = Hook::new("hkCosmeticB", Rva(0x20));
        let mut e = FakeEngine::new();
        e.fail.push((0x1020, MhStatus(7)));
        let r = run(&mut e, &[entry(&P, d1), entry(&C, d1)]);
        assert_eq!((r.created, r.failed), (1, 1));
        assert_eq!(r.protective_not_live(), 0);
        assert_eq!(crate::report::degraded_summary(&r, true, true, true), None);
    }

    #[test]
    fn enable_all_failure_reports_all_as_disabled() {
        static P: Hook<F1> = Hook::new("hkNetD", Rva(0x10)).protective();
        static C: Hook<F1> = Hook::new("hkCosmeticC", Rva(0x20));
        static Q: Hook<F1> = Hook::new("hkNetE", Rva(0x30)).protective();
        static X: Hook<F1> = Hook::new("hkNetF", Rva(0x40)).protective();
        let mut e = FakeEngine::new();
        e.enable = Err(MhStatus(10));
        e.fail.push((0x1040, MhStatus(7)));
        let r = run(
            &mut e,
            &[entry(&P, d1), entry(&C, d1), entry(&X, d1), entry(&Q, d1)],
        );
        assert_eq!((r.created, r.failed), (3, 1));
        assert_eq!(r.enable, Some(Err(MhStatus(10))));
        assert_eq!(e.tried, [0x1010, 0x1020, 0x1030], "each created hook alone");
        assert_eq!(r.protective_not_live(), 3);
        let s = crate::report::degraded_summary(&r, true, true, true).expect("enable-all failed");
        assert_eq!(s.protective_names(), ["hkNetD", "hkNetF", "hkNetE"]);
    }

    #[test]
    fn game_ptr_gives_no_address_for_an_unknown_build() {
        use contracts::game_build::GameBuild;
        let known = Game {
            base: 0x1000,
            build: Some(GameBuild::September2026),
        };
        let unknown = Game {
            base: 0x1000,
            build: None,
        };
        assert_eq!(
            ptr_on(Some(&known), Rva(0x20)).map(|p| p.as_ptr() as usize),
            Some(0x1020)
        );
        assert_eq!(ptr_on(Some(&unknown), Rva(0x20)), None);
        assert_eq!(ptr_on(None, Rva(0x20)), None);
    }

    #[test]
    fn auth_set_complete_names_each_missing_hook_by_its_bit() {
        assert_eq!(auth_set_complete(|_| true), Ok(()));
        for (i, name) in AUTH_SET.iter().enumerate() {
            let r = auth_set_complete(|n| n != *name);
            assert_eq!(r, Err(MissingHooks(1 << i)), "{name}");
            assert_eq!(MissingHooks(1 << i).count(), 1);
        }
        let all = (1u16 << AUTH_SET.len()) - 1;
        let none = auth_set_complete(|_| false);
        assert_eq!(none, Err(MissingHooks(all)));
        assert_eq!(MissingHooks(all).count() as usize, AUTH_SET.len());
    }

    #[test]
    fn online_extras_missing_counts_only_the_extras() {
        assert_eq!(online_extras_missing(|_| true), 0);
        assert_eq!(
            online_extras_missing(|n| AUTH_SET.contains(&n)),
            ONLINE_EXTRA.len()
        );
        for name in ONLINE_EXTRA {
            assert_eq!(online_extras_missing(|n| n != name), 1, "{name}");
            assert!(!AUTH_SET.contains(&name), "{name}");
        }
        assert_eq!(online_set().count(), AUTH_SET.len() + ONLINE_EXTRA.len());
    }

    #[test]
    fn mark_not_live_takes_a_created_hook_out_of_the_live_set() {
        let mut r = Report::with_protective(1, 1, &[("hkLive", true), ("hkFailed", false)]);
        assert!(r.mark_not_live("hkLive"));
        assert!(!r.is_live("hkLive"));
        assert_eq!(r.not_live().collect::<Vec<_>>(), ["hkLive", "hkFailed"]);
        assert!(!r.mark_not_live("hkLive"));
        assert!(!r.mark_not_live("hkFailed"));
        assert!(!r.mark_not_live("hkNeverSeen"));
        assert_eq!(
            r.created, 1,
            "the hook still exists; only its liveness changes"
        );
    }
}
