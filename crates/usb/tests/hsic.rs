// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HSIC rules: a negative per rule, ps-exact limits, the revision twins (HSIC 1.0 versus the ECN, the Disconnect Supplement). `HsicRule`
//! is matched exhaustively in `scenario`.

use usb::Ps;
use usb::hsic::*;
use usb::rev::{Ecn, Rev};

const LATEST: Rev = Rev::LATEST;

/// A half strobe period (one bit time) in ps.
fn ui() -> Ps {
    ui_ps(1)
}

fn period(n: u64) -> Ps {
    periods_up(n)
}

/// An event list builder; `t` is the current time.
struct B {
    ev: Vec<HsicEv>,
    t: Ps,
    s: [(bool, bool, bool); 2],
}

use Side::{Dev, Host};

impl B {
    fn new() -> B {
        B { ev: Vec::new(), t: 0, s: [(false, false, false); 2] }
    }
    fn at(&mut self, t: Ps) -> &mut B {
        self.t = t;
        self
    }
    fn drive(&mut self, side: Side, oe: bool, s: bool, d: bool) -> &mut B {
        self.ev.push(HsicEv::Drive { t: self.t, side, oe, s, d });
        self.s[side as usize] = (oe, s, d);
        self
    }
    fn keeper(&mut self, on: bool) -> &mut B {
        self.ev.push(HsicEv::Keeper { t: self.t, on });
        self
    }
    fn aux(&mut self, side: Side, level: bool) -> &mut B {
        self.ev.push(HsicEv::Aux { t: self.t, side, level });
        self
    }
    fn wait(&mut self, dt: Ps) -> &mut B {
        self.t += dt;
        self
    }
    /// The host is powered but HSIC is not enabled: both pins low (3.1.2), then it enables: IDLE, then the keepers hold it.
    fn enable(&mut self) -> &mut B {
        self.drive(Host, true, false, false);
        self.wait(100 * US);
        self.drive(Host, true, true, false);
        self.keeper(true);
        self.wait(period(4));
        self.drive(Host, false, true, false);
        self.wait(period(4))
    }
    /// The peripheral's CONNECT of `width`, then IDLE driven for `hold`, then it lets go.
    fn connect(&mut self, width: Ps, hold: Ps) -> &mut B {
        self.drive(Dev, true, false, true);
        self.wait(width);
        self.drive(Dev, true, true, false);
        self.wait(hold);
        self.drive(Dev, false, true, false);
        self.wait(period(6))
    }
    /// A data packet of `bits` bits: the start (STROBE falls, DATA low), one STROBE edge per bit with DATA changing half a bit
    /// before it (`setup` ps before; `ui_ps` the bit time), then IDLE for `hold`.
    fn packet(&mut self, side: Side, bits: u64, ppm: i64, setup: Ps, hold: Ps) -> &mut B {
        self.packet_ex(side, bits, ppm, setup, hold, ui() / 2)
    }
    /// : how long after the last STROBE edge DATA is still high before it drops (IDLE).
    fn packet_ex(&mut self, side: Side, bits: u64, ppm: i64, setup: Ps, hold: Ps, end_after: Ps) -> &mut B {
        let t0 = self.t;
        let at = |j: u64| t0 + (ui_ps(j) as i128 * (1_000_000 + i128::from(ppm)) / 1_000_000) as Ps;
        self.drive(side, true, false, false);
        let mut s = false;
        let mut d = false;
        for j in 1..=bits {
            let tj = at(j);
            let want_d = (j / 3) % 2 == 1 || j % 2 == 0;
            if want_d != d {
                self.t = tj - setup;
                d = want_d;
                self.drive(side, true, s, d);
            }
            self.t = tj;
            s = !s;
            self.drive(side, true, s, d);
        }
        // DATA back to low half a bit after the last edge: IDLE
        self.t = at(bits) + end_after;
        self.drive(side, true, true, false);
        self.wait(hold);
        self.drive(side, false, true, false);
        self.wait(period(4))
    }
    fn good_packet(&mut self, side: Side) -> &mut B {
        self.packet(side, 41, 0, ui() / 2, period(2))
    }
}

fn run(rev: Rev, toggle: bool, b: &B, end: Ps) -> HsicChecker {
    let mut c = HsicChecker::new(rev, toggle);
    for e in &b.ev {
        c.ev(e);
    }
    c.finish(end);
    c
}

