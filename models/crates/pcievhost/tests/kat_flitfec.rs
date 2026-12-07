// SPDX-License-Identifier: GPL-3.0-or-later
//! G1 port of `test/flitfec/test_flitfec.c`: Gen6 flit + ECC on the spec byte map (3 interleaves x (check + parity), one byte
//! corrected per interleave; anything more is flagged or caught by the 8B flit CRC, the replay backstop).
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::{Rep, Xs};
use pcievhost::flit::*;
use pcievhost::flit6_codec::*;

fn rnd_byte(x: &mut Xs) -> u8 {
    (x.rnd() & 0xFF) as u8
}

/// Flip a whole byte (symbol error) to a guaranteed-different value.
fn corrupt_symbol(x: &mut Xs, flit: &mut [u8], idx: usize) {
    let delta = rnd_byte(x) | 1;
    flit[idx] ^= delta;
}

/// Fill a payload of `len` random bytes.
fn rand_payload(x: &mut Xs, len: usize) -> [u8; FLIT_PAYLOAD_MAX] {
    let mut p = [0u8; FLIT_PAYLOAD_MAX];
    for b in p.iter_mut().take(len) {
        *b = rnd_byte(x);
    }
    p
}

fn test_roundtrip(r: &mut Rep, x: &mut Xs) {
    let mut ok = true;
    let mut trial = 0;
    while trial < 200 && ok {
        let len = (x.rnd() % (FLIT_PAYLOAD_MAX as u32 + 1)) as usize; // 0..234
        let payload = rand_payload(x, len);

        let mut flit = [0u8; FLIT_SIZE];
        if flit_pack(Some(&payload), len as i32, &mut flit) != 0 {
            ok = false;
            break;
        }

        let mut out = [0u8; FLIT_PAYLOAD_MAX];
        let (mut outlen, mut corrected, mut crc_ok) = (-1, -1, -1);
        let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut outlen), Some(&mut corrected), Some(&mut crc_ok));

        if rc != 0 {
            ok = false;
        }
        if crc_ok == 0 {
            ok = false;
        }
        if corrected != 0 {
            ok = false;
        }
        if outlen != len as i32 {
            ok = false;
        }
        if len > 0 && out[..len] != payload[..len] {
            ok = false;
        }
        trial += 1;
    }
    r.report("Test 1: clean pack->unpack round-trip recovers payload exactly (crc_ok, fec_corrected==0)", ok);
}

fn test_fec_corrects(r: &mut Rep, x: &mut Xs) {
    let len = FLIT_PAYLOAD_MAX;
    let mut ok = true;

    // 2a: 1 symbol error in each interleave (3 scattered).
    let mut trial = 0;
    while trial < 100 && ok {
        let payload = rand_payload(x, len);
        let mut flit = [0u8; FLIT_SIZE];
        flit_pack(Some(&payload), len as i32, &mut flit);

        corrupt_symbol(x, &mut flit, 3); // interleave 0
        corrupt_symbol(x, &mut flit, 7); // interleave 1
        corrupt_symbol(x, &mut flit, 11); // interleave 2

        let mut out = [0u8; FLIT_PAYLOAD_MAX];
        let (mut outlen, mut corrected, mut crc_ok) = (-1, -1, -1);
        let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut outlen), Some(&mut corrected), Some(&mut crc_ok));

        if rc != 0 {
            ok = false;
        }
        if crc_ok == 0 {
            ok = false;
        }
        if corrected <= 0 {
            ok = false;
        }
        if corrected != 3 {
            ok = false;
        }
        if outlen != len as i32 || out[..len] != payload[..len] {
            ok = false;
        }
        trial += 1;
    }
    r.report("Test 2a: ECC corrects 1 byte error per interleave (3 scattered) -> recovered, fec_corrected==3, crc_ok", ok);

    // 2b: byte 249 (interleave-0 last data symbol), a check byte (250 = C1) and a parity byte (254 = P2).
    ok = true;
    trial = 0;
    while trial < 100 && ok {
        let payload = rand_payload(x, len);
        let mut flit = [0u8; FLIT_SIZE];
        flit_pack(Some(&payload), len as i32, &mut flit);

        corrupt_symbol(x, &mut flit, 249);
        corrupt_symbol(x, &mut flit, 250);
        corrupt_symbol(x, &mut flit, 254);

        let mut out = [0u8; FLIT_PAYLOAD_MAX];
        let (mut outlen, mut corrected, mut crc_ok) = (-1, -1, -1);
        let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut outlen), Some(&mut corrected), Some(&mut crc_ok));

        if rc != 0 {
            ok = false;
        }
        if crc_ok == 0 {
            ok = false;
        }
        if corrected != 3 {
            ok = false;
        }
        if outlen != len as i32 || out[..len] != payload[..len] {
            ok = false;
        }
        trial += 1;
    }
    r.report(
        "Test 2b: ECC corrects errors at byte 249 + check + parity positions (1/interleave) -> recovered, fec_corrected==3, crc_ok",
        ok,
    );

    // 2c: a 3-byte consecutive burst (exactly 1 per interleave) is correctable.
    ok = true;
    trial = 0;
    while trial < 100 && ok {
        let payload = rand_payload(x, len);
        let mut flit = [0u8; FLIT_SIZE];
        flit_pack(Some(&payload), len as i32, &mut flit);

        for i in 50..53 {
            corrupt_symbol(x, &mut flit, i);
        }

        let mut out = [0u8; FLIT_PAYLOAD_MAX];
        let (mut outlen, mut corrected, mut crc_ok) = (-1, -1, -1);
        let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut outlen), Some(&mut corrected), Some(&mut crc_ok));

        if rc != 0 {
            ok = false;
        }
        if crc_ok == 0 {
            ok = false;
        }
        if corrected != 3 {
            ok = false;
        }
        if out[..len] != payload[..len] {
            ok = false;
        }
        trial += 1;
    }
    r.report("Test 2c: ECC corrects a 3-byte consecutive burst (1/interleave)", ok);
}

