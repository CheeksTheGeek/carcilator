// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenario tests of the functional behaviour: burst orders, CAS latencies, DM, truncation, auto precharge, SRR, PASR, deep power-down,
//! clock stop, temperature, optional features and the eval contract.

mod common;
use common::*;
use lpddr1::{Bits, CheckMode, Density, Grade, Options, Rule, Uninit, Width, burst};

fn nop_until_done(h: &mut Harness) {
    h.nops(40);
    h.settle();
}

fn word(i: u32) -> u32 {
    0x1000_0000 | ((i * 0x0101_0101) & 0x0fff_ffff)
}

/// Preload row `row` of bank `ba` (columns 0..64) with `word(col)` through the backdoor.
fn preload(h: &mut Harness, ba: u32, row: u32) {
    let w = h.dev.config().width.dq_bits();
    let m = if w >= 32 { u32::MAX } else { (1u32 << w) - 1 };
    for c in 0..64 {
        h.dev.memory_mut().backdoor_write(ba, row, c, Bits::known(word(c) & m));
    }
}

fn vals(b: &[Bits]) -> Vec<u32> {
    b.iter().map(|x| x.val).collect()
}

#[test]
fn every_burst_length_type_and_start_reads_in_table4_order() {
    for bl in [2u32, 4, 8, 16] {
        for inter in [false, true] {
            for start in 0..16u32 {
                if start >= 16 {
                    continue;
                }
                let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl, interleave: inter, ..MrSetup::default() });
                preload(&mut h, 0, 3);
                let a = h.tick(Cmd::Act { ba: 0, row: 3 });
                h.at_cycle(a + 3, Cmd::Rd { ba: 0, col: 16 + start, ap: false });
                nop_until_done(&mut h);
                h.assert_clean();
                let got = vals(&h.take_reads());
                let ord = burst::order(bl, start & (bl - 1), inter);
                let want: Vec<u32> = ord.iter().map(|o| word(((16 + start) & !(bl - 1)) | o)).collect();
                assert_eq!(got, want, "BL{bl} interleave {inter} start {start}");
            }
        }
    }
}

#[test]
fn every_burst_length_type_and_start_writes_in_table4_order() {
    for bl in [2u32, 4, 8, 16] {
        for inter in [false, true] {
            for start in [0u32, 1, 2, 3, 5, 7, 9, 15] {
                let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl, interleave: inter, ..MrSetup::default() });
                for c in 0..64 {
                    h.dev.memory_mut().backdoor_write(0, 3, c, Bits::known(0));
                }
                let a = h.tick(Cmd::Act { ba: 0, row: 3 });
                let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 16 + start, ap: false });
                let data: Vec<u32> = (0..bl).map(|k| 0xa0 + k).collect();
                let o = h.wr_opts();
                h.wr_data(w, &data, None, o);
                nop_until_done(&mut h);
                h.dev.flush();
                h.assert_clean();
                let ord = burst::order(bl, start & (bl - 1), inter);
                for (k, off) in ord.iter().enumerate() {
                    let c = ((16 + start) & !(bl - 1)) | off;
                    assert_eq!(h.dev.memory().read(0, 3, c), Bits::known(0xa0 + k as u32), "BL{bl} inter {inter} start {start} beat {k}");
                }
            }
        }
    }
}

