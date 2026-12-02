// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Battery Charging 1.2 detection rules: a negative per rule, ps-exact limits, the bench against the Rust twin of the PD. `BcRule` is
//! matched exhaustively in `scenario`.

use std::collections::HashMap;
use usb::Ps;
use usb::bc::*;
use usb::bench::{Args, TickBench, make, run_twin, twin};

const MS: Ps = BC_MS;
const BC_MS: Ps = 1_000_000_000;

/// A detection flow with every timed quantity a parameter.
#[derive(Clone)]
struct F {
    kind: PortKind,
    vbus: Ps,
    /// when the data pins make contact after the DCD started (None: never)
    contact: Option<Ps>,
    /// the PD starts Primary Detection this long after the contact started (debounce) or after VBUS valid when none
    dcd_len: Ps,
    prim_sample: Ps,
    sec_sample: Ps,
    overlap: bool,
    declare: Option<PortKind>,
    cdp_en: Ps,
    cdp_dis: Ps,
    sink_off: Ps,
    pullup_after_decl: Ps,
    /// a DCP: VDP_SRC comes on with the end of VDM_SRC (D+ held)
    dcp_hold: bool,
}

impl F {
    fn new(kind: PortKind) -> F {
        F {
            kind,
            vbus: 5 * MS,
            contact: Some(3 * MS),
            dcd_len: 12 * MS,
            prim_sample: 45 * MS,
            sec_sample: 45 * MS,
            overlap: false,
            declare: None,
            cdp_en: 10 * MS,
            cdp_dis: 10 * MS,
            sink_off: 5 * MS,
            pullup_after_decl: 3 * MS,
            dcp_hold: true,
        }
    }

    fn run(&self) -> BcChecker {
        let mut c = BcChecker::new();
        let t0 = self.vbus;
        c.ev(&BcEv::Vbus { t: t0, valid: true });
        let dcd = t0 + MS;
        c.ev(&BcEv::Dcd { t: dcd, on: true });
        let t_prim;
        if let Some(ct) = self.contact {
            c.ev(&BcEv::DpLow { t: dcd + ct, low: true });
            t_prim = dcd + ct + self.dcd_len;
        } else {
            t_prim = t0 + self.dcd_len;
        }
        c.ev(&BcEv::Dcd { t: t_prim, on: false });
        c.ev(&BcEv::Vdp { t: t_prim, on: true });
        c.ev(&BcEv::PortDpAbove { t: t_prim, above: true });
        if self.kind == PortKind::Cdp {
            c.ev(&BcEv::PortVdm { t: t_prim + self.cdp_en, on: true });
        }
        let hi = self.kind != PortKind::Sdp;
        let t_s1 = t_prim + self.prim_sample;
        c.ev(&BcEv::SampleDm { t: t_s1, hi });
        let mut t = t_s1;
        let kind = self.declare.unwrap_or(self.kind);
        if hi || self.overlap {
            if self.overlap {
                // VDM_SRC on while VDP_SRC is still on
                c.ev(&BcEv::Vdm { t: t + MS, on: true });
                c.ev(&BcEv::Vdp { t: t + 2 * MS, on: false });
            } else {
                c.ev(&BcEv::Vdp { t: t + MS, on: false });
                c.ev(&BcEv::Vdm { t: t + MS, on: true });
            }
            c.ev(&BcEv::PortDpAbove { t: t + MS, above: false });
            if self.kind == PortKind::Cdp {
                c.ev(&BcEv::PortVdm { t: t + MS + self.cdp_dis, on: false });
            }
            let tv = t + MS;
            let t_s2 = tv + self.sec_sample;
            c.ev(&BcEv::SampleDp { t: t_s2, hi: self.kind == PortKind::Dcp });
            c.ev(&BcEv::Vdm { t: t_s2 + MS, on: false });
            if self.kind == PortKind::Dcp && self.dcp_hold {
                c.ev(&BcEv::Vdp { t: t_s2 + MS, on: true });
            }
            t = t_s2 + MS;
        } else {
            c.ev(&BcEv::Vdp { t: t + MS, on: false });
            t += MS;
        }
        c.ev(&BcEv::Declare { t: t + MS, kind });
        let tp = t + MS + self.pullup_after_decl;
        if self.kind == PortKind::Cdp {
            c.ev(&BcEv::PortIdpSink { t: tp - 5 * MS, on: true });
        }
        c.ev(&BcEv::Pullup { t: tp, on: true });
        if self.kind == PortKind::Cdp {
            c.ev(&BcEv::PortIdpSink { t: tp + self.sink_off, on: false });
        }
        c.finish(tp + 2_000 * MS);
        c
    }
}

