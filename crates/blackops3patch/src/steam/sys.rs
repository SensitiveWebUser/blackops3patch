// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};
use core::ptr::NonNull;
use core::sync::atomic::Ordering;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use game_data::{Game, MemoryExt, addr};

use super::replace;
use super::swap::{self, InstallError, Replacement, SLOT_COUNT, SlotWriter};
use super::{chat, dlc, friends, iat, route};
use crate::hooks::FnPtr;
use crate::mem::{self, ProbedMemory};
use crate::net;
use crate::protections::{LiveTelemetry, sites};
use crate::state::{GAME, SETTINGS, STEAM};

fn game() -> Option<&'static Game> {
    GAME.get()
}

fn tick_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = START.get_or_init(Instant::now);
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn original<F: FnPtr>(r: Replacement) -> Option<F> {
    let p = STEAM.originals.get()?.get(r);
    // SAFETY: `p` came from `r.method()`'s slot (order validated), so its signature is `F`.
    unsafe { fn_from_addr(p) }
}

/// # Safety
/// A non-zero `addr` must be a function with `F`'s signature.
unsafe fn fn_from_addr<F: FnPtr>(addr: usize) -> Option<F> {
    let p = NonNull::new(addr as *mut c_void)?;
    // SAFETY: forwarded from this function's contract.
    Some(unsafe { F::from_raw(p) })
}

/// # Safety
/// A non-null `p` must be readable for a `T`: an out-parameter Steam just wrote.
unsafe fn read_or_zero<T: Copy + Default>(p: *const T) -> T {
    // SAFETY: forwarded from this function's contract.
    unsafe { p.as_ref() }.copied().unwrap_or_default()
}

fn slot_addr(vtable: usize, index: usize) -> Option<usize> {
    index.checked_mul(8).and_then(|o| vtable.checked_add(o))
}

fn custom_name() -> *const c_char {
    SETTINGS.name.as_c_ptr()
}

fn iface_and_vtable(global: usize) -> Option<(usize, usize)> {
    let iface = ProbedMemory.ptr(global).ok().filter(|&p| p != 0)?;
    let vtable = ProbedMemory.ptr(iface).ok().filter(|&p| p != 0)?;
    Some((iface, vtable))
}

struct LiveSlots;

impl SlotWriter for LiveSlots {
    fn vtable(&self, global: usize) -> Option<usize> {
        iface_and_vtable(global).map(|(_, vtable)| vtable)
    }

    fn read_slot(&self, vtable: usize, index: usize) -> Option<usize> {
        ProbedMemory.ptr(slot_addr(vtable, index)?).ok()
    }

    fn write_slot(&self, vtable: usize, index: usize, value: usize) -> bool {
        let Some(at) = slot_addr(vtable, index) else {
            return false;
        };
        // SAFETY: `at` is a live vtable entry: one of the slots `validate_order` accepted.
        unsafe { mem::write_slot(at as *mut usize, value, index) }
    }
}

struct LiveLobby;

type ControllingFn = unsafe extern "system" fn(i32) -> u8;
type GetSessionFn = unsafe extern "system" fn(i32) -> usize;
type ClientByNumFn = unsafe extern "system" fn(usize, i32) -> usize;

impl chat::LobbyView for LiveLobby {
    fn controlling_session(&self, module: i32) -> bool {
        // SAFETY: the address table names LobbySession_GetControllingLobbySession(int) -> bool.
        match unsafe {
            crate::hooks::game_fn::<ControllingFn>(
                addr::LOBBY_SESSION_GET_CONTROLLING_LOBBY_SESSION,
            )
        } {
            // SAFETY: game function with this signature, called on the thread polling chat.
            Some(f) => unsafe { f(module) != 0 },
            None => false,
        }
    }

    fn session(&self, lobby_type: i32) -> Option<usize> {
        // SAFETY: the address table names LobbySession_GetSession(LobbyType) -> LobbySession*.
        let f = unsafe { crate::hooks::game_fn::<GetSessionFn>(addr::LOBBY_SESSION_GET_SESSION) }?;
        // SAFETY: as above.
        let s = unsafe { f(lobby_type) };
        (s != 0).then_some(s)
    }