#[test]
fn cas_latency_positions_the_first_data_beat() {
    for (g, nom) in grades() {
        for cl in [2u32, 3, 4] {
            let c = cfg(Width::X32, Density::Mb512, g.name(), nom, fast());
            if !c.cl_legal(cl) {
                continue;
            }
            let tck = (nom as i64).max(c.cl_row(cl).unwrap().tck_min_ps) as u32;
            let c = cfg(Width::X32, Density::Mb512, g.name(), tck, fast());
            let mut h = Harness::ready_with(c, &MrSetup { bl: 4, cl, ..MrSetup::default() });
            preload(&mut h, 0, 1);
            let a = h.tick(Cmd::Act { ba: 0, row: 1 });
            let trcd = h.nck(h.dev.timings().trcd);
            let r = h.at_cycle(a + trcd, Cmd::Rd { ba: 0, col: 8, ap: false });
            h.log_out = true;
            nop_until_done(&mut h);
            h.assert_clean();
            assert_eq!(vals(&h.reads.iter().map(|r| r.1).collect::<Vec<_>>()), (8..12).map(word).collect::<Vec<_>>(), "{} CL{cl}", g.name());
            // first data beat at the clock edge CL - 1 after the READ edge; the preamble starts one clock before (CL 2: half a clock)
            let first = h.reads[0].0;
            assert_eq!(first, h.edge_time(r + cl as u64 - 1), "{} CL{cl}", g.name());
            let drive_start = h.out_log.iter().find(|(_, o)| o.dqs_oe != 0).unwrap().0;
            let pre = first - drive_start;
            let want_pre = if cl == 2 { tck as u64 / 2 } else { tck as u64 };
            assert_eq!(pre, want_pre, "{} CL{cl} preamble", g.name());
            // the preamble is within tRPRE of Table 14
            let (mn, mx) = h.dev.timings().trpre[(cl - 2) as usize].unwrap();
            assert!(pre as i64 * 1000 >= mn * tck as i64 && pre as i64 * 1000 <= mx * tck as i64);
            // after the last beat DQS and DQ are released half a clock later
            let rel = h.out_log.iter().filter(|(t, o)| *t > first && o.dqs_oe == 0).map(|x| x.0).next().unwrap();
            assert_eq!(rel, first + 2 * tck as u64);
        }
    }
}

#[test]
fn x16_reads_and_writes_use_two_byte_lanes() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X16, &MrSetup::default());
    let a = h.tick(Cmd::Act { ba: 2, row: 9 });
    let w = h.at_cycle(a + 3, Cmd::Wr { ba: 2, col: 4, ap: false });
    let o = h.wr_opts();
    h.wr_data(w, &[0x1234, 0x5678, 0x9abc, 0xdef0], None, o);
    let r = h.at_cycle(w + 8, Cmd::Rd { ba: 2, col: 4, ap: false });
    let _ = r;
    nop_until_done(&mut h);
    h.assert_clean();
    assert_eq!(vals(&h.take_reads()), vec![0x1234, 0x5678, 0x9abc, 0xdef0]);
    assert_eq!(h.last_out.dq_oe, 0);
}

#[test]
fn dm_masks_whole_byte_lanes_per_beat() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    for c in 0..8 {
        h.dev.memory_mut().backdoor_write(0, 1, c, Bits::known(0x1111_1111));
    }
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
    let o = h.wr_opts();
    // beat 0: lane 0 masked; beat 1: lanes 1 and 2 masked; beat 2: all masked; beat 3: none
    h.wr_data(w, &[0xaaaa_aaaa, 0xbbbb_bbbb, 0xcccc_cccc, 0xdddd_dddd], Some(&[0b0001, 0b0110, 0b1111, 0]), o);
    nop_until_done(&mut h);
    h.dev.flush();
    h.assert_clean();
    let m = h.dev.memory();
    assert_eq!(m.read(0, 1, 0), Bits::known(0xaaaa_aa11));
    assert_eq!(m.read(0, 1, 1), Bits::known(0xbb11_11bb));
    assert_eq!(m.read(0, 1, 2), Bits::known(0x1111_1111));
    assert_eq!(m.read(0, 1, 3), Bits::known(0xdddd_dddd));
}

#[test]
fn burst_terminate_truncates_a_read_to_x_pairs() {
    for x in 1..=4u32 {
        let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl: 8, ..MrSetup::default() });
        preload(&mut h, 0, 1);
        let a = h.tick(Cmd::Act { ba: 0, row: 1 });
        let r = h.at_cycle(a + 3, Cmd::Rd { ba: 0, col: 0, ap: false });
        h.at_cycle(r + x as u64, Cmd::Bst);
        nop_until_done(&mut h);
        h.assert_clean();
        let got = vals(&h.take_reads());
        assert_eq!(got.len() as u32, 2 * x, "BST after {x} cycles");
        assert_eq!(got, (0..2 * x).map(word).collect::<Vec<_>>());
    }
}

