// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Constant pins for the F-tile checker, from the second mutation run (docs/ref/pcie-tl/mutation-report.md): every limit at its last good and
//! first bad value, every compound condition with each operand alone, and the clean case of every rule next to its negative. Violations are
//! compared by rule ID and by cycle, never by count alone.

mod common;
use common::*;
use ftile_axis::check::{CheckCfg, Checker, Sample, CII_GAP, CII_MIN};
use ftile_axis::{Mode, Seg, Tlp};

const M: Mode = Mode::X16;

fn cyc(c: &Checker, rule: &str) -> Vec<u64> {
    c.violations().iter().filter(|v| v.rule == rule).map(|v| v.cycle).collect()
}

fn cyc_msg(c: &Checker, rule: &str, text: &str) -> Vec<u64> {
    c.violations().iter().filter(|v| v.rule == rule && v.msg.contains(text)).map(|v| v.cycle).collect()
}

fn plain(n: usize) -> Vec<Sample> {
    (0..n).map(|_| Sample::idle(M)).collect()
}

fn set_tl(s: &mut [Sample], add: u8, val: u16) {
    for x in s.iter_mut().filter(|x| x.tl_add == add) {
        x.tl_ctl = val;
    }
}

fn seg_of(t: &Tlp, eop: bool, empty: u8) -> Seg {
    let mut s = ftile_axis::tlp_slots(t).remove(0);
    s.eop = eop;
    s.empty = empty;
    s
}

fn set_tx(s: &mut [Sample], at: usize, segs: Vec<Seg>) {
    let mut c = idle(M);
    for (i, g) in segs.into_iter().enumerate() {
        c.0[i] = g;
    }
    s[at].tx = c;
}

fn set_rx(s: &mut [Sample], at: usize, segs: Vec<Seg>) {
    let mut c = idle(M);
    for (i, g) in segs.into_iter().enumerate() {
        c.0[i] = g;
    }
    s[at].rx = c;
}

fn rx_tlp(mut t: Tlp) -> Tlp {
    t.bar = 0;
    t
}

fn msg_tlp() -> Tlp {
    Tlp { hdr: vec![dw0(1, 0b10100, 0), 0x20, 0, 0], ..Default::default() }
}

fn from_fn(mut t: Tlp, pf: u32, vf: Option<u32>) -> Tlp {
    let id = vf.map_or(pf, |v| v << 4 | 8 | pf);
    t.hdr[1] = t.hdr[1] & 0xffff | id << 16;
    t
}

/// SR-IOV on: PF 0 with 4 VFs, 2 of them enabled.
fn sriov(s: &mut [Sample], c: &mut CheckCfg) {
    c.sriov = true;
    c.vfs[0] = 4;
    for x in s.iter_mut() {
        x.vf_enabled[0] = 2;
    }
}

// ---------------------------------------------------------------- FT-CI

fn cii_req(s: &mut [Sample], from: usize, to: usize, addr: u16) {
    for x in s[from..to].iter_mut() {
        x.cii_req = true;
        x.cii_first_be = 0xf;
        x.cii_wr = true;
        x.cii_addr = addr;
        x.cii_dout = 0x5a;
    }
}

fn cii_cfg() -> CheckCfg {
    let mut cfg = CheckCfg::new(M);
    cfg.cii = true;
    cfg
}

#[test]
fn ci_clean_request_is_clean() {
    let mut s = plain(130);
    cii_req(&mut s, 100, 112, 0x40);
    let c = run(&s, cii_cfg());
    for r in ["FT-CI-01", "FT-CI-02", "FT-CI-03", "FT-CI-04", "FT-CI-05", "FT-CI-06"] {
        assert!(cyc(&c, r).is_empty(), "{r} on a clean request");
    }
}

#[test]
fn ci01_fields_stable_while_req_high_and_zero_while_low() {
    // a field changing for one cycle of the request
    let fields: [fn(&mut Sample); 7] = [
        |x| x.cii_first_be = 3,
        |x| x.cii_func = 0, // already 0: set below for the second variant
        |x| x.cii_vf_active = true,
        |x| x.cii_vf_num = 1,
        |x| x.cii_wr = false,
        |x| x.cii_addr = 0x41,
        |x| x.cii_dout = 0x5b,
    ];
    for (i, f) in fields.iter().enumerate() {
        let mut s = plain(130);
        cii_req(&mut s, 100, 112, 0x40);
        if i == 1 {
            s[100].cii_func = 1; // the field starts at 1 and the glitch brings it back to 0
            for x in s[100..112].iter_mut() {
                x.cii_func = 1;
            }
        }
        f(&mut s[105]);
        if i == 1 {
            s[105].cii_func = 0;
        }
        let c = run(&s, cii_cfg());
        assert_eq!(cyc_msg(&c, "FT-CI-01", "changed while"), vec![106], "field {i}");
    }
    // fields not zero while the request is low
    for i in 0..7 {
        let mut s = plain(130);
        let x = &mut s[50];
        match i {
            0 => x.cii_first_be = 1,
            1 => x.cii_func = 1,
            2 => x.cii_vf_active = true,
            3 => x.cii_vf_num = 1,
            4 => x.cii_wr = true,
            5 => x.cii_addr = 1,
            _ => x.cii_dout = 1,
        }
        let c = run(&s, cii_cfg());
        assert_eq!(cyc_msg(&c, "FT-CI-01", "not zero while"), vec![51], "field {i}");
    }
}

/// The request is held at least CII_MIN cycles and until cii_halt_i has been low for CII_LAT.
#[test]
fn ci02_minimum_hold_and_halt_low_run() {
    let hold = |n: usize, halt_hi: usize| {
        let mut s = plain(140);
        cii_req(&mut s, 100, 100 + n, 0x40);
        for x in s[100..100 + halt_hi].iter_mut() {
            x.cii_halt = true;
        }
        let c = run(&s, cii_cfg());
        cyc(&c, "FT-CI-02")
    };
    let min = CII_MIN as usize;
    assert_eq!(hold(min, 0), Vec::<u64>::new());
    assert_eq!(hold(min - 1, 0), vec![(100 + min) as u64]);
    assert_eq!(hold(min + 3, 0), Vec::<u64>::new());
    // halt high for the first cycles, then low for exactly CII_LAT cycles (and one fewer)
    let lat = ftile_axis::check::CII_LAT as usize;
    assert_eq!(hold(12, 12 - lat), Vec::<u64>::new());
    assert_eq!(hold(12, 12 - lat + 1), vec![113]);
}

