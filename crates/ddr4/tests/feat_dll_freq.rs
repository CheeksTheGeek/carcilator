// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DLL-off mode and the DLL on/off switching procedure (§4.4, §4.5), input clock frequency change (§4.6) and the
//! temperature-controlled refresh / LP ASR checks (§4.8, §4.27.1).

mod common;
mod featutil;
use common::*;
use ddr4::features::temperature::{LpAsr, lpasr, refresh_hot};
use ddr4::{Addr, Bits, Density, Rule, Width, mr};
use featutil::*;

fn cl_code(cl: u32) -> u32 {
    code_for(0, "CAS Latency", |m| m == format!("CL {cl}"))
}

fn cwl_code(cwl: u32) -> u32 {
    code_for(2, "CAS Write Latency", |m| m.starts_with(&format!("CWL {cwl}:")))
}

fn rd0() -> Cmd {
    Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(false),
    }
}

/// Self refresh entry; the clock keeps running at the old rate for tCKSRE + 2 clocks. Returns the SRE edge.
fn sre(h: &mut Harness) -> u64 {
    h.cke = false;
    let e = h.tick(Cmd::Ref { bg0: false });
    h.until(e + nck(h, "tCKSRE") + 2);
    e
}

/// The clock changes to `period` ps in self refresh, runs `good` clocks at the new rate, SRX. Returns the SRX edge.
fn change_clock_and_exit(h: &mut Harness, sre_edge: u64, period: u32, good: u64) -> u64 {
    let _ = sre_edge;
    h.tck = period as u64;
    h.des(good);
    h.cke = true;
    h.tick(Cmd::Des)
}

// ------------------------------------------------------------------------------------------------ DLL off

/// The DLL on -> off switch of §4.4.2: MRS DLL off, tMOD, self refresh, clock to 8 ns, SRX, tXS_FAST, CL = 10 and
/// CWL = 9, then a read whose RL = AL + CL - 1 = 9. `period_after` is the new clock period in ps; `rtt_before`
/// leaves RTT_NOM enabled when the DLL is disabled.
fn dll_off_flow(period_after: u32, rtt_before: bool) -> Harness {
    let mut h = featured(Width::X8, Density::Gb8, "DDR4-1600K", 1250);
    h.init(&MrSetup::default());
    h.assert_clean();
    if rtt_before {
        let c = mrs_with(&h, 1, |op| set(op, 1, "RTT_NOM", 1));
        let m = h.tick(c);
        h.until(m + nck(&h, "tMOD"));
    }
    let c = mrs_with(&h, 1, |op| op & !1);
    let m = h.tick(c);
    h.until(m + nck(&h, "tMOD"));
    let s = sre(&mut h);
    h.until(s + nck(&h, "tCKESR") + 8);
    let srx = change_clock_and_exit(&mut h, s, period_after, 40);
    assert_eq!(h.dev.tck_ps(), period_after);
    // CL = 10 / CWL = 9 after tXS_FAST (MRS of CL and CWL are in the fast list)
    h.until(srx + nck(&h, "tXS_FAST(min)"));
    let c = mrs_with(&h, 0, |op| set(op, 0, "CAS Latency", cl_code(10)) & !(1 << 8));
    let m0 = h.tick(c);
    h.until(m0 + nck(&h, "tMRD"));
    let c = mrs_with(&h, 2, |op| set(op, 2, "CAS Write Latency", cwl_code(9)));
    let m2 = h.tick(c);
    h.until(m2 + nck(&h, "tMOD"));
    h
}

#[test]
fn dll_off_switch_and_read_latency() {
    let mut h = dll_off_flow(8000, false);
    h.assert_clean();
    assert!(!h.dev.mode_registers().dll_enable());
    let lat = *h.dev.latency();
    assert_eq!((lat.cl, lat.cwl, lat.rl()), (9, 9, 9), "RL = AL + CL - 1");
    h.dev.memory_mut().backdoor_write(
        Addr {
            bg: 0,
            ba: 0,
            row: 1,
            col: 0,
        },
        &[1, 2, 3, 4, 5, 6, 7, 8],
    );
    let a = h.tick(act0());
    h.until(a + h.dev.timings().core.trcd.nck as u64);
    let r = h.tick(rd0());
    h.des(30);
    h.assert_clean();
    let reads = h.take_reads();
    assert_eq!(reads.len(), 8);
    assert_eq!(reads[0].0, r + 9, "first data beat RL = 9 clocks after the read");
    assert_eq!(reads[0].1.val, 1);
}

