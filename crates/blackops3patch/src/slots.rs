// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

/// The row with the same key, else an empty one, else the oldest. `of` gives a row's key and time.
pub(crate) fn row_for<'r, T, K: PartialEq>(
    rows: &'r mut [Option<T>],
    key: &K,
    of: impl Fn(&T) -> (K, u64),
) -> Option<&'r mut Option<T>> {
    let rank = |r: &Option<T>| {
        let r = r.as_ref().map(&of);
        (
            r.as_ref().is_none_or(|(k, _)| k != key),
            r.map(|(_, at)| at),
        )
    };
    rows.iter_mut().min_by_key(|r| rank(r))
}

/// Puts `v` in the row [`row_for`] gives.
pub(crate) fn put_for<T, K: PartialEq>(rows: &mut [Option<T>], v: T, of: impl Fn(&T) -> (K, u64)) {
    let (key, _) = of(&v);
    if let Some(r) = row_for(rows, &key, of) {
        *r = Some(v);
    }
}
