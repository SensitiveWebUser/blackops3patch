// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};
use core::sync::atomic::Ordering;
use std::path::{Path, PathBuf};

use game_data::steam::{IsP2pPacketAvailableFn, ReadP2pPacketFn};
use game_data::{Game, MemoryExt, addr};

use super::replace;
use super::swap::{self, InstallError, Replacement, SLOT_COUNT, SlotWriter};
use super::{chat, dlc, friends, iat, route};
use crate::hooks::{FnPtr, fn_at, interface_method};
use crate::mem::{self, ProbedMemory};
use crate::net;
use crate::net::carried_member::joined_session;
use crate::net::live::now_ms;
use crate::net::p2p::{PeerPacket, classify_peer_live};
use crate::protections::{LiveTelemetry, sites};
use crate::state::{GAME, SETTINGS, STEAM};

fn game() -> Option<&'static Game> {
    GAME.get()
}

/// # Safety
/// `F` must be the signature of `r`'s Steam method.
unsafe fn original<F: FnPtr>(r: Replacement) -> Option<F> {
    let p = STEAM.originals.get()?.get(r);
    // SAFETY: `p` came from `r.method()`'s slot (order validated), whose signature is `F`.
    unsafe { fn_at(p) }
}

/// # Safety
/// A non-null `p` must be readable for a `T`: an out-parameter of the caller.
unsafe fn read_or_zero<T: Copy + Default>(p: *const T) -> T {
    // SAFETY: null, or readable for a `T`, as the caller guarantees.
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

    fn write_slot(&self, vtable: usize, index: usize, value: usize) {
        let Some(at) = slot_addr(vtable, index) else {
            return;
        };
        // SAFETY: `at` is a live vtable entry: one of the slots `validate_order` accepted.
        unsafe { mem::write_slot(at as *mut usize, value, index) }
    }
}

struct LiveLobby;

type ControllingFn = unsafe extern "system" fn(i32) -> u8;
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
        Some(joined_session(lobby_type)).filter(|s| *s != 0)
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

type FriendCountFn = unsafe extern "system" fn(usize, i32) -> i32;
type FriendByIndexFn = unsafe extern "system" fn(usize, *mut u64, i32, i32) -> *mut u64;

struct LiveFriends {
    iface: usize,
    count: Option<FriendCountFn>,
    by_index: Option<FriendByIndexFn>,
}

impl friends::FriendsApi for LiveFriends {
    fn count(&self) -> i32 {
        match self.count {
            // SAFETY: Steam's GetFriendCount on its own interface.
            Some(f) => unsafe { f(self.iface, friends::FRIEND_FLAG_IMMEDIATE) },
            None => -1,
        }
    }

    fn by_index(&self, i: i32) -> u64 {
        let mut out = 0u64;
        if let Some(f) = self.by_index {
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
        now_ms()
    }

    fn ui_level_running(&self) -> bool {
        let Some(level) = game().map(|g| g.addr(addr::S_RUNNING_UI_LEVEL) as *const u8) else {
            return false;
        };
        // SAFETY: a one-byte global of the mapped game image, which stays mapped.
        unsafe { level.read_volatile() != 0 }
    }

    fn api(&self) -> Option<LiveFriends> {
        let (iface, vtable) = iface_and_vtable(game()?.addr(addr::STEAM_FRIENDS_IFACE))?;
        let slot = |index| LiveSlots.read_slot(vtable, index).unwrap_or(0);
        Some(LiveFriends {
            iface,
            // SAFETY: this slot of ISteamFriends is GetFriendCount.
            count: unsafe { fn_at(slot(game_data::steam::FRIENDS_GET_COUNT)) },
            // SAFETY: this slot of ISteamFriends is GetFriendByIndex.
            by_index: unsafe { fn_at(slot(game_data::steam::FRIENDS_GET_BY_INDEX)) },
        })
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
        let rw = windows_sys::Win32::System::Memory::PAGE_READWRITE;
        // SAFETY: `slot` is an IAT entry of this process.
        unsafe { crate::mem::protect(slot as *const c_void, 8, rw) }
    }

    fn write(&self, slot: usize, value: usize) {
        // SAFETY: the page was just made writable by `protect_rw`; the slot is pointer-aligned.
        unsafe { core::ptr::write_volatile(slot as *mut usize, value) }
    }

    fn restore(&self, slot: usize, old: u32) {
        // SAFETY: `slot` is an IAT entry of this process.
        unsafe { crate::mem::protect(slot as *const c_void, 8, old) };
    }
}

pub fn friends_known() -> Option<usize> {
    STEAM.friends.known()
}

/// Reads the list as it is; must never ask Steam. Any thread may call it.
pub fn is_listed_friend(xuid: u64) -> bool {
    STEAM.friends.contains(xuid)
}

pub fn in_menus() -> bool {
    friends::FriendsEnv::ui_level_running(&LiveFriendsEnv)
}

pub fn is_friend(xuid: u64) -> bool {
    STEAM.friends.is_friend(xuid, &LiveFriendsEnv)
}

/// False when the swap table does not match. A null Steam interface must fault, never return.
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
            mem::raise_access_violation()
        }
    }
}

