// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! At-limit and cycle-exact tests of the GTS checker: every constant of a rule pinned from both sides (the last good value passes, the first bad one fires exactly its rule).

mod common;
use common::*;
use gts_axis::check::{csr_in_map, CSR_RANGES, FLR_DISCARD_GRACE};
use gts_axis::Side;

fn only(s: &[gts_axis::check::Sample], cfg: gts_axis::check::CheckCfg, rule: &str) -> bool {
    let c = run(s, cfg);
    let r: std::collections::BTreeSet<&str> = c.violations().iter().map(|v| v.rule).collect();
    assert!(r.is_empty() || (r.len() == 1 && r.contains(rule)), "{r:?}");
    !r.is_empty()
}

/// GT-AX-03 / 04: a header-only TLP of 31, 32 and 33 bytes.
#[test]
fn tlp_length_limits() {
    for (bytes, want) in [(15usize, Some("GT-AX-03")), (31, Some("GT-AX-03")), (32, None), (33, Some("GT-AX-04")), (36, Some("GT-AX-04"))] {
        let (mut s, cfg) = baseline();
        place(&mut s, 200, false, &mrd(0x4000, 1, 9), &Side::default());
        s[200].tx.beat.tkeep = (1u64 << bytes) - 1;
        let c = run(&s, cfg);
        let r: Vec<&str> = c.violations().iter().map(|v| v.rule).collect();
        assert_eq!(r.first().copied(), want, "{bytes} bytes: {r:?}");
        assert!(r.len() <= 1, "{bytes} bytes: {r:?}");
    }
}

/// GT-AX-04 with TD: the digest DW is one more word.
#[test]
fn digest_adds_a_dw() {
    for (extra, bad) in [(0usize, false), (4, false), (8, true)] {
        let (mut s, cfg) = baseline();
        let mut t = mrd(0x4000, 1, 9);
        t.hdr[0] |= 1 << 15;
        place(&mut s, 200, false, &t, &Side::default());
        s[200].tx.beat.tkeep = (1u64 << (32 + extra)) - 1;
        assert_eq!(only(&s, cfg, "GT-AX-04"), bad, "{extra} bytes after the header");
    }
}

/// GT-AX-02: a full beat with a missing last byte of a non-last beat, and the contiguous partial beat.
#[test]
fn tkeep_shapes() {
    for (keep, bad) in [(u64::MAX, false), (u64::MAX >> 1, true), ((1u64 << 40) - 1, true), (0b1011, true), (0, true)] {
        let (mut s, cfg) = baseline();
        // a 100-byte stream: 2 beats; the first must be full
        place(&mut s, 200, false, &mwr(0x4000, 17), &Side::default());
        s[200].tx.beat.tkeep = keep;
        let c = run(&s, cfg);
        let two = c.violations().iter().any(|v| v.rule == "GT-AX-02");
        assert_eq!(two, bad, "first-beat tkeep {keep:#x}");
    }
}

/// GT-CS-01: the edges of every range of Tbl 89.
#[test]
fn csr_map_edges() {
    for &(lo, hi) in CSR_RANGES {
        assert!(csr_in_map(lo) && csr_in_map(hi), "{lo:#x}..{hi:#x}");
        assert!(!csr_in_map(hi + 1) || CSR_RANGES.iter().any(|&(l, _)| l == hi + 1), "{:#x}", hi + 1);
        assert!(lo == 0 || !csr_in_map(lo - 1) || CSR_RANGES.iter().any(|&(_, h)| h == lo - 1), "{:#x}", lo - 1);
    }
    for (addr, resp, rdata, bad) in [(0x8_3fffu32, 0u8, 0u32, false), (0x8_4000, 3, 0, false), (0x8_4000, 0, 0, true), (0x8_4000, 3, 1, true), (0x8_3fff, 3, 0, true), (0x0_0c00, 3, 0, false), (0x1_414c, 0, 5, false)] {
        let (mut s, cfg) = baseline();
        s[150].csr.araddr = addr;
        s[152].csr.rresp = resp;
        s[152].csr.rdata = rdata;
        assert_eq!(only(&s, cfg, "GT-CS-01"), bad, "{addr:#x} resp {resp} data {rdata}");
    }
}

