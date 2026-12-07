// SPDX-License-Identifier: GPL-3.0-or-later
//! C: fec.c/.h (Reed-Solomon FEC). Port: group A2 (PORTING.md).
//!
//! 3-way interleaved Reed-Solomon (GF(2^8), primitive polynomial 0x11D, NPAR=4, t=2) forward error correction for the Gen6
//! 256-byte flit. The FEC-protected region (everything but the trailing 12 parity bytes) is striped across three
//! independent RS codewords, byte `i` going to interleave `i % 3`. Each interleave corrects up to 2 symbol errors and
//! detects up to 4 (a candidate correction is verified by recomputing the syndromes). This is NOT the PCI-SIG spec byte
//! map (6B ECC + 8B CRC); see `flit6_codec` for that.
//!
//! The GF tables the C builds lazily into globals are an immutable `OnceLock` here.

use std::sync::OnceLock;

/// Total FEC parity bytes appended at the tail of the flit (3 interleaves x 4).
pub const FEC_BYTES: i32 = 12;
/// Number of byte interleaves.
pub const FEC_INTERLEAVES: i32 = 3;
/// Parity symbols per interleave (NPAR = 2t, t = 2).
pub const FEC_PARITY_PER_ILV: i32 = 4;
/// Symbols corrected per interleave (t).
pub const FEC_CORRECT_PER_ILV: i32 = 2;
/// Symbols corrected per flit.
pub const FEC_CORRECT_PER_FLIT: i32 = FEC_CORRECT_PER_ILV * FEC_INTERLEAVES;
/// Maximum data symbols per interleave (255 - NPAR).
pub const FEC_MAX_ILV_SYMS: i32 = 251;
/// Maximum protected data bytes in one block.
pub const FEC_MAX_DATA_LEN: i32 = FEC_MAX_ILV_SYMS * FEC_INTERLEAVES;
/// Maximum total block length (data + parity).
pub const FEC_MAX_LEN: i32 = FEC_MAX_DATA_LEN + FEC_BYTES;
/// Flit size in bytes.
pub const FLIT_SIZE: i32 = 256;
/// Data bytes in one FEC-striped flit.
pub const FLIT_DATA_BYTES: i32 = FLIT_SIZE - FEC_BYTES;

/// Parity bytes added when striping `n` data bytes into flits (C macro `FEC_OVERHEAD`).
pub const fn fec_overhead(n: i32) -> i32 {
    ((n + FLIT_DATA_BYTES - 1) / FLIT_DATA_BYTES) * FEC_BYTES
}

const NPAR: usize = 4;

/// GF(2^8) log/antilog tables and the RS generator polynomial (C `gf_exp`/`gf_log`/`gf_gen`).
struct Gf {
    exp: [u8; 512],
    log: [u8; 256],
    genp: [u8; NPAR + 1],
}

static GF: OnceLock<Gf> = OnceLock::new();

fn gf_mul_t(exp: &[u8; 512], log: &[u8; 256], a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    exp[log[a as usize] as usize + log[b as usize] as usize]
}

// C: fec.c:gf_init
fn gf_init() -> Gf {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut genp = [0u8; NPAR + 1];
    let mut x: i32 = 1;
    for (i, e) in exp.iter_mut().enumerate().take(255) {
        *e = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11D;
        }
    }
    for i in 255..512 {
        exp[i] = exp[i - 255];
    }
    log[0] = 0;

    // g(x) = prod_{i=0}^{NPAR-1} (x + alpha^i), highest degree first, genp[0] = 1.
    genp[0] = 1;
    for (deg, &root) in exp.iter().enumerate().take(NPAR) {
        let mut j = deg as i32 + 1;
        while j >= 0 {
            let ju = j as usize;
            let shifted = if ju <= deg { genp[ju] } else { 0 };
            let scaled = if ju >= 1 { gf_mul_t(&exp, &log, genp[ju - 1], root) } else { 0 };
            genp[ju] = shifted ^ scaled;
            j -= 1;
        }
    }
    Gf { exp, log, genp }
}

