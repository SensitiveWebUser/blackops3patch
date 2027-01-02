// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]
#![cfg_attr(test, allow(clippy::arithmetic_side_effects))]

#[macro_export]
macro_rules! named {
    ($vis:vis enum $t:ident { $($variant:ident => $name:expr,)+ }) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u8)]
        $vis enum $t {
            $($variant,)+
        }

        impl $t {
            $vis const ALL: [Self; [$($name),+].len()] = [$(Self::$variant),+];

            $vis const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }

            $vis const fn index(self) -> usize {
                self as usize
            }
        }
    };
}

pub mod adr;
pub mod class;
pub mod driver;
pub mod engine;
pub mod event;
pub mod locks;
pub mod prs;
pub mod queue;
pub mod refusal;
#[allow(unsafe_code)]
pub mod ring;
pub mod seal;
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
pub mod testkit;
pub mod worker;

#[cfg(test)]
mod flow_tests;
