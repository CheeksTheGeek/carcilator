// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Negative and at-limit scenarios of the checker rules that the one-clock `chk` pattern of tests/rules.rs cannot reach: pin-level timing driven at
//! picosecond resolution (tAS, tAH, tCK, tCH, tCL, X pins), WCK stop / restart, long waits (tPD, tABREF), clock stop (tCKSRX) and so on.
//! Where a limit is measured against a time the bench does not choose (the last WCK crossing), the expected verdict is computed from the pins' own
//! timeline in picoseconds and compared with the device's for a sweep that crosses the limit.

use super::ctl::*;
use super::*;
use gddr6::command::WKind;
use std::collections::BTreeSet;

type Cov = BTreeSet<Rule>;

fn fresh() -> Bench {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.bring_up(false);
    b.violations();
    b
}

fn nck(b: &Bench, n: &str) -> u64 {
    b.dev.timings().nck(n) as u64
}

fn names(r: &[Rule]) -> Vec<&'static str> {
    r.iter().map(|x| x.name()).collect()
}

fn act(bank: u8) -> Cmd {
    Cmd::Act { bank, row: 0x10 + bank as u32 }
}

fn rd(bank: u8) -> Cmd {
    Cmd::Rd { bank, col: 1, ap: false, ce: true }
}

fn wr(bank: u8, kind: WKind) -> Cmd {
    Cmd::Wr { kind, bank, col: 1, ap: false, ce: true }
}

/// The smallest `n` in `lo..=hi` for which `viol(n)` is false; every smaller value must violate and every larger one must not.
fn boundary(what: &str, lo: u64, hi: u64, viol: impl Fn(u64) -> bool) -> u64 {
    let v: Vec<bool> = (lo..=hi).map(&viol).collect();
    let k = v.iter().position(|x| !*x).unwrap_or_else(|| panic!("{what}: violated for every n in {lo}..={hi}"));
    assert!(k > 0, "{what}: the limit is at or below the first probe {lo}");
    assert!(v[..k].iter().all(|x| *x) && v[k..].iter().all(|x| !*x), "{what}: not monotone: {v:?}");
    lo + k as u64
}

// ---------------------------------------------------------------------------------------------------------------------------------------------- pin level

/// A bench frozen on a CK rising edge `t0` (the device has just seen it); the caller drives CK and CA itself with `drive` / `ck`.
fn frozen() -> (Bench, u64) {
    let mut b = fresh();
    while !b.t.is_multiple_of(b.tck) {
        b.step();
    }
    assert_eq!(b.p.ck_t.val & 1, 1, "bench is not on a rising edge");
    b.ck_run = false;
    b.hold_ca = true;
    b.violations();
    let t = b.t;
    (b, t)
}

fn drive(b: &mut Bench, t: u64, f: impl FnOnce(&mut PinsIn)) {
    assert!(t >= b.t, "pin event in the past: {t} < {}", b.t);
    f(&mut b.p);
    b.t = t;
    b.eval();
}

fn ck(b: &mut Bench, t: u64, hi: bool) {
    drive(b, t, |p| {
        p.ck_t = Bits::known(hi as u32);
        p.ck_c = Bits::known(!hi as u32);
    });
}

fn rules_of(b: &mut Bench) -> Vec<Rule> {
    let mut r = b.rules();
    r.sort();
    r.dedup();
    r
}

fn ps_min(b: &Bench, row: &str) -> u64 {
    b.dev.timings().row(row).unwrap().min.unwrap().ps
}

/// CA toggles `d` ps before the CK edge: rising (`rise` = true) or falling.
fn setup_case(d: u64, rise: bool) -> Vec<Rule> {
    let (mut b, t0) = frozen();
    let (fall, next_rise) = (t0 + b.tck / 2, t0 + b.tck);
    if rise {
        ck(&mut b, fall, false);
        drive(&mut b, next_rise - d, |p| p.ch[0].ca = Bits::known(p.ch[0].ca.val ^ 1));
        ck(&mut b, next_rise, true);
    } else {
        drive(&mut b, fall - d, |p| p.ch[0].ca = Bits::known(p.ch[0].ca.val ^ 1));
        ck(&mut b, fall, false);
    }
    rules_of(&mut b)
}

/// CA toggles `d` ps after the CK rising edge.
fn hold_case(d: u64, after_fall: bool) -> Vec<Rule> {
    let (mut b, t0) = frozen();
    let tck = b.tck;
    if after_fall {
        ck(&mut b, t0 + tck / 2, false);
        drive(&mut b, t0 + tck / 2 + d, |p| p.ch[0].ca = Bits::known(p.ch[0].ca.val ^ 1));
    } else {
        drive(&mut b, t0 + d, |p| p.ch[0].ca = Bits::known(p.ch[0].ca.val ^ 1));
    }
    b.run_until_pins(t0 + tck / 2 + 200);
    rules_of(&mut b)
}