fn gf() -> &'static Gf {
    GF.get_or_init(gf_init)
}

// C: fec.c:gf_mul
fn gf_mul(g: &Gf, a: u8, b: u8) -> u8 {
    gf_mul_t(&g.exp, &g.log, a, b)
}

// C: fec.c:gf_div
fn gf_div(g: &Gf, a: u8, b: u8) -> u8 {
    // caller guarantees b != 0
    if a == 0 {
        return 0;
    }
    g.exp[g.log[a as usize] as usize + 255 - g.log[b as usize] as usize]
}

// C: fec.c:rs_encode
/// Systematic RS encode of `data` into `parity` by synthetic division by the generator polynomial.
fn rs_encode(g: &Gf, data: &[u8], parity: &mut [u8; NPAR]) {
    *parity = [0; NPAR];
    for &d in data {
        let fb = d ^ parity[0];
        for j in 0..NPAR - 1 {
            parity[j] = parity[j + 1] ^ gf_mul(g, g.genp[j + 1], fb);
        }
        parity[NPAR - 1] = gf_mul(g, g.genp[NPAR], fb);
    }
}

/// Syndrome `S_j = R(alpha^j)` by Horner, highest degree first.
fn syndrome(g: &Gf, cw: &[u8], j: usize) -> u8 {
    let x = g.exp[j];
    let mut acc = 0u8;
    for &c in cw {
        acc = gf_mul(g, acc, x) ^ c;
    }
    acc
}

// C: fec.c:rs_decode
/// RS decode for t<=2 (Peterson-Gorenstein-Zierler). `cw` is the received codeword (data ++ parity), highest-degree symbol
/// first; corrects in place. Returns 0 on success with `*out_corrected` set, -1 if uncorrectable (`*out_corrected` untouched).
fn rs_decode(g: &Gf, cw: &mut [u8], out_corrected: &mut i32) -> i32 {
    let n = cw.len() as i32;
    let mut s = [0u8; NPAR];
    let mut any = false;
    for (j, sj) in s.iter_mut().enumerate() {
        let acc = syndrome(g, cw, j);
        *sj = acc;
        if acc != 0 {
            any = true;
        }
    }

    if !any {
        *out_corrected = 0;
        return 0;
    }

    let (s0, s1, s2, s3) = (s[0], s[1], s[2], s[3]);
    let d = gf_mul(g, s0, s2) ^ gf_mul(g, s1, s1);

    let mut xs = [0u8; 2];
    let mut ys = [0u8; 2];
    let mut pos = [0i32; 2];
    let v: usize;

    if d != 0 {
        let lam2 = gf_div(g, gf_mul(g, s2, s2) ^ gf_mul(g, s1, s3), d);
        let lam1 = gf_div(g, gf_mul(g, s0, s3) ^ gf_mul(g, s1, s2), d);

        // Chien search: X^2 + Lam1*X + Lam2 = 0 with X = alpha^{n-1-idx}.
        let mut found = 0usize;
        let mut idx = 0;
        while idx < n && found < 2 {
            let e = (n - 1 - idx) % 255;
            let xc = g.exp[e as usize];
            let val = gf_mul(g, xc, xc) ^ gf_mul(g, lam1, xc) ^ lam2;
            if val == 0 {
                xs[found] = xc;
                pos[found] = idx;
                found += 1;
            }
            idx += 1;
        }
        if found != 2 || xs[0] == xs[1] {
            return -1;
        }

        // Magnitudes: S0 = Y0 + Y1 ; S1 = Y0*X0 + Y1*X1.
        let denom = xs[0] ^ xs[1];
        if denom == 0 {
            return -1;
        }
        ys[0] = gf_div(g, s1 ^ gf_mul(g, xs[1], s0), denom);
        ys[1] = s0 ^ ys[0];
        v = 2;
    } else {
        // Single-error case: X = S1/S0, Y = S0.
        if s0 == 0 {
            return -1;
        }
        let xc = gf_div(g, s1, s0);
        if xc == 0 {
            return -1;
        }
        let e = g.log[xc as usize] as i32;
        let idx = (n - 1) - e;
        if idx < 0 || idx >= n {
            return -1;
        }
        ys[0] = s0;
        pos[0] = idx;
        v = 1;
    }

    for k in 0..v {
        cw[pos[k] as usize] ^= ys[k];
    }

    // Verify: all syndromes must now be zero, else revert and report uncorrectable (the >t detection path).
    for j in 0..NPAR {
        if syndrome(g, cw, j) != 0 {
            for k in 0..v {
                cw[pos[k] as usize] ^= ys[k];
            }
            return -1;
        }
    }

    *out_corrected = v as i32;
    0
}