#[test]
fn read_to_read_and_read_to_precharge_truncate_the_earlier_burst() {
    // READ n, READ n+2 (BL8): 2 pairs of the first, then the whole second
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl: 8, ..MrSetup::default() });
    preload(&mut h, 0, 1);
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    let r = h.at_cycle(a + 3, Cmd::Rd { ba: 0, col: 0, ap: false });
    h.at_cycle(r + 2, Cmd::Rd { ba: 0, col: 16, ap: false });
    nop_until_done(&mut h);
    h.assert_clean();
    let mut want: Vec<u32> = (0..4).map(word).collect();
    want.extend((16..24).map(word));
    assert_eq!(vals(&h.take_reads()), want);
    // READ n, PRECHARGE n+2: the burst is cut to 2 pairs
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl: 8, ..MrSetup::default() });
    preload(&mut h, 0, 1);
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    let r = h.at_cycle(a + 8, Cmd::Rd { ba: 0, col: 0, ap: false });
    h.at_cycle(r + 2, Cmd::Pre { ba: 0 });
    nop_until_done(&mut h);
    h.assert_clean();
    assert_eq!(vals(&h.take_reads()), (0..4).map(word).collect::<Vec<_>>());
}

#[test]
fn write_to_write_truncates_the_first_burst() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl: 8, ..MrSetup::default() });
    for c in 0..32 {
        h.dev.memory_mut().backdoor_write(0, 1, c, Bits::known(0));
    }
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    let w1 = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
    let o = h.wr_opts();
    h.wr_data(w1, &[1, 2, 3, 4, 5, 6, 7, 8], None, o);
    // the second WRITE two cycles later: only the first two pairs of the first burst are written
    let w2 = h.at_cycle(w1 + 2, Cmd::Wr { ba: 0, col: 16, ap: false });
    let o = h.wr_opts();
    h.wr_data(w2, &[11, 12, 13, 14, 15, 16, 17, 18], None, o);
    nop_until_done(&mut h);
    h.dev.flush();
    h.assert_clean();
    let m = h.dev.memory();
    assert_eq!((0..8).map(|c| m.read(0, 1, c).val).collect::<Vec<_>>(), vec![1, 2, 3, 4, 0, 0, 0, 0]);
    assert_eq!((16..24).map(|c| m.read(0, 1, c).val).collect::<Vec<_>>(), (11..19).collect::<Vec<_>>());
}

#[test]
fn write_truncated_by_precharge_with_masked_tail() {
    // BL8 write, PRECHARGE tWR after the 2nd pair: pairs 2..3 must be masked (Figure 35), and nothing is reported
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl: 8, ..MrSetup::default() });
    for c in 0..8 {
        h.dev.memory_mut().backdoor_write(0, 1, c, Bits::known(0x77));
    }
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
    let o = h.wr_opts();
    h.wr_data(w, &[1, 2, 3, 4, 5, 6, 7, 8], Some(&[0, 0, 0, 0, 15, 15, 15, 15]), o);
    // last wanted pair = pair 1 (beats 2, 3): the edge after it is w + 3; tWR = 3 clocks
    h.at_cycle(w + 3 + 3, Cmd::Pre { ba: 0 });
    nop_until_done(&mut h);
    h.dev.flush();
    h.assert_clean();
    let m = h.dev.memory();
    assert_eq!((0..8).map(|c| m.read(0, 1, c).val).collect::<Vec<_>>(), vec![1, 2, 3, 4, 0x77, 0x77, 0x77, 0x77]);
    // the same PRECHARGE with the tail NOT masked: the unmasked pairs violate tWR (their data are stored X)
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl: 8, ..MrSetup::default() });
    for c in 0..8 {
        h.dev.memory_mut().backdoor_write(0, 1, c, Bits::known(0x77));
    }
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
    let o = h.wr_opts();
    h.wr_data(w, &[1, 2, 3, 4, 5, 6, 7, 8], None, o);
    h.at_cycle(w + 3 + 3, Cmd::Pre { ba: 0 });
    nop_until_done(&mut h);
    h.dev.flush();
    assert_eq!(h.rules(), std::collections::BTreeSet::from([Rule::tWR]), "{}", h.fmt_viol());
    assert!(h.dev.memory().read(0, 1, 7).unk != 0);
    assert_eq!(h.dev.memory().read(0, 1, 0), Bits::known(1));
}

