// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Constant pins for the R-tile checker, from the second mutation run (docs/ref/pcie-tl/mutation-report.md): every limit at its last good and first
//! bad value, every compound condition with each operand alone, and the clean case of every rule next to its negative. Violations are compared by
//! rule ID and by cycle (or by message where one rule has several reporting places), never by count alone.

mod common;
use common::*;
use rtile_axis::check::{CheckCfg, Checker, Sample, CII_GAP, CII_LAT, CII_MIN};
use rtile_axis::{tlp_slots, Seg, Tlp};

fn cyc(c: &Checker, rule: &str) -> Vec<u64> {
    c.violations().iter().filter(|v| v.rule == rule).map(|v| v.cycle).collect()
}

fn cyc_msg(c: &Checker, rule: &str, text: &str) -> Vec<u64> {
    c.violations().iter().filter(|v| v.rule == rule && v.msg.contains(text)).map(|v| v.cycle).collect()
}

fn cfg0() -> CheckCfg {
    let mut c = CheckCfg::new(M);
    c.max_violations = 1_000_000;
    c
}

fn plain(n: usize) -> Vec<Sample> {
    (0..n).map(|_| Sample::idle(M)).collect()
}

fn msg_tlp() -> Tlp {
    Tlp { hdr: vec![dw0(1, 0b10100, 0), 0x20, 0, 0], ..Default::default() }
}

fn from_fn(mut t: Tlp, pf: u32, vf: Option<u32>) -> Tlp {
    let id = vf.map_or(pf, |v| v << 4 | 8 | pf);
    t.hdr[1] = t.hdr[1] & 0xffff | id << 16;
    t
}

fn sriov(s: &mut [Sample], c: &mut CheckCfg) {
    c.sriov = true;
    c.vfs[0] = 4;
    for x in s.iter_mut() {
        x.vf_enabled[0] = 2;
    }
}

fn rx_one(s: &mut [Sample], at: usize, t: &Tlp) {
    place_rx(s, at, std::slice::from_ref(t));
}

// ---------------------------------------------------------------- RT-CI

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
    let mut c = cfg0();
    c.cii = true;
    c
}

#[test]
fn ci_clean_request_is_clean() {
    let mut s = plain(160);
    cii_req(&mut s, 100, 120, 0x40);
    let c = run(&s, cii_cfg());
    for r in ["RT-CI-01", "RT-CI-02", "RT-CI-03", "RT-CI-04", "RT-CI-05", "RT-CI-06"] {
        assert!(cyc(&c, r).is_empty(), "{r} on a clean request");
    }
}

#[test]
fn ci01_fields_stable_while_req_high_and_zero_while_low() {
    for i in 0..7 {
        let mut s = plain(160);
        cii_req(&mut s, 100, 120, 0x40);
        if i == 1 {
            for x in s[100..120].iter_mut() {
                x.cii_func = 1;
            }
        }
        let x = &mut s[105];
        match i {
            0 => x.cii_first_be = 3,
            1 => x.cii_func = 0,
            2 => x.cii_vf_active = true,
            3 => x.cii_vf_num = 1,
            4 => x.cii_wr = false,
            5 => x.cii_addr = 0x41,
            _ => x.cii_dout = 0x5b,
        }
        let c = run(&s, cii_cfg());
        assert_eq!(cyc_msg(&c, "RT-CI-01", "changed while"), vec![106], "field {i}");
    }
    for i in 0..7 {
        let mut s = plain(160);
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
        assert_eq!(cyc_msg(&c, "RT-CI-01", "not zero while"), vec![51], "field {i}");
    }
}

#[test]
fn ci02_minimum_hold_and_halt_low_run() {
    let hold = |n: usize, halt_hi: usize| {
        let mut s = plain(200);
        cii_req(&mut s, 100, 100 + n, 0x40);
        for x in s[100..100 + halt_hi].iter_mut() {
            x.cii_halt = true;
        }
        cyc(&run(&s, cii_cfg()), "RT-CI-02")
    };
    let min = CII_MIN as usize;
    let lat = CII_LAT as usize;
    assert_eq!(hold(min, 0), Vec::<u64>::new());
    assert_eq!(hold(min - 1, 0), vec![(100 + min) as u64]);
    assert_eq!(hold(min + 3, 0), Vec::<u64>::new());
    assert_eq!(hold(20, 20 - lat), Vec::<u64>::new());
    assert_eq!(hold(20, 20 - lat + 1), vec![121]);
    // both short: still one report
    assert_eq!(hold(min - 1, min - 1), vec![(100 + min) as u64]);
}