/// FT-CI-03: oracle over the function / VF fields.
#[test]
fn ci03_function_of_the_request() {
    for funcs in 1..=3u8 {
        for sriov in [false, true] {
            for func in 0..4u8 {
                for va in [false, true] {
                    for vn in 0..9u16 {
                        let mut s = plain(130);
                        cii_req(&mut s, 100, 112, 0x40);
                        for x in s[100..112].iter_mut() {
                            x.cii_func = func;
                            x.cii_vf_active = va;
                            x.cii_vf_num = vn;
                        }
                        let mut cfg = cii_cfg();
                        cfg.funcs = funcs;
                        cfg.sriov = sriov;
                        cfg.vfs = [3, 5, 7, 0, 0, 0, 0, 0];
                        let c = run(&s, cfg.clone());
                        let want = func >= funcs || (va && (!sriov || vn >= cfg.vfs[usize::from(func & 7)]));
                        assert_eq!(cyc(&c, "FT-CI-03"), if want { vec![101] } else { vec![] }, "funcs {funcs} sriov {sriov} func {func} va {va} vn {vn}");
                    }
                }
            }
        }
    }
}

/// FT-CI-04: held for the limit is fine, one more is hung (flagged once, at the first cycle beyond).
#[test]
fn ci04_halt_limit() {
    for (n, bad) in [(10usize, false), (11, true), (25, true)] {
        let mut s = plain(120);
        for x in s[50..50 + n].iter_mut() {
            x.cii_halt = true;
        }
        let mut cfg = cii_cfg();
        cfg.cii_halt_limit = 10;
        let c = run(&s, cfg);
        assert_eq!(cyc(&c, "FT-CI-04"), if bad { vec![61] } else { vec![] }, "halt held {n}");
    }
}

/// FT-CI-05: cii_override_en_i with the request low is flagged from the third idle cycle on.
#[test]
fn ci05_override_without_request() {
    for k in 0..6usize {
        let mut s = plain(120);
        cii_req(&mut s, 100, 112, 0x40);
        s[112 + k].cii_override_en = true;
        let c = run(&s, cii_cfg());
        // idle cycle number k+1 after the request: flagged when more than 2 idle cycles have passed
        assert_eq!(cyc(&c, "FT-CI-05"), if k + 1 > 2 { vec![(113 + k) as u64] } else { vec![] }, "override {k} cycles after the request");
    }
    // while the request is high: never
    let mut s = plain(120);
    cii_req(&mut s, 100, 112, 0x40);
    for x in s[100..112].iter_mut() {
        x.cii_override_en = true;
    }
    assert!(cyc(&run(&s, cii_cfg()), "FT-CI-05").is_empty());
    // from the start of the run
    let mut s = plain(20);
    s[1].cii_override_en = true;
    s[2].cii_override_en = true;
    assert_eq!(cyc(&run(&s, cii_cfg()), "FT-CI-05"), vec![3]);
}

/// FT-CI-06: two requests are separated by at least CII_GAP idle cycles; the first request of a run has no predecessor.
#[test]
fn ci06_gap_between_requests() {
    for g in 1..5usize {
        let mut s = plain(150);
        cii_req(&mut s, 100, 112, 0x40);
        cii_req(&mut s, 112 + g, 124 + g, 0x44);
        let c = run(&s, cii_cfg());
        assert_eq!(cyc(&c, "FT-CI-06"), if g < CII_GAP as usize { vec![(113 + g) as u64] } else { vec![] }, "gap {g}");
    }
    // the very first request, at the first cycles of the run
    let mut s = plain(40);
    cii_req(&mut s, 0, 12, 0x40);
    assert!(cyc(&run(&s, cii_cfg()), "FT-CI-06").is_empty());
    let mut s = plain(40);
    cii_req(&mut s, 1, 13, 0x40);
    assert!(cyc(&run(&s, cii_cfg()), "FT-CI-06").is_empty());
}

// ---------------------------------------------------------------- FT-CR

fn limits(idx: u8, vals: &[u16]) -> Vec<Sample> {
    vals.iter()
        .map(|&v| {
            let mut x = Sample::idle(M);
            x.cdts_idx = idx;
            x.cdts_limit = v;
            x
        })
        .collect()
}

#[test]
fn cr01_limit_never_goes_backwards() {
    // header counter (12 bits) and data counter (16 bits): a step back of less than half the range is a violation, half or more is a forward step
    for (idx, m) in [(0b000u8, 4096u32), (0b100, 65536)] {
        for (prev, d, bad) in [(0x100u32, 0u32, false), (0x100, 1, true), (0x100, m / 2 - 1, true), (0x100, m / 2, false), (0x100, m / 2 + 1, false), (0x100, m - 1, false)] {
            let val = (prev + m - d) % m;
            let s = limits(idx, &[prev as u16, val as u16]);
            let c = run(&s, CheckCfg::new(M));
            assert_eq!(cyc(&c, "FT-CR-01"), if bad { vec![2] } else { vec![] }, "m {m} prev {prev:#x} back {d}");
        }
        // across the wrap
        let s = limits(idx, &[0, (m - 1) as u16]);
        assert_eq!(cyc(&run(&s, CheckCfg::new(M)), "FT-CR-01"), vec![2]);
        let s = limits(idx, &[(m - 1) as u16, 0]);
        assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-CR-01").is_empty());
    }
}