    fn client_xuid(&self, session: usize, n: i32) -> Option<u64> {
        // SAFETY: the address table names LobbySession_GetClientByClientNum with this signature.
        let f = unsafe {
            crate::hooks::game_fn::<ClientByNumFn>(addr::LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM)
        }?;
        // SAFETY: `session` is the non-null session the game just returned.
        let client = unsafe { f(session, n) };
        replace::client_xuid(&ProbedMemory, client)
    }
}

struct LiveFriends {
    iface: usize,
    vtable: usize,
}

type FriendCountFn = unsafe extern "system" fn(usize, i32) -> i32;
type FriendByIndexFn = unsafe extern "system" fn(usize, *mut u64, i32, i32) -> *mut u64;

impl LiveFriends {
    fn slot<F: FnPtr>(&self, index: usize) -> Option<F> {
        let p = LiveSlots.read_slot(self.vtable, index)?;
        // SAFETY: slots 3 and 4 of ISteamFriends are GetFriendCount and GetFriendByIndex.
        unsafe { fn_from_addr(p) }
    }
}

impl friends::FriendsApi for LiveFriends {
    fn count(&self) -> i32 {
        match self.slot::<FriendCountFn>(game_data::steam::FRIENDS_GET_COUNT) {
            // SAFETY: Steam's GetFriendCount on its own interface.
            Some(f) => unsafe { f(self.iface, friends::FRIEND_FLAG_IMMEDIATE) },
            None => -1,
        }
    }

    fn by_index(&self, i: i32) -> u64 {
        let mut out = 0u64;
        if let Some(f) = self.slot::<FriendByIndexFn>(game_data::steam::FRIENDS_GET_BY_INDEX) {
            // SAFETY: Steam writes one CSteamID (8 bytes) through the hidden result pointer.
            unsafe { f(self.iface, &mut out, i, friends::FRIEND_FLAG_IMMEDIATE) };
        }
        out
    }
}

struct LiveFriendsEnv;

impl friends::FriendsEnv for LiveFriendsEnv {
    type Api = LiveFriends;

    fn tick_ms(&self) -> u64 {
        tick_ms()
    }

    fn ui_level_running(&self) -> bool {
        game().is_some_and(
            |g| matches!(ProbedMemory.u8(g.addr(addr::S_RUNNING_UI_LEVEL)), Ok(b) if b != 0),
        )
    }

    fn api(&self) -> Option<LiveFriends> {
        let (iface, vtable) = iface_and_vtable(game()?.addr(addr::STEAM_FRIENDS_IFACE))?;
        Some(LiveFriends { iface, vtable })
    }
}

struct LiveContentFs;

impl dlc::ContentFs for LiveContentFs {
    fn exe_dir(&self) -> Option<PathBuf> {
        crate::paths::exe_dir().map(Path::to_path_buf)
    }

    fn is_regular_file(&self, path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|m| m.is_file())
    }
}

struct LiveIat;

impl iat::IatMemory for LiveIat {
    fn read(&self, slot: usize) -> usize {
        // SAFETY: `slot` is an aligned, readable IAT entry of the mapped game image.
        unsafe { core::ptr::read_volatile(slot as *const usize) }
    }

    fn protect_rw(&self, slot: usize) -> Option<u32> {
        let mut old = 0u32;
        // SAFETY: VirtualProtect on 8 bytes of our own process; `old` is a valid out pointer.
        let ok = unsafe {
            windows_sys::Win32::System::Memory::VirtualProtect(
                slot as *const c_void,
                8,
                windows_sys::Win32::System::Memory::PAGE_READWRITE,
                &mut old,
            )
        };
        (ok != 0).then_some(old)
    }

    fn write(&self, slot: usize, value: usize) {
        // SAFETY: the page was just made writable by `protect_rw`; the slot is pointer-aligned.
        unsafe { core::ptr::write_volatile(slot as *mut usize, value) }
    }

