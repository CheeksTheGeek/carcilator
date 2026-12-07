// SPDX-License-Identifier: GPL-3.0-or-later
//! C: flit6_codec.c/.h (spec-exact PCIe 6.0 flit CRC + ECC). Port: group A2 (PORTING.md).
//!
//! PCI Express Base Specification Revision 6.0: 8-byte flit CRC (4.2.3.4.3 pp.384-385, Appendix K) and 6-byte flit ECC
//! (4.2.3.4.4 pp.385-387, Appendix J).
//!
//! Flit byte map (4.2.3.3 p.351, Table 4-10 p.352): bytes 0..235 TLP payload, 236..241 DLP0..DLP5, 242..249 CRC0..CRC7,
//! 250..255 `ECC1[0] ECC2[0] ECC0[0] ECC1[1] ECC2[1] ECC0[1]` ([0] = check byte, [1] = parity byte; J.3 p.1610).
//!
//! The CRC is the Figure 4-34 LFSR over GF(2^8) with reduction polynomial 0x12B; the ECC uses reduction polynomial 0x11D,
//! three interleaves (interleave g takes flit bytes `3i+g`, interleave 0 additionally byte 249 as symbol 83, interleaves 1/2
//! pad symbol 83 with zero), parity `P = xor B0..B83` (Eq 4-1) and check `C = xor Bi * alpha^(84-i)` (Eq 4-2). The
//! tables the C builds lazily are immutable `OnceLock`s here.

use std::sync::OnceLock;

/// Full flit size.
pub const FLIT6_SIZE: usize = 256;
/// CRC input length: TLP (236) + DLP (6).
pub const FLIT6_CRC_MSG_LEN: usize = 242;
/// CRC0..CRC7.
pub const FLIT6_CRC_LEN: usize = 8;
/// 3 interleaves x (check + parity).
pub const FLIT6_ECC_LEN: usize = 6;

/// A GF(2^8) log/antilog table pair (C `gf_t`).
struct Gf {
    exp: [u8; 255],
    log: [i16; 256],
}

static GF_CRC: OnceLock<Gf> = OnceLock::new(); // 0x12B field
static GF_ECC: OnceLock<Gf> = OnceLock::new(); // 0x11D field

// C: flit6_codec.c:gf_init
fn gf_init(poly: u32) -> Gf {
    let mut gf = Gf { exp: [0; 255], log: [0; 256] };
    let mut a: u32 = 1;
    gf.log[0] = -1;
    for i in 0..255 {
        gf.exp[i] = a as u8;
        gf.log[a as usize] = i as i16;
        a <<= 1;
        if a & 0x100 != 0 {
            a ^= poly;
        }
    }
    gf
}

fn gf_crc() -> &'static Gf {
    GF_CRC.get_or_init(|| gf_init(0x12B))
}

fn gf_ecc() -> &'static Gf {
    GF_ECC.get_or_init(|| gf_init(0x11D))
}

// C: flit6_codec.c:gf_mul
fn gf_mul(gf: &Gf, x: u8, y: u8) -> u8 {
    if x == 0 || y == 0 {
        return 0;
    }
    gf.exp[((gf.log[x as usize] as i32 + gf.log[y as usize] as i32) % 255) as usize]
}

// C: flit6_codec.c:gf_pow
fn gf_pow(gf: &Gf, e: i32) -> u8 {
    gf.exp[e.rem_euclid(255) as usize]
}

// C: flit6_codec.c:Flit6CrcCalc
/// Compute CRC0..CRC7 over flit bytes 0..241 (`msg`, at least 242 bytes) into `crc[0..8]` (Figure 4-34 LFSR division, bytes
/// fed in order 0..241; `g0..g7 = alpha^36, ^199, ^134, ^195, ^172, ^186, ^116, ^172`, p.384).
pub fn flit6_crc_calc(msg: &[u8], crc: &mut [u8]) {
    const GEXP: [i32; 8] = [36, 199, 134, 195, 172, 186, 116, 172];

    let gf = gf_crc();

    let mut g = [0u8; 8];
    for i in 0..8 {
        g[i] = gf_pow(gf, GEXP[i]);
    }

    let mut b = [0u8; 8];
    for &m in &msg[..FLIT6_CRC_MSG_LEN] {
        let fb = b[7] ^ m;
        for i in (1..=7).rev() {
            b[i] = b[i - 1] ^ gf_mul(gf, g[i], fb);
        }
        b[0] = gf_mul(gf, g[0], fb);
    }
    crc[..8].copy_from_slice(&b); // crc[j] = Bj = CRCj (p.385)
}

/// Symbols B0..B83 per interleave.
const ECC_NDATA: i32 = 84;

