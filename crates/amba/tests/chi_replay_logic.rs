// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CHI protocol checker (`chi.rs`) on the event streams of the real systems, replayed with seeded perturbations (a field of a flit flipped, an
//! event dropped, duplicated or swapped): the legal streams of `ChiSystem` and of the pin-level nodes (reads, writes, snoops, Forwarding snoops,
//! DMT / DCT / DWT, Exclusive, atomics, DVM, Request Retry, L-credits, link activation) and of every injected fault are recorded through
//! [`Checker::tap`], fed to a fresh checker unchanged (the verdict must be the verdict of the recording) and with perturbations; the violations of
//! every replay are pinned cumulatively (a characterisation of the checker, not an independent oracle; the independent oracles are `chi_rules.rs`
//! and `chi_chk_logic.rs`).
#![allow(clippy::too_many_arguments, dead_code)]

use amba::chi::*;
use amba::chi_fabric::{ChiRni, RniCfg};
use amba::chi_link::{LinkIn, LinkOut};
use amba::chi_nodes::{CWorld, ChiMon, HnF, HnFCfg, MonCfg, RnF, RnFCfg, SnF, SnFCfg};
use amba::chi_pin::{pack, unpack};
use amba::chi_sys::*;

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("chi_replay_logic.pins").into_iter().collect()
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

/// Pack and unpack every flit crossing the pins.
fn through_pins(o: &LinkOut) -> LinkOut {
    let mut o = o.clone();
    for c in o.tx.iter_mut().filter(|c| c.v) {
        let ch = c.flit.ch;
        // the unknown plane of the data field travels beside the packed flit (the glue's `set_output_planes`)
        let xd = c.flit.xd;
        c.flit = unpack(ch, &pack(&c.flit));
        c.flit.xd = xd;
    }
    o
}

struct Bench {
    w: CWorld,
    rnfs: Vec<RnF>,
    rni: ChiRni,
    hn: HnF,
    sn: SnF,
    mon: ChiMon,
    cycle: u64,
    rev: bool,
    /// Cycle at which the pin adapter reports an unknown control value (0 = never).
    x_at: u64,
}

fn bench(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool) -> Bench {
    run(build(seed, fault, ops, rni_fault, rev, 0), ops)
}

fn build(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool, x_at: u64) -> Bench {
    build_x(seed, fault, ops, rni_fault, rev, x_at, false)
}

fn build_x(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool, x_at: u64, xdata: bool) -> Bench {
    build_d(seed, fault, ops, rni_fault, rev, x_at, xdata, (0, 0, 0))
}

/// `direct` = (DMT, DCT, DWT) percentages of the Home.
#[allow(clippy::too_many_arguments)]
fn build_d(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool, x_at: u64, xdata: bool, direct: (u32, u32, u32)) -> Bench {
    build_w(seed, fault, ops, rni_fault, rev, x_at, xdata, direct, (0, 0, 0))
}

/// `work` = (exclusive sequences, atomics, DVM operations) percentages of the RN-Fs.
#[allow(clippy::too_many_arguments)]
fn build_w(seed: u64, fault: u32, ops: u64, rni_fault: u8, rev: bool, x_at: u64, xdata: bool, direct: (u32, u32, u32), work: (u32, u32, u32)) -> Bench {
    let n_rnf = 2 + (seed % 2) as usize;
    let n_lines = 6 + (seed / 2 % 4) as usize;
    let own_lo = n_lines * 2 / 3;
    let n_rn = n_rnf + 1;
    let issue = 15 + (seed % 4) as u32 * 10;
    let w = CWorld::new(n_rnf, n_lines);
    let rnfs = (0..n_rnf).map(|i| RnF::new(RnFCfg { idx: i, n_lines, store_lines: own_lo, issue_pct: issue, seed: seed * 101 + i as u64, fault, excl_pct: work.0, atomic_pct: work.1, dvm_pct: work.2 })).collect();
    let rni = ChiRni::new(RniCfg { id: 1 + n_rnf as u16, n_lines, own_lo, n_ops: ops, seed: seed * 31 + 7, issue_pct: 30, fault: rni_fault, xdata });
    let hn = HnF::new(HnFCfg { n_rn, n_rnf, n_lines, retry_pct: 4, dmt_pct: direct.0, dct_pct: direct.1, dwt_pct: direct.2, fwd_mask: (1 << n_rnf) - 1, seed: seed * 7919 + 13, fault });
    let sn = SnF::new(SnFCfg { n_lines, seed: seed + 5, fault });
    let mon = ChiMon::new(MonCfg { n_links: n_rn + 1, ops_target: ops, quiet: 100, max_cycles: ops * 3000 + 300_000, fault, dvm_links: (1 << n_rnf) - 1 });
    Bench { w, rnfs, rni, hn, sn, mon, cycle: 0, rev, x_at }
}

