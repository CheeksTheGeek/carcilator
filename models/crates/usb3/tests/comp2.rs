// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Compliance Mode at 10 GT/s (USB 3.2 6.4.4, Tables 6-14 and 6-15, 7.5.5.1): a Gen 2 capable port runs CP0 .. CP16 (CP0 .. CP8 at 5 GT/s, CP9 as 128b/132b blocks, CP10 .. CP16
//! unencoded), the next pattern upon each Ping.LFPS, and CP0 again after CP16; the checker follows the rate; one defect per negative ends with its own rule.

mod compneg;

use compneg::Gen;
use usb3::comp::NPAT2;

#[test]
fn a_healthy_gen2_compliance_run_reports_nothing_and_shows_all_seventeen_patterns() {
    let mut g = Gen::new_g2();
    g.healthy2();
    let seen = g.c.comp_patterns();
    let ids = g.end();
    for v in &g.c.v {
        eprintln!("  {} {}", v.rule.id(), v.msg);
    }
    assert_eq!(ids, Vec::<&str>::new());
    assert_eq!(seen as usize, NPAT2);
}

#[test]
fn a_skp_symbol_in_cp9_is_q1() {
    let mut g = Gen::new_g2();
    g.go_cp9();
    g.cp9(40);
    g.sym2(0xcc, true); // a SKP symbol: SKP ordered sets are not sent in compliance patterns (6.4.4)
    g.cp9(40);
    assert_eq!(g.end(), vec!["U3-Q1"]);
}

#[test]
fn a_wrong_scrambled_symbol_in_cp9_is_q1() {
    let mut g = Gen::new_g2();
    g.go_cp9();
    g.cp9(200);
    g.sym2(0x5a, false); // the idle symbol, not the scrambled 00h
    assert_eq!(g.end(), vec!["U3-Q1"]);
}

#[test]
fn cp9_that_does_not_restart_with_its_sync_ordered_set_is_q1() {
    // the SYNC ordered set opens the pattern and is repeated every 65,536 symbols (Table 6-15): a port that never repeats it (it goes on with scrambled data) is wrong
    let mut g = Gen::new_g2();
    g.go_cp9();
    g.cp9(65_536 - 10);
    // the generator would now send the last symbols of the period; the port sends data instead of the SYNC after them
    g.cp9(10);
    g.sym2(0x12, false);
    assert_eq!(g.end(), vec!["U3-Q1"]);
}

#[test]
fn a_pattern_that_skips_cp10_after_the_ping_is_q2() {
    let mut g = Gen::new_g2();
    g.go_cp9();
    g.cp9(500);
    g.ping();
    g.pat(11, 60); // CP10 is due
    assert_eq!(g.end(), vec!["U3-Q2"]);
}

#[test]
fn cp9_that_goes_on_after_the_ping_is_q2() {
    let mut g = Gen::new_g2();
    g.go_cp9();
    g.cp9(500);
    g.ping();
    g.t += 2000; // past the 1 us the previous pattern may still be on the line
    g.cp9(60);
    assert_eq!(g.end(), vec!["U3-Q2"]);
}

#[test]
fn a_port_that_stops_at_cp8_is_not_judged_against_cp9() {
    // a Gen 1 port: after CP8 and a Ping.LFPS the pattern is CP0 again (comp_max 8), all at 5 GT/s
    let mut g = Gen::new(true);
    g.healthy();
    assert_eq!(g.end(), Vec::<&str>::new());
}

// ---- the bit-level content of CP10 .. CP16 (Table 6-14; defined here: LSb first, `comp::cp_bit`) ----

#[test]
fn the_unencoded_patterns_have_the_bits_of_table_6_14() {
    use usb3::comp::cp_bit;
    let bits = |n: u8, k: u64| -> Vec<u8> { (0..k).map(|i| u8::from(cp_bit(n, i))).collect() };
    // AAh LSb first: 0, 1, 0, 1 ...; CCh: 0, 0, 1, 1 ...
    assert_eq!(bits(10, 8), vec![0, 1, 0, 1, 0, 1, 0, 1]);
    assert_eq!(bits(11, 8), vec![0, 0, 1, 1, 0, 0, 1, 1]);
    // CP13 .. CP16: 64 ones, then 64 zeros, repeated
    for n in 13..=16u8 {
        assert!((0..64).all(|i| cp_bit(n, i)) && (64..128).all(|i| !cp_bit(n, i)) && (128..192).all(|i| cp_bit(n, i)), "CP{n}");
    }
    // CP12: x^15 + x^14 + 1 is maximal length: 32,767 bits per period with 16,384 ones, and it repeats
    let ones = (0..32_767u64).filter(|&i| cp_bit(12, i)).count();
    assert_eq!(ones, 16_384);
    assert!((0..1000u64).all(|i| cp_bit(12, i) == cp_bit(12, i + 32_767)));
    assert!((0..15).all(|i| cp_bit(12, i)), "all-ones seed: the first 15 output bits are ones");
}

#[test]
fn a_bit_of_an_unencoded_pattern_that_is_wrong_is_q1_for_every_pattern() {
    for pat in 10..=16u8 {
        let mut g = Gen::new_g2();
        g.go_cp9();
        g.cp9(500);
        g.ping();
        // the pattern of the sequence that is due: CP10 after CP9, one ping later CP11 ...
        for p in 10..pat {
            g.pat(p, 40);
            g.ping();
        }
        g.pat_flip(pat, 200, 100, 3);
        assert_eq!(g.end(), vec!["U3-Q1"], "CP{pat}");
    }
}
