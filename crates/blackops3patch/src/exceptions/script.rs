// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::{Game, Memory};

pub const MESSAGE_MAX: usize = 1024;

#[derive(Clone, Copy, Debug)]
pub struct Message {
    pub bytes: [u8; MESSAGE_MAX],
    pub len: usize,
}

impl Message {
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or(&[])
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ScriptError {
    pub rip: u64,
    pub rsp: u64,
    pub save_rbx_at: u64,
    pub fatal: bool,
    pub fs_value: u64,
    pub message: Message,
}

pub trait EntryStore {
    fn store_u64(&mut self, at: u64, value: u64) -> bool;
}

pub fn emulate_entry_store(se: &ScriptError, rbx: u64, w: &mut impl EntryStore) -> bool {
    w.store_u64(se.save_rbx_at, rbx)
}

const COPY_MAX: usize = MESSAGE_MAX.saturating_sub(1);

// EXC-020: A script error that would end the game without a record.
pub fn script_error(game: &Game, mem: &impl Memory, rip: u64, rsp: u64, rcx: u64) -> ScriptError {
    use game_data::MemoryExt;
    use game_data::addr::{SCRVM_ERROR_MESSAGES, SCRVM_FATAL_FLAGS, SCRVM_FS};
    use game_data::layout::scrvm::{
        ENTRY_LEN, ENTRY_RBX_SLOT, ERROR_MESSAGE_STRIDE, FATAL_FLAG_STRIDE, FUNCTION_STACK_STRIDE,
    };

    let inst = usize::from(rcx.to_le_bytes()[0]);
    let flag_at = game
        .addr(SCRVM_FATAL_FLAGS)
        .wrapping_add(FATAL_FLAG_STRIDE.wrapping_mul(inst));
    let mut fatal = mem.u8(flag_at).is_ok_and(|b| b != 0);
    let msg_ptr = mem
        .ptr(
            game.addr(SCRVM_ERROR_MESSAGES)
                .wrapping_add(ERROR_MESSAGE_STRIDE.wrapping_mul(inst)),
        )
        .unwrap_or(0);
    let message = read_message(mem, msg_ptr);
    if contains(message.as_bytes(), b"Invalid opcode") {
        fatal = true;
    }
    let fs_value = if fatal {
        let slot = FUNCTION_STACK_STRIDE.wrapping_mul(core::mem::size_of::<u64>());
        #[allow(clippy::cast_possible_truncation)]
        let index = i64::from(rcx as u32 as i32).wrapping_mul(i64::try_from(slot).unwrap_or(0));
        let at = game
            .addr(SCRVM_FS)
            .wrapping_add_signed(isize::try_from(index).unwrap_or(0));
        mem.u64(at).unwrap_or(0)
    } else {
        0
    };
    ScriptError {
        rip: rip.wrapping_add(ENTRY_LEN),
        rsp,
        save_rbx_at: rsp.wrapping_add(ENTRY_RBX_SLOT),
        fatal,
        fs_value,
        message,
    }
}

fn read_message(mem: &impl Memory, p: usize) -> Message {
    use game_data::MemoryExt;
    let mut m = Message {
        bytes: [0; MESSAGE_MAX],
        len: 0,
    };
    if p != 0 {
        for (i, slot) in m.bytes.iter_mut().take(COPY_MAX).enumerate() {
            match mem.u8(p.wrapping_add(i)) {
                Ok(b) if b != 0 => *slot = b,
                _ => break,
            }
            m.len = i.wrapping_add(1);
        }
    }
    if m.len == 0 {
        let unknown = b"unknown";
        if let Some(dst) = m.bytes.get_mut(..unknown.len()) {
            dst.copy_from_slice(unknown);
            m.len = unknown.len();
        }
    }
    m
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::game_build::GameBuild::September2026;
    use game_data::addr;
    use game_data::memory::fake::FakeMemory;

    const B: usize = 0x7FF6_1000_0000;
    const GAME: Game = Game {
        base: B,
        build: Some(September2026),
    };

    fn mem(inst: u8, fatal: u8, msg: Option<&[u8]>, fs_index: i64, fs_value: u64) -> FakeMemory {
        let mut m = FakeMemory::new();
        m.map(
            GAME.addr(addr::SCRVM_FATAL_FLAGS) + 35392 * inst as usize,
            &[fatal],
        );
        let msg_ptr = 0x5000_0000usize;
        let slot = GAME.addr(addr::SCRVM_ERROR_MESSAGES) + 0x78 * inst as usize;
        match msg {
            Some(s) => {
                m.map(slot, &(msg_ptr as u64).to_le_bytes());
                let mut z = s.to_vec();
                z.push(0);
                m.map(msg_ptr, &z);
            }
            None => m.map(slot, &0u64.to_le_bytes()),
        }
        let fs = GAME.addr(addr::SCRVM_FS) as i64 + fs_index * 4 * 8;
        m.map(fs as usize, &fs_value.to_le_bytes());
        m
    }

    #[test]
    fn the_real_entry_instruction_is_emulated() {
        let m = mem(1, 0, Some(b"some error"), 1, 0x99);
        let e = script_error(&GAME, &m, 0x1000, 0x2000, 1);
        assert_eq!((e.rip, e.rsp), (0x1005, 0x2000));
        assert_eq!(e.save_rbx_at, 0x2008);
        assert!(!e.fatal);
        assert_eq!(e.message.as_bytes(), b"some error");
    }

    struct Store {
        refuse: bool,
        stores: Vec<(u64, u64)>,
    }
    impl EntryStore for Store {
        fn store_u64(&mut self, at: u64, value: u64) -> bool {
            self.stores.push((at, value));
            !self.refuse
        }
    }

    #[test]
    fn entry_store_writes_rbx_and_reports_a_refusal() {
        let m = mem(1, 0, Some(b"e"), 1, 0);
        let se = script_error(&GAME, &m, 0x1000, 0x2000, 1);
        let mut ok = Store {
            refuse: false,
            stores: vec![],
        };
        assert!(emulate_entry_store(&se, 0xBB, &mut ok));
        assert_eq!(ok.stores, vec![(0x2008, 0xBB)]);
        let mut no = Store {
            refuse: true,
            stores: vec![],
        };
        assert!(!emulate_entry_store(&se, 0xBB, &mut no));
        assert_eq!(no.stores, vec![(0x2008, 0xBB)]);
    }

    #[test]
    fn fatal_flag_reads_the_fs_slot() {
        let m = mem(1, 1, Some(b"boom"), 1, 0x1_4234_5678);
        let e = script_error(&GAME, &m, 0x1000, 0x2000, 1);
        assert!(e.fatal);
        assert_eq!(e.fs_value, 0x1_4234_5678);
        assert_eq!(e.message.as_bytes(), b"boom");
    }

    #[test]
    fn invalid_opcode_message_forces_fatal() {
        let m = mem(0, 0, Some(b"xx Invalid opcode 0x12"), 0, 7);
        let e = script_error(&GAME, &m, 0, 0x100, 0);
        assert!(e.fatal);
        assert_eq!(e.fs_value, 7);
    }

    #[test]
    fn null_or_empty_message_is_unknown() {
        let m = mem(0, 0, None, 0, 0);
        assert_eq!(
            script_error(&GAME, &m, 0, 0x100, 0).message.as_bytes(),
            b"unknown"
        );
        let m = mem(0, 0, Some(b""), 0, 0);
        assert_eq!(
            script_error(&GAME, &m, 0, 0x100, 0).message.as_bytes(),
            b"unknown"
        );
    }

    #[test]
    fn table_and_fs_index_widths_differ() {
        let m = mem(1, 1, Some(b"m"), 257, 0x42);
        let e = script_error(&GAME, &m, 0, 0x100, 0x1_0000_0101);
        assert!(e.fatal);
        assert_eq!(e.fs_value, 0x42);
        let m = mem(0xFF, 1, Some(b"m"), -1, 0x77);
        assert_eq!(
            script_error(&GAME, &m, 0, 0x100, 0xFFFF_FFFF).fs_value,
            0x77
        );
    }

    #[test]
    fn unreadable_tables_do_not_fault() {
        let e = script_error(&GAME, &FakeMemory::new(), 0, 0x100, 3);
        assert!(!e.fatal);
        assert_eq!(e.message.as_bytes(), b"unknown");
        assert_eq!(e.fs_value, 0);
    }

    #[test]
    fn long_message_is_bounded() {
        let mut long = vec![b'a'; 3000];
        long[10..24].copy_from_slice(b"Invalid opcode");
        let m = mem(0, 0, Some(&long), 0, 1);
        let e = script_error(&GAME, &m, 0, 0x100, 0);
        assert_eq!(e.message.len, MESSAGE_MAX - 1);
        assert!(e.fatal);
    }
}
