// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases: clock, input / data-in pin timing, power-up and reset, parity detection, IEEE 1500 port timing.

use super::*;
use hbm2::{Bits, Mode, Options, Rule, Variant};

/// A power-up sequence with controlled waits (all in ps / clocks). `edges`: stable clocks before CKE HIGH; `mrs_at`: cycles after the CKE HIGH cycle of
/// the first MRS.
struct Pu {
    reset_low_ps: u64,
    cke_low_before_release_ps: u64,
    init3_ps: u64,
    edges: u64,
    mrs_at: u64,
}

fn power_up(p: Pu) -> Harness {
    let o = Options::fast_init(2_000_000, 2_000_000);
    let cfg = hbm2::Config::new(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", 0, o).unwrap();
    let mut h = Harness::new(cfg);
    let tck = h.tck;
    h.clock_on = true;
    // RESET_n LOW from t = 0. CKE is HIGH first (undefined inputs are allowed during reset), then LOW `cke_low_before_release_ps` before the release
    let release = p.reset_low_ps;
    let cke_fall_cycle = (release - p.cke_low_before_release_ps) / tck;
    while h.cyc < cke_fall_cycle {
        h.nop_cke(true);
    }
    // CKE changes at (rise - tCK/4) of the next cycle
    let cke_fall_t = h.rise_ps - tck / 4;
    let rel = cke_fall_t + p.cke_low_before_release_ps;
    while h.next_rise() < rel + tck {
        h.nop_cke(false);
    }
    h.at_time(rel, |p| p.reset_n = Bits::known(1));
    let _ = release;
    // tINIT3: CKE LOW; the clock is stopped until `edges` cycles before the CKE HIGH cycle
    let high_t = rel + p.init3_ps;
    let high_cycle = (high_t.saturating_sub(h.rise_ps)).div_ceil(tck) + h.cyc;
    h.clock_on = false;
    while h.cyc + p.edges < high_cycle {
        h.nop_cke(false);
    }
    h.clock_on = true;
    while h.cyc < high_cycle {
        h.nop_cke(false);
    }
    let n = h.exit();
    // first MRS
    h.until(n + p.mrs_at);
    h.mrs(1, 16);
    h.nops(20);
    h
}

/// Power-up with RESET_n released at exactly `rel` ps (CKE LOW from the start) and CKE HIGH at the rising edge of cycle `high_cycle`.
fn power_up_rel(rel: u64, high_cycle: u64) -> Harness {
    let o = Options::fast_init(2_000_000, 2_000_000);
    let cfg = hbm2::Config::new(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", 0, o).unwrap();
    let mut h = Harness::new(cfg);
    h.schedule(rel, |p| p.reset_n = Bits::known(1));
    while h.cyc < high_cycle {
        h.nop_cke(false);
    }
    let n = h.exit();
    h.until(n + 300);
    h.mrs(1, 16);
    h.nops(20);
    h
}

fn pu_default() -> Pu {
    Pu { reset_low_ps: 3_000_000, cke_low_before_release_ps: 100_000, init3_ps: 2_100_000, edges: 20, mrs_at: 300 }
}

pub fn pin_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();

    // ---- power-up (§4.1)
    // the fast power-up waits of the harness: tINIT1 = tINIT3 = 2 us, ps exact
    v.push(case(Rule::tINIT1, |bad| power_up_rel(2_000_000 - bad as u64, 4100)));
    v.push(case(Rule::tINIT2, |bad| power_up(Pu { cke_low_before_release_ps: 10_000 - bad as u64, ..pu_default() })));
    v.push(case(Rule::tINIT3, |bad| power_up_rel(4101 * 1000 - 2_000_000 + bad as u64, 4100)));
    v.push(case(Rule::tINIT4, |bad| power_up(Pu { edges: 10 - bad as u64, ..pu_default() })));
    v.push(case(Rule::tINIT5, |bad| {
        let tinit5 = hbm2::Config::new(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", 0, Options::default()).map(|_| 200).unwrap();
        power_up(Pu { mrs_at: tinit5 - bad as u64, ..pu_default() })
    }));
    v.push(case(Rule::tPW_RESET, |bad| {
        let mut h = pc(&[]);
        // a stable-power reset: RESET_n LOW for 2 us (the shortened tPW_RESET of the harness options) minus one ps when bad
        let t = h.rise_ps;
        h.at_time(t - 10, |p| p.cke = Bits::known(0));
        h.at_time(t, |p| p.reset_n = Bits::known(0));
        let rel = t + 2_000_000 - bad as u64;
        h.at_time(rel - 100_000, |p| p.cke = Bits::known(0));
        h.at_time(rel, |p| p.reset_n = Bits::known(1));
        h
    }));

    // ---- clock
    v.push(case(Rule::tCK, |bad| {
        let mut h = pc(&[]);
        let min = h.tck;
        h.tck = min - bad as u64;
        h.nops(3);
        h.tck = min;
        h.nops(3);
        h
    }));
    v.push(case(Rule::tCK, |bad| {
        let mut h = pc(&[]);
        let min = h.tck;
        h.tck = 20_000 + bad as u64;
        h.nops(3);
        h.tck = min;
        h.nops(3);
        h
    }));
    v.push(case_s(Rule::tCH, &[Rule::tCL], |bad| {
        let mut h = pc(&[]);
        // high 0.47 tCK is the limit: 469 ps is inside it (and the low time 531 ps then exceeds tCL max)
        h.high_ps = Some(470 - bad as u64);
        h.nops(4);
        h.high_ps = None;
        h.nops(3);
        h
    }));
    v.push(case_s(Rule::tCL, &[Rule::tCH], |bad| {
        let mut h = pc(&[]);
        h.high_ps = Some(530 + bad as u64);
        h.nops(4);
        h.high_ps = None;
        h.nops(3);
        h
    }));

    // ---- command / address pins
    v.push(case(Rule::tIS, |bad| {
        let mut h = pc(&[]);
        let tis = h.ch.cks().tis as u64;
        h.setup_ps = Some(tis - bad as u64);
        h.nops(3);
        h.setup_ps = None;
        h.nops(3);
        h
    }));
    v.push(case(Rule::tIH, |bad| {
        let mut h = pc(&[]);
        let tih = h.ch.cks().tih as u64;
        h.hold_ps = Some(tih - bad as u64);
        h.nops(3);
        h.hold_ps = None;
        h.nops(3);
        h
    }));
    v.push(case(Rule::tIPW, |bad| {
        let mut h = pc(&[]);
        let c = h.ch.cks().clone();
        // a pulse on a pin whose rising and falling samples agree: it starts tIH after the rising edge and lasts tIPW (one ps less when bad); it
        // ends at least tIS before the falling edge
        assert!(c.tih + c.tipw + c.tis <= (h.tck / 2) as i64);
        h.glitch = Some((c.tih as u64, (c.tipw - bad as i64) as u64));
        h.nops(3);
        h.glitch = None;
        h.nops(3);
        h
    }));

    // ---- data in
    let wr_case = |rule: Rule, shadows: &'static [Rule], f: fn(&mut WOpts, &hbm2::device::Cks, i64, bool)| {
        case_s(rule, shadows, move |bad| {
            let mut h = pc(&[]);
            let c = h.ch.cks().clone();
            let q = (h.tck / 4) as i64;
            let a = act_at(&mut h, 40, 0, 0, 1);
            h.until(a + 20);
            let mut o = WOpts::default();
            f(&mut o, &c, q, bad);
            let d = wdata(&h);
            h.wr_opts(0, 0, 1, false, &d, &o);
            settle(&mut h, 60);
            h
        })
    };
    v.push(wr_case(Rule::tDQSS, &[], |o, c, _q, bad| o.shift_all = c.tdqss_max + bad as i64));
    v.push(wr_case(Rule::tDQSS, &[], |o, c, _q, bad| o.shift_all = c.tdqss_min - bad as i64));
    v.push(wr_case(Rule::tDS, &[], |o, c, q, bad| o.shift_dqs = -(q - c.tds + bad as i64)));
    v.push(wr_case(Rule::tDH, &[], |o, c, q, bad| o.shift_dqs = q - c.tdh + bad as i64));
    v.push(wr_case(Rule::tDQSH, &[Rule::tDSH], |o, c, _q, bad| o.fall_shift = -(500 - c.tdqsh) - bad as i64));
    v.push(wr_case(Rule::tDQSL, &[Rule::tDSS], |o, c, _q, bad| o.fall_shift = (500 - c.tdqsl) + bad as i64));
    // tDSS / tDSH: the falling WDQS edge at exactly tDSS before / tDSH after a CK rising edge (dominated, see chk.rs DOMINATED)
    v.push(wr_case(Rule::tDSH, &[Rule::tDQSH, Rule::tDS, Rule::tDH, Rule::tDPW], |o, c, _q, bad| o.fall_shift = -(500 - c.tdsh) - bad as i64));
    v.push(wr_case(Rule::tDSS, &[Rule::tDQSL, Rule::tDS, Rule::tDH, Rule::tDPW], |o, c, _q, bad| o.fall_shift = (500 - c.tdss) + bad as i64));
    // HBM1 (tDQSS +-0.25 tCK): the strobe rising at the tDQSS limit with a 0.45 tCK pulse puts the falling edge exactly tDSH after / tDSS before a
    // CK rising edge, so these two limits are reachable in isolation there (JESD235 Table 48)
    let hbm1_wr = |rule: Rule, shadows: &'static [Rule], f: fn(&mut WOpts, &hbm2::device::Cks, i64, bool)| {
        case_s(rule, shadows, move |bad| {
            let mut h = mk(Variant::Hbm1, Mode::Legacy, "2Gb", "1.0G", &[("tRC", 20_000)], |s| {
                s.bl4 = true;
                s.bg = false;
            });
            let c = h.ch.cks().clone();
            let a = act_at(&mut h, 40, 0, 0, 1);
            h.until(a + 20);
            let mut o = WOpts::default();
            f(&mut o, &c, (h.tck / 2) as i64, bad);
            let d = wdata(&h);
            h.wr_opts(0, 0, 1, false, &d, &o);
            settle(&mut h, 60);
            h
        })
    };
    v.push(hbm1_wr(Rule::tDSH, &[Rule::tDQSH, Rule::tDS, Rule::tDH, Rule::tDPW], |o, c, half, bad| {
        o.shift_all = c.tdqss_min;
        o.fall_shift = -(half + c.tdqss_min - c.tdsh) - bad as i64;
    }));
    v.push(hbm1_wr(Rule::tDSS, &[Rule::tDQSL, Rule::tDS, Rule::tDH, Rule::tDPW], |o, c, half, bad| {
        o.shift_all = c.tdqss_max;
        o.fall_shift = half - c.tdss - c.tdqss_max + bad as i64;
    }));
    v.push(wr_case(Rule::tDPW, &[], |o, c, _q, bad| o.dq_late_beat = Some((1, 500 - c.tdpw + bad as i64))));
    v.push(wr_case(Rule::wdqs_missing, &[], |o, _c, _q, bad| o.no_strobe = bad));
    v.push(wr_case(Rule::wdqs_missing, &[], |o, _c, _q, bad| o.no_preamble = bad));
    v.push(wr_case(Rule::dq_unknown, &[], |o, _c, _q, bad| o.x_beat = if bad { Some(1) } else { None }));

    // ---- parity detection (§6.4)
    v.push(case(Rule::ca_parity_error, |bad| {
        let mut h = mk(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", &[("tRC", 20_000)], |s| s.ca_par = true);
        h.nops(10);
        h.bad_row_par = bad;
        h.nop();
        h.nops(10);
        h
    }));
    v.push(case(Rule::dq_parity_error, |bad| {
        let mut h = mk(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", &[("tRC", 20_000)], |s| {
            s.dq_par_w = true;
            s.pl = 1;
        });
        let a = act_at(&mut h, 40, 0, 0, 1);
        h.until(a + 20);
        let mut d = wdata(&h);
        d.par_bad = bad;
        h.wr(0, 0, 1, false, &d);
        settle(&mut h, 60);
        h
    }));

    // ---- IEEE 1500 port (§13.2.5 Table 105)
    v.push(case(Rule::tCKTP, |bad| {
        let mut h = pc(&[]);
        h.wsp_enable();
        let per = 20_000 - bad as u64;
        let t = h.wsp_t;
        h.wrck_pulse(t, per / 2);
        h.wrck_pulse(t + per, per / 2);
        h.wrck_pulse(t + 2 * per, per / 2);
        h
    }));
    v.push(case_s(Rule::tCKTPH, &[Rule::tCKTPL], |bad| {
        let mut h = pc(&[]);
        h.wsp_enable();
        let per = 40_000u64;
        let t = h.wsp_t;
        h.wrck_pulse(t, per / 2);
        h.wrck_pulse(t + per, 9_000 - bad as u64);
        h.wrck_pulse(t + 2 * per, per / 2);
        h
    }));
    v.push(case_s(Rule::tCKTPL, &[Rule::tCKTPH], |bad| {
        let mut h = pc(&[]);
        h.wsp_enable();
        let per = 40_000u64;
        let t = h.wsp_t;
        h.wrck_pulse(t, per / 2);
        h.wrck_pulse(t + per, 31_000 + bad as u64);
        h.wrck_pulse(t + 2 * per, per / 2);
        h
    }));
    v.push(case(Rule::tWRSTL, |bad| {
        let mut h = pc(&[]);
        h.wsp_enable();
        let t = h.next_rise();
        h.at_time(t, |p| p.wrst_n = Bits::known(0));
        h.at_time(t + 100_000 - bad as u64, |p| p.wrst_n = Bits::known(1));
        h
    }));
    v.push(case(Rule::tWINIT1, |bad| {
        let mut h = pc(&[]);
        let t = h.next_rise();
        h.at_time(t, |p| p.wrst_n = Bits::known(1));
        h.wrck_pulse(t + 60_000 - bad as u64, 20_000);
        h
    }));
    v.push(case(Rule::tRES, |bad| {
        let mut h = pc(&[]);
        h.wsp_enable();
        let per = 40_000;
        h.wsp_wir(per, op_wir(hbm2::port1500::op::HBM_RESET));
        h.wsp_dr(per, false, Some(1), 1, true);
        // the first update (falling edge of the last cycle) starts the reset; the second one, 2 cycles after `wsp_t` below, ends it
        let lim = h.ch.timings().ps("tPW_RESET") as u64;
        h.wsp_t += lim - bad as u64 - 2 * per;
        h.wsp_dr(per, false, Some(0), 1, true);
        h
    }));
    v.push(case(Rule::tMRSS, |bad| {
        let mut h = pc(&[]);
        h.wsp_enable();
        let per = 40_000;
        let tmod = h.ch.cks().tmod as u64;
        h.wsp_wir(per, op_wir(hbm2::port1500::op::MODE_REGISTER_DUMP_SET));
        h.mrs(1, 16);
        // the capture is `k` clocks after the MRS (CK stops during the port operation)
        h.nops(tmod - bad as u64);
        // CK stops here: the capture happens `0` (bad) or tMOD + 1 clocks after the MRS
        h.wsp_dr(per, true, None, 128, false);
        h
    }));
    v.push(case(Rule::tUPDMRS, |bad| {
        let mut h = pc(&[]);
        h.wsp_enable();
        let per = 40_000;
        h.wsp_wir(per, op_wir(hbm2::port1500::op::MODE_REGISTER_DUMP_SET));
        let bits = h.wsp_dr(per, true, None, 128, false);
        let v128 = Harness::wsp_bits_to_u128(&bits);
        h.wsp_wir(per, op_wir(hbm2::port1500::op::MODE_REGISTER_DUMP_SET));
        h.wsp_dr(per, true, None, 128, false);
        h.wsp_dr(per, false, Some(v128), 128, true);
        let n0 = h.ch.cycle();
        let lim = hbm2::timing::nck_ru(h.ch.timings().ps("tUPDMRS"), h.tck as i64) as u64;
        // CK is stopped during the port operation: the first command is allowed `tUPDMRS` clocks after the update
        h.until(n0 + lim - bad as u64);
        assert!(h.cyc <= n0 + lim - bad as u64, "the limit is below the idle time of the port");
        h.act(0, 0, 1);
        settle(&mut h, 4);
        h
    }));
    v.push(case(Rule::tSLREP, |bad| {
        let mut h = pc(&[]);
        h.wsp_enable();
        let per = 20_000;
        h.wsp_wir(per, op_wir(hbm2::port1500::op::SOFT_LANE_REPAIR));
        h.wsp_dr(per, true, None, 72, false);
        h.wsp_dr(per, false, Some(0xf_ffff_ffff_ffff_ffff_u128 & ((1u128 << 72) - 1)), 72, true);
        // the WIR update (falling edge of the 13th cycle from here) is exactly tSLREP - bad ps after the soft repair update
        let lim = h.ch.timings().ps("tSLREP") as u64;
        h.wsp_t = h.wsp_t + lim - bad as u64 - 13 * per;
        h.wsp_wir(per, op_wir(hbm2::port1500::op::BYPASS));
        h
    }));
    v.push(case(Rule::wsp_protocol, |bad| {
        let mut h = pc(&[]);
        h.wsp_enable();
        let per = 40_000;
        // WIR channel select 9 is reserved (Table 83)
        h.wsp_wir(per, if bad { 0x0900 } else { 0x0f00 });
        h
    }));
    v
}

fn op_wir(op: u8) -> u16 {
    0x0f00 | op as u16
}

