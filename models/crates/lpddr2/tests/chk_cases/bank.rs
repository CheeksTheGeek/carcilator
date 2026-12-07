// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases: SDRAM bank sequencing, bursts, read / write turnaround (JESD209-2F 5.1, 5.3-5.9, Tables 51 / 52 / 103).

use super::{Case, SD_BINS, lim};
use crate::common::*;
use lpddr2::{Cmd, Config, Density, Kind, Options, Rule, SpeedGrade, Width};

fn dev(kind: Kind, density: Density, rate: u32, grade: SpeedGrade) -> (Tb, u64) {
    let c = Config::with_options(kind, Width::X16, density, rate, tck_of(rate), grade, Options::default()).unwrap();
    ready_cfg(c)
}

fn dev8(rate: u32) -> (Tb, u64) {
    ready(Kind::S4, Width::X16, Density::Gb4, rate)
}

/// A named scenario device.
fn named(mut t: (Tb, u64), what: String) -> (Tb, u64) {
    t.0.label = what;
    t
}

/// The configurations with the generic core timings: (kind, density, rate, grade).
fn sets() -> Vec<(Kind, Density, u32, SpeedGrade)> {
    let mut v: Vec<(Kind, Density, u32, SpeedGrade)> = SD_BINS.iter().map(|&r| (Kind::S4, Density::Gb4, r, SpeedGrade::Typ)).collect();
    v.push((Kind::S4, Density::Gb4, 800, SpeedGrade::Fast));
    v.push((Kind::S4, Density::Gb4, 800, SpeedGrade::Slow));
    v.push((Kind::S4, Density::Mb512, 800, SpeedGrade::Typ));
    v.push((Kind::S2, Density::Gb1, 800, SpeedGrade::Typ));
    v.push((Kind::S2, Density::Gb4, 533, SpeedGrade::Typ));
    v
}

fn mkset(s: (Kind, Density, u32, SpeedGrade), what: &str) -> (Tb, u64) {
    named(dev(s.0, s.1, s.2, s.3), format!("{what} {:?} {:?} {} {:?}", s.0, s.1, s.2, s.3))
}

