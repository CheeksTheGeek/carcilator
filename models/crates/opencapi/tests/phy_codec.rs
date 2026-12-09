// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The lane layer codec: PRBS23 scrambler (DL 2.0 10.3, Figure 10-1), lane multiplexing tables (2.8, Tables 2-12 .. 2-14), lane reversal (Table 2-21), 64/66 headers
//! (10.1, 10.2), lock on TS1, round trips through `PhyTx` and `PhyRx`.
#![allow(clippy::needless_range_loop)]

use opencapi::flit::*;
use opencapi::phy::*;
use opencapi::train::{Beat, TS1};
use periph::Ps;

#[test]
fn galois_register_follows_the_polynomial_and_is_maximal() {
    // the circuit of Figure 10-1 (stage e = x^e: XOR boxes after the stages 21, 16, 8, 5, 2 of x^23 + x^21 + x^16 + x^8 + x^5 + x^2 + 1) emits the sequence of the reciprocal polynomial in time order
    let mut g = Galois(0x12_3457);
    let o: Vec<u32> = (0..400).map(|_| g.next_bit()).collect();
    for n in 0..o.len() - 23 {
        assert_eq!(o[n + 23], o[n + 21] ^ o[n + 18] ^ o[n + 15] ^ o[n + 7] ^ o[n + 2] ^ o[n], "n={n}");
    }
    // period 2^23 - 1
    let s0 = 0x4_0001;
    let mut g = Galois(s0);
    let mut n = 0u32;
    loop {
        g.next_bit();
        n += 1;
        if g.0 == s0 {
            break;
        }
        assert!(n < (1 << 23), "period too long");
    }
    assert_eq!(n, (1 << 23) - 1);
}

#[test]
fn keystream_window_equals_galois_output() {
    for s in [1u32, 0x7F_FFFF, 0x2D_5A5A, 0x55_5555] {
        let mut k = Ks::from_galois(s);
        let mut g = Galois(s);
        for i in 0..500 {
            assert_eq!(k.bit() as u32, g.next_bit(), "s={s:x} i={i}");
        }
    }
}

#[test]
fn lock_captures_the_state_from_a_ts1_block() {
    for lane in 0..LANES {
        let mut tx = Ks::from_galois(lane_seed(lane));
        let ks = tx.bits(64);
        let payload = TS1 ^ ks;
        let mut rx = Ks::lock(payload ^ TS1).expect("lock");
        assert_eq!(rx, tx);
        assert_eq!(rx.bits(64), tx.bits(64));
    }
    // a block that is not a keystream of the polynomial is rejected
    assert!(Ks::lock(0x1234_5678_9ABC_DEF1).is_none());
    assert!(Ks::lock(0).is_none());
}

#[test]
fn lane_seeds_are_nonzero_and_distinct() {
    let s: Vec<u32> = (0..LANES).map(lane_seed).collect();
    assert!(s.iter().all(|&x| x != 0 && x <= Ks::MASK));
    let mut t = s.clone();
    t.sort_unstable();
    t.dedup();
    assert_eq!(t.len(), LANES);
}

fn pattern() -> [u8; 64] {
    core::array::from_fn(|i| i as u8)
}

#[test]
fn mux_tables_are_bijections() {
    // every flit byte is carried exactly once (a transcription error in a table cannot satisfy this)
    for (m, len) in [(Mode::X8, 64), (Mode::Outside, 64), (Mode::Inside, 64), (Mode::X8, 16), (Mode::Outside, 16), (Mode::Inside, 16)] {
        let mut seen = vec![0u32; len];
        for c in 0..m.cycles(len) {
            for l in 0..LANES {
                if let Some(w) = m.word(l, c, &pattern()[..len]) {
                    seen[(w & 0xFF) as usize] += 1;
                    seen[(w >> 8) as usize] += 1;
                }
            }
        }
        assert!(seen.iter().all(|&n| n == 1), "{m:?} {len}: {seen:?}");
    }
}

#[test]
fn mux_x8_matches_table_2_12() {
    let f = pattern();
    assert_eq!(Mode::X8.word(0, 0, &f), Some(0x0100));
    assert_eq!(Mode::X8.word(7, 0, &f), Some(0x0F0E));
    assert_eq!(Mode::X8.word(0, 1, &f), Some(0x1110));
    assert_eq!(Mode::X8.word(4, 2, &f), Some(0x2928));
    assert_eq!(Mode::X8.word(7, 3, &f), Some(0x3F3E));
}

