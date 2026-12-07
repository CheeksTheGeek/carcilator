// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Forward error correction (DP2 3.5.1.5, 3.5.2.11, 3.5.3.3): the Reed-Solomon codes RS(254,250) over GF(2^10) (8b/10b channel coding) and RS(198,194) over GF(2^8)
//! (128b/132b), their encoder and a decoder that corrects up to two symbol errors, the two-way interleave of the 8b/10b link codes into interleaved FEC blocks (Table 3-13), the
//! split of the parity symbols into parity bytes and extra bits (Tables 3-14, 3-15), the CD_ADJ code (Tables 3-16, 3-17), the FEC_DECODE_EN / FEC_DECODE_DIS control link symbol
//! sequences (Table 3-18) and the five error counters of a DPRX (3.5.3.3). The 128b/132b pre-coding (3.5.2.12) is included as a function; the mapping of RS(198,194) blocks onto
//! the PHY logical frame (super symbols, 12 CDI bits, four padding bits) is not modelled.
//!
//! Bit order (DP2 3.5.1.5.1): the 10-bit input of the FEC encoder is the 8b/10b output with bit `j` the most significant and bit `a` the least significant; the crate's code
//! groups (`c8b10b`) have `a` as bit 9, so a code group is bit-reversed to get an RS symbol (`sym10`). Which of the two interleaved encoders is "even" (E) and which "odd" (O) is
//! defined here as follows: the E block holds the codes `c[i]` of lane `i mod 2` at position `i` (and in the 1-lane case the even-numbered codes), the O block the other codes; this
//! is the reading of Figures 3-22 .. 3-25 and of the decoder numbering in 3.5.3.3 (decoder 2i processes the even-numbered RS data symbols carried over lane i).

use crate::c8b10b::{self, Rd};
use std::sync::LazyLock;

/// A Galois field GF(2^m) with the primitive element alpha = 2.
pub struct Gf {
    m: u32,
    exp: Vec<u16>,
    log: Vec<u16>,
}

impl Gf {
    pub fn new(m: u32, poly: u32) -> Gf {
        let n = (1usize << m) - 1;
        let (mut exp, mut log) = (vec![0u16; 2 * n], vec![0u16; n + 1]);
        let mut x = 1u32;
        for (i, e) in exp.iter_mut().enumerate().take(n) {
            *e = x as u16;
            log[x as usize] = i as u16;
            x <<= 1;
            if x >> m != 0 {
                x ^= poly;
            }
        }
        for i in n..2 * n {
            exp[i] = exp[i - n];
        }
        Gf { m, exp, log }
    }

    /// The field order minus one (the period of alpha).
    pub fn n(&self) -> usize {
        (1usize << self.m) - 1
    }

    pub fn mul(&self, a: u16, b: u16) -> u16 {
        if a == 0 || b == 0 { 0 } else { self.exp[self.log[a as usize] as usize + self.log[b as usize] as usize] }
    }

    pub fn div(&self, a: u16, b: u16) -> u16 {
        assert!(b != 0);
        if a == 0 { 0 } else { self.exp[self.log[a as usize] as usize + self.n() - self.log[b as usize] as usize] }
    }

    /// alpha^e.
    pub fn alpha(&self, e: usize) -> u16 {
        self.exp[e % self.n()]
    }

    pub fn log(&self, a: u16) -> usize {
        self.log[a as usize] as usize
    }
}

/// Outcome of decoding one RS block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dec {
    /// All four syndromes were zero.
    Clean,
    /// One or two symbols were corrected: (index in the block, error value XORed into the received symbol).
    Fixed(Vec<(usize, u16)>),
    /// More errors than the code can correct (or a pattern that is not a codeword at distance <= 2).
    Fail,
}

/// A systematic RS code with four parity symbols and G(x) = x^4 + g3 x^3 + g2 x^2 + g1 x + g0 = (x - 1)(x - a)(x - a^2)(x - a^3) (DP2 3.5.1.5.3, 3.5.2.11).
pub struct Rs {
    pub gf: Gf,
    /// g0 .. g3.
    pub g: [u16; 4],
}

