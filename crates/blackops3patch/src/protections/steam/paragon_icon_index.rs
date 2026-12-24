// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Evidence, Protection, Switch, registry};

pub use game_data::caps::{PARAGON_ICON_COUNT, PARAGON_ICON_MODE_STRIDE, PARAGON_ICON_RECORD};

pub const fn icon_id_in_table(id: i32) -> bool {
    (id as u32) < PARAGON_ICON_COUNT
}

/// `Some(u32::MAX)` when `ret` is not on a record boundary of the mode's block, so never accepted.
pub fn record_index(ret: usize, table: usize, mode: i32) -> Option<u32> {
    if ret == 0 {
        return None;
    }
    let index = usize::try_from(mode)
        .ok()
        .and_then(|m| m.checked_mul(PARAGON_ICON_MODE_STRIDE))
        .and_then(|o| table.checked_add(o))
        .and_then(|block| ret.checked_sub(block))
        .filter(|offset| offset % PARAGON_ICON_RECORD == 0)
        .map_or(u32::MAX, |offset| {
            u32::try_from(offset / PARAGON_ICON_RECORD).unwrap_or(u32::MAX)
        });
    Some(index)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ParagonIconInput {
    pub id: i32,
    pub record: Option<u32>,
}

input_class! {
    pub enum ParagonIconIndexClass {
        IdOutOfRange => "paragon-icon-id-range",
        NoRecord => "paragon-icon-no-record",
        PastEnd => "paragon-icon-past-end",
    }
}

pub struct ParagonIconIndex;

impl Protection for ParagonIconIndex {
    const ID: &'static str = "STEAM-025";
    type Input<'a> = ParagonIconInput;
    type Class = ParagonIconIndexClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_025
    }

    // STEAM-025: Player icon IDs outside their table.
    fn inspect(i: &ParagonIconInput) -> Option<Evidence<ParagonIconIndexClass>> {
        let class = if !icon_id_in_table(i.id) {
            ParagonIconIndexClass::IdOutOfRange
        } else {
            match i.record {
                None => ParagonIconIndexClass::NoRecord,
                Some(r) if r >= PARAGON_ICON_COUNT => ParagonIconIndexClass::PastEnd,
                Some(_) => return None,
            }
        };
        Some(Evidence { class, value: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;

    fn class(id: i32, record: Option<u32>) -> Option<ParagonIconIndexClass> {
        ParagonIconIndex::inspect(&ParagonIconInput { id, record }).map(|e| e.class)
    }

    #[test]
    fn id_boundary_table() {
        let table: [(i32, bool); 8] = [
            (-1, false),
            (i32::MIN, false),
            (0, true),
            (1, true),
            (63, true),
            (64, false),
            (255, false),
            (i32::MAX, false),
        ];
        for (id, want) in table {
            assert_eq!(icon_id_in_table(id), want, "{id}");
        }
    }

    #[test]
    fn steam_025_refuses_an_id_outside_the_table_whatever_the_lookup_said() {
        for id in [-1, i32::MIN, 64, 255, i32::MAX] {
            for record in [None, Some(0), Some(63)] {
                assert_eq!(
                    class(id, record),
                    Some(ParagonIconIndexClass::IdOutOfRange),
                    "{id}"
                );
            }
        }
    }

    #[test]
    fn steam_025_passes_a_found_record() {
        for (id, record) in [(0, 0), (1, 5), (63, 63)] {
            assert_eq!(class(id, Some(record)), None, "{id}");
        }
    }

    #[test]
    fn steam_025_refuses_a_null_lookup_and_the_one_past_the_end() {
        assert_eq!(class(0, None), Some(ParagonIconIndexClass::NoRecord));
        assert_eq!(class(63, Some(64)), Some(ParagonIconIndexClass::PastEnd));
        assert_eq!(
            class(5, Some(u32::MAX)),
            Some(ParagonIconIndexClass::PastEnd)
        );
    }

    #[test]
    fn record_index_maps_the_lookup_result() {
        let table = 0x1000_0000usize;
        let block1 = table + PARAGON_ICON_MODE_STRIDE;
        assert_eq!(record_index(0, table, 1), None);
        assert_eq!(record_index(block1, table, 1), Some(0));
        assert_eq!(
            record_index(block1 + 63 * PARAGON_ICON_RECORD, table, 1),
            Some(63)
        );
        assert_eq!(
            record_index(
                block1 + PARAGON_ICON_COUNT as usize * PARAGON_ICON_RECORD,
                table,
                1
            ),
            Some(PARAGON_ICON_COUNT)
        );
        assert_eq!(record_index(block1 + 4, table, 1), Some(u32::MAX));
        assert_eq!(record_index(table, table, 1), Some(u32::MAX));
        assert_eq!(record_index(block1, table, -1), Some(u32::MAX));
    }

    #[test]
    fn class_names_are_fixed() {
        assert_eq!(
            ParagonIconIndexClass::IdOutOfRange.name(),
            "paragon-icon-id-range"
        );
        assert_eq!(
            ParagonIconIndexClass::NoRecord.name(),
            "paragon-icon-no-record"
        );
        assert_eq!(
            ParagonIconIndexClass::PastEnd.name(),
            "paragon-icon-past-end"
        );
    }

    #[test]
    fn steam_025_switch_matches_id() {
        assert_eq!(ParagonIconIndex::switch().id(), ParagonIconIndex::ID);
    }

    proptest! {
        #[test]
        fn steam_025_inspect_never_panics(id in any::<i32>(), record in any::<Option<u32>>()) {
            let _ = ParagonIconIndex::inspect(&ParagonIconInput { id, record });
        }

        #[test]
        fn steam_025_passes_only_an_in_range_id_with_its_record(
            id in any::<i32>(),
            record in any::<Option<u32>>(),
        ) {
            let pass = class(id, record).is_none();
            let want = (0..PARAGON_ICON_COUNT as i32).contains(&id) && record.is_some_and(|r| r < PARAGON_ICON_COUNT);
            prop_assert_eq!(pass, want);
        }

        #[test]
        fn record_index_never_panics(ret in any::<usize>(), table in any::<usize>(), mode in any::<i32>()) {
            let _ = record_index(ret, table, mode);
        }
    }
}