#[test]
fn write_interrupted_by_read_masks_after_twtr() {
    // Figure 33: BL4 write interrupted by a READ tWTR after the first pair: only one pair is written
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    for c in 0..8 {
        h.dev.memory_mut().backdoor_write(0, 1, c, Bits::known(0x66));
    }
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
    let o = h.wr_opts();
    h.wr_data(w, &[1, 2, 3, 4], Some(&[0, 0, 15, 15]), o);
    // pair 0's edge-after is w + 2; READ tWTR (2) later = w + 4
    h.at_cycle(w + 4, Cmd::Rd { ba: 0, col: 0, ap: false });
    nop_until_done(&mut h);
    h.dev.flush();
    h.assert_clean();
    assert_eq!((0..4).map(|c| h.dev.memory().read(0, 1, c).val).collect::<Vec<_>>(), vec![1, 2, 0x66, 0x66]);
    // one clock earlier the READ violates tWTR
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
    let o = h.wr_opts();
    h.wr_data(w, &[1, 2, 3, 4], Some(&[0, 0, 15, 15]), o);
    h.at_cycle(w + 3, Cmd::Rd { ba: 0, col: 0, ap: false });
    nop_until_done(&mut h);
    h.dev.flush();
    assert_eq!(h.rules(), std::collections::BTreeSet::from([Rule::tWTR]), "{}", h.fmt_viol());
}

#[test]
fn auto_precharge_closes_the_bank_and_keeps_the_data() {
    for ap_write in [false, true] {
        let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
        preload(&mut h, 1, 5);
        let a = h.tick(Cmd::Act { ba: 1, row: 5 });
        let r = if ap_write {
            let w = h.at_cycle(a + 3, Cmd::Wr { ba: 1, col: 8, ap: true });
            let o = h.wr_opts();
            h.wr_data(w, &[0x1, 0x2, 0x3, 0x4], None, o);
            w
        } else {
            h.at_cycle(a + 3, Cmd::Rd { ba: 1, col: 8, ap: true })
        };
        // earliest legal next ACTIVE of the bank
        let next = if ap_write { r + 3 + h.dev.timings().tdal_clk as u64 } else { (r + 2).max(a + 8) + h.nck(h.dev.timings().trp) };
        h.until(next - 1);
        // one clock too early: the bank is still precharging (tRP / tDAL)
        if !ap_write {
            assert_eq!(h.dev.bank_state(1), lpddr1::BankState::Precharging, "read AP, one clock early");
        }
        h.tick(Cmd::Act { ba: 1, row: 5 });
        h.nops(2);
        h.settle();
        assert!(!h.dev.violations().is_empty(), "write AP {ap_write}: ACTIVE one clock before the earliest cycle must be reported");
        // exactly at the earliest cycle it is clean
        let mut h2 = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
        let a = h2.tick(Cmd::Act { ba: 1, row: 5 });
        let r = if ap_write {
            let w = h2.at_cycle(a + 3, Cmd::Wr { ba: 1, col: 8, ap: true });
            let o = h2.wr_opts();
            h2.wr_data(w, &[0x1, 0x2, 0x3, 0x4], None, o);
            w
        } else {
            h2.at_cycle(a + 3, Cmd::Rd { ba: 1, col: 8, ap: true })
        };
        h2.at_cycle(next, Cmd::Act { ba: 1, row: 5 });
        let _ = r;
        nop_until_done(&mut h2);
        h2.dev.flush();
        h2.assert_clean();
        if ap_write {
            assert_eq!(h2.dev.memory().read(1, 5, 8), Bits::known(1));
        }
    }
}