fn ids(c: &BcChecker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &BcChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

fn clean(f: &F) {
    let c = f.run();
    assert!(c.violations().is_empty(), "{}", fmt(&c));
}

fn only(f: &F, id: &str) {
    let c = f.run();
    assert_eq!(ids(&c), vec![id], "{}", fmt(&c));
}

fn scenario(rule: BcRule) -> (BcChecker, BcChecker) {
    use BcRule::*;
    let sdp = F::new(PortKind::Sdp);
    let cdp = F::new(PortKind::Cdp);
    let dcp = F::new(PortKind::Dcp);
    match rule {
        DcdDebounce => (sdp.run(), F { dcd_len: 5 * MS, ..sdp }.run()),
        DcdTimeout => (F { contact: None, dcd_len: 600 * MS, ..sdp.clone() }.run(), F { contact: None, dcd_len: 100 * MS, ..sdp }.run()),
        PrimaryOn => (sdp.run(), F { prim_sample: 20 * MS, ..sdp }.run()),
        SecondaryOn => (cdp.run(), F { sec_sample: 20 * MS, ..cdp }.run()),
        CdpEnable => (cdp.run(), F { cdp_en: 30 * MS, ..cdp }.run()),
        CdpDisable => (cdp.run(), F { cdp_dis: 30 * MS, ..cdp }.run()),
        SinkDisable => (cdp.run(), F { sink_off: 15 * MS, ..cdp }.run()),
        SourceExclusive => (dcp.run(), F { overlap: true, ..dcp }.run()),
        DcpKeepsDp => (dcp.run(), F { dcp_hold: false, pullup_after_decl: 400 * MS, ..dcp }.run()),
        Classify => (cdp.run(), F { declare: Some(PortKind::Dcp), ..cdp }.run()),
        RestartWait => {
            let mk = |wait: Ps| {
                let mut c = F::new(PortKind::Dcp).run();
                let t = 3_000 * MS;
                c.ev(&BcEv::Pullup { t, on: false });
                c.ev(&BcEv::Dcd { t: t + wait, on: true });
                c.ev(&BcEv::DpLow { t: t + wait + MS, low: true });
                c
            };
            (mk(210 * MS), mk(100 * MS))
        }
        SecondaryOrder => {
            let mk = |sec: bool| {
                let mut c = BcChecker::new();
                c.ev(&BcEv::Vbus { t: 0, valid: true });
                c.ev(&BcEv::Dcd { t: MS, on: true });
                c.ev(&BcEv::DpLow { t: 2 * MS, low: true });
                c.ev(&BcEv::Dcd { t: 20 * MS, on: false });
                c.ev(&BcEv::Vdp { t: 20 * MS, on: true });
                c.ev(&BcEv::SampleDm { t: 65 * MS, hi: sec });
                c.ev(&BcEv::Vdp { t: 66 * MS, on: false });
                c.ev(&BcEv::Vdm { t: 66 * MS, on: true });
                c
            };
            (mk(true), mk(false))
        }
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &r in BcRule::ALL {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: the clean twin raised {}", r.id(), fmt(&clean));
        assert_eq!(bad.rules(), vec![r], "{}: the defective twin raised {}", r.id(), fmt(&bad));
    }
}

#[test]
fn ps_exact_limits() {
    let sdp = F::new(PortKind::Sdp);
    // debounce: 10 ms of low D+
    clean(&F { dcd_len: 10 * MS, ..sdp.clone() });
    only(&F { dcd_len: 10 * MS - 1, ..sdp.clone() }, "BC-1");
    // DCD timeout without contact: 300 - 900 ms from VBUS valid
    clean(&F { contact: None, dcd_len: 300 * MS, ..sdp.clone() });
    only(&F { contact: None, dcd_len: 300 * MS - 1, ..sdp.clone() }, "BC-2");
    clean(&F { contact: None, dcd_len: 900 * MS, ..sdp.clone() });
    only(&F { contact: None, dcd_len: 900 * MS + 1, ..sdp.clone() }, "BC-2");
    // a contact that is too short but TDCD_TIMEOUT has run out: allowed
    clean(&F { contact: Some(500 * MS), dcd_len: MS, ..sdp.clone() });
    // primary / secondary: 40 ms
    clean(&F { prim_sample: 40 * MS, ..sdp.clone() });
    only(&F { prim_sample: 40 * MS - 1, ..sdp.clone() }, "BC-3");
    let cdp = F::new(PortKind::Cdp);
    clean(&F { sec_sample: 40 * MS, ..cdp.clone() });
    only(&F { sec_sample: 40 * MS - 1, ..cdp.clone() }, "BC-4");
    // CDP: VDM_SRC 20 ms, 20 ms, IDP_SINK 10 ms
    clean(&F { cdp_en: 20 * MS, ..cdp.clone() });
    only(&F { cdp_en: 20 * MS + 1, ..cdp.clone() }, "BC-5");
    clean(&F { cdp_dis: 20 * MS, ..cdp.clone() });
    only(&F { cdp_dis: 20 * MS + 1, ..cdp.clone() }, "BC-6");
    clean(&F { sink_off: 10 * MS, ..cdp.clone() });
    only(&F { sink_off: 10 * MS + 1, ..cdp.clone() }, "BC-7");
    // DCP: D+ high within 1 s of VBUS valid (the F timeline: pull-up at vbus + ...)
    let dcp = F::new(PortKind::Dcp);
    let probe = F { ..dcp.clone() }.run();
    assert!(probe.violations().is_empty());
}

#[test]
fn a_dcp_keeps_d_plus_high_without_a_gap_to_the_ps() {
    let mk = |gap: Ps| {
        let mut c = BcChecker::new();
        c.ev(&BcEv::Vbus { t: 0, valid: true });
        c.ev(&BcEv::Dcd { t: MS, on: true });
        c.ev(&BcEv::DpLow { t: 2 * MS, low: true });
        c.ev(&BcEv::Dcd { t: 20 * MS, on: false });
        c.ev(&BcEv::Vdp { t: 20 * MS, on: true });
        c.ev(&BcEv::SampleDm { t: 65 * MS, hi: true });
        c.ev(&BcEv::Vdp { t: 66 * MS, on: false });
        c.ev(&BcEv::Vdm { t: 66 * MS, on: true });
        c.ev(&BcEv::SampleDp { t: 111 * MS, hi: true });
        c.ev(&BcEv::Vdm { t: 112 * MS, on: false });
        c.ev(&BcEv::Declare { t: 112 * MS, kind: PortKind::Dcp });
        c.ev(&BcEv::Pullup { t: 112 * MS + gap, on: true });
        c.finish(5_000 * MS);
        c
    };
    assert!(mk(0).violations().is_empty());
    assert_eq!(ids(&mk(1)), vec!["BC-9"]);
    // a gap that never ends is reported at the end of the run
    let mut c = BcChecker::new();
    c.ev(&BcEv::Vbus { t: 0, valid: true });
    c.ev(&BcEv::Dcd { t: MS, on: true });
    c.ev(&BcEv::DpLow { t: 2 * MS, low: true });
    c.ev(&BcEv::Dcd { t: 20 * MS, on: false });
    c.ev(&BcEv::Vdp { t: 20 * MS, on: true });
    c.ev(&BcEv::SampleDm { t: 65 * MS, hi: true });
    c.ev(&BcEv::Vdp { t: 66 * MS, on: false });
    c.ev(&BcEv::Vdm { t: 66 * MS, on: true });
    c.ev(&BcEv::SampleDp { t: 111 * MS, hi: true });
    c.ev(&BcEv::Vdm { t: 112 * MS, on: false });
    c.finish(113 * MS);
    assert_eq!(ids(&c), vec!["BC-9"]);
}

#[test]
fn restart_wait_is_200_ms() {
    let mk = |wait: Ps| {
        let mut c = F::new(PortKind::Dcp).run();
        c.ev(&BcEv::Pullup { t: 3_000 * MS, on: false });
        c.ev(&BcEv::Dcd { t: 3_000 * MS + wait, on: true });
        c
    };
    assert!(mk(200 * MS).violations().is_empty());
    assert_eq!(ids(&mk(200 * MS - 1)), vec!["BC-11"]);
}

// --------------------------------------------------------------------------------------------------------------------------
// the bench against the Rust twin of the PD
// --------------------------------------------------------------------------------------------------------------------------

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn bench_run(plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = A(plus.split_whitespace().map(|kv| match kv.split_once('=') {
        Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
        None => (kv.trim_start_matches('+').to_string(), 1),
    }).collect());
    let tick: Ps = BC_MS;
    let mut b: Box<dyn TickBench + Send> = make(5, tick, &a).unwrap();
    let mut dev = twin(5, tick, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, tick, 20_000);
    if std::env::var_os("BC_DEBUG").is_some() {
        for x in &v {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

#[test]
fn the_bench_against_the_rust_twin() {
    for k in 1..=3 {
        let (ids, out) = bench_run(&format!("+BC_KIND={k}"));
        assert!(ids.is_empty(), "kind {k}: {ids:?} {out:?}");
        assert!(out.unwrap().contains(&format!("kind={k}")));
    }
    for p in ["+BC_NOCONTACT +BC_KIND=1", "+BC_CONTACT_AT=0 +BC_KIND=3", "+BC_RESTART +BC_KIND=3", "+BC_RESTART +BC_KIND=2"] {
        let (ids, out) = bench_run(p);
        assert!(ids.is_empty(), "{p}: {ids:?} {out:?}");
    }
    let runs: [(&str, &str); 16] = [
        ("+BC_KIND=1 +FAULT=1", "BC-1"),
        ("+BC_KIND=1 +BC_NOCONTACT +FAULT=2", "BC-2"),
        ("+BC_KIND=1 +FAULT=3", "BC-3"),
        ("+BC_KIND=2 +FAULT=4", "BC-4"),
        ("+BC_KIND=2 +HFAULT=1", "BC-5"),
        ("+BC_KIND=2 +HFAULT=2", "BC-6"),
        ("+BC_KIND=2 +HFAULT=3", "BC-7"),
        ("+BC_KIND=3 +FAULT=5", "BC-8"),
        ("+BC_KIND=3 +FAULT=6", "BC-9"),
        ("+BC_KIND=2 +FAULT=7", "BC-10"),
        ("+BC_KIND=3 +BC_RESTART +FAULT=8", "BC-11"),
        ("+BC_KIND=1 +FAULT=9", "BC-12"),
        ("+BC_KIND=1 +FAULT=10", "USB-C1"),
        ("+BC_KIND=1 +HFAULT=4", "USB-C4"),
        ("+BC_KIND=1 +FAULT=11", "USB-C5"),
        ("+BC_KIND=1 +FAULT=13", "USB-C6"),
    ];
    for (p, want) in runs {
        let (ids, out) = bench_run(p);
        assert_eq!(ids, vec![want], "{p}: {out:?}");
    }
    let (ids, out) = bench_run("+BC_KIND=1 +BC_NOCONTACT +FAULT=12");
    assert_eq!(ids, vec!["USB-C3"], "{out:?}");
}

#[test]
fn a_seed_sweep_never_raises_a_rule() {
    for seed in 1..=60u64 {
        let (ids, out) = bench_run(&format!("+SEED={seed}"));
        assert!(ids.is_empty(), "seed {seed}: {ids:?} {out:?}");
    }
}

#[test]
fn bc_edges_to_the_ps() {
    let sdp = F::new(PortKind::Sdp);
    let cdp = F::new(PortKind::Cdp);
    // data contact seen but not debounced: Primary Detection may start only after TDCD_TIMEOUT (300 ms) from VBUS valid
    // (VBUS at 5 ms, the DCD 1 ms later, the contact `contact` after it, 5 ms of D+ low before Primary Detection)
    clean(&F { contact: Some(294 * MS), dcd_len: 5 * MS, ..sdp.clone() });
    only(&F { contact: Some(294 * MS - 1), dcd_len: 5 * MS, ..sdp.clone() }, "BC-1");
    // IDP_SINK is removed within 10 ms of the connect
    clean(&F { sink_off: 10 * MS, ..cdp.clone() });
    only(&F { sink_off: 10 * MS + 1, ..cdp.clone() }, "BC-7");
    // VDP_SRC while VDM_SRC is still on (the other order of rule BC-8)
    let mut c = BcChecker::new();
    c.ev(&BcEv::Vbus { t: 0, valid: true });
    c.ev(&BcEv::Vdm { t: MS, on: true });
    c.ev(&BcEv::Vdp { t: 2 * MS, on: true });
    assert!(c.violations().iter().any(|v| v.to_string().contains("VDP_SRC enabled while VDM_SRC")), "{}", fmt(&c));
    // a CDP that never removes IDP_SINK is judged at the end of the run, 10 ms after the connect
    let fin = |t: Ps| {
        let mut c = BcChecker::new();
        c.ev(&BcEv::PortIdpSink { t: MS, on: true });
        c.ev(&BcEv::Pullup { t: 2 * MS, on: true });
        c.finish(t);
        c
    };
    assert!(fin(2 * MS + 10 * MS).violations().is_empty());
    assert!(fmt(&fin(2 * MS + 10 * MS + 1)).contains("never disabled IDP_SINK"));
    // a DCP whose D+ falls (the gap starts) at the very end of the run has no gap yet
    let gap = |t: Ps| {
        let mut c = BcChecker::new();
        c.ev(&BcEv::SampleDp { t: 5 * MS, hi: true });
        c.finish(t);
        c
    };
    assert!(gap(5 * MS).violations().is_empty());
    assert!(fmt(&gap(5 * MS + 1)).contains("D+ not held"));
}
