// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Compliance and BER test patterns (USB4 8.3.2.2.1 Table 8-66, 8.3.2.2.3 Table 8-69): the generators a Port transmits after SET_TX_COMPLIANCE and the checker that
//! verifies a received pattern is the pattern its Pattern field names (a seed-agnostic check: the recurrence of the polynomial holds from the first full register on).

use crate::gen4::{Prbs11, Prts, SetTrits, Trit, SET_TRITS};

/// The Pattern field of SET_TX_COMPLIANCE (Table 8-66, bits 12:9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pat {
    Prbs31,
    Prbs15,
    Prbs9,
    Prbs7,
    Sq2,
    Sq4,
    Sq32,
    Sq128,
    Prbs11,
    Prts7,
    Prts19,
    Stairs112,
    Sq224,
}

impl Pat {
    pub fn from_code(c: u8) -> Option<Pat> {
        Some(match c {
            0 => Pat::Prbs31,
            1 => Pat::Prbs15,
            2 => Pat::Prbs9,
            3 => Pat::Prbs7,
            4 => Pat::Sq2,
            5 => Pat::Sq4,
            6 => Pat::Sq32,
            7 => Pat::Sq128,
            8 => Pat::Prbs11,
            9 => Pat::Prts7,
            10 => Pat::Prts19,
            11 => Pat::Stairs112,
            12 => Pat::Sq224,
            _ => return None,
        })
    }

    pub fn code(self) -> u8 {
        self as u8
    }

    /// Whether the pattern is a ternary (Gen 4) pattern.
    pub fn is_gen4(self) -> bool {
        matches!(self, Pat::Prbs11 | Pat::Prts7 | Pat::Prts19 | Pat::Stairs112 | Pat::Sq224)
    }

    /// `(register length, tap)` of the binary LFSR patterns: a[n] = a[n-len] XOR a[n-tap].
    fn lfsr(self) -> Option<(usize, usize)> {
        Some(match self {
            Pat::Prbs31 => (31, 28),
            Pat::Prbs15 => (15, 14),
            Pat::Prbs9 => (9, 5),
            Pat::Prbs7 => (7, 6),
            _ => return None,
        })
    }

    /// Period in bits of a square-wave pattern.
    fn sq_period(self) -> Option<usize> {
        Some(match self {
            Pat::Sq2 => 2,
            Pat::Sq4 => 4,
            Pat::Sq32 => 32,
            Pat::Sq128 => 128,
            _ => return None,
        })
    }
}

/// The transmitter of a pattern.
#[derive(Clone, Debug)]
pub struct PatGen {
    pub pat: Pat,
    hist: Vec<u8>, // last `len` bits, oldest first
    pos: usize,
    prbs: Prbs11,
    prts: Option<Prts>,
}

impl PatGen {
    pub fn new(pat: Pat, tx: usize) -> PatGen {
        let hist = pat.lfsr().map(|(n, _)| vec![1u8; n]).unwrap_or_default();
        let prts = match pat {
            Pat::Prts7 => Some(Prts::prts7(tx)),
            Pat::Prts19 => Some(Prts::prts19(tx)),
            _ => None,
        };
        PatGen { pat, hist, pos: 0, prbs: Prbs11::for_tx(tx), prts }
    }

    pub fn next_bit(&mut self) -> u8 {
        let p = self.pos;
        self.pos += 1;
        if let Some((n, tap)) = self.pat.lfsr() {
            let o = self.hist[0];
            let nb = self.hist[0] ^ self.hist[n - tap];
            self.hist.rotate_left(1);
            self.hist[n - 1] = nb;
            return o;
        }
        if let Some(per) = self.pat.sq_period() {
            return ((p % per) < per / 2) as u8;
        }
        self.prbs.next()
    }

    pub fn next_trit(&mut self) -> Trit {
        let p = self.pos;
        self.pos += 1;
        match self.pat {
            Pat::Prbs11 => 2 * self.prbs.next(),
            Pat::Prts7 | Pat::Prts19 => self.prts.as_mut().unwrap().next(),
            Pat::Stairs112 => [0u8, 1, 2, 1][(p / 112) % 4],
            Pat::Sq224 => if (p % 224) < 112 { 0 } else { 2 },
            _ => 0,
        }
    }