impl Bench {
    /// Advance the device time to `t` without touching any pin.
    fn run_until_pins(&mut self, t: u64) {
        self.t = t;
        self.eval();
    }
}

/// CK high for `hi` ps then low for `lo` ps, from the rising edge t0 (the next rising edge is at t0 + hi + lo).
fn clock_case(hi: u64, lo: u64) -> Vec<Rule> {
    let (mut b, t0) = frozen();
    ck(&mut b, t0 + hi, false);
    ck(&mut b, t0 + hi + lo, true);
    rules_of(&mut b)
}

fn pins_x(rule: Rule) -> bool {
    // CK_t / CK_c unknown while the clock runs, RESET_n unknown, CKE_n unknown, CA unknown at a command
    let (mut b, t0) = frozen();
    let tck = b.tck;
    match rule {
        Rule::x_clock => {
            ck(&mut b, t0 + tck / 2, false);
            drive(&mut b, t0 + tck - 100, |p| p.ck_t = Bits::x(1));
        }
        Rule::x_cmd => {
            ck(&mut b, t0 + tck / 2, false);
            drive(&mut b, t0 + tck - 124, |p| p.ch[0].ca = Bits::x(11));
            ck(&mut b, t0 + tck, true);
            ck(&mut b, t0 + tck + tck / 2, false);
        }
        _ => unreachable!(),
    }
    b.rules().contains(&rule)
}

fn pin_rules(cov: &mut Cov) {
    let (b0, _) = frozen();
    let tck = b0.tck;
    let (tas, tah) = (b0.dev.timings().ps("tAS"), b0.dev.timings().ps("tAH"));
    let (tch, tcl) = (ps_min(&b0, "tCH"), ps_min(&b0, "tCL"));
    let tckmin = b0.dev.timings().ps("tCK");
    // tAS: CA toggles exactly tAS before the edge passes, one ps later is reported (rising and falling edge)
    for rise in [true, false] {
        let (ok, bad) = (setup_case(tas, rise), setup_case(tas - 1, rise));
        assert!(!ok.contains(&Rule::tAS) && bad.contains(&Rule::tAS), "tAS rise {rise}: {:?} / {:?}", names(&ok), names(&bad));
    }
    cov.insert(Rule::tAS);
    // tAH: CA toggles exactly tAH after the edge passes, one ps earlier is reported (after the rising and after the falling edge)
    for fall in [false, true] {
        let (ok, bad) = (hold_case(tah, fall), hold_case(tah - 1, fall));
        assert!(!ok.contains(&Rule::tAH) && bad.contains(&Rule::tAH), "tAH after fall {fall}: {:?} / {:?}", names(&ok), names(&bad));
    }
    cov.insert(Rule::tAH);
    // tCH / tCL: high (low) time exactly the minimum passes, one ps less is reported
    let (ok, bad) = (clock_case(tch, tck - tch), clock_case(tch - 1, tck - tch + 1));
    assert!(!ok.contains(&Rule::tCH) && bad.contains(&Rule::tCH), "tCH: {:?} / {:?}", names(&ok), names(&bad));
    cov.insert(Rule::tCH);
    let (ok, bad) = (clock_case(tck - tcl, tcl), clock_case(tck - tcl + 1, tcl - 1));
    assert!(!ok.contains(&Rule::tCL) && bad.contains(&Rule::tCL), "tCL: {:?} / {:?}", names(&ok), names(&bad));
    cov.insert(Rule::tCL);
    // the maximum sides: high (low) time of exactly 55 % passes, one ps more is reported
    let (tchmax, tclmax) = (b0.dev.timings().max("tCH").ps, b0.dev.timings().max("tCL").ps);
    let (ok, bad) = (clock_case(tchmax, tck - tchmax), clock_case(tchmax + 1, tck - tchmax - 1));
    assert!(!ok.contains(&Rule::tCH) && bad.contains(&Rule::tCH), "tCH(max): {:?} / {:?}", names(&ok), names(&bad));
    let (ok, bad) = (clock_case(tck - tclmax, tclmax), clock_case(tck - tclmax - 1, tclmax + 1));
    assert!(!ok.contains(&Rule::tCL) && bad.contains(&Rule::tCL), "tCL(max): {:?} / {:?}", names(&ok), names(&bad));
    // tCK(min): the period is the smallest whole ps whose value is at least 98 % of tCK(min) (the 2 % allowance is defined here)
    let p0 = boundary("tCK(min)", tckmin * 9 / 10, tckmin, |p| clock_case(p / 2, p - p / 2).contains(&Rule::tCK_min));
    assert_eq!(p0, (tckmin * 980).div_ceil(1000), "smallest legal CK period");
    cov.insert(Rule::tCK_min);
    // X on CK and on the command pins
    assert!(pins_x(Rule::x_clock));
    cov.insert(Rule::x_clock);
    assert!(pins_x(Rule::x_cmd));
    let (mut b, t0) = frozen();
    let tck = b.tck;
    drive(&mut b, t0 + 100, |p| p.ch[0].cke_n = Bits::x(1));
    ck(&mut b, t0 + tck / 2, false);
    ck(&mut b, t0 + tck, true);
    ck(&mut b, t0 + tck + tck / 2, false);
    assert!(b.rules().contains(&Rule::x_cmd), "CKE_n X");
    cov.insert(Rule::x_cmd);
}

