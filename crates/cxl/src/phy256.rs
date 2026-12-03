// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 256B flit's physical layer coding: CRC and FEC (CXL 4.0 6.2.3.1: "3-way interleaved ECC is as described in the PCIe Base Specification", "the 8-byte CRC").
//! Written from the PCI Express Base Specification 6.0 (4.2.3.4.3 CRC Bytes in Flit, 4.2.3.4.4 ECC Bytes in Flit, Appendix J.2 / J.3 sample RTL of the FEC, Appendix K.2
//! `pci_sig_8B_crc`) and the CXL specification (6.2.3.1.2.1 for the Latency-Optimized 6-byte CRC). No code is shared with the GPL `pcievhost` crate; the unit tests carry
//! known-answer vectors computed from the generator matrix printed in Appendix K.2 and from the Appendix J sample RTL.
//!
//! Layout of the 256 bytes on the link interface (byte index = beat * 4 + byte of the little endian beat):
//!   Standard: bytes 0..=241 flit (2 B FlitHdr, 14 B H-slot, 14 G-slots, 2 B CRD), 242..=249 CRC (8 B), 250..=255 FEC (6 B).
//!   Latency-Optimized (Figure 4-44, 6.2.3.1.2): 0..=121 FlitHdr + slots, 122..=127 CRC of the even half, 128..=137 the first 10 B of slot 8, 138..=143 the last 6 B of slot 7,
//!   144..=239 slots 9..14, 240..=241 CRD, 242..=243 the last 2 B of slot 8, 244..=249 FEC, 250..=255 CRC of the odd half. The logical flit (`flit256::BODY`) keeps the
//!   standard slot offsets; the four unused bytes 140..=143 of the 16 B slot-8 row are not sent (defined here: they are zero).
//!   "Defined here": the byte order of the 6-byte CRC (lowest polynomial degree first, as the 8 B CRC of Appendix K.2) and the 250-byte input of the Latency-Optimized FEC
//!   (the 250 non-FEC bytes of the flit in order).

use crate::flit256::BODY;

pub const WIRE: usize = 256;

/// GF(2^8) log / antilog tables of a primitive polynomial.
struct Gf {
    exp: [u8; 512],
    log: [u8; 256],
}

const fn gf_tables(poly: u16) -> Gf {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut x: u16 = 1;
    let mut i = 0;
    while i < 255 {
        exp[i] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= poly;
        }
        i += 1;
    }
    let mut j = 255;
    while j < 512 {
        exp[j] = exp[j - 255];
        j += 1;
    }
    Gf { exp, log }
}

/// The CRC field: primitive polynomial x^8 + x^5 + x^3 + x + 1 (PCIe 6.0 4.2.3.4.3).
static GF_CRC: Gf = gf_tables(0x12B);
/// The FEC field: primitive polynomial x^8 + x^4 + x^3 + x^2 + 1 (PCIe 6.0 4.2.3.4.4).
static GF_FEC: Gf = gf_tables(0x11D);

impl Gf {
    fn mul(&self, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 { 0 } else { self.exp[self.log[a as usize] as usize + self.log[b as usize] as usize] }
    }
    fn alpha(&self, k: usize) -> u8 {
        self.exp[k % 255]
    }
}

/// The generator polynomial g(x) = (x + a)(x + a^2)...(x + a^n) of the CRC field; coefficients from the highest degree (g[0] = 1).
fn crc_gen(n: usize) -> Vec<u8> {
    let mut g = vec![1u8];
    for k in 1..=n {
        let mut ng = vec![0u8; g.len() + 1];
        for (i, c) in g.iter().enumerate() {
            ng[i] ^= *c;
            ng[i + 1] ^= GF_CRC.mul(*c, GF_CRC.alpha(k));
        }
        g = ng;
    }
    g
}

