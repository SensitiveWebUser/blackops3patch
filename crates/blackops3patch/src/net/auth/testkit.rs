// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::{Mutex, MutexGuard};

use game_data::layout::netadr;
use netauth_engine::engine::Engine;
use netauth_engine::event::{DropWhy, Nick, PacketCount};
use netauth_engine::testkit::fixture::{Glue, TestEnv, raw};

use super::dedicated::{self, Record};

pub(super) const DLL_GLUE: Glue = Glue {
    session_nick: super::story::nick_for_session,
    retire: super::story::retire,
    forget_exempt: dedicated::forget_if_peer,
};

pub(super) fn test_env(local: u64) -> TestEnv {
    let mut env = TestEnv::new(local);
    env.glue = DLL_GLUE;
    env
}

pub(super) fn dw_raw(ip: [u8; 4]) -> [u8; netadr::SIZE] {
    raw(u32::from_be_bytes(ip), 0, netadr::TYPE_DEMONWARE)
}

pub(super) fn loopback() -> [u8; netadr::SIZE] {
    raw(0x0A00_0000, 3074, netadr::TYPE_LOOPBACK)
}

pub(crate) const fn steam_id(account_type: u64, n: u32) -> u64 {
    (1 << 56) | (account_type << 52) | (1 << 32) | n as u64
}

pub(super) fn label(e: &Engine, peer: u64, n: u32) -> Nick {
    let mut t = e.sessions.try_lock().unwrap();
    let r = t.live_for(peer).unwrap().0;
    assert!(t.set_label(r, n));
    Nick::from_label(n)
}

pub(super) fn dropped(env: &TestEnv) -> Vec<(Nick, DropWhy)> {
    let counts = std::mem::take(&mut *env.counts.lock().unwrap());
    let drops = counts.into_iter().filter_map(|(n, c)| match c {
        PacketCount::Dropped(w) => Some((n, w)),
        _ => None,
    });
    drops.collect()
}

pub(super) fn global_engine() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    crate::state::locked(&SERIAL)
}

pub(super) struct GlobalDedicated {
    _serial: MutexGuard<'static, ()>,
}

pub(super) fn global_dedicated() -> GlobalDedicated {
    static SERIAL: Mutex<()> = Mutex::new(());
    GlobalDedicated {
        _serial: crate::state::locked(&SERIAL),
    }
}

impl GlobalDedicated {
    pub(super) fn arm(&self, text: &[u8], now_ms: u64) -> bool {
        dedicated::DEDICATED.install(&["connect"], |_| true);
        dedicated::set_enabled(true);
        dedicated::on_connect_text(text, |_| false, None, now_ms) == Record::Set
    }

    pub(super) fn retry(&self, mut attempt: impl FnMut() -> bool) {
        assert!((0..200).any(|_| attempt()), "the record never stayed armed");
    }
}

impl Drop for GlobalDedicated {
    fn drop(&mut self) {
        dedicated::set_enabled(false);
    }
}
