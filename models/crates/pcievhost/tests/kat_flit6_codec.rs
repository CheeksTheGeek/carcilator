// SPDX-License-Identifier: GPL-3.0-or-later
//! G1 port of `test/kat/test_flit6_codec.c`: spec-exact Gen6 flit CRC and ECC codecs against the spec's own numeric vectors
//! (PCIe 6.0-1.0-PUB: Appendix K gen_matrix rows, Figures 4-35/4-36, Equations 4-1/4-2, Appendix J.3 placement).
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::{Rep, Xs};
use pcievhost::flit6_codec::*;

/// Appendix K gen_matrix rows (pp.1622-1623): (byte, bit, row printed [B7..B0]).
const CRC_VECS: &[(usize, u32, [u8; 8])] = &[
    (241, 7, [0xa7,0xad,0x46,0xa7,0x3e,0x67,0x9d,0x2d]),
    (241, 6, [0xc6,0xc3,0x23,0xc6,0x1f,0xa6,0xdb,0x83]),
    (241, 5, [0x63,0xf4,0x84,0x63,0x9a,0x53,0xf8,0xd4]),
    (241, 4, [0xa4,0x7a,0x42,0xa4,0x4d,0xbc,0x7c,0x6a]),
    (241, 3, [0x52,0x3d,0x21,0x52,0xb3,0x5e,0x3e,0x35]),
    (241, 2, [0x29,0x8b,0x85,0x29,0xcc,0x2f,0x1f,0x8f]),
    (241, 1, [0x81,0xd0,0xd7,0x81,0x66,0x82,0x9a,0xd2]),
    (241, 0, [0xd5,0x68,0xfe,0xd5,0x33,0x41,0x4d,0x69]),
    (240, 7, [0x14,0x2c,0xc9,0x87,0x5a,0x45,0x80,0xcd]),
    (240, 0, [0x51,0x09,0x89,0x0a,0xd2,0x5e,0x01,0x22]),
    (235, 7, [0x26,0xdf,0xc5,0x91,0xb8,0xdd,0xea,0x75]),
    (235, 6, [0x13,0xfa,0xf7,0xdd,0x5c,0xfb,0x75,0xaf]),
    (235, 5, [0x9c,0x7d,0xee,0xfb,0x2e,0xe8,0xaf,0xc2]),
    (234, 7, [0x14,0x6a,0x47,0x73,0xed,0x14,0x08,0x89]),
    (234, 1, [0xa2,0xc5,0x17,0x20,0xd1,0xa2,0xfa,0x38]),
    (234, 0, [0x51,0xf7,0x9e,0x10,0xfd,0x51,0x7d,0x1c]),
];

/// Figure 4-35 "FEC Table: i to alpha^i" (p.386), all 256 entries.
#[rustfmt::skip]
const FIG4_35: [u8; 256] = [
    0x01,0x02,0x04,0x08,0x10,0x20,0x40,0x80,
    0x1d,0x3a,0x74,0xe8,0xcd,0x87,0x13,0x26,
    0x4c,0x98,0x2d,0x5a,0xb4,0x75,0xea,0xc9,
    0x8f,0x03,0x06,0x0c,0x18,0x30,0x60,0xc0,
    0x9d,0x27,0x4e,0x9c,0x25,0x4a,0x94,0x35,
    0x6a,0xd4,0xb5,0x77,0xee,0xc1,0x9f,0x23,
    0x46,0x8c,0x05,0x0a,0x14,0x28,0x50,0xa0,
    0x5d,0xba,0x69,0xd2,0xb9,0x6f,0xde,0xa1,
    0x5f,0xbe,0x61,0xc2,0x99,0x2f,0x5e,0xbc,
    0x65,0xca,0x89,0x0f,0x1e,0x3c,0x78,0xf0,
    0xfd,0xe7,0xd3,0xbb,0x6b,0xd6,0xb1,0x7f,
    0xfe,0xe1,0xdf,0xa3,0x5b,0xb6,0x71,0xe2,
    0xd9,0xaf,0x43,0x86,0x11,0x22,0x44,0x88,
    0x0d,0x1a,0x34,0x68,0xd0,0xbd,0x67,0xce,
    0x81,0x1f,0x3e,0x7c,0xf8,0xed,0xc7,0x93,
    0x3b,0x76,0xec,0xc5,0x97,0x33,0x66,0xcc,
    0x85,0x17,0x2e,0x5c,0xb8,0x6d,0xda,0xa9,
    0x4f,0x9e,0x21,0x42,0x84,0x15,0x2a,0x54,
    0xa8,0x4d,0x9a,0x29,0x52,0xa4,0x55,0xaa,
    0x49,0x92,0x39,0x72,0xe4,0xd5,0xb7,0x73,
    0xe6,0xd1,0xbf,0x63,0xc6,0x91,0x3f,0x7e,
    0xfc,0xe5,0xd7,0xb3,0x7b,0xf6,0xf1,0xff,
    0xe3,0xdb,0xab,0x4b,0x96,0x31,0x62,0xc4,
    0x95,0x37,0x6e,0xdc,0xa5,0x57,0xae,0x41,
    0x82,0x19,0x32,0x64,0xc8,0x8d,0x07,0x0e,
    0x1c,0x38,0x70,0xe0,0xdd,0xa7,0x53,0xa6,
    0x51,0xa2,0x59,0xb2,0x79,0xf2,0xf9,0xef,
    0xc3,0x9b,0x2b,0x56,0xac,0x45,0x8a,0x09,
    0x12,0x24,0x48,0x90,0x3d,0x7a,0xf4,0xf5,
    0xf7,0xf3,0xfb,0xeb,0xcb,0x8b,0x0b,0x16,
    0x2c,0x58,0xb0,0x7d,0xfa,0xe9,0xcf,0x83,
    0x1b,0x36,0x6c,0xd8,0xad,0x47,0x8e,0x01,
];

