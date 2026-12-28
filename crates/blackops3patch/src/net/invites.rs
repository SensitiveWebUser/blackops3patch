// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;

use crate::hooks::Hook;
use crate::protections::{Telemetry, activity};

/// `true` = call the original. The friend check runs only with friends-only on (it may call Steam).
pub fn invite_allowed(friends_only: bool, is_friend: impl FnOnce() -> bool) -> bool {
    !friends_only || is_friend()
}

pub fn report_invite(what: &str, allowed: bool, t: &impl Telemetry) {
    activity::NET_020.each(what, activity::verdict(allowed, 0), t);
}

pub type AcceptInviteFn = unsafe extern "system" fn(u32, *mut c_void, i64);
pub type JoinMessageActionFn = unsafe extern "system" fn(u32, *mut c_void, i64);
pub type SendJoinInfoFn = unsafe extern "system" fn(u32, i64, i64) -> i64;

pub static ACCEPT_INVITE: Hook<AcceptInviteFn> = Hook::new(
    "hkLiveInvites_AcceptInvite",
    game_data::addr::LIVE_INVITES_ACCEPT_INVITE,
)
.protective();
pub static SEND_JOIN_INFO: Hook<SendJoinInfoFn> = Hook::new(
    "hkLiveInvites_SendJoinInfo",
    game_data::addr::LIVE_INVITES_SEND_JOIN_INFO,
)
.protective();
pub static JOIN_MESSAGE_ACTION: Hook<JoinMessageActionFn> = Hook::new(
    "hkLiveInvites_JoinMessageAction",
    game_data::addr::LIVE_INVITES_JOIN_MESSAGE_ACTION,
)
.protective();

#[cfg(windows)]
pub use sys::{hk_accept_invite, hk_join_message_action, hk_send_join_info};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::admission::{INVITE, LivePeers, admitted};
    use crate::net::live;

    fn allowed(xuid: i64, what: &str) -> bool {
        let ok = invite_allowed(live::friends_only(), || {
            admitted(xuid.cast_unsigned(), INVITE, &mut LivePeers::default()).is_some()
        });
        report_invite(what, ok, &crate::protections::LiveTelemetry);
        ok
    }

    // NET-020: Invites and joins from non-friends.
    pub unsafe extern "system" fn hk_accept_invite(ctl: u32, msg: *mut c_void, xuid: i64) {
        if !allowed(xuid, "invite accept") {
            return;
        }
        if let Some(original) = ACCEPT_INVITE.original() {
            // SAFETY: trampoline call with the game's own arguments.
            unsafe { original(ctl, msg, xuid) };
        }
    }

    // NET-020: Invites and joins from non-friends.
    pub unsafe extern "system" fn hk_join_message_action(ctl: u32, msg: *mut c_void, xuid: i64) {
        if !allowed(xuid, "join message") {
            return;
        }
        if let Some(original) = JOIN_MESSAGE_ACTION.original() {
            // SAFETY: trampoline call with the game's own arguments.
            unsafe { original(ctl, msg, xuid) };
        }
    }

    // NET-020: Invites and joins from non-friends.
    pub unsafe extern "system" fn hk_send_join_info(ctl: u32, xuid: i64, a3: i64) -> i64 {
        if !allowed(xuid, "join-info request") {
            return 0;
        }
        match SEND_JOIN_INFO.original() {
            // SAFETY: trampoline call with the game's own arguments.
            Some(original) => unsafe { original(ctl, xuid, a3) },
            None => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    #[test]
    fn friends_only_off_always_allows_without_asking() {
        let asked = Cell::new(false);
        assert!(invite_allowed(false, || {
            asked.set(true);
            false
        }));
        assert!(!asked.get());
    }

    #[test]
    fn friends_only_on_allows_friends_and_drops_others() {
        assert!(invite_allowed(true, || true));
        assert!(!invite_allowed(true, || false));
    }

    #[test]
    fn invites_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = activity::NET_020.take();
        report_invite("invite accept", invite_allowed(true, || true), &t);
        t.now.set(1_000);
        report_invite("join message", invite_allowed(true, || false), &t);
        assert_eq!(counts(&activity::NET_020), (2, 1, 1, 0));
        assert_eq!(
            t.lines(),
            [
                "protect: NET-020 checked invite accept: passed",
                "protect: NET-020 checked join message: blocked",
            ]
        );
    }
}
