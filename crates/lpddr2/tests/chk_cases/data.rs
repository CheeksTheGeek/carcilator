// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases: write data path (DQS / DQ / DM input timing, JESD209-2F 5.5 Figs 41 / 42, Table 103) and four-state pin errors.

use super::{Case, SD_BINS};
use crate::common::*;
use lpddr2::{Bits, Cmd, Config, Density, Kind, Options, Rule, SpeedGrade, Timings, Width};

/// The configurations of the data path cases: (kind, width, rate).
fn sets() -> Vec<(Kind, Width, u32)> {
    let mut v: Vec<(Kind, Width, u32)> = SD_BINS.iter().map(|&r| (Kind::S4, Width::X16, r)).collect();
    v.push((Kind::S4, Width::X32, 800));
    v.push((Kind::S4, Width::X32, 1066));
    v.push((Kind::S2, Width::X16, 800));
    v.push((Kind::S2, Width::X32, 533));
    v
}

fn dev(s: (Kind, Width, u32), what: &str) -> (Tb, u64) {
    let c = Config::with_options(s.0, s.1, Density::Gb4, s.2, tck_of(s.2), SpeedGrade::Typ, Options::default()).unwrap();
    let (mut tb, n) = ready_cfg(c);
    tb.label = format!("{what} {:?} {:?} {}", s.0, s.1, s.2);
    (tb, n)
}

/// One BL4 write with the waveform `f` built from the timings; every lane is driven.
fn one_write(s: (Kind, Width, u32), what: &str, f: impl Fn(&mut Wv, &Timings, u64)) -> Tb {
    let (mut tb, n) = dev(s, what);
    let tm = tb.tm();
    let tck = tb.tck;
    tb.act(n, 1, 0x10);
    let w = n + tm.trcd as u64;
    tb.cmd(w, Cmd::Wr { ba: 1, col: 0, ap: false });
    let mut wv = Wv::pattern(tck, 4);
    wv.hold_last = Some(tck as i64 / 2);
    f(&mut wv, &tm, tck);
    let wl = tb.wl();
    tb.wave(w, wl, &wv);
    tb.finish(w + 30, 30);
    tb
}

/// The limit `x` ps for a positive scenario, `x - 1` for the negative one (one ps inside).
fn lo(x: u64, bad: bool) -> i64 {
    x as i64 - bad as i64
}

/// A scenario with the value `ok` or, when `bad`, the pin driven unknown.
fn xbits(bad: bool, v: u32, n: u32) -> Bits {
    if bad { Bits::x(n) } else { Bits::known(v) }
}

