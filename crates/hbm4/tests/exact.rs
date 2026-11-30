// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Picosecond-exact boundary scenarios of the HBM4 checker (the counterpart of `crates/lpddr4/tests/exact.rs`).
//!
//! A limit of the standard that is a time (ns) is checked against a clock edge, so on the nominal clock grid the first legal position is up to a
//! half clock away from the limit and a limit that is off by one picosecond is never exercised. Each scenario here places the edge that samples
//! the second event at EXACTLY the limit (the legal variant) or one picosecond inside it (the bad variant) with `H::place_edge`: the edges in
//! between are squeezed or stretched by a few ps each (the clock runs at 700 ps, well above tCK(min), so no clock or pulse limit is touched).
//! The expected boundaries come from the unmutated `Timings`.

mod common;
use common::ctx::*;
use common::extra::*;
use common::*;
use hbm4::*;

const TCK: u64 = 700_000;

fn xcfg(tck: u64, f: impl FnOnce(&mut Options)) -> Config {
    let mut o = Options { fast_init: Some((200_000_000, 2_000_000_000)), ..Options::default() };
    f(&mut o);
    Config::with_options(Stack::G24H8, 6400, tck, Variant::Hbm4, o).unwrap()
}

fn xctx(tck: u64) -> Ctx {
    ctx_cfg(xcfg(tck, |_| {}), WL, RL, 0, 0)
}

/// The legal variant (`delta` 0) must be silent, the bad variant (`bad`, +-1 ps in fs) must report exactly `rule`.
fn pair(name: &str, rule: Rule, bad: i64, f: impl Fn(i64) -> Vec<&'static str>) {
    let good = f(0);
    assert!(good.is_empty(), "{name}: at the limit reported {good:?}");
    let v = f(bad);
    assert!(!v.is_empty() && v.iter().all(|r| *r == rule.name()), "{name}: one ps inside the limit reported {v:?}, expected only {}", rule.name());
}

/// Clock periods (fs, a multiple of 4) at which the limit `need(t)` (fs) rounded up to whole clocks changes when it moves by 1 ps:
/// `lo` = rounds up to one clock more than `need - 1 ps` does, `up` = `need + 1 ps` rounds up to one clock more than `need` does.
fn boundary_tcks(need: impl Fn(&Timings, u64) -> u64) -> (u64, u64) {
    let (mut lo, mut up) = (None, None);
    let mut tck = 640_000u64;
    while tck < 1_400_000 && (lo.is_none() || up.is_none()) {
        let cfg = xcfg(tck, |_| {});
        let t = Timings::resolve(&cfg, tck);
        let n = need(&t, tck);
        if ru(n, tck) > ru(n - 1000, tck) && lo.is_none() {
            lo = Some(tck);
        }
        if ru(n + 1000, tck) > ru(n, tck) && up.is_none() {
            up = Some(tck);
        }
        tck += 4;
    }
    (lo.expect("no tCK with a 1 ps boundary below the limit"), up.expect("no tCK with a 1 ps boundary above the limit"))
}

// ------------------------------------------------------------------ power-down / self refresh minimum times
fn pd_exit(sr: bool, d: i64) -> Vec<&'static str> {
    let mut c = xctx(TCK);
    if sr {
        c.sre(2);
    } else {
        c.pde(2);
    }
    let need = if sr { c.t.tcksr } else { c.t.tpd };
    let e = c.b + 3;
    let x = 3 + need + 1;
    let t = c.h.edge(e) as i64 + (need * (TCK / 2)) as i64 + d;
    c.h.place_edge(e, c.b + x, t as u64);
    c.hold(4, x);
    c.finish(x + 1)
}

#[test]
fn tpd_to_the_ps() {
    pair("tPD", Rule::tPD, -1000, |d| pd_exit(false, d));
}

#[test]
fn tcksr_to_the_ps() {
    pair("tCKSR", Rule::tCKSR, -1000, |d| pd_exit(true, d));
}

#[test]
fn tpd_max_to_the_ps() {
    pair("tPD(max)", Rule::tPD_max, 1000, |d| {
        let mut c = ctx_cfg(xcfg(TCK, |o| o.refresh_gap_check = false), WL, RL, 0, 0);
        let p = 4;
        let e = p + 1;
        c.pde(p);
        let x = even(e + c.t.tpd_max + 2);
        let t = c.h.edge(c.b + e) as i64 + 9 * c.t.trefi_fs as i64 + d;
        c.h.place_edge(c.b + e, c.b + x, t as u64);
        c.hold(p + 2, x);
        c.finish(x + 1)
    });
}