impl Rs {
    fn new(m: u32, poly: u32) -> Rs {
        let gf = Gf::new(m, poly);
        // expand (x + 1)(x + a)(x + a^2)(x + a^3)
        let mut p = vec![1u16];
        for r in 0..4 {
            let root = gf.alpha(r);
            let mut q = vec![0u16; p.len() + 1];
            for (i, &c) in p.iter().enumerate() {
                q[i + 1] ^= c;
                q[i] ^= gf.mul(c, root);
            }
            p = q;
        }
        Rs { gf, g: [p[0], p[1], p[2], p[3]] }
    }

    /// The parity symbols `[P0, P1, P2, P3]` of `data` (Data0 first; P3 is the most significant, DP2 Figures 3-19 and 3-42).
    pub fn parity(&self, data: &[u16]) -> [u16; 4] {
        let mut r = [0u16; 4];
        for &d in data {
            let fb = d ^ r[3];
            r[3] = r[2] ^ self.gf.mul(self.g[3], fb);
            r[2] = r[1] ^ self.gf.mul(self.g[2], fb);
            r[1] = r[0] ^ self.gf.mul(self.g[1], fb);
            r[0] = self.gf.mul(self.g[0], fb);
        }
        r
    }

    fn syndromes(&self, cw: &[u16]) -> [u16; 4] {
        let mut s = [0u16; 4];
        for (j, sj) in s.iter_mut().enumerate() {
            let a = self.gf.alpha(j);
            for &c in cw {
                *sj = self.gf.mul(*sj, a) ^ c;
            }
        }
        s
    }

    /// Decode `cw` (data symbols then P3, P2, P1, P0) in place, correcting up to two symbols.
    pub fn decode(&self, cw: &mut [u16]) -> Dec {
        let gf = &self.gf;
        let n = cw.len();
        let s = self.syndromes(cw);
        if s == [0; 4] {
            return Dec::Clean;
        }
        let mut fixes: Vec<(usize, u16)> = vec![];
        // one error: S_j = e X^j
        if s[0] != 0 && s[1] != 0 {
            let x = gf.div(s[1], s[0]);
            if gf.mul(s[1], x) == s[2] && gf.mul(s[2], x) == s[3] {
                let d = gf.log(x);
                if d < n {
                    fixes.push((n - 1 - d, s[0]));
                }
            }
        }
        if fixes.is_empty() {
            let det = gf.mul(s[1], s[1]) ^ gf.mul(s[0], s[2]);
            if det == 0 {
                return Dec::Fail;
            }
            let l1 = gf.div(gf.mul(s[2], s[1]) ^ gf.mul(s[0], s[3]), det);
            let l2 = gf.div(gf.mul(s[1], s[3]) ^ gf.mul(s[2], s[2]), det);
            if l2 == 0 {
                return Dec::Fail;
            }
            let mut roots = vec![];
            for d in 0..n {
                // Lambda(x) = 1 + l1 x + l2 x^2 at x = X^-1 = alpha^-d
                let xi = gf.alpha(gf.n() - d % gf.n());
                if 1 ^ gf.mul(l1, xi) ^ gf.mul(l2, gf.mul(xi, xi)) == 0 {
                    roots.push(d);
                }
            }
            if roots.len() != 2 {
                return Dec::Fail;
            }
            let (x1, x2) = (gf.alpha(roots[0]), gf.alpha(roots[1]));
            let e1 = gf.div(s[1] ^ gf.mul(s[0], x2), x1 ^ x2);
            let e2 = s[0] ^ e1;
            fixes.push((n - 1 - roots[0], e1));
            fixes.push((n - 1 - roots[1], e2));
        }
        let mut t = cw.to_vec();
        for &(i, e) in &fixes {
            t[i] ^= e;
        }
        if self.syndromes(&t) != [0; 4] {
            return Dec::Fail;
        }
        cw.copy_from_slice(&t);
        Dec::Fixed(fixes)
    }
}

/// RS(254,250) over GF(2^10), primitive polynomial x^10 + x^3 + 1 (DP2 3.5.1.5.3).
pub static RS254: LazyLock<Rs> = LazyLock::new(|| Rs::new(10, 0x409));
/// RS(198,194) over GF(2^8), primitive polynomial x^8 + x^4 + x^3 + x^2 + 1 (DP2 3.5.2.11).
pub static RS198: LazyLock<Rs> = LazyLock::new(|| Rs::new(8, 0x11d));