#[test]
fn ci03_function_of_the_request() {
    for funcs in 1..=3u8 {
        for sriov in [false, true] {
            for func in 0..4u8 {
                for va in [false, true] {
                    for vn in 0..9u16 {
                        let mut s = plain(150);
                        cii_req(&mut s, 100, 120, 0x40);
                        for x in s[100..120].iter_mut() {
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
                        assert_eq!(cyc(&c, "RT-CI-03"), if want { vec![101] } else { vec![] }, "funcs {funcs} sriov {sriov} func {func} va {va} vn {vn}");
                    }
                }
            }
        }
    }
}

#[test]
fn ci04_halt_limit() {
    for (n, bad) in [(10usize, false), (11, true), (25, true)] {
        let mut s = plain(120);
        for x in s[50..50 + n].iter_mut() {
            x.cii_halt = true;
        }
        let mut cfg = cii_cfg();
        cfg.cii_halt_limit = 10;
        assert_eq!(cyc(&run(&s, cfg), "RT-CI-04"), if bad { vec![61] } else { vec![] }, "halt held {n}");
    }
}

#[test]
fn ci05_override_without_request() {
    for k in 0..6usize {
        let mut s = plain(150);
        cii_req(&mut s, 100, 120, 0x40);
        s[120 + k].cii_override_en = true;
        let c = run(&s, cii_cfg());
        assert_eq!(cyc(&c, "RT-CI-05"), if k + 1 > 2 { vec![(121 + k) as u64] } else { vec![] }, "override {k} cycles after the request");
    }
    let mut s = plain(150);
    cii_req(&mut s, 100, 120, 0x40);
    for x in s[100..120].iter_mut() {
        x.cii_override_en = true;
    }
    assert!(cyc(&run(&s, cii_cfg()), "RT-CI-05").is_empty());
    let mut s = plain(20);
    s[1].cii_override_en = true;
    s[2].cii_override_en = true;
    assert_eq!(cyc(&run(&s, cii_cfg()), "RT-CI-05"), vec![3]);
}

#[test]
fn ci06_gap_between_requests() {
    for g in 1..8usize {
        let mut s = plain(200);
        cii_req(&mut s, 100, 120, 0x40);
        cii_req(&mut s, 120 + g, 140 + g, 0x44);
        let c = run(&s, cii_cfg());
        assert_eq!(cyc(&c, "RT-CI-06"), if g < CII_GAP as usize { vec![(121 + g) as u64] } else { vec![] }, "gap {g}");
    }
    let mut s = plain(60);
    cii_req(&mut s, 0, 20, 0x40);
    assert!(cyc(&run(&s, cii_cfg()), "RT-CI-06").is_empty());
    let mut s = plain(60);
    cii_req(&mut s, 1, 21, 0x40);
    assert!(cyc(&run(&s, cii_cfg()), "RT-CI-06").is_empty());
}

// ---------------------------------------------------------------- RT-CR

/// RX credit handshake of counter `k`: `init` high in `init`, `ack` in `ack`, updates (index, cnt).
fn rx_credit(k: usize, init: std::ops::Range<usize>, ack: std::ops::Range<usize>, ups: &[(usize, u32)], cfg: CheckCfg) -> Checker {
    let mut s = plain(60);
    for i in init {
        s[i].rx_init[k] = true;
    }
    for i in ack {
        s[i].rx_ack[k] = true;
    }
    for &(i, c) in ups {
        s[i].rx_update[k] = true;
        s[i].rx_cnt[k] = c;
    }
    run(&s, cfg)
}

#[test]
fn cr02_update_needs_the_ack_or_one_in_the_cycle_before() {
    // no ack at all
    let c = rx_credit(0, 10..15, 20..20, &[(12, 3)], cfg0());
    assert_eq!(cyc(&c, "RT-CR-02"), vec![13]);
    // ack in the same cycle as the update
    let c = rx_credit(0, 10..15, 12..16, &[(12, 3)], cfg0());
    assert!(cyc(&c, "RT-CR-02").is_empty());
    // ack in the cycle before and then an update in the next init at once: init 10..13, ack 11..14, re-init at 14 with an update (the ack of 13 is the previous cycle's)
    let mut s = plain(60);
    for i in (10..13).chain(14..20) {
        s[i].rx_init[0] = true;
    }
    for x in s[11..14].iter_mut() {
        x.rx_ack[0] = true;
    }
    s[14].rx_update[0] = true;
    s[14].rx_cnt[0] = 3;
    let c = run(&s, cfg0());
    assert!(cyc(&c, "RT-CR-02").is_empty(), "{:?}", c.violations());
}

#[test]
fn cr03_init_falls_at_least_three_cycles_after_the_last_update() {
    for (u, bad) in [(12usize, false), (13, true), (11, false), (14, true)] {
        let c = rx_credit(0, 10..15, 11..16, &[(u, 3)], cfg0());
        // init low from index 15 = cycle 16; the update at index u = cycle u+1
        assert_eq!(cyc(&c, "RT-CR-03"), if bad { vec![16] } else { vec![] }, "update at {u}");
    }
    // never updated: nothing to be apart from
    for len in 1..5usize {
        let c = rx_credit(0, 0..len, 1..len + 1, &[], cfg0());
        assert!(cyc(&c, "RT-CR-03").is_empty(), "init high for {len} cycle(s) from the first cycle");
    }
}

#[test]
fn cr04_at_least_32_credits_at_initialisation() {
    for (last, bad) in [(2u32, false), (1, true), (15, false)] {
        // counter 3 (data, 15 per update): 15 + 15 + `last`
        let c = rx_credit(3, 10..21, 11..22, &[(12, 15), (13, 15), (14, last)], cfg0());
        let want = 30 + last < 32;
        assert_eq!(bad, want);
        assert_eq!(cyc_msg(&c, "RT-CR-04", "rx credit counter 3"), if bad { vec![22] } else { vec![] }, "last update {last}");
    }
    // a smaller minimum
    let mut cfg = cfg0();
    cfg.min_grant = 31;
    let c = rx_credit(3, 10..21, 11..22, &[(12, 15), (13, 15), (14, 1)], cfg);
    assert!(cyc(&c, "RT-CR-04").is_empty());
    // an infinite grant (one update of 0 during init) is not a shortfall
    let c = rx_credit(3, 10..21, 11..22, &[(12, 0)], cfg0());
    assert!(cyc(&c, "RT-CR-04").is_empty());
}

/// RT-CR-05: the RX TLPs use at most the credits granted: 36 posted TLPs of 20 DWs = 36 header and 180 data credits, the 37th overdraws.
#[test]
fn cr05_rx_tlps_against_the_grant() {
    for (n, bad) in [(35usize, false), (36, false), (37, true)] {
        let (mut s, cfg) = baseline();
        let tlps: Vec<Tlp> = (0..n).map(|_| mwr(0xA000, 20)).collect();
        place_rx(&mut s, 150, &tlps);
        let c = run(&s, cfg);
        assert_eq!(cyc_msg(&c, "RT-CR-05", "overdraws counter 0").len(), usize::from(bad), "{n} TLPs");
    }
    // the data counter alone: twelve TLPs of 60 DWs use 12 header and 180 data credits, one more DW is the 181st
    for (extra, bad) in [(0usize, false), (1, true)] {
        let (mut s, cfg) = baseline();
        let mut tlps: Vec<Tlp> = (0..12).map(|_| mwr(0xA000, 60)).collect();
        tlps.extend((0..extra).map(|_| mwr(0xA000, 1)));
        place_rx(&mut s, 150, &tlps);
        let c = run(&s, cfg);
        assert_eq!(cyc_msg(&c, "RT-CR-05", "overdraws counter 3").len(), usize::from(bad), "{extra} extra");
        assert!(cyc_msg(&c, "RT-CR-05", "overdraws counter 0").is_empty());
    }
}

#[test]
fn cr07_cr08_tx_handshake() {
    // an update during init without the application's ack
    let tx = |init: std::ops::Range<usize>, ack: std::ops::Range<usize>, ups: &[usize]| {
        let mut s = plain(60);
        for i in init {
            s[i].tx_init[0] = true;
        }
        for i in ack {
            s[i].tx_ack[0] = true;
        }
        for &i in ups {
            s[i].tx_update[0] = true;
            s[i].tx_cnt[0] = 1;
        }
        run(&s, cfg0())
    };
    assert_eq!(cyc(&tx(10..15, 30..30, &[12]), "RT-CR-07"), vec![13]);
    assert!(cyc(&tx(10..15, 12..15, &[12]), "RT-CR-07").is_empty());
    assert!(cyc(&tx(10..15, 11..15, &[12]), "RT-CR-07").is_empty());
    // the ack was in the cycle before (without init: its own rule), then init and an update
    let mut s = plain(60);
    s[50].tx_ack[0] = true;
    s[51].tx_init[0] = true;
    s[51].tx_update[0] = true;
    s[51].tx_cnt[0] = 1;
    let c = run(&s, cfg0());
    assert!(cyc(&c, "RT-CR-07").is_empty());
    assert_eq!(cyc(&c, "RT-CR-09"), vec![51]);
    // init_o falls at least three cycles after the last update
    for (u, bad) in [(11usize, false), (12, false), (13, true), (14, true)] {
        let c = tx(10..15, 11..15, &[u]);
        assert_eq!(cyc(&c, "RT-CR-08"), if bad { vec![16] } else { vec![] }, "update at {u}");
    }
}

/// RT-CR-10: a TLP sent with a finite counter beyond its grant plus the slack, per counter and per slack index.
#[test]
fn cr10_overdrawn_counters() {
    // grants: 36 header credits, 30 data credits per counter
    let scene = |k: usize, n: usize| {
        let (mut s, mut cfg) = baseline();
        for x in s.iter_mut() {
            x.tx = rtile_axis::Cycle::idle(M);
        }
        for (i, x) in s.iter_mut().enumerate().take(26).skip(14) {
            for c in 3..6 {
                x.tx_update[c] = i < 16;
            }
        }
        cfg.credit_slack = [2, 3];
        let t = match k {
            0 => msg_tlp(),
            1 => mrd(0x1000, 1, 1),
            2 => Tlp { hdr: vec![dw0(0, 0b01010, 0), 0, 0], ..Default::default() },
            3 => mwr(0x2000, 4),
            4 => Tlp { hdr: vec![dw0(2, 0b00010, 1), 0x0f, 0x4000], data: vec![0], ..Default::default() },
            _ => cpld(1, 4),
        };
        let mut at = 100;
        for j in 0..n {
            let mut t = t.clone();
            if k == 1 {
                t = mrd(0x1000, 1, (j % 200) as u8);
            }
            at = place_tx(&mut s, at, &t);
        }
        run(&s, cfg)
    };
    for k in 0..6usize {
        let (grant, slack) = if k < 3 { (36usize, 2usize) } else { (30, 3) };
        let ok = scene(k, grant + slack);
        assert!(cyc(&ok, "RT-CR-10").is_empty(), "counter {k} at grant + slack");
        let bad = scene(k, grant + slack + 1);
        assert_eq!(cyc_msg(&bad, "RT-CR-10", &format!("counters [{k}] overdrawn")).len(), 1, "counter {k} one beyond");
    }
}

// ---------------------------------------------------------------- RT-FL

#[test]
fn fl02_fl03_fl04_pf_flr_pulses() {
    let run_flr = |rcvd: std::ops::Range<usize>, done: std::ops::Range<usize>| {
        let mut s = plain(200);
        for x in s[rcvd].iter_mut() {
            x.flr_rcvd = 1;
        }
        for x in s[done].iter_mut() {
            x.flr_completed = 1;
        }
        run(&s, cfg0())
    };
    // the notification is a pulse of at most flr_pulse_max (8) cycles
    assert!(cyc(&run_flr(100..108, 101..102), "RT-FL-02").is_empty());
    assert_eq!(cyc(&run_flr(100..109, 101..102), "RT-FL-02"), vec![109]);
    // the completion is a pulse of at most 2 cycles
    assert!(cyc(&run_flr(100..105, 101..103), "RT-FL-03").is_empty());
    assert_eq!(cyc(&run_flr(100..105, 101..104), "RT-FL-03"), vec![104]);
    assert_eq!(cyc(&run_flr(100..105, 101..105), "RT-FL-03"), vec![104, 105]);
    // a completion without a pending FLR: once, at its first cycle
    assert_eq!(cyc(&run_flr(0..0, 101..103), "RT-FL-04"), vec![102]);
    // a completion of a pending FLR, two cycles long: no report
    assert!(cyc(&run_flr(100..105, 101..103), "RT-FL-04").is_empty());
    assert!(cyc(&run_flr(100..105, 101..102), "RT-FL-04").is_empty());
}

#[test]
fn fl05_fl07_vf_flr_pulses() {
    let pulse = |pf: u8, vf: u16, cycles: usize| {
        let (mut s, mut cfg) = (plain(200), cfg0());
        sriov(&mut s, &mut cfg);
        for x in s[100..100 + cycles].iter_mut() {
            x.flr_rcvd_vf = true;
            x.flr_rcvd_pf_num = pf;
            x.flr_rcvd_vf_num = vf;
        }
        run(&s, cfg)
    };
    let c = pulse(0, 0, 8);
    assert!(cyc(&c, "RT-FL-05").is_empty());
    let c = pulse(0, 0, 9);
    assert_eq!(cyc_msg(&c, "RT-FL-05", "more than"), vec![109]);
    assert!(cyc(&pulse(0, 3, 1), "RT-FL-05").is_empty());
    for (pf, vf) in [(0u8, 4u16), (0, 5), (1, 0), (7, 0), (8, 0), (9, 0), (200, 1)] {
        let c = pulse(pf, vf, 1);
        assert_eq!(cyc_msg(&c, "RT-FL-05", "does not exist"), vec![101], "PF {pf} VF {vf}");
    }
    // completion pulses
    let done = |cycles: usize, pending: bool| {
        let (mut s, mut cfg) = (plain(200), cfg0());
        sriov(&mut s, &mut cfg);
        if pending {
            s[100].flr_rcvd_vf = true;
        }
        for x in s[110..110 + cycles].iter_mut() {
            x.flr_completed_vf = true;
        }
        run(&s, cfg)
    };
    assert!(cyc(&done(1, true), "RT-FL-07").is_empty());
    assert!(cyc(&done(2, true), "RT-FL-07").is_empty());
    assert_eq!(cyc_msg(&done(3, true), "RT-FL-07", "more than"), vec![113]);
    assert_eq!(cyc_msg(&done(1, false), "RT-FL-07", "no FLR of that VF is pending"), vec![111]);
    assert_eq!(cyc_msg(&done(2, false), "RT-FL-07", "no FLR of that VF is pending"), vec![111]);
}

#[test]
fn fl08_traffic_for_a_function_in_flr() {
    let rx_after = |gap: usize, t: Tlp, discard: bool| {
        let (mut s, mut cfg) = (plain(400), cfg0());
        sriov(&mut s, &mut cfg);
        cfg.flr_discard = discard;
        s[100].flr_rcvd_vf = true;
        let mut t = t;
        t.vf_active = true;
        t.vf_num = 0;
        rx_one(&mut s, 100 + gap, &t);
        cyc(&run(&s, cfg), "RT-FL-08")
    };
    assert_eq!(rx_after(65, mwr(0xA000, 1), true).len(), 1);
    assert!(rx_after(64, mwr(0xA000, 1), true).is_empty());
    assert!(rx_after(65, mwr(0xA000, 1), false).is_empty());
    assert!(rx_after(100, msg_tlp(), true).is_empty());
    assert_eq!(rx_after(100, mwr(0xA000, 1), true).len(), 1);
}

// ---------------------------------------------------------------- RT-FR

fn tx_cycles(s: &mut [Sample], at: usize, segs: Vec<(usize, Seg)>) {
    for (k, g) in segs {
        s[at].tx.0[k] = g;
    }
}

fn rx_cycles(s: &mut [Sample], at: usize, segs: Vec<(usize, Seg)>) {
    for (k, g) in segs {
        s[at].rx.0[k] = g;
    }
}

#[test]
fn fr01_sop_while_open_and_finish() {
    let t = mwr(0x4000, 16);
    let sl = tlp_slots(&t);
    let mut first = sl[0].clone();
    first.eop = false;
    let mut s = plain(200);
    tx_cycles(&mut s, 100, vec![(0, first.clone())]);
    tx_cycles(&mut s, 101, vec![(0, first.clone())]);
    let c = run(&s, cfg0());
    assert_eq!(cyc_msg(&c, "RT-FR-01", "while the previous TLP has not ended"), vec![102]);
    // the second TLP is left open at the end
    assert_eq!(cyc_msg(&c, "RT-FR-06", "never ended").len(), 1);
    // a clean pair
    let mut s = plain(200);
    place_tx(&mut s, 100, &t);
    place_tx(&mut s, 110, &t);
    let c = run(&s, cfg0());
    assert!(cyc(&c, "RT-FR-01").is_empty());
    assert!(cyc_msg(&c, "RT-FR-06", "never ended").is_empty());
}

#[test]
fn fr05_prefix_is_fmt_100() {
    for (p, bad) in [(0x8000_0000u32, false), (0x9000_0001, false), (0x9fff_ffff, false), (0xA000_0000, true), (0x1234_5678, true), (0x4000_0000, true), (0xC000_0000, true), (0x7fff_ffff, true)] {
        let mut t = mwr(0x4000, 1);
        t.prfx = p;
        let mut s = plain(200);
        place_tx(&mut s, 100, &t);
        let c = run(&s, cfg0());
        assert_eq!(cyc(&c, "RT-FR-05"), if bad { vec![101] } else { vec![] }, "prefix {p:#x}");
    }
}

#[test]
fn fr06_data_valid_accounting() {
    // dvalid for a TLP without data
    let mut g = tlp_slots(&mrd(0x1000, 4, 1)).remove(0);
    g.dvalid = true;
    let mut s = plain(200);
    tx_cycles(&mut s, 100, vec![(0, g)]);
    assert_eq!(cyc_msg(&run(&s, cfg0()), "RT-FR-06", "dvalid for a TLP without data"), vec![101]);
    // the sop slot of a TLP with data without dvalid
    let mut g = tlp_slots(&mwr(0x4000, 4)).remove(0);
    g.dvalid = false;
    let mut s = plain(200);
    tx_cycles(&mut s, 100, vec![(0, g)]);
    assert_eq!(cyc_msg(&run(&s, cfg0()), "RT-FR-06", "has no dvalid"), vec![101]);
    // RX: the valid DWs of the last slot follow `empty` (low three bits), for every length; TX: the Length field (empty is not used)
    for len in 1..=40usize {
        let t = mwr(0xA000, len);
        let mut s = plain(300);
        rx_one(&mut s, 100, &t);
        let c = run(&s, cfg0());
        assert!(cyc(&c, "RT-FR-06").is_empty() && cyc(&c, "RT-FR-07").is_empty(), "RX len {len}: {:?}", c.violations());
        let mut s = plain(300);
        place_tx(&mut s, 100, &t);
        let c = run(&s, cfg0());
        assert!(cyc(&c, "RT-FR-06").is_empty(), "TX len {len}");
        // TX with a junk empty in the last slot
        let mut sl = tlp_slots(&t);
        let n = sl.len();
        sl[n - 1].empty = 0;
        let mut s = plain(300);
        for (k, g) in sl.into_iter().enumerate() {
            s[100 + k / 4].tx.0[k % 4] = g;
        }
        assert!(cyc(&run(&s, cfg0()), "RT-FR-06").is_empty(), "TX len {len} with empty 0");
    }
    // RX with an `empty` that disagrees with the Length field: nine DWs claiming eight valid in the last slot
    let t = mwr(0xA000, 9);
    let mut sl = tlp_slots(&t);
    sl[1].empty = 0;
    let mut s = plain(300);
    rx_cycles(&mut s, 100, vec![(0, sl[0].clone()), (1, sl[1].clone())]);
    let c = run(&s, cfg0());
    assert_eq!(cyc_msg(&c, "RT-FR-06", "16 data DWs for Length 9"), vec![101]);
    // an `empty` of 8 + n: only the low three bits count
    let mut sl = tlp_slots(&t);
    sl[1].empty |= 8;
    let mut s = plain(300);
    rx_cycles(&mut s, 100, vec![(0, sl[0].clone()), (1, sl[1].clone())]);
    assert!(cyc(&run(&s, cfg0()), "RT-FR-06").is_empty());
    // a TLP that ends before its Length
    let t = mwr(0x4000, 16);
    let mut g = tlp_slots(&t).remove(0);
    g.eop = true;
    let mut s = plain(200);
    tx_cycles(&mut s, 100, vec![(0, g)]);
    assert_eq!(cyc_msg(&run(&s, cfg0()), "RT-FR-06", "ended with 8 of 16"), vec![101]);
    // the sop slot of a TLP with data and no dvalid carries no data: what the checker hands over holds none
    let t = mwr(0x4000, 4);
    let mut g = tlp_slots(&t).remove(0);
    g.dvalid = false;
    let mut s = plain(200);
    tx_cycles(&mut s, 100, vec![(0, g)]);
    let mut c = Checker::new(cfg0());
    let mut done = Vec::new();
    for x in &s {
        c.edge(x);
        done.extend(c.tx_done.iter().cloned());
    }
    assert_eq!(cyc_msg(&c, "RT-FR-06", "has no dvalid"), vec![101]);
    assert_eq!(done.len(), 1);
    assert!(done[0].data.is_empty());
    // all the data sent but no eop, for a Length of eight and of one
    for len in [8usize, 1, 5] {
        let t = mwr(0x4000, len);
        let mut g = tlp_slots(&t).remove(0);
        g.eop = false;
        let mut s = plain(200);
        tx_cycles(&mut s, 100, vec![(0, g)]);
        assert_eq!(cyc_msg(&run(&s, cfg0()), "RT-FR-06", "but eop is not asserted"), vec![101], "len {len}");
    }
    // not yet all: no report
    let t = mwr(0x4000, 16);
    let mut g = tlp_slots(&t).remove(0);
    g.eop = false;
    let mut s = plain(200);
    tx_cycles(&mut s, 100, vec![(0, g)]);
    assert!(cyc_msg(&run(&s, cfg0()), "RT-FR-06", "but eop is not asserted").is_empty());
}

#[test]
fn fr09_three_sop_per_rx_cycle() {
    for n in 1..=4usize {
        let mut s = plain(200);
        let segs: Vec<(usize, Seg)> = (0..n).map(|k| (k, tlp_slots(&mwr(0xA000, 1)).remove(0))).collect();
        rx_cycles(&mut s, 100, segs);
        let c = run(&s, cfg0());
        assert_eq!(cyc(&c, "RT-FR-09"), if n > 3 { vec![101] } else { vec![] }, "{n} sop");
    }
}

#[test]
fn fr10_idle_cycle_inside_a_tx_tlp() {
    // a 16-DW write: slot 0 in cycle 100 (segment 0), a gap in cycle 101, slot 1 in cycle 102 at segment 1
    let t = mwr(0x4000, 16);
    let sl = tlp_slots(&t);
    for (ready_from, bad) in [(99usize, true), (100, false), (98, true), (101, false), (97, true)] {
        let mut s = plain(200);
        for x in s[ready_from..].iter_mut() {
            x.tx_ready = true;
        }
        let mut first = sl[0].clone();
        first.eop = false;
        tx_cycles(&mut s, 100, vec![(0, first)]);
        tx_cycles(&mut s, 102, vec![(1, sl[1].clone())]);
        let c = run(&s, cfg0());
        // ready high in cycles ready_from..=101 (the gap): the gap sits in the (101 - ready_from + 1)-th ready cycle
        assert_eq!(bad, 101 - ready_from + 1 >= 3);
        assert_eq!(cyc_msg(&c, "RT-FR-10", "no valid segment between sop and eop").len(), usize::from(bad), "ready from {ready_from}");
    }
}

// ---------------------------------------------------------------- RT-ID

#[test]
fn id02_shared_low_bits_of_tags_of_both_kinds() {
    let tag = |t: u16| {
        let mut r = mrd(0x1000, 4, (t & 0xff) as u8);
        r.hdr[0] |= u32::from(t >> 9 & 1) << 23 | u32::from(t >> 8 & 1) << 19;
        r
    };
    let run2 = |a: u16, b: u16| {
        let (mut s, cfg) = baseline();
        for x in s.iter_mut() {
            x.cfg.ten_bit_tag_en = true;
        }
        place_tx(&mut s, 150, &tag(a));
        place_tx(&mut s, 160, &tag(b));
        let c = run(&s, cfg);
        cyc_msg(&c, "RT-ID-02", "shares its low 8 bits").len()
    };
    // 8-bit tag then 10-bit tag (and the reverse) with the same low byte: odd and even, at the 255 / 256 edge
    for low in [0x00u16, 0x01, 0x41, 0x7f, 0xfe, 0xff] {
        for wide in [0x100u16, 0x200, 0x300] {
            assert_eq!(run2(low, low | wide), 1, "{low:#x} then {:#x}", low | wide);
            assert_eq!(run2(low | wide, low), 1, "{:#x} then {low:#x}", low | wide);
        }
        // two wide tags or two narrow ones with the same low byte are not "the other kind"
        assert_eq!(run2(low | 0x100, low | 0x200), 0);
        // different low bytes
        assert_eq!(run2(low, (low ^ 1) | 0x100), 0);
    }
    // 255 is an 8-bit tag, 256 the first 10-bit tag
    assert_eq!(run2(0xff, 0x1ff), 1);
    assert_eq!(run2(0x00, 0x100), 1);
}

#[test]
fn id03_payload_and_read_request_sizes() {
    // RX payload against MPS 256 B (64 DWs)
    for (len, bad) in [(1usize, false), (64, false), (65, true), (80, true)] {
        let (mut s, cfg) = baseline();
        rx_one(&mut s, 250, &mwr(0xA000, len));
        let c = run(&s, cfg);
        assert_eq!(cyc_msg(&c, "RT-ID-03", "RX payload").len(), usize::from(bad), "RX {len} DW");
    }
    // TX read against the Max Read Request Size (512 B), and with no value reported the minimum 128 B
    for (mrrs, len, bad) in [(512usize, 128usize, false), (512, 129, true), (0, 32, false), (0, 33, true), (128, 32, false), (128, 33, true), (256, 64, false), (256, 65, true)] {
        let (mut s, cfg) = baseline();
        for x in s.iter_mut() {
            x.cfg.mrrs = mrrs;
        }
        place_tx(&mut s, 150, &mrd(0x1000, len, 9));
        let c = run(&s, cfg);
        assert_eq!(cyc_msg(&c, "RT-ID-03", "read request of").len(), usize::from(bad), "MRRS {mrrs} read of {len} DW");
    }
    // a locked read too, a write never
    let (mut s, cfg) = baseline();
    let mut t = mrd(0x1000, 129, 9);
    t.hdr[0] |= 1 << 24;
    place_tx(&mut s, 150, &t);
    assert_eq!(cyc_msg(&run(&s, cfg), "RT-ID-03", "read request of").len(), 1);
}

#[test]
fn id05_vf04_tag_matching_of_completions() {
    // a memory write whose address bits 15:8 equal the low byte of a wide tag in flight is not a completion
    let (mut s, cfg) = baseline();
    for x in s.iter_mut() {
        x.cfg.ten_bit_tag_en = true;
    }
    let mut r = mrd(0x1000, 4, 0x41);
    r.hdr[0] |= 1 << 19;
    place_tx(&mut s, 150, &r);
    rx_one(&mut s, 250, &mwr(0x4100, 1));
    let c = run(&s, cfg);
    assert!(cyc(&c, "RT-ID-05").is_empty());
    assert!(cyc(&c, "RT-VF-04").is_empty());
    // completions: T9 = bit 23, T8 = bit 19, the other DW0 bits are not tag bits
    for rq in 0..4u32 {
        for cp in 0..4u32 {
            for noise in [0u32, 1 << 18, 1 << 20, 1 << 22, 1 << 18 | 1 << 20 | 1 << 22] {
                let (mut s, cfg) = baseline();
                for x in s.iter_mut() {
                    x.cfg.ten_bit_tag_en = true;
                }
                let mut r = mrd(0x1000, 4, 0x41);
                r.hdr[0] |= (rq >> 1) << 23 | (rq & 1) << 19;
                place_tx(&mut s, 150, &r);
                let mut c = cpld(0x41, 4);
                c.hdr[0] |= (cp >> 1) << 23 | (cp & 1) << 19 | noise;
                rx_one(&mut s, 250, &c);
                let ck = run(&s, cfg);
                assert_eq!(cyc(&ck, "RT-ID-05").len(), usize::from(rq != cp), "request {rq:02b} completion {cp:02b} noise {noise:#x}");
            }
        }
    }
}

// ---------------------------------------------------------------- RT-IN

fn set_cfg(s: &mut [Sample], f: impl Fn(&mut rtile_axis::check::CfgSnap)) {
    for x in s.iter_mut() {
        f(&mut x.cfg);
    }
}

#[test]
fn in01_in02_legacy_interrupt_handshake() {
    let (mut s, cfg) = baseline();
    s[100].app_int = 1;
    for x in s[100..140].iter_mut() {
        x.app_int = 1;
    }
    s[139].app_int = 0; // the fall is a change too, long after the acknowledgement
    let c = run(&s, cfg);
    assert!(cyc(&c, "RT-IN-01").is_empty());
    // a change before app_int_ready_o acknowledged the last
    let (mut s, cfg) = baseline();
    for x in s[100..140].iter_mut() {
        x.app_int = 1;
        x.app_int_ready = 0;
    }
    s[105].app_int = 0;
    assert_eq!(cyc(&run(&s, cfg), "RT-IN-01").first().copied(), Some(106));
    // another function's acknowledgement does not count
    let (mut s, cfg) = baseline();
    for x in s[100..140].iter_mut() {
        x.app_int = 1;
        x.app_int_ready = 0xfe;
    }
    s[105].app_int = 0;
    assert_eq!(cyc(&run(&s, cfg), "RT-IN-01").first().copied(), Some(106));
    // legacy INTx while MSI is enabled: the rising edge only
    for (en, rise_bad) in [(false, false), (true, true)] {
        let (mut s, cfg) = baseline();
        set_cfg(&mut s, |c| c.msi_en = en);
        for x in s[100..140].iter_mut() {
            x.app_int = 1;
        }
        let c = run(&s, cfg);
        assert_eq!(cyc_msg(&c, "RT-IN-02", "legacy INTx"), if rise_bad { vec![101] } else { vec![] }, "MSI enabled {en}");
    }
}

fn msi_write(data: u32, hdr4: bool, hi: u32) -> Tlp {
    let mut t = mwr(0xFEE0_0000, 1);
    t.data = vec![data];
    if hdr4 {
        t.hdr = vec![dw0(3, 0, 1), 0x0f, hi, 0xFEE0_0000];
    }
    t
}

#[test]
fn in03_in04_in05_msi_write() {
    // data against the base data for every Multiple Message Enable
    for mme in 0..8u8 {
        for base in [0u16, 0x4000, 0x00ab, 0xffff] {
            let b = u32::from(base);
            let mask = (1u32 << mme) - 1;
            for (data, bad) in std::iter::once((b, false)).chain((0..18).map(|k| (b ^ (1 << k), ((1u32 << k) & 0xffff & !mask) != 0))) {
                let (mut s, cfg) = baseline();
                set_cfg(&mut s, |c| {
                    c.msi_en = true;
                    c.mme = mme;
                    c.msi_addr = 0xFEE0_0000;
                    c.msi_data = base;
                });
                place_tx(&mut s, 150, &msi_write(data, false, 0));
                let c = run(&s, cfg);
                assert_eq!(cyc(&c, "RT-IN-04"), if bad { vec![151] } else { vec![] }, "MME {mme} base {base:#x} data {data:#x}");
                assert!(cyc(&c, "RT-IN-03").is_empty());
                assert!(cyc(&c, "RT-IN-05").is_empty());
            }
        }
    }
    // the header length against the upper address: 3 DWs with upper 0, 4 DWs with upper != 0 (including upper 1, 2, 3)
    for hi in [0u32, 1, 2, 3, 0x8000_0000] {
        for hdr4 in [false, true] {
            let (mut s, cfg) = baseline();
            set_cfg(&mut s, |c| {
                c.msi_en = true;
                c.msi_addr = u64::from(hi) << 32 | 0xFEE0_0000;
            });
            let mut t = msi_write(0, hdr4, hi);
            if !hdr4 && hi != 0 {
                t.hdr = vec![dw0(2, 0, 1), 0x0f, 0xFEE0_0000];
            }
            place_tx(&mut s, 150, &t);
            let c = run(&s, cfg);
            // a 3-DW header names a 32-bit address: it matches the registers only when the upper address is 0
            let matches_regs = hdr4 || hi == 0;
            let want = matches_regs && ((hi == 0) != !hdr4);
            assert_eq!(cyc(&c, "RT-IN-03"), if want { vec![151] } else { vec![] }, "upper {hi:#x} 4-DW {hdr4}");
        }
    }
    // MSI not enabled
    let (mut s, cfg) = baseline();
    set_cfg(&mut s, |c| {
        c.msi_en = false;
        c.msi_addr = 0xFEE0_0000;
    });
    place_tx(&mut s, 150, &msi_write(0, false, 0));
    assert_eq!(cyc(&run(&s, cfg), "RT-IN-05"), vec![151]);
}

// ---------------------------------------------------------------- RT-RC

#[test]
fn rc_reconfig_handshake() {
    let run_rc = |f: &dyn Fn(&mut Vec<Sample>)| {
        let mut s = plain(60);
        f(&mut s);
        run(&s, cfg0())
    };
    // a read accepted at once, no waitrequest: nothing
    let c = run_rc(&|s| {
        s[10].rc_read = true;
        s[11].rc_valid = true;
    });
    assert!(cyc(&c, "RT-RC-01").is_empty() && cyc(&c, "RT-RC-02").is_empty() && cyc(&c, "RT-RC-03").is_empty());
    // waitrequest high while idle: not a dropped request
    let c = run_rc(&|s| {
        for x in s[10..20].iter_mut() {
            x.rc_wait = true;
        }
    });
    assert!(cyc(&c, "RT-RC-01").is_empty() && cyc(&c, "RT-RC-04").is_empty());
    // a read held while waitrequest is high, then dropped
    let c = run_rc(&|s| {
        for x in s[10..13].iter_mut() {
            x.rc_read = true;
            x.rc_wait = true;
        }
    });
    assert_eq!(cyc(&c, "RT-RC-01"), vec![14]);
    // a write dropped while waitrequest is high, one accepted and dropped, one held to its end
    let c = run_rc(&|s| {
        for x in s[10..13].iter_mut() {
            x.rc_write = true;
            x.rc_wait = true;
        }
    });
    assert_eq!(cyc(&c, "RT-RC-04"), vec![14]);
    let c = run_rc(&|s| {
        s[10].rc_write = true;
    });
    assert!(cyc(&c, "RT-RC-04").is_empty());
    // a second read before the data of the first
    let c = run_rc(&|s| {
        s[10].rc_read = true;
        s[11].rc_read = true;
    });
    assert_eq!(cyc(&c, "RT-RC-02"), vec![12]);
    let c = run_rc(&|s| {
        s[10].rc_read = true;
        s[11].rc_read = true;
        s[11].rc_valid = true;
    });
    assert!(cyc(&c, "RT-RC-02").is_empty());
    // data without a read
    let c = run_rc(&|s| {
        s[10].rc_valid = true;
    });
    assert_eq!(cyc(&c, "RT-RC-03"), vec![11]);
}

// ---------------------------------------------------------------- RT-RD, RT-RP, RT-VF

#[test]
fn rd01_valid_within_sixteen_cycles_of_ready_falling() {
    for n in [1usize, 15, 16, 17, 18] {
        let mut s = plain(200);
        for x in s[50..99].iter_mut() {
            x.tx_ready = true;
        }
        // ready is low in cycles of index 99..; the TLP is valid in the n-th low cycle
        place_tx(&mut s, 98 + n, &mwr(0x4000, 1));
        let c = run(&s, cfg0());
        assert_eq!(cyc(&c, "RT-RD-01"), if n > 16 { vec![(99 + n) as u64] } else { vec![] }, "valid in the {n}-th cycle without ready");
    }
}

#[test]
fn rp01_requester_id_is_zero_in_root_port_mode() {
    for (rp, id, bad) in [(true, 0u32, false), (true, 1, true), (true, 0x100, true), (true, 0xffff, true), (false, 1, false), (false, 0xffff, false)] {
        let mut s = plain(200);
        let mut t = mwr(0x4000, 1);
        t.hdr[1] |= id << 16;
        place_tx(&mut s, 100, &t);
        let mut cfg = cfg0();
        cfg.rp = rp;
        cfg.funcs = 8;
        cfg.sriov = true;
        let c = run(&s, cfg);
        assert_eq!(cyc(&c, "RT-RP-01"), if bad { vec![101] } else { vec![] }, "rp {rp} id {id:#x}");
    }
}

fn rp_run(base: u16, limit: u16, t: Tlp, sec: u8) -> Checker {
    let mut s = plain(200);
    for x in s.iter_mut() {
        x.rp_mem_base = base;
        x.rp_mem_limit = limit;
        x.rp_sec_bus = sec;
    }
    place_tx(&mut s, 100, &t);
    let mut cfg = cfg0();
    cfg.rp = true;
    run(&s, cfg)
}

#[test]
fn rp02_rp03_requests_of_other_types_and_window_edges() {
    let raw = |a: u32| Tlp { hdr: vec![dw0(2, 0, 1), 0x0f, a], data: vec![0], ..Default::default() };
    for (a, bad) in [(0x7fff_ffffu32, true), (0x8000_0000, false), (0x800f_fffc, false), (0x800f_ffff, false), (0x8010_0000, true)] {
        let c = rp_run(0x8000, 0x8000, raw(a), 0);
        assert_eq!(cyc(&c, "RT-RP-03"), if bad { vec![101] } else { vec![] }, "address {a:#x}");
    }
    for (b, l) in [(0x8001u16, 0x8001u16), (0x800f, 0x800f), (0x8011, 0x8011), (0x8000, 0x8001), (0x8000, 0x800f)] {
        let (base, limit) = (u32::from(b & 0xfff0) << 16, u32::from(l & 0xfff0) << 16 | 0xf_ffff);
        for a in [base.wrapping_sub(1), base, limit, limit.wrapping_add(1)] {
            let want_bad = a < base || a > limit;
            let c = rp_run(b, l, raw(a), 0);
            assert_eq!(cyc(&c, "RT-RP-03"), if want_bad { vec![101] } else { vec![] }, "base {b:#x} limit {l:#x} address {a:#x}");
        }
    }
    let t = Tlp { hdr: vec![dw0(3, 0, 1), 0x0f, 0x1, 0x0000_0000], data: vec![0], ..Default::default() };
    assert_eq!(cyc(&rp_run(0x8000, 0x8000, t, 0), "RT-RP-03"), vec![101]);
    let cfgreq = Tlp { hdr: vec![0b00100 << 24 | 1, 0x0f, 1 << 24], ..Default::default() };
    let c = rp_run(0x8000, 0x8000, cfgreq, 1);
    assert!(cyc(&c, "RT-RP-03").is_empty() && cyc(&c, "RT-RP-02").is_empty());
    let c = rp_run(0x8000, 0x8000, cpld(3, 1), 1);
    assert!(cyc(&c, "RT-RP-03").is_empty() && cyc(&c, "RT-RP-02").is_empty());
    let c = rp_run(0x8000, 0x8000, msg_tlp(), 1);
    assert!(cyc(&c, "RT-RP-03").is_empty() && cyc(&c, "RT-RP-02").is_empty());
}

#[test]
fn vf01_vf02_vf_of_a_tx_header() {
    for pf in 0..3u32 {
        for vf in 0..7u32 {
            let (mut s, mut cfg) = (plain(200), cfg0());
            sriov(&mut s, &mut cfg);
            cfg.funcs = 3;
            cfg.vfs[1] = 0;
            place_tx(&mut s, 100, &from_fn(mwr(0x4000, 1), pf, Some(vf)));
            let c = run(&s, cfg.clone());
            let (total, en) = (u32::from(cfg.vfs[pf as usize]), [2u32, 0, 0][pf as usize]);
            assert_eq!(cyc(&c, "RT-VF-01"), if vf >= total { vec![101] } else { vec![] }, "PF {pf} VF {vf}");
            assert_eq!(cyc(&c, "RT-VF-02"), if vf < total && vf >= en { vec![101] } else { vec![] }, "PF {pf} VF {vf}");
        }
    }
}

#[test]
fn vf03_function_of_an_rx_tlp() {
    for funcs in 0..=3u8 {
        for sriov in [false, true] {
            for f in 0..4u8 {
                for va in [false, true] {
                    for vn in 0..5u16 {
                        for msg in [false, true] {
                            let mut s = plain(200);
                            for x in s.iter_mut() {
                                x.vf_enabled = [2, 3, 0, 0, 0, 0, 0, 0];
                            }
                            let mut cfg = cfg0();
                            cfg.funcs = funcs;
                            cfg.sriov = sriov;
                            let mut t = if msg { msg_tlp() } else { mwr(0xA000, 1) };
                            t.func = f;
                            t.vf_active = va;
                            t.vf_num = vn;
                            rx_one(&mut s, 100, &t);
                            let c = run(&s, cfg);
                            let en = [2u16, 3, 0, 0][usize::from(f)];
                            let bad_pf = !msg && !va && f >= funcs.max(1);
                            let bad_vf = !msg && va && (!sriov || vn >= en);
                            let what = format!("funcs {funcs} sriov {sriov} f {f} va {va} vn {vn} msg {msg}");
                            assert_eq!(cyc_msg(&c, "RT-VF-03", "rx_st_pfnum_o"), if bad_pf { vec![101] } else { vec![] }, "{what}");
                            assert_eq!(cyc_msg(&c, "RT-VF-03", "rx_st_vfnum_o"), if bad_vf { vec![101] } else { vec![] }, "{what}");
                        }
                    }
                }
            }
        }
    }
}
