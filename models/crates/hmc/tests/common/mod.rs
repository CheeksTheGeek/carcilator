// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test bench: a host and a cube connected back to back through a one-clock wire, with the checker watching both transmitters.
#![allow(dead_code, clippy::needless_range_loop, clippy::collapsible_if)]

use hmc::chk::{C2H, ChkCfg, Checker, H2C, Pin};
use hmc::cube::{Cube, CubeCfg};
use hmc::host::{Host, HostCfg};
use hmc::link::Stage;
use hmc::pkt::{Flit, Packet, Rev};

pub const CLK: u64 = 640;

pub struct Sim {
    pub host: Host,
    pub cube: Cube,
    pub chk: Checker,
    pub c: u64,
    pub w_h: Flit,
    pub w_c: Flit,
    /// flip `mask` in the next non-NULL FLIT of the direction once cycle `at` passed
    pub flip: [Option<(u64, u128)>; 2],
    pub hits: u64,
    /// fault injection: xor this into the vault the cube reports for its first request
    pub obs_xor: u8,
    seen: u64,
    /// every beat the transmitters put out: (time, direction, FLIT)
    pub log: Vec<(u64, usize, Flit)>,
}

impl Sim {
    pub fn new(rev: Rev, seed: u64, total: usize) -> Sim {
        Sim::with_cfg(rev, seed, total, |_, _| {})
    }

    pub fn with_cfg(rev: Rev, seed: u64, total: usize, f: impl FnOnce(&mut HostCfg, &mut CubeCfg)) -> Sim {
        let mut hc = HostCfg::new(rev);
        hc.seed = seed;
        hc.total = total;
        let mut cc = CubeCfg::new(rev);
        f(&mut hc, &mut cc);
        let mut k = ChkCfg::new(rev);
        k.cube = cc.clone();
        k.irtry_tx = [hc.link.irtry_tx, cc.link.irtry_tx];
        k.rx_cap = [cc.link.rx_tokens, hc.link.rx_tokens];
        k.clk_ps = CLK;
        k.max_resp_flits = 9;
        Sim { host: Host::new(hc), cube: Cube::new(cc), chk: Checker::new(k), c: 0, w_h: 0, w_c: 0, flip: [None, None], hits: 0, obs_xor: 0, seen: 0, log: vec![] }
    }

    pub fn t(&self) -> u64 {
        self.c * CLK
    }

    /// The training sequence of Power-On and Initialization steps 4 and 5 with the lags of the timing tables (cube NULL after 50 clocks, TS1 10 clocks later,
    /// NULLs after TS1 20 clocks = 12.8 ns after the host's).
    pub fn train(&mut self) {
        self.chk.pin(0, Pin::Rst, false);
        self.chk.pin(100_000, Pin::Rst, true);
        self.c = 200;
        self.train_beats();
    }

    /// A retraining after `idle` idle clocks (the link layer state is not touched: the tests that use it look at the physical layer only).
    pub fn retrain(&mut self, idle: u64) {
        for _ in 0..idle {
            let t = self.t();
            self.host.line(0, 0);
            self.cube.line(0, 0);
            self.chk.beat_line(t, H2C, 0, 0);
            self.chk.beat_line(t, C2H, 0, 0);
            self.c += 1;
        }
        self.train_beats();
    }

    fn train_beats(&mut self) {
        let base = self.c;
        for i in 0..240u64 {
            let t = (base + i) * CLK;
            let hk = if i < 100 { 3 } else if i < 200 { 2 } else { 3 };
            let ck = if i < 50 { 1 } else if i < 110 { 3 } else if i < 220 { 2 } else { 3 };
            let hl = self.host.line(hk, 0);
            let cl = self.cube.line(ck, 0);
            self.chk.beat_line(t, H2C, hk, hl);
            self.chk.beat_line(t, C2H, ck, cl);
        }
        self.c = base + 240;
    }