// ------------------------------------------------------------------ initialization
fn init_ctx(opt: impl FnOnce(&mut Options), f: impl FnOnce(&mut H, &mut InitP)) -> Ctx {
    let mut h = H::new(xcfg(TCK, opt));
    let mut p = h.default_init_p();
    f(&mut h, &mut p);
    let pdx = h.init_p(&p);
    Ctx::raw(h, pdx)
}

#[test]
fn tinit3_to_the_ps() {
    pair("tINIT3", Rule::tINIT3, -1000, |d| {
        let t3 = 2_000_000_000u64;
        let mut c = init_ctx(
            |o| o.fast_init = Some((200_000_000, t3)),
            |h, p| {
                let rel = p.low_fs;
                let start = rel + 1000 + p.rc_hold_fs;
                let k = (rel + t3 - start).div_ceil(h.tck);
                p.pdx_edge = Some(k);
                p.pdx_fs = Some((rel + t3) .wrapping_add_signed(d));
            },
        );
        c.finish(40)
    });
}

#[test]
fn tinit5_to_the_ps() {
    pair("tINIT5", Rule::tINIT5, -1000, |d| {
        let mut c = init_ctx(|o| o.fast_init = Some((200_000_000, 1)), |_, p| p.pdx_edge = Some(12));
        let half = TCK / 2;
        let o = even(200_000_000u64.div_ceil(half));
        let t = c.h.edge(c.b) as i64 + 200_000_000 + d;
        c.h.place_edge(c.b, c.b + o + 1, t as u64);
        c.mrs(o, 15, 0);
        c.finish(o + 100)
    });
}

// ------------------------------------------------------------------ duty cycle monitor
#[test]
fn tdcmm_to_the_ps() {
    pair("tDCMM", Rule::tDCMM, -1000, |d| {
        let mut c = xctx(TCK);
        c.mrs(2, 6, 0x52);
        let a = c.b + 3;
        let o2 = even(2 + c.t.tdcmm_fs.div_ceil(TCK / 2));
        let t = c.h.edge(a) as i64 + c.t.tdcmm_fs as i64 + d;
        c.h.place_edge(a, c.b + o2 + 1, t as u64);
        c.mrs(o2, 6, 0x12);
        c.finish(o2 + 100)
    });
}

// ------------------------------------------------------------------ limits in ns that are programmed in whole clocks
fn mr_case(tck: u64, ma: u64, value: impl Fn(&Timings) -> u64) -> Vec<&'static str> {
    let mut c = xctx(tck);
    let v = value(&c.t);
    c.mrs(2, ma, v);
    c.finish(100)
}

#[test]
fn mr_wr_ras_rtp_round_up_to_the_ps() {
    for (name, ma, rule, need) in [
        ("MR3 WR", 3u64, Rule::mr_wr, (|t: &Timings, _| t.twr_fs) as fn(&Timings, u64) -> u64),
        ("MR4 RAS", 4, Rule::mr_ras, |t, _| t.tras_fs),
        ("MR5 RTP", 5, Rule::mr_rtp, |t, _| t.trtp_fs),
    ] {
        let (lo, up) = boundary_tcks(need);
        let nck = |t: &Timings| ru(need(t, t.tck_fs), t.tck_fs);
        // up: the limit is exactly (or just below) a whole number of clocks: that many is legal
        assert!(mr_case(up, ma, nck).is_empty(), "{name} at tCK {up}");
        // lo: the limit is a hair above a whole number of clocks: that many is one short
        let v = mr_case(lo, ma, |t| nck(t) - 1);
        assert!(v.iter().all(|r| *r == rule.name()) && !v.is_empty(), "{name} at tCK {lo}: {v:?}");
    }
}

// ------------------------------------------------------------------ strobe duty cycle
fn wdqs_duty(hi: u64) -> Vec<&'static str> {
    let mut c = xctx(TCK);
    let p = TCK / 2;
    let e0 = c.h.edge(c.b + 10);
    for j in 0..5u64 {
        c.h.at(e0 + j * p, Chg::Wdqs(0, true));
        c.h.at(e0 + j * p + hi, Chg::Wdqs(0, false));
    }
    c.finish(60)
}

#[test]
fn twdqs_high_time_upper_bound() {
    let p = TCK / 2;
    assert!(wdqs_duty(p * 55 / 100).is_empty());
    let v = wdqs_duty(p * 55 / 100 + 1);
    assert!(!v.is_empty() && v.iter().all(|r| *r == "tWDQS"), "{v:?}");
}

