// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::{Mutex, OnceLock};

pub static LIFECYCLE: crate::lifecycle::Lifecycle = crate::lifecycle::Lifecycle::new();
pub static GAME: OnceLock<game_data::Game> = OnceLock::new();
pub static SETTINGS: crate::settings::Settings = crate::settings::Settings::new();
pub static ARXAN: crate::arxan::State = crate::arxan::State::new();
pub static STEAM: crate::steam::State = crate::steam::State::new();
pub static LOBBY_VMT: crate::net::vmt::Records = crate::net::vmt::Records::new();
pub static EXC: crate::exceptions::State = crate::exceptions::State::new();
pub static CAMPAIGN_LOCK: Mutex<()> = Mutex::new(());