/// Pre-coding of the 128b/132b serial stream (DP2 3.5.2.12): `btx[n] = a[n] xor btx[n-1]`, `btx[-1] = 0`.
pub fn precode(a: &[bool]) -> Vec<bool> {
    let mut p = false;
    a.iter().map(|&x| { p ^= x; p }).collect()
}

/// Removal of the pre-coding: `arx[n] = brx[n-1] xor brx[n]`, `brx[-1] = 0`.
pub fn deprecode(b: &[bool]) -> Vec<bool> {
    let mut p = false;
    b.iter().map(|&x| { let r = p ^ x; p = x; r }).collect()
}

// ---- 8b/10b FEC blocks ----------------------------------------------------------------------------------------------------

/// LL codes per lane in an interleaved FEC block of a 2- or 4-lane link (Table 3-13).
pub const LL_MULTI: usize = 250;
/// LL codes in an interleaved FEC block of a 1-lane link (two RS blocks, Table 3-13).
pub const LL_ONE: usize = 500;
/// Parity codes + CD_ADJ per lane after the LL codes: 5 + 1 (2- and 4-lane), 11 + 1 (1 lane).
pub const PAR_MULTI: usize = 6;
pub const PAR_ONE: usize = 12;

/// Interleaved FEC blocks between two FEC_PM link symbols (Table 3-13, 3.5.1.5.4): 256 (2 / 4 lanes) or 128 (1 lane).
pub fn blocks_per_pm(lanes: usize) -> usize {
    if lanes == 1 { 128 } else { 256 }
}

/// LL codes of an interleaved FEC block per lane for a lane count.
pub fn ll_per_block(lanes: usize) -> usize {
    if lanes == 1 { LL_ONE } else { LL_MULTI }
}

/// 8b/10b parity code groups + CD_ADJ per block and lane for a lane count.
pub fn par_per_block(lanes: usize) -> usize {
    if lanes == 1 { PAR_ONE } else { PAR_MULTI }
}

/// The RS symbol of a code group (bit j most significant, bit a least significant, DP2 3.5.1.5.1).
pub fn sym10(group: u16) -> u16 {
    (group & 0x3ff).reverse_bits() >> 6
}

/// One field of a parity byte: `(encoder 0 = E / 1 = O, parity index i of P_i, high bit, low bit, shift of the field's lsb in the byte)`.
type Fld = (u8, usize, u32, u32, u32);

/// Table 3-14 for lane 0 (or 2): bytes PB00 .. PB04 and the extra four bits (last entry).
const T14_L0: [&[Fld]; 6] = [
    &[(0, 3, 9, 2, 0)],
    &[(1, 2, 9, 3, 0)],
    &[(0, 1, 9, 5, 3), (1, 2, 2, 0, 0)],
    &[(0, 1, 4, 0, 3)],
    &[(1, 0, 7, 0, 0)],
    &[(1, 0, 9, 8, 2), (0, 3, 1, 0, 0)],
];
/// Table 3-14 for lane 1 (or 3).
const T14_L1: [&[Fld]; 6] = [
    &[(1, 3, 9, 2, 0)],
    &[(0, 2, 9, 3, 0)],
    &[(1, 1, 9, 5, 3), (0, 2, 2, 0, 0)],
    &[(1, 1, 4, 0, 3)],
    &[(0, 0, 7, 0, 0)],
    &[(0, 0, 9, 8, 2), (1, 3, 1, 0, 0)],
];
/// Table 3-15 (1 lane): PB0 .. PB10 and the extra four bits.
const T15: [&[Fld]; 12] = [
    &[(0, 3, 9, 2, 0)],
    &[(1, 3, 9, 5, 3), (0, 3, 1, 0, 1)],
    &[(1, 3, 4, 0, 3)],
    &[(0, 2, 9, 2, 0)],
    &[(1, 2, 9, 5, 3), (0, 2, 1, 0, 1)],
    &[(1, 2, 4, 0, 3)],
    &[(0, 1, 9, 2, 0)],
    &[(1, 1, 9, 3, 0)],
    &[(0, 0, 9, 5, 3), (1, 1, 2, 0, 0)],
    &[(0, 0, 4, 0, 3)],
    &[(1, 0, 7, 0, 0)],
    &[(1, 0, 9, 8, 2), (0, 1, 1, 0, 0)],
];