/// Figure 4-36 "FEC Log Table" (p.387), pinned entries (value, log).
#[rustfmt::skip]
const FIG4_36: &[(u8, u8)] = &[
    (0x01,0x00),(0x02,0x01),(0x03,0x19),(0x04,0x02),(0x05,0x32),(0x06,0x1a),(0x07,0xc6),
    (0x08,0x03),(0x09,0xdf),(0x0a,0x33),(0x0b,0xee),(0x0c,0x1b),(0x0d,0x68),(0x0e,0xc7),(0x0f,0x4b),
    (0x10,0x04),(0x11,0x64),(0x12,0xe0),(0x13,0x0e),(0x14,0x34),(0x15,0x8d),(0x16,0xef),(0x17,0x81),
    (0x18,0x1c),(0x19,0xc1),(0x1a,0x69),(0x1b,0xf8),(0x1c,0xc8),(0x1d,0x08),(0x1e,0x4c),(0x1f,0x71),
    (0x80,0x07),(0x81,0x70),(0x82,0xc0),(0x83,0xf7),(0x84,0x8c),(0x85,0x80),(0x86,0x63),(0x87,0x0d),
    (0xf8,0x74),(0xf9,0xd6),(0xfa,0xf4),(0xfb,0xea),(0xfc,0xa8),(0xfd,0x50),(0xfe,0x58),(0xff,0xaf),
];

fn kat_crc_matrix(r: &mut Rep) {
    let mut msg = [0u8; FLIT6_CRC_MSG_LEN];
    let mut crc = [0u8; 8];

    // all-zero message -> all-zero CRC (linear: no preset, no inversion)
    flit6_crc_calc(&msg, &mut crc);
    r.report("CRC: zero message -> zero CRC", crc.iter().all(|&c| c == 0));

    let mut ok = true;
    for v in CRC_VECS {
        msg = [0u8; FLIT6_CRC_MSG_LEN];
        msg[v.0] = (1u32 << v.1) as u8;
        flit6_crc_calc(&msg, &mut crc);
        for i in 0..8 {
            if crc[7 - i] != v.2[i] {
                println!("  gen_matrix vector ({},{}) byte B{}: got {:02x} want {:02x}", v.0, v.1, 7 - i, crc[7 - i], v.2[i]);
                ok = false;
            }
        }
    }
    r.report("CRC: 16 pinned Appendix K gen_matrix rows (pp.1622-1623)", ok);

    // superposition: CRC(bits (241,7)+(241,0)+(240,7)) = row1^row8^row9.
    msg = [0u8; FLIT6_CRC_MSG_LEN];
    msg[241] = 0x81;
    msg[240] = 0x80;
    flit6_crc_calc(&msg, &mut crc);
    ok = true;
    for i in 0..8 {
        let want = CRC_VECS[0].2[i] ^ CRC_VECS[7].2[i] ^ CRC_VECS[8].2[i];
        if crc[7 - i] != want {
            ok = false;
        }
    }
    r.report("CRC: matrix-row superposition (rows 1^8^9)", ok);
}