// ---------------------------------------------------------------------------------------------------------------------------------------------- WCK stop

/// The latest WCK crossing of channel 0.
fn last_wck_event(b: &Bench) -> u64 {
    (0..2).filter_map(|l| b.dev.lane_last_event_ps(0, l)).max().expect("no WCK crossing seen")
}

/// MRS entering WCK2CK training `n` clocks after the WCK stop: (reported tWCK2MRS, the stop-to-MRS time in ps).
fn wck2mrs_case(n: u64) -> (bool, i64) {
    let mut b = fresh();
    b.wck_on = false;
    b.run_cycles(3);
    let last = last_wck_event(&b) as i64;
    let at = b.next_free(0) + n * b.tck;
    b.issue_at(0, Cmd::Mrs { mr: 10, op: 1 << 8 }, at);
    b.drain();
    // the device processes the command at the falling edge of its cycle
    let t_mrs = (at + b.tck / 2) as i64;
    (b.rules().contains(&Rule::tWCK2MRS), t_mrs - last)
}

/// WCK restarted `n` clocks after the MRS that entered training with WCK stopped: (reported tMRSTWCK, MRS-to-first-WCK-rise in ps).
fn mrstwck_case(n: u64) -> (bool, i64) {
    let mut b = fresh();
    b.wck_on = false;
    b.run_cycles(120);
    let at = b.next_free(0) + 4 * b.tck;
    b.issue_at(0, Cmd::Mrs { mr: 10, op: 1 << 8 }, at);
    b.drain();
    let t_mrs = (at + b.tck / 2) as i64;
    b.run_until(at + n * b.tck);
    b.violations();
    let before = b.dev.lane_last_event_ps(0, 0);
    b.wck_on = true;
    let mut first = None;
    for _ in 0..16 {
        b.step();
        let e = b.dev.lane_last_event_ps(0, 0);
        if e != before {
            first = e;
            break;
        }
    }
    let first = first.expect("WCK did not toggle") as i64;
    b.run_cycles(2);
    (b.rules().contains(&Rule::tMRSTWCK), first - t_mrs)
}