    fn restore(&self, slot: usize, old: u32) {
        let mut ignored = 0u32;
        // SAFETY: as in `protect_rw`. The result is ignored.
        unsafe {
            windows_sys::Win32::System::Memory::VirtualProtect(
                slot as *const c_void,
                8,
                old,
                &mut ignored,
            )
        };
    }
}

pub fn friends_known() -> Option<usize> {
    STEAM.friends.known()
}

/// Reads the list as it is and never asks Steam, so any thread may call it.
pub fn is_listed_friend(xuid: u64) -> bool {
    STEAM.friends.contains(xuid)
}

pub fn in_menus() -> bool {
    friends::FriendsEnv::ui_level_running(&LiveFriendsEnv)
}

pub fn is_friend(xuid: u64) -> bool {
    STEAM.friends.is_friend(xuid, &LiveFriendsEnv)
}

/// Whether the replacements are in; the IAT hook is separate ([`install_iat`]). A null Steam
/// interface deliberately faults, so the process never runs on with the swaps silently missing.
pub fn install(game: &Game) -> bool {
    match swap::install_swaps(
        game_data::steam::SWAP_ORDER,
        &replacements(),
        &STEAM.originals,
        game,
        &LiveSlots,
    ) {
        Ok(()) => true,
        Err(InstallError::Order(e)) => {
            logging::error!("steam: swap table does not match the replacements ({e:?})");
            false
        }
        Err(InstallError::InterfaceNull(r)) => {
            logging::error!("steam: interface for {r:?} is null - Steam is not initialised");
            mem::raise_access_violation("steam: null interface at install")
        }
    }
}

fn replacements() -> [usize; SLOT_COUNT] {
    [
        get_persona_name as PersonaNameFn as usize,
        get_friend_persona_name as FriendPersonaNameFn as usize,
        b_is_dlc_installed as AppBoolFn as usize,
        b_is_subscribed_app as AppBoolFn as usize,
        b_is_vac_banned as VacFn as usize,
        get_dlc_download_progress as DownloadProgressFn as usize,
        get_lobby_chat_entry as ChatEntryFn as usize,
        create_lobby as CreateLobbyFn as usize,
        read_p2p_packet as ReadP2PFn as usize,
        accept_p2p_session as AcceptP2PFn as usize,
    ]
}

type ProcessorFeatureFn = unsafe extern "system" fn(u32) -> i32;

pub fn install_iat(game: &Game) -> bool {
    let image = game_data::MappedImage {
        mem: &ProbedMemory,
        base: game.base,
    };
    let slot = pe::Pe::parse(&image, pe::Layout::Mapped)
        .ok()
        .and_then(|p| p.iat_slot(iat::FUNCTION).ok().flatten())
        .and_then(|rva| game.base.checked_add(rva as usize));
    let Some(slot) = slot else {
        return false;
    };
    STEAM
        .iat_original
        .store(iat::IatMemory::read(&LiveIat, slot), Ordering::Release);
    let hook = is_processor_feature_present as ProcessorFeatureFn as usize;
    let prev = iat::detour_iat_ptr(Some(slot), hook, &LiveIat);
    if prev == 0 {
        STEAM.iat_original.store(0, Ordering::Release);
        return false;
    }
    STEAM.iat_original.store(prev, Ordering::Release);
    true
}

/// Feature 23 (`PF_FASTFAIL_AVAILABLE`) faults into the crash path; everything else is forwarded.
unsafe extern "system" fn is_processor_feature_present(feature: u32) -> i32 {
    if iat::must_fault(feature) {
        mem::raise_access_violation("IsProcessorFeaturePresent(PF_FASTFAIL_AVAILABLE)");
    }
    let p = STEAM.iat_original.load(Ordering::Acquire);
    let Some(p) = NonNull::new(p as *mut c_void) else {
        return 0;
    };
    // SAFETY: `p` is the value the game's IAT held for IsProcessorFeaturePresent.
    let f = unsafe { ProcessorFeatureFn::from_raw(p) };
    // SAFETY: calling the real IsProcessorFeaturePresent.
    unsafe { f(feature) }
}

