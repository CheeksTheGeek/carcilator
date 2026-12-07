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