/// GT-FL-03: the FLR completion arrives `limit` cycles after the notification (good) or one later (late).
#[test]
fn flr_completion_limit() {
    for (delta, bad) in [(10u64, false), (11, true)] {
        let (mut s, mut cfg) = baseline();
        cfg.flr_limit = 10;
        s[100].flr_rcvd_valid = true;
        // the check runs at the start of the edge after the notification + limit: a completion at 100 + delta + 1 is late by one cycle when delta > limit
        let at = 100 + delta as usize;
        s[at].flr_cmpl_valid = true;
        s[at].flr_cmpl_ready = true;
        let c = run(&s, cfg);
        assert_eq!(c.violations().iter().any(|v| v.rule == "GT-FL-03"), bad, "completed {delta} cycles after");
    }
}

/// GT-FL-05: a TLP delivered at the grace limit and one cycle after it, for PF 0 in FLR.
#[test]
fn flr_discard_grace() {
    for (delta, bad) in [(FLR_DISCARD_GRACE, false), (FLR_DISCARD_GRACE + 1, true)] {
        let (mut s, cfg) = baseline();
        s[200].flr_rcvd_valid = true;
        place(&mut s, 200 + delta as usize, true, &mwr(0xA000, 1), &bar0());
        s[200 + delta as usize + 5].flr_cmpl_valid = true;
        s[200 + delta as usize + 5].flr_cmpl_ready = true;
        let mut cfg = cfg;
        cfg.flr_limit = 1000;
        assert_eq!(only(&s, cfg, "GT-FL-05"), bad, "TLP {delta} cycles after the notification");
    }
}

/// GT-CR-04: consumption beyond the limit, at the slack and one credit over it.
#[test]
fn credit_slack_edge() {
    // the baseline writes 1 DW at cycle 30 and 40 DW at cycle 40 (1 + 10 data credits): limit 2 + slack 9 is the last good value, slack 8 the first bad one
    for (slack, bad) in [(9u32, false), (8, true)] {
        let (mut s, mut cfg) = baseline();
        s[5].crdt_data = 4 << 16 | 0x2;
        cfg.credit_slack = [100, slack];
        assert_eq!(only(&s, cfg, "GT-CR-04"), bad, "slack {slack}");
    }
}

/// GT-CR-01: a limit that increases by 1 is reported, the same limit is not; a wrap is an increase.
#[test]
fn credit_update_direction() {
    for (first, second, bad) in [(0x100u32, 0x101u32, false), (0x100, 0x100, true), (0xfff, 0x000, false), (0x101, 0x100, true)] {
        let (mut s, cfg) = baseline();
        s[2].crdt_data = first; // PH
        s[50].crdt_valid = true;
        s[50].crdt_data = second;
        assert_eq!(only(&s, cfg, "GT-CR-01"), bad, "{first:#x} then {second:#x}");
    }
}

/// GT-ST-01: linkup in every LTSSM state.
#[test]
fn linkup_states() {
    for st in 0..=255u8 {
        let (mut s, cfg) = baseline();
        s[100].ltssm = st;
        let bad = !matches!(st, 0x0d..=0x12 | 0x20..=0x23);
        assert_eq!(only(&s, cfg, "GT-ST-01"), bad, "ltssm {st:#04x}");
    }
}

/// GT-ID-03: payload at Max Payload Size and one DW above.
#[test]
fn mps_edge() {
    for (dws, bad) in [(32usize, false), (33, true)] {
        let (mut s, cfg) = baseline();
        for x in s.iter_mut() {
            x.mps = Some(128);
        }
        // the baseline's own 40-DW write is above 128 B: move the check to a configuration without it by leaving MPS at 256 until the test's write
        for x in s[..150].iter_mut() {
            x.mps = Some(256);
        }
        place(&mut s, 200, false, &mwr(0x4000, dws), &Side::default());
        assert_eq!(only(&s, cfg, "GT-ID-03"), bad, "{dws} DW at MPS 128");
    }
}

