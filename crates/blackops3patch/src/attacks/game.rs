// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use proptest::prelude::*;

use contracts::game_build::GameBuild::September2026;
use game_data::Game;
use game_data::campaign::{
    DAMAGE_OVERRIDE_FUNCTION, GSC_PATCHES, GscPatch, INFECTION_ZOMBIES_NAMESPACE, patch_for_version,
};
use game_data::layout::gsc;
use game_data::memory::fake::FakeMemory;

use crate::exceptions::{Decision, Fault, classify_opt};
use crate::game::campaign_fixes::{Plan, plan_checked};

const SCRIPT_BASE: usize = 1 << 24;

fn gsc_header(
    version: u8,
    export_table: u32,
    fixup_table: u32,
    exports: u16,
    len: usize,
) -> Vec<u8> {
    let mut b = vec![0u8; len.max(gsc::EXPORT_COUNT + 2)];
    b[..gsc::MAGIC.len()].copy_from_slice(&gsc::MAGIC);
    b[gsc::VERSION] = version;
    b[gsc::EXPORT_TABLE_OFFSET..gsc::EXPORT_TABLE_OFFSET + 4]
        .copy_from_slice(&export_table.to_le_bytes());
    b[gsc::FIXUP_TABLE_OFFSET..gsc::FIXUP_TABLE_OFFSET + 4]
        .copy_from_slice(&fixup_table.to_le_bytes());
    b[gsc::EXPORT_COUNT..gsc::EXPORT_COUNT + 2].copy_from_slice(&exports.to_le_bytes());
    b
}

fn plan_over(buf: &[u8], region: Option<usize>, asset: Option<u32>) -> (Plan, Option<bool>) {
    let mut mem = FakeMemory::new();
    mem.map(SCRIPT_BASE, buf);
    plan_checked(&mem, SCRIPT_BASE, || region, || asset)
}

const TARGET_LEN: usize = 0xA00;

fn target_script(p: &GscPatch, table: u32, claimed: u32, bytecode: u32) -> Vec<u8> {
    let mut b = gsc_header(p.version, table, claimed, 1, TARGET_LEN);
    let export = [
        p.checksum,
        bytecode,
        DAMAGE_OVERRIDE_FUNCTION,
        INFECTION_ZOMBIES_NAMESPACE,
        0,
    ];
    for (at, v) in (table as usize..).step_by(4).zip(export) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    let at = bytecode as usize + p.offset as usize;
    if let Some(code) = b.get_mut(at..at + p.original.len()) {
        code.copy_from_slice(p.original);
    }
    b
}

#[test]
fn cfg_015_lying_script_headers_are_left_alone() {
    for version in 0..=u8::MAX {
        let refused = patch_for_version(version).map(|_| true);
        for (export_table, fixup, exports) in [
            (0x40, u32::MAX, 1),
            (u32::MAX - 3, 0x1000, 1),
            (0x40, gsc::MAX_SIZE + 1, 1),
            (0x40, gsc::MIN_SIZE - 1, 1),
            (0x40, 0x1000, gsc::MAX_EXPORTS + 1),
            (0x40, 0x1000, u16::MAX),
            (0xFFF, 0x1000, 2),
        ] {
            let b = gsc_header(version, export_table, fixup, exports, 0x100);
            assert_eq!(
                plan_over(&b, Some(b.len()), Some(0x100)),
                (Plan::NotApplicable, refused),
                "version {version} table {export_table:#x} fixup {fixup:#x} exports {exports}"
            );
        }
    }
    for p in GSC_PATCHES {
        let b = target_script(p, 0x40, 0xA00, 0x240);
        for (region, asset) in [(None, Some(0xA00)), (Some(b.len()), None)] {
            assert_eq!(plan_over(&b, region, asset), (Plan::NotApplicable, None));
        }
        let table_past_the_asset = target_script(p, 0x9E0, 0xA00, 0x240);
        assert_eq!(
            plan_over(&table_past_the_asset, Some(b.len()), Some(0x9E0)),
            (Plan::NotApplicable, Some(true))
        );
    }
}

