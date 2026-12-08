// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The OpenCAPI host (data link layer + transaction layer of crates/opencapi) as a Carcilator foreign module, clocked once per flit slot (2560 ps), with the DL rule
//! checker (`OC-DL-*`) and the TL rule checker (`OC-TL-*`) watching both directions of the link at the pins.
//!
//! Pins of one direction (`tx_*` driven, `rx_*` read): `kind[2:0]` (0 zeros, 1 pattern A, 2 pattern B, 3 sync, 4 training block, 5 flit), `bn[5:0]` (repeats of
//! x'FF00' of pattern B), `blk[63:0]`, `flit[511:0]` (byte 0 in bits 7:0). Short idle flits are not used (the device reference does not implement them).
//!
//! Parameters: `REV` (0 TL 3.0 / DL 3.0, 1 TL 3.1 / DL 3.1, 2 TL 4.0 / DL 4.0), `SEED`, `NREQ` (host requests), `RUN_US` (end of the run), `ERRS` (random wire
//! errors per direction). Plusargs: `+OC_SEED=n`, `+OC_ERRS=n`, `+OC_HIT_H=i,j,..` / `+OC_HIT_D=i,j,..` (indices of the flits of the host / device transmitter the wire
//! corrupts, counted from 0), `+OC_QUIET`.
//! Output: `OC VIOLATION [<inst>] <rule> <name> t=<ps>: <msg>`, at the end `OC E2E PASS [<inst>] <counters>` or `OC E2E FAIL [<inst>]: <reason>`, `OC RULES [<inst>] <sorted
//! ids>` and `$finish`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use opencapi::chk::{ChkCfg, Checker};
use opencapi::ep::{Cfg, Ep};
use opencapi::flit::{Flit, SLOT_PS};
use opencapi::tlchk::{TlCfg, TlChecker};
use opencapi::tlmodel::{Host, HostCfg, Req};
use opencapi::tlspec::Rev;
use opencapi::train::Beat;
use periph::{Ps, Rng};

struct Pins {
    kind: usize,
    bn: usize,
    blk: usize,
    flit: usize,
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("opencapi-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("opencapi-carc: instance {} has no output port `{n}`", init.instance))
}

fn limbs(f: &Flit) -> [u64; 8] {
    core::array::from_fn(|i| u64::from_le_bytes(f.b[8 * i..8 * i + 8].try_into().unwrap()))
}

fn read_beat(io: &Io<'_>, p: &Pins) -> Beat {
    if io.input_has_x(p.kind) {
        return Beat::Zeros;
    }
    match io.input_u64(p.kind) & 7 {
        1 => Beat::A,
        2 => Beat::B((io.input_u64(p.bn) & 0x3F) as u8),
        3 => Beat::Sync,
        4 => Beat::Block(io.input_u64(p.blk)),
        5 => {
            let b = io.input(p.flit);
            let (v, u) = (b.val_plane(), b.unk_plane());
            let mut f = Flit::zero(64);
            for i in 0..8 {
                let w = v.get(i).copied().unwrap_or(0) & !u.get(i).copied().unwrap_or(0);
                f.b[8 * i..8 * i + 8].copy_from_slice(&w.to_le_bytes());
            }
            Beat::Flit(f)
        }
        _ => Beat::Zeros,
    }
}

fn write_beat(io: &mut Io<'_>, p: &Pins, b: &Beat) {
    let (kind, bn, blk) = match b {
        Beat::Zeros => (0, 0, 0),
        Beat::A => (1, 0, 0),
        Beat::B(n) => (2, *n as u64, 0),
        Beat::Sync => (3, 0, 0),
        Beat::Block(w) => (4, 0, *w),
        Beat::Flit(_) => (5, 0, 0),
    };
    io.set_output(p.kind, kind);
    io.set_output(p.bn, bn);
    io.set_output(p.blk, blk);
    if let Beat::Flit(f) = b {
        assert_eq!(f.len, 64, "opencapi-carc: short idle flits are not supported at the pins");
        io.set_output_planes(p.flit, &limbs(f), &[0; 8]);
    }
}

fn parse_list(s: Option<&str>) -> Vec<u64> {
    s.map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect()).unwrap_or_default()
}

fn rev_of(n: i64) -> Rev {
    match n {
        0 => Rev::Tl30,
        1 => Rev::Tl31,
        _ => Rev::Tl40,
    }
}