fn wck_rules(cov: &mut Cov) {
    let b0 = fresh();
    let need = b0.dev.timings().ps("tWCK2MRS") as i64;
    let (mut lo_seen, mut hi_seen) = (false, false);
    for n in 20..=60 {
        let (v, dur) = wck2mrs_case(n);
        assert_eq!(v, dur < need, "tWCK2MRS: MRS {n} clocks after the stop, {dur} ps stop-to-MRS, limit {need} ps");
        if v { lo_seen = true } else { hi_seen = true }
    }
    assert!(lo_seen && hi_seen, "the sweep must cross the tWCK2MRS limit");
    cov.insert(Rule::tWCK2MRS);
    let need = b0.dev.timings().ps("tMRSTWCK") as i64;
    let (mut lo_seen, mut hi_seen) = (false, false);
    for n in 20..=60 {
        let (v, dur) = mrstwck_case(n);
        assert_eq!(v, dur < need, "tMRSTWCK: WCK restarted after {n} clocks, {dur} ps MRS-to-WCK, limit {need} ps");
        if v { lo_seen = true } else { hi_seen = true }
    }
    assert!(lo_seen && hi_seen, "the sweep must cross the tMRSTWCK limit");
    cov.insert(Rule::tMRSTWCK);
    // WCK2CK training entered with an active bank
    for (open, present) in [(false, false), (true, true)] {
        let mut b = fresh();
        if open {
            b.issue(0, act(0));
            b.nops(0, 4);
        }
        b.mrs(0, 10, 1 << 8);
        b.drain();
        assert_eq!(b.rules().contains(&Rule::wck2ck_entry), present, "bank open: {open}");
    }
    cov.insert(Rule::wck2ck_entry);
    // WCK rate against MR10 OP9, both ways
    for qdr_mr in [false, true] {
        let mut b = Bench::new(cfg("G16", Density::Gb16));
        b.qdr = qdr_mr;
        b.bring_up(false);
        b.violations();
        b.run_cycles(8);
        assert!(b.rules().is_empty(), "matching WCK rate (QDR = {qdr_mr})");
        b.qdr = !qdr_mr;
        b.run_cycles(8);
        assert!(b.rules().contains(&Rule::tWCK_ratio), "WCK rate against MR10 OP9 = {qdr_mr}");
    }
    cov.insert(Rule::tWCK_ratio);
    // PLL/DLL reset to the exit of WCK2CK training: tLK
    let tlk = nck(&b0, "tLK");
    let n0 = boundary("tLK", tlk - 20, tlk + 20, |n| {
        let mut b = Bench::new(cfg("G16", Density::Gb16));
        b.power_up();
        b.init_modes(false);
        b.run_cycles(4);
        b.violations();
        b.mrs_both(1, (1 << 8) | (1 << 9) | (1 << 7));
        b.wck_on = true;
        b.run_cycles(16);
        b.mrs_both(10, 1 << 8);
        b.drain();
        b.issue(0, Cmd::Mrs { mr: 1, op: (1 << 8) | (1 << 9) | (1 << 7) | (1 << 11) });
        b.nops(0, n - 1);
        b.issue(0, Cmd::Mrs { mr: 10, op: 0 });
        b.drain();
        b.rules().contains(&Rule::tLK)
    });
    assert_eq!(n0, tlk);
    cov.insert(Rule::tLK);
}

// ---------------------------------------------------------------------------------------------------------------------------------------------- power / refresh