#[test]
fn cr03_initial_infinite_completion_limits() {
    for infinite in [false, true] {
        for (idx, good, name) in [(0b010u8, 0xfffu16, "header"), (0b110, 0xffff, "data")] {
            for (val, bad) in [(good, false), (good - 1, true), (0x100, true), (0, true)] {
                let s = limits(idx, &[val, val]);
                let mut cfg = CheckCfg::new(M);
                cfg.infinite_cpl = infinite;
                let c = run(&s, cfg);
                let want = infinite && bad;
                assert_eq!(cyc_msg(&c, "FT-CR-03", &format!("initial Completion {name} limit")), if want { vec![1] } else { vec![] }, "{name} {val:#x} infinite {infinite}");
            }
        }
    }
    // only the first limit of a link is checked
    let s = limits(0b010, &[0xfff, 0x100, 0x100]);
    assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-CR-03").is_empty());
    // the posted and non-posted counters carry no infinite value
    for idx in [0b000u8, 0b001, 0b100, 0b101] {
        let s = limits(idx, &[0x12, 0x12]);
        assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-CR-03").is_empty(), "idx {idx:#b}");
    }
}

/// FT-CR-04: a counter that is not reported for more than one TDM period, checked at multiples of the period.
#[test]
fn cr04_counter_silence() {
    let mut s = plain(300);
    for (i, x) in s.iter_mut().enumerate() {
        let k = [1usize, 2, 3, 4, 5][i % 5];
        x.cdts_idx = ftile_axis::credit::TDM_IDX[k];
    }
    s[63].cdts_idx = 0; // counter 0 once, at cycle 64
    let c = run(&s, CheckCfg::new(M));
    assert_eq!(cyc_msg(&c, "FT-CR-04", "counter 0 "), vec![192, 256]);
    assert!(cyc_msg(&c, "FT-CR-04", "counter 1 ").is_empty());
    // a counter that never appears is flagged at the second multiple of the period (cycle 128: 127 cycles since the link came up)
    let mut s = plain(300);
    for (i, x) in s.iter_mut().enumerate() {
        x.cdts_idx = ftile_axis::credit::TDM_IDX[[1usize, 2, 3, 4, 5][i % 5]];
    }
    let c = run(&s, CheckCfg::new(M));
    assert_eq!(cyc_msg(&c, "FT-CR-04", "counter 0 ").first().copied(), Some(128));
}

fn rxbuf(seq: &[(u8, u16)]) -> Checker {
    let s: Vec<Sample> = seq
        .iter()
        .map(|&(i, v)| {
            let mut x = Sample::idle(M);
            x.rx_buf_idx = i;
            x.rx_buf_limit = v;
            x
        })
        .collect();
    let mut cfg = CheckCfg::new(M);
    cfg.rx_fc = true;
    run(&s, cfg)
}

#[test]
fn cr06_rx_buffer_limit() {
    // reserved index 3 only
    for i in 0..4u8 {
        let c = rxbuf(&[(i, 0), (i, 0)]);
        assert_eq!(cyc_msg(&c, "FT-CR-06", "reserved"), if i == 3 { vec![1, 2] } else { vec![] }, "idx {i}");
    }
    // the first limit is at most 2048 TLPs, per type
    for i in 0..3u8 {
        for (v, bad) in [(0u16, false), (2047, false), (2048, false), (2049, true), (4095, true)] {
            let c = rxbuf(&[(i, v), (i, v)]);
            assert_eq!(cyc_msg(&c, "FT-CR-06", "initial rx_buffer_limit_i"), if bad { vec![1] } else { vec![] }, "idx {i} first {v}");
            assert!(cyc_msg(&c, "FT-CR-06", "went from").is_empty());
        }
    }
    // a step back of less than half of the 4096 range is a violation (also across the wrap), a step of half or more is a forward step
    for (p, v, bad) in [
        (0u16, 0u16, false), (100, 100, false), (100, 99, true), (100, 98, true), (1, 0, true), (0, 1, false), (0, 4095, true), (4095, 0, false),
        (0, 2049, true), (0, 2048, false), (0, 2047, false), (2048, 0, false), (2047, 0, true), (2049, 1, false), (4000, 4001, false), (5, 4090, true),
    ] {
        let c = rxbuf(&[(0, p), (0, v)]);
        assert_eq!(cyc_msg(&c, "FT-CR-06", "went from"), if bad { vec![2] } else { vec![] }, "from {p} to {v}");
    }
    // a limit of 4096 + n is n (12 bits)
    let c = rxbuf(&[(0, 5), (0, 0x1005)]);
    assert!(cyc(&c, "FT-CR-06").is_empty());
    // the three types keep their own history
    let c = rxbuf(&[(0, 100), (1, 50), (2, 7), (0, 100), (1, 50), (2, 7)]);
    assert!(cyc(&c, "FT-CR-06").is_empty());
    let c = rxbuf(&[(0, 100), (1, 50), (0, 100), (1, 49)]);
    assert_eq!(cyc(&c, "FT-CR-06"), vec![4]);
    // with the interface not in use nothing is checked
    let mut cfg = CheckCfg::new(M);
    cfg.rx_fc = false;
    let mut s = plain(3);
    s[0].rx_buf_idx = 3;
    assert!(cyc(&run(&s, cfg), "FT-CR-06").is_empty());
}

/// FT-CR-07: the outstanding non-posted headers may need exactly as many credits as the Completion buffer holds.
#[test]
fn cr07_completion_buffer_depth() {
    let (s, mut cfg) = baseline(M);
    cfg.cpl_hdr_depth = 1; // the baseline read of tag 5 needs one credit
    assert!(cyc(&run(&s, cfg.clone()), "FT-CR-07").is_empty());
    let (mut s, _) = baseline(M);
    place(&mut s, 30, false, &[mrd(0x1100, 4, 6)], M); // a second read while the first is outstanding
    assert_eq!(cyc(&run(&s, cfg), "FT-CR-07"), vec![31]);
}

// ---------------------------------------------------------------- FT-ER, FT-FL

#[test]
fn er01_x_on_error_bus_only_with_valid() {
    for (x, v, bad) in [(false, false, false), (true, false, false), (false, true, false), (true, true, true)] {
        let mut s = plain(5);
        s[2].x_err = x;
        s[2].err_valid = v;
        assert_eq!(cyc(&run(&s, CheckCfg::new(M)), "FT-ER-01"), if bad { vec![3] } else { vec![] });
    }
}

#[test]
fn fl02_fall_without_completion() {
    let pf = |f: u8, from: usize, to: usize, done: Option<usize>| {
        let mut s = plain(130);
        for x in s[from..to].iter_mut() {
            x.flr_rcvd_pf = 1 << f;
        }
        if let Some(d) = done {
            s[d].flr_completed_pf = 1 << f;
        }
        run(&s, CheckCfg::new(M))
    };
    for f in [0u8, 3, 7] {
        // fell at index 110 without a pulse: flagged once, at that cycle, and not on the idle cycles after it
        let c = pf(f, 100, 110, None);
        assert_eq!(cyc_msg(&c, "FT-FL-02", &format!("flr_rcvd_pf_o[{f}]")), vec![111], "PF {f}");
        // the pulse in the cycle it falls, one cycle earlier, or in the first cycle
        for d in [110, 109, 100] {
            let c = pf(f, 100, 110, Some(d));
            assert!(cyc(&c, "FT-FL-02").is_empty(), "PF {f} pulse at {d}");
        }
        // a pulse before and the fall later
        let c = pf(f, 100, 120, Some(105));
        assert!(cyc(&c, "FT-FL-02").is_empty(), "PF {f} pulse well before the fall");
    }
    // another PF's pulse does not excuse it
    let mut s = plain(130);
    for x in s[100..110].iter_mut() {
        x.flr_rcvd_pf = 1;
    }
    s[109].flr_completed_pf = 2;
    assert_eq!(cyc(&run(&s, CheckCfg::new(M)), "FT-FL-02"), vec![111]);
}

#[test]
fn fl03_pulse_is_one_cycle() {
    let mut s = plain(130);
    s[100].flr_rcvd_pf = 1;
    s[101].flr_rcvd_pf = 1;
    s[101].flr_completed_pf = 1;
    assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-FL-03").is_empty());
    let mut s = plain(130);
    s[100].flr_rcvd_pf = 1;
    for x in s[101..104].iter_mut() {
        x.flr_completed_pf = 1;
    }
    assert_eq!(cyc(&run(&s, CheckCfg::new(M)), "FT-FL-03"), vec![103, 104]);
    // a different PF each cycle is two pulses of one cycle
    let mut s = plain(130);
    s[101].flr_completed_pf = 1;
    s[102].flr_completed_pf = 2;
    assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-FL-03").is_empty());
}

#[test]
fn fl04_output_drops_after_the_completion() {
    let drop_after = |high_to: usize| {
        let mut s = plain(200);
        for x in s[100..high_to].iter_mut() {
            x.flr_rcvd_pf = 1;
        }
        s[102].flr_completed_pf = 1; // cycle 103
        let mut cfg = CheckCfg::new(M);
        cfg.flr_drop_limit = 10;
        cyc(&run(&s, cfg), "FT-FL-04")
    };
    assert_eq!(drop_after(112), Vec::<u64>::new()); // high through cycle 112: 9 cycles after the pulse
    assert_eq!(drop_after(113), Vec::<u64>::new()); // through cycle 113: exactly the limit
    assert_eq!(drop_after(114), vec![114]); // one more
    assert_eq!(drop_after(180), vec![114]);
    assert_eq!(drop_after(103), Vec::<u64>::new());
}

#[test]
fn fl05_vf_flr_pulse() {
    let pulse = |pf: u8, vf: u16, cycles: usize| {
        let (mut s, mut cfg) = (plain(130), CheckCfg::new(M));
        sriov(&mut s, &mut cfg);
        for x in s[100..100 + cycles].iter_mut() {
            x.flr_rcvd_vf = true;
            x.flr_rcvd_pf_num = pf;
            x.flr_rcvd_vf_num = vf;
        }
        run(&s, cfg)
    };
    let c = pulse(0, 0, 1);
    assert!(cyc(&c, "FT-FL-05").is_empty());
    let c = pulse(0, 3, 1);
    assert!(cyc(&c, "FT-FL-05").is_empty());
    let c = pulse(0, 0, 3);
    assert_eq!(cyc_msg(&c, "FT-FL-05", "more than one cycle"), vec![102, 103]);
    assert!(cyc_msg(&c, "FT-FL-05", "does not exist").is_empty());
    for (pf, vf) in [(0u8, 4u16), (0, 5), (1, 0), (7, 0), (8, 0), (9, 0), (200, 1)] {
        let c = pulse(pf, vf, 1);
        assert_eq!(cyc_msg(&c, "FT-FL-05", "does not exist"), vec![101], "PF {pf} VF {vf}");
    }
}

#[test]
fn fl08_traffic_for_a_function_in_flr() {
    let rx_after = |gap: usize, t: Tlp, discard: bool| {
        let (mut s, mut cfg) = (plain(300), CheckCfg::new(M));
        sriov(&mut s, &mut cfg);
        cfg.flr_discard = discard;
        s[100].flr_rcvd_vf = true; // VF 0 of PF 0 at cycle 101
        let mut t = rx_tlp(t);
        t.vf_active = true;
        t.vf_num = 0;
        place(&mut s, 100 + gap, true, &[t], M);
        cyc(&run(&s, cfg), "FT-FL-08")
    };
    assert_eq!(rx_after(65, mwr(0xA000, 1), true).len(), 1);
    assert!(rx_after(64, mwr(0xA000, 1), true).is_empty());
    assert!(rx_after(65, mwr(0xA000, 1), false).is_empty());
    // messages are not discarded
    assert!(rx_after(100, msg_tlp(), true).is_empty());
    assert_eq!(rx_after(100, mwr(0xA000, 1), true).len(), 1);
    // a PF FLR
    let mut s = plain(300);
    let mut cfg = CheckCfg::new(M);
    cfg.flr_discard = true;
    for x in s[100..250].iter_mut() {
        x.flr_rcvd_pf = 1;
    }
    place(&mut s, 200, true, &[rx_tlp(mwr(0xA000, 1))], M);
    assert_eq!(cyc(&run(&s, cfg.clone()), "FT-FL-08").len(), 1);
    let mut s2 = s.clone();
    s2[150].flr_completed_pf = 1;
    assert!(cyc(&run(&s2, cfg), "FT-FL-08").is_empty());
}

// ---------------------------------------------------------------- FT-FR

#[test]
fn fr05_gap_inside_an_rx_tlp_is_legal_after_a_recent_not_ready() {
    let t = rx_tlp(mwr(0xA000, 24));
    let mut sl = ftile_axis::tlp_slots(&t);
    let mut s = plain(200);
    set_rx(&mut s, 120, vec![sl.remove(0), sl.remove(0)]);
    set_rx(&mut s, 122, vec![sl.remove(0)]);
    // ready low 10 cycles before the gap
    s[111].rx_ready = false;
    assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-FR-05").is_empty());
    // ready low 27 cycles before the cycle of the gap (still within the last 28)
    let mut s2 = s.clone();
    s2[111].rx_ready = true;
    s2[121 - 27].rx_ready = false;
    assert!(cyc(&run(&s2, CheckCfg::new(M)), "FT-FR-05").is_empty());
    // all ready: flagged
    let mut s3 = s.clone();
    s3[111].rx_ready = true;
    assert_eq!(cyc(&run(&s3, CheckCfg::new(M)), "FT-FR-05"), vec![122]);
}

#[test]
fn fr06_fr07_data_cycle_accounting() {
    // TX: nine DWs = a full slot and a one-DW slot: clean, whatever `empty` says (the TX interface has none)
    for empty in [0u8, 7, 3] {
        let t = mwr(0x4000, 9);
        let sl = ftile_axis::tlp_slots(&t);
        let mut s = plain(200);
        let mut last = sl[1].clone();
        last.empty = empty;
        set_tx(&mut s, 100, vec![sl[0].clone(), last]);
        let c = run(&s, CheckCfg::new(M));
        assert!(cyc(&c, "FT-FR-07").is_empty(), "empty {empty}");
        assert!(cyc(&c, "FT-FR-06").is_empty(), "empty {empty}");
    }
    // a one-DW TX write whose eop segment claims eight valid DWs
    let t = mwr(0x4000, 1);
    let mut g = seg_of(&t, true, 0);
    g.empty = 0;
    let mut s = plain(200);
    set_tx(&mut s, 100, vec![g]);
    let c = run(&s, CheckCfg::new(M));
    assert!(cyc(&c, "FT-FR-07").is_empty());
    // TX: a data cycle beyond the Length field is flagged once, and the TLP the checker hands over has exactly its Length
    let t = mwr(0x4000, 8);
    let sl = ftile_axis::tlp_slots(&t);
    let mut extra = Seg { valid: true, eop: true, ..Default::default() };
    extra.data = [7; 8];
    let mut s = plain(200);
    let mut first = sl[0].clone();
    first.eop = false;
    set_tx(&mut s, 100, vec![first, extra]);
    let mut c = Checker::new(CheckCfg::new(M));
    let mut done = Vec::new();
    for x in &s {
        c.edge(x);
        done.extend(c.tx_done.iter().cloned());
    }
    c.finish();
    assert_eq!(cyc_msg(&c, "FT-FR-07", "beyond the Length field"), vec![101]);
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].data.len(), 8);
    // TX TLP never ended
    let t = mwr(0x4000, 24);
    let mut s = plain(200);
    set_tx(&mut s, 100, vec![seg_of(&t, false, 0)]);
    let mut cfg = CheckCfg::new(M);
    cfg.max_violations = 1_000_000;
    let c = run(&s, cfg);
    assert_eq!(cyc_msg(&c, "FT-FR-07", "never ended").len(), 1);
    // RX: the number of valid DWs in the last data cycle against the Length field, for every remainder
    for len in 9..=16usize {
        for empty in 0..8u8 {
            let t = rx_tlp(mwr(0xA000, len));
            let sl = ftile_axis::tlp_slots(&t);
            let mut s = plain(200);
            let mut last = sl[1].clone();
            last.empty = empty;
            set_rx(&mut s, 120, vec![sl[0].clone(), last]);
            let c = run(&s, CheckCfg::new(M));
            let rem = len - 8;
            let take = 8 - usize::from(empty);
            assert_eq!(!cyc(&c, "FT-FR-06").is_empty(), rem != take, "len {len} empty {empty}");
        }
    }
    // RX: a data cycle past the Length field is a data-count error (FR-07), not an `empty` mismatch
    let t = rx_tlp(mwr(0xA000, 8));
    let sl = ftile_axis::tlp_slots(&t);
    let mut first = sl[0].clone();
    first.eop = false;
    first.empty = 0;
    let mut extra = Seg { valid: true, eop: true, ..Default::default() };
    extra.empty = 0;
    let mut s = plain(200);
    set_rx(&mut s, 120, vec![first, extra]);
    let c = run(&s, CheckCfg::new(M));
    assert!(cyc(&c, "FT-FR-06").is_empty());
    assert_eq!(cyc(&c, "FT-FR-07"), vec![121]);
}