fn pack(t: &[&[Fld]], pe: &[u16; 4], po: &[u16; 4]) -> Vec<u8> {
    t.iter()
        .map(|b| {
            b.iter().fold(0u8, |acc, &(w, i, hi, lo, sh)| {
                let p = if w == 0 { pe[i] } else { po[i] };
                let v = (p >> lo) & ((1 << (hi - lo + 1)) - 1);
                acc | ((v as u8) << sh)
            })
        })
        .collect()
}

fn unpack(t: &[&[Fld]], bytes: &[u8], pe: &mut [u16; 4], po: &mut [u16; 4]) {
    for (b, &v) in t.iter().zip(bytes) {
        for &(w, i, hi, lo, sh) in *b {
            let m = (1u16 << (hi - lo + 1)) - 1;
            let f = (u16::from(v) >> sh) & m;
            let p = if w == 0 { &mut pe[i] } else { &mut po[i] };
            *p = (*p & !(m << lo)) | (f << lo);
        }
    }
}

/// The CD_ADJ code group (DP2 Table 3-16) for the extra four bits `extra` = `PXx[9:8] | PYy[1:0]` and the running disparities after the last LL code (`rd_ll`) and after the
/// last parity code (`rd_par`), Table 3-17: cases 1 and 3 use a code of neutral disparity, case 2 (LL minus, parity plus) the `Zxx.y+` and case 4 (LL plus, parity minus) the
/// `Zxx.y-` form (3.1.7).
pub fn cd_adj(extra: u8, rd_ll: Rd, rd_par: Rd) -> u16 {
    let (hg, dc) = ((extra >> 2) & 3, (extra & 3) as usize);
    let same = rd_ll == rd_par;
    let x = [3u8, 5, 10, 12][dc];
    let (xx, y) = if same {
        (x, [1u8, 2, 5, 6][hg as usize])
    } else {
        match hg {
            0 => (x, 0),
            1 => ([2u8, 4, 8, 15][dc], 3),
            2 => (x, 4),
            _ => (x, 7),
        }
    };
    let at = if same { rd_ll } else { rd_par };
    c8b10b::encode(y << 5 | xx, false, at).expect("D code").0
}

/// Recover the extra four bits from a received CD_ADJ code group (None: not a code of Table 3-16).
pub fn cd_adj_extra(g: u16, rd_ll: Rd, rd_par: Rd) -> Option<u8> {
    (0..16u8).find(|&e| cd_adj(e, rd_ll, rd_par) == g)
}

/// The running disparity after encoding a code group (the sign convention of `c8b10b::encode`).
fn rd_after(g: u16, rd: Rd) -> Rd {
    let d = 2 * g.count_ones() as i32 - 10;
    if d == 0 { rd } else { rd.flip() }
}

/// Encode the `LL` data symbols of the LL codes of an interleaved FEC block into the parity codes plus CD_ADJ of each lane.
/// `ll[k]` are the 10-bit code groups of lane `k` (250 each; 500 for the single lane `ll[0]`), `rd[k]` the running disparity after the last LL code.
/// Returns, per lane, the five (eleven) parity code groups followed by the CD_ADJ code group.
pub fn encode_block(ll: &[&[u16]], rd: &[Rd]) -> Vec<Vec<u16>> {
    encode_block_ex(ll, rd)
        .into_iter()
        .zip(rd)
        .map(|((mut par, extra, rd_par), &r)| {
            par.push(cd_adj(extra, r, rd_par));
            par
        })
        .collect()
}