/// Speed-bin CL/CWL do not apply in DLL-off mode (only CL = 10 / CWL = 9); other values are reported.
#[test]
fn dll_off_only_supports_cl_10_and_cwl_9() {
    let mut h = dll_off_flow(8000, false);
    let c = mrs_with(&h, 0, |op| set(op, 0, "CAS Latency", cl_code(11)));
    h.tick(c);
    h.des(30);
    assert_eq!(h.rules(), [Rule::mr_cl].into_iter().collect());
    // and a read with the wrong CL is reported by the DLL feature
    h.clear();
    let a = h.tick(act0());
    h.until(a + h.dev.timings().core.trcd.nck as u64);
    h.tick(rd0());
    h.des(30);
    assert!(h.rules().contains(&Rule::dll_off), "{}", h.fmt_viol());
}

/// DLL off -> on (§4.4.3): MR1 A0 = 1, tMRD, MR0 A8 = 1 (DLL reset); a read before the reset or inside tDLLK is
/// reported.
#[test]
fn dll_off_to_on_needs_the_dll_reset_and_tdllk() {
    let run = |reset: bool, wait: i64| {
        let mut h = featured(Width::X8, Density::Gb8, "DDR4-2400R", 833);
        h.init(&MrSetup::default());
        h.assert_clean();
        let c = mrs_with(&h, 1, |op| op & !1);
        let m = h.tick(c);
        h.until(m + nck(&h, "tMOD"));
        let c = mrs_with(&h, 1, |op| op | 1);
        let m1 = h.tick(c);
        h.until(m1 + nck(&h, "tMRD"));
        let mut dllrst = m1;
        if reset {
            let c = mrs_with(&h, 0, |op| op | (1 << 8));
            dllrst = h.tick(c);
        }
        h.until(dllrst + nck(&h, "tMOD") + 1);
        let a = h.tick(act0());
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        let tdllk = nck(&h, "tDLLK") as i64;
        h.until((dllrst as i64 + tdllk + wait).max(h.dev.cycle() as i64 + 1) as u64);
        h.tick(rd0());
        h.des(30);
        h
    };
    // reset, read exactly tDLLK later: clean; one clock earlier: tDLLK (the core's rule)
    run(true, 0).assert_clean();
    assert_eq!(run(true, -1).rules(), [Rule::tDLLK].into_iter().collect());
    // never reset: the read is reported
    let h = run(false, 0);
    assert_eq!(h.rules(), [Rule::tDLLK].into_iter().collect(), "{}", h.fmt_viol());
}

fn dll_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // The DLL-off clock period is tCK(DLL_OFF) = 8 ns .. 20 ns.
    case!(Rule::tCK_DLL_OFF, &[], |bad| {
        let mut h = dll_off_flow(8000 - bad as u32, false);
        h.des(4);
        h
    });
    // RTT_NOM disabled before the MRS that disables the DLL.
    case!(Rule::dll_off, &[], |bad| {
        let mut h = dll_off_flow(8000, bad);
        h.des(4);
        h
    });
    v
}

#[test]
fn chk_dll_rules() {
    run_cases_both(dll_cases);
}

