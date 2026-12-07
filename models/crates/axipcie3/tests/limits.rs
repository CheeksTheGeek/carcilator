// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! At-limit and just-over-limit tests of the rules that carry a numeric limit (the `limit` column of docs/ref/axipcie3/rules.md), every
//! violation checked to the picosecond. A rule's negative test is its fault in tests/faults.rs; these pin the boundaries of the monitor and the model.
use axipcie3::chk::{MPort, MonCfg, Monitor, Snap, Violation};
use axipcie3::master;
use axipcie3::msi;
use axipcie3::regs::{Cause, LinkInfo, Regs};
use axipcie3::resp;
use axipcie3::rules::Rule;
use axipcie3::xlate::{self, AxiBar};

const P: u64 = 4000;
const T0: u64 = 1_000_000;

fn cfg() -> MonCfg {
    MonCfg { data_bytes: 16, period_ps: P, apertures: vec![(0x4000_0000, 0x4000_ffff)] }
}

fn base() -> Snap {
    Snap { sys_rst_n: true, axi_aresetn: true, axi_ctl_aresetn: true, msi_vector_width: 2, ..Default::default() }
}

fn run(snaps: Vec<Snap>) -> Vec<Violation> {
    let mut m = Monitor::new(cfg());
    for (k, mut s) in snaps.into_iter().enumerate() {
        s.t_ps = T0 + P * k as u64;
        m.step(&s);
    }
    m.violations
}

fn only(v: &[Violation], rule: Rule, t: u64) {
    assert!(!v.is_empty() && v.iter().all(|x| x.rule == rule), "want only {rule:?}, got {v:?}");
    assert_eq!(v[0].t_ps, t, "wrong picosecond: {v:?}");
}

fn mw(addr: u64, len: u8, size: u8, burst: u8) -> Snap {
    Snap { m: MPort { aw_valid: true, aw_ready: true, aw_addr: addr, aw_len: len, aw_size: size, aw_burst: burst, ..Default::default() }, ..base() }
}

fn wbeat(strb: u64, last: bool) -> Snap {
    Snap { m: MPort { w_valid: true, w_ready: true, w_strb: strb, w_last: last, ..Default::default() }, ..base() }
}

// ---- A3-MST-3: a master burst ends at or before the 4 KB boundary
#[test]
fn mst_boundary_at_limit_and_over() {
    // 16 beats of 16 B from 0xF00 end exactly at 0x1000
    assert!(run(vec![mw(0x0f00, 15, 4, 1)]).is_empty());
    // one beat more
    only(&run(vec![mw(0x0f00, 16, 4, 1)]), Rule::MstBoundary, T0);
    // a 1 DW single beat (size 2) at the last DW of the page
    assert!(run(vec![mw(0x0ffc, 0, 2, 1)]).is_empty());
}

// ---- A3-MST-2: size equals the bus width; size 2 only on a single beat
#[test]
fn mst_size_limits() {
    assert!(run(vec![mw(0, 3, 4, 1)]).is_empty());
    only(&run(vec![mw(0, 3, 3, 1)]), Rule::MstSize, T0);
    assert!(run(vec![mw(0x8, 0, 2, 1)]).is_empty());
    only(&run(vec![mw(0x8, 1, 2, 1)]), Rule::MstSize, T0);
    only(&run(vec![mw(0x8, 0, 3, 1)]), Rule::MstSize, T0);
}

// ---- A3-MST-1: INCR only
#[test]
fn mst_burst_types() {
    assert!(run(vec![mw(0, 0, 4, 1)]).is_empty());
    for b in [0u8, 2, 3] {
        only(&run(vec![mw(0, 0, 4, b)]), Rule::MstBurst, T0);
    }
}

// ---- A3-MST-4: contiguous strobes from the first to the last byte enable
#[test]
fn mst_strobe_runs() {
    // a three-beat burst: first beat the upper 12 lanes, middle full, last the lower 4
    let ok = vec![wbeat(0xfff0, false), wbeat(0xffff, false), wbeat(0x000f, true)];
    assert!(run(ok).is_empty());
    only(&run(vec![wbeat(0xfff0, false), wbeat(0xfffe, false), wbeat(0x000f, true)]), Rule::MstStrobe, T0 + P);
    only(&run(vec![wbeat(0xfff0, false), wbeat(0xffff, false), wbeat(0x0017, true)]), Rule::MstStrobe, T0 + 2 * P);
    only(&run(vec![wbeat(0xff70, false), wbeat(0xffff, false), wbeat(0x000f, true)]), Rule::MstStrobe, T0);
    // a single beat: one run anywhere, a hole is not allowed, and no byte at all is not a write
    assert!(run(vec![wbeat(0x00f0, true)]).is_empty());
    only(&run(vec![wbeat(0x0ff1, true)]), Rule::MstStrobe, T0);
    only(&run(vec![wbeat(0, true)]), Rule::MstStrobe, T0);
}

