// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Net resolution for generated models: the strength-free subset of `carc-interp`'s
//! `resolve_net` (`sched.rs`), which follows IEEE 1800-2023 section 28.12. A design with drive
//! strengths or a user resolution function is refused by the generator.

use super::bitvec::{Bit, BitVec};

/// Resolution kinds, numbered as the generator emits them.
pub const WIRE: u8 = 0;
/// `wand`/`triand`.
pub const WAND: u8 = 1;
/// `wor`/`trior`.
pub const WOR: u8 = 2;
/// `tri0`.
pub const TRI0: u8 = 3;
/// `tri1`.
pub const TRI1: u8 = 4;
/// `trireg`.
pub const TRIREG: u8 = 5;

/// Resolve the drivers of a net bit by bit; `prev` is the net's current value (the width, and
/// the held value of a `trireg`).
pub fn resolve_net(res: u8, drivers: &[(usize, BitVec)], prev: &BitVec) -> BitVec {
    let w = prev.width();
    let mut out = BitVec::zero(w);
    for i in 0..w {
        let bits: Vec<Bit> = drivers.iter().map(|d| d.1.bit(i)).collect();
        let has = |b: Bit| bits.contains(&b);
        let any_unknown = has(Bit::X);
        let b = match res {
            WAND => {
                if has(Bit::Zero) {
                    Bit::Zero
                } else if any_unknown {
                    Bit::X
                } else if has(Bit::One) {
                    Bit::One
                } else {
                    Bit::Z
                }
            }
            WOR => {
                if has(Bit::One) {
                    Bit::One
                } else if any_unknown {
                    Bit::X
                } else if has(Bit::Zero) {
                    Bit::Zero
                } else {
                    Bit::Z
                }
            }
            _ => {
                let known: Vec<Bit> = bits.iter().copied().filter(|b| *b != Bit::Z).collect();
                if known.is_empty() {
                    Bit::Z
                } else if known.iter().all(|b| *b == known[0]) && known[0] != Bit::X {
                    known[0]
                } else {
                    Bit::X
                }
            }
        };
        let b = match (res, b) {
            (TRI0, Bit::Z) => Bit::Zero,
            (TRI1, Bit::Z) => Bit::One,
            (TRIREG, Bit::Z) => prev.bit(i),
            (_, b) => b,
        };
        out.set_bit(i, b);
    }
    out
}
