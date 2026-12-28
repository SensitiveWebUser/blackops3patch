// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

use core::sync::atomic::AtomicUsize;
use std::sync::{Mutex, OnceLock};

pub mod chat;
pub mod dlc;
pub mod friends;
pub mod iat;
pub mod replace;
pub mod route;
pub mod swap;
#[cfg(windows)]
mod sys;

pub use dlc::DlcCaches;
pub use friends::FriendsCache;
pub use swap::Originals;
#[cfg(windows)]
pub use sys::{
    classify_peer_packet, friends_known, in_menus, install, install_iat, is_friend,
    is_listed_friend,
};

pub struct State {
    pub originals: OnceLock<Originals>,
    pub friends: FriendsCache,
    pub dlc: Mutex<DlcCaches>,
    pub iat_original: AtomicUsize,
}

impl State {
    pub const fn new() -> Self {
        Self {
            originals: OnceLock::new(),
            friends: FriendsCache::new(),
            dlc: Mutex::new(DlcCaches::new()),
            iat_original: AtomicUsize::new(0),
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}
