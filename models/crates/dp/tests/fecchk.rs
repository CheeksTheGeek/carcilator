// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The FEC rule checker on clean streams (every lane count, a full FEC_PM interval, FEC_DECODE_DIS, re-enable) and at the exact boundary of its limits (the 1000 LL code guard,
//! the 5 ms running indicator, the 250 / 500 LL codes and 256 / 128 blocks of an interleaved FEC block), plus the sink's FEC registers. These tests kill the +1 / -1 mutants of
//! the FEC limits (`tools/dp/mutate.sh`).

mod fec_neg;

use dp::Rule;
use dp::c8b10b::Rd;
use dp::chk::Checker;
use dp::fec::*;
use fec_neg::*;
use std::collections::BTreeSet;

fn none() -> BTreeSet<Rule> {
    BTreeSet::new()
}

#[test]
fn clean_streams_report_nothing_for_every_lane_count_over_a_pm_interval() {
    for lanes in [1usize, 2, 4] {
        let per = blocks_per_pm(lanes);
        // one full interval, the FEC_PM, one more block, FEC_DECODE_DIS after the second interval's last block: build it as two intervals with DIS at the end
        let r = stream_run(lanes, 2 * per, true, true, FecFault::None, 1200, trained);
        assert_eq!(r, none(), "{lanes} lanes");
    }
}

#[test]
fn the_link_layer_symbols_come_out_in_order_without_the_fec_codes() {
    // what the E2E receiver hands to the main-link checker: every cycle that carried link layer codes (the unprotected cycles and the LL codes of the blocks), none of the
    // sequence, parity, CD_ADJ or FEC_PM cycles
    for lanes in [1usize, 2, 4] {
        let mut c = Checker::new(lanes);
        c.fec.collect_ll = true;
        trained(&mut c);
        let mut rd = vec![Rd::Minus; lanes];
        let p = pad(lanes, 1100, &mut rd);
        let ll = gen_ll(lanes, blocks_per_pm(lanes) + 2, 9);
        let st = build_stream(lanes, &ll, true, false, &mut rd, FecFault::None);
        push(&mut c, &concat(p, st), 0);
        let out: Vec<Vec<(u8, bool)>> = c.fec.ll_out.drain(..).collect();
        assert_eq!(out.len(), 1100 + ll[0].len(), "{lanes} lanes");
        assert!(out[..1100].iter().all(|cy| cy.iter().all(|&s| s == (0, false))));
        for (i, cy) in out[1100..].iter().enumerate() {
            for l in 0..lanes {
                assert_eq!(cy[l], ll[l][i], "{lanes} lanes, lane {l}, LL code {i}");
            }
        }
        assert_eq!(c.fec.blocks as usize, blocks_per_pm(lanes) + 2);
        assert_eq!(c.fec.counters, [Counters::default(); 4], "clean");
        assert_eq!(finish(c), none());
    }
}

#[test]
fn a_bit_error_in_an_ll_code_is_counted_as_corrected_by_the_decoder_of_its_lane() {
    for lanes in [2usize, 4] {
        let mut c = Checker::new(lanes);
        trained(&mut c);
        let mut rd = vec![Rd::Minus; lanes];
        let p = pad(lanes, 1100, &mut rd);
        let ll = gen_ll(lanes, 3, 5);
        let mut st = build_stream(lanes, &ll, true, false, &mut rd, FecFault::None);
        // block 1, LL code 10 of lane 0: one bit of the code group changes on the wire
        let at = sequence_len(lanes) + ll_per_block(lanes) + par_per_block(lanes) + 10;
        st[0][at] ^= 1 << 4;
        push(&mut c, &concat(p, st), 0);
        let k = c.fec.counters;
        assert_eq!(k[0].corrected_bit, 1, "{lanes} lanes");
        assert_eq!(k[0].corrected_block, 1);
        assert_eq!((k[0].uncorrected_block, k[0].parity_block, k[0].parity_bit), (0, 0, 0));
        assert_eq!(k[1], Counters::default(), "the other lane of the pair");
        assert_eq!(finish(c), [Rule::FecParity].into_iter().collect(), "the parity the receiver derives from the changed code differs from the one sent");
    }
}