/// 8-byte CRC of 242 bytes (Appendix K.2): the remainder of a(x) x^8 modulo g(x), byte 0 the highest degree. Returns the register, highest degree first (`r[0]` = x^7).
pub fn crc8_reg(data: &[u8; 242]) -> [u8; 8] {
    let g = crc_gen(8);
    let mut r = [0u8; 8];
    for &b in data {
        let f = b ^ r[0];
        r.copy_within(1.., 0);
        r[7] = 0;
        for i in 0..8 {
            r[i] ^= GF_CRC.mul(f, g[i + 1]);
        }
    }
    r
}

/// The 8 CRC bytes as sent: byte 242 + j is the coefficient of x^j (Appendix K.2 `data_out[249]` is the x^7 coefficient).
pub fn crc8(data: &[u8; 242]) -> [u8; 8] {
    let r = crc8_reg(data);
    let mut o = [0u8; 8];
    for (j, b) in o.iter_mut().enumerate() {
        *b = r[7 - j];
    }
    o
}

/// The 6-byte CRC of a 122-byte flit half (6.2.3.1.2.1): the PCIe 8-byte CRC logic over the half placed at input bytes 114.. (Table 6-8), then the conversion
/// r(x) = (r5 + a^147 r6 + a^90 r7) x^5 + ... Returns the bytes as sent (coefficient of x^k first).
pub fn crc6(half: &[u8; 122]) -> [u8; 6] {
    let mut inp = [0u8; 242];
    inp[114..114 + 122].copy_from_slice(half);
    let r = crc8_reg(&inp);
    let (r6, r7) = (r[1], r[0]);
    let rk = |k: usize| r[7 - k];
    let a = |k: usize| GF_CRC.alpha(k);
    let c = [(21, 168), (161, 147), (114, 63), (250, 41), (107, 202), (147, 90)];
    let mut o = [0u8; 6];
    for (k, (p6, p7)) in c.iter().enumerate() {
        o[k] = rk(k) ^ GF_CRC.mul(a(*p6), r6) ^ GF_CRC.mul(a(*p7), r7);
    }
    o
}

/// Check and parity bytes of one 84-symbol ECC group (Appendix J.2): P = sum B_i, C = sum B_i a^(84 - i).
fn ecc_group(d: &[u8; 84]) -> (u8, u8) {
    let (mut p, mut c) = (0u8, 0u8);
    for (i, b) in d.iter().enumerate() {
        p ^= b;
        c ^= GF_FEC.mul(*b, GF_FEC.alpha(84 - i));
    }
    (c, p)
}

fn split_groups(b: &[u8; 250]) -> [[u8; 84]; 3] {
    let mut g = [[0u8; 84]; 3];
    for (i, x) in b.iter().enumerate() {
        g[i % 3][i / 3] = *x;
    }
    g
}

/// The six FEC bytes of 250 bytes (Appendix J.3): bytes 250..=255 are the checks of groups 1, 2, 0 and the parities of groups 1, 2, 0.
pub fn fec(b: &[u8; 250]) -> [u8; 6] {
    let g = split_groups(b);
    let e: Vec<(u8, u8)> = g.iter().map(ecc_group).collect();
    [e[1].0, e[2].0, e[0].0, e[1].1, e[2].1, e[0].1]
}

/// Result of the FEC decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FecResult {
    /// No error in any group.
    Clean,
    /// This many groups (1..=3) had a single byte error that was corrected.
    Corrected(u8),
    /// A group had more than one symbol in error (or a syndrome that points outside the codeword).
    Uncorrectable,
}

