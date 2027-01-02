// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::P2pInput;
use crate::protections::{Evidence, Protection, Switch, registry};
use game_data::layout::p2p_ticket::{
    KIND_REQUEST, KIND_TICKET, LENGTH, RECORD_SIZE, REQUEST_SIZE, TICKET_CAP,
};
use game_data::memory::bytes_at;

input_class! {
    pub enum TicketRecordClass {
        Short => "ticket-record-short",
        Length => "ticket-record-length",
    }
}

pub struct TicketRecord;

fn word(record: &[u8], at: usize) -> Option<u32> {
    bytes_at(record, at).map(u32::from_le_bytes)
}

fn judge(record: &[u8]) -> Option<Evidence<TicketRecordClass>> {
    let short = |least: usize| {
        (record.len() < least).then(|| Evidence {
            class: TicketRecordClass::Short,
            value: u32::try_from(record.len()).ok(),
        })
    };
    match word(record, 0)? {
        KIND_TICKET => short(RECORD_SIZE).or_else(|| {
            let length = word(record, LENGTH)?;
            (length > TICKET_CAP).then_some(Evidence {
                class: TicketRecordClass::Length,
                value: Some(length),
            })
        }),
        KIND_REQUEST => short(REQUEST_SIZE),
        _ => None,
    }
}

impl Protection for TicketRecord {
    const ID: &'static str = "STEAM-042";
    type Input<'a> = P2pInput<'a>;
    type Class = TicketRecordClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_042
    }

    // STEAM-042: Malformed Steam ticket messages between players.
    fn inspect(i: &P2pInput<'_>) -> Option<Evidence<TicketRecordClass>> {
        let size = usize::try_from(i.msg_size).unwrap_or(usize::MAX);
        judge(i.data.get(..size).unwrap_or(i.data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attacks::fixtures::ticket_record;
    use proptest::prelude::*;

    fn class(data: &[u8], msg_size: u32) -> Option<TicketRecordClass> {
        TicketRecord::inspect(&P2pInput { data, msg_size }).map(|e| e.class)
    }

    #[test]
    fn ticket_boundary_table() {
        use TicketRecordClass::{Length, Short};
        for (length, size, want) in [
            (0, RECORD_SIZE, None),
            (240, RECORD_SIZE, None),
            (TICKET_CAP, RECORD_SIZE, None),
            (TICKET_CAP, RECORD_SIZE + 1, None),
            (TICKET_CAP + 1, RECORD_SIZE, Some(Length)),
            (0x8000_0000, RECORD_SIZE, Some(Length)),
            (u32::MAX, RECORD_SIZE, Some(Length)),
            (240, RECORD_SIZE - 1, Some(Short)),
            (240, 8, Some(Short)),
            (240, 4, Some(Short)),
            (240, 3, None),
        ] {
            let r = ticket_record(KIND_TICKET, length, size);
            assert_eq!(class(&r, size as u32), want, "{length:#x} in {size:#x}");
        }
    }

    #[test]
    fn request_boundary_table() {
        for (size, want) in [
            (4, Some(TicketRecordClass::Short)),
            (REQUEST_SIZE - 1, Some(TicketRecordClass::Short)),
            (REQUEST_SIZE, None),
            (REQUEST_SIZE + 1, None),
        ] {
            let r = ticket_record(KIND_REQUEST, u32::MAX, size);
            assert_eq!(class(&r, size as u32), want, "{size:#x}");
        }
    }

    #[test]
    fn only_the_bytes_received_count() {
        let r = ticket_record(KIND_TICKET, 240, RECORD_SIZE);
        let short = RECORD_SIZE as u32 - 1;
        assert_eq!(class(&r, short), Some(TicketRecordClass::Short));
        assert_eq!(
            class(&r[..0x100], u32::MAX),
            Some(TicketRecordClass::Short),
            "a cut read"
        );
    }

    proptest! {
        #[test]
        fn steam_042_leaves_other_kinds_alone(
            data in prop::collection::vec(any::<u8>(), 0..64),
            msg_size: u32,
        ) {
            let kind = data.first_chunk::<4>().map(|k| u32::from_le_bytes(*k));
            if !matches!(kind, Some(KIND_TICKET | KIND_REQUEST)) {
                prop_assert_eq!(class(&data, msg_size), None);
            }
        }

        #[test]
        fn steam_042_passes_only_a_ticket_that_fits(
            length in prop_oneof![0..=TICKET_CAP, TICKET_CAP - 4..TICKET_CAP + 4, any::<u32>()],
            size in prop_oneof![4usize..0x500, RECORD_SIZE - 8..RECORD_SIZE + 8],
            msg_size in prop_oneof![4usize..0x500, RECORD_SIZE - 8..RECORD_SIZE + 8],
        ) {
            let r = ticket_record(KIND_TICKET, length, size);
            let fits = size.min(msg_size) >= RECORD_SIZE && length <= TICKET_CAP;
            prop_assert_eq!(class(&r, msg_size as u32).is_none(), fits);
        }
    }
}