#[test]
fn fr08_prefix_is_fmt_100() {
    for (p, bad) in [(0u32, false), (0x8000_0000, false), (0x9000_0001, false), (0x9fff_ffff, false), (0xA000_0000, true), (0x1234_5678, true), (0x4000_0000, true), (0xC000_0000, true), (0x0000_0001, true), (0x7fff_ffff, true)] {
        let mut t = mwr(0x4000, 1);
        t.prfx = p;
        let mut s = plain(200);
        place(&mut s, 100, false, &[t], M);
        let c = run(&s, CheckCfg::new(M));
        assert_eq!(cyc(&c, "FT-FR-08"), if bad { vec![101] } else { vec![] }, "prefix {p:#x}");
    }
}

// ---------------------------------------------------------------- FT-ID

#[test]
fn id01_function_of_the_tx_header() {
    for funcs in 1..=3u8 {
        for sriov in [false, true] {
            for f in 0..5u32 {
                for va in [false, true] {
                    let mut s = plain(200);
                    let id = if va { 5 << 4 | 8 | f } else { f };
                    let mut t = mwr(0x4000, 1);
                    t.hdr[1] |= id << 16;
                    place(&mut s, 100, false, &[t], M);
                    let mut cfg = CheckCfg::new(M);
                    cfg.funcs = funcs;
                    cfg.sriov = sriov;
                    let c = run(&s, cfg);
                    let want = (f & 7) as u8 >= funcs || (va && !sriov);
                    assert_eq!(cyc(&c, "FT-ID-01"), if want { vec![101] } else { vec![] }, "funcs {funcs} sriov {sriov} f {f} va {va}");
                }
            }
        }
    }
}