#[test]
fn mux_half_width_matches_tables_2_13_and_2_14() {
    let f = pattern();
    // Table 2-13 (outside lanes 0, 2, 5, 7): cycle 0 lane 0 1:0, lane 2 5:4, lane 5 9:8, lane 7 13:12; cycle 1 lane 0 3:2; cycle 2 lane 0 17:16; cycle 7 lane 7 63:62
    assert_eq!(Mode::Outside.word(0, 0, &f), Some(0x0100));
    assert_eq!(Mode::Outside.word(2, 0, &f), Some(0x0504));
    assert_eq!(Mode::Outside.word(5, 0, &f), Some(0x0908));
    assert_eq!(Mode::Outside.word(7, 0, &f), Some(0x0D0C));
    assert_eq!(Mode::Outside.word(0, 1, &f), Some(0x0302));
    assert_eq!(Mode::Outside.word(0, 2, &f), Some(0x1110));
    assert_eq!(Mode::Outside.word(7, 7, &f), Some(0x3F3E));
    assert_eq!(Mode::Outside.word(1, 0, &f), None);
    // Table 2-14 (inside lanes 1, 3, 4, 6): cycle 0 lane 1 1:0, lane 3 5:4, lane 4 9:8, lane 6 13:12; cycle 7 lane 6 63:62
    assert_eq!(Mode::Inside.word(1, 0, &f), Some(0x0100));
    assert_eq!(Mode::Inside.word(3, 0, &f), Some(0x0504));
    assert_eq!(Mode::Inside.word(4, 0, &f), Some(0x0908));
    assert_eq!(Mode::Inside.word(6, 0, &f), Some(0x0D0C));
    assert_eq!(Mode::Inside.word(6, 7, &f), Some(0x3F3E));
    assert_eq!(Mode::Inside.word(0, 0, &f), None);
    assert_eq!(Mode::X8.cycles(64), 4);
    assert_eq!(Mode::Outside.cycles(64), 8);
    assert_eq!(Mode::X8.cycles(16), 1);
    assert_eq!(Mode::Outside.mask(), 0b1010_0101);
    assert_eq!(Mode::Inside.mask(), 0b0101_1010);
}

#[test]
fn lane_reversal_is_table_2_21() {
    for l in 0..8 {
        assert_eq!(reversed(l), 7 - l);
    }
}

fn data_flit(seed: u8) -> Flit {
    let mut f = Flit::zero(FLIT);
    for i in 0..64 {
        f.b[i] = seed.wrapping_mul(7).wrapping_add((i as u8).wrapping_mul(13));
    }
    f
}

fn run(tx: &mut PhyTx, rx: &mut PhyRx, t: &mut Ps, beats: &[Beat]) -> Vec<(Ps, Beat)> {
    let mut out = vec![];
    for b in beats {
        for cy in tx.beat(*t, b) {
            if let Some(x) = rx.cycle(&cy) {
                out.push(x);
            }
        }
        *t += SLOT_PS;
    }
    out
}

#[test]
fn x8_flit_roundtrip() {
    let mut tx = PhyTx::new(PhyCfg::default());
    let mut rx = PhyRx::new(PhyCfg::default());
    let mut t = 0;
    let out = run(&mut tx, &mut rx, &mut t, &[Beat::A, Beat::B(31), Beat::Sync, Beat::Block(TS1), Beat::Block(TS1), Beat::Flit(data_flit(1)), Beat::Flit(data_flit(2))]);
    assert_eq!(out.len(), 7);
    assert_eq!(out[0], (0, Beat::A));
    assert_eq!(out[1].1, Beat::B(31));
    assert_eq!(out[3].1, Beat::Block(TS1));
    assert_eq!(out[4].1, Beat::Block(TS1));
    assert_eq!(out[5], (5 * SLOT_PS, Beat::Flit(data_flit(1))));
    assert_eq!(out[6], (6 * SLOT_PS, Beat::Flit(data_flit(2))));
}

#[test]
fn headers_are_01_for_data_and_10_for_control() {
    let mut tx = PhyTx::new(PhyCfg::default());
    let c = tx.beat(0, &Beat::Block(TS1));
    assert!(c[0].first && !c[1].first);
    assert_eq!(c[0].hdr, [HDR_CTL; 8]);
    let d = tx.beat(SLOT_PS, &Beat::Flit(data_flit(3)));
    assert_eq!(d[0].hdr, [HDR_DATA; 8]);
    // the payload is scrambled: lane 0 differs from the plaintext
    let plain = Mode::X8.word(0, 0, &data_flit(3).b).unwrap();
    assert_ne!(d[0].w[0], plain);
    // patterns are raw (never scrambled)
    let a = tx.beat(2 * SLOT_PS, &Beat::A);
    assert!(a.iter().all(|c| c.raw == 1 && c.w == [0xFF00; 8]));
}

#[test]
fn scrambler_continues_across_retrain() {
    // 10.3 note 1: the transmit scrambler is not reset when the link retrains; a receiver that stays locked descrambles the next TS1 correctly
    let mut tx = PhyTx::new(PhyCfg::default());
    let mut rx = PhyRx::new(PhyCfg::default());
    let mut t = 0;
    let got = run(&mut tx, &mut rx, &mut t, &[Beat::Block(TS1), Beat::Flit(data_flit(1)), Beat::Flit(data_flit(2)), Beat::Block(TS1), Beat::Flit(data_flit(3))]);
    assert_eq!(got[3].1, Beat::Block(TS1));
    assert_eq!(got[4].1, Beat::Flit(data_flit(3)));
}

