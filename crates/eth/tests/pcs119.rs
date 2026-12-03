// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Clause 119 (200GBASE-R / 400GBASE-R) and Clause 172 (800GBASE-R, per flow): the known answers of Annex 119A and Annex 172A (tx_scrambled with the alignment marker group and the
//! RS(544,514) codewords A and B) reproduced from the idle block stream, the scrambler seed and the PRBS9 seed of the annexes; the interleaving and lane distribution; a golden
//! transmitter judged clean over several marker periods and a negative for every `Pcs119Rule`.
#![allow(clippy::needless_range_loop, clippy::type_complexity)]
use eth::pcs119::*;
use eth::rs::Rs;
use eth::rules::Pcs119Rule;
use std::collections::HashMap;

fn kat() -> HashMap<String, String> {
    let t = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/kat/spec_kat.txt")).expect("spec_kat.txt");
    t.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| { let (k, v) = l.split_once(' ').unwrap(); (k.to_string(), v.to_string()) }).collect()
}

fn hex_bits(s: &str) -> Vec<u8> {
    s.chars().flat_map(|c| { let v = c.to_digit(16).unwrap(); (0..4).map(move |i| (v >> (3 - i) & 1) as u8) }).collect()
}

/// rows of tx_scrambled_am: 257 bits each, right aligned in 65 hex digits
fn rows(k: &HashMap<String, String>, name: &str) -> Vec<u8> {
    k[name].split('|').filter(|s| !s.is_empty()).flat_map(|r| hex_bits(r)[3..260].to_vec()).collect()
}

/// numeric 10-bit symbols of a codeword table (c<543> first)
fn symbols(k: &HashMap<String, String>, name: &str) -> Vec<u16> {
    let bits: Vec<u8> = k[name].split('|').filter(|s| !s.is_empty()).flat_map(hex_bits).collect();
    assert_eq!(bits.len(), 5440);
    bits.chunks(10).map(|c| c.iter().fold(0u16, |v, &b| v << 1 | u16::from(b))).collect()
}

const XCODED: &str = "00700000000000000780000000000000078000000000000007800000000000000";

/// The scrambler seed S<0:57> of the annexes: the 58 low bits of the hex string (right aligned), S<0> the leftmost.
fn seed(hex: &str) -> u64 {
    let b = hex_bits(hex)[2..60].to_vec();
    (0..58).fold(0u64, |v, i| v | u64::from(b[i]) << i)
}

fn idle_block() -> Vec<u8> {
    hex_bits(XCODED)[3..260].to_vec()
}

#[test]
fn annex_119a_and_172a_known_answers() {
    let k = kat();
    let rs = Rs::new(544, 514);
    for (cfg, scr_tab, a_tab, b_tab, seed_hex, name) in [
        (G200, "t119a1", "t119a3", "t119a4", "24E6959D0FA5DBD", "200G"),
        (G400, "t119a2", "t119a5", "t119a6", "24E6959D0FA5DBD", "400G"),
        (G800_F0, "t172a1", "t172a3", "t172a4", "24E6959D0FA5DBD", "800G flow 0"),
        (G800_F1, "t172a2", "t172a5", "t172a6", "1FB58857D81624F", "800G flow 1"),
    ] {
        let mut tx = Pcs119Tx::new(cfg, seed(seed_hex));
        let mut st = seed(seed_hex);
        let x0 = idle_block();
        let scr: Vec<Vec<u8>> = (0..40).map(|_| scramble(&mut st, &x0)).collect();
        let mut prbs = 0x100u16;
        let pad = prbs9_run(&mut prbs, cfg.pad);
        let am = am_mapped(&cfg, &pad, [0, 0, 0]);
        let block = block_10280(&cfg, Some(&am), &scr);
        assert_eq!(block, rows(&k, scr_tab)[..10280].to_vec(), "{name}: tx_scrambled_am");
        let (ca, cb) = encode_pair(&rs, &block);
        assert_eq!(ca, symbols(&k, a_tab), "{name}: codeword A");
        assert_eq!(cb, symbols(&k, b_tab), "{name}: codeword B");
        // the golden transmitter produces the same pair: its first pair is the interleaved A and B
        let out = tx.pair(|| x0.clone());
        assert_eq!(out, interleave(&cfg, &ca, &cb), "{name}: transmitter");
        // lane distribution: lane l carries symbols l, l + lanes, ...
        let lane0 = lane_symbols(&cfg, &out, 0);
        assert_eq!(lane0.len(), 1088 / cfg.lanes);
        assert_eq!(lane0[1], out[cfg.lanes]);
    }
}