/// The request mix: memory reads and writes of 64 / 128 / 256 bytes, partial reads and writes, configuration reads and writes, in a 64 KiB window.
fn requests(rng: &mut Rng, n: usize) -> Vec<Req> {
    let mut v = vec![];
    for _ in 0..n {
        let kind = rng.below(8);
        let pick = |rng: &mut Rng, bytes: u64| (rng.below(0x10000 / bytes)) * bytes;
        let data = |rng: &mut Rng, len: usize| -> Vec<u8> { (0..len).map(|_| rng.below(256) as u8).collect() };
        v.push(match kind {
            0 | 1 => {
                let bytes = 64u64 << rng.below(3);
                Req::Read { pa: pick(rng, bytes), bytes: bytes as u32 }
            }
            2 | 3 => {
                let bytes = 64u64 << rng.below(3);
                let pa = pick(rng, bytes);
                Req::Write { pa, data: data(rng, bytes as usize) }
            }
            4 => {
                let len = 1u64 << rng.below(6);
                let pa = pick(rng, 64) + rng.below(64 / len) * len;
                Req::PrRead { pa, len: len as u32 }
            }
            5 => {
                let len = 1u64 << rng.below(6);
                let pa = pick(rng, 64) + rng.below(64 / len) * len;
                Req::PrWrite { pa, data: data(rng, len as usize) }
            }
            6 => {
                let len = 1u64 << rng.below(6);
                let pa = pick(rng, 64) % 1024 + rng.below(64 / len) * len;
                Req::CfgRead { pa, len: len as u32 }
            }
            _ => {
                let len = 1u64 << rng.below(6);
                let pa = pick(rng, 64) % 1024 + rng.below(64 / len) * len;
                Req::CfgWrite { pa, data: data(rng, len as usize) }
            }
        });
    }
    v
}

pub struct OcHost {
    name: String,
    rx: Pins,
    tx: Pins,
    rev: Rev,
    ep: Ep,
    host: Host,
    dl: Checker,
    tl: TlChecker,
    n: u64,
    hit: [Vec<u64>; 2],
    flits: [u64; 2],
    fed: usize,
    got_fed: usize,
    run_ps: Ps,
    quiet: bool,
    printed: (usize, usize),
    done: bool,
    nreq: usize,
    idle_since: Option<Ps>,
    cnt_hits: [u64; 2],
}