pub fn cases(v: &mut Vec<Case>) {
    // ---------------------------------------------------------------- tDQSS (min and max)
    case!(v, Rule::tDQSS, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            out.push(one_write(s, "tDQSS min", |w, tm, _| w.dqss = lo(tm.tdqss_min_ps, bad)));
            out.push(one_write(s, "tDQSS max", |w, tm, _| w.dqss = tm.tdqss_max_ps as i64 + bad as i64));
        }
        out
    });
    // ---------------------------------------------------------------- tWPRE
    case!(v, Rule::tWPRE, &[], |bad| {
        sets().into_iter().map(|s| one_write(s, "tWPRE", |w, tm, _| w.pre = lo(tm.twpre_ps, bad))).collect()
    });
    // ---------------------------------------------------------------- tDQSH (high pulse; the low pulse stays legal)
    case!(v, Rule::tDQSH, &[], |bad| {
        sets().into_iter().map(|s| one_write(s, "tDQSH", |w, tm, _| w.hi = lo(tm.tdqsh_ps, bad))).collect()
    });
    // ---------------------------------------------------------------- tDQSL (low pulse = tCK - high pulse)
    case!(v, Rule::tDQSL, &[], |bad| {
        sets().into_iter().map(|s| one_write(s, "tDQSL", |w, tm, tck| w.hi = (tck - tm.tdqsl_ps) as i64 + bad as i64)).collect()
    });
    // ---------------------------------------------------------------- tDSS: the DQS falling edge precedes the CK rising edge by tDSS (latest edge: tDQSS max)
    case!(v, Rule::tDSS, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                one_write(s, "tDSS", |w, tm, tck| {
                    w.dqss = tm.tdqss_max_ps as i64;
                    w.hi = 2 * tck as i64 - tm.tdss_ps as i64 - w.dqss + bad as i64;
                })
            })
            .collect()
    });
    // ---------------------------------------------------------------- tDSH: the DQS falling edge follows the CK rising edge by tDSH (earliest edge: tDQSS min)
    case!(v, Rule::tDSH, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                one_write(s, "tDSH", |w, tm, tck| {
                    w.dqss = tm.tdqss_min_ps as i64;
                    w.hi = tck as i64 + lo(tm.tdsh_ps, bad) - w.dqss;
                })
            })
            .collect()
    });
    // ---------------------------------------------------------------- tWPST: the DQS low time between two back to back bursts
    case!(v, Rule::tWPST, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = dev(s, "tWPST");
                let tm = tb.tm();
                let tck = tb.tck;
                tb.act(n, 1, 0x10);
                let w = n + tm.trcd as u64;
                let wl = tb.wl();
                // burst 1 at its latest strobe position; the DQS stays low after it
                let mut w1 = Wv::pattern(tck, 4);
                w1.dqss = tm.tdqss_max_ps as i64;
                w1.post = None;
                w1.x_end = false;
                // the second command follows after BL/2 = 2 clocks; its first rise is tWPST after the last fall of burst 1
                let mut w2 = Wv::pattern(tck, 4);
                let gap = lo(tm.twpst_ps, bad);
                w2.dqss = w1.dqss + w1.hi - tck as i64 + gap;
                w2.hold_last = Some(tck as i64 / 2);
                w2.setup = vec![Some(tm.tds_ps as i64); 4];
                w2.pre = gap;
                tb.cmd(w, Cmd::Wr { ba: 1, col: 0, ap: false });
                tb.wave(w, wl, &w1);
                tb.cmd(w + 2, Cmd::Wr { ba: 1, col: 4, ap: false });
                tb.wave(w + 2, wl, &w2);
                tb.finish(w + 40, 30);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- tDS: DQ / DM stable before the strobe edge
    case!(v, Rule::tDS, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            out.push(one_write(s, "tDS DQ", |w, tm, _| {
                let m = bus_mask(s.1);
                w.beats = [0u32, m, 0, m].iter().map(|&b| Bits::known(b)).collect();
                w.setup = vec![Some(lo(tm.tds_ps, bad)); 4];
            }));
            out.push(one_write(s, "tDS DM", |w, tm, _| {
                w.dm = [0u32, 0xF, 0, 0xF].iter().map(|&b| Bits::known(b & ((1 << s.1.lanes()) - 1))).collect();
                w.setup = vec![Some(lo(tm.tds_ps, bad)); 4];
            }));
        }
        out
    });
    // ---------------------------------------------------------------- tDH: DQ / DM held after the strobe edge (every beat, the last one separately)
    case!(v, Rule::tDH, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            // the next beat's data changes tDH after the strobe edge of the previous beat
            out.push(one_write(s, "tDH between beats", |w, tm, tck| {
                let m = bus_mask(s.1);
                w.beats = [0u32, m, 0, m].iter().map(|&b| Bits::known(b)).collect();
                let hold = lo(tm.tdh_ps, bad);
                // beat k (k >= 1) changes `hold` after the strobe of beat k - 1: setup_k = tCK / 2 - hold
                w.setup = vec![Some(tck as i64 / 2), Some(tck as i64 / 2 - hold), Some(tck as i64 - tck as i64 / 2 - hold), Some(tck as i64 / 2 - hold)];
            }));
            // after the last beat
            out.push(one_write(s, "tDH after the last beat", |w, tm, tck| {
                // the last beat changes exactly tDH after the strobe of beat 2 (odd beat: the edge gap is tCK / 2)
                let (h, t) = (tck as i64 / 2, tm.tdh_ps as i64);
                w.setup = vec![Some(h), Some(h - t), Some(tck as i64 - h - t), Some(h - t)];
                w.hold_last = Some(lo(tm.tdh_ps, bad));
            }));
            out.push(one_write(s, "tDH DM", |w, tm, tck| {
                w.dm = [0u32, 0xF, 0, 0xF].iter().map(|&b| Bits::known(b & ((1 << s.1.lanes()) - 1))).collect();
                let hold = lo(tm.tdh_ps, bad);
                w.setup = vec![Some(tck as i64 / 2), Some(tck as i64 / 2 - hold), Some(tck as i64 - tck as i64 / 2 - hold), Some(tck as i64 / 2 - hold)];
            }));
        }
        out
    });
    // ---------------------------------------------------------------- tDIPW: DQ / DM pulse width
    case!(v, Rule::tDIPW, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            for dm in [false, true] {
                out.push(one_write(s, if dm { "tDIPW DM" } else { "tDIPW DQ" }, |w, tm, tck| {
                    let m = bus_mask(s.1);
                    let half = tck as i64 / 2;
                    // beat 1 is a pulse between its change (setup tDS before its strobe) and the change of beat 2 (setup s2)
                    let s1 = tm.tds_ps as i64;
                    let s2 = s1 + (tck as i64 - half) - tm.tdipw_ps as i64 + bad as i64;
                    w.setup = vec![Some(tck as i64 / 2), Some(s1), Some(s2), None];
                    if dm {
                        w.dm = [0u32, 0xF, 0, 0].iter().map(|&b| Bits::known(b & ((1 << s.1.lanes()) - 1))).collect();
                    } else {
                        w.beats = [0u32, m, 0, 0].iter().map(|&b| Bits::known(b)).collect();
                    }
                }));
            }
        }
        out
    });
    // ---------------------------------------------------------------- x_on_pin: X / Z on sampled pins
    case!(v, Rule::x_on_pin, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            out.push(one_write(s, "x DQ", |w, _, _| w.beats[1] = xbits(bad, pat(1), 32)));
            out.push(one_write(s, "x DM", |w, _, _| w.dm[2] = xbits(bad, 0, 4)));
        }
        for s in [(Kind::S4, Width::X16, 800), (Kind::S2, Width::X32, 533)] {
            // CA at the rising edge of a command
            let (mut tb, n) = dev(s, "x CA rise");
            let t = tb.t_of(n);
            let q = tb.tck / 4;
            tb.clock_to(n);
            tb.at(t - q, Ev::Cs(false));
            tb.at(t - q, Ev::Ca(if bad { Bits::x(10) } else { Bits::known(0x3FF) }));
            tb.at(t + q + 1, Ev::Cs(true));
            tb.at(t + q + 1, Ev::Ca(Bits::known(0x3FF)));
            tb.finish(n, 10);
            out.push(tb);
            // CA at the falling edge of an MRR
            let (mut tb, n) = dev(s, "x CA fall");
            tb.cmd(n, Cmd::Mrr { ma: 0 });
            let h = tb.t_of(n) + tb.tck / 2;
            let q = tb.tck / 4;
            if bad {
                tb.at(h - q, Ev::Ca(Bits::x(10)));
            }
            tb.finish(n, 10);
            out.push(tb);
            // CS_n and CKE at a rising edge
            let (mut tb, n) = dev(s, "x CS_n");
            let t = tb.t_of(n);
            let q = tb.tck / 4;
            tb.clock_to(n);
            if bad {
                tb.at(t - q, Ev::CsB(Bits::x(1)));
                tb.at(t + q + 1, Ev::Cs(true));
            }
            tb.finish(n, 10);
            out.push(tb);
            let (mut tb, n) = dev(s, "x CKE");
            let t = tb.t_of(n);
            let q = tb.tck / 4;
            tb.clock_to(n);
            if bad {
                tb.at(t - q, Ev::CkeB(Bits::x(1)));
                tb.at(t + q + 1, Ev::Cke(true));
            }
            tb.finish(n, 10);
            out.push(tb);
        }
        out
    });
}