fn run(mut b: Bench, ops: u64) -> Bench {
    while b.cycle < ops * 4000 + 400_000 && !b.mon.done() {
        b.step();
    }
    b
}

impl Bench {
    fn step(&mut self) {
        self.cycle += 1;
        let n_rnf = self.rnfs.len();
        // the pins of the cycle that ended: every node's registered outputs
        let mut rn_out: Vec<LinkOut> = self.rnfs.iter().map(|r| through_pins(&r.out)).collect();
        rn_out.push(through_pins(&self.rni.out));
        let hn_out: Vec<LinkOut> = self.hn.out.iter().map(through_pins).collect();
        let sn_out = through_pins(&self.sn.out);
        let n_rn = rn_out.len();
        let mut ends: Vec<(LinkOut, LinkOut)> = (0..n_rn).map(|l| (rn_out[l].clone(), hn_out[l].clone())).collect();
        ends.push((hn_out[n_rn].clone(), sn_out.clone()));
        let mut ins: Vec<LinkIn> = (0..n_rn).map(|l| LinkIn::from_peer(&rn_out[l])).collect();
        ins.push(LinkIn::from_peer(&sn_out));
        let order: Vec<usize> = if self.rev { (0..n_rn + 3).rev().collect() } else { (0..n_rn + 3).collect() };
        for k in order {
            match k {
                k if k < n_rnf => self.rnfs[k].clock(&mut self.w, true, &LinkIn::from_peer(&hn_out[k])),
                k if k == n_rnf => self.rni.clock(true, &LinkIn::from_peer(&hn_out[n_rnf])),
                k if k == n_rn => self.hn.clock(&mut self.w, true, &ins),
                k if k == n_rn + 1 => self.sn.clock(&mut self.w, true, &LinkIn::from_peer(&hn_out[n_rn])),
                _ => {
                    let rtl_done = self.rni.done();
                    let x = if self.cycle == self.x_at { vec![amba::chi::Ev::Unknown { link: 0, what: "l0a req flitv".into() }] } else { Vec::new() };
                    self.mon.clock(&mut self.w, true, &ends, x, rtl_done);
                }
            }
        }
    }

    #[allow(dead_code)]
    fn report(&self) -> String {
        format!(
            "cycle {} phase {:?} stalled {:?}; scoreboard {:?}; violations {:?}; rni ops {} checked {} errors {:?}; rn-f ops {}",
            self.cycle,
            self.mon.phase,
            self.mon.stalled,
            self.w.errors.iter().take(3).collect::<Vec<_>>(),
            self.mon.ck.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>(),
            self.rni.ops_done,
            self.rni.checked,
            self.rni.errors.iter().take(2).collect::<Vec<_>>(),
            self.w.stats.ops
        )
    }

    fn clean(&self) -> bool {
        self.mon.done() && self.mon.stalled.is_none() && self.mon.violations(&self.w) == 0 && self.rni.errors.is_empty() && self.rni.done()
    }
}

type Stream = (ChiCfg, Vec<(u64, Ev)>);

fn from_sys(cfg: ChiSysCfg, ops: u64) -> Stream {
    let mut s = ChiSystem::new(cfg);
    s.ck.tap = Some(Vec::new());
    s.run(ops, ops * 600 + 100_000);
    (s.ck.cfg().clone(), s.ck.tap.take().unwrap())
}

fn from_bench(mut b: Bench, ops: u64) -> Stream {
    b.mon.ck.tap = Some(Vec::new());
    while b.cycle < ops * 4000 + 400_000 && !b.mon.done() {
        b.step();
    }
    (b.mon.ck.cfg().clone(), b.mon.ck.tap.take().unwrap())
}