fn power_rules(cov: &mut Cov) {
    // tPD(max): power-down lasts exactly 9 x tREFI passes, one clock more is reported
    {
        let b0 = fresh();
        let lim = b0.dev.timings().max("tPD").ps;
        let n_ok = lim / b0.tck;
        for (n, present) in [(n_ok, false), (n_ok + 1, true)] {
            let mut b = fresh();
            b.issue_cke(0, Cmd::Pde, true);
            b.nops_cke(0, n - 1, true);
            b.issue_cke(0, Cmd::Nop, false);
            b.nops(0, 10);
            b.drain();
            let r = b.rules();
            assert_eq!(r.contains(&Rule::tPD_max), present, "power-down of {n} clocks ({} ps, limit {lim} ps): {:?}", n * b.tck, names(&r));
        }
        cov.insert(Rule::tPD_max);
    }
    // tRDSRE: PDE after a READ is legal once its data and CRC are out
    {
        // read data (RL) and its CRC (CRCRL, MR4 OP9 clear in the bring-up) plus the two beats of the burst
        let want = RL as u64 + CRCRL as u64 + 2;
        let n0 = boundary("tRDSRE", 5, 80, |n| {
            let mut b = fresh();
            let a = b.issue(0, act(0));
            let r = b.issue_at(0, rd(0), a + 40 * b.tck);
            b.pad_to(0, r + n * b.tck);
            b.issue_cke(0, Cmd::Pde, true);
            b.nops_cke(0, 30, true);
            b.issue_cke(0, Cmd::Nop, false);
            b.drain();
            b.rules().contains(&Rule::tRDSRE)
        });
        assert_eq!(n0, want, "READ to PDE");
        cov.insert(Rule::tRDSRE);
    }
    // tWRSRE: PDE after a WRITE is legal once the data is in the array (WL + BL/8 + WR) and its CRC is done
    {
        let probe = fresh();
        let wr_nck = probe.dev.timings().nck("tWR").max(WR) as u64;
        let n0 = boundary("tWRSRE", 5, 120, |n| {
            let mut b = fresh();
            let a = b.issue(0, act(0));
            let w = b.issue_at(0, wr(0, WKind::Wom), a + 40 * b.tck);
            let data: [u16; 16] = std::array::from_fn(|k| k as u16 * 0x1111);
            b.write_data(0, w, WL, &data, &[[true; 16]; 2]);
            b.pad_to(0, w + n * b.tck);
            b.issue_cke(0, Cmd::Pde, true);
            b.nops_cke(0, 30, true);
            b.issue_cke(0, Cmd::Nop, false);
            b.drain();
            b.rules().contains(&Rule::tWRSRE)
        });
        assert_eq!(n0, WL as u64 + 2 + wr_nck, "WRITE to PDE");
        cov.insert(Rule::tWRSRE);
    }
    // tCKSRX: CK must be stable tCKSRX clocks before the self refresh exit
    {
        let n0 = boundary("tCKSRX", 0, 20, |j| {
            let mut b = fresh();
            for c in 0..2 {
                b.issue_cke(c, Cmd::Sre, true);
                b.nops_cke(c, 79, true);
            }
            // no drain(): an empty queue would drive CKE_n low (the exit) on the next cycle; stop after the last slot's falling-edge CA update
            while b.q[0].len() + b.q[1].len() > 0 {
                b.step();
            }
            b.run_ui(6);
            b.hold_ca = true;
            b.violations();
            b.ck_run = false;
            b.run_cycles(40);
            let rem = (b.tck - b.ui - b.t % b.tck) % b.tck;
            b.run_until(b.t + rem);
            b.ck_run = true;
            b.hold_ca = false;
            for c in 0..2 {
                b.nops_cke(c, j, true);
                b.issue_cke(c, Cmd::Nop, false);
                b.nops(c, 4);
            }
            b.drain();
            b.rules().contains(&Rule::tCKSRX)
        });
        let want = fresh().dev.timings().nck("tCKSRX") as u64;
        // rising edges counted since the restart at the exit cycle: the restart edge, one per NOP cycle (j) and the exit cycle's own, minus the one the counter starts on
        assert_eq!(n0 + 2, want, "tCKSRX = {want} clocks, first legal j = {n0}");
        cov.insert(Rule::tCKSRX);
    }
    // tCKSRE: CK keeps running tCKSRE clocks after SRE entry before it may stop
    {
        let tsre = nck(&fresh(), "tCKSRE");
        let n0 = boundary("tCKSRE", 0, 20, |k| {
            let mut b = fresh();
            for c in 0..2 {
                b.issue_cke(c, Cmd::Sre, true);
                b.nops_cke(c, k, true);
            }
            while b.q[0].len() + b.q[1].len() > 0 {
                b.step();
            }
            b.run_ui(6);
            b.hold_ca = true;
            b.violations();
            b.ck_run = false;
            b.run_cycles(40);
            let rem = (b.tck - b.ui - b.t % b.tck) % b.tck;
            b.run_until(b.t + rem);
            b.ck_run = true;
            b.run_cycles(4);
            b.rules().contains(&Rule::tCKSRE)
        });
        assert_eq!(n0, tsre);
        cov.insert(Rule::tCKSRE);
    }
    hibernate_rules(cov);
    // tHSRF: hibernate self refresh lasts at least tHSRF
    {
        let b0 = fresh();
        let h = b0.dev.timings().ps("tHSRF");
        let n_ok = h.div_ceil(b0.tck);
        for (n, present) in [(n_ok, false), (n_ok - 1, true)] {
            let mut b = fresh();
            b.mrs_both(7, 1 << 1);
            b.drain();
            b.violations();
            b.issue_cke(0, Cmd::Sre, true);
            b.nops_cke(0, n - 1, true);
            b.issue_cke(0, Cmd::Nop, false);
            b.nops(0, 4);
            b.drain();
            let r = b.rules();
            assert_eq!(r.contains(&Rule::tHSRF), present, "hibernate self refresh of {n} clocks ({} ps, limit {h} ps): {:?}", n * b.tck, names(&r));
        }
        cov.insert(Rule::tHSRF);
    }
    // tABREF: with per-bank refresh in use a REFab is due at least every 1 ms (exactly 1 ms after the REFab passes, one ps later is reported)
    {
        let mut b = fresh();
        let lim = b.dev.timings().max("tABREF").ps;
        let s = b.issue(0, Cmd::Ref { bank: None, rfm: false }) + b.tck / 2;
        let n = nck(&b, "tRFCab") + 2;
        b.pad_to(0, s - b.tck / 2 + n * b.tck);
        b.issue(0, Cmd::Ref { bank: Some(0), rfm: false });
        b.drain();
        b.violations();
        while b.t + b.ui <= s + lim {
            b.step();
        }
        b.run_until_pins(s + lim);
        let r = b.rules();
        assert!(!r.contains(&Rule::tABREF), "tABREF at exactly {lim} ps after REFab: {:?}", names(&r));
        b.run_until_pins(s + lim + 1);
        let r = b.rules();
        assert!(r.contains(&Rule::tABREF), "tABREF 1 ps over {lim} ps: {:?}", names(&r));
        cov.insert(Rule::tABREF);
    }
}

