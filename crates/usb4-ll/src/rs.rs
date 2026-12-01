// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Reed-Solomon codes of the USB4 Logical Layer: RS(198,194) over GF(2^8) for Gen 2 / Gen 3 (USB4 4.3.1.6) and RS(504,480) over GF(2^11) for Gen 4
//! (USB4 4.3.2.3). One generic systematic encoder and a Berlekamp-Massey / Chien / Forney decoder with the roots alpha^0 .. alpha^(2t-1).
//! The first symbol of a message is the highest-degree coefficient, so the redundancy symbols come out in wire order (P3 / P23 first).

/// A Galois field GF(2^m) with a primitive polynomial.
#[derive(Clone, Debug)]
pub struct Gf {
    pub m: u32,
    pub poly: u32,
    exp: Vec<u32>,
    log: Vec<u32>,
}

impl Gf {
    pub fn new(m: u32, poly: u32) -> Gf {
        let q = 1usize << m;
        let mut exp = vec![0u32; 2 * q];
        let mut log = vec![0u32; q];
        let mut x = 1u32;
        for i in 0..q - 1 {
            exp[i] = x;
            log[x as usize] = i as u32;
            x <<= 1;
            if x & (1 << m) != 0 {
                x ^= poly;
            }
        }
        for i in q - 1..2 * q {
            exp[i] = exp[i - (q - 1)];
        }
        Gf { m, poly, exp, log }
    }

    /// GF(2^8), p(x) = x^8 + x^4 + x^3 + x^2 + 1 (USB4 4.3.1.6).
    pub fn gf256() -> Gf {
        Gf::new(8, 0x11d)
    }

    /// GF(2^11), p(x) = x^11 + x^2 + 1 (USB4 4.3.2.3).
    pub fn gf2048() -> Gf {
        Gf::new(11, 0x805)
    }

    pub fn mul(&self, a: u32, b: u32) -> u32 {
        if a == 0 || b == 0 { 0 } else { self.exp[(self.log[a as usize] + self.log[b as usize]) as usize] }
    }

    pub fn div(&self, a: u32, b: u32) -> u32 {
        assert!(b != 0);
        if a == 0 { 0 } else { self.exp[(self.log[a as usize] + (1 << self.m) - 1 - self.log[b as usize]) as usize] }
    }

    pub fn inv(&self, a: u32) -> u32 {
        self.div(1, a)
    }

    /// alpha^i for any i >= 0.
    pub fn alpha(&self, i: usize) -> u32 {
        self.exp[i % ((1 << self.m) - 1)]
    }
}

/// Result of decoding one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decode {
    /// The block was a code word (no error).
    Clean,
    /// This many symbols were corrected.
    Corrected(usize),
    /// Detectable and uncorrectable (an RDE error, USB4 4.4.2).
    Uncorrectable,
}

/// A systematic RS(n, n - 2t) code with generator g(x) = prod_{k=0}^{2t-1} (x - alpha^k).
#[derive(Clone, Debug)]
pub struct Rs {
    pub gf: Gf,
    pub n: usize,
    pub t: usize,
    /// Generator coefficients, highest degree first: x^2t + g[1] x^(2t-1) + ... + g[2t] (g[0] = 1).
    pub g: Vec<u32>,
}

impl Rs {
    pub fn new(gf: Gf, n: usize, t: usize) -> Rs {
        let mut p: Vec<u32> = vec![1];
        for k in 0..2 * t {
            let r = gf.alpha(k);
            // multiply p(x) by (x - r) = (x + r)
            let mut q = vec![0u32; p.len() + 1];
            for (i, &c) in p.iter().enumerate() {
                q[i] ^= c;
                q[i + 1] ^= gf.mul(c, r);
            }
            p = q;
        }
        Rs { gf, n, t, g: p }
    }

    /// RS(198,194) over GF(2^8) of Gen 2 / Gen 3.
    pub fn gen23() -> Rs {
        Rs::new(Gf::gf256(), 198, 2)
    }

    /// RS(504,480) over GF(2^11) of Gen 4.
    pub fn gen4() -> Rs {
        Rs::new(Gf::gf2048(), 504, 12)
    }

    pub fn k(&self) -> usize {
        self.n - 2 * self.t
    }

    /// The 2t redundancy symbols of `msg` (k symbols, first symbol first), in wire order.
    pub fn parity(&self, msg: &[u32]) -> Vec<u32> {
        assert_eq!(msg.len(), self.k());
        let r = 2 * self.t;
        let mut rem = vec![0u32; r];
        for &m in msg {
            let fb = m ^ rem[0];
            for i in 0..r - 1 {
                rem[i] = rem[i + 1] ^ self.gf.mul(fb, self.g[i + 1]);
            }
            rem[r - 1] = self.gf.mul(fb, self.g[r]);
        }
        rem
    }

