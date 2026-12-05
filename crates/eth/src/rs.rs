// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Reed-Solomon codes over GF(2^10) of the RS-FEC sublayers (IEEE 802.3-2022 91.5.2.7, 108.5.2.x, 119.2.5.x): the field defined by `x^10 + x^3 + 1`, the encoder as the
//! shift register of Figure 91-5 (the parity polynomial is the remainder of `m(x) x^2t` divided by `g(x)`), the generator `g(x) = prod_{j=0}^{2t-1} (x - alpha^j)` and a
//! decoder (syndromes, Berlekamp-Massey, Chien search, Forney) that corrects up to `t` symbol errors. A codeword is the message symbols `m_{k-1} .. m_0` followed by the
//! parity symbols `p_{2t-1} .. p_0`; the first transmitted symbol is the coefficient of the highest power of `x`.
//!
//! Symbols are 10-bit values `bit 0 = alpha^0 coefficient`; in a bit stream the first bit of a symbol is its bit 0 (91.5.2.7).
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

pub const SYM_BITS: usize = 10;
const POLY: u32 = 0x409; // x^10 + x^3 + 1

/// The field GF(2^10): log / antilog tables of `alpha = x`.
pub struct Gf {
    exp: Vec<u16>,
    log: Vec<u16>,
}

impl Default for Gf {
    fn default() -> Self {
        Gf::new()
    }
}

impl Gf {
    pub fn new() -> Gf {
        let mut exp = vec![0u16; 2046];
        let mut log = vec![0u16; 1024];
        let mut x = 1u32;
        for (i, e) in exp.iter_mut().enumerate().take(1023) {
            *e = x as u16;
            log[x as usize] = i as u16;
            x <<= 1;
            if x & 0x400 != 0 {
                x ^= POLY;
            }
        }
        for i in 1023..2046 {
            exp[i] = exp[i - 1023];
        }
        Gf { exp, log }
    }
    pub fn mul(&self, a: u16, b: u16) -> u16 {
        if a == 0 || b == 0 { 0 } else { self.exp[self.log[a as usize] as usize + self.log[b as usize] as usize] }
    }
    pub fn inv(&self, a: u16) -> u16 {
        assert!(a != 0);
        self.exp[1023 - self.log[a as usize] as usize]
    }
    /// `alpha^e` for any integer exponent.
    pub fn alpha(&self, e: i64) -> u16 {
        self.exp[e.rem_euclid(1023) as usize]
    }
}

/// An RS(n, k) code: `t = (n - k) / 2`.
pub struct Rs {
    pub n: usize,
    pub k: usize,
    pub t: usize,
    pub gf: Gf,
    /// `g[i]` is the coefficient of `x^i`, `g[2t] = 1`.
    pub g: Vec<u16>,
}

/// The outcome of a decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decode {
    /// No error.
    Clean,
    /// This many symbols were corrected (1..=t).
    Corrected(usize),
    /// More than `t` symbol errors (or an inconsistent error pattern).
    Uncorrectable,
}

impl Rs {
    pub fn new(n: usize, k: usize) -> Rs {
        let gf = Gf::new();
        let t2 = n - k;
        let mut g = vec![1u16];
        for j in 0..t2 {
            let r = gf.alpha(j as i64);
            let mut ng = vec![0u16; g.len() + 1];
            for (i, &c) in g.iter().enumerate() {
                ng[i + 1] ^= c;
                ng[i] ^= gf.mul(c, r);
            }
            g = ng;
        }
        Rs { n, k, t: t2 / 2, gf, g }
    }

    /// The parity symbols `p_{2t-1} .. p_0` of the message `m_{k-1} .. m_0` (Figure 91-5).
    pub fn parity(&self, msg: &[u16]) -> Vec<u16> {
        assert_eq!(msg.len(), self.k);
        let t2 = self.n - self.k;
        let mut p = vec![0u16; t2]; // p[i] = coefficient of x^i
        for &m in msg {
            let fb = m ^ p[t2 - 1];
            for i in (1..t2).rev() {
                p[i] = p[i - 1] ^ self.gf.mul(fb, self.g[i]);
            }
            p[0] = self.gf.mul(fb, self.g[0]);
        }
        p.reverse();
        p
    }