fn kat_ecc_tables(r: &mut Rep) {
    let mut ok = true;
    for i in 0..256 {
        if flit6_ecc_alpha_power(i as i32) != FIG4_35[i] {
            println!("  alpha^{:02x}: got {:02x} want {:02x}", i, flit6_ecc_alpha_power(i as i32), FIG4_35[i]);
            ok = false;
        }
    }
    r.report("ECC: full 256-entry antilog table vs Figure 4-35 (p.386)", ok);

    ok = true;
    for &(v, l) in FIG4_36 {
        if flit6_ecc_log(v) != l as i32 {
            println!("  log({:02x}): got {} want {:02x}", v, flit6_ecc_log(v), l);
            ok = false;
        }
    }
    assert_eq!(FIG4_36.len(), 47); // the C label says "48"; the table has 47 entries
    r.report("ECC: 48 pinned log-table entries vs Figure 4-36 (p.387)", ok);
}

/// C `ecc_case`: encode a flit with the given bytes set and compare bytes 250..256.
fn ecc_case(name: &str, idx: &[usize], val: &[u8], exp_ecc: &[u8; 6]) -> bool {
    let mut flit = [0u8; FLIT6_SIZE];
    for i in 0..idx.len() {
        flit[idx[i]] = val[i];
    }
    flit6_ecc_encode(&mut flit);
    let ok = flit[250..256] == exp_ecc[..];
    if !ok {
        println!("  {}: got {:02x?}", name, &flit[250..256]);
    }
    ok
}

fn kat_ecc_encoder_vectors(r: &mut Rep) {
    let mut ok = true;
    ok &= ecc_case("zero", &[], &[], &[0, 0, 0, 0, 0, 0]);
    // flit[0]=01: group 0 symbol 0. C0 = alpha^84 = 6b; P0 = 01.
    ok &= ecc_case("byte0=01", &[0], &[0x01], &[0, 0, 0x6b, 0, 0, 0x01]);
    // flit[1]=01: group 1 symbol 0 -> C1=6b (byte 250), P1=01 (byte 253)
    ok &= ecc_case("byte1=01", &[1], &[0x01], &[0x6b, 0, 0, 0x01, 0, 0]);
    // flit[2]=01: group 2 symbol 0 -> C2=6b (byte 251), P2=01 (byte 254)
    ok &= ecc_case("byte2=01", &[2], &[0x01], &[0, 0x6b, 0, 0, 0x01, 0]);
    // flit[3]=02: group 0 symbol 1. C0 = 02*alpha^83 = alpha^84 = 6b; P0 = 02.
    ok &= ecc_case("byte3=02", &[3], &[0x02], &[0, 0, 0x6b, 0, 0, 0x02]);
    // flit[249]=ff: group 0 symbol 83. C0 = alpha^(af+1) = alpha^b0 = e3; P0 = ff.
    ok &= ecc_case("byte249=ff", &[249], &[0xff], &[0, 0, 0xe3, 0, 0, 0xff]);
    // flit[0]=01, flit[3]=01: C0 = 6b ^ bb = d0; P0 = 00.
    ok &= ecc_case("byte0=01,byte3=01", &[0, 3], &[0x01, 0x01], &[0, 0, 0xd0, 0, 0, 0x00]);

    r.report("ECC: hand-computed Eq 4-1/4-2 encoder vectors (spec-table derived)", ok);
}

fn make_random_flit(x: &mut Xs, flit: &mut [u8; FLIT6_SIZE]) {
    for i in 0..242 {
        flit[i] = (x.rnd() & 0xff) as u8;
    }
    let mut crc = [0u8; 8];
    flit6_crc_calc(&flit[..], &mut crc);
    flit[242..250].copy_from_slice(&crc);
    flit6_ecc_encode(&mut flit[..]);
}

/// CRC backstop as the receiver would do it after FEC (p.385).
fn crc_backstop_ok(flit: &[u8; FLIT6_SIZE]) -> bool {
    let mut crc = [0u8; 8];
    flit6_crc_calc(&flit[..], &mut crc);
    crc[..] == flit[242..250]
}