// C: flit6_codec.c:ecc_sym_byte
/// Flit byte index backing symbol `i` of interleave `grp`, or -1 for the zero pad (symbol 83 of interleaves 1 and 2).
fn ecc_sym_byte(grp: i32, i: i32) -> i32 {
    if i < 83 {
        return 3 * i + grp;
    }
    if grp == 0 {
        249
    } else {
        -1
    }
}

/// Check byte position per interleave (C0 C1 C2).
const ECC_CPOS: [usize; 3] = [252, 250, 251];
/// Parity byte position per interleave (P0 P1 P2).
const ECC_PPOS: [usize; 3] = [255, 253, 254];

// C: flit6_codec.c:ecc_syndrome_calc
fn ecc_syndrome_calc(flit: &[u8], grp: i32, p: &mut u8, c: &mut u8) {
    let gf = gf_ecc();
    let mut pp = 0u8;
    let mut cc = 0u8;
    for i in 0..ECC_NDATA {
        let b = ecc_sym_byte(grp, i);
        let v = if b < 0 { 0 } else { flit[b as usize] };
        pp ^= v; // Eq 4-1
        cc ^= gf_mul(gf, v, gf_pow(gf, 84 - i)); // Eq 4-2
    }
    *p = pp;
    *c = cc;
}

// C: flit6_codec.c:Flit6EccEncode
/// Read flit bytes 0..249 and fill bytes 250..255 with the 6-byte ECC (J.3, p.1610).
pub fn flit6_ecc_encode(flit: &mut [u8]) {
    for grp in 0..3 {
        let (mut p, mut c) = (0u8, 0u8);
        ecc_syndrome_calc(flit, grp as i32, &mut p, &mut c);
        flit[ECC_CPOS[grp]] = c;
        flit[ECC_PPOS[grp]] = p;
    }
}

// C: flit6_codec.c:Flit6EccDecode
/// Syndrome-decode the three interleaves, correcting at most one byte per interleave in place (including the check/parity
/// bytes). `corrected` (C: may be NULL) returns the number of flit bytes modified. Returns nonzero if any interleave detected
/// an uncorrectable pattern. Multi-error patterns can alias to a plausible single-byte correction (J.5 p.1617); the 8B CRC
/// is the final arbiter.
pub fn flit6_ecc_decode(flit: &mut [u8], corrected: Option<&mut i32>) -> i32 {
    let mut unc = 0;
    let mut ncorr = 0;
    let gf = gf_ecc();

    for grp in 0..3usize {
        let (mut p, mut c) = (0u8, 0u8);
        ecc_syndrome_calc(flit, grp as i32, &mut p, &mut c);
        let sp = p ^ flit[ECC_PPOS[grp]];
        let sc = c ^ flit[ECC_CPOS[grp]];

        if sp == 0 && sc == 0 {
            continue; // J.4 case 2'b11
        }

        if sc == 0 {
            // J.4 case 2'b10: P bad
            flit[ECC_PPOS[grp]] ^= sp;
            ncorr += 1;
            continue;
        }
        if sp == 0 {
            // J.4 case 2'b01: C bad
            flit[ECC_CPOS[grp]] ^= sc;
            ncorr += 1;
            continue;
        }

        // J.4 case 2'b00: data-symbol error. sc = e*alpha^(84-j), sp = e -> j = 84 - ((log sc - log sp) mod 255)
        let diff = ((gf.log[sc as usize] as i32 - gf.log[sp as usize] as i32) % 255 + 255) % 255;
        let pos = 84 - diff;
        if !(0..ECC_NDATA).contains(&pos) {
            unc = 1; // error_byte_result >= 84 / overflow (p.1614)
            continue;
        }
        let b = ecc_sym_byte(grp as i32, pos);
        if b >= 0 {
            // a pad-symbol "correction" is discarded (J.5)
            flit[b as usize] ^= sp;
            ncorr += 1;
        }
    }

    if let Some(c) = corrected {
        *c = ncorr;
    }
    unc
}

// C: flit6_codec.c:Flit6EccAlphaPower
/// `alpha^i` in the ECC field (polynomial 0x11D); lets the KAT pin the spec's Figure 4-35 antilog table.
pub fn flit6_ecc_alpha_power(i: i32) -> u8 {
    gf_pow(gf_ecc(), i)
}

// C: flit6_codec.c:Flit6EccLog
/// `log_alpha(v)` in the ECC field, 0..254 for `v != 0`, -1 for `v == 0` (Figure 4-36).
pub fn flit6_ecc_log(v: u8) -> i32 {
    gf_ecc().log[v as usize] as i32
}