/// GT-RX-01: every BAR number.
#[test]
fn bar_numbers() {
    for bar in 0..16u8 {
        let (mut s, mut cfg) = baseline();
        cfg.bars = 0b1010_0001; // BAR0, BAR5, Expansion ROM
        place(&mut s, 200, true, &mwr(0xA000, 1), &Side { bar, ..Default::default() });
        let bad = !matches!(bar, 0 | 5 | 7);
        assert_eq!(only(&s, cfg, "GT-RX-01"), bad, "BAR number {bar}");
    }
}

/// GT-FL-01: PF and VF numbers.
#[test]
fn flr_notification_fields() {
    for (data, bad) in [(0u32, false), (1, true), (1 << 15, true), (1 << 14 | 3, true)] {
        let (mut s, cfg) = baseline();
        s[100].flr_rcvd_valid = true;
        s[100].flr_rcvd_data = data;
        s[110].flr_cmpl_valid = true;
        s[110].flr_cmpl_ready = true;
        s[110].flr_cmpl_data = data & 0x7fff;
        let c = run(&s, cfg);
        assert_eq!(c.violations().iter().any(|v| v.rule == "GT-FL-01"), bad, "tdata {data:#x}");
    }
}

// ---- written after the mutation run (docs/ref/gts/mutation-report.md): the decode constants of the sideband, FLR, CSR, shadow and reset rules

use gts_axis::check::{CheckCfg, Sample};

fn rules(s: &[Sample], cfg: CheckCfg) -> std::collections::BTreeSet<&'static str> {
    run(s, cfg).violations().iter().map(|v| v.rule).collect()
}

fn mrd_lk(n: usize) -> gts_axis::Tlp {
    let mut t = mrd(0x4000, n, 3);
    t.hdr[0] = dw0(0, 1, n);
    t
}

/// GT-ID-03: a read request at Max Read Request Size and one DW above it, for MRd and MRdLk; none while the function is in FLR (its Device Control was reset).
#[test]
fn mrrs_edge() {
    for (ty_lk, dws, bad) in [(false, 32usize, false), (false, 33, true), (true, 32, false), (true, 33, true)] {
        let (mut s, cfg) = baseline();
        for x in s[150..].iter_mut() {
            x.mrrs = Some(128);
        }
        place(&mut s, 200, false, &if ty_lk { mrd_lk(dws) } else { mrd(0x4000, dws, 3) }, &Side::default());
        assert_eq!(fired(&run(&s, cfg), "GT-ID-03"), bad, "{dws} DW lk {ty_lk}");
    }
    let (mut s, cfg) = baseline();
    for x in s[150..].iter_mut() {
        x.mrrs = Some(128);
        x.mps = Some(128);
    }
    s[190].flr_rcvd_valid = true;
    place(&mut s, 200, false, &mrd(0x4000, 64, 3), &Side::default());
    place(&mut s, 210, false, &mwr(0x4000, 64), &Side::default());
    assert!(!fired(&run(&s, cfg), "GT-ID-03"), "in FLR");
}

/// GT-RX-01: BAR, function, VF and slot numbers each wrong alone.
#[test]
fn rx_sideband_matrix() {
    // (bar, pf, vf, vf_active, slot, bad)
    for (bar, pf, vf, act, slot, bad) in [
        (0u8, 0u8, 0u16, false, 0u8, false), (0, 1, 0, false, 0, false), (0, 2, 0, false, 0, true), (0, 0, 2, true, 0, false), (0, 0, 3, true, 0, true), (0, 1, 4, true, 0, false), (0, 1, 5, true, 0, true),
        (0, 0, 0, false, 1, true), (5, 0, 0, false, 0, false), (6, 0, 0, false, 0, true), (7, 0, 0, false, 0, false), (8, 0, 0, false, 0, true),
    ] {
        let (mut s, mut cfg) = baseline();
        cfg.funcs = 2;
        cfg.sriov = true;
        cfg.vfs = [3, 5, 0, 0, 0, 0, 0, 0];
        cfg.bars = 0xff;
        place(&mut s, 200, true, &mwr(0xA000, 1), &Side { bar, pf, vf, vf_active: act, slot, ..Default::default() });
        assert_eq!(fired(&run(&s, cfg), "GT-RX-01"), bad, "bar {bar} pf {pf} vf {vf} active {act} slot {slot}");
    }
    let (mut s, cfg) = baseline();
    place(&mut s, 200, true, &mwr(0xA000, 1), &Side { vf_active: true, ..Default::default() });
    assert!(fired(&run(&s, cfg), "GT-RX-01"), "a VF with SR-IOV off");
}