#[test]
fn four_banks_interleave_with_trrd() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    for b in 0..4 {
        preload(&mut h, b, 2 + b);
    }
    let a = h.tick(Cmd::Act { ba: 0, row: 2 });
    for b in 1..4u32 {
        h.at_cycle(a + 2 * b as u64, Cmd::Act { ba: b, row: 2 + b });
    }
    for b in 0..4u32 {
        h.at_cycle(a + 12 + 2 * b as u64, Cmd::Rd { ba: b, col: 4, ap: false });
    }
    nop_until_done(&mut h);
    h.assert_clean();
    let got = vals(&h.take_reads());
    assert_eq!(got.len(), 16);
    assert_eq!(&got[..4], &(4..8).map(word).collect::<Vec<_>>()[..]);
}

#[test]
fn tracking_of_ap_access_period_can_be_disabled() {
    let o = Options { ap_access_check: false, ..fast() };
    let mut h = Harness::ready_with(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, o), &MrSetup::default());
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    h.at_cycle(a + 2, Cmd::Act { ba: 1, row: 1 });
    let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: true });
    let o = h.wr_opts();
    h.wr_data(w, &[1, 2, 3, 4], None, o);
    h.at_cycle(a + 8, Cmd::Rd { ba: 1, col: 0, ap: false });
    nop_until_done(&mut h);
    h.assert_clean();
}

#[test]
fn tcsr_and_pasr_register_values_are_stored() {
    let h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { emr: 0b0010_1010, ..MrSetup::default() });
    assert_eq!((h.dev.mode_registers().pasr(), h.dev.mode_registers().tcsr(), h.dev.mode_registers().ds()), (2, 1, 1));
}

fn pasr_test(emr: u32, banks_kept: &[u32], row_kept: &[(u32, u32, bool)]) {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { emr, ..MrSetup::default() });
    for b in 0..4 {
        preload(&mut h, b, 1);
        // a row with the top row address bits set
        preload(&mut h, b, 0x1fff);
        preload(&mut h, b, 0x1000);
        preload(&mut h, b, 0x0800);
    }
    h.cke = false;
    let s = h.tick(Cmd::Ref);
    h.until(s + 30);
    h.cke = true;
    let k = h.tick(Cmd::Nop);
    h.until(k + 45);
    h.assert_clean();
    for b in 0..4 {
        let kept = banks_kept.contains(&b);
        let v = h.dev.memory().read(b, 1, 0);
        assert_eq!(v.unk == 0, kept, "bank {b} row 1 with EMR {emr:#x}");
        if kept {
            assert_eq!(v, Bits::known(word(0)));
        }
    }
    for &(b, r, kept) in row_kept {
        assert_eq!(h.dev.memory().read(b, r, 5).unk == 0, kept, "bank {b} row {r:#x} with EMR {emr:#x}");
    }
}

#[test]
fn pasr_retains_only_the_selected_part_of_the_array() {
    // the 512 Mb x32 has 13 row address bits (A0-A12): MSB = bit 12, 2nd MSB = bit 11
    pasr_test(0b0000_0000, &[0, 1, 2, 3], &[(0, 0x1fff, true), (3, 0x1000, true)]);
    pasr_test(0b0000_0001, &[0, 1], &[]);
    pasr_test(0b0000_0010, &[0], &[]);
    pasr_test(0b0000_0101, &[0], &[(0, 0x1fff, false), (0, 0x1000, false), (0, 0x0800, true), (0, 1, true)]);
    pasr_test(0b0000_0110, &[0], &[(0, 0x1fff, false), (0, 0x1000, false), (0, 0x0800, false), (0, 1, true)]);
}