/// Hibernate self refresh exit (§7.20, Figure 100): CKE_n LOW for tXHP, HIGH again, at least tXSH in self refresh before the normal exit.
fn hibernate_rules(cov: &mut Cov) {
    let b0 = fresh();
    let xhp = b0.dev.timings().ps("tXHP");
    let hsrf = nck(&b0, "tHSRF");
    // tXHP: the CKE_n LOW pulse of the hibernate exit
    let m_ok = xhp.div_ceil(b0.tck);
    for (m, present) in [(m_ok, false), (m_ok - 1, true)] {
        let mut b = fresh();
        b.mrs_both(7, 1 << 1);
        b.drain();
        b.violations();
        b.issue_cke(0, Cmd::Sre, true);
        b.nops_cke(0, hsrf + 4, true);
        b.nops_cke(0, m, false);
        b.nops_cke(0, 20, true);
        b.drain();
        let r = b.rules();
        assert_eq!(r.contains(&Rule::tXHP), present, "CKE_n LOW pulse {m} clocks ({} ps, tXHP {xhp} ps): {:?}", m * b.tck, names(&r));
        assert!(!r.contains(&Rule::tHSRF), "{:?}", names(&r));
    }
    cov.insert(Rule::tXHP);
    // tXSH: both channels hibernate, the exit pulse, then the normal exit exactly tXSH (and one ps less) after CKE_n went HIGH again. CK is stopped (legal:
    // both channels are in self refresh) and the exit edges are placed to the picosecond.
    let xsh = b0.dev.timings().ps("tXSH");
    for (delta, present) in [(0i64, false), (-1, true)] {
        let mut b = fresh();
        b.mrs_both(7, 1 << 1);
        b.drain();
        b.violations();
        for c in 0..2 {
            b.issue_cke(c, Cmd::Sre, true);
            b.nops_cke(c, hsrf + 4, true);
            b.nops_cke(c, 30, false);
            b.nops_cke(c, 4, true);
        }
        while b.q[0].len() + b.q[1].len() > 0 {
            b.step();
        }
        b.run_ui(6);
        b.hold_ca = true;
        b.ck_run = false;
        let hi = b.dev.hib_rehigh_ps(0).expect("hibernate exit pulse not seen");
        b.violations();
        let tck = b.tck;
        let fall = (hi as i64 + xsh as i64 + delta) as u64;
        let rise = fall - tck / 2;
        for c in 0..2 {
            drive(&mut b, rise - 124 - 1000, |p| p.ch[c].cke_n = Bits::known(0));
        }
        ck(&mut b, rise, true);
        ck(&mut b, fall, false);
        let r = b.rules();
        assert_eq!(r.contains(&Rule::tXSH), present, "self refresh exit {delta} ps from tXSH = {xsh} ps after CKE_n HIGH: {:?}", names(&r));
    }
    cov.insert(Rule::tXSH);
}

// ---------------------------------------------------------------------------------------------------------------------------------------------- protocol