/// As `encode_block`, per lane: the parity code groups (without CD_ADJ), the extra four bits and the running disparity after the last parity code.
pub fn encode_block_ex(ll: &[&[u16]], rd: &[Rd]) -> Vec<(Vec<u16>, u8, Rd)> {
    let lanes = ll.len();
    assert!(lanes == 1 || lanes == 2);
    let (e, o) = split(ll);
    let (pe, po) = (RS254.parity(&e), RS254.parity(&o));
    let tabs: Vec<&[&[Fld]]> = if lanes == 1 { vec![&T15[..]] } else { vec![&T14_L0[..], &T14_L1[..]] };
    tabs.iter()
        .enumerate()
        .map(|(k, t)| {
            let bytes = pack(t, &pe, &po);
            let (par, extra) = bytes.split_at(bytes.len() - 1);
            let mut r = rd[k];
            let mut out = vec![];
            for &b in par {
                let (g, nr) = c8b10b::encode(b, false, r).expect("D");
                out.push(g);
                r = nr;
            }
            (out, extra[0], r)
        })
        .collect()
}

/// The E and O RS data blocks (RS symbols) of the LL codes of a block.
fn split(ll: &[&[u16]]) -> (Vec<u16>, Vec<u16>) {
    if ll.len() == 1 {
        let c = ll[0];
        (c.iter().step_by(2).map(|&g| sym10(g)).collect(), c.iter().skip(1).step_by(2).map(|&g| sym10(g)).collect())
    } else {
        let n = ll[0].len();
        ((0..n).map(|i| sym10(ll[i % 2][i])).collect(), (0..n).map(|i| sym10(ll[(i + 1) % 2][i])).collect())
    }
}

/// The five error counters of one decoder / lane (DP2 3.5.3.3, Table 3-36); all saturate at 2^15 - 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub uncorrected_block: u16,
    pub corrected_block: u16,
    pub corrected_bit: u16,
    pub parity_block: u16,
    pub parity_bit: u16,
}

/// Add `d` to a 15-bit saturating error counter.
pub fn sat15(c: &mut u16, d: u32) {
    *c = (u32::from(*c) + d).min(0x7fff) as u16;
}

/// The result of decoding one interleaved FEC block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    /// The LL codes per lane after correction (code groups, `a` = bit 9).
    pub ll: Vec<Vec<u16>>,
    /// Counter increments per lane / decoder index (lane k for lane-attributed counters, decoder k for uncorrected / parity counters).
    pub counters: Vec<Counters>,
    /// Both RS blocks were clean or corrected.
    pub ok: bool,
}

/// Decode the LL codes and the parity codes of an interleaved FEC block (the receive side of `encode_block`). `par[k]` are the 5 (11) parity code groups + CD_ADJ of lane `k`,
/// `rd[k]` the running disparity after the last LL code of the lane. A parity code that is not a valid data code makes the RS block uncorrectable (its parity symbols are unknown).
pub fn decode_block(ll: &[&[u16]], par: &[&[u16]], rd: &[Rd]) -> Decoded {
    let lanes = ll.len();
    let (mut e, mut o) = split(ll);
    let (mut pe, mut po) = ([0u16; 4], [0u16; 4]);
    let tabs: Vec<&[&[Fld]]> = if lanes == 1 { vec![&T15[..]] } else { vec![&T14_L0[..], &T14_L1[..]] };
    let mut bad_par = false;
    for (k, t) in tabs.iter().enumerate() {
        let mut bytes = vec![];
        let mut r = rd[k];
        let np = par[k].len() - 1;
        for &g in &par[k][..np] {
            match c8b10b::decode(g, r) {
                (c8b10b::Dec::Ok { d, k: false } | c8b10b::Dec::Disp { d, k: false }, nr) => {
                    bytes.push(d);
                    r = nr;
                }
                _ => {
                    bytes.push(0);
                    bad_par = true;
                    r = rd_after(g, r);
                }
            }
        }
        match cd_adj_extra(par[k][np], rd[k], r) {
            Some(x) => bytes.push(x),
            None => {
                bytes.push(0);
                bad_par = true;
            }
        }
        unpack(t, &bytes, &mut pe, &mut po);
    }
    let mut counters = vec![Counters::default(); lanes];
    let mut fixed_ll: Vec<Vec<u16>> = ll.iter().map(|l| l.to_vec()).collect();
    let mut ok = true;
    // lanes whose corrected-block counter increments (once per FEC block and lane; on one lane once per RS block)
    let mut cb = [false; 2];
    for (w, (data, p)) in [(0usize, (&mut e, pe)), (1, (&mut o, po))] {
        let mut cw: Vec<u16> = data.clone();
        cw.extend([p[3], p[2], p[1], p[0]]);
        let dec = if bad_par { Dec::Fail } else { RS254.decode(&mut cw) };
        let dec_idx = if lanes == 1 { 0 } else { w };
        match dec {
            Dec::Clean => {}
            Dec::Fail => {
                ok = false;
                sat15(&mut counters[dec_idx].uncorrected_block, 1);
            }
            Dec::Fixed(f) => {
                let nd = data.len();
                let mut parity_fixed = false;
                let mut data_fixed = false;
                for (i, v) in f {
                    if i >= nd {
                        parity_fixed = true;
                        sat15(&mut counters[dec_idx].parity_bit, u32::from(v).count_ones());
                        continue;
                    }
                    // lane and position of the symbol
                    let (lane, pos) = if lanes == 1 { (0, 2 * i + w) } else { ((i + w) % 2, i) };
                    fixed_ll[lane][pos] = sym10(sym10(fixed_ll[lane][pos]) ^ v);
                    sat15(&mut counters[lane].corrected_bit, u32::from(v).count_ones());
                    data_fixed = true;
                    cb[lane] = true;
                }
                if lanes == 1 && data_fixed {
                    sat15(&mut counters[0].corrected_block, 1);
                }
                if parity_fixed {
                    sat15(&mut counters[dec_idx].parity_block, 1);
                }
            }
        }
    }
    if lanes == 2 {
        for (l, c) in cb.iter().enumerate() {
            if *c {
                sat15(&mut counters[l].corrected_block, 1);
            }
        }
    }
    Decoded { ll: fixed_ll, counters, ok }
}