#[test]
fn srr_returns_register_zero_on_a_two_beat_burst() {
    let o = Options { srr_manufacturer: 0xf, srr_revision: 0x3, ..fast() };
    let mut h = Harness::ready_with(cfg(Width::X32, Density::Gb1, "LPDDR400", 5000, o), &MrSetup::default());
    h.dev.set_temperature_c(50);
    let m = h.tick(Cmd::Mrs { ba: 1, op: 0 });
    let r = h.at_cycle(m + 2, Cmd::Rd { ba: 0, col: 0, ap: false });
    nop_until_done(&mut h);
    h.assert_clean();
    let b = h.take_reads();
    assert_eq!(b.len(), 2, "BL is fixed at 2");
    // DQ3:0 manufacturer, DQ7:4 revision, DQ10:8 refresh rate (50 degC: x2 = 011), DQ11 DW = 1 (x32), DQ12 = 0 LPDDR, DQ15:13 density (1 Gb = 011)
    assert_eq!(b[0].val & 0xffff, 0x3 << 4 | 0xf | 0b011 << 8 | 1 << 11 | 0b011 << 13);
    assert_eq!(b[0].unk, 0xffff_0000, "DQ31:16 of x32 are not defined");
    assert_eq!(b[1].val, 0);
    assert_eq!(b[1].unk, u32::MAX, "the falling-edge beat is not defined");
    let _ = r;
    // CL 3: data at cycle r + 2
}

#[test]
fn deep_power_down_loses_data_and_both_registers() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    preload(&mut h, 0, 1);
    h.cke = false;
    let e = h.tick(Cmd::Bst);
    h.until(e + 20);
    assert_eq!(h.dev.life(), lpddr1::LifeState::DeepPowerDown);
    h.cke = true;
    let k = h.tick(Cmd::Nop);
    assert!(h.dev.mode_registers().mr.is_none() && h.dev.mode_registers().emr.is_none());
    assert!(h.dev.memory().read(0, 1, 0).unk != 0, "the array is lost");
    // 200 us of NOP, then the re-initialization steps 4-11
    let tm = h.dev.timings().clone();
    let t0 = k + h.nck(1_000_000);
    let a = h.at_cycle(t0, Cmd::PreAll);
    let b = h.after(a, tm.trp);
    let c = h.at_cycle(b, Cmd::Ref);
    let d = h.after(c, tm.trfc);
    let e2 = h.at_cycle(d, Cmd::Ref);
    let f = h.after(e2, tm.trfc);
    let g = h.at_cycle(f, Cmd::Mrs { ba: 0, op: MrSetup::default().mr_op() });
    let i = h.at_cycle(g + 2, Cmd::Mrs { ba: 2, op: 0 });
    h.until(i + 2);
    h.assert_clean();
    assert!(h.dev.initialized());
    h.tick(Cmd::Act { ba: 0, row: 1 });
    nop_until_done(&mut h);
    h.assert_clean();
}

#[test]
fn clock_stop_keeps_state_and_restarts_with_a_nop() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    preload(&mut h, 0, 1);
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    h.until(a + 4);
    h.skip(1000);
    h.tick(Cmd::Nop);
    let r = h.tick(Cmd::Rd { ba: 0, col: 4, ap: false });
    let _ = r;
    nop_until_done(&mut h);
    h.assert_clean();
    assert_eq!(vals(&h.take_reads()), (4..8).map(word).collect::<Vec<_>>());
}