/// GT-ID-01: the TX header's function and VF numbers, at the last PF and the last VF.
#[test]
fn tx_sideband_matrix() {
    for (pf, vf, act, bad) in [(7u8, 0u16, false, false), (7, 2, true, false), (7, 3, true, true), (7, 49, true, true), (1, 0, false, false)] {
        let (mut s, mut cfg) = baseline();
        cfg.funcs = 8;
        cfg.sriov = true;
        cfg.vfs = [1, 1, 1, 1, 1, 1, 50, 3];
        place(&mut s, 200, false, &mwr(0x4000, 1), &Side { pf, vf, vf_active: act, ..Default::default() });
        assert_eq!(fired(&run(&s, cfg), "GT-ID-01"), bad, "pf {pf} vf {vf} active {act}");
    }
    for (pf, bad) in [(1u8, false), (2, true)] {
        let (mut s, mut cfg) = baseline();
        cfg.funcs = 2;
        place(&mut s, 200, false, &mwr(0x4000, 1), &Side { pf, ..Default::default() });
        assert_eq!(fired(&run(&s, cfg), "GT-ID-01"), bad, "pf {pf} of 2");
    }
    let (mut s, cfg) = baseline();
    place(&mut s, 200, false, &mwr(0x4000, 1), &Side { vf_active: true, ..Default::default() });
    assert!(fired(&run(&s, cfg), "GT-ID-01"), "a VF with SR-IOV off");
}

/// GT-CR-01: an increase of up to half the counter modulus (4096 for the header credits) is an increase, one more is a decrease.
#[test]
fn credit_half_modulus() {
    for (delta, bad) in [(2048u32, false), (2049, true), (1, false), (0, true)] {
        let (mut s, cfg) = baseline();
        s[50].crdt_valid = true;
        s[50].crdt_data = 0x100 + delta; // PH, last 0x100
        assert_eq!(fired(&run(&s, cfg), "GT-CR-01"), bad, "delta {delta}");
    }
}

fn flr_run(data: u32, funcs: u8, vfs: [u16; 8]) -> std::collections::BTreeSet<&'static str> {
    let (mut s, mut cfg) = baseline();
    cfg.funcs = funcs;
    cfg.sriov = true;
    cfg.vfs = vfs;
    s[100].flr_rcvd_valid = true;
    s[100].flr_rcvd_data = data;
    s[110].flr_cmpl_valid = true;
    s[110].flr_cmpl_ready = true;
    s[110].flr_cmpl_data = data & 0x7fff;
    rules(&s, cfg)
}

/// GT-FL-01 / 04: the notification and the completion decode the same way: PF in [2:0], VF in [13:3], VF-active at [14], bit 15 reserved; every field at its top value.
#[test]
fn flr_field_decode() {
    let vfs = [4, 4, 4, 4, 4, 4, 50, 2047];
    let d = |pf: u32, vf: u32, act: bool| pf | vf << 3 | u32::from(act) << 14;
    for (data, funcs, bad) in [
        (d(7, 2046, true), 8u8, false), (d(7, 2045, true), 8, false), (d(7, 2047, true), 8, true), (d(7, 0, false), 8, false), (d(6, 49, true), 8, false), (d(6, 50, true), 8, true), (d(7, 49, true), 8, false),
        (d(1, 3, true), 2, false), (d(1, 4, true), 2, true), (d(2, 0, false), 2, true), (d(1, 0, false), 2, false), (d(0, 0, false) | 1 << 15, 2, true),
    ] {
        let got = flr_run(data, funcs, vfs);
        if bad {
            assert!(got.contains("GT-FL-01"), "{data:#x}: {got:?}");
        } else {
            assert!(got.is_empty(), "{data:#x}: {got:?}");
        }
    }
    // a completion for another function than the one notified
    let (mut s, mut cfg) = baseline();
    cfg.funcs = 8;
    cfg.sriov = true;
    cfg.vfs = vfs;
    s[100].flr_rcvd_valid = true;
    s[100].flr_rcvd_data = d(7, 2046, true);
    s[110].flr_cmpl_valid = true;
    s[110].flr_cmpl_ready = true;
    s[110].flr_cmpl_data = d(7, 2045, true);
    assert!(rules(&s, cfg).contains("GT-FL-04"));
}

