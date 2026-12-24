// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

use zeroize::{ZeroizeOnDrop, Zeroizing};

pub struct ClassKey(Zeroizing<[u8; 16]>);

impl ZeroizeOnDrop for ClassKey {}

impl fmt::Debug for ClassKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl ClassKey {
    pub fn from_bytes(b: [u8; 16]) -> Self {
        Self(Zeroizing::new(b))
    }

    pub(crate) fn bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

#[cfg(test)]
impl ClassKey {
    pub fn expose(&self) -> [u8; 16] {
        *self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_key_debug_is_redacted() {
        let c = ClassKey::from_bytes([0x5a; 16]);
        assert_eq!(format!("{c:?}"), "<redacted>");
        assert_eq!(c.expose(), [0x5a; 16]);
    }
}