#[test]
fn power_down_active_and_precharge_keep_the_state() {
    for open in [false, true] {
        let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
        preload(&mut h, 0, 1);
        let mut a = 0;
        if open {
            a = h.open(0, 1);
        }
        h.cke = false;
        let p = h.tick(Cmd::Nop);
        assert_eq!(h.dev.life(), lpddr1::LifeState::PowerDown { active: open });
        h.until(p + 100);
        h.cke = true;
        let k = h.tick(Cmd::Nop);
        h.until(k + 6);
        let _ = a;
        if open {
            h.tick(Cmd::Rd { ba: 0, col: 0, ap: false });
        } else {
            let x = h.tick(Cmd::Act { ba: 0, row: 1 });
            h.at_cycle(x + 3, Cmd::Rd { ba: 0, col: 0, ap: false });
        }
        nop_until_done(&mut h);
        h.assert_clean();
        assert_eq!(vals(&h.take_reads()), (0..4).map(word).collect::<Vec<_>>());
    }
}

#[test]
fn temperature_output_and_derated_refresh_interval() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    // TQ is invalid until tTQ (2 ms) after the first MRS
    assert!(h.dev.outputs().tq.unk != 0);
    let first = h.dev.timings().ttq;
    assert_eq!(first, 2_000_000_000);
    // jump: a long stop of the clock is not allowed with CKE high; use self refresh to pass time cheaply
    h.cke = false;
    let s = h.tick(Cmd::Ref);
    h.until(s + 30);
    h.skip(400_000);
    // the clock restarts a few edges before CKE rises
    h.nops(4);
    h.cke = true;
    let k = h.tick(Cmd::Nop);
    h.until(k + 45);
    h.assert_clean();
    assert!(h.dev.outputs().tq.unk == 0 && h.dev.outputs().tq.val == 0, "valid and low below 85 degC");
    h.dev.set_temperature_c(85);
    assert_eq!(h.dev.outputs().tq.val, 1, "high at 85 degC");
    h.dev.set_temperature_c(84);
    assert_eq!(h.dev.outputs().tq.val, 0);
    // at 85 degC the refresh interval limit is a quarter: 2 x tREFI instead of 8 x tREFI
    h.dev.set_temperature_c(90);
    let lim = h.nck(2 * h.dev.timings().trefi);
    h.until(k + lim - 2);
    h.assert_clean();
    h.until(k + lim + 4);
    assert!(h.rules().contains(&Rule::tREFI_max), "{}", h.fmt_viol());
}

#[test]
fn io_1v2_drive_strength_codes_follow_the_addendum() {
    let io = |v: bool| Options { io_1v2: v, ..fast() };
    // 1.8 V I/O: full (000) is legal, 1.2 V: 000 is reserved, three-quarters (100) is the required driver
    for (ds, v18, v12) in [(0u32, true, false), (1, true, true), (2, true, false), (3, true, false), (4, true, true), (5, false, false)] {
        for (opt, ok) in [(false, v18), (true, v12)] {
            // the initialization's own EMRS uses the driver the part defines as required (1.2 V I/O: three-quarters)
            let init_emr = if opt { 4 << 5 } else { 0 };
            let mut h = Harness::ready_with(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, io(opt)), &MrSetup { emr: init_emr, ..MrSetup::default() });
            h.tick(Cmd::Mrs { ba: 2, op: ds << 5 });
            nop_until_done(&mut h);
            assert_eq!(h.dev.violations().is_empty(), ok, "io_1v2 {opt} DS {ds}: {}", h.fmt_viol());
        }
    }
}

#[test]
fn optional_features_off_report_their_use() {
    let o = Options { opt_cl2: false, opt_cl4: false, opt_pasr: false, opt_tcsr: false, opt_srr: false, opt_ds_small: false, ..fast() };
    let mut h = Harness::ready_with(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, o), &MrSetup::default());
    h.tick(Cmd::Mrs { ba: 0, op: 2 | 2 << 4 });
    h.nops(3);
    h.tick(Cmd::Mrs { ba: 0, op: 2 | 4 << 4 });
    h.nops(3);
    h.tick(Cmd::Mrs { ba: 2, op: 1 });
    h.nops(3);
    h.tick(Cmd::Mrs { ba: 2, op: 1 << 3 });
    h.nops(3);
    h.tick(Cmd::Mrs { ba: 2, op: 2 << 5 });
    h.nops(3);
    h.tick(Cmd::Mrs { ba: 1, op: 0 });
    nop_until_done(&mut h);
    let n = h.dev.violations().iter().filter(|v| v.rule == Rule::opt_feature).count();
    assert_eq!(n, 6, "{}", h.fmt_viol());
}