fn streams() -> Vec<(String, Stream)> {
    let mut v = Vec::new();
    for (i, &(nr, rni, lines, issue, retry)) in [(2usize, false, 2usize, 20u32, 4u32), (3, true, 4, 40, 0), (4, true, 3, 70, 8)].iter().enumerate() {
        let mut cfg = ChiSysCfg::new(nr, rni, lines, 40 + i as u64);
        cfg.issue_pct = issue;
        cfg.retry_pct = retry;
        v.push((format!("sys{i}"), from_sys(cfg, 500)));
    }
    for (i, f) in [ChiFault::StaleData, ChiFault::IllegalState, ChiFault::MissingSnoop, ChiFault::CreditLeak, ChiFault::MissingCompAck].into_iter().enumerate() {
        let mut cfg = ChiSysCfg::new(3, true, 4, 60 + i as u64);
        cfg.fault = Some(f);
        v.push((format!("sysfault{i}"), from_sys(cfg, 3000)));
    }
    #[allow(clippy::type_complexity)]
    let combos: &[((u32, u32, u32), (u32, u32, u32))] = &[((0, 0, 0), (0, 0, 0)), ((60, 0, 0), (0, 0, 0)), ((0, 60, 0), (0, 0, 0)), ((0, 0, 60), (0, 0, 0)), ((0, 0, 0), (30, 0, 0)), ((0, 0, 0), (0, 30, 0)), ((0, 0, 0), (0, 0, 30)), ((40, 40, 40), (15, 15, 20))];
    for (i, &(direct, work)) in combos.iter().enumerate() {
        v.push((format!("bench{i}"), from_bench(build_w(3 + i as u64, 0, 400, 0, i % 2 == 1, 0, i == 3, direct, work), 400)));
    }
    for code in 1..=25u32 {
        let (direct, work) = match code {
            7..=9 => ((60, 0, 0), (0, 0, 0)),
            10..=12 => ((0, 60, 0), (0, 0, 0)),
            13 => ((0, 0, 60), (0, 0, 0)),
            14..=16 => ((0, 0, 0), (30, 0, 0)),
            17..=21 => ((0, 0, 0), (0, 30, 0)),
            22..=25 => ((0, 0, 0), (0, 0, 40)),
            _ => ((0, 0, 0), (0, 0, 0)),
        };
        v.push((format!("fault{code}"), from_bench(build_w(3 + code as u64 % 5, code, 500, 0, false, 0, false, direct, work), 500)));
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

fn perturb(rng: &mut Rng, ev: &Ev, n_link: usize) -> Ev {
    let mut e = ev.clone();
    let other = |rng: &mut Rng, l: usize| (l + 1 + rng.below(n_link.max(2) as u64 - 1) as usize) % n_link;
    match &mut e {
        Ev::Flit { link, dir, flit } => match rng.below(24) {
            0 => *link = other(rng, *link),
            1 => *dir = if *dir == Dir::AtoB { Dir::BtoA } else { Dir::AtoB },
            2 => flit.ch = flip(rng, &Ch::ALL, flit.ch),
            3 => flit.src ^= 1 << rng.below(5),
            4 => flit.tgt ^= 1 << rng.below(5),
            5 => flit.txn ^= 1 << rng.below(6),
            6 | 7 => flit.opcode = flip(rng, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 0x11, 0x14, 0x15, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x26, 0x28, 0x30, 0x38, 0x39], flit.opcode),
            8 => flit.resp ^= 1 << rng.below(3),
            9 => flit.dbid ^= 1 << rng.below(4),
            10 => flit.data_id ^= 1 << rng.below(2),
            11 => flit.be ^= 1 << rng.below(32),
            12 => flit.pcrd ^= 1 << rng.below(3),
            13 => flit.addr ^= 1 << rng.below(12),
            14 => flit.size = flip(rng, &[0, 1, 2, 3, 4, 5, 6], flit.size),
            15 => flit.allow_retry = !flit.allow_retry,
            16 => flit.order = flip(rng, &[0, 1, 2, 3], flit.order),
            17 => flit.mem_attr ^= 1 << rng.below(4),
            18 => match rng.below(5) {
                0 => flit.snp_attr = !flit.snp_attr,
                1 => flit.exp_ack = !flit.exp_ack,
                2 => flit.excl = !flit.excl,
                3 => flit.ret_to_src = !flit.ret_to_src,
                _ => flit.dngsd = !flit.dngsd,
            },
            19 => flit.ret_nid ^= 1 << rng.below(4),
            20 => flit.ret_txn ^= 1 << rng.below(4),
            21 => match rng.below(3) {
                0 => flit.home_nid ^= 1 << rng.below(4),
                1 => flit.fwd_nid ^= 1 << rng.below(4),
                _ => flit.fwd_txn ^= 1 << rng.below(4),
            },
            22 => flit.fwd_state ^= 1 << rng.below(4),
            _ => flit.resp_err ^= 1 << rng.below(2),
        },
        Ev::Lcrd { link, dir, ch } => match rng.below(3) {
            0 => *link = other(rng, *link),
            1 => *dir = if *dir == Dir::AtoB { Dir::BtoA } else { Dir::AtoB },
            _ => *ch = flip(rng, &Ch::ALL, *ch),
        },
        Ev::Active { link, dir, req, ack } => match rng.below(4) {
            0 => *link = other(rng, *link),
            1 => *dir = if *dir == Dir::AtoB { Dir::BtoA } else { Dir::AtoB },
            2 => *req = !*req,
            _ => *ack = !*ack,
        },
        Ev::Pend { link, dir, ch } => match rng.below(3) {
            0 => *link = other(rng, *link),
            1 => *dir = if *dir == Dir::AtoB { Dir::BtoA } else { Dir::AtoB },
            _ => *ch = flip(rng, &Ch::ALL, *ch),
        },
        Ev::Unknown { link, .. } => *link = other(rng, *link),
        Ev::State { node, addr, from, to, why } => match rng.below(5) {
            0 => *node ^= 1 << rng.below(3),
            1 => *addr ^= 1 << rng.below(12),
            2 => *from = flip(rng, &[St::I, St::UC, St::UCE, St::UD, St::UDP, St::SC, St::SD], *from),
            3 => *to = flip(rng, &[St::I, St::UC, St::UCE, St::UD, St::UDP, St::SC, St::SD], *to),
            _ => {
                *why = match *why {
                    Why::Req { opc, resp } => Why::Req { opc, resp: resp ^ (1 << rng.below(3)) },
                    Why::Snoop { opc, dat, resp, dngsd } => match rng.below(3) {
                        0 => Why::Snoop { opc, dat: !dat, resp, dngsd },
                        1 => Why::Snoop { opc, dat, resp: resp ^ (1 << rng.below(3)), dngsd },
                        _ => Why::Snoop { opc, dat, resp, dngsd: !dngsd },
                    },
                    Why::Store => Why::Store,
                };
            }
        },
    }
    e
}

fn replay(cfg: &ChiCfg, evs: &[(u64, Ev)], rng: &mut Rng, rate: u64) -> Checker {
    let mut ck = Checker::new(cfg.clone());
    let n = cfg.links.len();
    let mut i = 0;
    while i < evs.len() {
        let (cyc, ev) = &evs[i];
        if rate > 0 && rng.below(rate) == 0 {
            match rng.below(8) {
                0 => {}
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
    h.feed(&(ck.violations.iter().map(|v| (v.cycle, v.rule, v.link, v.msg.clone())).collect::<Vec<_>>(), &ck.counts));
}

#[test]
fn recorded_streams_replay_to_their_verdicts_and_perturbed_replays_pin_every_violation() {
    let all = streams();
    let mut h = Fnv::new();
    let mut fired = std::collections::BTreeSet::new();
    let mut k = 0u32;
    for (name, (cfg, evs)) in &all {
        assert!(evs.len() > 100, "{name}: only {} events", evs.len());
        let ck = replay(cfg, evs, &mut Rng(1), 0);
        if name.starts_with("bench") || name.starts_with("sys") && !name.contains("fault") {
            assert!(ck.violations.is_empty(), "{name}: {:?}", ck.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
        }
        feed_ck(&mut h, &ck);
        for seed in 1..=8u64 {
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