fn replacements() -> [usize; SLOT_COUNT] {
    Replacement::ORDER.map(|r| match r {
        Replacement::PersonaName => get_persona_name as PersonaNameFn as usize,
        Replacement::FriendPersonaName => get_friend_persona_name as FriendPersonaNameFn as usize,
        Replacement::DlcInstalled => b_is_dlc_installed as AppBoolFn as usize,
        Replacement::SubscribedApp => b_is_subscribed_app as AppBoolFn as usize,
        Replacement::VacBanned => b_is_vac_banned as VacFn as usize,
        Replacement::DlcDownloadProgress => {
            get_dlc_download_progress as DownloadProgressFn as usize
        }
        Replacement::LobbyChatEntry => get_lobby_chat_entry as ChatEntryFn as usize,
        Replacement::CreateLobby => create_lobby as CreateLobbyFn as usize,
        Replacement::ReadP2PPacket => read_p2p_packet as ReadP2pPacketFn as usize,
        Replacement::AcceptP2PSession => accept_p2p_session as AcceptP2PFn as usize,
    })
}

type ProcessorFeatureFn = unsafe extern "system" fn(u32) -> i32;

pub fn install_iat(game: &Game) -> bool {
    let slot = pe::Pe::parse(&mem::image_at(game.base), pe::Layout::Mapped)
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
    let Some(prev) = iat::detour_iat_ptr(slot, hook, &LiveIat) else {
        STEAM.iat_original.store(0, Ordering::Release);
        return false;
    };
    STEAM.iat_original.store(prev, Ordering::Release);
    true
}

/// Feature 23 (`PF_FASTFAIL_AVAILABLE`) faults into the crash path; everything else is forwarded.
unsafe extern "system" fn is_processor_feature_present(feature: u32) -> i32 {
    if iat::must_fault(feature) {
        mem::raise_access_violation();
    }
    let p = STEAM.iat_original.load(Ordering::Acquire);
    // SAFETY: 0, or the value the game's IAT held for IsProcessorFeaturePresent.
    match unsafe { fn_at::<ProcessorFeatureFn>(p) } {
        // SAFETY: `f` is the real IsProcessorFeaturePresent, which accepts any feature number.
        Some(f) => unsafe { f(feature) },
        None => 0,
    }
}

type PersonaNameFn = unsafe extern "system" fn(usize) -> *const c_char;
type FriendPersonaNameFn = unsafe extern "system" fn(usize, u64) -> *const c_char;
type AppBoolFn = unsafe extern "system" fn(usize, u32) -> u8;
type VacFn = unsafe extern "system" fn(usize) -> u8;
type DownloadProgressFn = unsafe extern "system" fn(usize, u32, *mut u64, *mut u64) -> u8;
type ChatEntryFn =
    unsafe extern "system" fn(usize, u64, i32, *mut u64, *mut u8, i32, *mut i32) -> i32;
type CreateLobbyFn = unsafe extern "system" fn(usize, i32, i32) -> u64;
type AcceptP2PFn = unsafe extern "system" fn(usize, u64) -> u8;
type P2PSessionStateFn = unsafe extern "system" fn(usize, u64, *mut SessionState) -> u8;

unsafe extern "system" fn get_persona_name(_this: usize) -> *const c_char {
    custom_name()
}

unsafe extern "system" fn get_friend_persona_name(this: usize, xuid: u64) -> *const c_char {
    if replace::is_local_player(xuid, net::live::local_xuid()) {
        return custom_name();
    }
    // SAFETY: the type is GetFriendPersonaName's.
    match unsafe { original::<FriendPersonaNameFn>(Replacement::FriendPersonaName) } {
        // SAFETY: Steam's GetFriendPersonaName with the caller's own arguments.
        Some(f) => unsafe { f(this, xuid) },
        None => custom_name(),
    }
}

