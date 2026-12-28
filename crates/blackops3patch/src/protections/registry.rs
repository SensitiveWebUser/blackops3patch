// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::activity;
use super::{Lock, Mode, Stage, Switch};

macro_rules! switches {
    ($($name:ident = $id:literal, $stage:expr, $mode:expr, $lock:expr $(, $activity:ident)?;)*) => {
        $(
            pub static $name: Switch =
                Switch::new($id, $stage, $mode, $lock)$(.with_activity(&$activity::$name))?;
        )*

        pub static REGISTRY: &[&Switch] = &[$(&$name),*];
    };
}

switches! {
    NET_034 = "NET-034", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_035 = "NET-035", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_036 = "NET-036", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_037 = "NET-037", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_038 = "NET-038", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_039 = "NET-039", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_040 = "NET-040", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_041 = "NET-041", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_042 = "NET-042", Stage::Beta, Mode::Observe, Lock::Free, activity;
    NET_043 = "NET-043", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_018 = "STEAM-018", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_019 = "STEAM-019", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_020 = "STEAM-020", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_021 = "STEAM-021", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_044 = "NET-044", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_030 = "STEAM-030", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_024 = "STEAM-024", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_025 = "STEAM-025", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_027 = "STEAM-027", Stage::Beta, Mode::Observe, Lock::Free, activity;
    STEAM_031 = "STEAM-031", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_032 = "STEAM-032", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_045 = "NET-045", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_046 = "NET-046", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_047 = "NET-047", Stage::Beta, Mode::Observe, Lock::Free, activity;
    STEAM_033 = "STEAM-033", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    CFG_017 = "CFG-017", Stage::Beta, Mode::Observe, Lock::Free;
    STEAM_034 = "STEAM-034", Stage::Beta, Mode::Observe, Lock::Free, activity;
    NET_048 = "NET-048", Stage::Beta, Mode::Observe, Lock::Free, activity;
    NET_049 = "NET-049", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_050 = "NET-050", Stage::Beta, Mode::Observe, Lock::Free, activity;
    NET_051 = "NET-051", Stage::Beta, Mode::Observe, Lock::Free, activity;
    NET_052 = "NET-052", Stage::Beta, Mode::Observe, Lock::Free, activity;
    NET_053 = "NET-053", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_054 = "NET-054", Stage::Beta, Mode::Observe, Lock::Free, activity;
    NET_055 = "NET-055", Stage::Beta, Mode::Observe, Lock::Free, activity;
    NET_056 = "NET-056", Stage::Beta, Mode::Observe, Lock::Free, activity;
    STEAM_035 = "STEAM-035", Stage::Beta, Mode::Observe, Lock::Free, activity;
    STEAM_036 = "STEAM-036", Stage::Beta, Mode::Observe, Lock::Free, activity;
    STEAM_037 = "STEAM-037", Stage::Beta, Mode::Observe, Lock::Free, activity;
    STEAM_038 = "STEAM-038", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_039 = "STEAM-039", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    STEAM_040 = "STEAM-040", Stage::Beta, Mode::Observe, Lock::Free, activity;
    STEAM_041 = "STEAM-041", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
    NET_057 = "NET-057", Stage::Beta, Mode::Enforce, Lock::Free, activity;
    STEAM_042 = "STEAM-042", Stage::Stable, Mode::Enforce, Lock::Enforce, activity;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_betas_contract_matches_the_registry() {
        let free: Vec<_> = REGISTRY
            .iter()
            .filter(|s| s.stage() == Stage::Beta && s.lock() == Lock::Free)
            .collect();
        assert_eq!(
            free.iter().map(|s| s.id()).collect::<Vec<_>>(),
            contracts::protect::FREE_BETAS
        );
        for s in free {
            let enforced = contracts::protect::ENFORCED_BETAS.contains(&s.id());
            let want = if enforced {
                Mode::Enforce
            } else {
                Mode::Observe
            };
            assert_eq!(s.default_mode(), want, "{}", s.id());
        }
    }

    #[test]
    fn what_each_free_beta_counts_matches_the_contract() {
        use contracts::protect::{FREE_BETAS, RECORD_ONLY_BETAS, UNCOUNTED_BETAS};
        let betas = |want: Option<activity::ActKind>| -> Vec<_> {
            REGISTRY
                .iter()
                .filter(|s| FREE_BETAS.contains(&s.id()))
                .filter(|s| s.activity().map(activity::Activity::kind) == want)
                .map(|s| s.id())
                .collect()
        };
        assert_eq!(betas(Some(activity::ActKind::Record)), RECORD_ONLY_BETAS);
        assert_eq!(betas(None), UNCOUNTED_BETAS);
        assert_eq!(
            betas(Some(activity::ActKind::Gate)).len(),
            FREE_BETAS.len() - RECORD_ONLY_BETAS.len() - UNCOUNTED_BETAS.len()
        );
    }
}
