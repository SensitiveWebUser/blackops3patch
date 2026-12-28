// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Evidence, Protection, Switch, registry};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ConnectionInput {
    pub admitted: bool,
    pub player: bool,
    pub auth_ready: bool,
    pub busy: bool,
}

input_class! {
    pub enum ConnectionClass {
        Stranger => "session-stranger",
        NotAPlayer => "session-not-a-player",
        AuthUnavailable => "session-auth-unavailable",
        LockBusy => "session-lock-busy",
    }
}

pub struct ConnectionGate;

impl Protection for ConnectionGate {
    const ID: &'static str = "NET-057";
    type Input<'a> = ConnectionInput;
    type Class = ConnectionClass;

    fn switch() -> &'static Switch {
        &registry::NET_057
    }

    // NET-057: Connections from players who are not friends or in your lobby.
    fn inspect(i: &ConnectionInput) -> Option<Evidence<ConnectionClass>> {
        let class = match i {
            i if !i.auth_ready => ConnectionClass::AuthUnavailable,
            i if i.admitted => return None,
            i if !i.player => ConnectionClass::NotAPlayer,
            i if i.busy => ConnectionClass::LockBusy,
            _ => ConnectionClass::Stranger,
        };
        Some(Evidence { class, value: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_table() {
        use ConnectionClass::{AuthUnavailable, LockBusy, NotAPlayer, Stranger};
        for (admitted, player, auth_ready, busy, want) in [
            (true, true, true, false, None),
            (true, true, true, true, None),
            (true, false, true, false, None),
            (false, true, true, false, Some(Stranger)),
            (false, true, true, true, Some(LockBusy)),
            (false, false, true, true, Some(NotAPlayer)),
            (true, true, false, false, Some(AuthUnavailable)),
            (false, false, false, true, Some(AuthUnavailable)),
        ] {
            let i = ConnectionInput {
                admitted,
                player,
                auth_ready,
                busy,
            };
            assert_eq!(ConnectionGate::inspect(&i).map(|e| e.class), want, "{i:?}");
        }
    }

    #[test]
    fn net_057_switch_matches_id() {
        assert_eq!(ConnectionGate::switch().id(), ConnectionGate::ID);
    }
}
