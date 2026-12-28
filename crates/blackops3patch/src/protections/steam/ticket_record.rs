// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::P2pInput;
use crate::protections::{Evidence, Protection, Switch, registry};
use game_data::layout::p2p_ticket::{
    KIND_REQUEST, KIND_TICKET, LENGTH, RECORD_SIZE, REQUEST_SIZE, TICKET_CAP,
};

input_class! {
    pub enum TicketRecordClass {
        Short => "ticket-record-short",
        Length => "ticket-record-length",
    }
}

pub struct TicketRecord;

fn word(record: &[u8], at: usize) -> Option<u32> {
    let bytes = record.get(at..)?.first_chunk::<4>()?;
    Some(u32::from_le_bytes(*bytes))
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
    use crate::protections::InputClass;
    use proptest::prelude::*;

    fn record(kind: u32, length: u32, size: usize) -> Vec<u8> {
        let mut r = vec![0u8; size.max(8)];
        r[..4].copy_from_slice(&kind.to_le_bytes());
        r[LENGTH..LENGTH + 4].copy_from_slice(&length.to_le_bytes());
        r.truncate(size);
        r
    }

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
            let r = record(KIND_TICKET, length, size);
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
            let r = record(KIND_REQUEST, u32::MAX, size);
            assert_eq!(class(&r, size as u32), want, "{size:#x}");
        }
    }

    #[test]
    fn only_the_bytes_received_count() {
        let r = record(KIND_TICKET, 240, RECORD_SIZE);
        let short = RECORD_SIZE as u32 - 1;
        assert_eq!(class(&r, short), Some(TicketRecordClass::Short));
        assert_eq!(
            class(&r[..0x100], u32::MAX),
            Some(TicketRecordClass::Short),
            "a cut read"
        );
    }

    #[test]
    fn class_names_are_fixed() {
        assert_eq!(TicketRecordClass::Short.name(), "ticket-record-short");
        assert_eq!(TicketRecordClass::Length.name(), "ticket-record-length");
    }

    #[test]
    fn steam_042_switch_matches_id() {
        assert_eq!(TicketRecord::switch().id(), TicketRecord::ID);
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
            length: u32,
            size in 0usize..0x500,
            msg_size in 0u32..0x500,
        ) {
            let r = record(KIND_TICKET, length, size);
            if size.min(msg_size as usize) >= 4 && class(&r, msg_size).is_none() {
                prop_assert!(length <= TICKET_CAP);
                prop_assert!(size.min(msg_size as usize) >= RECORD_SIZE);
            }
        }
    }
}