fn protocol_rules(cov: &mut Cov) {
    // CKE_n HIGH in the mask cycle of a masked WRITE
    for (cke_hi, present) in [(false, false), (true, true)] {
        let mut b = fresh();
        let a = b.issue(0, act(3));
        let w1 = b.issue_at(0, wr(3, WKind::Wom), a + 40 * b.tck);
        b.write_data(0, w1, WL, &[0x1111; 16], &[[true; 16]; 2]);
        let w2 = b.issue_at(0, wr(3, WKind::Wdm), w1 + 12 * b.tck);
        b.q[0].push_back((Slot::Raw(0x01, 0x02), cke_hi));
        b.write_data(0, w2, WL, &[0x2222; 16], &[[true; 16]; 2]);
        b.run_until(w2 + (WL as u64 + 8) * b.tck);
        let r = b.rules();
        assert_eq!(r.contains(&Rule::CKE_access), present, "CKE_n HIGH {cke_hi}: {:?}", names(&r));
    }
    cov.insert(Rule::CKE_access);
    // MR8 OP7 (REFp2b bank pairing) changes only between complete REFpb sets
    let mr8 = lat_ops(RL, WL, WR)[1].1;
    for (refpb, refab, present) in [(false, false, false), (true, false, true), (true, true, false)] {
        let mut b = fresh();
        if refpb {
            let a = b.issue(0, Cmd::Ref { bank: Some(0), rfm: false });
            let n = nck(&b, "tRFCpb") + 2;
            b.pad_to(0, a + n * b.tck);
            if refab {
                let a2 = b.issue(0, Cmd::Ref { bank: None, rfm: false });
                let n = nck(&b, "tRFCab") + 2;
                b.pad_to(0, a2 + n * b.tck);
            }
        }
        b.mrs(0, 8, mr8 ^ (1 << 7));
        b.drain();
        let r = b.rules();
        assert_eq!(r.contains(&Rule::REFpb_mr8), present, "REFpb {refpb} REFab {refab}: {:?}", names(&r));
    }
    cov.insert(Rule::REFpb_mr8);
    // bank groups disabled above fCKBG
    {
        let probe = Bench::new(cfg("G16", Density::Gb16));
        let f = probe.dev.timings().fmax_mhz("fCKBG");
        let mut tck = (1e6 / f / 8.0).ceil() as u32 * 8;
        while 1e6 / tck as f64 > f {
            tck += 8;
        }
        for (t, present) in [(tck, false), (tck - 8, true)] {
            let c = Config::with_options(Density::Gb16, "G20", Some(t), cfg("G16", Density::Gb16).options).unwrap();
            let mut b = Bench::new(c);
            b.bring_up(false);
            b.mrs_both(3, 0);
            b.violations();
            let a = b.issue(0, act(0));
            b.issue_at(0, rd(0), a + 60 * b.tck);
            b.drain();
            let r = b.rules();
            assert_eq!(r.contains(&Rule::BG_required), present, "tCK {t} ps (limit {f} MHz): {:?}", names(&r));
        }
        cov.insert(Rule::BG_required);
    }
    // CA training: the first CAT command is tMOD after the MR15 that enters it
    {
        let tmod = nck(&fresh(), "tMOD");
        for (n, present) in [(tmod, false), (tmod - 1, true)] {
            let mut b = fresh();
            b.issue(0, Cmd::Mrs { mr: 15, op: 0b01 << 2 });
            b.nops(0, n - 1);
            b.q[0].push_back((Slot::Raw(0b10_1100_1011, 0), true));
            b.q[0].push_back((Slot::Nop, false));
            b.nops(0, 4);
            let (r, f) = gddr6::command::encode(&Cmd::Mrs { mr: 15, op: 0 });
            b.q[0].push_back((Slot::Raw(0, 0), true));
            b.q[0].push_back((Slot::Raw(r, f), true));
            b.nops(0, 20);
            b.drain();
            let rules = b.rules();
            assert_eq!(rules.contains(&Rule::cat_pass), present, "CAT {n} clocks after MR15: {:?}", names(&rules));
        }
        cov.insert(Rule::cat_pass);
    }
}