fn csr_read(s: &mut [Sample], at: usize, addr: u32, resp: u8, data: u32) {
    s[at].csr.arvalid = true;
    s[at].csr.arready = true;
    s[at].csr.araddr = addr;
    s[at + 2].csr.rvalid = true;
    s[at + 2].csr.rready = true;
    s[at + 2].csr.rresp = resp;
    s[at + 2].csr.rdata = data;
}

fn csr_write(s: &mut [Sample], at: usize, addr: u32, resp: u8) {
    s[at].csr.awvalid = true;
    s[at].csr.awready = true;
    s[at].csr.awaddr = addr;
    s[at + 2].csr.bvalid = true;
    s[at + 2].csr.bready = true;
    s[at + 2].csr.bresp = resp;
}

/// GT-CS-01 / 02 / 03 on the write channel and the held-response and request-hold cases of both channels.
#[test]
fn csr_handshake_cases() {
    // GT-CS-01, write: inside the map OKAY, beyond it DECERR
    for (addr, resp, bad) in [(0x8_0040u32, 0u8, false), (0x8_0040, 2, true), (0x8_0040, 3, true), (0x9_0000, 3, false), (0x9_0000, 0, true), (0x9_0000, 2, true)] {
        let (mut s, cfg) = baseline();
        csr_write(&mut s, 200, addr, resp);
        assert_eq!(only(&s, cfg, "GT-CS-01"), bad, "write {addr:#x} resp {resp}");
    }
    // GT-CS-01, read DECERR must carry zero data; OKAY any data
    for (addr, resp, data, bad) in [(0x9_0000u32, 3u8, 0u32, false), (0x9_0000, 3, 8, true), (0x9_0000, 0, 0, true), (0x8_0040, 0, 0x1234, false), (0x8_0040, 1, 0, true)] {
        let (mut s, cfg) = baseline();
        csr_read(&mut s, 200, addr, resp, data);
        assert_eq!(only(&s, cfg, "GT-CS-01"), bad, "read {addr:#x} resp {resp} data {data:#x}");
    }
    // GT-CS-02: the request is held until its ready: dropped, changed, or held unchanged (read and write)
    for write in [false, true] {
        for (drop, change, bad) in [(false, false, false), (true, false, true), (false, true, true)] {
            let (mut s, cfg) = baseline();
            let set = |s: &mut [Sample], at: usize, valid: bool, ready: bool, addr: u32| {
                if write {
                    s[at].csr.awvalid = valid;
                    s[at].csr.awready = ready;
                    s[at].csr.awaddr = addr;
                } else {
                    s[at].csr.arvalid = valid;
                    s[at].csr.arready = ready;
                    s[at].csr.araddr = addr;
                }
            };
            set(&mut s, 200, true, false, 0x8_0040);
            set(&mut s, 201, !drop, true, if change { 0x8_0044 } else { 0x8_0040 });
            assert_eq!(only(&s, cfg, "GT-CS-02"), bad, "write {write} drop {drop} change {change}");
        }
    }
    // a request that was accepted may be followed by a different one
    let (mut s, cfg) = baseline();
    for write in [false, true] {
        let (a, b) = (0x8_0040u32, 0x8_0044u32);
        if write {
            s[200].csr.awvalid = true;
            s[200].csr.awready = true;
            s[200].csr.awaddr = a;
            s[201].csr.awvalid = true;
            s[201].csr.awready = true;
            s[201].csr.awaddr = b;
        } else {
            s[200].csr.arvalid = true;
            s[200].csr.arready = true;
            s[200].csr.araddr = a;
            s[201].csr.arvalid = true;
            s[201].csr.arready = true;
            s[201].csr.araddr = b;
        }
    }
    assert!(!fired(&run(&s, cfg), "GT-CS-02"));
    // GT-CS-03: a response with no request; one held for two cycles and a response in the cycle of the request are fine; a second one is not
    for write in [false, true] {
        let (mut s, cfg) = baseline();
        if write {
            s[210].csr.bvalid = true;
            s[210].csr.bready = true;
        } else {
            s[210].csr.rvalid = true;
            s[210].csr.rready = true;
        }
        assert!(only(&s, cfg, "GT-CS-03"), "no request, write {write}");
        let (mut s, cfg) = baseline();
        if write {
            s[210].csr.awvalid = true;
            s[210].csr.awready = true;
            s[210].csr.awaddr = 0x8_0040;
            s[210].csr.bvalid = true;
            s[210].csr.bready = true;
        } else {
            s[210].csr.arvalid = true;
            s[210].csr.arready = true;
            s[210].csr.araddr = 0x8_0040;
            s[210].csr.rvalid = true;
            s[210].csr.rready = true;
            s[210].csr.rdata = 5;
        }
        assert!(!fired(&run(&s, cfg), "GT-CS-03"), "response in the cycle of the request, write {write}");
        let (mut s, cfg) = baseline();
        if write {
            s[210].csr.awvalid = true;
            s[210].csr.awready = true;
            s[210].csr.awaddr = 0x8_0040;
            for at in [212, 213] {
                s[at].csr.bvalid = true;
            }
            s[213].csr.bready = true;
        } else {
            s[210].csr.arvalid = true;
            s[210].csr.arready = true;
            s[210].csr.araddr = 0x8_0040;
            for at in [212, 213] {
                s[at].csr.rvalid = true;
                s[at].csr.rdata = 5;
            }
            s[213].csr.rready = true;
        }
        assert!(!fired(&run(&s, cfg.clone()), "GT-CS-03"), "response held, write {write}");
        if write {
            s[215].csr.bvalid = true;
            s[215].csr.bready = true;
        } else {
            s[215].csr.rvalid = true;
            s[215].csr.rready = true;
        }
        assert!(fired(&run(&s, cfg), "GT-CS-03"), "a second response, write {write}");
    }
}

