// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The constant-number type used in `Const` payloads.
//!
//! carc-number (Task 3) is not merged yet. Until it is, `V3Number` is the
//! placeholder below; the swap is the single line
//! `pub type V3Number = carc_number::Number;` (plus the `ascii()` call in
//! `dump.rs`, which Task 3's `Number::ascii` must satisfy).

/// Minimal stand-in: width, sizedness, signedness and a 64-bit value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PlaceholderNumber {
    pub width: u32,
    pub sized: bool,
    pub signed: bool,
    pub value: u64,
}

impl PlaceholderNumber {
    /// Sized constant such as `8'h1`.
    pub fn sized(width: u32, value: u64) -> Self {
        PlaceholderNumber {
            width,
            sized: true,
            signed: false,
            value,
        }
    }
    /// Unsized signed constant as printed by Verilator: `?32?sh7`.
    pub fn unsized_signed(width: u32, value: u64) -> Self {
        PlaceholderNumber {
            width,
            sized: false,
            signed: true,
            value,
        }
    }
    /// V3Number::ascii() for two-state values (hex, minimal digits).
    pub fn ascii(&self) -> String {
        let sign = if self.signed { "s" } else { "" };
        if self.sized {
            format!("{}'{sign}h{:x}", self.width, self.value)
        } else {
            format!("?{}?{sign}h{:x}", self.width, self.value)
        }
    }
}

/// The one alias later tasks use.
pub type V3Number = PlaceholderNumber;