#[test]
fn parity_headers_follow_10_2() {
    let cfg = PhyCfg { parity: true, ..Default::default() };
    let mut tx = PhyTx::new(cfg);
    let mut t = 0;
    tx.beat(t, &Beat::Block(TS1));
    t += SLOT_PS;
    let mut prev: [u32; 8] = [0; 8];
    let mut flip = [false; 8];
    let mut odd_seen = 0;
    for s in 0..40u8 {
        let f = data_flit(s);
        let cys = tx.beat(t, &Beat::Flit(f));
        for l in 0..8 {
            let want = if prev[l] == 0 {
                1
            } else {
                let h = if flip[l] { 3 } else { 0 };
                flip[l] = !flip[l];
                odd_seen += 1;
                h
            };
            assert_eq!(cys[0].hdr[l], want, "s={s} lane={l}");
        }
        for l in 0..8 {
            let mut p = 0;
            for c in 0..4 {
                p ^= Mode::X8.word(l, c, &f.b).unwrap().count_ones() & 1;
            }
            prev[l] = p;
        }
        t += SLOT_PS;
    }
    assert!(odd_seen > 20, "{odd_seen}");
}

#[test]
fn short_idle_flits_are_quarter_blocks() {
    let mut tx = PhyTx::new(PhyCfg::default());
    tx.beat(0, &Beat::Block(TS1));
    let mut f = Flit::zero(SHORT);
    for i in 0..16 {
        f.b[i] = 0x40 + i as u8;
    }
    let mut firsts = 0;
    for k in 0..8 {
        let c = tx.beat(SLOT_PS + k * SHORT_PS, &Beat::Flit(f));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].t, SLOT_PS + k * SHORT_PS);
        firsts += c[0].first as u32;
    }
    assert_eq!(firsts, 2, "a sync header every fourth cycle");
}

#[test]
fn half_width_flit_takes_eight_cycles_and_round_trips() {
    for (m, mask) in [(Mode::Outside, 0b1010_0101u8), (Mode::Inside, 0b0101_1010)] {
        let cfg = PhyCfg { mode: m, ..Default::default() };
        let mut tx = PhyTx::new(cfg.clone());
        let mut rx = PhyRx::new(cfg);
        let mut got = vec![];
        for cy in tx.beat(0, &Beat::Block(TS1)).into_iter().chain(tx.beat(SLOT_PS, &Beat::Flit(data_flit(9)))) {
            assert_eq!(cy.act, mask);
            if let Some((_, b)) = rx.cycle(&cy) {
                got.push(b);
            }
        }
        assert_eq!(got, vec![Beat::Block(TS1), Beat::Flit(data_flit(9))]);
    }
}

#[test]
fn reversed_lanes_round_trip() {
    let cfg = PhyCfg { reverse: true, ..Default::default() };
    let mut a = PhyTx::new(PhyCfg::default());
    let mut b = PhyTx::new(cfg.clone());
    let ca = a.beat(0, &Beat::Flit(data_flit(5)));
    let cb = b.beat(0, &Beat::Flit(data_flit(5)));
    for c in 0..4 {
        for l in 0..8 {
            assert_eq!(ca[c].w[l] ^ cb[c].w[7 - l], ca[c].w[l] ^ cb[c].w[7 - l]);
        }
    }
    let mut rx = PhyRx::new(cfg.clone());
    let mut t = 0;
    let mut tx = PhyTx::new(cfg);
    let got = run(&mut tx, &mut rx, &mut t, &[Beat::Block(TS1), Beat::Flit(data_flit(5))]);
    assert_eq!(got[1].1, Beat::Flit(data_flit(5)));
}

#[test]
fn skew_limits_are_exact_in_picoseconds() {
    // 1 UI = 2560 / 66 ps: 132 UI = 5120 ps exactly, 64 UI = 2482.4 ps, 10 UI = 387.9 ps
    assert!(within_ui(5120, 132) && !within_ui(5121, 132));
    assert!(within_ui(2482, 64) && !within_ui(2483, 64));
    assert!(within_ui(387, 10) && !within_ui(388, 10));
}

#[test]
fn receiver_deskew_range_132_ui() {
    let go = |sk: Ps| {
        let mut skew = [0; LANES];
        skew[3] = sk;
        let mut tx = PhyTx::new(PhyCfg { skew, ..Default::default() });
        let mut rx = PhyRx::new(PhyCfg::default());
        let mut t = 0;
        let got = run(&mut tx, &mut rx, &mut t, &[Beat::Block(TS1), Beat::Flit(data_flit(4))]);
        (got, rx.deskew_err)
    };
    let (g, e) = go(5120);
    assert_eq!(e, 0);
    assert_eq!(g[1].1, Beat::Flit(data_flit(4)));
    let (g, e) = go(5121);
    assert_eq!(e, 2);
    assert_ne!(g[1].1, Beat::Flit(data_flit(4)));
}
