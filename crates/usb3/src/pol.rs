// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Lane polarity at the receiver of a Gen 1 port (USB3 6.4.2.1, 6.13.7, PIPE 8.17): the board may swap the differential pair of a lane, so every bit of its 10-bit code groups
//! arrives complemented; the receiver finds it from the D10.2 symbols of the TSEQ (they arrive as D21.5) and inverts the lane back (the PHY's `RxPolarity`, driven by the MAC;
//! the net inversion is "pair swapped" XOR "RxPolarity"). The MACs of the models work on symbols, so this shim is the line and PHY between them: it encodes the symbols of a
//! lane into code groups, complements them when the net inversion is set and decodes them again (an invalid group is the SUB symbol K28.4, 6.3.1.4).

use crate::code::{Dec, Rd, SUB, decode, encode};
use crate::mac::Item;
use crate::sym::Sym;

#[derive(Clone, Copy, Debug, Default)]
struct PolLane {
    enc_rd: Rd,
    dec_rd: Rd,
    /// The next group may start at either disparity (after electrical idle or a change of the net inversion).
    free: bool,
    was_inv: bool,
}

impl PolLane {
    fn idle(&mut self) {
        *self = PolLane { free: true, ..Default::default() };
    }

    fn pass(&mut self, s: Sym, inv: bool) -> Sym {
        let Some((g, rd)) = encode(s.d, s.k, self.enc_rd) else { return s };
        self.enc_rd = rd;
        if !inv {
            self.was_inv = false;
            return s;
        }
        if !self.was_inv {
            self.free = true;
        }
        self.was_inv = true;
        let g = !g & 0x3ff;
        let (mut d, mut r) = decode(g, self.dec_rd);
        if self.free && !matches!(d, Dec::Ok { .. }) {
            let (d2, r2) = decode(g, self.dec_rd.flip());
            if matches!(d2, Dec::Ok { .. }) {
                d = d2;
                r = r2;
            }
        }
        self.free = false;
        self.dec_rd = r;
        match d {
            Dec::Ok { d, k } | Dec::Disp { d, k } => Sym { d, k },
            Dec::Invalid => Sym::k(SUB),
        }
    }
}

/// The two lanes of one receiving port.
#[derive(Clone, Copy, Debug, Default)]
pub struct PolShim {
    lane: [PolLane; 2],
}

impl PolShim {
    /// What the port's MAC sees: `swapped[l]` the board swap of lane `l`, `rx_pol[l]` the `RxPolarity` the MAC drives for it.
    /// Gen 2 (`gen2`, 6.4.2.2): a swapped pair complements every bit of a 128b/132b block, the block header included: a control block (1100b) arrives as 0011b, a data block, and
    /// every symbol is complemented (the SYNC identifier 00h arrives as FFh); there is no code group state.
    pub fn pass(&mut self, it: Item, swapped: [bool; 2], rx_pol: [bool; 2], gen2: bool) -> Item {
        let inv = [swapped[0] ^ rx_pol[0], swapped[1] ^ rx_pol[1]];
        if gen2 {
            let f = |s: Sym, i: bool| if i { Sym { d: !s.d, k: !s.k } } else { s };
            return match it {
                Item::Sym(s) => Item::Sym(f(s, inv[0])),
                Item::Sym2(a, b) => Item::Sym2(f(a, inv[0]), f(b, inv[1])),
                Item::Sym2One(l, s) => Item::Sym2One(l, f(s, inv[usize::from(l != 0)])),
                other => other,
            };
        }
        match it {
            Item::Sym(s) => Item::Sym(self.lane[0].pass(s, inv[0])),
            Item::Sym2(a, b) => Item::Sym2(self.lane[0].pass(a, inv[0]), self.lane[1].pass(b, inv[1])),
            Item::Sym2One(l, s) => {
                let i = usize::from(l != 0);
                Item::Sym2One(l, self.lane[i].pass(s, inv[i]))
            }
            other => {
                // LFPS and electrical idle are levels of the pair: polarity does not matter to them; the next symbol starts a new stream
                self.lane[0].idle();
                self.lane[1].idle();
                other
            }
        }
    }
}