    /// Message then parity.
    pub fn encode(&self, msg: &[u16]) -> Vec<u16> {
        let mut c = msg.to_vec();
        c.extend(self.parity(msg));
        c
    }

    fn syndromes(&self, c: &[u16]) -> Vec<u16> {
        (0..self.n - self.k)
            .map(|j| {
                let a = self.gf.alpha(j as i64);
                c.iter().fold(0u16, |s, &x| self.gf.mul(s, a) ^ x)
            })
            .collect()
    }

    /// Decode in place.
    pub fn decode(&self, c: &mut [u16]) -> Decode {
        assert_eq!(c.len(), self.n);
        let gf = &self.gf;
        let s = self.syndromes(c);
        if s.iter().all(|&x| x == 0) {
            return Decode::Clean;
        }
        // Berlekamp-Massey
        let t2 = self.n - self.k;
        let mut lam = vec![1u16];
        let mut b = vec![1u16];
        let (mut l, mut m, mut bb) = (0usize, 1usize, 1u16);
        for nn in 0..t2 {
            let mut d = s[nn];
            for i in 1..=l.min(lam.len() - 1) {
                d ^= gf.mul(lam[i], s[nn - i]);
            }
            if d == 0 {
                m += 1;
            } else {
                let coef = gf.mul(d, gf.inv(bb));
                let mut nl = lam.clone();
                if nl.len() < b.len() + m {
                    nl.resize(b.len() + m, 0);
                }
                for (i, &bi) in b.iter().enumerate() {
                    nl[i + m] ^= gf.mul(coef, bi);
                }
                if 2 * l <= nn {
                    b = lam.clone();
                    bb = d;
                    l = nn + 1 - l;
                    m = 1;
                } else {
                    m += 1;
                }
                lam = nl;
            }
        }
        lam.resize(l + 1, 0);
        if l == 0 || l > self.t {
            return Decode::Uncorrectable;
        }
        // Chien search: position q (power of x) is in error when lambda(alpha^-q) = 0
        let mut pos = Vec::new();
        for q in 0..self.n {
            let x = gf.alpha(-(q as i64));
            let v = lam.iter().rev().fold(0u16, |acc, &co| gf.mul(acc, x) ^ co);
            if v == 0 {
                pos.push(q);
            }
        }
        if pos.len() != l {
            return Decode::Uncorrectable;
        }
        // Forney (first consecutive root alpha^0): e = X * omega(X^-1) / lambda'(X^-1)
        let mut omega = vec![0u16; t2];
        for i in 0..t2 {
            let mut v = 0u16;
            for j in 0..=i.min(l) {
                v ^= gf.mul(lam[j], s[i - j]);
            }
            omega[i] = v;
        }
        for &q in &pos {
            let xi = gf.alpha(-(q as i64));
            let om = omega.iter().rev().fold(0u16, |acc, &co| gf.mul(acc, xi) ^ co);
            let mut dl = 0u16;
            let mut i = 1;
            while i < lam.len() {
                dl ^= gf.mul(lam[i], gf.alpha(-(q as i64) * (i as i64 - 1)));
                i += 2;
            }
            if dl == 0 {
                return Decode::Uncorrectable;
            }
            let e = gf.mul(gf.alpha(q as i64), gf.mul(om, gf.inv(dl)));
            c[self.n - 1 - q] ^= e;
        }
        if self.syndromes(c).iter().any(|&x| x != 0) {
            return Decode::Uncorrectable;
        }
        Decode::Corrected(pos.len())
    }

    /// Is `c` a codeword?
    pub fn is_codeword(&self, c: &[u16]) -> bool {
        self.syndromes(c).iter().all(|&x| x == 0)
    }
}

/// Symbols from a bit stream (first bit of a symbol is its bit 0); `bits.len()` is a multiple of 10.
pub fn bits_to_syms(bits: &[u8]) -> Vec<u16> {
    bits.chunks(SYM_BITS).map(|c| c.iter().enumerate().fold(0u16, |v, (i, &b)| v | (u16::from(b & 1) << i))).collect()
}

/// A bit stream from symbols.
pub fn syms_to_bits(s: &[u16]) -> Vec<u8> {
    s.iter().flat_map(|&v| (0..SYM_BITS).map(move |i| (v >> i & 1) as u8)).collect()
}