    pub fn encode(&self, msg: &[u32]) -> Vec<u32> {
        let mut v = msg.to_vec();
        v.extend(self.parity(msg));
        v
    }

    fn syndromes(&self, cw: &[u32]) -> Vec<u32> {
        (0..2 * self.t)
            .map(|j| {
                let a = self.gf.alpha(j);
                cw.iter().fold(0u32, |acc, &c| self.gf.mul(acc, a) ^ c)
            })
            .collect()
    }

    /// Decode in place. A block with more than `t` symbol errors is reported `Uncorrectable` whenever the decoder detects it (it can also, with the
    /// usual probability of any bounded-distance decoder, be miscorrected into another code word).
    pub fn decode(&self, cw: &mut [u32]) -> Decode {
        assert_eq!(cw.len(), self.n);
        let gf = &self.gf;
        let s = self.syndromes(cw);
        if s.iter().all(|&x| x == 0) {
            return Decode::Clean;
        }
        // Berlekamp-Massey
        let mut c = vec![1u32];
        let mut b = vec![1u32];
        let (mut l, mut m, mut bb) = (0usize, 1usize, 1u32);
        for nn in 0..2 * self.t {
            let mut d = s[nn];
            for i in 1..=l.min(c.len() - 1) {
                d ^= gf.mul(c[i], s[nn - i]);
            }
            if d == 0 {
                m += 1;
            } else if 2 * l <= nn {
                let tmp = c.clone();
                let coef = gf.div(d, bb);
                if c.len() < b.len() + m {
                    c.resize(b.len() + m, 0);
                }
                for (i, &bv) in b.iter().enumerate() {
                    c[i + m] ^= gf.mul(coef, bv);
                }
                l = nn + 1 - l;
                b = tmp;
                bb = d;
                m = 1;
            } else {
                let coef = gf.div(d, bb);
                if c.len() < b.len() + m {
                    c.resize(b.len() + m, 0);
                }
                for (i, &bv) in b.iter().enumerate() {
                    c[i + m] ^= gf.mul(coef, bv);
                }
                m += 1;
            }
        }
        if l > self.t {
            return Decode::Uncorrectable;
        }
        c.resize(l + 1, 0);
        // Chien search: position p (0 = first symbol) has locator X = alpha^(n-1-p); root of C at X^-1.
        let mut locs = Vec::new();
        let q1 = (1usize << gf.m) - 1;
        for p in 0..self.n {
            let e = self.n - 1 - p;
            let xinv = gf.alpha((q1 - e % q1) % q1);
            let mut v = 0u32;
            let mut pw = 1u32;
            for &co in c.iter() {
                v ^= gf.mul(co, pw);
                pw = gf.mul(pw, xinv);
            }
            if v == 0 {
                locs.push(p);
            }
        }
        if locs.len() != l {
            return Decode::Uncorrectable;
        }
        // Omega(x) = S(x) C(x) mod x^2t
        let mut omega = vec![0u32; 2 * self.t];
        for i in 0..2 * self.t {
            let mut v = 0u32;
            for j in 0..=i.min(l) {
                v ^= gf.mul(c[j], s[i - j]);
            }
            omega[i] = v;
        }
        for &p in &locs {
            let e = self.n - 1 - p;
            let x = gf.alpha(e);
            let xinv = gf.inv(x);
            // Omega(xinv)
            let mut num = 0u32;
            let mut pw = 1u32;
            for &o in omega.iter() {
                num ^= gf.mul(o, pw);
                pw = gf.mul(pw, xinv);
            }
            // C'(xinv): derivative keeps odd-degree terms
            let mut den = 0u32;
            let mut pw = 1u32; // xinv^(i-1)
            for i in 1..c.len() {
                if i % 2 == 1 {
                    den ^= gf.mul(c[i], pw);
                }
                pw = gf.mul(pw, xinv);
            }
            if den == 0 {
                return Decode::Uncorrectable;
            }
            // first consecutive root b = 0: e = X^(1-b) * Omega(X^-1) / C'(X^-1) = X * Omega / C'
            let ev = gf.mul(x, gf.div(num, den));
            cw[p] ^= ev;
        }
        if self.syndromes(cw).iter().any(|&x| x != 0) {
            return Decode::Uncorrectable;
        }
        Decode::Corrected(locs.len())
    }
}