type PersonaNameFn = unsafe extern "system" fn(usize) -> *const c_char;
type FriendPersonaNameFn = unsafe extern "system" fn(usize, u64) -> *const c_char;
type AppBoolFn = unsafe extern "system" fn(usize, u32) -> u8;
type VacFn = unsafe extern "system" fn(usize) -> u8;
type DownloadProgressFn = unsafe extern "system" fn(usize, u32, *mut u64, *mut u64) -> u8;
type ChatEntryFn =
    unsafe extern "system" fn(usize, u64, i32, *mut u64, *mut u8, i32, *mut i32) -> i32;
type CreateLobbyFn = unsafe extern "system" fn(usize, i32, i32) -> u64;
type ReadP2PFn = unsafe extern "system" fn(usize, *mut u8, u32, *mut u32, *mut u64, i32) -> u8;
type AcceptP2PFn = unsafe extern "system" fn(usize, u64) -> u8;
type P2PSessionStateFn = unsafe extern "system" fn(usize, u64, *mut SessionState) -> u8;
type IsP2PAvailableFn = unsafe extern "system" fn(usize, *mut u32, i32) -> u8;

unsafe extern "system" fn get_persona_name(_this: usize) -> *const c_char {
    custom_name()
}

unsafe extern "system" fn get_friend_persona_name(this: usize, xuid: u64) -> *const c_char {
    let local =
        game().and_then(|g| replace::local_xuid(&ProbedMemory, g.addr(addr::S_PLAYER_DATA_PTR)));
    if replace::is_local_player(xuid, local) {
        return custom_name();
    }
    match original::<FriendPersonaNameFn>(Replacement::FriendPersonaName) {
        // SAFETY: Steam's GetFriendPersonaName with the caller's own arguments.
        Some(f) => unsafe { f(this, xuid) },
        None => custom_name(),
    }
}

unsafe extern "system" fn b_is_dlc_installed(this: usize, appid: u32) -> u8 {
    let steam = || match original::<AppBoolFn>(Replacement::DlcInstalled) {
        // SAFETY: Steam's BIsDlcInstalled with the caller's own arguments.
        Some(f) => unsafe { f(this, appid) != 0 },
        None => false,
    };
    u8::from(dlc::dlc_installed(
        &STEAM.dlc,
        appid as i32,
        steam,
        &LiveContentFs,
    ))
}

unsafe extern "system" fn b_is_subscribed_app(this: usize, appid: u32) -> u8 {
    let steam = || match original::<AppBoolFn>(Replacement::SubscribedApp) {
        // SAFETY: Steam's BIsSubscribedApp with the caller's own arguments.
        Some(f) => unsafe { f(this, appid) != 0 },
        None => false,
    };
    u8::from(dlc::subscribed_app(&STEAM.dlc, appid as i32, steam))
}

unsafe extern "system" fn b_is_vac_banned(_this: usize) -> u8 {
    0
}

unsafe extern "system" fn get_dlc_download_progress(
    this: usize,
    appid: u32,
    downloaded: *mut u64,
    total: *mut u64,
) -> u8 {
    if downloaded.is_null() || total.is_null() {
        return 0;
    }
    let write_out = |d: u64, t: u64| {
        // SAFETY: both pointers are the caller's non-null writable locals; unaligned writes.
        unsafe {
            downloaded.write_unaligned(d);
            total.write_unaligned(t);
        }
    };
    let steam = || {
        let (none, unknown) = (0, 0);
        write_out(none, unknown);
        let f = original::<DownloadProgressFn>(Replacement::DlcDownloadProgress)?;
        // SAFETY: Steam's GetDlcDownloadProgress with the caller's own arguments and outputs.
        if unsafe { f(this, appid, downloaded, total) } == 0 {
            return None;
        }
        // SAFETY: Steam returned true, so it wrote both non-null outputs.
        Some(unsafe { (downloaded.read_unaligned(), total.read_unaligned()) })
    };
    let ret = dlc::download_progress(&STEAM.dlc, appid as i32, tick_ms, write_out, steam);
    u8::from(ret)
}

