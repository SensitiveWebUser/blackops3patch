// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth_engine::class::PeerAuthClass;

use crate::protections::{
    Decision, Evidence, InputClass, Protection, Switch, Telemetry, check, registry,
};

impl InputClass for PeerAuthClass {
    fn name(self) -> &'static str {
        match self {
            PeerAuthClass::DatagramLength => "datagram-length",
            PeerAuthClass::DatagramNoSession => "datagram-no-session",
            PeerAuthClass::DatagramTag => "datagram-tag",
            PeerAuthClass::DatagramReplay => "datagram-replay",
            PeerAuthClass::DatagramIdentity => "datagram-identity",
            PeerAuthClass::ImTrailerMissing => "im-trailer-missing",
            PeerAuthClass::ImNoSession => "im-no-session",
            PeerAuthClass::ImTag => "im-tag",
            PeerAuthClass::ImReplay => "im-replay",
            PeerAuthClass::ImIdentity => "im-identity",
            PeerAuthClass::HandshakeMalformed => "handshake-malformed",
            PeerAuthClass::HandshakeConfirm => "handshake-confirm",
            PeerAuthClass::HandshakeRate => "handshake-rate",
        }
    }
    fn code(self) -> u8 {
        self as u8
    }
}

impl crate::protections::activity::ClassTable for PeerAuthClass {
    const VARIANTS: &'static [Self] = &PeerAuthClass::ALL;
}

pub struct PeerAuth;

impl Protection for PeerAuth {
    const ID: &'static str = "NET-045";
    type Input<'a> = PeerAuthClass;
    type Class = PeerAuthClass;

    fn switch() -> &'static Switch {
        &registry::NET_045
    }

    // NET-045: Forged traffic, password guessing and players posing as others.
    fn inspect(input: &PeerAuthClass) -> Option<Evidence<PeerAuthClass>> {
        Some(Evidence {
            class: *input,
            value: None,
        })
    }
}

#[inline]
pub fn fire(class: PeerAuthClass, t: &impl Telemetry) -> Decision {
    check::<PeerAuth>(&registry::NET_045, &class, t)
}

#[inline]
pub fn opened(t: &impl Telemetry) {
    crate::protections::activity::NET_045.passed(t);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::{CountOnly, Lock, Mode, Stage};

    #[test]
    fn peer_auth_class_names_unique() {
        let mut names: Vec<&str> = PeerAuthClass::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(names.len(), 13);
        assert!(
            names.iter().all(|n| {
                !n.is_empty() && n.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
            })
        );
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 13);
    }

    #[test]
    fn net_045_counts_each_class_under_its_own_reason() {
        use crate::protections::activity::NET_045;
        use crate::protections::recording::{Recording, serial};
        let _serial = serial();
        let t = Recording::new();
        let _ = NET_045.take();
        for c in PeerAuthClass::ALL {
            assert_eq!(fire(c, &t), Decision::Block, "{}", c.name());
            let s = NET_045.take();
            assert_eq!((s.checked, s.passed, s.acted, s.would), (1, 0, 1, 0));
            for (code, &n) in s.reasons.iter().enumerate() {
                assert_eq!(n, u32::from(code == c as usize), "{} at {code}", c.name());
            }
        }
    }

    #[test]
    fn peer_auth_reports_activity() {
        use crate::protections::activity::NET_045;
        use crate::protections::recording::{Recording, serial};
        let _serial = serial();
        let t = Recording::new();
        let _ = NET_045.take();
        opened(&t);
        assert_eq!(fire(PeerAuthClass::DatagramReplay, &t), Decision::Block);
        let s = NET_045.take();
        assert_eq!((s.checked, s.passed, s.acted), (2, 1, 1));
        assert_eq!(s.reasons[PeerAuthClass::DatagramReplay as usize], 1);
    }

    #[test]
    fn net_045_fire_blocks_every_class() {
        for c in PeerAuthClass::ALL {
            assert_eq!(fire(c, &CountOnly), Decision::Block, "{}", c.name());
        }
    }

    #[test]
    fn net_045_gate_follows_the_switch_mode() {
        for (mode, want) in [
            (Mode::Off, Decision::Continue),
            (Mode::Observe, Decision::Continue),
            (Mode::Enforce, Decision::Block),
        ] {
            let sw = Switch::new("TST-945", Stage::Beta, mode, Lock::Free);
            let got = check::<PeerAuth>(&sw, &PeerAuthClass::DatagramTag, &CountOnly);
            assert_eq!(got, want, "{mode:?}");
        }
    }

    #[test]
    fn net_045_switch_matches_id() {
        assert_eq!(PeerAuth::switch().id(), PeerAuth::ID);
    }

    #[test]
    fn net_045_fire_line_names_the_class_and_nothing_else() {
        use crate::protections::LOG_PERIOD_MS;
        use crate::protections::recording::Recording;
        let sw = Switch::new("NET-045", Stage::Stable, Mode::Enforce, Lock::Enforce);
        let t = Recording::new();
        for (i, c) in PeerAuthClass::ALL.into_iter().enumerate() {
            t.now.set(LOG_PERIOD_MS * (i as u64 + 1));
            assert_eq!(check::<PeerAuth>(&sw, &c, &t), Decision::Block);
            assert_eq!(
                t.lines().last().map(String::as_str),
                Some(
                    format!(
                        "protect: NET-045 enforce: blocked class={} (fired {})",
                        c.name(),
                        i + 1
                    )
                    .as_str()
                )
            );
        }
        assert_eq!(t.lines().len(), PeerAuthClass::ALL.len());
    }
}