/// What Steam's own method `f` says about `appid`; no when that method is not known.
fn steam_says(f: Option<AppBoolFn>, this: usize, appid: u32) -> bool {
    // SAFETY: Steam's BIsDlcInstalled or BIsSubscribedApp, with the caller's own arguments.
    f.is_some_and(|f| unsafe { f(this, appid) } != 0)
}

unsafe extern "system" fn b_is_dlc_installed(this: usize, appid: u32) -> u8 {
    let steam = || {
        // SAFETY: the type is BIsDlcInstalled's.
        let f = unsafe { original(Replacement::DlcInstalled) };
        steam_says(f, this, appid)
    };
    u8::from(dlc::dlc_installed(
        &STEAM.dlc,
        appid as i32,
        now_ms,
        steam,
        &LiveContentFs,
    ))
}

unsafe extern "system" fn b_is_subscribed_app(this: usize, appid: u32) -> u8 {
    let steam = || {
        // SAFETY: the type is BIsSubscribedApp's.
        let f = unsafe { original(Replacement::SubscribedApp) };
        steam_says(f, this, appid)
    };
    u8::from(dlc::subscribed_app(&STEAM.dlc, appid as i32, now_ms, steam))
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
        // SAFETY: the type is GetDlcDownloadProgress's.
        let f = unsafe { original::<DownloadProgressFn>(Replacement::DlcDownloadProgress) }?;
        // SAFETY: Steam's GetDlcDownloadProgress with the caller's own arguments and outputs.
        if unsafe { f(this, appid, downloaded, total) } == 0 {
            return None;
        }
        // SAFETY: Steam returned true, so it wrote both non-null outputs.
        Some(unsafe { (downloaded.read_unaligned(), total.read_unaligned()) })
    };
    let ret = dlc::download_progress(&STEAM.dlc, appid as i32, now_ms, write_out, steam);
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
    // SAFETY: the type is GetLobbyChatEntry's.
    let Some(f) = (unsafe { original::<ChatEntryFn>(Replacement::LobbyChatEntry) }) else {
        return 0;
    };
    // SAFETY: Steam's GetLobbyChatEntry with the caller's own arguments.
    let result = unsafe { f(this, lobby, chat_id, sender, data, cub, entry_type) };

    if sender.is_null() {
        return 0;
    }
    // SAFETY: the caller's own non-null CSteamID variable, readable whether or not Steam wrote it.
    let sender = unsafe { *sender };

    // SAFETY: null, or the caller's own EChatEntryType variable, readable either way.
    let ty = unsafe { read_or_zero(entry_type) };
    // SAFETY: the caller's `cub`-byte buffer, of which Steam wrote `result` bytes.
    let mut buf = unsafe { RawChat::new(data, cub, result) };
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