    pub fn step(&mut self) {
        let t = self.t();
        let h = self.host.step(self.w_c);
        let c = self.cube.step(self.w_h);
        // corruption on the wire: the checker sees the transmitter's FLIT, the receiver the corrupted one
        let mut wire = [h, c];
        for d in 0..2 {
            if let Some((at, m)) = self.flip[d] {
                if self.c >= at && wire[d] != 0 {
                    wire[d] ^= m;
                    self.flip[d] = None;
                    self.hits += 1;
                    self.chk.wire_hit(t, d);
                }
            }
        }
        while self.seen < self.cube.executed {
            let x = if self.seen == 0 { self.obs_xor } else { 0 };
            self.seen += 1;
            // the cube reports the vault and bank of the request it executed (only the last one is kept: one request per clock at most)
            self.chk.obs(t, self.cube.last_vault ^ x, self.cube.last_bank);
        }
        self.log.push((t, H2C, h));
        self.log.push((t, C2H, c));
        let hl = self.host.line(3, h);
        let cl = self.cube.line(3, c);
        self.chk.beat_line(t, H2C, 3, hl);
        self.chk.beat_line(t, C2H, 3, cl);
        self.w_h = wire[H2C];
        self.w_c = wire[C2H];
        self.c += 1;
    }

    pub fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }

    pub fn run_until_done(&mut self, max: u64) {
        let mut n = 0;
        while !(self.host.done() && self.host.link.idle() && self.cube.link.idle()) && n < max {
            self.step();
            n += 1;
        }
        self.run(300);
        let t = self.t() + 10 * self.chk.cfg.watchdog_ps;
        self.chk.finish(t);
    }

    /// The packets of one direction in the order of the log: (time of the first FLIT, time of the tail FLIT, packet).
    pub fn packets(&self, d: usize) -> Vec<(u64, u64, Packet)> {
        let mut out = vec![];
        let mut cur: Vec<Flit> = vec![];
        let mut t0 = 0;
        let mut want = 0usize;
        // LNG is HMC 2.1 Table 12 / 14 header bits [11:7] (5 bits, up to 17 FLITs); the revision 1.1 layout (docs/ref/hmc/README.md, openHMC) has LNG[10:7] and DLN[14:11], so
        // bit 11 is a DLN bit there and a 5-bit read would misparse every packet whose DLN is odd.
        let mask: u64 = if self.chk.cfg.rev == Rev::V2_1 { 0x1F } else { 0xF };
        for (t, dd, f) in &self.log {
            if *dd != d {
                continue;
            }
            if cur.is_empty() {
                if *f == 0 {
                    continue;
                }
                t0 = *t;
                want = ((*f as u64 >> 7) & mask) as usize;
            }
            cur.push(*f);
            if cur.len() == want.max(1) {
                out.push((t0, *t, Packet::from_flits(self.chk.cfg.rev, &cur)));
                cur.clear();
            }
        }
        out
    }

    /// Run until the checker reported something, then `settle` more clocks (the fault runs of the bench do the same): a persistent fault kills the link in the end, which is
    /// not what a rule test judges.
    pub fn run_to_violation(&mut self, max: u64, settle: u64) {
        for _ in 0..max {
            self.step();
            if !self.chk.violations.is_empty() {
                self.run(settle);
                break;
            }
        }
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.chk.ids()
    }

    pub fn dump(&self) -> String {
        self.chk.violations.iter().take(6).map(|v| v.to_string()).collect::<Vec<_>>().join(" | ")
    }
}

/// A hook that applies `f` to the `k`-th packet (0-based, counting the packets of the given stage) the link sends.
pub fn nth(k: usize, stage: Stage, mut f: impl FnMut(&mut Packet) + Send + 'static) -> hmc::link::PacketHook {
    let mut n = 0usize;
    Box::new(move |p, st| {
        if st == stage {
            if n == k {
                f(p);
            }
            n += 1;
        }
    })
}

/// Build a trained simulation with `total` requests, let `setup` install faults, run `cycles` and finish.
pub fn run_with(rev: Rev, total: usize, cycles: u64, setup: impl FnOnce(&mut Sim)) -> Sim {
    let mut s = Sim::new(rev, 3, total);
    s.train();
    setup(&mut s);
    s.run_to_violation(cycles, 100);
    s
}