#[test]
fn id03_read_request_against_mrrs() {
    // MRRS of the baseline is 512 B (128 DWs); MPS 256 B (64 DWs)
    for (len, bad) in [(1usize, false), (64, false), (128, false), (129, true), (160, true)] {
        let (mut s, cfg) = baseline(M);
        place(&mut s, 100, false, &[mrd(0x1000, len, 9)], M);
        let c = run(&s, cfg);
        assert_eq!(cyc_msg(&c, "FT-ID-03", "read request of"), if bad { vec![101] } else { vec![] }, "MRd of {len} DW");
    }
    for (len, bad) in [(64usize, false), (65, true)] {
        let (mut s, cfg) = baseline(M);
        place(&mut s, 100, false, &[mwr(0x4000, len)], M);
        let c = run(&s, cfg);
        assert_eq!(cyc_msg(&c, "FT-ID-03", "TX payload").len(), usize::from(bad), "MWr of {len} DW");
    }
}

/// FT-ID-05 / FT-ID-04: the completion's tag is matched on the full 10 bits (T9 = DW0 bit 23, T8 = bit 19); the other DW0 bits are not tag bits.
#[test]
fn id04_id05_tag_bits_of_a_completion() {
    for rq in 0..4u32 {
        for cp in 0..4u32 {
            for noise in [0u32, 1 << 18, 1 << 20, 1 << 22, 1 << 18 | 1 << 20 | 1 << 22] {
                let (mut s, cfg) = baseline(M);
                for x in s.iter_mut() {
                    x.tag10_en = true;
                }
                let mut r = mrd(0x1000, 4, 0x41);
                r.hdr[0] |= (rq >> 1) << 23 | (rq & 1) << 19;
                place(&mut s, 150, false, &[r], M);
                let mut c = rx_tlp(cpld(0x41, 4));
                c.hdr[0] |= (cp >> 1) << 23 | (cp & 1) << 19 | noise;
                place(&mut s, 250, true, &[c], M);
                let ck = run(&s, cfg);
                let same = rq == cp;
                assert_eq!(cyc(&ck, "FT-ID-05").len(), usize::from(!same), "request {rq:02b} completion {cp:02b} noise {noise:#x}");
                assert!(cyc(&ck, "FT-ID-04").is_empty(), "request {rq:02b} completion {cp:02b} noise {noise:#x}");
            }
        }
    }
    // a tag nothing waits for
    let (mut s, cfg) = baseline(M);
    place(&mut s, 250, true, &[rx_tlp(cpld(0x42, 4))], M);
    let ck = run(&s, cfg);
    assert_eq!(cyc(&ck, "FT-ID-04"), vec![251]);
    assert!(cyc(&ck, "FT-ID-05").is_empty());
}