/// DLL off -> on, then power-down entry: not before tDLLK after the DLL reset (§4.4.3 step 5).
#[test]
fn power_down_entry_after_the_dll_reset_waits_tdllk() {
    for bad in [false, true] {
        let mut h = featured(Width::X8, Density::Gb8, "DDR4-2400R", 833);
        h.init(&MrSetup::default());
        h.assert_clean();
        let c = mrs_with(&h, 1, |op| op & !1);
        let m = h.tick(c);
        h.until(m + nck(&h, "tMOD"));
        let c = mrs_with(&h, 1, |op| op | 1);
        let m1 = h.tick(c);
        h.until(m1 + nck(&h, "tMRD"));
        let c = mrs_with(&h, 0, |op| op | (1 << 8));
        let dllrst = h.tick(c);
        h.until(dllrst + nck(&h, "tDLLK") - bad as u64);
        h.cke = false;
        h.tick(Cmd::Des);
        h.des(4);
        let want: std::collections::BTreeSet<Rule> = if bad {
            [Rule::tDLLK].into_iter().collect()
        } else {
            Default::default()
        };
        assert_eq!(h.rules(), want, "bad {bad}: {}", h.fmt_viol());
    }
}

/// The upper bound of tCK(DLL_OFF) (20 ns) to the ps; `dll_cases` pins the lower one (8 ns).
#[test]
fn dll_off_clock_period_max_is_pinned() {
    let run = |bad: bool| {
        let mut h = dll_off_flow(20_000 + bad as u32, false);
        h.des(4);
        h
    };
    run(false).assert_clean();
    let h = run(true);
    assert_eq!(
        h.rules(),
        [Rule::tCK_DLL_OFF].into_iter().collect(),
        "{}",
        h.fmt_viol()
    );
}

#[test]
fn chk_dll_rules_are_covered() {
    assert_covers(&dll_cases(), &[Rule::tCK_DLL_OFF, Rule::dll_off]);
}

// ------------------------------------------------------------------------------------------------ frequency change

/// The new clock is accepted once it has been stable for tCKSRX = 10 ns (5 tCK minimum): 16 clocks at 625 ps, not 15.
#[test]
fn frequency_change_needs_tcksrx_of_stable_clock() {
    for (good, accepted) in [(16u64, true), (15, false)] {
        let mut h = featured(Width::X8, Density::Gb8, "DDR4-3200AA", 938);
        h.init(&MrSetup::default());
        h.assert_clean();
        let s = sre(&mut h);
        h.until(s + nck(&h, "tCKESR") + 4);
        change_clock_and_exit(&mut h, s, 625, good);
        assert_eq!(h.dev.tck_ps() == 625, accepted, "{good} good clocks");
    }
}

/// DDR4-3200AA initialized at 938 ps (DDR4-2133 timing), self refresh, clock to 625 ps, SRX, MR updates.
fn freq_flow(update: bool, pl: bool, outside_sr: bool) -> Harness {
    freq_flow_with(update, pl, outside_sr, 0)
}