unsafe extern "system" fn get_lobby_chat_entry(
    this: usize,
    lobby: u64,
    chat_id: i32,
    sender: *mut u64,
    data: *mut u8,
    cub: i32,
    entry_type: *mut i32,
) -> i32 {
    let Some(f) = original::<ChatEntryFn>(Replacement::LobbyChatEntry) else {
        return 0;
    };
    // SAFETY: Steam's GetLobbyChatEntry with the caller's own arguments.
    let result = unsafe { f(this, lobby, chat_id, sender, data, cub, entry_type) };

    if sender.is_null() {
        return 0;
    }
    // SAFETY: non-null CSteamID out-parameter Steam just wrote.
    let sender = unsafe { *sender };

    // SAFETY: null, or the EChatEntryType out-parameter Steam just wrote.
    let ty = unsafe { read_or_zero(entry_type) };
    let cap = if data.is_null() {
        0
    } else {
        usize::try_from(cub).unwrap_or(0)
    };
    let mut buf = RawChat {
        data,
        cap,
        filled: usize::try_from(result).unwrap_or(0).min(cap),
    };
    chat::filter_chat_entry(
        result,
        sender,
        &LiveLobby,
        &mut buf,
        cub,
        ty,
        |i| sites::lobby_chat_entry(i, &LiveTelemetry),
        &LiveTelemetry,
    )
}

struct RawChat {
    data: *mut u8,
    cap: usize,
    filled: usize,
}

impl chat::ChatBuffer for RawChat {
    fn capacity(&self) -> usize {
        self.cap
    }

    fn written(&mut self, n: usize) -> &mut [u8] {
        let n = n.min(self.filled);
        if self.data.is_null() || n == 0 {
            return &mut [];
        }
        // SAFETY: the caller's `cap`-byte buffer, ours until we return; Steam wrote `n <= filled`.
        unsafe { core::slice::from_raw_parts_mut(self.data, n) }
    }

    fn terminate(&mut self, i: usize) {
        if self.data.is_null() || i >= self.cap {
            return;
        }
        // SAFETY: `i < cap`, inside the caller's buffer; a raw store never reads it.
        unsafe { self.data.add(i).write(0) }
    }
}

unsafe extern "system" fn create_lobby(this: usize, lobby_type: i32, max_members: i32) -> u64 {
    replace::report_create_lobby(lobby_type, &LiveTelemetry);
    match original::<CreateLobbyFn>(Replacement::CreateLobby) {
        // SAFETY: Steam's CreateLobby; only the lobby type is replaced.
        Some(f) => unsafe { f(this, replace::create_lobby_type(lobby_type), max_members) },
        None => 0,
    }
}

unsafe extern "system" fn read_p2p_packet(
    this: usize,
    dest: *mut u8,
    cap: u32,
    msg_size: *mut u32,
    remote: *mut u64,
    channel: i32,
) -> u8 {
    let Some(read) = original::<ReadP2PFn>(Replacement::ReadP2PPacket) else {
        return 0;
    };
    let mut q = LivePeerQueue {
        read,
        this,
        dest,
        cap,
        msg_size,
        remote,
        channel,
    };
    let got = net::p2p::read_admitted(&mut q, cap);
    if got && logging::enabled() {
        // SAFETY: null, or the out-parameter Steam just wrote.
        note_route(this, unsafe { read_or_zero(remote) });
    }
    u8::from(got)
}

// NET-057: Connections from players who are not friends or in your lobby.
unsafe extern "system" fn accept_p2p_session(this: usize, xuid: u64) -> u8 {
    if !net::admission::accept_session_live(xuid) {
        return 0;
    }
    match original::<AcceptP2PFn>(Replacement::AcceptP2PSession) {
        // SAFETY: Steam's AcceptP2PSessionWithUser with the caller's own arguments.
        Some(f) => unsafe { f(this, xuid) },
        None => 0,
    }
}

#[repr(C, align(8))]
struct SessionState([u8; game_data::steam::p2p_session_state::SIZE]);

