// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Secondary data packet ECC (DP2 2.2.6): RS(15,13) over GF(16) (primitive polynomial x^4 + x + 1), one nibble per symbol, G(x) = x^2 + g1 x + g0 with g1 = alpha^4 and g0 = alpha.
//! A packet header byte is protected by one parity byte (two nibbles), every four payload bytes by one parity byte. The lane interleave of the nibbles (Figures 2-48 .. 2-51) is
//! not modelled: a packet is carried as header + parity and payload + parity, a gap of README section 11.

fn gmul(a: u8, b: u8) -> u8 {
    let (mut a, mut b, mut r) = (a & 15, b & 15, 0u8);
    while b != 0 {
        if b & 1 != 0 {
            r ^= a;
        }
        a <<= 1;
        if a & 16 != 0 {
            a ^= 0b10011;
        }
        b >>= 1;
    }
    r & 15
}

/// The two parity nibbles (first transmitted first) of the message nibbles `n` (first transmitted first).
pub fn parity(n: &[u8]) -> [u8; 2] {
    let (g1, g0) = (0b0011u8, 0b0010u8);
    let (mut r1, mut r0) = (0u8, 0u8);
    for &x in n {
        let fb = (x & 15) ^ r1;
        r1 = r0 ^ gmul(fb, g1);
        r0 = gmul(fb, g0);
    }
    [r1, r0]
}

fn nibbles(b: &[u8]) -> Vec<u8> {
    b.iter().flat_map(|&x| [x & 15, x >> 4]).collect()
}

/// Parity byte of one protected group of bytes (low nibble of each byte first); the byte is `second << 4 | first`.
pub fn parity_byte(group: &[u8]) -> u8 {
    let p = parity(&nibbles(group));
    p[1] << 4 | p[0]
}

/// A secondary data packet on the wire (before the lane mapping).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sdp {
    pub header: [u8; 4],
    pub hpar: [u8; 4],
    pub payload: Vec<u8>,
    pub ppar: Vec<u8>,
}

impl Sdp {
    /// Encode: header parity per header byte, payload zero padded to a multiple of 8 bytes, parity per 4 bytes.
    pub fn new(header: [u8; 4], payload: &[u8]) -> Sdp {
        let mut p = payload.to_vec();
        while !p.len().is_multiple_of(8) || p.is_empty() {
            p.push(0);
        }
        let hpar = [parity_byte(&header[0..1]), parity_byte(&header[1..2]), parity_byte(&header[2..3]), parity_byte(&header[3..4])];
        let ppar = p.chunks(4).map(parity_byte).collect();
        Sdp { header, hpar, payload: p, ppar }
    }
}

/// A CTA InfoFrame SDP v1.2 (DP2 2.2.5.12, Table 2-125): header bytes `00h, 80h + type, 1Bh, 12h << 2` (28 data bytes, zero padded), payload the InfoFrame bytes (the contents are not
/// interpreted). `_ver` is the CTA InfoFrame version, carried inside the payload by the caller.
pub fn infoframe(ty: u8, _ver: u8, body: &[u8]) -> Sdp {
    let mut p = body.to_vec();
    p.resize(28, 0);
    Sdp::new([0x00, 0x80 + (ty & 0x7f), 0x1b, 0x12 << 2], &p)
}

/// The symbol rows of an SDP on `lanes` lanes (1, 2 or 4): the SS row, the header bytes (`4 / lanes` rows, byte `lanes j + l` on lane `l` of row `j`), the header parity bytes in the
/// same layout, groups of four data rows (lane `l` carries payload bytes `4 lanes g + 4 l ..`) with a parity row, the SE row. The nibble interleave of DP2 Figures 2-48 .. 2-51
/// (lane 0 with lane 1, lane 2 with lane 3) is not modelled: its figures are not extractable (defined here, `decode_sdp` is the inverse).
pub fn rows(lanes: usize, s: &Sdp) -> Vec<[crate::sym::Sym; 4]> {
    use crate::sym::{SE, SS, Sym};
    let mut rows = vec![[Sym::k(SS); 4]];
    let nh = 4 / lanes;
    let row = |f: &dyn Fn(usize) -> u8| -> [Sym; 4] {
        let mut r = [Sym::d(0); 4];
        for (l, x) in r.iter_mut().enumerate().take(lanes) {
            *x = Sym::d(f(l));
        }
        r
    };
    for j in 0..nh {
        rows.push(row(&|l| s.header[lanes * j + l]));
    }
    for j in 0..nh {
        rows.push(row(&|l| s.hpar[lanes * j + l]));
    }
    for g in 0..s.payload.len() / (4 * lanes) {
        for r in 0..4 {
            rows.push(row(&|l| s.payload.get(4 * lanes * g + 4 * l + r).copied().unwrap_or(0)));
        }
        rows.push(row(&|l| s.ppar.get(lanes * g + l).copied().unwrap_or(0)));
    }
    rows.push([Sym::k(SE); 4]);
    rows
}
