// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2 codec tests. The USB 3.2 text has NO known-answer sequence for the Gen 2 scrambler (README 2.2), so these are property tests plus one regression pin
//! (computed from the polynomial and Figure 6-12, marked as such): they are not specification KATs.

use usb3::gen2::*;

#[test]
fn scrambler_has_maximal_period() {
    let mut s = Scr2::new(SEED_LANE0);
    let n = (1u32 << 23) - 1;
    for i in 1..=n {
        s.bit();
        if s.s == SEED_LANE0 {
            assert_eq!(i, n, "period {i}, expected 2^23-1");
            return;
        }
    }
    panic!("no period within 2^23-1 steps");
}

#[test]
fn scrambler_regression_pin_and_roundtrip() {
    // REGRESSION PIN, not a specification value: the first 8 scrambled zero bytes for seed 1DBFBCh (lane 0)
    let mut s = Scr2::new(SEED_LANE0);
    let v: Vec<u8> = (0..8).map(|_| s.byte(0)).collect();
    eprintln!("gen2 scrambled zeros: {v:02x?}");
    assert_eq!(v, PIN, "scrambler output changed");
    let mut a = Scr2::new(SEED_LANE1);
    let mut b = Scr2::new(SEED_LANE1);
    for x in 0..=255u8 {
        assert_eq!(b.byte(a.byte(x)), x);
    }
    // the SKP seed fields carry the LFSR state: bit 7 = ~LFSR[22], bits 6:0 = LFSR[22:16]
    let mut tx = Gen2Tx::new(SEED_LANE0);
    tx.data(&[0x5a; 16]);
    let blk = tx.skp(5);
    assert_eq!(blk.sym.len(), 24);
    let n = 20;
    assert_eq!(blk.sym[n], 0x33);
    let b1 = blk.sym[n + 1];
    let st = ((b1 & 0x7f) as u32) << 16 | (blk.sym[n + 2] as u32) << 8 | blk.sym[n + 3] as u32;
    assert_eq!(st, tx.scr.s);
    assert_eq!(b1 >> 7, (!(b1 >> 6)) & 1);
}

const PIN: [u8; 8] = [0x6c, 0xbd, 0x94, 0x98, 0x53, 0xc6, 0xd8, 0xce];

#[test]
fn header_single_bit_correction() {
    for h in [HDR_DATA, HDR_CTRL] {
        assert_eq!(decode_header(h), Some((h, false)));
        for bit in 0..4 {
            assert_eq!(decode_header(h ^ (1 << bit)), Some((h, true)), "single-bit error on {h:04b}");
        }
    }
    assert_eq!(decode_header(0b0101), None, "two-bit error is detected, not corrected");
    assert_eq!(decode_header(0b1001), None);
}

#[test]
fn bit_serialization_roundtrip_and_skp_length() {
    let mut tx = Gen2Tx::new(SEED_LANE0);
    let blocks = vec![tx.sync(SEED_LANE0), tx.tseq(), tx.ts1(0), tx.skp(5), tx.ts2(0), tx.sds(), tx.data(&[1; 16])];
    let bits = to_bits(&blocks);
    assert_eq!(bits.len(), 6 * 132 + 4 + 192);
    let back = from_bits(&bits, 24);
    assert_eq!(back, blocks);
}

#[test]
fn a_correct_training_sequence_passes_the_block_checker() {
    let mut tx = Gen2Tx::new(SEED_LANE0);
    let mut c = Gen2Checker::new(SEED_LANE0);
    let mut sent = 0;
    let feed = |c: &mut Gen2Checker, b: Block| c.block(b.hdr, &b.sym);
    // TSEQ: SYNC every 16384 sets
    for i in 0..40_000u32 {
        if i % 16384 == 0 {
            let b = tx.sync(SEED_LANE0);
            feed(&mut c, b);
        }
        let b = tx.tseq();
        feed(&mut c, b);
        sent += 1;
    }
    // TS1 / TS2 with SYNC every 32 sets and a varying link function; SKP ordered sets in between
    for i in 0..4000u32 {
        if i % 32 == 0 {
            let b = tx.sync(SEED_LANE0);
            feed(&mut c, b);
        }
        if i % 7 == 0 {
            let b = tx.skp(5);
            feed(&mut c, b);
        }
        let b = if i % 2 == 0 { tx.ts1((i % 3) as u8) } else { tx.ts2(0x08) };
        feed(&mut c, b);
    }
    let b = tx.sds();
    feed(&mut c, b);
    for i in 0..50u8 {
        let b = tx.data(&[i; 16]);
        feed(&mut c, b);
    }
    assert_eq!(sent, 40_000);
    for v in c.v.iter().take(5) {
        eprintln!("{} {}", v.rule.id(), v.msg);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
}

#[test]
fn dc_balance_symbols_are_used_and_keep_the_balance_bounded() {
    let mut tx = Gen2Tx::new(SEED_LANE0);
    let mut used = 0;
    let mut maxbal = 0;
    for i in 0..20_000u32 {
        if i % 16384 == 0 {
            tx.sync(SEED_LANE0);
        }
        let b = tx.tseq();
        if matches!(b.sym[14], 0xdf | 0x20) || matches!(b.sym[15], 0xf7 | 0x08) {
            used += 1;
        }
        maxbal = maxbal.max(tx.dc.abs());
    }
    eprintln!("DC-balance symbols used in {used} of 20000 blocks, max |balance| {maxbal}");
    assert!(used > 0, "the DC balance algorithm never fired");
    assert!(maxbal < 200);
}