/// Limits that are not a plain spacing of two commands: refresh accounting, the 9 x tREFI bounds, the initialization REFab count, BG off, WCK2TR.
fn limit_rules(cov: &mut Cov) {
    let b0 = fresh();
    let tck = b0.tck;
    let trefi = b0.dev.timings().max("tREFI").ps;
    // tREFI(postpone): 9 x tREFI between REFab (exactly passes, one ps more is reported)
    {
        let mut b = fresh();
        let s = b.issue_both(Cmd::Ref { bank: None, rfm: false }) + tck / 2;
        b.drain();
        b.violations();
        let lim = 9 * trefi;
        b.run_until_pins(s + lim);
        let r = b.rules();
        assert!(!r.contains(&Rule::tREFI_postpone), "{:?}", names(&r));
        b.run_until_pins(s + lim + 1);
        let r = b.rules();
        assert!(r.contains(&Rule::tREFI_postpone), "{:?}", names(&r));
        cov.insert(Rule::tREFI_postpone);
    }
    // tREFI(burst): at most 9 REFab within one tREFI: the tenth one tREFI after the first passes, one clock earlier is reported
    {
        let rfc = nck(&b0, "tRFCab") + 2;
        let n_ok = trefi.div_ceil(tck);
        let n0 = boundary("tREFI(burst)", n_ok - 8, n_ok + 8, |n| {
            let mut b = fresh();
            b.run_cycles(5000);
            b.violations();
            let a = b.next_free(0) + 4 * tck;
            for k in 0..9 {
                b.issue_at(0, Cmd::Ref { bank: None, rfm: false }, a + k * rfc * tck);
            }
            b.issue_at(0, Cmd::Ref { bank: None, rfm: false }, a + n * tck);
            b.drain();
            b.rules().contains(&Rule::tREFI_burst)
        });
        assert_eq!(n0, n_ok);
        cov.insert(Rule::tREFI_burst);
    }
    // tRAS(max): a row may stay active 9 x tREFI (in clocks): exactly passes, one clock more is reported
    {
        let mut b = fresh();
        let max_cyc = 9 * trefi / tck;
        let a = b.issue(0, act(0));
        b.run_until(a + max_cyc * tck + b.ui);
        b.violations();
        // (the refresh debt is reported meanwhile; only tRAS(max) matters here)
        let before = b.rules();
        assert!(!before.contains(&Rule::tRAS_max));
        b.run_until(a + (max_cyc + 1) * tck + b.ui);
        let r = b.rules();
        assert!(r.contains(&Rule::tRAS_max), "{:?}", names(&r));
        cov.insert(Rule::tRAS_max);
    }
    // initialization: the first ACT needs both REFab (one REFab is not enough)
    for (n_ref, present) in [(1, true), (2, false)] {
        let mut b = Bench::new(cfg("G16", Density::Gb16));
        b.power_up();
        b.init_modes(false);
        b.violations();
        let _ = n_ref;
        let mut c = Bench::new(cfg("G16", Density::Gb16));
        c.power_up();
        for (mr, op) in lat_ops(RL, WL, WR).into_iter().rev() {
            c.mrs_both(mr, op);
        }
        c.mrs_both(3, 0b10 << 10);
        c.mrs_both(4, 0xF | (0b100 << 4) | (0b10 << 7));
        c.mrs_both(1, (1 << 8) | (1 << 9));
        c.drain();
        for _ in 0..n_ref {
            c.issue_both(Cmd::Ref { bank: None, rfm: false });
            let n = c.dev.timings().nck("tRFCab") as u64 + 2;
            c.nops_both(n);
        }
        c.drain();
        c.violations();
        c.issue(0, act(0));
        c.drain();
        let r = c.rules();
        assert_eq!(r.contains(&Rule::init_order), present, "{n_ref} REFab: {:?}", names(&r));
    }
    // tRTPS: with bank groups off (allowed up to fCKBG) READ to PRECHARGE
    {
        let c = Config::with_options(Density::Gb16, "G20", Some(1000), cfg("G16", Density::Gb16).options).unwrap();
        let probe = Bench::new(c.clone());
        let want = probe.dev.timings().nck("tRTPS") as u64;
        let n0 = boundary("tRTPS", 1, want + 6, |n| {
            let mut b = Bench::new(c.clone());
            b.bring_up(false);
            b.mrs_both(3, 0);
            b.violations();
            let a = b.issue(0, act(0));
            let r = b.issue_at(0, rd(0), a + 60 * b.tck);
            b.issue_at(0, Cmd::Pre { bank: Some(0) }, r + n * b.tck);
            b.drain();
            b.rules().contains(&Rule::tRTP)
        });
        assert_eq!(n0, want);
    }
    // equivalence guard: the self refresh length floor (tCKSRE + tCKSRX clocks, rule tCKESR in `need`) is always dominated by the tCKESR ps check next to it
    for g in ["G12", "G14", "G16", "G18", "G20"] {
        let t = gddr6::Timings::resolve(&Config::new(Density::Gb16, g, None).unwrap());
        assert!(t.ps("tCKESR") >= (t.nck("tCKSRE") + t.nck("tCKSRX")) as u64 * t.tck_ps as u64, "{g}");
    }
    // tWCK2TR: after a WCK restart in training the phase detector (EDC) is X for tWCK2TR, then reads the phase
    {
        let mut b = fresh();
        b.wck_on = false;
        b.run_cycles(120);
        let at = b.next_free(0) + 4 * tck;
        b.issue_at(0, Cmd::Mrs { mr: 10, op: 1 << 8 }, at);
        b.drain();
        b.run_cycles(60);
        let before = b.dev.lane_last_event_ps(0, 0);
        b.wck_on = true;
        let mut restart = None;
        while restart.is_none() {
            b.step();
            let e = b.dev.lane_last_event_ps(0, 0);
            if e != before {
                restart = e;
            }
        }
        let restart = restart.unwrap();
        let tw = b.dev.timings().ps("tWCK2TR");
        let (mut x_seen, mut known_seen) = (false, false);
        let mut last_t = b.t;
        for _ in 0..20 * 8 {
            b.step();
            // the phase detector output changes at CK rising edges only
            if b.t.is_multiple_of(tck) && b.t > last_t {
                last_t = b.t;
                let x = b.out.ch[0].edc.unk & 1 == 1;
                if b.t < restart + tw {
                    assert!(x, "EDC known {} ps after the WCK restart, tWCK2TR = {tw} ps", b.t - restart);
                    x_seen = true;
                } else {
                    assert!(!x, "EDC still X {} ps after the WCK restart, tWCK2TR = {tw} ps", b.t - restart);
                    known_seen = true;
                }
            }
        }
        assert!(x_seen && known_seen, "the window must show both the settling and the settled output");
        cov.insert(Rule::tWCK2TR);
    }
}

/// Adds the rules this module checks to `cov`.
pub fn extra_rules(cov: &mut Cov) {
    pin_rules(cov);
    wck_rules(cov);
    power_rules(cov);
    protocol_rules(cov);
    limit_rules(cov);
}