/// Correct up to one byte error per ECC group in the 250 non-FEC bytes `b` against the received FEC bytes (in place).
pub fn fec_correct(b: &mut [u8; 250], f: &[u8; 6]) -> FecResult {
    let g = split_groups(b);
    // received check / parity of group 0, 1, 2
    let rc = [f[2], f[0], f[1]];
    let rp = [f[5], f[3], f[4]];
    let mut n = 0u8;
    for gi in 0..3 {
        let (c, p) = ecc_group(&g[gi]);
        let sc = c ^ rc[gi];
        let sp = p ^ rp[gi];
        if sc == 0 && sp == 0 {
            continue;
        }
        // a single error: in the check byte (sp = 0), the parity byte (sc = 0) or data symbol i (sp = e, sc = e a^(84 - i))
        if sp == 0 || sc == 0 {
            n += 1; // the error is in a FEC byte: the data are right
            continue;
        }
        let k = (GF_FEC.log[sc as usize] as i32 - GF_FEC.log[sp as usize] as i32).rem_euclid(255);
        if !(1..=84).contains(&k) {
            return FecResult::Uncorrectable;
        }
        let i = 84 - k as usize;
        let pos = i * 3 + gi;
        if pos >= 250 {
            return FecResult::Uncorrectable;
        }
        b[pos] ^= sp;
        n += 1;
    }
    if n == 0 { FecResult::Clean } else { FecResult::Corrected(n) }
}

/// Physical position of each logical byte of the Latency-Optimized flit (None: not sent).
fn lopt_phys(l: usize) -> Option<usize> {
    Some(match l {
        0..=121 => l,
        122..=127 => l + 16,
        128..=137 => l,
        138..=139 => l + 104,
        140..=143 => return None,
        _ => l,
    })
}

/// The 122-byte messages of the even and odd halves of a Latency-Optimized flit (physical layout `p` without the CRC and FEC fields).
fn lopt_halves(p: &[u8; WIRE]) -> ([u8; 122], [u8; 122]) {
    let mut even = [0u8; 122];
    even.copy_from_slice(&p[0..122]);
    let mut odd = [0u8; 122];
    odd[..116].copy_from_slice(&p[128..244]);
    (even, odd)
}

/// How a transmitter damages the coding of a flit (fault runs and containment): the CRC field after the CRC was computed, the FEC bytes after the FEC was computed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    /// Flip one bit of the first CRC byte (the FEC is computed over the damaged CRC).
    pub crc_bit: bool,
    /// Invert every bit of the CRC field (6.2.3.2 containment; the FEC is computed over the inverted CRC); in a Latency-Optimized flit the odd half only when `odd`.
    pub crc_invert: bool,
    pub odd: bool,
    /// Flip one bit of the first FEC byte.
    pub fec_bit: bool,
}

/// Build the 256 bytes on the link from a logical body: CRC then FEC.
pub fn wire(body: &[u8; BODY], lopt: bool) -> [u8; WIRE] {
    wire_x(body, lopt, Damage::default())
}

/// [`wire`] with a damage applied between the stages.
pub fn wire_x(body: &[u8; BODY], lopt: bool, dm: Damage) -> [u8; WIRE] {
    let mut w = [0u8; WIRE];
    if lopt {
        for (l, b) in body.iter().enumerate() {
            if let Some(p) = lopt_phys(l) {
                w[p] = *b;
            }
        }
        let (e, o) = lopt_halves(&w);
        w[122..128].copy_from_slice(&crc6(&e));
        w[250..256].copy_from_slice(&crc6(&o));
        let span = if dm.odd { 250..256 } else { 122..128 };
        if dm.crc_bit {
            w[span.start] ^= 1;
        }
        if dm.crc_invert {
            for i in span {
                w[i] = !w[i];
            }
        }
        let mut pre = [0u8; 250];
        pre[..244].copy_from_slice(&w[..244]);
        pre[244..].copy_from_slice(&w[250..]);
        w[244..250].copy_from_slice(&fec(&pre));
        if dm.fec_bit {
            w[244] ^= 1;
        }
    } else {
        w[..242].copy_from_slice(body);
        let c = crc8(body);
        w[242..250].copy_from_slice(&c);
        if dm.crc_bit {
            w[242] ^= 1;
        }
        if dm.crc_invert {
            for b in &mut w[242..250] {
                *b = !*b;
            }
        }
        let mut pre = [0u8; 250];
        pre.copy_from_slice(&w[..250]);
        w[250..].copy_from_slice(&fec(&pre));
        if dm.fec_bit {
            w[250] ^= 1;
        }
    }
    w
}