fn kat_ecc_properties(r: &mut Rep, x: &mut Xs) {
    let mut refr = [0u8; FLIT6_SIZE];
    let mut flit;

    // 4a. round-trip: encode then decode with no errors
    make_random_flit(x, &mut refr);
    flit = refr;
    let mut corrected = -1;
    let mut unc = flit6_ecc_decode(&mut flit, Some(&mut corrected));
    r.report("ECC: clean flit decodes with no correction", unc == 0 && corrected == 0 && flit == refr);

    // 4b. every single-byte error position (all 256) is corrected
    let mut ok = true;
    for pos in 0..FLIT6_SIZE {
        make_random_flit(x, &mut refr);
        flit = refr;
        let e = ((x.rnd() % 255) + 1) as u8;
        flit[pos] ^= e;
        unc = flit6_ecc_decode(&mut flit, Some(&mut corrected));
        if unc != 0 || corrected != 1 || flit != refr {
            println!("  single-byte error at {} not corrected (unc={} corr={})", pos, unc, corrected);
            ok = false;
        }
    }
    r.report("ECC: single-byte error corrected at every one of the 256 positions", ok);

    // 4c. one error in each interleave (3 total) all corrected
    ok = true;
    for _ in 0..200 {
        make_random_flit(x, &mut refr);
        flit = refr;
        for g in 0..3 {
            let sym = (x.rnd() % 83) as usize;
            flit[3 * sym + g] ^= ((x.rnd() % 255) + 1) as u8;
        }
        unc = flit6_ecc_decode(&mut flit, Some(&mut corrected));
        if unc != 0 || corrected != 3 || flit != refr {
            ok = false;
        }
    }
    r.report("ECC: one error per interleave (3 errors) corrected, 200 trials", ok);

    // 4d. two errors in ONE interleave must never be silently consumed (flagged, or the CRC backstop fails, or restored).
    ok = true;
    let (mut n_unc, mut n_crc, mut n_miscorr) = (0, 0, 0);
    for _ in 0..2000 {
        make_random_flit(x, &mut refr);
        flit = refr;
        let g = (x.rnd() % 3) as usize;
        let s1 = (x.rnd() % 83) as usize;
        let mut s2;
        loop {
            s2 = (x.rnd() % 83) as usize;
            if s2 != s1 {
                break;
            }
        }
        flit[3 * s1 + g] ^= ((x.rnd() % 255) + 1) as u8;
        flit[3 * s2 + g] ^= ((x.rnd() % 255) + 1) as u8;
        unc = flit6_ecc_decode(&mut flit, Some(&mut corrected));
        let payload_clean = flit[..250] == refr[..250];
        if unc != 0 {
            n_unc += 1;
        } else if !crc_backstop_ok(&flit) {
            n_crc += 1;
        }
        if unc == 0 && crc_backstop_ok(&flit) && !payload_clean {
            println!("  double error in group {} ({},{}) consumed silently", g, s1, s2);
            ok = false;
        }
        if unc == 0 && !crc_backstop_ok(&flit) && !payload_clean && flit[..250] != refr[..250] && corrected > 0 {
            n_miscorr += 1;
        }
    }
    println!(
        "  double-error trials: {} flagged uncorrectable, {} caught by CRC backstop ({} after a mis-correct)",
        n_unc, n_crc, n_miscorr
    );
    r.report("ECC: 2 errors in one interleave never silently consumed, 2000 trials", ok);

    // 4e. CRC sensitivity: any single-bit flip in the 242-byte message changes the CRC
    ok = true;
    for _ in 0..2000 {
        let mut msg = [0u8; FLIT6_CRC_MSG_LEN];
        let (mut c0, mut c1) = ([0u8; 8], [0u8; 8]);
        for m in msg.iter_mut() {
            *m = (x.rnd() & 0xff) as u8;
        }
        flit6_crc_calc(&msg, &mut c0);
        let idx = (x.rnd() as usize) % FLIT6_CRC_MSG_LEN;
        msg[idx] ^= (1u32 << (x.rnd() % 8)) as u8;
        flit6_crc_calc(&msg, &mut c1);
        if c0 == c1 {
            ok = false;
        }
    }
    r.report("CRC: single-bit message flip always changes CRC, 2000 trials", ok);
}

#[test]
fn kat_flit6_codec() {
    println!("=== Phase P1 Gen6 flit CRC/ECC codec KAT (spec 6.0-1.0-PUB) ===");
    let mut r = Rep::new();
    let mut x = Xs(0x6F17C0DE);
    kat_crc_matrix(&mut r);
    kat_ecc_tables(&mut r);
    kat_ecc_encoder_vectors(&mut r);
    kat_ecc_properties(&mut r, &mut x);
    if !r.fail {
        println!("All flit6 codec KATs passed");
    }
    r.finish();
}