// ---- A3-CLK-1: the period is exact, +-1 ps is a violation
#[test]
fn clk_period_to_the_picosecond() {
    let mut m = Monitor::new(cfg());
    for (k, t) in [T0, T0 + P, T0 + 2 * P].iter().enumerate() {
        let _ = k;
        m.step(&Snap { t_ps: *t, ..base() });
    }
    assert!(m.violations.is_empty());
    for d in [-1i64, 1] {
        let mut m = Monitor::new(cfg());
        m.step(&Snap { t_ps: T0, ..base() });
        let t = (T0 as i64 + P as i64 + d) as u64;
        m.step(&Snap { t_ps: t, ..base() });
        only(&m.violations, Rule::ClkPeriod, t);
    }
}

// ---- A3-RST-1: axi_ctl_aresetn is first sampled high at the third edge after the first edge that samples sys_rst_n high (counted 0, 1, 2, 3)
#[test]
fn reset_two_cycles() {
    let mk = |rise: usize| -> Vec<Snap> {
        (0..8).map(|k| Snap { sys_rst_n: k >= 1, axi_ctl_aresetn: k > rise, axi_aresetn: false, ..base() }).collect()
    };
    assert!(run(mk(3)).is_empty());
    only(&run(mk(2)), Rule::RstCtl, T0 + 3 * P);
    only(&run(mk(4)), Rule::RstCtl, T0 + 4 * P);
}

// ---- A3-MSI-1/2/4: one-cycle request, vector below 2^width, one grant per request
fn msi(req: &[bool], vec: u8, grants: &[bool]) -> Vec<Snap> {
    (0..req.len().max(grants.len()))
        .map(|k| Snap { msi_enable: true, intx_msi_request: req.get(k).copied().unwrap_or(false), msi_vector_num: vec, intx_msi_grant: grants.get(k).copied().unwrap_or(false), ..base() })
        .collect()
}

#[test]
fn msi_limits() {
    assert!(run(msi(&[false, true, false, false], 3, &[false, false, false, true])).is_empty());
    only(&run(msi(&[false, true, true, false], 3, &[false, false, false, true])), Rule::MsiPulse, T0 + 2 * P);
    // width 2 = 4 vectors: vector 3 is the last, vector 4 is beyond
    only(&run(msi(&[false, true, false], 4, &[false, false, true])), Rule::MsiVector, T0 + P);
    // a grant with no request
    only(&run(msi(&[false, false, false], 0, &[false, true, false])), Rule::MsiGrant, T0 + P);
    // two grants for one request
    only(&run(msi(&[false, true, false, false], 0, &[false, false, true, true])), Rule::MsiGrant, T0 + 3 * P);
}

#[test]
fn msi_width_encoding() {
    for (v, w) in [(1u32, 0u8), (2, 1), (4, 2), (8, 3), (16, 4), (32, 5)] {
        assert_eq!(msi::vector_width(v), w);
    }
}

// ---- A3-TRN-1/2/3: aperture 4 KB at the limit, translation low bits, 48 bits
#[test]
fn translation_limits() {
    let w = |size: u64, to: u64| AxiBar { base: 0x1000_0000, high: 0x1000_0000 + size - 1, to_pcie: to };
    assert!(xlate::check_window(&w(4096, 0x2000), 48).is_empty());
    assert_eq!(xlate::check_window(&w(2048, 0), 48), [Rule::TrnAperture]);
    assert_eq!(xlate::check_window(&w(4096 + 4096, 0), 48), []);
    assert_eq!(xlate::check_window(&w(4096 * 3, 0), 48), [Rule::TrnAperture]);
    assert_eq!(xlate::check_window(&w(4096, 0x2fff), 48), [Rule::TrnAlign]);
    assert_eq!(xlate::check_window(&w(4096, 0x2800), 48), [Rule::TrnAlign]);
    assert!(xlate::check_window(&w(1 << 20, 0x10_0000), 48).is_empty());
    assert_eq!(xlate::check_window(&w(1 << 20, 0x08_0000), 48), [Rule::TrnAlign]);
    assert!(xlate::check_window(&w(4096, 0), 48).is_empty());
    assert_eq!(xlate::check_window(&w(4096, 0), 49), [Rule::TrnWidth]);
    let top = AxiBar { base: (1 << 48) - 4096, high: (1 << 48) - 1, to_pcie: 0 };
    assert!(xlate::check_window(&top, 48).is_empty());
    let over = AxiBar { base: 1 << 48, high: (1 << 48) + 4095, to_pcie: 0 };
    assert_eq!(xlate::check_window(&over, 48), [Rule::TrnWidth]);
}

