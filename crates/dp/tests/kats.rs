// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests against numbers printed in the specification (`docs/ref/dp`).

use dp::c8b10b::{Rd, encode};
use dp::sym::*;

fn kat_lines(name: &str) -> Vec<String> {
    let p = format!("{}/../../docs/ref/dp/{}", env!("CARGO_MANIFEST_DIR"), name);
    std::fs::read_to_string(p).unwrap().lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(|s| s.to_string()).collect()
}

#[test]
fn scrambler8_reset_state() {
    // DP2 3.1.6: after the reset the first byte is scrambled with FFh and the LFSR then holds E817h
    let mut s = Scr8::default();
    assert_eq!(s.next_mask(), 0xff);
    assert_eq!(s.lfsr, 0xe817);
}

#[test]
fn scrambler128_known_answers() {
    for l in kat_lines("kat_scr128.txt") {
        let mut it = l.split_whitespace();
        let lane: u8 = it.next().unwrap().trim_start_matches("lane").parse().unwrap();
        let mut s = Scr128::new(lane);
        for (i, w) in it.enumerate() {
            let want = u32::from_str_radix(w, 16).unwrap();
            let got = s.apply(0);
            assert_eq!(got, want, "lane {lane} symbol {i}: got {got:08X}");
        }
    }
}

/// TPS4 (DP2 3.5.1.2.1): K28.0-, K28.5-, K28.5+, K28.0-, then 248 x 00h scrambled and 8b/10b coded; the listing is rightmost bit first.
#[test]
fn tps4_matches_the_listing() {
    let words = kat_lines("kat_tps4.txt");
    assert_eq!(words.len(), 252);
    let mut scr = Scr8::default();
    let mut rd = Rd::Minus;
    let mut got = Vec::new();
    let mut seq: Vec<Sym> = vec![Sym::k(SR), Sym::k(BS), Sym::k(BS), Sym::k(SR)];
    seq.extend(std::iter::repeat_n(Sym::d(0), 248));
    for (i, s) in seq.iter().enumerate() {
        let o = scr.step(*s, true);
        let (g, nrd) = encode(o.d, o.k, rd).unwrap();
        rd = nrd;
        got.push(g);
        if i == 3 {
            // the last symbol of the SR sequence resets the scrambler
            scr.reset();
        }
    }
    for (i, (g, w)) in got.iter().zip(words.iter()).enumerate() {
        // the listing has the first transmitted bit (a, the most significant bit of the group) rightmost
        let listed: String = w.chars().rev().collect();
        let mine = format!("{:010b}", g);
        assert_eq!(mine, listed, "word {i}");
    }
}
