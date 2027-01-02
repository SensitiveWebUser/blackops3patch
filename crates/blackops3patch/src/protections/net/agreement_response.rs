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
        i.names_another()
            .then_some(Evidence::of(AgreementResponseClass::ForAnother))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::carried_ids::testkit::flags_only_another;

    #[test]
    fn net_054_flags_only_another() {
        flags_only_another::<AgreementResponse>(AgreementResponseClass::ForAnother);
    }
}
