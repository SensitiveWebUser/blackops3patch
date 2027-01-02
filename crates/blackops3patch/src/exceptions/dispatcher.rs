// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DispatcherKind {
    Windows,
    Wine,
}

pub const WINE_PATCH_OFFSET: u64 = 0xB;
pub const WINE_PATCH_LEN: usize = 27;

pub const WINDOWS_PROLOGUE: [u8; 4] = [0xFC, 0x48, 0x8B, 0x05];
pub const WINE_PROLOGUE: [u8; 4] = [0x48, 0x8B, 0x8C, 0x24];

pub fn dispatcher_kind(prologue: [u8; 4]) -> Option<DispatcherKind> {
    match prologue {
        WINDOWS_PROLOGUE => Some(DispatcherKind::Windows),
        WINE_PROLOGUE => Some(DispatcherKind::Wine),
        _ => None,
    }
}

pub fn windows_dispatch_slot(dispatcher: u64, disp32: i32) -> u64 {
    dispatcher
        .wrapping_add(8)
        .wrapping_add_signed(i64::from(disp32))
}

const HOOK_IMM_AT: usize = 2;

/// Execution continues in the code after the patch; the bytes it replaces are never run.
pub fn wine_patch_bytes(hook: u64) -> [u8; WINE_PATCH_LEN] {
    let mut b = [
        0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0x48, 0x89, 0xE2, 0x48, 0x8D, 0x8C, 0x24, 0xF0, 0x04,
        0x00, 0x00, 0xFF, 0xD0, 0x90, 0x90, 0x90, 0x90,
    ];
    if let Some(imm) = b.get_mut(HOOK_IMM_AT..HOOK_IMM_AT + 8) {
        imm.copy_from_slice(&hook.to_le_bytes());
    }
    b
}

pub trait CodeMemory {
    fn read(&self, addr: u64, out: &mut [u8]) -> bool;
    fn unprotect(&mut self, addr: u64, len: usize) -> Result<u32, u32>;
    fn reprotect(&mut self, addr: u64, len: usize, old: u32);
    fn write(&mut self, addr: u64, bytes: &[u8]);
}

const MSG_UNRECOGNISED: &str =
    "exceptions: unrecognised KiUserExceptionDispatcher, exception hook NOT installed";