#[test]
fn marker_example_of_119_2_4_4() {
    // 400GBASE-R: am_0 is sent as 01011001 01010010 01100100 01101101; 200GBASE-R: ... 10100000
    let s = |v: Vec<u8>| v.iter().take(32).map(|b| if *b == 1 { '1' } else { '0' }).collect::<String>();
    assert_eq!(s(am_bits(&G400, 0)), "01011001010100100110010001101101");
    assert_eq!(s(am_bits(&G200, 0)), "01011001010100100110010010100000");
}

fn stream(tx: &mut Pcs119Tx, pairs: usize, check: &mut Pcs119Checker, mutate: impl Fn(u64, &mut Vec<u16>)) {
    let mut n = 0u64;
    for p in 0..pairs {
        let mut blk = || {
            n += 1;
            (0..257).map(|i| ((n * 0x9E37_79B9 + i as u64 * 31) >> 7 & 1) as u8).collect::<Vec<u8>>()
        };
        let mut out = tx.pair(&mut blk);
        mutate(p as u64, &mut out);
        let lanes = tx.cfg.lanes;
        for (k, g) in out.chunks(lanes).enumerate() {
            check.symbols(p as u64 * 1000 + k as u64, g, k == 0);
        }
    }
}

fn run(cfg: Cfg, pairs: usize, setup: impl FnOnce(&mut Pcs119Tx), mutate: impl Fn(u64, &mut Vec<u16>)) -> Pcs119Checker {
    let mut tx = Pcs119Tx::new(cfg, 0x155_5555_5555_5555);
    setup(&mut tx);
    let mut c = Pcs119Checker::new(cfg);
    stream(&mut tx, pairs, &mut c, mutate);
    c
}

#[test]
fn clean_streams_over_three_marker_periods() {
    for cfg in [G200, G400, G800_F0, G800_F1] {
        let pairs = 3 * cfg.period_pairs() as usize + 5;
        let c = run(cfg, pairs, |_| {}, |_, _| {});
        assert!(c.log.is_empty(), "{cfg:?}: {:?}", c.log.v);
        assert_eq!(c.am_groups, 4);
        assert_eq!(c.pairs, pairs as u64);
    }
}

#[test]
fn every_rule_has_a_negative() {
    let cfg = G200;
    let pairs = 3 * cfg.period_pairs() as usize + 5;
    for &rule in Pcs119Rule::ALL {
        match rule {
            Pcs119Rule::AmGroup => {
                // a marker bit changed in the second group (a bit of the marker of lane 2)
                let c = run(cfg, pairs, |t| t.tweak = Some(Box::new(move |p, b| if p == cfg.period_pairs() { b[190] ^= 1 })), |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
            }
            Pcs119Rule::AmPeriod => {
                for p in [cfg.period_pairs() - 1, cfg.period_pairs() + 1] {
                    let c = run(cfg, 2 * p as usize + 5, |t| t.period = p, |_, _| {});
                    assert_eq!(c.log.ids(), vec![rule.id()], "period {p}: {:?}", c.log.v);
                }
            }
            Pcs119Rule::AmPad => {
                // a pad that is not PRBS9; a status bit set
                let c = run(cfg, pairs, |t| t.tweak = Some(Box::new(|p, b| if p == 0 { b[960 + 20] ^= 1 })), |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                // tx_am_sf<1> (RS-FEC client) and tx_am_sf<0> set: am_mapped<1027:1025> = tx_am_sf<2:0>, the stored order is sf<0>, sf<1>, sf<2>
                let c = run(cfg, pairs, |t| t.sf = [0, 1, 0], |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                let c = run(cfg, pairs, |t| t.sf = [1, 0, 0], |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                // tx_am_sf<2> is the degrade indication and may be set
                let c = run(cfg, pairs, |t| t.sf = [0, 0, 1], |_, _| {});
                assert!(c.log.is_empty(), "{:?}", c.log.v);
            }
            // the two rules of the flow structure of the 800GBASE-R PCS have their negatives in tests/pcs800.rs
            Pcs119Rule::AmAlign | Pcs119Rule::Collection => {}
            Pcs119Rule::Parity => {
                let c = run(cfg, pairs, |_| {}, |p, o| if p == 7 { o[500] ^= 0x155 });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
            }
            Pcs119Rule::Distribution => {
                // no swap of the A / B order between groups of symbols; the lanes rotated by one
                let per = 4;
                let c = run(cfg, 20, |_| {}, |_, o| {
                    for g in 0..544 / per {
                        if g % 2 == 1 {
                            for j in 0..per {
                                o.swap(2 * (g * per + j), 2 * (g * per + j) + 1);
                            }
                        }
                    }
                });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                let c = run(cfg, 20, |_| {}, |_, o| {
                    let l = cfg.lanes;
                    let old = o.clone();
                    for (i, s) in old.iter().enumerate() {
                        o[i - i % l + (i % l + 1) % l] = *s;
                    }
                });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
            }
        }
    }
}