// ---------------------------------------------------------------- FT-IN

fn msi_scene(en: u16, base: Option<u16>) -> Vec<Sample> {
    let (mut s, _) = baseline(M);
    set_tl(&mut s, 0x0c, en);
    match base {
        Some(b) => set_tl(&mut s, 0x0d, b),
        None => {
            for x in s.iter_mut().filter(|x| x.tl_add == 0x0d) {
                x.tl_add = 0x0e;
                x.tl_ctl = 0;
            }
        }
    }
    s
}

#[test]
fn in01_app_int_held_eight_cycles() {
    for f in [0u32, 1, 5, 7] {
        for h in [1usize, 7, 8, 9] {
            let mut s = plain(200);
            for x in s[50..50 + h].iter_mut() {
                x.app_int = 1 << f;
            }
            let c = run(&s, CheckCfg::new(M));
            assert_eq!(cyc(&c, "FT-IN-01"), if h < 8 { vec![(51 + h) as u64] } else { vec![] }, "INT {f} held {h}");
        }
    }
    // the first change of a run is not compared with anything
    for at in [0usize, 1, 2, 5, 7] {
        let mut s = plain(40);
        for x in s[at..].iter_mut() {
            x.app_int = 1;
        }
        assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-IN-01").is_empty(), "first change at index {at}");
    }
    // a change at cycle 2 after one at cycle 1
    let mut s = plain(40);
    s[0].app_int = 1;
    assert_eq!(cyc(&run(&s, CheckCfg::new(M)), "FT-IN-01"), vec![2]);
    // changes far apart
    let mut s = plain(80);
    for x in s[3..20].iter_mut() {
        x.app_int = 1;
    }
    for x in s[40..60].iter_mut() {
        x.app_int = 1;
    }
    assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-IN-01").is_empty());
    // two functions do not share the hold time
    let mut s = plain(80);
    s[10].app_int = 1;
    s[11].app_int = 3;
    s[30].app_int = 3;
    s[31].app_int = 0;
    let c = run(&s, CheckCfg::new(M));
    assert!(cyc(&c, "FT-IN-01").is_empty() || cyc_msg(&c, "FT-IN-01", "app_int_i[1]").is_empty());
}

#[test]
fn in02_legacy_interrupt_while_msi_enabled() {
    for (en, bad) in [(1u16, true), (0, false), (2, false), (0x10, false), (3, true), (0x1d, true)] {
        let mut s = msi_scene(en, Some(1));
        s[100].app_int = 1;
        for x in s[100..110].iter_mut() {
            x.app_int = 1;
        }
        let c = run(&s, CheckCfg::new(M));
        assert_eq!(cyc_msg(&c, "FT-IN-02", "legacy INTx"), if bad { vec![101] } else { vec![] }, "tl_cfg 0x0C = {en:#x}");
    }
    // only address 0x0C of the function 0 is the MSI control word
    for other in [0x0bu8, 0x0d, 0x0e] {
        let mut s = msi_scene(0, Some(0));
        set_tl(&mut s, other, 1);
        for x in s[100..110].iter_mut() {
            x.app_int = 1;
        }
        let c = run(&s, CheckCfg::new(M));
        assert!(cyc_msg(&c, "FT-IN-02", "legacy INTx").is_empty(), "word {other:#x}");
    }
    // while INTx is held the request is made once (the rising edge)
    let mut s = msi_scene(1, Some(0));
    for x in s[100..120].iter_mut() {
        x.app_int = 1;
    }
    assert_eq!(cyc(&run(&s, CheckCfg::new(M)), "FT-IN-02"), vec![101]);
    // and an MSI write while MSI is off
    let mut s = msi_scene(0, Some(1));
    place(&mut s, 100, false, &[mwr(0xFEE0_0000, 1)], M);
    assert_eq!(cyc_msg(&run(&s, CheckCfg::new(M)), "FT-IN-02", "an MSI write").len(), 1);
    let mut s = msi_scene(1, Some(1));
    place(&mut s, 100, false, &[mwr(0xFEE0_0000, 1)], M);
    assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-IN-02").is_empty());
}