#[test]
fn an_enable_disable_enable_cycle_with_the_guard_between_is_clean() {
    let lanes = 2;
    let mut c = Checker::new(lanes);
    trained(&mut c);
    let mut rd = vec![Rd::Minus; lanes];
    let per = blocks_per_pm(lanes);
    let s1 = build_stream(lanes, &gen_ll(lanes, per, 1), true, true, &mut rd, FecFault::None);
    let p2 = pad(lanes, 1000, &mut rd);
    let s2 = build_stream(lanes, &gen_ll(lanes, 3, 2), true, false, &mut rd, FecFault::None);
    let all = concat(concat(pad(lanes, 1000, &mut vec![Rd::Minus; lanes]), s1), concat(p2, s2));
    push(&mut c, &all, 0);
    assert_eq!(c.fec.enables, 2);
    assert_eq!(c.fec.disables, 1);
    assert_eq!(finish(c), none());
}

#[test]
fn a_k281_in_an_ll_position_is_reported_as_fec_pm_misuse_only() {
    let lanes = 2;
    let mut ll = gen_ll(lanes, 2, 3);
    ll[0][17] = (K28_1, true);
    let mut c = Checker::new(lanes);
    trained(&mut c);
    let mut rd = vec![Rd::Minus; lanes];
    let p = pad(lanes, 1200, &mut rd);
    let s = build_stream(lanes, &ll, true, false, &mut rd, FecFault::None);
    push(&mut c, &concat(p, s), 0);
    assert_eq!(finish(c), [Rule::FecPm].into_iter().collect());
}

#[test]
fn a_cp_symbol_outside_fec_mode_is_not_a_sequence() {
    // K28.1 followed by an ordinary symbol on all lanes while FEC is off is the non-FEC CP symbol (DP2 Table 3-9)
    let lanes = 2;
    let mut c = Checker::new(lanes);
    trained(&mut c);
    let mut rd = vec![Rd::Minus; lanes];
    let mut s = pad(lanes, 3, &mut rd);
    for l in 0..lanes {
        let (g, nr) = dp::c8b10b::encode(K28_1, true, rd[l]).unwrap();
        s[l].push(g);
        rd[l] = nr;
    }
    s = concat(s, pad(lanes, 5, &mut rd));
    push(&mut c, &s, 0);
    assert_eq!(finish(c), none());
}

#[test]
fn the_enable_guard_is_exactly_1000_ll_codes() {
    assert_eq!(stream_run(2, 2, true, false, FecFault::None, 1000, trained), none());
    assert_eq!(stream_run(2, 2, true, false, FecFault::None, 999, trained), [Rule::FecEnableGuard].into_iter().collect());
}

#[test]
fn the_guard_after_a_disable_sequence_is_1000_ll_codes() {
    let lanes = 2;
    let per = blocks_per_pm(lanes);
    for (gap, want) in [(1000usize, none()), (999, [Rule::FecEnableGuard].into_iter().collect())] {
        let mut c = Checker::new(lanes);
        trained(&mut c);
        let mut rd = vec![Rd::Minus; lanes];
        let a = concat(pad(lanes, 1200, &mut rd), build_stream(lanes, &gen_ll(lanes, per, 1), true, true, &mut rd, FecFault::None));
        let b = concat(pad(lanes, gap, &mut rd), build_stream(lanes, &gen_ll(lanes, 2, 2), true, false, &mut rd, FecFault::None));
        push(&mut c, &concat(a, b), 0);
        assert_eq!(finish(c), want, "gap {gap}");
    }
}

#[test]
fn the_running_indicator_limit_is_5_ms() {
    for (dt, want) in [(5 * MS, none()), (5 * MS + 1, [Rule::FecRunning].into_iter().collect())] {
        let lanes = 2;
        let mut c = Checker::new(lanes);
        trained(&mut c);
        let mut rd = vec![Rd::Minus; lanes];
        let s = concat(pad(lanes, 1200, &mut rd), build_stream(lanes, &gen_ll(lanes, 1, 1), true, false, &mut rd, FecFault::None));
        let t_end = push(&mut c, &s, 0);
        let t_en = 1200 * 1_000_000 + (sequence_len(lanes) as u64 - 1) * 1_000_000;
        assert!(t_end > t_en);
        c.fec.aux_read(0x280, &[0], t_en + dt);
        c.end(0);
        assert_eq!(c.rules(), want, "read {dt} ps after FEC_DECODE_EN");
    }
}

