// SPDX-License-Identifier: GPL-3.0-or-later
//! 64 GT/s symbol-level coding: Gray coding (4.2.3.1.3 p.343), precoding on aligned 2-bit groups (4.2.3.1.4 p.345, Tables 4-7, 4-8)
//! and the PAM4 level (Fig 4-24 p.343: after Gray coding the 2-bit value is the voltage level number, 00 = level 0 ... 10 = level 3).

/// Gray code of a 2-bit value: `P1 = G1`, `P0 = G1 ^ G0` (00, 01, 10, 11 become 00, 01, 11, 10).
pub fn gray(g: u8) -> u8 {
    let g1 = (g >> 1) & 1;
    (g1 << 1) | (g1 ^ (g & 1))
}

/// The receive-side Gray decode: `G1 = P1`, `G0 = P1 ^ P0`.
pub fn ungray(p: u8) -> u8 {
    let p1 = (p >> 1) & 1;
    (p1 << 1) | (p1 ^ (p & 1))
}

/// Transmit precode of one 2-bit unit: `T[n] = (P[n] - T[n-1]) mod 4`.
pub fn precode(p: u8, t_prev: u8) -> u8 {
    p.wrapping_sub(t_prev) & 3
}

/// Receive precode: `P'[n] = (R[n] + R[n-1]) mod 4`.
pub fn deprecode(r: u8, r_prev: u8) -> u8 {
    (r + r_prev) & 3
}

/// One lane's PAM4 transmit chain. A symbol goes out as four 2-bit units, `S1S0` first.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pam4Tx {
    pub precode: bool,
    t_prev: u8,
}

impl Pam4Tx {
    pub fn new(precode: bool) -> Self {
        Pam4Tx { precode, t_prev: 0 }
    }

    /// The four wire levels of a symbol. `scrambled`: the symbol went through the scrambler (and so is Gray coded and precoded);
    /// an unscrambled symbol is only mapped to levels and resets the precoder memory to 00b (p.345).
    pub fn symbol(&mut self, b: u8, scrambled: bool) -> [u8; 4] {
        let mut o = [0u8; 4];
        for (k, l) in o.iter_mut().enumerate() {
            let g = (b >> (2 * k)) & 3;
            if scrambled {
                let p = gray(g);
                *l = if self.precode {
                    let t = precode(p, self.t_prev);
                    self.t_prev = t;
                    t
                } else {
                    p
                };
            } else {
                *l = g;
                self.t_prev = 0;
            }
        }
        o
    }
}

/// The receive chain.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pam4Rx {
    pub precode: bool,
    r_prev: u8,
}

impl Pam4Rx {
    pub fn new(precode: bool) -> Self {
        Pam4Rx { precode, r_prev: 0 }
    }

    /// Back from four levels to the symbol.
    pub fn symbol(&mut self, lv: [u8; 4], scrambled: bool) -> u8 {
        let mut b = 0u8;
        for (k, &r) in lv.iter().enumerate() {
            let g = if scrambled {
                let p = if self.precode { deprecode(r, self.r_prev) } else { r };
                self.r_prev = r;
                ungray(p)
            } else {
                self.r_prev = 0;
                r
            };
            b |= g << (2 * k);
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gray_is_the_p1_p0_equation() {
        assert_eq!([gray(0), gray(1), gray(2), gray(3)], [0b00, 0b01, 0b11, 0b10]);
        for v in 0..4 {
            assert_eq!(ungray(gray(v)), v);
        }
    }

    #[test]
    fn truth_tables_4_7_and_4_8() {
        // Table 4-7: rows Pn = 00, 01, 11, 10; columns Tn-1 = 00, 01, 11, 10
        let p = [0b00, 0b01, 0b11, 0b10];
        let t_prev = [0b00, 0b01, 0b11, 0b10];
        let exp: [[u8; 4]; 4] = [[0b00, 0b11, 0b01, 0b10], [0b01, 0b00, 0b10, 0b11], [0b11, 0b10, 0b00, 0b01], [0b10, 0b01, 0b11, 0b00]];
        for (r, &pn) in p.iter().enumerate() {
            for (c, &tp) in t_prev.iter().enumerate() {
                assert_eq!(precode(pn, tp), exp[r][c], "tx row {r} col {c}");
            }
        }
        // Table 4-8: rows R'n, columns R'n-1
        let exp8: [[u8; 4]; 4] = [[0b00, 0b01, 0b11, 0b10], [0b01, 0b10, 0b00, 0b11], [0b11, 0b00, 0b10, 0b01], [0b10, 0b11, 0b01, 0b00]];
        for (r, &rn) in p.iter().enumerate() {
            for (c, &rp) in t_prev.iter().enumerate() {
                assert_eq!(deprecode(rn, rp), exp8[r][c], "rx row {r} col {c}");
            }
        }
    }

    /// Table 4-9 (p.346-347): Gn 10 11 10 11 00 01 00 01 -> Pn 11 10 11 10 00 01 00 01 -> Tn 3 3 0 2 2 3 1 0; after a channel
    /// error and DFE propagation R'n = 3 2 1 1 3 2 1 0 -> P'n = 3 1 3 2 0 1 3 1 -> G'n = 10 01 10 11 00 01 10 01.
    #[test]
    fn table_4_9_example() {
        let g = [0b10, 0b11, 0b10, 0b11, 0b00, 0b01, 0b00, 0b01];
        let mut t_prev = 0;
        let mut t = vec![];
        for &x in &g {
            let p = gray(x);
            let tn = precode(p, t_prev);
            t.push(tn);
            t_prev = tn;
        }
        assert_eq!(t, [3, 3, 0, 2, 2, 3, 1, 0]);
        let rp = [3u8, 2, 1, 1, 3, 2, 1, 0];
        let mut prev = 0;
        let mut gp = vec![];
        let mut pp = vec![];
        for &r in &rp {
            let p = deprecode(r, prev);
            prev = r;
            pp.push(p);
            gp.push(ungray(p));
        }
        assert_eq!(pp, [3, 1, 3, 2, 0, 1, 3, 1]);
        assert_eq!(gp, [0b10, 0b01, 0b10, 0b11, 0b00, 0b01, 0b10, 0b01]);
    }

    #[test]
    fn symbol_chain_round_trips() {
        for precode in [false, true] {
            let (mut tx, mut rx) = (Pam4Tx::new(precode), Pam4Rx::new(precode));
            for i in 0..512u32 {
                let b = (i * 37 + 11) as u8;
                let scr = i % 7 != 0;
                let lv = tx.symbol(b, scr);
                assert!(lv.iter().all(|&l| l < 4));
                assert_eq!(rx.symbol(lv, scr), b, "precode {precode} i {i}");
            }
        }
    }
}