impl Foreign for OcHost {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let g = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let rev = rev_of(g("REV", 2));
        let seed = init.plusarg("OC_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("SEED", 1) as u64);
        let errs = init.plusarg("OC_ERRS=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("ERRS", 0) as u64);
        let mut rng = Rng::new(seed.wrapping_mul(2654435761).wrapping_add(rev as u64 + 1));
        let mut hit = [parse_list(init.plusarg("OC_HIT_H=")), parse_list(init.plusarg("OC_HIT_D="))];
        for h in hit.iter_mut() {
            for _ in 0..errs {
                h.push(40 + rng.below(500));
            }
        }
        let nreq = g("NREQ", 120) as usize;
        let mut hc = HostCfg::new(rev);
        hc.seed = seed;
        let mut host = Host::new(hc);
        for r in requests(&mut rng, nreq) {
            host.submit(r);
        }
        let cat = rev.cat();
        let mut tcfg = TlCfg::new(rev);
        tcfg.rate = [0, 0];
        let mut ep = Ep::new(Cfg::new(cat, true));
        ep.enable();
        OcHost {
            name: init.instance.to_string(),
            rx: Pins { kind: idx_in(init, "rx_kind"), bn: idx_in(init, "rx_bn"), blk: idx_in(init, "rx_blk"), flit: idx_in(init, "rx_flit") },
            tx: Pins { kind: idx_out(init, "tx_kind"), bn: idx_out(init, "tx_bn"), blk: idx_out(init, "tx_blk"), flit: idx_out(init, "tx_flit") },
            rev,
            ep,
            host,
            dl: Checker::new({
                let mut c = ChkCfg::new(cat);
                c.pm_enabled = init.test_plusarg("OC_PM");
                c
            }),
            tl: TlChecker::new(tcfg),
            n: 0,
            hit,
            flits: [0; 2],
            fed: 0,
            got_fed: 0,
            run_ps: init.plusarg("OC_RUN_US=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("RUN_US", 4000) as u64) * 1_000_000,
            quiet: init.test_plusarg("OC_QUIET"),
            printed: (0, 0),
            done: false,
            nreq,
            idle_since: None,
            cnt_hits: [0; 2],
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        write_beat(io, &self.tx, &Beat::Zeros);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.done {
            return;
        }
        let t = self.n * SLOT_PS;
        self.n += 1;
        // the device beat started one slot ago (it is registered at the pins)
        let mut rxb = read_beat(io, &self.rx);
        let mut rx_hit = false;
        if let Beat::Flit(f) = &rxb {
            let i = self.flits[1];
            self.flits[1] += 1;
            if self.hit[1].contains(&i) {
                rx_hit = true;
                self.cnt_hits[1] += 1;
            }
            let _ = f;
        }
        let rx_clean = rxb;
        if rx_hit && let Beat::Flit(f) = &mut rxb {
            f.b[3] ^= 0x20;
        }
        if self.n > 1 {
            self.dl.beat(1, t - SLOT_PS, &rx_clean, rx_hit);
            self.ep.rx(t - SLOT_PS, &rxb);
        }
        // the transaction layer reacts every second slot
        if self.n.is_multiple_of(2) && self.ep.queued() < 4 {
            for f in self.host.tick(t) {
                self.ep.submit(f);
            }
        }
        while let Some(f) = self.ep.poll() {
            self.host.on_frame(&f);
        }
        let (beat, _dur) = self.ep.tx(t);
        let mut wire = beat;
        let mut hit = false;
        if let Beat::Flit(f) = &beat {
            let i = self.flits[0];
            self.flits[0] += 1;
            if self.hit[0].contains(&i) {
                hit = true;
                self.cnt_hits[0] += 1;
                let mut g = *f;
                g.b[3] ^= 0x20;
                wire = Beat::Flit(g);
            }
        }
        self.dl.beat(0, t, &beat, hit);
        write_beat(io, &self.tx, &wire);
        // the TL checker sees the first transmission of every host frame and the first reception of every device frame
        while self.fed < self.ep.sent.len() {
            let (ft, fr) = self.ep.sent[self.fed].clone();
            self.tl.frame(0, ft, &fr);
            self.fed += 1;
        }
        while self.got_fed < self.ep.got.len() {
            let (ft, fr) = self.ep.got[self.got_fed].clone();
            self.tl.frame(1, ft, &fr);
            self.got_fed += 1;
        }
        if !self.quiet {
            let vd = self.dl.violations();
            while self.printed.0 < vd.len() && self.printed.0 < 40 {
                io.print(&format!("OC VIOLATION [{}] {}\n", self.name, vd[self.printed.0]));
                self.printed.0 += 1;
            }
            let vt = self.tl.violations();
            while self.printed.1 < vt.len() && self.printed.1 < 40 {
                io.print(&format!("OC VIOLATION [{}] {}\n", self.name, vt[self.printed.1]));
                self.printed.1 += 1;
            }
        }
        // the run ends a little after the last response (credits and ACKs settle), or at the time limit
        if self.host.idle() && self.nreq > 0 {
            let s = *self.idle_since.get_or_insert(t);
            if t > s + 400 * SLOT_PS {
                self.report(t, io);
            }
        }
        if t >= self.run_ps {
            self.report(t, io);
        }
    }
}

impl OcHost {
    fn report(&mut self, now: Ps, io: &mut Io<'_>) {
        self.done = true;
        self.tl.finish(now);
        let mut rules: Vec<String> = self.dl.rules().iter().map(|r| r.id().to_string()).collect();
        rules.extend(self.tl.rules().iter().map(|r| r.id().to_string()));
        rules.sort_by_key(|r| (r.starts_with("OC-TL"), r.rsplit('-').next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0)));
        let mut why = vec![];
        if !rules.is_empty() {
            why.push(format!("rule violations {}", rules.join(",")));
        }
        if !self.host.idle() {
            why.push(format!("{} requests did not complete (outstanding {})", self.nreq as i64 - self.host.completed as i64, self.host.outstanding()));
        }
        if self.host.mismatches != 0 {
            why.push(format!("{} read data mismatches ({})", self.host.mismatches, self.host.mismatch_info.clone().unwrap_or_default()));
        }
        if !self.ep.is_run() {
            why.push("the link is not in the run state".to_string());
        }
        let counters = format!(
            "rev={} frames_h={} frames_d={} completed={} mismatches={} nacks={} replays={} retrains={} hits_h={} hits_d={} beats={}",
            self.rev.name(),
            self.tl.frames[0],
            self.tl.frames[1],
            self.host.completed,
            self.host.mismatches,
            self.ep.n_nacks,
            self.ep.n_replays,
            self.ep.n_retrains,
            self.cnt_hits[0],
            self.cnt_hits[1],
            self.n
        );
        if why.is_empty() {
            io.print(&format!("OC E2E PASS [{}] {}\n", self.name, counters));
        } else {
            io.print(&format!("OC E2E FAIL [{}]: {} ({})\n", self.name, why.join("; "), counters));
            io.print(&format!("OC STATE [{}] host ep: {}\n", self.name, self.ep.state()));
        }
        io.print(&format!("OC RULES [{}] {}\n", self.name, rules.join(" ")));
        io.finish();
    }
}