#[test]
fn a_set_running_indicator_is_never_a_violation() {
    let mut c = Checker::new(2);
    trained(&mut c);
    let mut rd = vec![Rd::Minus; 2];
    let s = concat(pad(2, 1200, &mut rd), build_stream(2, &gen_ll(2, 1, 1), true, false, &mut rd, FecFault::None));
    push(&mut c, &s, 0);
    c.fec.aux_read(0x280, &[4], 100 * MS);
    assert_eq!(finish(c), none());
}

#[test]
fn the_aux_level_fec_rules_are_clean_on_a_conforming_link() {
    assert_eq!(clean_link(), none());
}

#[test]
fn a_fec_block_with_the_wrong_length_is_a_parity_error() {
    // a lane that sends 249 LL codes before the parity (the block structure is strictly periodic): the checker sees data codes in the parity positions
    let lanes = 2;
    let mut rd = vec![Rd::Minus; lanes];
    let mut s = build_stream(lanes, &gen_ll(lanes, 2, 4), true, false, &mut rd, FecFault::None);
    // drop the code at position 100 of the first block on both lanes
    let at = sequence_len(lanes) + 100;
    for l in &mut s {
        l.remove(at);
    }
    let mut c = Checker::new(lanes);
    trained(&mut c);
    let p = pad(lanes, 1200, &mut vec![Rd::Minus; lanes]);
    push(&mut c, &concat(p, s), 0);
    let r = finish(c);
    assert!(r.contains(&Rule::FecParity), "{r:?}");
}

#[test]
fn the_sink_reports_its_fec_registers() {
    use dp::aux::Req;
    use dp::sink::{Sink, SinkCfg};
    let mut s = Sink::new(SinkCfg::default());
    let rd = |s: &mut Sink, a: u32, n: usize| s.aux(&Req::native_read(a, n), false).unwrap().data;
    assert_eq!(rd(&mut s, 0x90, 2), [0xff, 0x00]);
    // counters: select the corrected bit counter on lane 1
    s.fec_cnt[1].corrected_bit = 0x1234;
    s.aux(&Req::native_write(0x120, &[1 | (3 << 1) | (1 << 4)]), false).unwrap();
    assert_eq!(rd(&mut s, 0x281, 2), [0x34, 0x92], "0x1234 with FEC_ERROR_COUNT_VALID");
    s.aux(&Req::native_write(0x120, &[1 | (3 << 1) | (3 << 4)]), false).unwrap();
    assert_eq!(rd(&mut s, 0x281, 2), [0, 0x80]);
    s.aux(&Req::native_write(0x120, &[0]), false).unwrap();
    assert_eq!(rd(&mut s, 0x281, 2), [0, 0], "not valid without FEC_READY");
    // aggregated lanes
    s.fec_cnt[0].corrected_bit = 5;
    s.aux(&Req::native_write(0x120, &[1 | (3 << 1) | (1 << 6)]), false).unwrap();
    assert_eq!(rd(&mut s, 0x281, 2), [(0x1234 + 5) as u8, 0x80 | ((0x1234 + 5) >> 8) as u8]);
    // FEC_STATUS: detection bits are clearable, the running indicator follows the time
    s.fec_enable(10_000_000_000);
    s.now = 10_500_000_000;
    assert_eq!(rd(&mut s, 0x280, 1)[0], 1);
    s.now = 11_000_000_000;
    assert_eq!(rd(&mut s, 0x280, 1)[0], 5);
    s.aux(&Req::native_write(0x280, &[1]), false).unwrap();
    assert_eq!(rd(&mut s, 0x280, 1)[0], 4);
    s.fec_disable();
    assert_eq!(rd(&mut s, 0x280, 1)[0], 2);
}
