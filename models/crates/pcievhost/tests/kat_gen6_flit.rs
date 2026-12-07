// SPDX-License-Identifier: GPL-3.0-or-later
//! G1 port of `test/kat/test_gen6_flit.c`: the Gen6 256-byte flit container on the spec byte map (PCIe 6.0 4.2.3.3 p.351) plus
//! the gen6_flit striping/typed-flit layer. ECC-correct first, then CRC-check (p.352).
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::{Rep, Xs};
use pcievhost::flit::*;
use pcievhost::flit6_codec::*;
use pcievhost::gen6_flit::*;

/// Flit byte index backing ECC data symbol `i` of interleave `grp` (Appendix J.3 group split).
fn ilv_byte(grp: i32, i: i32) -> i32 {
    if i < 83 {
        return 3 * i + grp;
    }
    if grp == 0 {
        249
    } else {
        -1
    }
}

#[test]
fn kat_gen6_flit() {
    println!("=== Phase P2 Gen6 spec-byte-map flit container KAT ===");
    println!("    layout: TL[0..235] DLP[236..241] CRC[242..249] ECC[250..255]");
    let mut r = Rep::new();
    let mut x = Xs(0xA5A5F00D);

    // 1. byte-exact pack -> unpack round-trip
    {
        let lens = [0usize, 1, 2, 100, 233, FLIT_PAYLOAD_MAX];
        let mut okall = true;
        for &len in &lens {
            let mut payload = [0u8; FLIT_PAYLOAD_MAX];
            let mut flit = [0u8; FLIT_SIZE];
            let mut out = [0u8; FLIT_PAYLOAD_MAX];
            for i in 0..len {
                payload[i] = (x.rnd() & 0xff) as u8;
            }
            if flit_pack(Some(&payload), len as i32, &mut flit) != 0 {
                okall = false;
                break;
            }
            let (mut plen, mut corr, mut crc_ok) = (-1, -1, 0);
            let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut plen), Some(&mut corr), Some(&mut crc_ok));
            okall &= rc == 0 && crc_ok == 1 && corr == 0 && plen == len as i32;
            okall &= len == 0 || out[..len] == payload[..len];
        }
        // geometry guard: >234B payload must be rejected
        let big = [0xAAu8; FLIT_PAYLOAD_MAX + 1];
        let mut flit = [0u8; FLIT_SIZE];
        okall &= flit_pack(Some(&big), FLIT_PAYLOAD_MAX as i32 + 1, &mut flit) != 0;
        println!("    round-trip lens {{0,1,2,100,233,234}} byte-exact; len 235 rejected");
        r.report("Test 1: pack->unpack round-trip is byte-exact (memcmp) at every length", okall);
    }

    // 2. single-byte error at EVERY position (each interleave, each class)
    {
        let mut payload = [0u8; FLIT_PAYLOAD_MAX];
        let mut golden = [0u8; FLIT_SIZE];
        for p in payload.iter_mut() {
            *p = (x.rnd() & 0xff) as u8;
        }
        flit_pack(Some(&payload), FLIT_PAYLOAD_MAX as i32, &mut golden);

        let mut okall = true;
        let mut per_ilv = [0i32; 3];
        let (mut cls_tl, mut cls_dlp, mut cls_crc, mut cls_chk, mut cls_par) = (0, 0, 0, 0, 0);
        for pos in 0..FLIT_SIZE {
            let mut flit = golden;
            let mut out = [0u8; FLIT_PAYLOAD_MAX];
            flit[pos] ^= (1 + (x.rnd() % 255)) as u8;

            let (mut plen, mut corr, mut crc_ok) = (0, 0, 0);
            let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut plen), Some(&mut corr), Some(&mut crc_ok));
            let good = rc == 0
                && crc_ok == 1
                && corr == 1
                && plen == FLIT_PAYLOAD_MAX as i32
                && out == payload
                && flit == golden;
            okall &= good;
            if good {
                if pos < FLIT_OFF_DLP {
                    cls_tl += 1;
                } else if pos < FLIT_OFF_CRC {
                    cls_dlp += 1;
                } else if pos < FLIT_OFF_ECC {
                    cls_crc += 1;
                } else if pos < 253 {
                    cls_chk += 1; // C1 C2 C0
                } else {
                    cls_par += 1; // P1 P2 P0
                }
                let ilv = if pos == 249 {
                    0
                } else if pos == 250 || pos == 253 {
                    1
                } else if pos == 251 || pos == 254 {
                    2
                } else if pos == 252 || pos == 255 {
                    0
                } else {
                    pos % 3
                };
                per_ilv[ilv] += 1;
            }
        }
        println!(
            "    256/256 single-byte errors corrected: TL={} DLP={} CRC={} check={} parity={} (ilv0={} ilv1={} ilv2={})",
            cls_tl, cls_dlp, cls_crc, cls_chk, cls_par, per_ilv[0], per_ilv[1], per_ilv[2]
        );
        r.report(
            "Test 2: a single-byte error in EVERY interleave position class is ECC-corrected",
            okall && cls_tl == 236 && cls_dlp == 6 && cls_crc == 8 && cls_chk == 3 && cls_par == 3,
        );
    }

    // 3. double-error-in-one-interleave containment: 2000 randomized trials, ZERO silent acceptances
    {
        const NTRIAL: i32 = 2000;
        let (mut flagged, mut crc_caught, mut accepted, mut silent_wrong) = (0, 0, 0, 0);
        for _ in 0..NTRIAL {
            let len = 1 + (x.rnd() % FLIT_PAYLOAD_MAX as u32) as usize;
            let mut payload = [0u8; FLIT_PAYLOAD_MAX];
            let mut flit = [0u8; FLIT_SIZE];
            let mut out = [0u8; FLIT_PAYLOAD_MAX];
            for i in 0..len {
                payload[i] = (x.rnd() & 0xff) as u8;
            }
            flit_pack(Some(&payload), len as i32, &mut flit);

            // two distinct data-symbol errors in ONE interleave
            let grp = (x.rnd() % 3) as i32;
            let nsym: u32 = if grp == 0 { 84 } else { 83 };
            let i1 = (x.rnd() % nsym) as i32;
            let mut i2 = (x.rnd() % nsym) as i32;
            while i2 == i1 {
                i2 = (x.rnd() % nsym) as i32;
            }
            flit[ilv_byte(grp, i1) as usize] ^= (1 + (x.rnd() % 255)) as u8;
            flit[ilv_byte(grp, i2) as usize] ^= (1 + (x.rnd() % 255)) as u8;

            // classify the ECC verdict on a probe copy (decode mutates)
            let mut ecc_probe = flit;
            let ecc_unc = flit6_ecc_decode(&mut ecc_probe, None);

            let (mut plen, mut corr, mut crc_ok) = (0, 0, 0);
            let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut plen), Some(&mut corr), Some(&mut crc_ok));

            if rc == 0 {
                accepted += 1;
                if plen != len as i32 || out[..len] != payload[..len] {
                    silent_wrong += 1;
                }
            } else if ecc_unc != 0 {
                flagged += 1;
            } else {
                crc_caught += 1; // ECC mis-corrected; CRC was the backstop
            }
        }
        println!(
            "    {} trials: ECC-flagged={} CRC-caught-miscorrection={} accepted={} silent-wrong={}",
            NTRIAL, flagged, crc_caught, accepted, silent_wrong
        );
        r.report(
            "Test 3: 2000 double-error-in-one-interleave trials -> ZERO silent acceptances",
            accepted == 0 && silent_wrong == 0 && flagged + crc_caught == NTRIAL && crc_caught > 0,
        );
    }

    // 4. header/DLP region + byte-map integrity
    {
        let len = 100usize;
        let mut payload = [0u8; FLIT_PAYLOAD_MAX];
        let mut flit = [0u8; FLIT_SIZE];
        let zeros = [0u8; FLIT_SIZE];
        for i in 0..len {
            payload[i] = (0xC0 + i) as u8;
        }
        flit_pack(Some(&payload), len as i32, &mut flit);

        let mut okall = true;
        // container length header at TL[0..1], big-endian
        okall &= flit[0] == 0x00 && flit[1] == len as u8;
        // caller payload at TL[2..2+len-1]; rest of TL zero-padded
        okall &= flit[FLIT_OFF_PAYLOAD..FLIT_OFF_PAYLOAD + len] == payload[..len];
        let pad = FLIT_TL_BYTES - FLIT_LEN_BYTES - len;
        okall &= flit[FLIT_OFF_PAYLOAD + len..FLIT_OFF_PAYLOAD + len + pad] == zeros[..pad];
        // DLP0..DLP5 zero until Phase P5
        okall &= flit[FLIT_OFF_DLP..FLIT_OFF_DLP + FLIT_DLP_BYTES] == zeros[..FLIT_DLP_BYTES];
        // stored CRC == spec CRC over bytes [0..241]
        let mut crc = [0u8; FLIT6_CRC_LEN];
        flit6_crc_calc(&flit, &mut crc);
        okall &= flit[FLIT_OFF_CRC..FLIT_OFF_CRC + FLIT_CRC_BYTES] == crc;
        // ECC encode is idempotent over a coded flit
        let mut re = flit;
        flit6_ecc_encode(&mut re);
        okall &= re == flit;
        // a clean unpack corrects nothing and leaves the image untouched
        let mut img = flit;
        let mut out = [0u8; FLIT_PAYLOAD_MAX];
        let (mut plen, mut corr, mut crc_ok) = (0, -1, 0);
        okall &= flit_unpack(&mut img, Some(&mut out), Some(&mut plen), Some(&mut corr), Some(&mut crc_ok)) == 0;
        okall &= corr == 0 && crc_ok == 1 && img == flit;
        println!("    len@TL[0..1], payload@TL[2..], DLP=0, CRC@242, ECC@250 all verified");
        r.report("Test 4: header/DLP region integrity + spec byte map in place", okall);
    }

    // 5. TLPs spanning containers via gen6_flit striping still round-trip
    {
        let mut stream = vec![0u8; 8000];
        let mut slen = 0usize;
        while slen < 5000 {
            let tlp = 4 + (x.rnd() % 300) as usize; // TLP-ish block, > cap sometimes
            let mut i = 0;
            while i < tlp && slen < stream.len() {
                stream[slen] = (x.rnd() & 0xff) as u8;
                slen += 1;
                i += 1;
            }
        }
        let mut col: Vec<[u8; FLIT_SIZE]> = Vec::new();
        let mut tx = Gen6FlitTx::default();
        gen6_flit_tx_init(&mut tx, Gen6FlitVariant::STD);
        {
            let mut collect = |f: &[u8; FLIT_SIZE]| {
                if col.len() < 512 {
                    col.push(*f);
                }
            };
            gen6_flit_tx_push(&mut tx, &stream, slen as i32, Some(&mut collect));
            gen6_flit_tx_flush(&mut tx, Some(&mut collect));
        }
        let n = col.len() as i32;
        let spanning = n > slen as i32 / GEN6_CONTENT_STD; // stream MUST span flits

        let widths = [16, 4, 1];
        let mut okall = n >= 2 && spanning;
        let mut w = 0;
        while w < 3 && okall {
            let mut recon = vec![0u8; 9000];
            let mut rlen = 0usize;
            for f in 0..col.len() {
                let mut lanebuf = [[0u8; FLIT_SIZE]; 16];
                let mut counts = [0i32; 16];
                let mut wire = [0u8; FLIT_SIZE];
                let mut chunk = [0u8; FLIT_PAYLOAD_MAX];
                let mut add = 0;
                gen6_flit_stripe(&col[f], widths[w], &mut lanebuf, &mut counts);
                gen6_flit_destripe(&mut wire, widths[w], &lanebuf);
                if gen6_flit_rx(&mut wire, Some(&mut chunk), Some(&mut add)) != 0 {
                    okall = false;
                    break;
                }
                recon[rlen..rlen + add as usize].copy_from_slice(&chunk[..add as usize]);
                rlen += add as usize;
            }
            okall &= rlen == slen && recon[..slen] == stream[..slen];
            w += 1;
        }
        println!("    {} B -> {} flits (spanning={}) striped over 16/4/1 lanes -> byte-exact", slen, n, spanning as i32);
        r.report("Test 5: TLPs spanning containers via striping round-trip byte-exact", okall);
    }

    // 6. non-vacuity: perturb one expected byte -> the check FAILS -> revert
    {
        let mut payload = [0u8; FLIT_PAYLOAD_MAX];
        let mut flit = [0u8; FLIT_SIZE];
        let mut out = [0u8; FLIT_PAYLOAD_MAX];
        for p in payload.iter_mut() {
            *p = (x.rnd() & 0xff) as u8;
        }
        flit_pack(Some(&payload), FLIT_PAYLOAD_MAX as i32, &mut flit);
        let (mut plen, mut corr, mut crc_ok) = (0, 0, 0);
        let rc = flit_unpack(&mut flit, Some(&mut out), Some(&mut plen), Some(&mut corr), Some(&mut crc_ok));
        let base_ok = rc == 0 && crc_ok != 0 && plen == FLIT_PAYLOAD_MAX as i32 && out == payload;

        payload[5] ^= 0x01; // perturb the EXPECTED data
        let detects = out != payload;
        payload[5] ^= 0x01; // revert
        let restored = out == payload;

        println!(
            "    baseline ok={}; expected[5]^=0x01 -> mismatch detected={}; revert -> ok={}",
            base_ok as i32, detects as i32, restored as i32
        );
        r.report(
            "Test 6: non-vacuity -- a perturbed expected byte FAILS the memcmp, revert passes",
            base_ok && detects && restored,
        );
    }

    println!("SUMMARY: {}", if r.fail { "FAIL (one or more tests failed)" } else { "PASS (all 6 tests passed)" });
    r.finish();
}