// ------------------------------------------------------------------ where each spacing is measured (the lattice argument of the mutation report)
/// ACT, REF and PRE are measured from their own slot to the slot of the next one (an even distance for two rising-edge commands); a
/// column command, MRS, PDE and SRE are decoded in their SECOND slot, one half clock later: the model's `have` for a column pair one tCCDL apart
/// is `tCCDL + 1` and for a pair `tCCDL - 2` apart `tCCDL - 1`. A limit of an even number of half clocks (pinned by `kat`) therefore cannot be
/// undershot by one half clock, and `+1` / `-1` of such a limit is invisible on the side the mutation report lists as equivalent.
#[test]
fn spacing_measurement_points() {
    let mut c = xctx(TCK);
    c.act(2, 0, 0);
    c.act(2 + c.t.trrds, 0, 8);
    let r = even(2 + c.t.trrds + c.t.trcdrd);
    c.rd(r, 0, 0, false);
    c.rd(r + c.t.tccdl - 2, 0, 1, false);
    let v = c.violations_after(r + c.t.tccdl + 100);
    let want = format!("RD to RD same bank group: {} half-clocks < {}", c.t.tccdl - 1, c.t.tccdl);
    assert!(v.iter().any(|m| m.contains(&want)), "column pair: {v:?} lacks {want}");

    let mut c = xctx(TCK);
    c.act(2, 0, 3);
    c.prepb(even(2 + c.t.tras), 0, 3);
    c.act(2 + c.t.trc - 2, 0, 3);
    let v = c.violations_after(2 + c.t.trc + 100);
    let want = format!("ACT to ACT same bank: {} half-clocks < {}", c.t.trc - 2, c.t.trc);
    assert!(v.iter().any(|m| m.contains(&want)), "ACT pair: {v:?} lacks {want}");
}

/// A PRECHARGE sits on a falling edge, so it is the one command that can be one half clock inside tXP / tXS (every other command starts on a
/// rising edge, an even distance from the exit).
#[test]
fn txp_and_txs_hold_for_a_falling_edge_precharge() {
    for sr in [false, true] {
        for bad in [false, true] {
            let mut c = xctx(TCK);
            let (x, lim) = if sr {
                let x = c.t.tcksr + 4;
                c.sre(2);
                (x, c.t.txs)
            } else {
                let x = c.t.tpd + 4;
                c.pde(2);
                (x, c.t.txp)
            };
            c.hold(4, x);
            c.prepb(x + lim + 1 - 2 * bad as u64, 0, 3);
            let v = c.finish(x + lim + 100);
            let rule = if sr { "tXS" } else { "tXP" };
            if bad {
                assert!(!v.is_empty() && v.iter().all(|r| *r == rule), "{rule}: {v:?}");
            } else {
                assert!(v.is_empty(), "{rule}: {v:?}");
            }
        }
    }
}

/// MRS to SRE: tMOD (the limit the SRE path checks on its own, apart from tMRSPDE which the entry checks share).
#[test]
fn tmod_before_a_self_refresh_entry() {
    for bad in [false, true] {
        let mut c = xctx(TCK);
        c.mrs(2, 15, 0);
        let p = 2 + c.t.tmod - 2 * bad as u64;
        c.sre(p);
        c.hold(p + 2, p + 400);
        let v = c.finish(p + 300);
        if bad {
            assert!(v.contains(&"tMOD") && v.iter().all(|r| *r == "tMOD" || *r == "tMRSPDE"), "{v:?}");
        } else {
            assert!(v.is_empty(), "{v:?}");
        }
    }
}

// ------------------------------------------------------------------ RAA counters after a long self refresh (tRAASRF)
fn raa_after_sr(d: i64) -> (u32, Vec<&'static str>) {
    let mut c = xctx(TCK);
    c.act(2, 0, 3);
    let pre = even(2 + c.t.tras);
    c.prepb(pre, 0, 3);
    let p = even(pre + c.t.trp) + 2;
    c.sre(p);
    let e = c.b + p + 1;
    let x = p + 1 + c.t.trraasrf + 1;
    let t = c.h.edge(e) as i64 + (c.t.trraasrf * (TCK / 2)) as i64 + d;
    c.h.place_edge(e, c.b + x, t as u64);
    c.hold(p + 2, x);
    let v = c.finish(x + 1);
    (c.h.dev.raa(0, 3), v)
}

#[test]
fn raa_is_reset_by_a_self_refresh_of_exactly_trraasrf() {
    let (raa, v) = raa_after_sr(0);
    assert!(v.is_empty(), "{v:?}");
    assert_eq!(raa, 0, "SRE to SRX of exactly tRAASRF resets the RAA counters");
    let (raa, v) = raa_after_sr(-1000);
    assert!(v.is_empty(), "{v:?}");
    assert_eq!(raa, 1, "one ps shorter keeps them");
}