pub fn cases(v: &mut Vec<Case>) {
    // ---------------------------------------------------------------- tRCD
    case!(v, Rule::tRCD, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = mkset(s, "tRCD");
                let tm = tb.tm();
                tb.act(n, 1, 0x10);
                tb.rd(n + lim(tm.trcd, bad), 1, 0, false);
                tb.finish(n + 30, 40);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- tRPpb
    case!(v, Rule::tRPpb, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = mkset(s, "tRPpb");
                let tm = tb.tm();
                tb.act(n, 0, 1);
                let p = n + tm.tras as u64 + 4;
                tb.pre(p, 0);
                tb.act(p + lim(tm.trppb, bad), 0, 2);
                tb.finish(p + 40, 30);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- tRPab
    case!(v, Rule::tRPab, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = mkset(s, "tRPab");
                let tm = tb.tm();
                tb.act(n, 0, 1);
                let p = n + tm.tras as u64 + 4;
                tb.prea(p);
                tb.act(p + lim(tm.trpab, bad), 0, 2);
                tb.finish(p + 40, 30);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- tRAS (min)
    case!(v, Rule::tRAS, &[], |bad| {
        let mut out: Vec<Tb> = sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = mkset(s, "tRAS");
                let tm = tb.tm();
                tb.act(n, 0, 1);
                tb.pre(n + lim(tm.tras, bad), 0);
                tb.finish(n + 40, 30);
                tb
            })
            .collect();
        let (mut tb, n) = named(dev8(800), "tRAS PREA".into());
        let tm = tb.tm();
        tb.act(n, 0, 1);
        tb.prea(n + lim(tm.tras, bad));
        tb.finish(n + 40, 30);
        out.push(tb);
        out
    });
    // ---------------------------------------------------------------- tRAS (max, 70 us)
    case!(v, Rule::tRAS_max, &[], |bad| {
        let mut out = Vec::new();
        for (kind, density) in [(Kind::S4, Density::Gb4), (Kind::S2, Density::Gb1)] {
            // precharge command at the limit (27996 clocks + a 4 clock gap = 28000 clocks of 2500 ps = 70 us; the gap carries the one ps of the negative form)
            let (mut tb, n) = named(dev(kind, density, 800, SpeedGrade::Typ), format!("tRAS(max) PRE {kind:?}"));
            tb.act(n, 0, 1);
            tb.run_to(n + 2);
            let four = 4 * tb.tck;
            tb.jump(four + bad as u64);
            tb.pre(n + 27996, 0);
            tb.finish(n + 27996, 10);
            out.push(tb);
            // no precharge at all: the open bank is noticed at the next rising edge
            let (mut tb, n) = named(dev(kind, density, 800, SpeedGrade::Typ), format!("tRAS(max) open {kind:?}"));
            tb.act(n, 0, 1);
            tb.run_to(n + 2);
            let four = 4 * tb.tck;
            tb.jump(four + bad as u64);
            tb.finish(n + 27996, 0);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tRC: tRAS + tRP, inseparable from one of them at the bins where tRC = tRAS + tRP
    case!(v, Rule::tRC, &[], |bad| {
        let mut out = Vec::new();
        for rate in [667u32, 333] {
            let (mut tb, n) = named(dev8(rate), format!("tRC pb {rate}"));
            let tm = tb.tm();
            assert_eq!(tm.trc_pb, tm.tras + tm.trppb, "bin {rate}: tRC = tRAS + tRP exactly (so the limit is reachable)");
            tb.act(n, 0, 1);
            tb.pre(n + tm.tras as u64, 0);
            tb.act(n + lim(tm.trc_pb, bad), 0, 2);
            tb.shadow = vec![Rule::tRPpb];
            tb.finish(n + 60, 30);
            out.push(tb);
            let (mut tb, n) = named(dev8(rate), format!("tRC ab {rate}"));
            let tm = tb.tm();
            assert_eq!(tm.trc_ab, tm.tras + tm.trpab, "bin {rate}");
            tb.act(n, 0, 1);
            tb.prea(n + tm.tras as u64);
            tb.act(n + lim(tm.trc_ab, bad), 0, 2);
            tb.shadow = vec![Rule::tRPab];
            tb.finish(n + 60, 30);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tRRD
    case!(v, Rule::tRRD, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = mkset(s, "tRRD");
                let tm = tb.tm();
                tb.act(n, 0, 1);
                tb.act(n + lim(tm.trrd, bad), 1, 2);
                tb.finish(n + 40, 30);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- tFAW (8-bank devices; REFpb counts as an activation)
    case!(v, Rule::tFAW, &[], |bad| {
        let mut out: Vec<Tb> = SD_BINS
            .iter()
            .map(|&r| {
                let (mut tb, n) = named(dev8(r), format!("tFAW {r}"));
                let tm = tb.tm();
                let rr = tm.trrd as u64;
                for k in 0..4u64 {
                    tb.act(n + k * rr, k as u8, 1);
                }
                assert!(tm.tfaw as u64 > 4 * rr, "bin {r}: tFAW binds");
                tb.act(n + lim(tm.tfaw, bad), 4, 1);
                tb.finish(n + 60, 30);
                tb
            })
            .collect();
        for kind in [Kind::S2, Kind::S4] {
            let (mut tb, n) = named(dev(kind, Density::Gb4, 800, SpeedGrade::Typ), format!("tFAW {kind:?} with REFpb"));
            let tm = tb.tm();
            let rr = tm.trrd as u64;
            for k in 0..3u64 {
                tb.act(n + k * rr, 1 + k as u8, 1);
            }
            tb.cmd(n + 3 * rr, Cmd::RefPb);
            tb.act(n + lim(tm.tfaw, bad), 4, 1);
            tb.finish(n + 80, 30);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tCCD
    case!(v, Rule::tCCD, &[], |bad| {
        let mut out = Vec::new();
        for (kind, density) in [(Kind::S4, Density::Gb4), (Kind::S4, Density::Mb512)] {
            // read -> read
            let (mut tb, n) = named(dev(kind, density, 800, SpeedGrade::Typ), format!("tCCD RD-RD {kind:?} {density:?}"));
            let tm = tb.tm();
            tb.act(n, 0, 1);
            let c = n + tm.trcd as u64;
            tb.rd(c, 0, 0, false);
            tb.rd(c + lim(tm.tccd, bad), 0, 8, false);
            if bad {
                tb.shadow = vec![Rule::burst_interrupt];
            }
            tb.finish(c + 30, 20);
            out.push(tb);
            // write -> write (the data of the second burst is only given when it is legal)
            let (mut tb, n) = named(dev(kind, density, 800, SpeedGrade::Typ), format!("tCCD WR-WR {kind:?} {density:?}"));
            let tm = tb.tm();
            tb.act(n, 0, 1);
            let c = n + tm.trcd as u64;
            if bad {
                tb.wr_beats(c, 0, 0, false, 4, true);
                tb.wr_nodata(c + lim(tm.tccd, bad), 0, 8, false);
                tb.shadow = vec![Rule::burst_interrupt];
            } else {
                tb.wr_beats(c, 0, 0, false, 4, false);
                tb.wr_beats(c + tm.tccd as u64, 0, 8, false, 4, true);
            }
            tb.finish(c + 30, 20);
            out.push(tb);
        }
        // LPDDR2-N: read to read of one row buffer pair
        for (rate, w, trcd) in super::nvmcases::sets().into_iter().take(4) {
            let (mut tb, n) = ready_cfg(super::nvmcases::nvm_cfg(rate, w, trcd));
            tb.label = format!("tCCD NVM {rate} {w:?}");
            let tm = tb.tm();
            tb.cmd(n, Cmd::Preact { ba: 0, upper: 1 });
            let a = n + tm.trp_nvm as u64;
            tb.cmd(a, Cmd::Act { ba: 0, row: 0x40 });
            let c = a + tm.trcd_nvm as u64;
            tb.rd(c, 0, 0, false);
            tb.rd(c + lim(tm.tccd, bad), 0, 4, false);
            if bad {
                tb.shadow = vec![Rule::burst_interrupt];
            }
            tb.finish(c + 40, 30);
            out.push(tb);
        }
        // S2: tCCD = 1 clock is the smallest command spacing; reads / writes one clock apart interrupt the burst (allowed on S2)
        if !bad {
            let (mut tb, n) = named(dev(Kind::S2, Density::Gb1, 800, SpeedGrade::Typ), "tCCD S2 RD-RD".into());
            let tm = tb.tm();
            tb.act(n, 0, 1);
            let c = n + tm.trcd as u64;
            tb.rd(c, 0, 0, false);
            tb.rd(c + tm.tccd as u64, 0, 8, false);
            tb.finish(c + 30, 20);
            out.push(tb);
            let (mut tb, n) = named(dev(Kind::S2, Density::Gb1, 800, SpeedGrade::Typ), "tCCD S2 WR-WR".into());
            let tm = tb.tm();
            tb.act(n, 0, 1);
            let c = n + tm.trcd as u64;
            tb.wr_beats(c, 0, 0, false, 2, false);
            tb.wr_beats(c + tm.tccd as u64, 0, 8, false, 4, true);
            tb.finish(c + 30, 20);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tRTP (read -> precharge, Tables 51 / 52)
    case!(v, Rule::tRTP, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2] {
            for rate in [1066u32, 933, 800, 667] {
                for bl in [4u64, 8] {
                    let (mut tb, n) = named(dev(kind, Density::Gb1, rate, SpeedGrade::Typ), format!("tRTP {kind:?} {rate} BL{bl}"));
                    let tm = tb.tm();
                    assert!(tm.trtp > 2, "tRTP binds");
                    let n = tb.set_bl(n, bl);
                    tb.act(n, 0, 1);
                    let c = n + tm.tras as u64;
                    tb.rd(c, 0, 0, false);
                    let off = match kind {
                        Kind::S4 => bl as u32 / 2 + tm.trtp.max(2) - 2,
                        _ => bl as u32 / 2 + tm.trtp - 1,
                    };
                    tb.pre(c + lim(off, bad), 0);
                    tb.finish(c + 40, 30);
                    out.push(tb);
                }
            }
        }
        out
    });
    // ---------------------------------------------------------------- tWR (write -> precharge)
    case!(v, Rule::tWR, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            for bl in [4u64, 8] {
                let (mut tb, n) = mkset(s, &format!("tWR BL{bl}"));
                let tm = tb.tm();
                let wl = tb.wl();
                let n = tb.set_bl(n, bl);
                tb.act(n, 0, 1);
                let c = n + tm.tras as u64;
                tb.wr(c, 0, 0, false);
                let end = (wl + bl / 2) as u32 + tm.twr + 1;
                tb.pre(c + lim(end, bad), 0);
                tb.finish(c + 60, 30);
                out.push(tb);
            }
        }
        out
    });
    // ---------------------------------------------------------------- tWTR (write -> read)
    case!(v, Rule::tWTR, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            for bl in [4u64, 8] {
                let (mut tb, n) = mkset(s, &format!("tWTR BL{bl}"));
                let tm = tb.tm();
                let wl = tb.wl();
                let n = tb.set_bl(n, bl);
                tb.act(n, 0, 1);
                let c = n + tm.trcd as u64;
                tb.wr(c, 0, 0, false);
                let gap = (wl + bl / 2) as u32 + tm.twtr + 1;
                tb.rd(c + lim(gap, bad), 0, 0, false);
                tb.finish(c + 60, 30);
                out.push(tb);
            }
        }
        out
    });
    // ---------------------------------------------------------------- tRTW (read -> write)
    case!(v, Rule::tRTW, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            for bl in [4u64, 8] {
                let (mut tb, n) = mkset(s, &format!("tRTW BL{bl}"));
                let tm = tb.tm();
                let (rl, wl) = (tb.rl(), tb.wl());
                let ru = tm.tdqsck_max_ps.div_ceil(tb.tck);
                let n = tb.set_bl(n, bl);
                tb.act(n, 0, 1);
                let c = n + tm.trcd as u64;
                tb.rd(c, 0, 0, false);
                let gap = rl + ru + bl / 2 + 1 - wl;
                tb.wr(c + gap - bad as u64, 0, 8, false);
                tb.finish(c + 60, 30);
                out.push(tb);
            }
        }
        out
    });
    // ---------------------------------------------------------------- BST -> PRE
    case!(v, Rule::BST_PRE, &[], |bad| {
        let mut out = Vec::new();
        for (kind, k) in [(Kind::S4, 2u64), (Kind::S2, 1)] {
            // write burst terminated: BST to PRE = WL + RU(tWR) + 1 (the read form has the minimum possible spacing of one clock)
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("BST_PRE write {kind:?}"));
            let tm = tb.tm();
            let wl = tb.wl();
            let n = tb.set_bl(n, 8);
            tb.act(n, 0, 1);
            let c = n + tm.tras as u64;
            tb.wr_beats(c, 0, 0, false, (2 * k) as usize, true);
            tb.cmd(c + k, Cmd::Bst);
            tb.pre(c + k + lim(wl as u32 + tm.twr + 1, bad), 0);
            tb.finish(c + 60, 30);
            out.push(tb);
        }
        if !bad {
            for kind in [Kind::S4, Kind::S2] {
                let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("BST_PRE read {kind:?}"));
                let tm = tb.tm();
                let n = tb.set_bl(n, 8);
                tb.act(n, 0, 1);
                let c = n + tm.tras as u64;
                let k = if kind == Kind::S4 { 2 } else { 1 };
                tb.rd(c, 0, 0, false);
                tb.cmd(c + k, Cmd::Bst);
                tb.pre(c + k + 1, 0);
                tb.finish(c + 60, 30);
                out.push(tb);
            }
        }
        out
    });
    // ---------------------------------------------------------------- burst interrupt
    case!(v, Rule::burst_interrupt, &[], |bad| {
        let mut out = Vec::new();
        // S4: BL8 / BL16 read interrupted by a read on an even clock (legal) / odd clock (illegal)
        for bl in [8u64, 16] {
            let (mut tb, n) = named(dev(Kind::S4, Density::Gb4, 800, SpeedGrade::Typ), format!("interrupt RD S4 BL{bl}"));
            let tm = tb.tm();
            let n = tb.set_bl(n, bl);
            tb.act(n, 0, 1);
            let c = n + tm.trcd as u64;
            tb.rd(c, 0, 0, false);
            tb.rd(c + if bad { 3 } else { 2 }, 0, 16, false);
            tb.finish(c + 60, 30);
            out.push(tb);
            // write
            let (mut tb, n) = named(dev(Kind::S4, Density::Gb4, 800, SpeedGrade::Typ), format!("interrupt WR S4 BL{bl}"));
            let tm = tb.tm();
            let n = tb.set_bl(n, bl);
            tb.act(n, 0, 1);
            let c = n + tm.trcd as u64;
            if bad {
                tb.wr_beats(c, 0, 0, false, bl as usize, true);
                tb.wr_nodata(c + 3, 0, 16, false);
            } else {
                tb.wr_beats(c, 0, 0, false, 4, false);
                tb.wr_beats(c + 2, 0, 16, false, bl as usize, true);
            }
            tb.finish(c + 60, 30);
            out.push(tb);
        }
        // auto precharge bursts are never interrupted (S4 and S2)
        for kind in [Kind::S4, Kind::S2] {
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("interrupt RDA {kind:?}"));
            let tm = tb.tm();
            let n = tb.set_bl(n, 8);
            tb.act(n, 0, 1);
            tb.act(n + tm.trrd as u64, 1, 1);
            let c = n + tm.trrd as u64 + tm.trcd as u64;
            tb.rd(c, 0, 0, true);
            tb.rd(c + if bad { 2 } else { 4 }, 1, 0, false);
            tb.finish(c + 60, 30);
            out.push(tb);
        }
        // S2: any clock (an odd clock is legal)
        if !bad {
            let (mut tb, n) = named(dev(Kind::S2, Density::Gb1, 800, SpeedGrade::Typ), "interrupt RD S2 odd clock".into());
            let tm = tb.tm();
            let n = tb.set_bl(n, 8);
            tb.act(n, 0, 1);
            let c = n + tm.trcd as u64;
            tb.rd(c, 0, 0, false);
            tb.rd(c + 1, 0, 16, false);
            tb.finish(c + 60, 30);
            out.push(tb);
        }
        // S2 write with auto precharge interrupted
        let (mut tb, n) = named(dev(Kind::S2, Density::Gb1, 800, SpeedGrade::Typ), "interrupt WRA S2".into());
        let tm = tb.tm();
        tb.act(n, 0, 1);
        tb.act(n + tm.trrd as u64, 1, 1);
        let c = n + tm.trrd as u64 + tm.trcd as u64;
        if bad {
            tb.wr_beats(c, 0, 0, true, 4, true);
            tb.wr_nodata(c + 1, 1, 0, false);
        } else {
            tb.wr_beats(c, 0, 0, true, 4, true);
            tb.wr_nodata(c + 2, 1, 0, false);
        }
        tb.finish(c + 60, 30);
        out.push(tb);
        out
    });
    // ---------------------------------------------------------------- BST legality
    case!(v, Rule::bst_state, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2] {
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("BST in burst {kind:?}"));
            let tm = tb.tm();
            let n = tb.set_bl(n, 8);
            tb.act(n, 0, 1);
            let c = n + tm.trcd as u64;
            tb.rd(c, 0, 0, false);
            // legal: S4 an even clock, S2 any clock inside the burst; illegal: S4 an odd clock, S2 the clock the burst ends
            let k = match (kind, bad) {
                (Kind::S4, false) => 2,
                (Kind::S4, true) => 3,
                (_, false) => 1,
                (_, true) => 4,
            };
            tb.cmd(c + k, Cmd::Bst);
            tb.finish(c + 60, 30);
            out.push(tb);
        }
        if bad {
            let (mut tb, n) = named(dev(Kind::S4, Density::Gb1, 800, SpeedGrade::Typ), "BST without a burst".into());
            tb.cmd(n, Cmd::Bst);
            tb.finish(n, 30);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- no-wrap bursts
    case!(v, Rule::burst_nowrap, &[], |bad| {
        let mut out = Vec::new();
        for (density, width, col_ok, col_bad) in [
            (Density::Gb4, Width::X16, 0x3FCu32, 0x3FEu32),
            (Density::Gb4, Width::X8, 0x3FC, 0x3FE),
            (Density::Gb4, Width::X32, 0x3FC, 0x3FE),
            (Density::Mb512, Width::X16, 0x1FC, 0x1FE),
        ] {
            let c = Config::with_options(Kind::S4, width, density, 800, 2500, SpeedGrade::Typ, Options::default()).unwrap();
            let (mut tb, n) = ready_cfg(c);
            tb.label = format!("no-wrap {density:?} {width:?}");
            let tm = tb.tm();
            let n = tb.set_mr1(n, 4, false, true);
            tb.act(n, 0, 1);
            tb.rd(n + tm.trcd as u64, 0, if bad { col_bad } else { col_ok }, false);
            tb.finish(n + 40, 30);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- state errors
    case!(v, Rule::ap_busy, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2] {
            // read with auto precharge, then another read: to the same bank (illegal) or to another bank
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("ap_busy RDA {kind:?}"));
            let tm = tb.tm();
            tb.act(n, 0, 1);
            tb.act(n + tm.trrd as u64, 1, 1);
            let c = n + tm.trrd as u64 + tm.trcd as u64;
            tb.rd(c, 0, 0, true);
            tb.rd(c + 2, if bad { 0 } else { 1 }, 8, false);
            tb.finish(c + 60, 30);
            out.push(tb);
            // write with auto precharge, then a write
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("ap_busy WRA {kind:?}"));
            let tm = tb.tm();
            tb.act(n, 0, 1);
            tb.act(n + tm.trrd as u64, 1, 1);
            let c = n + tm.trrd as u64 + tm.trcd as u64;
            tb.wr_beats(c, 0, 0, true, 4, true);
            tb.wr_nodata(c + 2, if bad { 0 } else { 1 }, 8, false);
            tb.finish(c + 60, 30);
            out.push(tb);
        }
        // BST of a burst with auto precharge
        for kind in [Kind::S4, Kind::S2] {
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("ap_busy BST {kind:?}"));
            let tm = tb.tm();
            let n = tb.set_bl(n, 8);
            tb.act(n, 0, 1);
            let c = n + tm.trcd as u64;
            tb.rd(c, 0, 0, bad);
            tb.cmd(c + 2, Cmd::Bst);
            // the legal form needs a precharge to leave the bank closed: not needed, the burst is simply shortened
            tb.finish(c + 60, 30);
            out.push(tb);
        }
        out
    });
    case!(v, Rule::bank_state, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2] {
            // read of an idle bank / of the activated bank
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("bank_state RD {kind:?}"));
            let tm = tb.tm();
            tb.act(n, 0, 1);
            tb.rd(n + tm.trcd as u64, if bad { 1 } else { 0 }, 0, false);
            tb.finish(n + 40, 30);
            out.push(tb);
            // write of an idle bank
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("bank_state WR {kind:?}"));
            let tm = tb.tm();
            tb.act(n, 0, 1);
            tb.wr(n + tm.trcd as u64, if bad { 1 } else { 0 }, 0, false);
            tb.finish(n + 60, 30);
            out.push(tb);
            // activate of an active bank (the second activate comes after tRC)
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("bank_state ACT {kind:?}"));
            let tm = tb.tm();
            tb.act(n, 0, 1);
            let c = n + tm.trc_pb as u64 + 2;
            if bad {
                tb.act(c, 0, 2);
            } else {
                tb.pre(n + tm.tras as u64, 0);
                tb.act(c, 0, 2);
            }
            tb.finish(c + 20, 30);
            out.push(tb);
            // refresh with an active bank
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800, SpeedGrade::Typ), format!("bank_state REFab {kind:?}"));
            let tm = tb.tm();
            if bad {
                tb.act(n, 0, 1);
                tb.cmd(n + tm.trcd as u64 + 4, Cmd::RefAb);
            } else {
                tb.cmd(n + 4, Cmd::RefAb);
            }
            tb.finish(n + 100, 30);
            out.push(tb);
        }
        // REFab on LPDDR2-N does not exist (NVM module); an undefined CKE-falling command code
        let (mut tb, n) = named(dev(Kind::S4, Density::Gb1, 800, SpeedGrade::Typ), "bank_state CKE falling command".into());
        tb.cke(n, false);
        if bad {
            // CS_n low with CA0..2 = H L L (a write) is not a power-down / self refresh / deep power-down entry
            tb.cmd(n, Cmd::Wr { ba: 0, col: 0, ap: false });
        }
        tb.finish(n + 6, 6);
        out.push(tb);
        out
    });
}
