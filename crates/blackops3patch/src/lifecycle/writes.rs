// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DvarWrite {
    pub clear_flags_of: Option<game_data::Rva>,
    pub name: &'static core::ffi::CStr,
    pub value: &'static core::ffi::CStr,
}

pub const VOICE_LIMIT: &core::ffi::CStr = c"maxvoicepacketsperframe";

// EXC-033: Votes started by other players, and incoming voice.
pub const DVAR_WRITES: [DvarWrite; 3] = [
    DvarWrite {
        clear_flags_of: Some(game_data::addr::DVAR_UI_ERROR_CALLSTACK_SHIP),
        name: c"ui_error_callstack_ship",
        value: c"1",
    },
    DvarWrite {
        clear_flags_of: Some(game_data::addr::DVAR_G_ALLOWVOTE),
        name: c"g_allowvote",
        value: c"0",
    },
    DvarWrite {
        clear_flags_of: None,
        name: VOICE_LIMIT,
        value: c"0",
    },
];

pub fn planned(allow_incoming_voice: bool) -> impl Iterator<Item = &'static DvarWrite> {
    DVAR_WRITES
        .iter()
        .filter(move |w| !(allow_incoming_voice && w.name == VOICE_LIMIT))
}

/// `name` cut so that it and its NUL fit the game's smallest name field.
pub fn clip_name(name: &[u8]) -> &[u8] {
    const MAX: usize = game_data::layout::player::NAME_CAPACITY - 1;
    name.get(..MAX).unwrap_or(name)
}