/// GT-SH-01: the first update, an update of the monitored fields (bits 39:20), an update that changes only the function / reserved bits [19:0], one held a second cycle.
#[test]
fn shadow_update_cases() {
    // (first data, second data, cycle gap, bad)
    for (a, b, gap, bad) in [
        (0u64, 1 << 20, 10usize, false), (1 << 20, 0, 10, false), (1 << 39, 0, 10, false), (0, 1, 10, true), (1 << 20, 1 << 20 | 2, 10, true), (1 << 20, 1 << 21, 10, false), (0, 1 << 19, 10, true),
        (1 << 20, 2 << 20, 1, true), (1 << 20, 1 << 20, 1, true),
    ] {
        let (mut s, cfg) = baseline();
        s[60].shadow_valid = true;
        s[60].shadow_data = a;
        s[60 + gap].shadow_valid = true;
        s[60 + gap].shadow_data = b;
        assert_eq!(only(&s, cfg, "GT-SH-01"), bad, "{a:#x} then {b:#x} after {gap}");
    }
}

/// GT-RS-01 / 02 / 03: the edge conditions of both resets.
#[test]
fn reset_edges() {
    // GT-RS-01: only the assertion edge with the PLL unlocked
    for warm in [false, true] {
        for (unlocked_at_edge, bad) in [(true, true), (false, false)] {
            let (mut s, mut cfg) = baseline();
            cfg.reset_handshake = false;
            for x in s[40..60].iter_mut() {
                if warm {
                    x.warm_rst_n = false
                } else {
                    x.cold_rst_n = false
                }
            }
            for x in s[if unlocked_at_edge { 40 } else { 50 }..55].iter_mut() {
                x.syspll_locked = false;
            }
            assert_eq!(only(&s, cfg, "GT-RS-01"), bad, "warm {warm} unlocked at the edge {unlocked_at_edge}");
        }
    }
    // GT-RS-02: an acknowledgement (active low) with the reset high in both cycles
    for warm in [false, true] {
        for (rst_p, rst_s, bad) in [(true, true, true), (false, true, false), (true, false, false), (false, false, false)] {
            let (mut s, mut cfg) = baseline();
            cfg.reset_handshake = false;
            if warm {
                s[60].warm_rst_n = rst_p;
                s[61].warm_rst_n = rst_s;
                s[61].warm_ack_n = false;
            } else {
                s[60].cold_rst_n = rst_p;
                s[61].cold_rst_n = rst_s;
                s[61].cold_ack_n = false;
            }
            let got = rules(&s, cfg);
            assert_eq!(got.contains("GT-RS-02"), bad, "warm {warm} rst {rst_p}->{rst_s}: {got:?}");
        }
    }
    // GT-RS-03: released before the acknowledgement asserted
    for warm in [false, true] {
        for (ack_low, bad) in [(false, true), (true, false)] {
            let (mut s, cfg) = baseline();
            if warm {
                s[50].warm_rst_n = false;
                s[50].warm_ack_n = !ack_low;
            } else {
                s[50].cold_rst_n = false;
                s[50].cold_ack_n = !ack_low;
            }
            assert_eq!(fired(&run(&s, cfg), "GT-RS-03"), bad, "warm {warm} ack low {ack_low}");
        }
    }
}