#[test]
fn trcd_violation_makes_the_read_data_x() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    preload(&mut h, 0, 1);
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    h.at_cycle(a + 2, Cmd::Rd { ba: 0, col: 0, ap: false });
    nop_until_done(&mut h);
    assert_eq!(h.rules(), std::collections::BTreeSet::from([Rule::tRCD]));
    let b = h.take_reads();
    assert_eq!(b.len(), 4);
    assert!(b.iter().all(|x| x.unk == u32::MAX));
}

#[test]
fn refresh_after_self_refresh_and_power_down_restarts_or_keeps_the_interval() {
    // power-down does not stop the refresh interval: 8 x tREFI inside power-down is a violation seen at the next edge
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    h.cke = false;
    let p = h.tick(Cmd::Nop);
    let lim = h.nck(8 * h.dev.timings().trefi);
    h.until(p + lim + 3);
    h.cke = true;
    h.tick(Cmd::Nop);
    h.nops(4);
    assert!(h.rules().contains(&Rule::tREFI_max), "{}", h.fmt_viol());
    // the array is lost
    assert!(h.dev.memory().read(0, 0, 0).unk != 0);
}

#[test]
fn uninit_option_and_backdoor() {
    let o = Options { uninit: Uninit::Pattern(0xa5a5), ..fast() };
    let h = Harness::ready_with(cfg(Width::X16, Density::Mb128, "LPDDR266", 7500, o), &MrSetup::default());
    assert_eq!(h.dev.memory().read(2, 7, 9), Bits::known(0xa5a5));
    let o = Options { uninit: Uninit::Zero, ..fast() };
    let h = Harness::ready_with(cfg(Width::X32, Density::Mb128, "LPDDR266", 7500, o), &MrSetup::default());
    assert_eq!(h.dev.memory().read(2, 7, 9), Bits::known(0));
    let h = Harness::ready("LPDDR266", 7500, Width::X32, &MrSetup::default());
    assert_eq!(h.dev.memory().read(2, 7, 9).unk, u32::MAX);
}

#[test]
fn strict_mode_keeps_the_first_violation_and_panic_mode_panics() {
    let o = Options { check: CheckMode::Strict, ..fast() };
    let mut h = Harness::ready_with(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, o), &MrSetup::default());
    assert!(h.dev.fatal().is_none());
    let a = h.tick(Cmd::Act { ba: 0, row: 1 });
    h.at_cycle(a + 1, Cmd::Rd { ba: 0, col: 0, ap: false });
    h.nops(4);
    let f = h.dev.fatal().unwrap();
    assert_eq!(f.rule, Rule::tRCD);
    assert!(f.to_string().contains("tRCD violated") && f.to_string().contains("JESD209B"));
    let r = std::panic::catch_unwind(|| {
        let o = Options { check: CheckMode::Panic, ..fast() };
        let mut h = Harness::ready_with(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, o), &MrSetup::default());
        let a = h.tick(Cmd::Act { ba: 0, row: 1 });
        h.at_cycle(a + 1, Cmd::Rd { ba: 0, col: 0, ap: false });
        h.nops(4);
    });
    assert!(r.is_err());
}

#[test]
fn eval_is_idempotent_and_time_never_goes_backwards() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    let t = h.now;
    let p = h.pins;
    let o1 = h.dev.eval(t, &p);
    let o2 = h.dev.eval(t, &p);
    assert_eq!(o1, o2);
    let r = std::panic::catch_unwind(move || {
        let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
        let p = h.pins;
        h.dev.eval(1, &p);
    });
    assert!(r.is_err());
    let _ = Grade::Lpddr400;
}
