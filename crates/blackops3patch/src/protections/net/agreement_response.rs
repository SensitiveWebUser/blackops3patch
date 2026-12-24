// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::CarriedXuidInput;
use crate::protections::{Evidence, Protection, Switch, registry};

input_class! {
    pub enum AgreementResponseClass {
        ForAnother => "agreement-response-for-another",
    }
}

pub struct AgreementResponse;

impl Protection for AgreementResponse {
    const ID: &'static str = "NET-054";
    type Input<'a> = CarriedXuidInput;
    type Class = AgreementResponseClass;

    fn switch() -> &'static Switch {
        &registry::NET_054
    }

    // NET-054: A player answering a join question for someone else.
    fn inspect(i: &CarriedXuidInput) -> Option<Evidence<AgreementResponseClass>> {
        i.names_another().then_some(Evidence {
            class: AgreementResponseClass::ForAnother,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;

    const A: u64 = 0x0110_0000_0000_0001;
    const B: u64 = 0x0110_0000_0000_0002;
    const GUEST: u64 = 0x9C3E_5A71_D204_8B6F;

    fn input(carried_xuid: u64, sender: u64) -> CarriedXuidInput {
        CarriedXuidInput {
            parse_ok: true,
            carried_xuid,
            sender,
            carried_is_member: true,
        }
    }

    fn flagged(i: CarriedXuidInput) -> bool {
        AgreementResponse::inspect(&i).is_some()
    }

    #[test]
    fn an_own_answer_passes() {
        assert!(!flagged(input(A, A)));
    }

    #[test]
    fn an_answer_for_another_is_flagged() {
        let ev = AgreementResponse::inspect(&input(B, A)).unwrap();
        assert_eq!(ev.class, AgreementResponseClass::ForAnother);
        assert_eq!(ev.value, None);
    }

    #[test]
    fn an_answer_for_a_guest_passes() {
        assert!(!flagged(input(GUEST, A)));
    }

    #[test]
    fn class_name_is_agreement_response_for_another() {
        assert_eq!(
            AgreementResponseClass::ForAnother.name(),
            "agreement-response-for-another"
        );
    }

    #[test]
    fn net_054_switch_matches_id() {
        assert_eq!(AgreementResponse::switch().id(), AgreementResponse::ID);
    }
}
