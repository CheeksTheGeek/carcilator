// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Result-shape rules for bit-vector ops, shared by the builder and the verifier.

use crate::ops::{BinOp, UnOp};
use crate::types::BitsInfo;

/// Shape of `op a`.
pub fn un_shape(op: UnOp, a: BitsInfo) -> BitsInfo {
    if op.is_reduction() {
        BitsInfo {
            width: 1,
            signed: false,
            four_state: a.four_state,
        }
    } else {
        a
    }
}

/// Shape of `a op b` (operand width rules are checked by the verifier).
pub fn bin_shape(op: BinOp, a: BitsInfo, b: BitsInfo) -> BitsInfo {
    let fs = a.four_state || b.four_state;
    if op.is_compare() || op.is_logical() {
        BitsInfo {
            width: 1,
            signed: false,
            four_state: fs,
        }
    } else if op.is_shift_or_pow() {
        BitsInfo {
            width: a.width,
            signed: a.signed,
            four_state: fs,
        }
    } else {
        BitsInfo {
            width: a.width,
            signed: a.signed && b.signed,
            four_state: fs,
        }
    }
}

/// Shape of `c ? a : b`.
pub fn mux_shape(c: BitsInfo, a: BitsInfo, b: BitsInfo) -> BitsInfo {
    BitsInfo {
        width: a.width,
        signed: a.signed && b.signed,
        four_state: a.four_state || b.four_state || c.four_state,
    }
}

/// Shape of a concatenation.
pub fn concat_shape(parts: &[BitsInfo]) -> BitsInfo {
    BitsInfo {
        width: parts.iter().map(|p| p.width).sum(),
        signed: false,
        four_state: parts.iter().any(|p| p.four_state),
    }
}