/// `tccd_delta` offsets the MR6 tCCD_L code programmed for the new clock (0 = the new clock's tCCD_L).
fn freq_flow_with(update: bool, pl: bool, outside_sr: bool, tccd_delta: i32) -> Harness {
    let mut h = featured(Width::X8, Density::Gb8, "DDR4-3200AA", 938);
    h.init(&MrSetup {
        pl: pl as u32,
        ..MrSetup::default()
    });
    h.assert_clean();
    if outside_sr {
        // 8 clocks at the new rate in normal operation
        h.tck = 625;
        h.des(8);
        return h;
    }
    // MR6 (tCCD_L for the new clock) before the self refresh entry: the DLL relocks automatically at the exit
    let new = ddr4::Config {
        tck_ps: 625,
        ..h.dev.config().clone()
    };
    let tccd = (ddr4::Timings::resolve(&new).t("tCCD_L").nck as i32 + tccd_delta) as u32;
    if update {
        let c = mrs_with(&h, 6, |op| {
            set(
                op,
                6,
                "tCCD_L",
                code_for(6, "tCCD_L", |m| m.starts_with(&format!("tCCD_L min {tccd} "))),
            )
        });
        let m6 = h.tick(c);
        h.until(m6 + nck(&h, "tMOD"));
    }
    let s = sre(&mut h);
    h.until(s + nck(&h, "tCKESR") + 4);
    let srx = change_clock_and_exit(&mut h, s, 625, 40);
    assert_eq!(h.dev.tck_ps(), 625);
    h.until(srx + nck(&h, "tXS_FAST(min)"));
    if update {
        // CL, CWL, WR/RTP and tCCD_L for the new clock
        let tm = h.dev.timings().clone();
        let cl = ddr4::speedbin::legal_cls(&ddr4::Config {
            tck_ps: 625,
            ..h.dev.config().clone()
        })[0];
        let cwl = ddr4::speedbin::legal_cwls(
            &ddr4::Config {
                tck_ps: 625,
                ..h.dev.config().clone()
            },
            false,
        )[0];
        let wr_min = tm.t("tWR").nck as u32;
        let wr_code = (0..9)
            .find(|&c| {
                let m = mr::meaning(mr::field(0, "WR and RTP"), set(0, 0, "WR and RTP", c)).unwrap();
                let wr: u32 = m[3..].split(',').next().unwrap().parse().unwrap();
                let rtp: u32 = m.rsplit('=').next().unwrap().parse().unwrap();
                wr >= wr_min && rtp >= tm.t("tRTP").nck as u32
            })
            .unwrap();
        let c = mrs_with(&h, 0, |op| {
            set(set(op, 0, "CAS Latency", cl_code(cl)), 0, "WR and RTP", wr_code) & !(1 << 8)
        });
        let m0 = h.tick(c);
        h.until(m0 + nck(&h, "tMRD"));
        let c = mrs_with(&h, 2, |op| set(op, 2, "CAS Write Latency", cwl_code(cwl)));
        let m2 = h.tick(c);
        h.until(m2 + nck(&h, "tMOD"));
    }
    // every command class is allowed tXSDLL (>= tXS) after SRX
    let ready = srx + nck(&h, "tXSDLL").max(nck(&h, "tXS"));
    h.until(ready.max(h.dev.cycle() + 1));
    h
}

#[test]
fn frequency_change_in_self_refresh_re_resolves_the_timings() {
    let before = {
        let h = featured(Width::X8, Density::Gb8, "DDR4-3200AA", 938);
        h.dev.timings().t("tRFC1(min)").nck
    };
    let mut h = freq_flow(true, false, false);
    h.assert_clean();
    assert_eq!(h.dev.tck_ps(), 625);
    assert!(h.dev.timings().t("tRFC1(min)").nck > before, "nCK limits follow the new clock");
    // normal operation at the new clock: ACT, WR, RD work and are clean
    let a = h.tick(act0());
    h.until(a + h.dev.timings().core.trcd.nck as u64);
    let data: Vec<u32> = (1..=8).collect();
    let w = h.write(
        Cmd::Wr {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
        &data,
        &WriteOpts::default(),
    );
    let lat = *h.dev.latency();
    h.until(w + (lat.wl() + 4 + h.dev.timings().t("tWTR_L").nck) as u64);
    h.tick(rd0());
    h.des(80);
    h.assert_clean();
    let reads = h.take_reads();
    assert_eq!(reads.iter().map(|r| r.1.val).collect::<Vec<_>>(), data);
}

fn freq_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // The MR settings (CL, CWL, WR/RTP, tCCD_L) must be updated for the new clock before the DRAM leaves IDLE.
    case!(Rule::freq_change, &[], |bad| {
        let mut h = freq_flow(!bad, false, false);
        h.tick(act0());
        h.des(4);
        h
    });
    v
}

#[test]
fn chk_freq_change_rules() {
    run_cases_both(freq_cases);
}

#[test]
fn chk_freq_change_rules_are_covered() {
    assert_covers(&freq_cases(), &[Rule::freq_change]);
}

/// MR6 tCCD_L must be at least the new clock's tCCD_L: one code below it is reported, the limit itself is clean.
#[test]
fn frequency_change_pins_the_mr6_tccd_l_minimum() {
    for delta in [0, -1] {
        let mut h = freq_flow_with(true, false, false, delta);
        h.tick(act0());
        h.des(4);
        if delta == 0 {
            h.assert_clean();
        } else {
            assert_eq!(h.rules(), [Rule::freq_change].into_iter().collect(), "{}", h.fmt_viol());
        }
    }
}

