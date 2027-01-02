// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

/// False if every slot is taken.
pub fn put<T>(arr: &mut [Option<T>], v: T) -> bool {
    match arr.iter_mut().find(|s| s.is_none()) {
        Some(free) => {
            *free = Some(v);
            true
        }
        None => false,
    }
}

/// Puts a value the array does not hold yet, if a slot is free.
pub fn put_new<T: PartialEq>(arr: &mut [Option<T>], v: T) {
    let v = Some(v);
    if !arr.contains(&v)
        && let Some(free) = arr.iter_mut().find(|s| s.is_none())
    {
        *free = v;
    }
}

pub enum Slot<T, const W: usize> {
    Empty([u64; W]),
    Full(T),
}

pub const fn words<T>() -> usize {
    size_of::<T>().div_ceil(size_of::<u64>())
}

impl<T, const W: usize> Slot<T, W> {
    pub const EMPTY: Self = {
        assert!(W == words::<T>() && align_of::<T>() == align_of::<u64>());
        Self::Empty([0; W])
    };

    pub fn is_none(&self) -> bool {
        matches!(self, Self::Empty(_))
    }

    pub fn as_ref(&self) -> Option<&T> {
        match self {
            Self::Empty(_) => None,
            Self::Full(t) => Some(t),
        }
    }

    pub fn as_mut(&mut self) -> Option<&mut T> {
        match self {
            Self::Empty(_) => None,
            Self::Full(t) => Some(t),
        }
    }

    pub fn take(&mut self) -> Option<T> {
        match core::mem::replace(self, Self::EMPTY) {
            Self::Empty(_) => None,
            Self::Full(t) => Some(t),
        }
    }

    pub fn clear(&mut self) {
        *self = Self::EMPTY;
    }
}

impl<'a, T, const W: usize> IntoIterator for &'a Slot<T, W> {
    type Item = &'a T;
    type IntoIter = core::option::IntoIter<&'a T>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_ref().into_iter()
    }
}

impl<'a, T, const W: usize> IntoIterator for &'a mut Slot<T, W> {
    type Item = &'a mut T;
    type IntoIter = core::option::IntoIter<&'a mut T>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_mut().into_iter()
    }
}
