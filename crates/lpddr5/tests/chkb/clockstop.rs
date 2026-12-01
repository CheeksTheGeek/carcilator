// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR5 part C: the clock stop windows (`Options::clock_stop`): tSRECK and tCKSSR (JESD209-5C §7.5.4.3-4 Table 242), tCSLCK and tCKCSH (§7.5.7.1,
//! §7.5.7.4 Table 245). The clock period of these scenarios is 1750 ps (LPDDR5-4571 on the 6400 grade); the periods around the event are varied by 1 ps
//! (`tick_p` / `cmd_p` set the period of the next tick; the periods stay within 1 % of the nominal one, so the device does not read them as a frequency
//! change) so that a limit is reached to the picosecond. The limit of each window is max(5 ns, 3 nCK) or 2 nCK + ... of the last measured period.

use super::*;
use lpddr5::Bits;

const Q: u64 = 1750;

fn misc_ps(name: &str) -> u64 {
    lpddr5::generated::MISC.iter().find(|m| m.0 == name).unwrap_or_else(|| panic!("no MISC row {name}")).1.ps as u64
}

fn cs_bench() -> Bench {
    let mut c = cfg_for(Kind::L5, Width::X16, Q);
    c.options.clock_stop = true;
    Bench::with_cfg(c, Org::Bg, 4)
}

/// `total` split over `n` periods, the larger ones first (the last period is the smallest).
fn split(total: u64, n: u64) -> Vec<u64> {
    (0..n).map(|i| total / n + (i < total % n) as u64).collect()
}

fn tick_p(b: &mut Bench, p: u64) {
    b.tck = p;
    b.idle(1);
}

fn cmd_p(b: &mut Bench, p: u64, c: Cmd) {
    b.tck = p;
    b.cmd(c);
}

fn pulse_at(b: &mut Bench, t_h: u64, w: u64) {
    b.pins.cs = Bits::known(1);
    b.poke(t_h);
    b.pins.cs = Bits::known(0);
    b.poke(t_h + w);
    b.t0 = b.t0.max(t_h + w + 1);
}

/// The ticks before a clock stop: the command `c` at E, then ticks so that the last edge is exactly `window` after E (`window - 1` for the bad variant).
/// The periods are [Q, Q, Q] or one period 1 ps shorter, so the last measured period stays Q (3 x Q = 5250 ps > 5 ns: the window is 3 nCK).
fn run_to_stop(b: &mut Bench, c: Cmd, bad: bool) {
    let need = misc_ps("tSRECK").max(3 * Q);
    let p = [Q, Q - bad as u64, Q];
    assert_eq!(p.iter().sum::<u64>(), need - bad as u64);
    cmd_p(b, p[0], c);
    tick_p(b, p[1]);
    tick_p(b, p[2]);
    // the last edge before the stop (at E + window)
    tick_p(b, Q);
}

/// SRE, the clock valid for tSRECK, then stopped for 200 ns; restart, SRX after tCKSSR, tXSR.
pub fn s_tsreck(bad: bool) -> Vec<Rule> {
    let mut b = cs_bench();
    go(&mut b);
    run_to_stop(&mut b, Cmd::Sre { pd: false, dsm: false }, bad);
    b.t0 += 200_000;
    b.tck = Q;
    b.idle(12);
    b.cmd(Cmd::Srx);
    b.idle(l(&b, "tXSR") + 2);
    b.viol_set()
}

/// tCKSSR: SRX exactly 2 tCK + tXP after the restart edge (the last measured period is Q: 2 x 1750 + 7000 = 6 x 1750).
pub fn s_tckssr(bad: bool) -> Vec<Rule> {
    let mut b = cs_bench();
    go(&mut b);
    run_to_stop(&mut b, Cmd::Sre { pd: false, dsm: false }, false);
    b.t0 += 200_000;
    let need = 2 * Q + misc_ps("tXP").max(3 * Q);
    assert_eq!(need, 6 * Q);
    // six ticks from the restart edge to the SRX edge; the last period (the last measured one) is Q
    for p in split(need - Q - bad as u64, 5) {
        tick_p(&mut b, p);
    }
    tick_p(&mut b, Q);
    b.tck = Q;
    b.cmd(Cmd::Srx);
    b.idle(l(&b, "tXSR") + 2);
    b.viol_set()
}

/// tCSLCK: PDE, the clock valid for tCSLCK, stopped, restarted for 2 tCK before CS goes high (tCKCSH holds), power-down exit.
pub fn s_tcslck(bad: bool) -> Vec<Rule> {
    let mut b = cs_bench();
    go(&mut b);
    run_to_stop(&mut b, Cmd::Pde, bad);
    b.t0 += 200_000;
    b.tck = Q;
    tick_p(&mut b, Q);
    tick_p(&mut b, Q);
    let t_h = b.t0;
    pulse_at(&mut b, t_h, 3000);
    b.idle(40);
    b.viol_set()
}

/// tCKCSH: after the restart edge r and one more edge the period of the last measured clock is Q; CS goes high exactly 2 Q after r (bad: 1 ps earlier).
pub fn s_tckcsh(bad: bool) -> Vec<Rule> {
    let mut b = cs_bench();
    go(&mut b);
    run_to_stop(&mut b, Cmd::Pde, false);
    b.t0 += 200_000;
    tick_p(&mut b, Q);
    tick_p(&mut b, Q - bad as u64);
    let t_h = b.t0;
    pulse_at(&mut b, t_h, 3000);
    b.tck = Q;
    b.idle(40);
    b.viol_set()
}

/// tCKCSH, the clock never restarted: CS goes high while the clock is stopped (bad); the good variant restarts it first.
pub fn s_tckcsh_stopped(bad: bool) -> Vec<Rule> {
    let mut b = cs_bench();
    go(&mut b);
    run_to_stop(&mut b, Cmd::Pde, false);
    b.t0 += 200_000;
    if !bad {
        tick_p(&mut b, Q);
        tick_p(&mut b, Q);
    }
    let t_h = b.t0;
    pulse_at(&mut b, t_h, 3000);
    b.tck = Q;
    b.idle(40);
    b.viol_set()
}