/// Logs whether Steam reaches a peer directly or through a relay, when that changes.
fn note_route(this: usize, xuid: u64) {
    use game_data::steam::{NETWORKING_GET_P2P_SESSION_STATE, p2p_session_state as state};
    static ROUTES: route::Routes = route::Routes::new();
    if this == 0 || !ROUTES.due(xuid, tick_ms()) {
        return;
    }
    // SAFETY: word 0 of the live `ISteamNetworking*` the game called through is its vtable.
    let vtable = unsafe { (this as *const usize).read() };
    let Some(slot) = slot_addr(vtable, NETWORKING_GET_P2P_SESSION_STATE) else {
        return;
    };
    // SAFETY: slot 6 of that vtable is GetP2PSessionState.
    let Some(f) = (unsafe { fn_from_addr::<P2PSessionStateFn>((slot as *const usize).read()) })
    else {
        return;
    };
    let mut s = SessionState([0; state::SIZE]);
    // SAFETY: a local out-parameter of the size Steam writes.
    let known = unsafe { f(this, xuid, &mut s) } != 0 && s.0[state::CONNECTION_ACTIVE] != 0;
    if known && let Some(r) = ROUTES.changed(xuid, s.0[state::USING_RELAY] != 0) {
        logging::debug!("connection: {} is {r}", net::auth::story::nick_for(xuid));
    }
}

struct LivePeerQueue {
    read: ReadP2PFn,
    this: usize,
    dest: *mut u8,
    cap: u32,
    msg_size: *mut u32,
    remote: *mut u64,
    channel: i32,
}

impl net::p2p::PeerQueue for LivePeerQueue {
    fn read(&mut self) -> Option<u32> {
        // SAFETY: Steam's ReadP2PPacket with the caller's own arguments; it dequeues the packet.
        let read = unsafe {
            (self.read)(
                self.this,
                self.dest,
                self.cap,
                self.msg_size,
                self.remote,
                self.channel,
            )
        };
        if read == 0 {
            return None;
        }
        // SAFETY: null, or the out-parameter Steam just wrote.
        Some(unsafe { self.msg_size.as_ref() }.map_or(u32::MAX, |size| *size))
    }

    fn verdict(&mut self) -> net::P2pVerdict {
        // SAFETY: null, or the out-parameter Steam just wrote.
        let size = unsafe { read_or_zero(self.msg_size) };
        let data: &[u8] = if self.dest.is_null() {
            &[]
        } else {
            // SAFETY: the caller's `cubDest`-byte buffer, of which Steam wrote `*msgSize`.
            unsafe { core::slice::from_raw_parts(self.dest, self.cap.min(size) as usize) }
        };
        // SAFETY: null, or the out-parameter Steam just wrote.
        let xuid = unsafe { read_or_zero(self.remote) };
        classify_peer_packet(data, size, xuid)
    }

    fn next_size(&mut self) -> Option<u32> {
        if self.this == 0 {
            return None;
        }
        // SAFETY: word 0 of the live `ISteamNetworking*` the game called through is its vtable.
        let vtable = unsafe { (self.this as *const usize).read() };
        let slot = slot_addr(vtable, game_data::steam::NETWORKING_IS_P2P_PACKET_AVAILABLE)?;
        // SAFETY: slot 1 of that vtable is IsP2PPacketAvailable.
        let f = unsafe { fn_from_addr::<IsP2PAvailableFn>((slot as *const usize).read()) }?;
        let mut size = 0u32;
        // SAFETY: a local out-parameter and the caller's channel.
        (unsafe { f(self.this, &mut size, self.channel) } != 0).then_some(size)
    }
}

/// Drop filter for a packet Steam already dequeued; shared by the client `ReadP2PPacket`
/// replacement and the game server's P2P pump.
pub fn classify_peer_packet(data: &[u8], size: u32, xuid: u64) -> net::P2pVerdict {
    if let Some(v) = net::p2p::degraded_verdict(crate::net::auth::mode()) {
        return v;
    }
    let friends_only = SETTINGS.friends_gate();
    net::p2p::classify_and_report_p2p(
        data,
        size,
        friends_only,
        || {
            use net::admission::{LOBBY_MESSAGE, LivePeers, admitted};
            admitted(xuid, LOBBY_MESSAGE, &mut LivePeers::default()).is_some()
        },
        |i| sites::read_p2p_packet(i, &LiveTelemetry),
        &LiveTelemetry,
    )
}