// C: fec.c:FecEncode
/// Compute the FEC parity over the first `len - FEC_BYTES` bytes of `flit` and write `FEC_BYTES` parity bytes into the tail.
/// `len` is the full block length; oversize or empty blocks are left untouched. `flit` must hold at least `len` bytes.
pub fn fec_encode(flit: &mut [u8], len: i32) {
    let g = gf();

    let data_len = len - FEC_BYTES;
    if data_len <= 0 {
        return;
    }
    if data_len > FEC_MAX_DATA_LEN {
        return;
    }
    let parity_base = data_len;

    let mut data = [0u8; 256];
    let mut parity = [0u8; NPAR];

    for m in 0..FEC_INTERLEAVES {
        let mut nd = 0usize;
        let mut i = m;
        while i < data_len {
            data[nd] = flit[i as usize];
            nd += 1;
            i += FEC_INTERLEAVES;
        }
        rs_encode(g, &data[..nd], &mut parity);
        for p in 0..FEC_PARITY_PER_ILV {
            flit[(parity_base + m * FEC_PARITY_PER_ILV + p) as usize] = parity[p as usize];
        }
    }
}

// C: fec.c:FecDecode
/// Decode (correct) the FEC over `flit` in place. `corrected` (C: may be NULL) receives the number of symbol errors repaired
/// across all three interleaves. Returns 0 if the block was good or fully corrected, 1 if any interleave was uncorrectable
/// (or the length is out of range). `flit` must hold at least `len` bytes.
pub fn fec_decode(flit: &mut [u8], len: i32, mut corrected: Option<&mut i32>) -> i32 {
    let g = gf();

    let data_len = len - FEC_BYTES;
    let mut total = 0;
    let mut rc = 0;
    if let Some(c) = corrected.as_deref_mut() {
        *c = 0;
    }
    if data_len <= 0 {
        return 1;
    }
    if data_len > FEC_MAX_DATA_LEN {
        return 1;
    }
    let parity_base = data_len;

    let mut cw = [0u8; 256];
    let mut idxmap = [0usize; 256];

    for m in 0..FEC_INTERLEAVES {
        let mut nd = 0usize;
        let mut i = m;
        while i < data_len {
            idxmap[nd] = i as usize;
            cw[nd] = flit[i as usize];
            nd += 1;
            i += FEC_INTERLEAVES;
        }
        let mut n = nd;
        for p in 0..FEC_PARITY_PER_ILV {
            idxmap[n] = (parity_base + m * FEC_PARITY_PER_ILV + p) as usize;
            cw[n] = flit[idxmap[n]];
            n += 1;
        }

        let mut c = 0;
        let r = rs_decode(g, &mut cw[..n], &mut c);
        if r != 0 {
            rc = 1; // uncorrectable interleave; keep scanning the others
            continue;
        }
        if c > 0 {
            for i in 0..n {
                flit[idxmap[i]] = cw[i];
            }
            total += c;
        }
    }

    if let Some(c) = corrected {
        *c = total;
    }
    rc
}