/// GT-AX-02 / 06: a valid beat with tkeep 0, and a Prefix Type bit alone.
#[test]
fn tkeep_zero_and_prefix_bits() {
    let (mut s, cfg) = baseline();
    place(&mut s, 200, false, &mwr(0x4000, 1), &Side::default());
    s[200].tx.beat.tkeep = 0;
    assert!(fired(&run(&s, cfg), "GT-AX-02"));
    for byte in [0x01u8, 0x10] {
        let (mut s, cfg) = baseline();
        place(&mut s, 200, false, &mwr(0x4000, 1), &Side::default());
        s[200].tx.beat.tdata[19] = byte;
        assert!(fired(&run(&s, cfg), "GT-AX-06"), "byte 19 = {byte:#x}");
    }
}

/// GT-CS-03: a response while the request channel shows a valid without its ready (or a ready without its valid) is a response without an accepted request.
#[test]
fn response_with_an_unaccepted_request() {
    for write in [false, true] {
        for (valid, ready) in [(true, false), (false, true)] {
            let (mut s, cfg) = baseline();
            if write {
                s[210].csr.awvalid = valid;
                s[210].csr.awready = ready;
                s[210].csr.awaddr = 0x8_0040;
                s[210].csr.bvalid = true;
                s[210].csr.bready = true;
            } else {
                s[210].csr.arvalid = valid;
                s[210].csr.arready = ready;
                s[210].csr.araddr = 0x8_0040;
                s[210].csr.rvalid = true;
                s[210].csr.rready = true;
            }
            assert!(fired(&run(&s, cfg), "GT-CS-03"), "write {write} valid {valid} ready {ready}");
        }
    }
}

/// GT-ID-03: only an FLR of the function that sends the TLP (a PF FLR, not a VF's, not another PF's) lifts the Max Payload / Read Request check.
#[test]
fn flr_lifts_the_size_check_only_for_its_function() {
    // (flr data, the TLP's PF, check lifted)
    for (flr, pf, lifted) in [(0u32, 0u8, true), (1, 0, false), (1 << 14, 0, false), (1, 1, true), (0, 1, false)] {
        let (mut s, mut cfg) = baseline();
        cfg.funcs = 2;
        cfg.sriov = true;
        cfg.vfs = [4, 4, 0, 0, 0, 0, 0, 0];
        for x in s[150..].iter_mut() {
            x.mps = Some(128);
        }
        s[190].flr_rcvd_valid = true;
        s[190].flr_rcvd_data = flr;
        place(&mut s, 200, false, &mwr(0x4000, 64), &Side { pf, ..Default::default() });
        assert_eq!(fired(&run(&s, cfg), "GT-ID-03"), !lifted, "FLR {flr:#x}, TLP of PF {pf}");
    }
}