fn ids(c: &HsicChecker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &HsicChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

fn only(c: &HsicChecker, id: &str) {
    assert_eq!(ids(c), vec![id], "{}", fmt(c));
}

fn clean(c: &HsicChecker) {
    assert!(c.violations().is_empty(), "{}", fmt(c));
}

const MS: Ps = 1_000_000_000;
const US: Ps = 1_000_000;

/// A connected link at `t`.
fn linked() -> B {
    let mut b = B::new();
    b.enable();
    b.connect(period(2), period(2));
    b
}

fn reset_ms(b: &mut B, ms: Ps) {
    b.drive(Host, true, false, false);
    b.wait(ms);
    b.drive(Host, true, true, false);
    b.wait(period(3));
    b.drive(Host, false, true, false);
    b.wait(US);
}

fn scenario(rule: HsicRule) -> (HsicChecker, HsicChecker) {
    use HsicRule::*;
    let sup = |b: &B, end: Ps| run(LATEST, false, b, end);
    let end = |b: &B| b.t + 50 * MS;
    match rule {
        ConnectAfterIdle => {
            let mut g = B::new();
            g.enable();
            g.connect(period(2), period(2));
            let mut x = B::new();
            x.drive(Host, true, false, false);
            x.wait(period(3));
            x.drive(Host, false, false, false);
            x.wait(period(3));
            x.connect(period(2), period(2)); // the host has not enabled HSIC: the bus is low
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        ConnectWidth => {
            let g = linked();
            let mut x = B::new();
            x.enable();
            x.connect(period(1), period(2));
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        IdleHold => {
            let g = linked();
            let mut x = B::new();
            x.enable();
            x.connect(period(2), period(1) + period(1) / 2);
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        DataStart => {
            let mut g = linked();
            g.good_packet(Host);
            let mut x = linked();
            x.drive(Host, true, true, true); // DATA rises while STROBE is high
            x.wait(period(2));
            x.drive(Host, true, true, false);
            x.wait(period(3));
            x.drive(Host, false, true, false);
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        PacketEnd => {
            let mut g = linked();
            g.good_packet(Host);
            let mut x = linked();
            x.packet_ex(Host, 41, 0, ui() / 2, period(2), period(2));
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        StrobeFrequency => {
            let mut g = linked();
            g.good_packet(Host);
            let mut x = linked();
            x.packet(Host, 41, 3000, ui() / 2, period(2)); // 3000 ppm slow: outside 500 ppm
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        DataTiming => {
            let mut g = linked();
            g.good_packet(Host);
            let mut x = linked();
            x.packet(Host, 41, 0, 200, period(2));
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        Keepers => {
            let mk = |late: Ps| {
                let mut b = B::new();
                b.enable();
                let tc = b.t;
                b.connect(period(2), period(2));
                b.ev.push(HsicEv::Keeper { t: tc + period(1), on: false });
                b.ev.push(HsicEv::Keeper { t: tc + period(4), on: true });
                let t0 = b.t;
                b.packet(Host, 41, 0, ui() / 2, period(2));
                let t_idle = t0 + ui_ps(41) + ui() / 2;
                b.ev.push(HsicEv::Keeper { t: t0 + late, on: false });
                b.ev.push(HsicEv::Keeper { t: t_idle + periods_up(2), on: true });
                b.ev.sort_by_key(|e| match *e {
                    HsicEv::Drive { t, .. } | HsicEv::Keeper { t, .. } | HsicEv::Aux { t, .. } | HsicEv::Suspend { t } => t,
                });
                b
            };
            let (g, x) = (mk(periods_up(1)), mk(periods_up(1) + 1));
            (run(LATEST, true, &g, g.t + MS), run(LATEST, true, &x, x.t + MS))
        }
        ResetWidth => {
            let mut g = linked();
            reset_ms(&mut g, 10 * MS);
            let mut x = linked();
            reset_ms(&mut x, 9 * MS);
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        HostResume => {
            let mut g = linked();
            host_resume(&mut g, 20 * MS);
            let mut x = linked();
            host_resume(&mut x, 19 * MS);
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        DeviceResume => {
            let mut g = linked();
            dev_resume(&mut g, 6 * MS, 10 * MS, 2 * MS);
            let mut x = linked();
            dev_resume(&mut x, 6 * MS, MS / 2, 2 * MS);
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        WakeIdle => {
            let mut g = linked();
            dev_resume(&mut g, 6 * MS, 10 * MS, 2 * MS);
            let mut x = linked();
            dev_resume(&mut x, 4 * MS, 10 * MS, 2 * MS);
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        Suspend => {
            let mut g = linked();
            g.wait(3 * MS);
            g.ev.push(HsicEv::Suspend { t: g.t });
            let mut x = linked();
            x.wait(2 * MS);
            x.ev.push(HsicEv::Suspend { t: x.t });
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        AuxIdle => {
            let mut g = linked();
            g.aux(Host, true).wait(2 * MS).aux(Host, false);
            let mut x = B::new();
            x.aux(Host, true).wait(2 * MS).aux(Host, false);
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        AuxWidth => {
            let mut g = linked();
            g.aux(Host, true).wait(MS).aux(Host, false);
            let mut x = linked();
            x.aux(Host, true).wait(MS / 2).aux(Host, false);
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        ResetAfterAux => {
            let mk = |gap: Ps| {
                let mut b = linked();
                b.aux(Host, true).wait(2 * MS).aux(Host, false);
                b.wait(gap);
                reset_ms(&mut b, 10 * MS);
                b
            };
            let (g, x) = (mk(2 * MS), mk(MS / 2));
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        Residency => {
            let (g, x) = (reconnect(6 * MS, MS), reconnect(2 * MS, MS));
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
        AuxDeassert => {
            let (g, x) = (reconnect(6 * MS, MS), reconnect(6 * MS, 4 * MS));
            (sup(&g, end(&g)), sup(&x, end(&x)))
        }
    }
}

fn host_resume(b: &mut B, dur: Ps) {
    b.wait(6 * MS);
    b.drive(Host, true, false, true);
    b.wait(dur);
    b.drive(Host, true, true, false);
    b.wait(period(3));
    b.drive(Host, false, true, false);
    b.wait(US);
}

/// A remote wake after `idle` of IDLE: the device drives RESUME for `dev`, the host takes over `after` into it and drives 20 ms.
fn dev_resume(b: &mut B, idle: Ps, dev: Ps, after: Ps) {
    b.wait(idle);
    b.drive(Dev, true, false, true);
    let t0 = b.t;
    b.at(t0 + after.min(dev));
    b.drive(Host, true, false, true);
    b.at(t0 + dev);
    b.drive(Dev, true, true, false);
    b.drive(Dev, false, true, false);
    b.at(t0 + after.min(dev) + 20 * MS);
    b.drive(Host, true, true, false);
    b.wait(period(3));
    b.drive(Host, false, true, false);
    b.wait(US);
}

/// A host AUX disconnect, then (`residency` after the AUX ended) the bring-up: AUX again, the host signals IDLE, the device CONNECTs,
/// AUX stays `aux_after` after the CONNECT.
fn reconnect(residency: Ps, aux_after: Ps) -> B {
    let mut b = linked();
    b.aux(Host, true).wait(2 * MS).aux(Host, false);
    b.wait(residency);
    b.aux(Host, true);
    b.drive(Host, true, true, false);
    b.wait(period(4));
    b.drive(Host, false, true, false);
    b.wait(period(4));
    // the peripheral lost its link and connects again
    b.drive(Dev, true, false, true);
    b.wait(period(2));
    b.drive(Dev, true, true, false);
    let t_ce = b.t;
    b.wait(period(2));
    b.drive(Dev, false, true, false);
    b.at(t_ce + aux_after);
    b.aux(Host, false);
    b.wait(US);
    b
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &r in HsicRule::ALL {
        let (c, bad) = scenario(r);
        assert!(c.violations().is_empty(), "{}: the clean twin raised {}", r.id(), fmt(&c));
        assert_eq!(bad.rules(), vec![r], "{}: the defective twin raised {}", r.id(), fmt(&bad));
    }
}

#[test]
fn ps_exact_limits() {
    // CONNECT: 2 strobe periods = 8333.33 ps
    for (w, ok) in [(8333, false), (8334, true)] {
        let mut b = B::new();
        b.enable();
        b.connect(w, period(2));
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok, "connect {w}");
    }
    // IDLE hold: 2 periods
    for (h, ok) in [(8333, false), (8334, true)] {
        let mut b = B::new();
        b.enable();
        b.connect(period(2), h);
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok, "hold {h}");
    }
    // RESET 10 ms, host resume 20 ms
    for (d, ok) in [(10 * MS - 1, false), (10 * MS, true)] {
        let mut b = linked();
        reset_ms(&mut b, d);
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok, "reset {d}");
    }
    for (d, ok) in [(20 * MS - 1, false), (20 * MS, true)] {
        let mut b = linked();
        host_resume(&mut b, d);
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok, "resume {d}");
    }
    // device resume 1 - 15 ms, after 5 ms of idle
    for (d, ok) in [(MS - 1, false), (MS, true), (15 * MS, true), (15 * MS + 1, false)] {
        let mut b = linked();
        dev_resume(&mut b, 6 * MS, d, d.min(2 * MS) / 2 + 1);
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok, "device resume {d}: {}", fmt(&run(LATEST, false, &b, b.t + MS)));
    }
    // suspend after 3 ms of idle, remote wake after 5 ms: measured from the IDLE start; the preceding settle of the helper is
    // 4 strobe periods + 1 us, so compute from the checker's idle start
    for (extra, ok) in [(0, true), (1, true)] {
        let mut b = linked();
        b.wait(3 * MS + extra);
        b.ev.push(HsicEv::Suspend { t: b.t });
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok);
    }
    // AUX: 1 ms, 1 ms to reset, 5 ms residency, 3 ms deassert
    for (w, ok) in [(MS - 1, false), (MS, true)] {
        let mut b = linked();
        b.aux(Host, true).wait(w).aux(Host, false);
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok, "aux {w}");
    }
    for (g, ok) in [(MS - 1, false), (MS, true)] {
        let mut b = linked();
        b.aux(Host, true).wait(2 * MS).aux(Host, false);
        b.wait(g);
        reset_ms(&mut b, 10 * MS);
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok, "reset after aux {g}");
    }
    for (r, ok) in [(5 * MS - 1, false), (5 * MS, true)] {
        let b = reconnect(r, MS);
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok, "residency {r}");
    }
    for (a, ok) in [(3 * MS, true), (3 * MS + 1, false)] {
        let b = reconnect(6 * MS, a);
        assert_eq!(run(LATEST, false, &b, b.t + MS).violations().is_empty(), ok, "aux deassert {a}");
    }
}

#[test]
fn strobe_frequency_limits_follow_the_ecn() {
    // 200 ppm slow: outside +-50 ppm (HSIC 1.0 section 4), inside +-500 ppm (ECN)
    let run_rev = |rev: Rev, ppm: i64| {
        let mut b = linked();
        b.packet(Host, 2001, ppm, ui() / 2, period(2));
        run(rev, false, &b, b.t + MS)
    };
    for (rev, ppm, ok) in [(Rev::BASE, 200, false), (LATEST, 200, true), (Rev::BASE, 0, true), (Rev::BASE, 49, true), (Rev::BASE, 51, false), (LATEST, 499, true), (LATEST, 501, false), (LATEST, -501, false), (Rev::BASE, -51, false)] {
        let c = run_rev(rev, ppm);
        assert_eq!(c.violations().is_empty(), ok, "{rev:?} {ppm} ppm: {}", fmt(&c));
        if !ok {
            only(&c, "HSIC-6");
        }
    }
    // the limits of the frequencies themselves: 239.988 / 240.012 MHz are +-50 ppm, 239.88 / 240.12 MHz +-500 ppm
    assert_eq!(strobe_limits_hz(Rev::BASE), (239_988_000, 240_012_000));
    assert_eq!(strobe_limits_hz(LATEST), (239_880_000, 240_120_000));
}

#[test]
fn receiver_setup_is_365_ps_from_the_ecn_and_300_before() {
    for (setup, rev, ok) in [(364, LATEST, false), (365, LATEST, true), (299, Rev::BASE, false), (300, Rev::BASE, true), (330, Rev::BASE, true), (330, LATEST, false)] {
        let mut b = linked();
        b.packet(Host, 41, 0, setup, period(2));
        let c = run(rev, false, &b, b.t + MS);
        assert_eq!(c.violations().is_empty(), ok, "setup {setup} {rev:?}: {}", fmt(&c));
    }
    // hold 300 ps in both: data changes 299 ps after the strobe edge
    let mut b = linked();
    b.packet(Host, 41, 0, ui() - 299, period(2));
    only(&run(LATEST, false, &b, b.t + MS), "HSIC-7");
}

#[test]
fn the_disconnect_supplement_rules_exist_only_with_it() {
    let mk = || {
        let mut b = linked();
        b.aux(Host, true).wait(MS / 2).aux(Host, false);
        b
    };
    let b = mk();
    only(&run(LATEST, false, &b, b.t + MS), "HSIC-15");
    let c = run(LATEST.without(Ecn::HsicDisconnect), false, &b, b.t + MS);
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    // the reconnect rules
    let b = reconnect(2 * MS, MS);
    only(&run(LATEST, false, &b, b.t + MS), "HSIC-17");
}

#[test]
fn keepers_always_on_is_the_alternative() {
    // a host that never toggles its keepers is fine; one that claims to toggle but does not disable them is not
    let mut b = linked();
    b.good_packet(Host);
    clean(&run(LATEST, false, &b, b.t + MS));
    only(&run(LATEST, true, &b, b.t + MS), "HSIC-8");
}

#[test]
fn connects_and_packets_are_counted() {
    let mut b = linked();
    b.good_packet(Host);
    b.good_packet(Dev);
    let c = run(LATEST, false, &b, b.t + MS);
    assert_eq!((c.connects, c.packets), (1, 2), "{}", fmt(&c));
}

// --------------------------------------------------------------------------------------------------------------------------
// the benches against the Rust twin of the RTL
// --------------------------------------------------------------------------------------------------------------------------

struct A(std::collections::HashMap<String, u64>);

impl usb::bench::Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn args(s: &str) -> A {
    A(s.split_whitespace().map(|kv| match kv.split_once('=') {
        Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
        None => (kv.trim_start_matches('+').to_string(), 1),
    }).collect())
}

fn bench_run(tick: Ps, plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    use usb::bench::{make, run_twin, twin, TickBench};
    let a = args(plus);
    let mut b: Box<dyn TickBench + Send> = make(3, tick, &a).unwrap();
    let mut dev = twin(3, tick, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, tick, 40_000_000);
    if std::env::var_os("HSIC_DEBUG").is_some() {
        for x in &v {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

const NS: Ps = 2083;
const MSP: Ps = 1_000_000;

#[test]
fn the_ns_bench_against_the_rust_twin() {
    let (ids, out) = bench_run(NS, "");
    assert!(ids.is_empty(), "{ids:?} {out:?}");
    let out = out.unwrap();
    assert!(out.contains("packets=6") && out.contains("replies=3"), "{out}");
    for (p, want) in [("+FAULT=1", "HSIC-2"), ("+FAULT=2", "HSIC-1"), ("+FAULT=3", "HSIC-3"), ("+FAULT=6", "HSIC-5"), ("+HFAULT=1", "HSIC-8"), ("+HFAULT=2", "HSIC-6"), ("+HFAULT=3", "HSIC-7"), ("+HFAULT=4", "HSIC-4")] {
        let (ids, out) = bench_run(NS, p);
        assert_eq!(ids, vec![want], "{p}: {out:?}");
    }
}

#[test]
fn the_ms_bench_against_the_rust_twin() {
    let (ids, out) = bench_run(MSP, "+HSIC_MS");
    assert!(ids.is_empty(), "{ids:?} {out:?}");
    let out = out.unwrap();
    assert!(out.contains("dev_resumes=1") && out.contains("disconnects=1"), "{out}");
    for (p, want) in [("+FAULT=4", "HSIC-11"), ("+FAULT=5", "HSIC-12"), ("+FAULT=7", "HSIC-13"), ("+HFAULT=11", "HSIC-9"), ("+HFAULT=12", "HSIC-10"), ("+HFAULT=13", "HSIC-15"), ("+HFAULT=14", "HSIC-16"), ("+HFAULT=15", "HSIC-17"), ("+HFAULT=16", "HSIC-18"), ("+HFAULT=17", "HSIC-14")] {
        let (ids, out) = bench_run(MSP, &format!("+HSIC_MS {p}"));
        assert_eq!(ids, vec![want], "{p}: {out:?}");
    }
}

#[test]
fn a_seed_sweep_never_raises_a_rule() {
    for seed in 1..=30u64 {
        let (ids, out) = bench_run(NS, &format!("+SEED={seed}"));
        assert!(ids.is_empty(), "ns seed {seed}: {ids:?} {out:?}");
    }
}