// EXC-023: A crash handler that is only half installed.
pub fn install(
    mem: &mut impl CodeMemory,
    dispatcher: u64,
    hook: u64,
    log: &mut impl FnMut(fmt::Arguments<'_>),
) -> bool {
    let mut prologue = [0u8; 4];
    if dispatcher == 0 || !mem.read(dispatcher, &mut prologue) {
        log(format_args!("{MSG_UNRECOGNISED}"));
        return false;
    }
    log(format_args!(
        "exceptions: dispatcher={dispatcher:016X} prologue={:08X}",
        u32::from_le_bytes(prologue)
    ));
    match dispatcher_kind(prologue) {
        Some(DispatcherKind::Windows) => install_windows(mem, dispatcher, hook, log),
        Some(DispatcherKind::Wine) => {
            log(format_args!("exceptions: wine path"));
            install_wine(mem, dispatcher, hook, log)
        }
        None => {
            log(format_args!("{MSG_UNRECOGNISED}"));
            false
        }
    }
}

#[cfg(any(test, feature = "devdump"))]
pub fn still_installed(mem: &impl CodeMemory, dispatcher: u64, hook: u64) -> bool {
    let mut head = [0u8; 8];
    if !mem.read(dispatcher, &mut head) {
        return false;
    }
    let [a, b, c, d, disp @ ..] = head;
    match dispatcher_kind([a, b, c, d]) {
        Some(DispatcherKind::Windows) => {
            let slot = windows_dispatch_slot(dispatcher, i32::from_le_bytes(disp));
            read_u64(mem, slot) == Some(hook)
        }
        Some(DispatcherKind::Wine) => {
            let mut now = [0u8; WINE_PATCH_LEN];
            mem.read(dispatcher.wrapping_add(WINE_PATCH_OFFSET), &mut now)
                && now == wine_patch_bytes(hook)
        }
        None => false,
    }
}

fn with_writable<M: CodeMemory, T>(
    mem: &mut M,
    addr: u64,
    len: usize,
    f: impl FnOnce(&mut M) -> T,
) -> Result<T, u32> {
    let old = mem.unprotect(addr, len)?;
    let out = f(mem);
    mem.reprotect(addr, len, old);
    Ok(out)
}

fn read_u64(mem: &impl CodeMemory, at: u64) -> Option<u64> {
    let mut b = [0u8; 8];
    mem.read(at, &mut b).then(|| u64::from_le_bytes(b))
}

fn install_windows(
    mem: &mut impl CodeMemory,
    dispatcher: u64,
    hook: u64,
    log: &mut impl FnMut(fmt::Arguments<'_>),
) -> bool {
    let mut disp = [0u8; 4];
    if !mem.read(
        dispatcher.wrapping_add(WINDOWS_PROLOGUE.len() as u64),
        &mut disp,
    ) {
        log(format_args!("{MSG_UNRECOGNISED}"));
        return false;
    }
    let slot = windows_dispatch_slot(dispatcher, i32::from_le_bytes(disp));
    let written = with_writable(mem, slot, 8, |mem| {
        if read_u64(mem, slot).is_none() {
            return false;
        }
        mem.write(slot, &hook.to_le_bytes());
        read_u64(mem, slot) == Some(hook)
    });
    let written = match written {
        Ok(written) => written,
        Err(err) => {
            log(format_args!(
                "exceptions: VirtualProtect failed for dispatch slot (err={err})"
            ));
            return false;
        }
    };
    if !written {
        log(format_args!(
            "exceptions: dispatch slot write did not verify"
        ));
    }
    written
}

fn install_wine(
    mem: &mut impl CodeMemory,
    dispatcher: u64,
    hook: u64,
    log: &mut impl FnMut(fmt::Arguments<'_>),
) -> bool {
    let at = dispatcher.wrapping_add(WINE_PATCH_OFFSET);
    let mut saved = [0u8; WINE_PATCH_LEN];
    if !mem.read(at, &mut saved) {
        log(format_args!("{MSG_UNRECOGNISED}"));
        return false;
    }
    let patch = wine_patch_bytes(hook);
    let written = with_writable(mem, at, WINE_PATCH_LEN, |mem| {
        mem.write(at, &patch);
        let mut back = [0u8; WINE_PATCH_LEN];
        let written = mem.read(at, &mut back) && back == patch;
        if !written {
            mem.write(at, &saved);
        }
        written
    });
    let written = match written {
        Ok(written) => written,
        Err(err) => {
            log(format_args!(
                "exceptions: wine VirtualProtect failed (err={err})"
            ));
            return false;
        }
    };
    if !written {
        log(format_args!(
            "exceptions: wine patch did not verify, rolled back"
        ));
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        bytes: BTreeMap<u64, u8>,
        protect_fails_at: Vec<u64>,
        ignore_writes_at: Vec<u64>,
        protect_calls: Vec<(u64, usize)>,
        reprotect_calls: Vec<(u64, usize, u32)>,
        writes: Vec<(u64, Vec<u8>)>,
    }
    impl Fake {
        fn map(&mut self, at: u64, b: &[u8]) {
            for (i, x) in b.iter().enumerate() {
                self.bytes.insert(at + i as u64, *x);
            }
        }
        fn get(&self, at: u64, n: usize) -> Vec<u8> {
            (0..n as u64).map(|i| self.bytes[&(at + i)]).collect()
        }
    }
    impl CodeMemory for Fake {
        fn read(&self, addr: u64, out: &mut [u8]) -> bool {
            for (i, o) in out.iter_mut().enumerate() {
                match self.bytes.get(&(addr + i as u64)) {
                    Some(b) => *o = *b,
                    None => return false,
                }
            }
            true
        }
        fn unprotect(&mut self, addr: u64, len: usize) -> Result<u32, u32> {
            self.protect_calls.push((addr, len));
            if self.protect_fails_at.contains(&addr) {
                Err(5)
            } else {
                Ok(0x20)
            }
        }
        fn reprotect(&mut self, addr: u64, len: usize, old: u32) {
            self.reprotect_calls.push((addr, len, old));
        }
        fn write(&mut self, addr: u64, bytes: &[u8]) {
            self.writes.push((addr, bytes.to_vec()));
            if self.ignore_writes_at.contains(&addr) {
                return;
            }
            self.map(addr, bytes);
        }
    }

    const D: u64 = 0x7FFB_0000_1000;
    const HOOK: u64 = 0x0000_7FFB_1234_5678;

    fn run(m: &mut Fake, dispatcher: u64) -> (bool, Vec<String>) {
        let mut l = Vec::new();
        let ok = install(m, dispatcher, HOOK, &mut |a| l.push(a.to_string()));
        (ok, l)
    }

    fn windows_fake(disp: i32, original: u64) -> (Fake, u64) {
        let mut m = Fake::default();
        m.map(D, &[0xFC, 0x48, 0x8B, 0x05]);
        m.map(D + 4, &disp.to_le_bytes());
        let slot = windows_dispatch_slot(D, disp);
        m.map(slot, &original.to_le_bytes());
        (m, slot)
    }

    fn wine_fake(replaced: &[u8]) -> Fake {
        let mut m = Fake::default();
        m.map(D, &WINE_PROLOGUE);
        m.map(D + 4, &[0; 7]);
        m.map(D + WINE_PATCH_OFFSET, replaced);
        m
    }

    #[test]
    fn a_hook_that_was_taken_out_again_is_noticed() {
        let (mut m, slot) = windows_fake(0x40, 0x1111);
        assert!(!still_installed(&m, D, HOOK));
        assert!(run(&mut m, D).0 && still_installed(&m, D, HOOK));
        m.map(slot, &0x1111u64.to_le_bytes());
        assert!(!still_installed(&m, D, HOOK));
        assert!(!still_installed(&Fake::default(), D, HOOK));

        let mut m = wine_fake(&[0x11; WINE_PATCH_LEN]);
        assert!(!still_installed(&m, D, HOOK));
        assert!(run(&mut m, D).0 && still_installed(&m, D, HOOK));
        let last = D + WINE_PATCH_OFFSET + WINE_PATCH_LEN as u64 - 1;
        m.map(last, &[0x11]);
        assert!(!still_installed(&m, D, HOOK));
    }

    #[test]
    fn dispatcher_kind_recognises_the_two_prologues_only() {
        assert_eq!(
            dispatcher_kind([0xFC, 0x48, 0x8B, 0x05]),
            Some(DispatcherKind::Windows)
        );
        assert_eq!(
            dispatcher_kind([0x48, 0x8B, 0x8C, 0x24]),
            Some(DispatcherKind::Wine)
        );
        assert_eq!(dispatcher_kind([0xFC, 0x48, 0x8B, 0x06]), None);
        assert_eq!(dispatcher_kind([0; 4]), None);
    }

    #[test]
    fn windows_slot_sign_extends_disp32() {
        assert_eq!(windows_dispatch_slot(D, 0x0012_3456), 0x7FFB_0012_445E);
        assert_eq!(windows_dispatch_slot(D, -16), 0x7FFB_0000_0FF8);
        assert_eq!(windows_dispatch_slot(D, i32::MIN), 0x7FFA_8000_1008);
    }

    #[test]
    fn wine_patch_bytes_match_the_spec() {
        assert_eq!(
            wine_patch_bytes(HOOK),
            [
                0x48, 0xB8, 0x78, 0x56, 0x34, 0x12, 0xFB, 0x7F, 0x00, 0x00, 0x48, 0x89, 0xE2, 0x48,
                0x8D, 0x8C, 0x24, 0xF0, 0x04, 0x00, 0x00, 0xFF, 0xD0, 0x90, 0x90, 0x90, 0x90
            ]
        );
    }

    #[test]
    fn windows_install_writes_the_hook() {
        let (mut m, slot) = windows_fake(0x0012_3456, 0xDEAD_BEEF_1234);
        let (ok, l) = run(&mut m, D);
        assert!(ok);
        assert_eq!(m.get(slot, 8), HOOK.to_le_bytes());
        assert_eq!(m.protect_calls, vec![(slot, 8)]);
        assert_eq!(m.reprotect_calls, vec![(slot, 8, 0x20)]);
        assert_eq!(
            l,
            vec![format!("exceptions: dispatcher={D:016X} prologue=058B48FC")]
        );
    }

    #[test]
    fn windows_protect_failure_logs_and_writes_nothing() {
        let (mut m, slot) = windows_fake(0x40, 0xAA);
        m.protect_fails_at.push(slot);
        let (ok, l) = run(&mut m, D);
        assert!(!ok);
        assert!(m.writes.is_empty());
        assert_eq!(
            l[1],
            "exceptions: VirtualProtect failed for dispatch slot (err=5)"
        );
    }

    #[test]
    fn windows_write_that_does_not_verify_fails() {
        let (mut m, slot) = windows_fake(0x40, 0xAA);
        m.ignore_writes_at.push(slot);
        let (ok, l) = run(&mut m, D);
        assert!(!ok);
        assert_eq!(
            l.last().unwrap(),
            "exceptions: dispatch slot write did not verify"
        );
        assert_eq!(m.reprotect_calls.len(), 1, "protection restored either way");
    }

    #[test]
    fn windows_unreadable_slot_is_never_written() {
        let mut m = Fake::default();
        m.map(D, &WINDOWS_PROLOGUE);
        m.map(D + 4, &0x40i32.to_le_bytes());
        let (ok, l) = run(&mut m, D);
        assert!(!ok);
        assert!(m.writes.is_empty());
        assert_eq!(m.reprotect_calls.len(), 1, "protection restored");
        assert_eq!(
            l.last().unwrap(),
            "exceptions: dispatch slot write did not verify"
        );
    }

    #[test]
    fn windows_unreadable_displacement_is_not_installed() {
        let mut m = Fake::default();
        m.map(D, &WINDOWS_PROLOGUE);
        let (ok, l) = run(&mut m, D);
        assert!(!ok);
        assert!(m.protect_calls.is_empty() && m.writes.is_empty());
        assert_eq!(l.last().unwrap(), MSG_UNRECOGNISED);
    }

    #[test]
    fn wine_install_writes_the_patch() {
        let old: Vec<u8> = (0..27u8).map(|i| 0xA0 ^ i).collect();
        let mut m = wine_fake(&old);
        let (ok, l) = run(&mut m, D);
        assert!(ok);
        assert_eq!(m.get(D + 0xB, 27), wine_patch_bytes(HOOK));
        assert_eq!(m.protect_calls, vec![(D + 0xB, 27)]);
        assert_eq!(
            l,
            vec![
                format!("exceptions: dispatcher={D:016X} prologue=248C8B48"),
                "exceptions: wine path".to_string()
            ]
        );
    }

    #[test]
    fn wine_write_that_does_not_verify_is_rolled_back() {
        let mut m = wine_fake(&[0x11; 27]);
        m.ignore_writes_at.push(D + 0xB);
        let (ok, l) = run(&mut m, D);
        assert!(!ok);
        assert_eq!(m.writes.len(), 2, "patch, then the rollback");
        assert_eq!(m.writes[1], (D + 0xB, vec![0x11; 27]));
        assert_eq!(m.reprotect_calls.len(), 1);
        assert_eq!(
            l.last().unwrap(),
            "exceptions: wine patch did not verify, rolled back"
        );
    }

    #[test]
    fn wine_protect_failure_logs_and_writes_nothing() {
        let mut m = wine_fake(&[0x11; 27]);
        m.protect_fails_at.push(D + 0xB);
        let (ok, l) = run(&mut m, D);
        assert!(!ok);
        assert!(m.writes.is_empty());
        assert_eq!(
            l.last().unwrap(),
            "exceptions: wine VirtualProtect failed (err=5)"
        );
    }

    #[test]
    fn unknown_prologue_null_or_unreadable_dispatcher_is_not_installed() {
        let mut m = Fake::default();
        m.map(D, &[0x90, 0x90, 0x90, 0x90]);
        let (ok, l) = run(&mut m, D);
        assert!(!ok);
        assert_eq!(
            l,
            vec![
                format!("exceptions: dispatcher={D:016X} prologue=90909090"),
                MSG_UNRECOGNISED.to_string()
            ]
        );

        let (ok, l) = run(&mut m, 0);
        assert!(!ok);
        assert_eq!(l, vec![MSG_UNRECOGNISED.to_string()]);

        let (ok, l) = run(&mut Fake::default(), D);
        assert!(!ok);
        assert_eq!(l, vec![MSG_UNRECOGNISED.to_string()]);
        assert!(m.writes.is_empty());
    }
}