/// A new clock period outside self refresh is reported (the core reports the periods as tCK(abs) as well).
#[test]
fn frequency_change_outside_self_refresh_is_reported() {
    let h = freq_flow(true, false, true);
    let r = h.rules();
    assert!(r.contains(&Rule::freq_change), "{}", h.fmt_viol());
    assert!(r.contains(&Rule::tCK_abs));
}

/// CA parity latency must be disabled while the clock rate changes (§4.6).
#[test]
fn frequency_change_with_ca_parity_enabled_is_reported() {
    let h = freq_flow(true, true, false);
    assert!(h.rules().contains(&Rule::freq_change), "{}", h.fmt_viol());
}

/// New clocks faster than the speed bin are reported and not applied.
#[test]
fn frequency_change_beyond_the_speed_bin_is_reported() {
    let mut h = featured(Width::X8, Density::Gb8, "DDR4-2400R", 938);
    h.init(&MrSetup::default());
    let s = sre(&mut h);
    h.until(s + nck(&h, "tCKESR") + 4);
    change_clock_and_exit(&mut h, s, 700, 40);
    assert!(h.rules().contains(&Rule::freq_change), "{}", h.fmt_viol());
}

/// An MR6 write after the SR exit needs an MR0 DLL reset before the next read.
#[test]
fn mr6_after_self_refresh_exit_needs_a_dll_reset() {
    let mut h = freq_flow(true, false, false);
    let c = mrs_with(&h, 6, |op| op ^ (1 << 10));
    let m = h.tick(c);
    h.until(m + nck(&h, "tMOD"));
    let a = h.tick(act0());
    h.until(a + h.dev.timings().core.trcd.nck as u64 + 1);
    h.tick(rd0());
    h.des(30);
    assert!(h.rules().contains(&Rule::freq_change), "{}", h.fmt_viol());
}

// ------------------------------------------------------------------------------------------------ temperature

#[test]
fn temperature_selects_the_refresh_range() {
    let mut h = ready24();
    assert_eq!(h.dev.temperature_c(), 25);
    let normal = h.dev.timings().t("tREFI1").ps;
    h.dev.set_temperature_c(90);
    h.des(2);
    let hot = h.dev.timings().t("tREFI1").ps;
    assert_eq!(hot * 2, normal, "85-95 C: tREFI is halved (Table 168 note 6)");
    h.dev.set_temperature_c(30);
    h.des(2);
    assert_eq!(h.dev.timings().t("tREFI1").ps, normal);
    h.assert_clean();
    // Options::hot is the initial temperature
    let opts = ddr4::Options {
        hot: true,
        ..ddr4::Options::fast_init(20_000, 20_000)
    };
    let mut h2 = featured_opts(Width::X8, Density::Gb8, "DDR4-2400R", 833, opts);
    assert_eq!(h2.dev.temperature_c(), 90);
    h2.init(&MrSetup::default());
    assert_eq!(h2.dev.timings().t("tREFI1").ps, normal / 2);
}

#[test]
fn tcr_extended_mode_uses_the_extended_trefi_at_any_temperature() {
    assert!(refresh_hot(25, 1 << 3 | 1 << 2));
    assert!(!refresh_hot(25, 1 << 3));
    assert!(!refresh_hot(25, 1 << 2), "A2 only counts with TCR enabled (A3)");
    assert!(refresh_hot(86, 0));
    let mut h = ready24();
    let normal = h.dev.timings().t("tREFI1").ps;
    let c = mrs_with(&h, 4, |op| op | 1 << 3 | 1 << 2);
    h.tick(c);
    h.des(2);
    assert_eq!(h.dev.timings().t("tREFI1").ps * 2, normal);
}