// ------------------------------------------------------------------ tCPDED at its last rising slot
#[test]
fn tcpded_last_rising_slot() {
    for legal in [true, false] {
        let mut c = xctx(TCK);
        c.pde(2);
        // the rising slot one half clock before the limit is inside tCPDED, the falling slot at the limit is outside
        let slot = 3 + c.t.tcpded - 1;
        let at = if legal { slot + 1 } else { slot };
        c.hold(4, at);
        c.row_at(at, r_refpb(0, 0, 3));
        c.hold(at + 1, at + 20);
        let v = c.finish(at + 20);
        if legal {
            assert!(v.is_empty(), "{v:?}");
        } else {
            assert!(!v.is_empty() && v.iter().all(|r| *r == "tCPDED"), "{v:?}");
        }
    }
}

// ------------------------------------------------------------------ tRAS(max) at the PRECHARGE
#[test]
fn tras_max_at_the_precharge() {
    for (pre_off, legal) in [(0u64, true), (1, false)] {
        let mut c = ctx_cfg(xcfg(TCK, |o| o.refresh_gap_check = false), WL, RL, 0, 0);
        c.act(2, 0, 3);
        c.prepb(2 + c.t.tras_max + pre_off, 0, 3);
        let v = c.finish(2 + c.t.tras_max + 100);
        if legal {
            assert!(v.is_empty(), "PRE exactly tRAS(max) after the ACT: {v:?}");
        } else {
            assert!(!v.is_empty() && v.iter().all(|r| *r == "tRAS(max)"), "PRE one half clock later: {v:?}");
        }
    }
}

// ------------------------------------------------------------------ read data turnaround limits (ns) rounded up to whole clocks
fn rtw_case(tck: u64, bad: bool) -> Vec<&'static str> {
    let mut c = xctx(tck);
    c.act(2, 0, 0);
    c.act(2 + c.t.trrds, 0, 8);
    let r = even(2 + c.t.trrds + c.t.trcdrd);
    c.rd(r, 0, 0, false);
    let need = (c.rl + 2 - c.wl) * tck + tck / 2 + c.t.wdqs2dq_o_max_fs - c.t.wdqs2dq_i_min_fs;
    let n = 2 * ru(need, tck);
    c.wr(r + n - 2 * bad as u64, 0, 8, false);
    c.finish(r + n + 150)
}

#[test]
fn trtw_rounds_up_to_the_ps() {
    let (lo, up) = boundary_tcks(|t, tck| (RL + 2 - WL) * tck + tck / 2 + t.wdqs2dq_o_max_fs - t.wdqs2dq_i_min_fs);
    for tck in [lo, up] {
        assert!(rtw_case(tck, false).is_empty(), "tCK {tck}");
        let v = rtw_case(tck, true);
        assert!(!v.is_empty() && v.iter().all(|r| *r == "tRTW"), "tCK {tck}: {v:?}");
    }
}

fn rd_to(tck: u64, bad: bool, mrs: bool) -> Vec<&'static str> {
    let mut c = ctx_cfg(xcfg(tck, |_| {}), 6, 60, 0, 0);
    c.act(2, 0, 3);
    let r = c.t.trcdrd + 2;
    c.rd(r, 0, 3, mrs);
    let l = 2 * (c.rl + c.pl + 2 + ru(c.t.tdqss_fs + c.t.wdqs2dq_o_max_fs, tck));
    if mrs {
        c.mrs(r + l - 2 * bad as u64, 15, 0);
        c.finish(r + l + 100)
    } else {
        let p = even(r + l - 1) - 2 * bad as u64;
        c.pde(p);
        c.hold(p + 2, p + 400);
        c.finish(p + 300)
    }
}

#[test]
fn trdmrs_and_trdpde_round_up_to_the_ps() {
    let (lo, up) = boundary_tcks(|t, _| t.tdqss_fs + t.wdqs2dq_o_max_fs);
    for (rule, mrs) in [("tRDMRS", true), ("tRDPDE", false)] {
        for tck in [lo, up] {
            assert!(rd_to(tck, false, mrs).is_empty(), "{rule} tCK {tck}");
            let v = rd_to(tck, true, mrs);
            assert!(!v.is_empty() && v.iter().all(|r| *r == rule), "{rule} tCK {tck}: {v:?}");
        }
    }
}

/// tWRMRS is the joint rounding of tWR + tRP, never larger than the chain tWR, tRP that the bank state already imposes, unless both are whole
/// clocks: at a 1 ns clock (16 + 14 clocks) the earliest legal MRS after a write must be silent.
#[test]
fn twrmrs_at_a_whole_clock_sum() {
    let mut c = xctx(1_000_000);
    c.act(2, 0, 3);
    let w = even(2 + c.t.tras);
    c.wr(w, 0, 3, false);
    let p = w + 2 * (c.wl + 2) + c.t.twr;
    c.prepb(p, 0, 3);
    c.mrs(even(p + c.t.trp), 15, 0);
    let v = c.finish(p + 300);
    assert!(v.is_empty(), "{v:?}");
}
