// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The ACE protocol checker (`ace.rs`) on the event streams of the real systems, replayed with seeded perturbations (a field flipped, an event
//! dropped, duplicated or swapped): the legal streams of `AceSystem` and `AceBench` (every transaction kind, snoops, DVM, barriers, Exclusive
//! accesses, unknown data) and of every injected fault are recorded through [`Checker::tap`], fed to a fresh checker unchanged (the verdict must be
//! the verdict of the recording) and with perturbations; the violations of every replay are pinned cumulatively (a characterisation of the checker,
//! not an independent oracle; the independent oracles are `ace_rules.rs` and `ace_chk_logic.rs`).

use amba::ace::*;
use amba::ace_pin::*;
use amba::ace_sys::*;

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("ace_replay_logic.pins").into_iter().collect()
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn feed(&mut self, v: &dyn std::fmt::Debug) {
        for b in format!("{v:?}").bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        self.0 = (self.0 ^ 0xff).wrapping_mul(0x100_0000_01b3);
    }
}

fn pin(name: &str, got: u64) {
    if std::env::var("COH_PINS_PRINT").is_ok() {
        println!("PIN (\"{name}\", {got:#018x}),");
        return;
    }
    let want = pins().get(name).copied().unwrap_or_else(|| panic!("no pin for {name}: got {got:#018x}"));
    if got != want && std::env::var("COH_FAILFAST").is_ok() {
        eprintln!("digest of {name} is {got:#018x}, pinned {want:#018x}");
        std::process::exit(101);
    }
    assert!(got == want, "digest of {name} is {got:#018x}, pinned {want:#018x}");
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

type Stream = (AceCfg, Vec<(u64, Ev)>);

fn from_sys(cfg: AceSysCfg, ops: u64) -> Stream {
    let mut s = AceSystem::new(cfg);
    s.ck.tap = Some(Vec::new());
    s.run(ops, ops * 400 + 100_000);
    assert!(s.errors.is_empty() || s.stats.cycles > 0);
    (s.ck.cfg().clone(), s.ck.tap.take().unwrap())
}

fn from_bench(mut b: AceBench, max: u64) -> Stream {
    b.mon.ck.tap = Some(Vec::new());
    b.run(max);
    (b.mon.ck.cfg().clone(), b.mon.ck.tap.take().unwrap())
}

fn streams() -> Vec<(String, Stream)> {
    let mut v = Vec::new();
    for (i, &(nc, nl, lines, issue)) in [(2usize, 1usize, 3usize, 25u32), (3, 2, 4, 60), (4, 1, 2, 90)].iter().enumerate() {
        let mut cfg = AceSysCfg::new(nc, nl, lines, 40 + i as u64);
        cfg.issue_pct = issue;
        v.push((format!("sys{i}"), from_sys(cfg, 700)));
    }
    for (i, f) in [AceFault::StaleData, AceFault::IllegalState, AceFault::MissingSnoop, AceFault::MissingRack].into_iter().enumerate() {
        let mut cfg = AceSysCfg::new(3, 1, 4, 60 + i as u64);
        cfg.fault = Some(f);
        v.push((format!("sysfault{i}"), from_sys(cfg, 3500)));
    }
    v.push(("bench".into(), from_bench(AceBench::new(3, 1, 6, 4, 5, 500, 40, None), 300_000)));
    v.push(("xdata".into(), from_bench(AceBench::new(3, 2, 6, 4, 6, 400, 40, None).with_xdata(), 300_000)));
    v.push(("barriers".into(), from_bench(AceBench::new(2, 2, 6, 4, 7, 400, 40, None).with_barriers(30, 0), 300_000)));
    v.push(("dvm".into(), from_bench(AceBench::new(3, 1, 8, 5, 8, 500, 40, None).with_dvm(25), 300_000)));
    v.push(("excl".into(), from_bench(AceBench::new(3, 2, 8, 5, 9, 500, 40, None).with_excl(35), 300_000)));
    for (i, f) in [PinFault::StaleData, PinFault::IllegalState, PinFault::MissingSnoop, PinFault::MissingRack, PinFault::ExclNoSet, PinFault::ExclOkayNoLock, PinFault::DvmBadCache, PinFault::DvmSplitId, PinFault::DvmBadPayload, PinFault::DvmShortRound, PinFault::DvmEarlyComplete, PinFault::XLost].into_iter().enumerate() {
        let b = match f {
            PinFault::ExclNoSet | PinFault::ExclOkayNoLock => AceBench::new(3, 2, 8, 5, 20 + i as u64, 1500, 40, Some(f)).with_excl(30),
            PinFault::DvmBadCache | PinFault::DvmSplitId | PinFault::DvmBadPayload | PinFault::DvmShortRound | PinFault::DvmEarlyComplete => AceBench::new(3, 1, 8, 5, 20 + i as u64, 1500, 40, Some(f)).with_dvm(25),
            PinFault::XLost => AceBench::new(3, 2, 6, 4, 20 + i as u64, 1500, 40, Some(f)).with_xdata(),
            _ => AceBench::new(3, 1, 6, 4, 20 + i as u64, 1500, 40, Some(f)),
        };
        v.push((format!("pinfault{i}"), from_bench(b, 600_000)));
    }
    v
}

fn flip<T: Copy + PartialEq>(rng: &mut Rng, v: &[T], cur: T) -> T {
    loop {
        let x = v[rng.below(v.len() as u64) as usize];
        if x != cur {
            return x;
        }
    }
}

fn perturb(rng: &mut Rng, ev: &Ev, n_mgr: usize) -> Ev {
    let mgr_other = |rng: &mut Rng, m: usize| (m + 1 + rng.below(n_mgr as u64 - 1) as usize) % n_mgr;
    let kinds = [Kind::ReadOnce, Kind::ReadShared, Kind::ReadUnique, Kind::CleanUnique, Kind::WriteBack, Kind::Evict, Kind::WriteUnique, Kind::ReadClean, Kind::MakeUnique, Kind::CleanShared, Kind::WriteClean];
    let mut e = ev.clone();
    match &mut e {
        Ev::Req(r) => match rng.below(14) {
            0 => r.mgr = mgr_other(rng, r.mgr),
            1 => r.write = !r.write,
            2 => r.id ^= 1 << rng.below(3),
            3 => r.addr ^= 1 << rng.below(12),
            4 => r.len = flip(rng, &[0, 1, 2, 3, 7, 15], r.len),
            5 => r.size = flip(rng, &[0, 1, 2, 3, 4, 5, 6], r.size),
            6 => r.burst = flip(rng, &[0, 1, 2, 3], r.burst),
            7 => r.lock = !r.lock,
            8 => r.cache = flip(rng, &[0, 1, 2, 3, 6, 7, 10, 11, 14, 15], r.cache),
            9 => r.prot = flip(rng, &[0, 1, 2, 4, 7], r.prot),
            10 => r.domain = flip(rng, &[0, 1, 2, 3], r.domain),
            11 => r.bar = flip(rng, &[0, 1, 2, 3], r.bar),
            12 => r.snoop = flip(rng, &[0, 1, 2, 3, 4, 7, 8, 9, 11, 12, 13, 14, 15], r.snoop),
            _ => r.unique = !r.unique,
        },
        Ev::R { mgr, id, last, resp } => match rng.below(4) {
            0 => *mgr = mgr_other(rng, *mgr),
            1 => *id ^= 1 << rng.below(3),
            2 => *last = !*last,
            _ => *resp ^= 1 << rng.below(4),
        },
        Ev::B { mgr, id, resp } => match rng.below(3) {
            0 => *mgr = mgr_other(rng, *mgr),
            1 => *id ^= 1 << rng.below(3),
            _ => *resp ^= 1 << rng.below(2),
        },
        Ev::Rack { mgr } | Ev::Wack { mgr } => *mgr = mgr_other(rng, *mgr),
        Ev::Ac { mgr, addr, snoop } => match rng.below(3) {
            0 => *mgr = mgr_other(rng, *mgr),
            1 => *addr ^= 1 << rng.below(12),
            _ => *snoop = flip(rng, &[0, 1, 2, 3, 4, 7, 8, 9, 13, 14, 15], *snoop),
        },
        Ev::Cr { mgr, resp } => match rng.below(2) {
            0 => *mgr = mgr_other(rng, *mgr),
            _ => *resp ^= 1 << rng.below(5),
        },
        Ev::Cd { mgr, last } => match rng.below(2) {
            0 => *mgr = mgr_other(rng, *mgr),
            _ => *last = !*last,
        },
        Ev::Unknown { mgr, .. } => *mgr = mgr_other(rng, *mgr),
        Ev::Trans { mgr, addr, from, to, why } => match rng.below(5) {
            0 => *mgr = mgr_other(rng, *mgr),
            1 => *addr ^= 1 << rng.below(12),
            2 => *from = flip(rng, &St::ALL, *from),
            3 => *to = flip(rng, &St::ALL, *to),
            _ => {
                let k = kinds[rng.below(kinds.len() as u64) as usize];
                *why = match *why {
                    Why::Read { is_shared, pass_dirty, .. } => Why::Read { kind: k, is_shared: !is_shared, pass_dirty },
                    Why::Write { shareable, .. } => Why::Write { kind: k, shareable: !shareable },
                    Why::Snoop { resp, .. } => Why::Snoop { kind: k, resp: resp ^ (1 << rng.below(5)) },
                    Why::Store => Why::Drop,
                    Why::Drop => Why::Store,
                };
            }
        },
    }
    e
}

fn replay(cfg: &AceCfg, evs: &[(u64, Ev)], rng: &mut Rng, rate: u64) -> Checker {
    let mut ck = Checker::new(cfg.clone());
    let n = cfg.classes.len();
    let mut i = 0;
    while i < evs.len() {
        let (cyc, ev) = &evs[i];
        if rate > 0 && rng.below(rate) == 0 {
            match rng.below(8) {
                0 => {} // dropped
                1 => {
                    ck.event(*cyc, ev.clone());
                    ck.event(*cyc, ev.clone());
                }
                2 if i + 1 < evs.len() => {
                    ck.event(evs[i + 1].0, evs[i + 1].1.clone());
                    ck.event(*cyc, ev.clone());
                    i += 1;
                }
                _ => ck.event(*cyc, perturb(rng, ev, n)),
            }
        } else {
            ck.event(*cyc, ev.clone());
        }
        i += 1;
    }
    ck.finish();
    ck
}

fn feed_ck(h: &mut Fnv, ck: &Checker) {
    h.feed(&(ck.violations.iter().map(|v| (v.cycle, v.rule, v.mgr, v.msg.clone())).collect::<Vec<_>>(), &ck.counts));
}

#[test]
fn recorded_streams_replay_to_their_verdicts_and_perturbed_replays_pin_every_violation() {
    let all = streams();
    let mut h = Fnv::new();
    let mut fired = std::collections::BTreeSet::new();
    let mut k = 0u32;
    for (name, (cfg, evs)) in &all {
        assert!(evs.len() > 200, "{name}: only {} events", evs.len());
        // the unperturbed replay is the recording: its verdict is the verdict of the system (clean for a clean system)
        let ck = replay(cfg, evs, &mut Rng(1), 0);
        if !name.contains("fault") {
            assert!(ck.violations.is_empty(), "{name}: {:?}", ck.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
        }
        feed_ck(&mut h, &ck);
        for seed in 1..=12u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ evs.len() as u64);
            let rate = [40, 150, 600, 2500][seed as usize % 4];
            let ck = replay(cfg, evs, &mut rng, rate);
            fired.extend(ck.violations.iter().map(|v| v.rule));
            feed_ck(&mut h, &ck);
        }
        k += 1;
        pin(&format!("replay/{k}"), h.0);
    }
    assert!(fired.len() >= 40, "only {} rules fired in the perturbed replays", fired.len());
    pin("replay", h.0);
}