/// The refresh obligation follows the temperature: at 90 C a 40 us gap without REF postpones more than 8 REF.
#[test]
fn hot_device_needs_twice_the_refresh_rate() {
    for (temp, want) in [(25, false), (90, true)] {
        let mut h = ready24();
        h.dev.set_temperature_c(temp);
        h.des(2);
        // 40 us at 833 ps = 48000 clocks; the debt limit is 9 x tREFI = 70 us (35 us when hot)
        h.des(48_000);
        assert_eq!(
            h.rules().contains(&Rule::tREFI_postpone),
            want,
            "{temp} C: {}",
            h.fmt_viol()
        );
    }
}

fn temp_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // TCR normal mode guarantees TCASE <= 85 C.
    case!(Rule::temp_range, &[], |bad| {
        let mut h = ready24();
        let c = mrs_with(&h, 4, |op| op | 1 << 3);
        let m = h.tick(c);
        h.until(m + nck(&h, "tMOD"));
        h.dev.set_temperature_c(85 + bad as i32);
        h.des(4);
        h
    });
    v
}

#[test]
fn chk_temperature_rules() {
    run_cases_both(temp_cases);
}

#[test]
fn chk_temperature_rules_are_covered() {
    assert_covers(&temp_cases(), &[Rule::temp_range]);
}

#[test]
fn lp_asr_modes_decode_and_check_the_self_refresh_temperature() {
    assert_eq!(lpasr(0b00 << 6), LpAsr::ManualNormal);
    assert_eq!(lpasr(0b10 << 6), LpAsr::ManualExtended);
    assert_eq!(lpasr(0b01 << 6), LpAsr::ManualReduced);
    assert_eq!(lpasr(0b11 << 6), LpAsr::Auto);
    // the generated MR2 table agrees with the bit order used here
    let f = mr::field(2, "Low Power");
    assert_eq!(mr::encode_field(f, 0, 0b10), 1 << 7);
    for (mode, peak, want) in [
        (0b01u32, 50, true),   // manual reduced (<= 45 C)
        (0b01, 45, false),
        (0b00, 86, true), // manual normal (<= 85 C)
        (0b00, 85, false),
        (0b10, 96, true), // manual extended (<= 95 C)
        (0b10, 95, false),
        (0b11, 95, false), // ASR: all ranges
    ] {
        let mut h = ready24();
        let c = mrs_with(&h, 2, |op| (op & !(3 << 6)) | (mode << 6));
        let m = h.tick(c);
        h.until(m + nck(&h, "tMOD"));
        h.cke = false;
        let s = h.tick(Cmd::Ref { bg0: false });
        h.until(s + nck(&h, "tCKESR") + 4);
        h.dev.set_temperature_c(peak);
        h.cke = true;
        h.tick(Cmd::Des);
        h.des(4);
        assert_eq!(
            h.rules().contains(&Rule::temp_range),
            want,
            "mode {mode:02b} at {peak} C: {}",
            h.fmt_viol()
        );
    }
}

/// A RESET_n while the clock runs at a DLL-off period (8 ns): 10 ns of stable clock is one period there, so the
/// "5 tCK" half of INIT(clock stable) binds: CKE high at the 5th clock after RESET_n is clean, at the 4th it is not.
#[test]
fn reset_with_a_slow_dll_off_clock_needs_five_stable_clocks() {
    for bad in [false, true] {
        let mut h = dll_off_flow(8000, false);
        h.des(4);
        h.assert_clean();
        let t = h.clock_to(h.t + 200_000);
        h.at(t, |p| p.cke = Bits::known(0));
        h.cke = false;
        let t = h.clock_to(t + 50_000);
        h.at(t, |p| p.reset_n = Bits::known(0));
        let t = h.clock_to(t + 100_000);
        h.at(t, |p| p.reset_n = Bits::known(1));
        let c = h.dev.cycle();
        h.until(c + 4 + !bad as u64);
        h.cke = true;
        h.tick(Cmd::Des);
        h.des(2);
        let r = h.rules();
        assert_eq!(r.contains(&Rule::init_clock), bad, "{}", h.fmt_viol());
        assert!(!r.contains(&Rule::init_reset_to_cke), "{}", h.fmt_viol());
    }
}