proptest! {
    #[test]
    fn cfg_015_any_header_writes_only_inside_the_buffer(
        p in prop::sample::select(GSC_PATCHES),
        table in 0x40u32..0x200,
        claimed in prop_oneof![Just(TARGET_LEN as u32), 0u32..0xA00, any::<u32>()],
        bytecode in prop_oneof![4 => 0x240u32..0xA00, 1 => 0x240u32..],
        region in prop_oneof![Just(TARGET_LEN), 0usize..TARGET_LEN],
        asset in prop_oneof![Just(TARGET_LEN as u32), 0u32..0xA00, any::<u32>()],
    ) {
        let b = target_script(&p, table, claimed, bytecode);
        let size = u64::from(claimed.min(asset)).min(region as u64);
        let fits = claimed <= gsc::MAX_SIZE
            && u64::from(bytecode) + u64::from(p.min_size) <= size;
        let want = if fits {
            let at = SCRIPT_BASE + bytecode as usize + p.offset as usize;
            (Plan::Write { at, bytes: p.replacement }, Some(false))
        } else {
            (Plan::NotApplicable, Some(true))
        };
        prop_assert_eq!(plan_over(&b, Some(region), Some(asset)), want);
    }
}

#[test]
fn cfg_011_traversal_and_odd_mod_names_are_no_mod() {
    use crate::lua::mod_name::is_safe_mod_name;
    for name in [
        &b""[..],
        b".",
        b"..",
        b"../x",
        b"a/../../b",
        b"a\\b",
        b"C:x",
        b"%2e%2e",
        b"a b",
        b"a.b",
        b"\xC0\xAE\xC0\xAE",
        b"name\0more",
        &[b'a'; 64][..],
    ] {
        assert!(!is_safe_mod_name(name), "{}", String::from_utf8_lossy(name));
    }
    assert!(is_safe_mod_name(&[b'a'; 63]));
    assert!(is_safe_mod_name(b"zm_mod-1_x"));
}

const SAFE_NAME_BYTES: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";

fn mod_name() -> impl Strategy<Value = Vec<u8>> {
    let safe = || {
        prop_oneof![0..80usize, 62..66usize]
            .prop_flat_map(|len| prop::collection::vec(prop::sample::select(SAFE_NAME_BYTES), len))
    };
    prop_oneof![
        prop::collection::vec(any::<u8>(), 0..80),
        safe(),
        (safe(), any::<prop::sample::Index>(), any::<u8>()).prop_map(|(mut name, at, byte)| {
            name.insert(at.index(name.len() + 1), byte);
            name
        }),
    ]
}

proptest! {
    #[test]
    fn cfg_011_a_safe_name_is_one_path_component(name in mod_name()) {
        prop_assert_eq!(
            crate::lua::mod_name::is_safe_mod_name(&name),
            (1..64).contains(&name.len()) && name.iter().all(|c| SAFE_NAME_BYTES.contains(c))
        );
    }
}

const AV: u32 = 0xC000_0005;

fn game() -> Game {
    Game {
        base: 1 << 32,
        build: Some(September2026),
    }
}

fn row_rvas() -> Vec<u32> {
    game_data::exceptions::REDIRECTS
        .iter()
        .flat_map(|r| r.faults.iter().map(|a| a.0))
        .collect()
}

fn steered_rva() -> impl Strategy<Value = u32> {
    prop_oneof![
        any::<u32>(),
        prop::sample::select(row_rvas()),
        (prop::sample::select(row_rvas()), -8i32..=8).prop_map(|(r, d)| r.wrapping_add_signed(d)),
    ]
}

proptest! {
    #[test]
    fn exc_001_018_steered_faults_redirect_only_at_their_rows(
        rva in steered_rva(), code in prop_oneof![Just(AV), any::<u32>()],
        flags in any::<u32>(),
    ) {
        let g = game();
        let f = Fault { address: g.base as u64 + u64::from(rva), code, flags };
        match classify_opt(Some(&g), &f) {
            Decision::Redirect(r) => {
                prop_assert_eq!(code, AV);
                prop_assert!(r.redirect.faults.iter().any(|a| a.0 == rva));
            }
            Decision::ScriptError | Decision::Dump { .. } | Decision::NotHandled => {}
        }
    }

    #[test]
    fn exc_019_no_row_matches_without_a_game(address in any::<u64>()) {
        let f = Fault { address, code: AV, flags: 0 };
        prop_assert!(!matches!(classify_opt(None, &f), Decision::Redirect(_)));
    }
}
