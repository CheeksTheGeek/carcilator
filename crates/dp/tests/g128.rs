// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 128b/132b: the training pattern against the specification's bit sequence lists, clean 128b/132b link trainings.

use dp::c128::*;
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::sink::{Channel, SinkCfg};

fn kat() -> Vec<(usize, Vec<u32>)> {
    let p = format!("{}/../../docs/ref/dp/kat_scr128.txt", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(p)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let mut it = l.split_whitespace();
            let lane = it.next().unwrap().trim_start_matches("lane").parse().unwrap();
            (lane, it.map(|w| u32::from_str_radix(w, 16).unwrap()).collect())
        })
        .collect()
}

#[test]
#[allow(clippy::needless_range_loop)]
fn tps2_start_matches_the_bit_sequence_lists() {
    let mut e = Enc128::new(4);
    e.set_mode(Mode128::Tps2);
    let cyc: Vec<[W; 4]> = (0..8).map(|_| e.next()).collect();
    for l in 0..4 {
        assert_eq!(cyc[0][l].v, LT_RESET, "lane {l}");
        assert_eq!(cyc[0][l].cdi, Some(0xc));
        assert_eq!(cyc[4][l].cdi, Some(0x3));
    }
    for (lane, want) in kat() {
        let got: Vec<u32> = (1..8).map(|i| cyc[i][lane].v).collect();
        assert_eq!(got, want, "lane {lane}");
    }
}

#[test]
fn sync_symbols_follow_the_pattern_sequence() {
    let mut e = Enc128::new(4);
    e.set_mode(Mode128::Tps2);
    let mut syncs = vec![];
    for i in 0..384 * 34 {
        let c = e.next();
        if i % 384 == 0 {
            syncs.push(c[0].v);
        }
    }
    assert_eq!(syncs[0], LT_RESET);
    assert_eq!(syncs[1], SYNC_LT);
    assert_eq!(syncs[16], LT_RESET);
    assert_eq!(syncs[17], SYNC_LT);
    // the end of the training pattern: POST_LT_SCRAMBLER_RESET at the next sync position
    e.set_mode(Mode128::Idle);
    let mut seen = false;
    for _ in 0..384 * 2 {
        let c = e.next();
        if c[0].v == POST_LT_RESET {
            seen = true;
            break;
        }
    }
    assert!(seen);
}

fn run(scfg: SinkCfg, lanes: usize) -> (Link, dp::lt::LtResult) {
    let mut l = Link::new128(scfg, lanes);
    l.plug(100_000_000_000);
    let r = l.train(SrcCfg { max_lanes: lanes, ..Default::default() });
    l.run_to(l.now + 400_000_000);
    l.finish();
    (l, r)
}

fn show(l: &Link) -> String {
    l.chk.viol.iter().map(|v| format!("{} {:?} t={} {}", v.rule.id(), v.rule, v.t, v.msg)).collect::<Vec<_>>().join("\n")
}

#[test]
fn clean_128b_132b_training_1_2_4_lanes() {
    for lanes in [1, 2, 4] {
        let (l, r) = run(SinkCfg { max_lanes: lanes as u8, ..Default::default() }, lanes);
        assert!(r.ok, "{lanes} lanes: {:?}", r.log);
        assert_eq!((r.bw, r.lanes), (0x02, lanes));
        assert!(l.chk.viol.is_empty(), "{lanes} lanes:\n{}", show(&l));
        assert!(l.chk.rx128.syncs > 0 && l.chk.rx128.data_syms > 100);
    }
}

#[test]
fn fallback_to_a_lower_uhbr_rate() {
    let ch = Channel { cr_max_rate: 0x01, ..Default::default() };
    let (l, r) = run(SinkCfg { ch, ..Default::default() }, 4);
    assert!(r.ok, "{:?}", r.log);
    assert_eq!(r.bw, 0x01, "{:?}", r.tried);
    assert!(l.chk.viol.is_empty(), "\n{}", show(&l));
}