/// What the receiver made of a flit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rx {
    /// CRC good without FEC help.
    Good,
    /// CRC good after the FEC corrected this many groups.
    Fixed(u8),
    /// Uncorrectable or CRC mismatch after correction: the flit is not valid.
    Bad,
}

/// Does the CRC of the (already FEC-processed) physical flit match? Returns (even half ok, odd half ok) for Latency-Optimized, the same value twice for Standard.
pub fn crc_ok(w: &[u8; WIRE], lopt: bool) -> (bool, bool) {
    if lopt {
        let (e, o) = lopt_halves(w);
        (crc6(&e)[..] == w[122..128], crc6(&o)[..] == w[250..256])
    } else {
        let mut b = [0u8; 242];
        b.copy_from_slice(&w[..242]);
        let ok = crc8(&b)[..] == w[242..250];
        (ok, ok)
    }
}

fn fec_split(w: &[u8; WIRE], lopt: bool) -> ([u8; 250], [u8; 6]) {
    let mut pre = [0u8; 250];
    let mut f = [0u8; 6];
    if lopt {
        pre[..244].copy_from_slice(&w[..244]);
        pre[244..].copy_from_slice(&w[250..]);
        f.copy_from_slice(&w[244..250]);
    } else {
        pre.copy_from_slice(&w[..250]);
        f.copy_from_slice(&w[250..]);
    }
    (pre, f)
}

/// Receive: CRC check, FEC correction when a CRC fails (6.2.3.1.2: "If CRC fails for either flit half, FEC decode and correct is applied to the entire 256-byte flit"), CRC
/// check again. Returns the logical body.
pub fn unwire(w: &[u8; WIRE], lopt: bool) -> (Rx, [u8; BODY]) {
    let mut p = *w;
    let (a, b) = crc_ok(&p, lopt);
    let mut rx = Rx::Good;
    if !(a && b) {
        let (mut pre, f) = fec_split(&p, lopt);
        match fec_correct(&mut pre, &f) {
            FecResult::Uncorrectable => return (Rx::Bad, [0; BODY]),
            FecResult::Clean => return (Rx::Bad, [0; BODY]),
            FecResult::Corrected(n) => {
                if lopt {
                    p[..244].copy_from_slice(&pre[..244]);
                    p[250..].copy_from_slice(&pre[244..]);
                } else {
                    p[..250].copy_from_slice(&pre);
                }
                let (a2, b2) = crc_ok(&p, lopt);
                if !(a2 && b2) {
                    return (Rx::Bad, [0; BODY]);
                }
                rx = Rx::Fixed(n);
            }
        }
    }
    let mut body = [0u8; BODY];
    if lopt {
        for (l, o) in body.iter_mut().enumerate() {
            if let Some(q) = lopt_phys(l) {
                *o = p[q];
            }
        }
    } else {
        body.copy_from_slice(&p[..242]);
    }
    (rx, body)
}

/// The logical body of a wire flit as it was sent (no CRC check, no correction).
pub fn body_of(w: &[u8; WIRE], lopt: bool) -> [u8; BODY] {
    let mut body = [0u8; BODY];
    if lopt {
        for (l, o) in body.iter_mut().enumerate() {
            if let Some(q) = lopt_phys(l) {
                *o = w[q];
            }
        }
    } else {
        body.copy_from_slice(&w[..242]);
    }
    body
}