// ---- A3-SLV-7: the slave split at MPS / MRRS and 4 KB
#[test]
fn slave_split_limits() {
    assert_eq!(resp::slave_split(0, 256, 256), [(0, 256)]);
    assert_eq!(resp::slave_split(0, 257, 256), [(0, 256), (256, 1)]);
    assert_eq!(resp::slave_split(0xf80, 256, 256), [(0xf80, 128), (0x1000, 128)]);
    assert_eq!(resp::slave_split(0xfff, 2, 4096), [(0xfff, 1), (0x1000, 1)]);
    assert_eq!(resp::slave_split(0, 4096, 4096), [(0, 4096)]);
}

// ---- A3-MST-9: completions of at most MPS ending on RCB
#[test]
fn completion_split_limits() {
    assert_eq!(resp::completion_split(0, 16, 256, 64), [16]);
    assert_eq!(resp::completion_split(0, 17, 256, 64), [16, 1]);
    assert_eq!(resp::completion_split(0x20, 16, 256, 64), [8, 8]);
    assert_eq!(resp::completion_split(0, 64, 128, 64), [16, 16, 16, 16]);
    assert_eq!(resp::completion_split(0, 64, 256, 128), [32, 32]);
}

// ---- A3-MST-8: Length 1 with both byte enables 0 only
#[test]
fn zero_length_limits() {
    assert!(resp::zero_length(1, 0, 0));
    assert!(!resp::zero_length(1, 1, 0));
    assert!(!resp::zero_length(2, 0, 0));
    assert!(!resp::zero_length(1, 0xf, 0));
}

// ---- A3-MST-2 / master planner: 1 DW is one narrow beat; everything else full width, split at 4 KB, 256 beats
#[test]
fn master_plan_limits() {
    let b = master::plan(0x0ffc, true, 1, 0xf, 0, &[1], 16);
    assert_eq!((b.len(), b[0].len, b[0].size), (1, 0, 2));
    let b = master::plan(0x0fc0, false, 32, 0xf, 0xf, &[], 16);
    assert_eq!(b.iter().map(|x| (x.addr, u32::from(x.len) + 1)).collect::<Vec<_>>(), [(0x0fc0, 4), (0x1000, 4)]);
    // the longest burst: 256 beats of 16 B = exactly one 4 KB page
    let b = master::plan(0x2000, false, 1024, 0xf, 0xf, &[], 16);
    assert_eq!((b.len(), b[0].len), (1, 255));
}

// ---- A3-REG-4 / A3-REG-3 masks to the bit
#[test]
fn register_bits() {
    let hdr = |_| 0;
    let link = LinkInfo { up: true, speed: 3, width: 4, ..Default::default() };
    for bit in 0..32 {
        let mut r = Regs::new(true, true, vec![]);
        r.write(0x13c, 1 << bit);
        let want = if matches!(bit, 0 | 3 | 20 | 21 | 23 | 24 | 25 | 26 | 27) { 1u32 << bit } else { 0 };
        assert_eq!(r.read(0x13c, link, &hdr), want, "mask bit {bit}");
        let mut r = Regs::new(true, true, vec![]);
        r.decode = 1 << bit;
        assert_eq!(r.read(0x138, link, &hdr), want, "decode bit {bit}");
    }
    let mut r = Regs::new(true, true, vec![]);
    for c in [Cause::LinkDown, Cause::SlvIb] {
        r.raise(c);
    }
    r.write(0x138, 1 << 25);
    assert_eq!(r.read(0x138, link, &hdr), 1);
}

// ---- A3-SLV-8: eight outstanding reads
#[test]
fn outstanding_reads() {
    assert_eq!(resp::max_outstanding_reads(), 8);
}