// ---- control link symbol sequences ----------------------------------------------------------------------------------------

/// A control link symbol of the FEC sequences (Table 3-18) by its name.
pub const K28_1: u8 = 0x3c;
pub const K30_7: u8 = 0xfe;
pub const K23_7: u8 = 0xf7;

/// FEC_DECODE_EN (`en`) or FEC_DECODE_DIS as the symbols (K-code values) sent on every lane: 7 for 2 / 4 lanes, 13 for 1 lane (Table 3-18). The last K28.1 coincides with FEC_PM.
pub fn sequence(en: bool, lanes: usize) -> Vec<u8> {
    let (a, b) = if en { (K30_7, K23_7) } else { (K23_7, K30_7) };
    if lanes == 1 {
        vec![K28_1, a, a, a, b, b, K28_1, a, a, K28_1, b, b, K28_1]
    } else {
        vec![K28_1, a, a, a, b, b, K28_1]
    }
}

/// Number of link symbols the EN / DIS sequence occupies = the FEC_PARITY_PH symbols plus the FEC_PM (6 + 1, or 12 + 1 on one lane).
pub fn sequence_len(lanes: usize) -> usize {
    par_per_block(lanes) + 1
}

/// Build the per-lane code group stream of an FEC-protected segment: `en` -> the FEC_DECODE_EN sequence, `blocks` interleaved FEC blocks of the LL symbols `ll[lane]` (data /
/// K flag, `blocks * ll_per_block` per lane), an FEC_PM after every `blocks_per_pm`-th block, and `dis` -> a FEC_DECODE_DIS sequence in place of the last block's parity (and PM).
/// `rd` is the running disparity of every lane at the start and is updated. Lanes 2 and 3 of a 4-lane link repeat the pair structure (lanes (0,1) and (2,3)).
pub fn build_stream(lanes: usize, ll: &[Vec<(u8, bool)>], en: bool, dis: bool, rd: &mut [Rd], fault: FecFault) -> Vec<Vec<u16>> {
    let n = ll_per_block(lanes);
    let blocks = ll[0].len() / n;
    let per = blocks_per_pm(lanes);
    let mut out: Vec<Vec<u16>> = vec![vec![]; lanes];
    let push = |out: &mut Vec<Vec<u16>>, l: usize, d: u8, k: bool, rd: &mut [Rd]| {
        let (g, nr) = c8b10b::encode(d, k, rd[l]).expect("symbol");
        out[l].push(g);
        rd[l] = nr;
    };
    let mut fault_done = false;
    if en {
        for l in 0..lanes {
            for (i, k) in sequence(true, lanes).into_iter().enumerate() {
                push(&mut out, l, if fault == FecFault::BadEnSeq && i == 4 { K30_7 } else { k }, true, rd);
            }
        }
    }
    for b in 0..blocks {
        let mut lcodes: Vec<Vec<u16>> = vec![vec![]; lanes];
        for l in 0..lanes {
            for &(d, k) in &ll[l][b * n..(b + 1) * n] {
                push(&mut out, l, d, k, rd);
                lcodes[l].push(*out[l].last().expect("pushed"));
            }
        }
        let last = b + 1 == blocks;
        let pm_here = (b + 1) % per == 0;
        if last && dis {
            // the sequence replaces the parity of the last block (legal only after a multiple of `per` blocks; `fault` BadDisPlace sends it earlier, the caller picks the block count)
            for l in 0..lanes {
                for (i, k) in sequence(false, lanes).into_iter().enumerate() {
                    push(&mut out, l, if fault == FecFault::BadDisSeq && i == 4 { K23_7 } else { k }, true, rd);
                }
            }
            continue;
        }
        let groups: Vec<(usize, usize)> = if lanes == 1 { vec![(0, 1)] } else if lanes == 2 { vec![(0, 2)] } else { vec![(0, 2), (2, 4)] };
        for (a, z) in groups {
            let refs: Vec<&[u16]> = (a..z).map(|l| &lcodes[l][..]).collect();
            let rds: Vec<Rd> = (a..z).map(|l| rd[l]).collect();
            let mut p = encode_block(&refs, &rds);
            // the disparity after the CD_ADJ equals the disparity after the LL codes, so `rd` is unchanged by the parity codes
            if a == 0 && b >= 1 && !fault_done {
                let np = p[0].len() - 1;
                match fault {
                    FecFault::BadParity => {
                        // change parity byte 2 by a mask that keeps the code's disparity effect (so the CD_ADJ case stays the one the stream was built for)
                        let mut r = rds[0];
                        for &g in &p[0][..2] {
                            r = c8b10b::decode(g, r).1;
                        }
                        if let (c8b10b::Dec::Ok { d, .. }, nr) = c8b10b::decode(p[0][2], r) {
                            for m in 1..=255u8 {
                                if let Some((g2, nr2)) = c8b10b::encode(d ^ m, false, r)
                                    && nr2 == nr
                                    && g2.count_ones() == p[0][2].count_ones()
                                {
                                    p[0][2] = g2;
                                    fault_done = true;
                                    break;
                                }
                            }
                        }
                    }
                    FecFault::BadCdAdj => {
                        let mut r = rds[0];
                        for &g in &p[0][..np] {
                            r = c8b10b::decode(g, r).1;
                        }
                        if r == rds[0] {
                            // a neutral case: D3.3 is a neutral code that is not in Table 3-16
                            p[0][np] = c8b10b::encode(3 << 5 | 3, false, r).expect("D3.3").0;
                            fault_done = true;
                        }
                    }
                    _ => {}
                }
            }
            for (i, l) in (a..z).enumerate() {
                out[l].extend_from_slice(&p[i]);
            }
        }
        if pm_here {
            for l in 0..lanes {
                push(&mut out, l, if fault == FecFault::NoPm { 0xbc } else { K28_1 }, true, rd);
            }
        }
    }
    out
}

/// Defects of the stream generator for the negative tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FecFault {
    #[default]
    None,
    /// A parity byte of block 1 or later on lane 0 changed (F1).
    BadParity,
    /// A neutral-case CD_ADJ replaced by a neutral code outside Table 3-16 (F3).
    BadCdAdj,
    /// K28.5 instead of FEC_PM (F2).
    NoPm,
    /// FEC_DECODE_EN with a wrong fifth symbol (F4).
    BadEnSeq,
    /// FEC_DECODE_DIS with a wrong fifth symbol (F5).
    BadDisSeq,
}