#[test]
fn in03_in04_msi_write_header_and_data() {
    // data against the base data of tl_cfg 0x0D for every Multiple Message Enable, with the base present, other, and absent
    for mme in 0..8u16 {
        for base in [Some(0u16), Some(0x4000), Some(0x00ab), Some(0xffff), None] {
            let b = u32::from(base.unwrap_or(0));
            let mask = (1u32 << mme) - 1;
            for (data, bad) in std::iter::once((b, false)).chain((0..18).map(|k| (b ^ (1 << k), ((1u32 << k) & 0xffff & !mask) != 0))) {
                let mut s = msi_scene(1 | mme << 2, base);
                let mut t = mwr(0xFEE0_0000, 1);
                t.data = vec![data];
                place(&mut s, 100, false, &[t], M);
                let c = run(&s, CheckCfg::new(M));
                assert_eq!(cyc(&c, "FT-IN-04"), if bad { vec![101] } else { vec![] }, "MME {mme} base {base:?} data {data:#x}");
                assert!(cyc(&c, "FT-IN-03").is_empty());
            }
        }
    }
    // the header length against the upper address registers
    for hi in [0u16, 1] {
        for four in [false, true] {
            let mut s = msi_scene(1, Some(0));
            set_tl(&mut s, 0x08, hi);
            let a = u64::from(hi) << 32 | 0xFEE0_0000;
            let mut t = mwr(a, 1);
            if four && hi == 0 {
                t.hdr = vec![dw0(3, 0, 1), 0xf, 0, 0xFEE0_0000];
            }
            place(&mut s, 100, false, &[t], M);
            let c = run(&s, CheckCfg::new(M));
            let hdr4 = four || hi != 0;
            assert_eq!(cyc(&c, "FT-IN-03"), if (hi == 0) != !hdr4 { vec![101] } else { vec![] }, "hi {hi} four-DW header {four}");
        }
    }
}

// ---------------------------------------------------------------- FT-RD, FT-RP, FT-RX, FT-ST, FT-TE, FT-VF

#[test]
fn rd06_accepted_means_ready_three_cycles_ago() {
    let case = |ready_at: &[usize], valid: bool, link: bool, reset: bool| {
        let mut s = plain(200);
        for x in s.iter_mut() {
            x.tx_ready = false;
            x.link_up = link;
            x.dl_up = link;
            x.reset_n = reset;
            if !link {
                x.ltssm = 0;
            }
        }
        for &i in ready_at {
            s[i].tx_ready = true;
        }
        if valid {
            place(&mut s, 100, false, &[mwr(0x4000, 1)], M);
        }
        cyc(&run(&s, CheckCfg::new(M)), "FT-RD-06")
    };
    assert_eq!(case(&[97], true, false, true), vec![101]);
    assert_eq!(case(&[97], true, true, false), vec![101]);
    assert!(case(&[97], true, true, true).is_empty());
    assert!(case(&[98], true, false, true).is_empty()); // ready two cycles ago
    assert!(case(&[96], true, false, true).is_empty()); // ready four cycles ago
    assert!(case(&[99, 100], true, false, true).is_empty());
    assert!(case(&[97], false, false, true).is_empty()); // nothing valid
}

#[test]
fn st01_reset_status_against_perst() {
    for (r, p, bad) in [(true, true, false), (true, false, true), (false, true, false), (false, false, false)] {
        let mut s = plain(10);
        s[4].reset_n = r;
        s[4].perst_n = p;
        let c = run(&s, CheckCfg::new(M));
        assert_eq!(cyc_msg(&c, "FT-ST-01", "pin_perst_n"), if bad { vec![5] } else { vec![] });
    }
}

#[test]
fn te01_err_without_valid() {
    let mut s = plain(10);
    s[4].tx.0[0].err = true; // not valid
    let c = run(&s, CheckCfg::new(M));
    assert_eq!(cyc_msg(&c, "FT-TE-01", "without valid"), vec![5]);
    let mut s = plain(10);
    s[4].tx.0[1].err = true;
    assert_eq!(cyc_msg(&run(&s, CheckCfg::new(M)), "FT-TE-01", "without valid"), vec![5]);
    // an RX segment has no error input
    let mut s = plain(10);
    s[4].rx.0[0].err = true;
    assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-TE-01").is_empty());
}

#[test]
fn rp01_requester_id_is_zero_in_root_port_mode() {
    for (rp, id, bad) in [(true, 0u32, false), (true, 1, true), (true, 0x100, true), (true, 0xffff, true), (false, 1, false), (false, 0xffff, false)] {
        let mut s = plain(200);
        let mut t = mwr(0x4000, 1);
        t.hdr[1] |= id << 16;
        place(&mut s, 100, false, &[t], M);
        let mut cfg = CheckCfg::new(M);
        cfg.rp = rp;
        cfg.funcs = 8;
        cfg.sriov = true;
        let c = run(&s, cfg);
        assert_eq!(cyc(&c, "FT-RP-01"), if bad { vec![101] } else { vec![] }, "rp {rp} id {id:#x}");
    }
}

fn rp_run(base: u16, limit: u16, t: Tlp, sec: u8) -> Checker {
    let mut s = plain(200);
    for x in s.iter_mut() {
        x.rp_mem_base = base;
        x.rp_mem_limit = limit;
        x.rp_sec_bus = sec;
    }
    place(&mut s, 100, false, &[t], M);
    let mut cfg = CheckCfg::new(M);
    cfg.rp = true;
    run(&s, cfg)
}