impl RawChat {
    /// # Safety
    /// `data` must be null or a writable buffer of `cub` bytes whose first `result` are written.
    unsafe fn new(data: *mut u8, cub: i32, result: i32) -> Self {
        let cap = if data.is_null() {
            0
        } else {
            usize::try_from(cub).unwrap_or(0)
        };
        Self {
            data,
            cap,
            filled: usize::try_from(result).unwrap_or(0).min(cap),
        }
    }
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
    // SAFETY: the type is CreateLobby's.
    match unsafe { original::<CreateLobbyFn>(Replacement::CreateLobby) } {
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
    // SAFETY: the type is ReadP2PPacket's.
    let Some(read) = (unsafe { original::<ReadP2pPacketFn>(Replacement::ReadP2PPacket) }) else {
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
    // SAFETY: the type is AcceptP2PSessionWithUser's.
    match unsafe { original::<AcceptP2PFn>(Replacement::AcceptP2PSession) } {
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
    if this == 0 || !ROUTES.due(xuid, now_ms()) {
        return;
    }
    // SAFETY: `this` is the live `ISteamNetworking*` the game called; the slot is GetP2PSessionState.
    let f =
        unsafe { interface_method::<P2PSessionStateFn>(this, NETWORKING_GET_P2P_SESSION_STATE) };
    let Some(f) = f else {
        return;
    };
    let mut s = SessionState([0; state::SIZE]);
    // SAFETY: a local out-parameter of the size Steam writes.
    let known = unsafe { f(this, xuid, &mut s) } != 0 && s.0[state::CONNECTION_ACTIVE] != 0;
    if !known {
        return;
    }
    let nick = net::auth::story::nick_for(xuid);
    if let Some(r) = ROUTES.changed(xuid, nick, s.0[state::USING_RELAY] != 0) {
        logging::debug!("connection: {nick} is {r}");
    }
}

/// # Safety
/// `dest` must be null or a buffer of `cap` bytes whose first `size` are written and do not change.
unsafe fn received<'a>(dest: *const u8, cap: u32, size: u32) -> &'a [u8] {
    if dest.is_null() {
        return &[];
    }
    // SAFETY: inside the buffer and written, as the caller guarantees.
    unsafe { core::slice::from_raw_parts(dest, cap.min(size) as usize) }
}

struct LivePeerQueue {
    read: ReadP2pPacketFn,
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
        // SAFETY: the caller's `cubDest`-byte buffer, of which Steam wrote `*msgSize`.
        let data = unsafe { received(self.dest, self.cap, size) };
        // SAFETY: null, or the out-parameter Steam just wrote.
        let xuid = unsafe { read_or_zero(self.remote) };
        classify_peer_live(&PeerPacket { data, size, xuid })
    }

    fn next_size(&mut self) -> Option<u32> {
        let index = game_data::steam::NETWORKING_IS_P2P_PACKET_AVAILABLE;
        // SAFETY: null, or the live `ISteamNetworking*` the game called; the slot matches the type.
        let f = unsafe { interface_method::<IsP2pPacketAvailableFn>(self.this, index) }?;
        let mut size = 0u32;
        // SAFETY: a local out-parameter and the caller's channel.
        (unsafe { f(self.this, &mut size, self.channel) } != 0).then_some(size)
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};

    use super::*;

    const STRANGER: u64 = 0x0110_0001_0000_0042;
    const TEXT: &[u8; 4] = b"%n^1";

    static READS: AtomicU32 = AtomicU32::new(0);
    static ACCEPTED: AtomicU32 = AtomicU32::new(0);
    static LOBBY_TYPE: AtomicI32 = AtomicI32::new(-1);
    static LOBBY_MEMBERS: AtomicI32 = AtomicI32::new(-1);

    unsafe extern "system" fn steam_read(
        _: usize,
        dest: *mut u8,
        _: u32,
        size: *mut u32,
        remote: *mut u64,
        _: i32,
    ) -> u8 {
        READS.fetch_add(1, Relaxed);
        // SAFETY: each pointer is null or the test's own variable or buffer.
        unsafe {
            dest.copy_from_nonoverlapping(TEXT.as_ptr(), TEXT.len());
            if let Some(size) = size.as_mut() {
                *size = TEXT.len() as u32;
            }
            if let Some(remote) = remote.as_mut() {
                *remote = STRANGER;
            }
        }
        1
    }

    unsafe extern "system" fn steam_accept(_: usize, _: u64) -> u8 {
        ACCEPTED.fetch_add(1, Relaxed);
        1
    }

    unsafe extern "system" fn steam_create(_: usize, lobby_type: i32, members: i32) -> u64 {
        LOBBY_TYPE.store(lobby_type, Relaxed);
        LOBBY_MEMBERS.store(members, Relaxed);
        7
    }

    unsafe extern "system" fn steam_chat(
        _: usize,
        _: u64,
        _: i32,
        sender: *mut u64,
        data: *mut u8,
        _: i32,
        _: *mut i32,
    ) -> i32 {
        // SAFETY: `sender` is null or the test's own variable; `data` is its buffer.
        unsafe {
            if let Some(sender) = sender.as_mut() {
                *sender = STRANGER;
            }
            data.copy_from_nonoverlapping(TEXT.as_ptr(), TEXT.len());
        }
        TEXT.len() as i32
    }

    struct StandIns;

    impl SlotWriter for StandIns {
        fn vtable(&self, global: usize) -> Option<usize> {
            Some(global)
        }

        fn read_slot(&self, vtable: usize, index: usize) -> Option<usize> {
            let here =
                |s: &game_data::steam::Slot| s.iface.0 as usize == vtable && s.index == index;
            let k = game_data::steam::SWAP_ORDER.iter().position(here)?;
            match Replacement::ORDER[k] {
                Replacement::ReadP2PPacket => Some(steam_read as ReadP2pPacketFn as usize),
                Replacement::AcceptP2PSession => Some(steam_accept as AcceptP2PFn as usize),
                Replacement::CreateLobby => Some(steam_create as CreateLobbyFn as usize),
                Replacement::LobbyChatEntry => Some(steam_chat as ChatEntryFn as usize),
                _ => None,
            }
        }

        fn write_slot(&self, _: usize, _: usize, _: usize) {}
    }

    fn stand_in_steam() {
        let game = Game {
            base: 0,
            build: None,
        };
        let order = game_data::steam::SWAP_ORDER;
        swap::install_swaps(order, &replacements(), &STEAM.originals, &game, &StandIns).unwrap();
    }

    #[test]
    fn chat_text_is_cleaned_inside_the_callers_buffer() {
        use chat::ChatBuffer as _;
        const CUB: usize = 8;
        for (result, cub, filled, want) in [
            (4, 8, 4, &b"....\0"[..]),
            (8, 8, 8, b".......\0"),
            (100, 8, 8, b".......\0"),
            (0, 8, 0, b""),
            (-1, 8, 0, b""),
            (4, -1, 0, b""),
        ] {
            let mut buf = [b'%'; 3 * CUB];
            let mut expected = buf;
            expected[CUB..CUB + want.len()].copy_from_slice(want);
            // SAFETY: the middle `CUB` bytes of `buf`, all of them written.
            let mut raw = unsafe { RawChat::new(buf[CUB..].as_mut_ptr(), cub, result) };
            assert_eq!(raw.capacity(), usize::try_from(cub).unwrap_or(0));
            assert_eq!(raw.written(usize::MAX).len(), filled, "{result} {cub}");
            raw.terminate(raw.capacity());
            assert_eq!(chat::sanitize_chat(&mut raw, result, cub), result);
            assert_eq!(buf, expected, "{result} {cub}");
        }
        // SAFETY: a null buffer.
        let mut raw = unsafe { RawChat::new(core::ptr::null_mut(), 8, 4) };
        assert_eq!((raw.capacity(), raw.written(4).len()), (0, 0));
        raw.terminate(0);
    }

    #[test]
    fn a_received_packet_ends_with_the_callers_buffer() {
        let buf = [1u8, 2, 3, 4];
        for (size, want) in [(0, 0), (3, 3), (4, 4), (5, 4), (u32::MAX, 4)] {
            // SAFETY: `buf` holds 4 written bytes.
            let got = unsafe { received(buf.as_ptr(), 4, size) };
            assert_eq!(got, &buf[..want], "size {size}");
        }
        // SAFETY: a null buffer.
        assert!(unsafe { received(core::ptr::null(), 4, 4) }.is_empty());
    }

    #[test]
    fn a_refused_packet_is_never_handed_on() {
        stand_in_steam();
        let mut dest = [0u8; 16];
        let (mut size, mut remote) = (0u32, 0u64);
        let none = core::ptr::null_mut();
        for (size, remote) in [(&raw mut size, &raw mut remote), (none, none.cast())] {
            let before = READS.load(Relaxed);
            // SAFETY: a 16-byte buffer and out-parameters that are null or valid.
            let got = unsafe { read_p2p_packet(0, dest.as_mut_ptr(), 16, size, remote, 0) };
            assert_eq!(got, 0);
            assert_eq!(READS.load(Relaxed), before + 1);
        }
    }

    #[test]
    fn a_stranger_never_reaches_steams_accept() {
        stand_in_steam();
        // SAFETY: the stand-in takes any interface.
        assert_eq!(unsafe { accept_p2p_session(0, STRANGER) }, 0);
        assert_eq!(ACCEPTED.load(Relaxed), 0);
    }

    #[test]
    fn a_new_lobby_is_friends_only_and_keeps_its_size() {
        stand_in_steam();
        const PUBLIC: i32 = 2;
        // SAFETY: the stand-in takes any interface.
        assert_eq!(unsafe { create_lobby(0, PUBLIC, 18) }, 7);
        assert_eq!(LOBBY_TYPE.load(Relaxed), replace::FRIENDS_ONLY_LOBBY_TYPE);
        assert_eq!(LOBBY_MEMBERS.load(Relaxed), 18);
    }

    #[test]
    fn chat_from_outside_the_lobby_or_without_a_sender_is_refused() {
        stand_in_steam();
        let (mut sender, mut ty) = (0u64, 0i32);
        for sender in [core::ptr::null_mut(), &raw mut sender] {
            let mut buf = [0u8; 8];
            // SAFETY: an 8-byte buffer and out-parameters that are null or valid.
            let got =
                unsafe { get_lobby_chat_entry(0, 1, 0, sender, buf.as_mut_ptr(), 8, &raw mut ty) };
            assert_eq!(got, 0);
            assert_eq!(&buf, b"%n^1\0\0\0\0", "left as Steam wrote it");
        }
    }
}