    /// 128 bits of a binary pattern, the first bit in bit 0.
    pub fn unit23(&mut self) -> u128 {
        (0..128).fold(0u128, |a, i| a | ((self.next_bit() as u128) << i))
    }

    pub fn set4(&mut self) -> SetTrits {
        let mut s = [0u8; SET_TRITS];
        for t in s.iter_mut() {
            *t = self.next_trit();
        }
        s
    }
}

/// Verifies that a received stream is the named pattern.
#[derive(Clone, Debug)]
pub struct PatCheck {
    pub pat: Pat,
    hist: Vec<u8>,
    n: usize,
    pub errors: u64,
    pub checked: u64,
}

impl PatCheck {
    pub fn new(pat: Pat) -> PatCheck {
        PatCheck { pat, hist: Vec::new(), n: 0, errors: 0, checked: 0 }
    }

    fn period(&self) -> usize {
        match self.pat {
            Pat::Sq2 => 2,
            Pat::Sq4 => 4,
            Pat::Sq32 => 32,
            Pat::Sq128 => 128,
            Pat::Stairs112 => 448,
            Pat::Sq224 => 224,
            Pat::Prbs11 => 2047,
            Pat::Prts7 => 2186,
            Pat::Prts19 => 3usize.pow(19) - 1,
            Pat::Prbs31 => 31,
            Pat::Prbs15 => 15,
            Pat::Prbs9 => 9,
            Pat::Prbs7 => 7,
        }
    }

    /// One received value (a bit, or a trit for Gen 4); `true` when it agrees with the pattern. The first values fill the register without a verdict.
    pub fn push(&mut self, v: u8) -> bool {
        self.n += 1;
        let ok = if let Some((len, tap)) = self.pat.lfsr() {
            // a[n] = a[n-len] ^ a[n-tap]
            if self.hist.len() >= len {
                let exp = self.hist[self.hist.len() - len] ^ self.hist[self.hist.len() - tap];
                Some(exp == v)
            } else {
                None
            }
        } else {
            match self.pat {
                Pat::Sq2 | Pat::Sq4 | Pat::Sq32 | Pat::Sq128 | Pat::Sq224 | Pat::Stairs112 => {
                    let per = self.period();
                    if self.hist.len() >= per { Some(self.hist[self.hist.len() - per] == v) } else { None }
                }
                Pat::Prbs11 => {
                    // x^11 + x^9 + 1 on the PAM2 values 0 / 2: a[n] = a[n-11] ^ a[n-9]
                    let h = &self.hist;
                    if h.len() >= 11 { Some(((h[h.len() - 11] / 2) ^ (h[h.len() - 9] / 2)) * 2 == v) } else { None }
                }
                Pat::Prts7 | Pat::Prts19 => {
                    let nn = if self.pat == Pat::Prts7 { 7 } else { 19 };
                    let h = &self.hist;
                    if h.len() >= nn { Some((h[h.len() - 2] + 2 * h[h.len() - nn]) % 3 == v) } else { None }
                }
                _ => None,
            }
        };
        self.hist.push(v);
        if self.hist.len() > 4 * self.period().min(4096) + 64 {
            let cut = self.hist.len() - self.period().min(4096) - 64;
            self.hist.drain(..cut);
        }
        match ok {
            Some(true) => {
                self.checked += 1;
                true
            }
            Some(false) => {
                self.checked += 1;
                self.errors += 1;
                false
            }
            None => true,
        }
    }

    pub fn push_unit23(&mut self, d: u128) -> bool {
        let mut ok = true;
        for i in 0..128 {
            ok &= self.push(((d >> i) & 1) as u8);
        }
        ok
    }

    pub fn push_set(&mut self, s: &SetTrits) -> bool {
        let mut ok = true;
        for &t in s.iter() {
            ok &= self.push(t);
        }
        ok
    }
}