/// Words (little endian) of the 256 wire bytes.
pub fn words(w: &[u8; WIRE]) -> Vec<u32> {
    w.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// The inverse of [`words`].
pub fn from_words(ws: &[u32]) -> [u8; WIRE] {
    let mut w = [0u8; WIRE];
    for (i, x) in ws.iter().take(64).enumerate() {
        w[4 * i..4 * i + 4].copy_from_slice(&x.to_le_bytes());
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(seed: u8) -> [u8; BODY] {
        let mut b = [0u8; BODY];
        for (i, x) in b.iter_mut().enumerate() {
            *x = (i as u8).wrapping_mul(37).wrapping_add(seed).rotate_left(i as u32 % 7);
        }
        b
    }

    #[test]
    fn crc_generator_polynomial_matches_the_specification() {
        // 4.2.3.4.3: g(x) = x^8 + a^172 x^7 + a^116 x^6 + a^186 x^5 + a^172 x^4 + a^195 x^3 + a^134 x^2 + a^199 x + a^36
        let g = crc_gen(8);
        for (i, e) in [0usize, 172, 116, 186, 172, 195, 134, 199, 36].iter().enumerate().skip(1) {
            assert_eq!(g[i], GF_CRC.alpha(*e), "coefficient {i}");
        }
        // 6.2.3.1.2.1: g(x) = x^6 + a^147 x^5 + a^107 x^4 + a^250 x^3 + a^114 x^2 + a^161 x + a^21
        let g6 = crc_gen(6);
        for (i, e) in [0usize, 147, 107, 250, 114, 161, 21].iter().enumerate().skip(1) {
            assert_eq!(g6[i], GF_CRC.alpha(*e), "6B coefficient {i}");
        }
    }

    #[test]
    fn fec_field_table_matches_figure_4_35() {
        // PCIe 6.0 Figure 4-35 samples: a^8 = 1d, a^19 = 03, a^80 = fd? no: 50: fd, ff: 01
        assert_eq!(GF_FEC.alpha(8), 0x1d);
        assert_eq!(GF_FEC.alpha(0x20), 0x9d);
        assert_eq!(GF_FEC.alpha(0x50), 0xfd);
        assert_eq!(GF_FEC.alpha(0xfe), 0x8e);
        assert_eq!(GF_FEC.log[0x1d], 8);
        assert_eq!(GF_FEC.log[0x8e], 0xfe);
    }

    #[test]
    fn crc8_known_answers_from_the_k2_generator_matrix() {
        // contribution of single bits as printed in Appendix K.2 (data_out[249] .. data_out[242] for data_in[0][0], data_in[241][0], data_in[241][1], data_in[240][0])
        let mut d = [0u8; 242];
        d[0] = 1;
        assert_eq!(crc8(&d), [0x0b, 0x3b, 0xc3, 0x1a, 0xe9, 0xa7, 0xb9, 0x61]);
        d[0] = 0;
        d[241] = 1;
        assert_eq!(crc8(&d), [0x69, 0x4d, 0x41, 0x33, 0xd5, 0xfe, 0x68, 0xd5]);
        d[241] = 2;
        assert_eq!(crc8(&d), [0xd2, 0x9a, 0x82, 0x66, 0x81, 0xd7, 0xd0, 0x81]);
        d[241] = 0;
        d[240] = 1;
        assert_eq!(crc8(&d), [0x22, 0x01, 0x5e, 0xd2, 0x0a, 0x89, 0x09, 0x51]);
    }

    #[test]
    fn fec_single_bytes_known_answers() {
        // all-zero input has zero FEC; one byte of value 1 at position i of group 0 / 1 / 2: P = 1, C = a^(84 - i)
        let z = [0u8; 250];
        assert_eq!(fec(&z), [0; 6]);
        let mut b = [0u8; 250];
        b[0] = 1;
        let f = fec(&b);
        assert_eq!((f[2], f[5]), (GF_FEC.alpha(84), 1));
        let mut b = [0u8; 250];
        b[1 + 3 * 10] = 1;
        let f = fec(&b);
        assert_eq!((f[0], f[3]), (GF_FEC.alpha(74), 1));
        let mut b = [0u8; 250];
        b[249] = 1; // group 0, index 83
        assert_eq!(fec(&b)[2], GF_FEC.alpha(1));
    }

    #[test]
    fn round_trip_standard_and_lopt() {
        for lopt in [false, true] {
            let mut b = body(3);
            if lopt {
                b[140..144].fill(0);
            }
            let w = wire(&b, lopt);
            assert_eq!(unwire(&w, lopt), (Rx::Good, b), "lopt {lopt}");
        }
    }

    #[test]
    fn every_single_byte_error_is_corrected() {
        for lopt in [false, true] {
            let mut b = body(9);
            if lopt {
                b[140..144].fill(0);
            }
            let w = wire(&b, lopt);
            for i in 0..WIRE {
                let mut c = w;
                c[i] ^= 0x5C;
                let (rx, got) = unwire(&c, lopt);
                let fec_byte = if lopt { (244..250).contains(&i) } else { i >= 250 };
                // an error in the FEC bytes themselves leaves the CRC valid: the flit is accepted as it is
                assert_eq!(rx, if fec_byte { Rx::Good } else { Rx::Fixed(1) }, "lopt {lopt} byte {i}");
                assert_eq!(got, b);
            }
        }
    }

    #[test]
    fn three_errors_in_three_groups_are_corrected_two_in_one_group_are_not() {
        let b = body(1);
        let w = wire(&b, false);
        let mut c = w;
        c[10] ^= 1;
        c[11] ^= 2;
        c[12] ^= 4;
        assert_eq!(unwire(&c, false), (Rx::Fixed(3), b));
        let mut c = w;
        c[10] ^= 1;
        c[13] ^= 2;
        assert_eq!(unwire(&c, false).0, Rx::Bad);
        // a burst of 16 bytes (3-way interleave: at most 6 symbols per group is too many; a burst of 3 is one per group)
    }

    #[test]
    fn crc6_equals_the_130_136_reed_solomon_parity() {
        // 6.2.3.1.2.1: a (130, 136) code, 122 data bytes then eight zero bytes, generator g(x) of degree 6: the conversion from the 8-byte CRC equals direct division
        let g = crc_gen(6);
        for seed in 0..4u8 {
            let mut half = [0u8; 122];
            for (i, x) in half.iter_mut().enumerate() {
                *x = (i as u8).wrapping_mul(53).wrapping_add(seed * 17 + 1);
            }
            let mut r = [0u8; 6];
            for &b in half.iter().chain([0u8; 8].iter()) {
                let f = b ^ r[0];
                r.copy_within(1.., 0);
                r[5] = 0;
                for i in 0..6 {
                    r[i] ^= GF_CRC.mul(f, g[i + 1]);
                }
            }
            let direct: Vec<u8> = (0..6).map(|k| r[5 - k]).collect();
            assert_eq!(crc6(&half).to_vec(), direct, "seed {seed}");
        }
    }

    #[test]
    fn lopt_even_and_odd_halves_have_independent_crc() {
        let mut b = body(5);
        b[140..144].fill(0);
        let w = wire(&b, true);
        let mut c = w;
        c[130] ^= 0xFF; // odd half only
        let (e, o) = crc_ok(&c, true);
        assert!(e && !o);
    }

    #[test]
    fn clean_flit_with_bad_crc_is_bad() {
        let b = body(2);
        let mut w = wire(&b, false);
        w[245] ^= 1; // CRC byte corrupted: FEC sees a one byte error in a group and corrects it
        assert_eq!(unwire(&w, false), (Rx::Fixed(1), b));
        // CRC mismatch with a consistent FEC (transmitter bug): not correctable
        let mut w = wire(&b, false);
        w[245] ^= 1;
        let mut pre = [0u8; 250];
        pre.copy_from_slice(&w[..250]);
        w[250..].copy_from_slice(&fec(&pre));
        assert_eq!(unwire(&w, false).0, Rx::Bad);
    }
}
