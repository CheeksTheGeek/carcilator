// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR6 clock stop windows (`Options::clock_stop`; JESD209-6 Table 303 tSRECK, tCKSSR; Table 306 note 1 tCSLCK): the last CK edge before a stop in self refresh / power-down must
//! come at least Max(5 ns, 3 nCK) / Max(5 ns, 4 nCK) after SRE / PDE, and the SRX after the restart 2 tCK + tXP later. The bench steps in UI (tCK / 4); every limit is a whole number of
//! clocks here, so a violating run is one clock below (the clock count is the binding term at 1600 Mbps, the 5 ns at 6400 Mbps).
mod common;
use common::*;
use lpddr6::{Cmd, Options, Rule};

fn opt() -> Options {
    let mut o = Tb::opt();
    o.clock_stop = true;
    o
}

/// Self refresh with the last edge `k` clocks after the SRE's R2 edge, the clock stopped and restarted; after the restart a CK sync NOP (tCKSNCPRE = Max(7 ns, 4 nCK) later) and the
/// SRX 2 clocks after it (the earliest slot).
fn sr_run(tck: u32, band: u8, k: u64) -> Vec<Rule> {
    let mut t = Tb::boot(tck, band, 16, opt());
    let b = (t.cur + 4) & !1;
    t.cmd(b, Cmd::Sre { pd: false });
    let e = b + 1 + k;
    let restart = e + 41; // an even number of clocks is skipped, so the command parity of the device edge count is kept
    t.stop_ck(e * t.tck + 2 * t.ui, restart * t.tck);
    let ns = (restart + 7_000u64.div_ceil(tck as u64).max(4) + 1) & !1;
    t.cmd(ns, Cmd::Nop);
    t.cmd(ns + 2, Cmd::Srx);
    t.run_to(ns + 80);
    t.rules()
}

fn pd_run(tck: u32, band: u8, k: u64) -> Vec<Rule> {
    let mut t = Tb::boot(tck, band, 16, opt());
    let b = (t.cur + 4) & !1;
    let sncpre = 7000u64.max(4 * tck as u64);
    let e = b + 1 + k;
    let rs = (e + 30) * t.tck;
    t.cmd(b, Cmd::Pde);
    t.stop_ck(e * t.tck + 2 * t.ui, rs);
    let rise = rs + sncpre + t.ui;
    let n = rise / t.tck + 1;
    t.force_cs(rise, (n * t.tck + t.ui).max(rise + 3_100), true);
    t.cmd(n, Cmd::Nop);
    t.run_to(n + 60);
    t.rules()
}

#[test]
fn t_tcslck() {
    for (tck, band) in RATES {
        let kmin = 5_000u64.div_ceil(tck as u64).max(4);
        assert_eq!(pd_run(tck, band, kmin), vec![], "tCSLCK at the limit, {tck} ps");
        assert_eq!(pd_run(tck, band, kmin - 1), vec![Rule::tCSLCK], "tCSLCK one clock below, {tck} ps");
    }
}

#[test]
fn t_tsreck() {
    for (tck, band) in RATES {
        let kmin = 5_000u64.div_ceil(tck as u64).max(3);
        assert_eq!(sr_run(tck, band, kmin), vec![], "tSRECK at the limit, {tck} ps (the SRX at the earliest slot after the sync NOP also satisfies tCKSSR)");
        assert_eq!(sr_run(tck, band, kmin - 1), vec![Rule::tSRECK], "tSRECK one clock below, {tck} ps");
    }
}

/// tCKSSR = 2 tCK + tXP before the SRX (measured at its R2 edge): the die kept its CK sync across the stop, so the SRX needs no sync NOP; its R1 edge may sit tXP (= tCKSNCPRE) after the
/// restart (the window opens), but R2 is then 2 tCK + tXP - 1 tCK short: one command slot (two clocks) later is legal.
fn ssr_run(tck: u32, band: u8, extra: u64) -> Vec<Rule> {
    let mut t = Tb::boot(tck, band, 16, opt());
    let b = (t.cur + 4) & !1;
    t.cmd(b, Cmd::Sre { pd: false });
    let m = 7_000u64.div_ceil(tck as u64).max(4);
    // the device counts the edges it receives: the SRX must sit on an even edge of that count (c - skipped clocks = m + extra + e + 1 even)
    let mut k = 5_000u64.div_ceil(tck as u64).max(3);
    if !(k + m + extra).is_multiple_of(2) {
        k += 1;
    }
    let e = b + 1 + k;
    let restart = e + 41;
    t.stop_ck(e * t.tck + 2 * t.ui, restart * t.tck);
    let c = restart + m + extra;
    t.cmd(c, Cmd::Srx);
    t.run_to(c + 80);
    t.rules()
}

#[test]
fn t_tckssr() {
    for (tck, band) in RATES {
        assert_eq!(ssr_run(tck, band, 0), vec![Rule::tCKSSR], "tCKSSR one slot below, {tck} ps");
        assert_eq!(ssr_run(tck, band, 2), vec![], "tCKSSR at the limit, {tck} ps");
    }
}

/// tWCKSTOP (Table 262): WCK keeps toggling for Max(2 nCK, 6 ns) after CAS(WS_OFF); the last WCK edge is `k` clocks after the CAS(WS_OFF)'s R2 edge.
fn wckstop_run(tck: u32, band: u8, k: u64) -> Vec<Rule> {
    let mut t = Tb::boot_mode(tck, band, 16, opt(), false);
    let b = (t.cur + 4) & !1;
    t.cmd(b, Cmd::Cas { ws: true, ws_off: false });
    let off = b + 20;
    t.cmd(off, Cmd::Cas { ws: false, ws_off: true });
    // WCK toggles from the CAS(WS) until `k` clocks after the R2 edge of the CAS(WS_OFF)
    t.wck_window(b, off + 1 + k);
    t.run_to(off + 80);
    t.rules()
}

#[test]
fn t_twckstop() {
    for (tck, band) in RATES {
        let kmin = 6_000u64.div_ceil(tck as u64).max(2);
        assert_eq!(wckstop_run(tck, band, kmin), vec![], "tWCKSTOP at the limit, {tck} ps");
        assert_eq!(wckstop_run(tck, band, kmin - 1), vec![Rule::tWCKSTOP], "tWCKSTOP one clock below, {tck} ps");
    }
}