#[test]
fn rp02_rp03_requests_of_other_types_and_window_edges() {
    // a memory read / write
    let raw = |a: u32| Tlp { hdr: vec![dw0(2, 0, 1), 0x0f, a], data: vec![0], ..Default::default() };
    // window 0x8000_0000 .. 0x800f_ffff, byte granularity of the last address
    for (a, bad) in [(0x7fff_ffffu32, true), (0x8000_0000, false), (0x800f_fffc, false), (0x800f_ffff, false), (0x8010_0000, true)] {
        let c = rp_run(0x8000, 0x8000, raw(a), 0);
        assert_eq!(cyc(&c, "FT-RP-03"), if bad { vec![101] } else { vec![] }, "address {a:#x}");
    }
    // registers whose low four bits are flags
    for (b, l) in [(0x8001u16, 0x8001u16), (0x800f, 0x800f), (0x8011, 0x8011), (0x8000, 0x8001), (0x8000, 0x800f)] {
        let (base, limit) = (u32::from(b & 0xfff0) << 16, u32::from(l & 0xfff0) << 16 | 0xf_ffff);
        for a in [base.wrapping_sub(1), base, limit, limit.wrapping_add(1)] {
            let want_bad = a < base || a > limit;
            let c = rp_run(b, l, raw(a), 0);
            assert_eq!(cyc(&c, "FT-RP-03"), if want_bad { vec![101] } else { vec![] }, "base {b:#x} limit {l:#x} address {a:#x}");
        }
    }
    // a 64-bit address
    let t = Tlp { hdr: vec![dw0(3, 0, 1), 0x0f, 0x1, 0x0000_0000], data: vec![0], ..Default::default() };
    assert_eq!(cyc(&rp_run(0x8000, 0x8000, t, 0), "FT-RP-03"), vec![101]);
    // only memory requests have a window: a configuration request in the window's complement, a completion, a message
    let cfgreq = Tlp { hdr: vec![0b00100 << 24 | 1, 0x0f, 1 << 24], ..Default::default() };
    let c = rp_run(0x8000, 0x8000, cfgreq, 1);
    assert!(cyc(&c, "FT-RP-03").is_empty());
    assert!(cyc(&c, "FT-RP-02").is_empty());
    let c = rp_run(0x8000, 0x8000, cpld(3, 1), 1);
    assert!(cyc(&c, "FT-RP-03").is_empty() && cyc(&c, "FT-RP-02").is_empty());
    let c = rp_run(0x8000, 0x8000, msg_tlp(), 1);
    assert!(cyc(&c, "FT-RP-03").is_empty() && cyc(&c, "FT-RP-02").is_empty());
    // outside Root Port mode nothing is checked
    let mut s = plain(200);
    place(&mut s, 100, false, &[raw(0x1000)], M);
    assert!(cyc(&run(&s, CheckCfg::new(M)), "FT-RP-03").is_empty());
}

#[test]
fn rx01_bar_of_a_request() {
    let types: [(u8, u8); 8] = [(2, 0), (0, 0), (0, 1), (0, 2), (2, 0b01100), (2, 0b01110), (0, 0b00100), (2, 0b01010)];
    for (fmt, ty) in types {
        for bar in 0..8u8 {
            for bars in [0x01u8, 0xff, 0x40, 0x80, 0xbf, 0x00, 0x3f] {
                let mut s = plain(200);
                let mut cfg = CheckCfg::new(M);
                cfg.bars = bars;
                let io = ty == 0b00010;
                let len = usize::from(fmt == 2);
                let t = Tlp { hdr: vec![dw0(fmt, ty, len), 0x0f, 0x4000], data: vec![0; len], bar, ..Default::default() };
                place(&mut s, 100, true, &[t], M);
                let c = run(&s, cfg);
                let checked = matches!(ty, 0 | 1 | 2 | 0b01100..=0b01110);
                let ok = if io { bar == 6 } else { bar < 6 || bar == 7 };
                let want = checked && (!ok || (bars >> bar) & 1 == 0);
                assert_eq!(cyc(&c, "FT-RX-01"), if want { vec![101] } else { vec![] }, "type {ty:#b} bar {bar} enabled {bars:#04x}");
            }
        }
    }
    // an I/O request: type 2, with (fmt 0) a read and (fmt 2) a write
    for fmt in [0u8, 2] {
        let mut s = plain(200);
        let mut cfg = CheckCfg::new(M);
        cfg.bars = 0x41;
        let len = 1;
        let t = Tlp { hdr: vec![dw0(fmt, 0b00010, len), 0x0f, 0x4000], data: if fmt == 2 { vec![0] } else { vec![] }, bar: 6, ..Default::default() };
        place(&mut s, 100, true, &[t], M);
        assert!(cyc(&run(&s, cfg), "FT-RX-01").is_empty());
    }
}

#[test]
fn rx02_vf03_function_of_an_rx_tlp() {
    for funcs in 1..=2u8 {
        for sriov in [false, true] {
            for f in 0..3u8 {
                for va in [false, true] {
                    for vn in 0..5u16 {
                        for msg in [false, true] {
                            let mut s = plain(200);
                            for x in s.iter_mut() {
                                x.vf_enabled = [2, 3, 0, 0, 0, 0, 0, 0];
                            }
                            let mut cfg = CheckCfg::new(M);
                            cfg.funcs = funcs;
                            cfg.sriov = sriov;
                            cfg.vfs = [4, 4, 4, 0, 0, 0, 0, 0];
                            let mut t = if msg { msg_tlp() } else { mwr(0xA000, 1) };
                            t.bar = 0;
                            t.func = f;
                            t.vf_active = va;
                            t.vf_num = vn;
                            place(&mut s, 100, true, &[t], M);
                            let c = run(&s, cfg.clone());
                            let bad_fn = !msg && (f >= funcs || (va && !sriov));
                            let en = [2u16, 3, 0][usize::from(f)];
                            let bad_vf = !msg && !bad_fn && va && vn >= en;
                            let what = format!("funcs {funcs} sriov {sriov} f {f} va {va} vn {vn} msg {msg}");
                            assert_eq!(cyc(&c, "FT-RX-02"), if bad_fn { vec![101] } else { vec![] }, "{what}");
                            assert_eq!(cyc(&c, "FT-VF-03"), if bad_vf { vec![101] } else { vec![] }, "{what}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn vf01_vf02_vf_of_a_tx_header() {
    for pf in 0..3u32 {
        for vf in 0..7u32 {
            let (mut s, mut cfg) = (plain(200), CheckCfg::new(M));
            sriov(&mut s, &mut cfg);
            cfg.funcs = 3;
            cfg.vfs[1] = 0;
            place(&mut s, 100, false, &[from_fn(mwr(0x4000, 1), pf, Some(vf))], M);
            let c = run(&s, cfg.clone());
            let (total, en) = (cfg.vfs[pf as usize] as u32, [2u32, 0, 0][pf as usize]);
            assert_eq!(cyc(&c, "FT-VF-01"), if vf >= total { vec![101] } else { vec![] }, "PF {pf} VF {vf}");
            assert_eq!(cyc(&c, "FT-VF-02"), if vf < total && vf >= en { vec![101] } else { vec![] }, "PF {pf} VF {vf}");
        }
    }
}