fn test_uncorrectable(r: &mut Rep, x: &mut Xs) {
    let len = FLIT_PAYLOAD_MAX;
    let mut ok = true;
    let mut caught = 0;
    let mut trials = 0;

    for _ in 0..300 {
        let payload = rand_payload(x, len);
        let mut flit = [0u8; FLIT_SIZE];
        flit_pack(Some(&payload), len as i32, &mut flit);

        // Hammer ONE interleave with 5 errors (indices 0,3,6,9,12 are all interleave 0).
        for k in 0..5 {
            corrupt_symbol(x, &mut flit, k * 3);
        }

        let mut out = [0u8; FLIT_PAYLOAD_MAX];
        let (mut outlen, mut corrected, mut crc_ok) = (-1, -1, -1);
        let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut outlen), Some(&mut corrected), Some(&mut crc_ok));

        trials += 1;
        // Never silently return rc 0 with wrong payload.
        if rc == 0 {
            if out[..len] != payload[..len] {
                ok = false;
            }
        } else {
            caught += 1;
        }
    }

    // Every >capacity flit must be flagged (rc != 0).
    if caught != trials {
        ok = false;
    }

    r.report("Test 3: > capacity errors flagged uncorrectable/CRC-fail (never silent wrong data) -> replay trigger", ok);
    println!("        (flagged {}/{} corrupted flits)", caught, trials);
}

fn test_crc_detect(r: &mut Rep, x: &mut Xs) {
    let len = FLIT_PAYLOAD_MAX;
    let mut ok = true;

    let mut trial = 0;
    while trial < 100 && ok {
        let payload = rand_payload(x, len);
        let mut flit = [0u8; FLIT_SIZE];
        flit_pack(Some(&payload), len as i32, &mut flit);

        // Mutate the payload and re-encode the ECC so it is self-consistent; the stored 8B CRC is now stale.
        flit[10] ^= 0xA5;
        flit[200] ^= 0x3C;
        flit6_ecc_encode(&mut flit);

        let mut out = [0u8; FLIT_PAYLOAD_MAX];
        let (mut outlen, mut corrected, mut crc_ok) = (-1, -1, -1);
        let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut outlen), Some(&mut corrected), Some(&mut crc_ok));

        if corrected != 0 {
            ok = false; // ECC saw a consistent codeword
        }
        if crc_ok != 0 {
            ok = false; // but the CRC must flag the mismatch
        }
        if rc == 0 {
            ok = false; // overall: not good -> replay
        }
        trial += 1;
    }
    r.report("Test 4: flit CRC detects ECC-invisible corruption (crc_ok false, returns non-zero) -> replay backstop", ok);
}

#[test]
fn kat_flitfec() {
    println!("=== Movement IV: Gen6 flit + FEC KAT (P2 spec byte map) ===");
    println!("ECC: 3 interleaves x (check+parity), corrects 1 byte/interleave (<=3 scattered bytes/flit);");
    println!("     more is flagged or caught by the 8B flit CRC -- the replay backstop.\n");
    let mut r = Rep::new();
    let mut x = Xs(0xC0FFEE);
    test_roundtrip(&mut r, &mut x);
    test_fec_corrects(&mut r, &mut x);
    test_uncorrectable(&mut r, &mut x);
    test_crc_detect(&mut r, &mut x);
    println!();
    println!("SUMMARY: {}", if r.fail { "FAIL (one or more tests failed)" } else { "PASS (all tests passed)" });
    r.finish();
}
