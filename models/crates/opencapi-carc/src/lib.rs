// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The OpenCAPI host (data link layer + transaction layer of crates/opencapi) as a Carcilator foreign module, clocked once per flit slot (2560 ps), with the DL rule
//! checker (`OC-DL-*`) and the TL rule checker (`OC-TL-*`) watching both directions of the link at the pins.
//!
//! Clocked once per cycle of the lane layer (640 ps = a quarter of a flit slot). Pins of one direction (`tx_*` driven, `rx_*` read): the lanes (`raw`, `lbn`, `first`, `start`,
//! `hdr`, `w`, `skew`, see tools/opencapi/gen_shell.py) and the sideband beat the sender meant to send (valid with `sbv`): `kind[2:0]` (0 zeros, 1 pattern A, 2 pattern B, 3 sync,
//! 4 training block, 5 flit, 6 four short idle flits), `bn[5:0]`, `blk[63:0]`, `flit[511:0]` (byte 0 in bits 7:0). The host receives through `PhyRx` (it decodes the lanes),
//! the DL rule checker judges the sideband beats and `PhyChk` (OC-DL-35 ..) the lanes against them.
//!
//! Parameters: `REV` (0 TL 3.0 / DL 3.0, 1 TL 3.1 / DL 3.1, 2 TL 4.0 / DL 4.0), `SEED`, `NREQ` (host requests), `RUN_US` (end of the run), `ERRS` (random wire
//! errors per direction). Plusargs: `+OC_SEED=n`, `+OC_ERRS=n`, `+OC_HIT_H=i,j,..` / `+OC_HIT_D=i,j,..` (indices of the flits of the host / device transmitter the wire
//! corrupts, counted from 0), `+OC_QUIET`, `+OC_PARITY` (error detection per lane on both sides), `+OC_SHORT` (DL 3.1 only: the device sends short idle flits), `+OC_WSKEW=<ps>` (the channel delays lane 3 of the device
//! direction by that many ps).
//! Output: `OC VIOLATION [<inst>] <rule> <name> t=<ps>: <msg>`, at the end `OC E2E PASS [<inst>] <counters>` or `OC E2E FAIL [<inst>]: <reason>`, `OC RULES [<inst>] <sorted
//! ids>` and `$finish`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use opencapi::chk::{ChkCfg, Checker};
use opencapi::ep::{Cfg, Ep};
use opencapi::flit::{Flit, SLOT_PS};
use opencapi::phy::{CYCLE_PS, Cycle, LANES, PhyCfg, PhyRx, PhyTx};
use opencapi::phychk::{PhyChk, PhyChkCfg};
use opencapi::pm::Width;
use opencapi::tlchk::{TlCfg, TlChecker};
use opencapi::tlmodel::{Host, HostCfg, Req};
use opencapi::tlspec::Rev;
use opencapi::train::Beat;
use periph::{Ps, Rng};
use std::collections::VecDeque;

struct LanePins {
    sbv: usize,
    raw: usize,
    lbn: usize,
    first: usize,
    start: usize,
    hdr: usize,
    w: usize,
    skew: usize,
}

struct Pins {
    kind: usize,
    bn: usize,
    blk: usize,
    flit: usize,
    l: LanePins,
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

/// The known bits of a wide input as `n` 64-bit limbs (unknown bits read as 0).
fn wide(io: &Io<'_>, idx: usize, n: usize) -> Vec<u64> {
    let b = io.input(idx);
    let (v, u) = (b.val_plane(), b.unk_plane());
    (0..n).map(|i| v.get(i).copied().unwrap_or(0) & !u.get(i).copied().unwrap_or(0)).collect()
}

/// The sideband beat of the first cycle of a beat (`sbv`); a group of four short idle flits (kind 6) is returned as a flit carrier with `len` 0.
fn read_sideband(io: &Io<'_>, p: &Pins) -> Option<Beat> {
    if io.input_has_x(p.l.sbv) || io.input_u64(p.l.sbv) & 1 == 0 {
        return None;
    }
    if io.input_has_x(p.kind) {
        return Some(Beat::Zeros);
    }
    Some(match io.input_u64(p.kind) & 7 {
        1 => Beat::A,
        2 => Beat::B((io.input_u64(p.bn) & 0x3F) as u8),
        3 => Beat::Sync,
        4 => Beat::Block(io.input_u64(p.blk)),
        k @ (5 | 6) => {
            let w = wide(io, p.flit, 8);
            let mut f = Flit::zero(64);
            for (i, x) in w.iter().enumerate() {
                f.b[8 * i..8 * i + 8].copy_from_slice(&x.to_le_bytes());
            }
            if k == 6 {
                f.len = 0;
            }
            Beat::Flit(f)
        }
        _ => Beat::Zeros,
    })
}

fn read_cycle(io: &Io<'_>, p: &Pins, t: Ps) -> Cycle {
    let u = |i: usize| if io.input_has_x(i) { 0 } else { io.input_u64(i) };
    let hdr = u(p.l.hdr);
    let w = wide(io, p.l.w, 2);
    let sk = wide(io, p.l.skew, 2);
    let start = match u(p.l.start) & 3 {
        1 => 16,
        2 => 64,
        _ => 0,
    };
    Cycle {
        t,
        raw: (u(p.l.raw) & 7) as u8,
        bn: (u(p.l.lbn) & 0x3F) as u8,
        w: core::array::from_fn(|l| (w[l / 4] >> (16 * (l % 4))) as u16),
        first: u(p.l.first) & 1 == 1,
        hdr: core::array::from_fn(|l| (hdr >> (2 * l) & 3) as u8),
        skew: core::array::from_fn(|l| (sk[l / 4] >> (16 * (l % 4))) & 0xFFFF),
        act: 0xFF,
        start,
    }
}

fn write_cycle(io: &mut Io<'_>, p: &Pins, cy: &Cycle, sb: Option<&Beat>) {
    io.set_output(p.l.raw, cy.raw as u64);
    io.set_output(p.l.lbn, cy.bn as u64);
    io.set_output(p.l.first, cy.first as u64);
    io.set_output(
        p.l.start,
        match cy.start {
            16 => 1,
            64 => 2,
            _ => 0,
        },
    );
    io.set_output(p.l.hdr, (0..LANES).fold(0u64, |a, l| a | (cy.hdr[l] as u64) << (2 * l)));
    let mut w = [0u64; 2];
    let mut sk = [0u64; 2];
    for l in 0..LANES {
        w[l / 4] |= (cy.w[l] as u64) << (16 * (l % 4));
        sk[l / 4] |= (cy.skew[l] & 0xFFFF) << (16 * (l % 4));
    }
    io.set_output_planes(p.l.w, &w, &[0; 2]);
    io.set_output_planes(p.l.skew, &sk, &[0; 2]);
    io.set_output(p.l.sbv, sb.is_some() as u64);
    if let Some(b) = sb {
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
            io.set_output_planes(p.flit, &limbs(f), &[0; 8]);
        }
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
    pchk: PhyChk,
    ptx: PhyTx,
    prx: PhyRx,
    /// cycles of the host's transmitter still to drive (lane cycle + the sideband beat on the first one of a beat)
    txq: VecDeque<(Cycle, Option<Beat>)>,
    /// the device beat being collected: its sideband beat, its clean cycles so far, whether the wire hits it
    cur: Option<(Beat, Vec<Cycle>, bool)>,
    dec: Vec<(Ps, Beat)>,
    phy_mis: u64,
    wskew: Ps,
    /// edge counter (one per cycle clock); every fourth is a slot edge
    e: u64,
    /// slot counter
    n: u64,
    hit: [Vec<u64>; 2],
    flits: [u64; 2],
    fed: usize,
    got_fed: usize,
    run_ps: Ps,
    quiet: bool,
    printed: (usize, usize, usize),
    done: bool,
    nreq: usize,
    idle_since: Option<Ps>,
    cnt_hits: [u64; 2],
    /// width requests of the transaction layer still to make: (slot, width), `+OC_PMREQ=<slot>:<1|2|3>,..`
    pmreq: Vec<(u64, Width)>,
}

/// One bit of flit byte 3 (lane 1, cycle 0) is wrong on the wire.
fn wire_flip(cy: &mut Cycle) {
    cy.w[1] ^= 0x2000;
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
        // +OC_PMP: the power management and recalibration procedures of DL 3.1 on both sides (the device is oc_dlx.sv with the same plusarg); `+OC_RECAL=<slots>` is the
        // recalibration period of the host, `+OC_PMREQ=<slot>:<width>,..` the width requests of its transaction layer (width 1 quarter, 2 half, 3 full)
        let pmp = init.test_plusarg("OC_PMP") && rev == Rev::Tl31;
        let mut hcfg = Cfg::new(cat, true);
        if pmp {
            hcfg.pm_enabled = true;
            hcfg.recal_period = Some(init.plusarg("OC_RECAL=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(300) * SLOT_PS);
        }
        let pmreq: Vec<(u64, Width)> = init
            .plusarg("OC_PMREQ=")
            .map(|v| {
                v.split(',')
                    .filter_map(|x| {
                        let (a, b) = x.split_once(':')?;
                        Some((a.trim().parse().ok()?, Width::from_code(b.trim().parse().ok()?)?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut ep = Ep::new(hcfg);
        ep.enable();
        let parity = init.test_plusarg("OC_PARITY");
        let short = init.test_plusarg("OC_SHORT") && rev == Rev::Tl31;
        let pcfg = PhyCfg { parity, ..Default::default() };
        OcHost {
            name: init.instance.to_string(),
            rx: Pins {
                kind: idx_in(init, "rx_kind"),
                bn: idx_in(init, "rx_bn"),
                blk: idx_in(init, "rx_blk"),
                flit: idx_in(init, "rx_flit"),
                l: LanePins {
                    sbv: idx_in(init, "rx_sbv"),
                    raw: idx_in(init, "rx_raw"),
                    lbn: idx_in(init, "rx_lbn"),
                    first: idx_in(init, "rx_first"),
                    start: idx_in(init, "rx_start"),
                    hdr: idx_in(init, "rx_hdr"),
                    w: idx_in(init, "rx_w"),
                    skew: idx_in(init, "rx_skew"),
                },
            },
            tx: Pins {
                kind: idx_out(init, "tx_kind"),
                bn: idx_out(init, "tx_bn"),
                blk: idx_out(init, "tx_blk"),
                flit: idx_out(init, "tx_flit"),
                l: LanePins {
                    sbv: idx_out(init, "tx_sbv"),
                    raw: idx_out(init, "tx_raw"),
                    lbn: idx_out(init, "tx_lbn"),
                    first: idx_out(init, "tx_first"),
                    start: idx_out(init, "tx_start"),
                    hdr: idx_out(init, "tx_hdr"),
                    w: idx_out(init, "tx_w"),
                    skew: idx_out(init, "tx_skew"),
                },
            },
            rev,
            ep,
            host,
            dl: Checker::new({
                let mut c = ChkCfg::new(cat);
                c.pm_enabled = init.test_plusarg("OC_PM") || pmp;
                c.recal = pmp;
                if short {
                    c.short_idle = true;
                    c.no_short = [true, false];
                }
                c
            }),
            tl: TlChecker::new(tcfg),
            pchk: PhyChk::new(PhyChkCfg { parity, ..Default::default() }),
            ptx: PhyTx::new(pcfg.clone()),
            prx: PhyRx::new(pcfg),
            txq: VecDeque::new(),
            cur: None,
            dec: vec![],
            phy_mis: 0,
            wskew: init.plusarg("OC_WSKEW=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0),
            e: 0,
            n: 0,
            hit,
            flits: [0; 2],
            fed: 0,
            got_fed: 0,
            run_ps: init.plusarg("OC_RUN_US=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("RUN_US", 4000) as u64) * 1_000_000,
            quiet: init.test_plusarg("OC_QUIET"),
            printed: (0, 0, 0),
            done: false,
            nreq,
            idle_since: None,
            cnt_hits: [0; 2],
            pmreq,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        write_cycle(io, &self.tx, &Cycle::raw(0, 0, 0), None);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.done {
            return;
        }
        self.e += 1;
        let e = self.e;
        // ---- the device's cycle, driven at the previous edge
        if e > 1 {
            let t_c = (e - 1) * CYCLE_PS;
            let clean = read_cycle(io, &self.rx, t_c);
            let mut wire = clean.clone();
            wire.skew[3] += self.wskew;
            if let Some(b) = read_sideband(io, &self.rx) {
                let mut hit = false;
                if let Beat::Flit(f) = &b
                    && f.len != 0
                {
                    let i = self.flits[1];
                    self.flits[1] += 1;
                    hit = self.hit[1].contains(&i);
                    if hit {
                        self.cnt_hits[1] += 1;
                    }
                }
                self.cur = Some((b, vec![], hit));
            }
            if let Some((_, _, true)) = &self.cur
                && wire.first
            {
                wire_flip(&mut wire);
            }
            self.pchk.rx_view(1, &wire);
            if let Some((t, b)) = self.prx.cycle(&wire) {
                self.ep.rx(t, &b);
                self.dec.push((t, b));
            }
            if let Some(c) = self.cur.as_mut() {
                c.1.push(clean);
            }
            if let Some((b, cyc, hit)) = self.cur.clone() {
                if let Beat::Flit(f) = &b
                    && f.len == 0
                {
                    // four 16-byte idle flits, one per cycle
                    let i = cyc.len() - 1;
                    let mut s = Flit::zero(16);
                    s.b[..16].copy_from_slice(&f.b[16 * i..16 * i + 16]);
                    let sb = Beat::Flit(s);
                    let t0 = cyc[i].t;
                    let n0 = self.pchk.violations().len();
                    self.pchk.beat(1, t0, &sb, &cyc[i..=i]);
                    let hit = hit || self.phy_corrupts(n0);
                    self.dl.beat(1, t0, &sb, hit);
                    if let Some((_, d)) = self.dec.pop()
                        && d != sb
                        && !hit
                    {
                        self.phy_mis += 1;
                    }
                    if cyc.len() == 4 {
                        self.cur = None;
                    }
                } else if cyc.len() == 4 {
                    let t0 = cyc[0].t;
                    let n0 = self.pchk.violations().len();
                    self.pchk.beat(1, t0, &b, &cyc);
                    let hit = hit || self.phy_corrupts(n0);
                    self.dl.beat(1, t0, &b, hit);
                    if let Some((_, d)) = self.dec.pop()
                        && d != b
                        && !hit
                    {
                        self.phy_mis += 1;
                    }
                    self.cur = None;
                }
            }
            self.dec.truncate(8);
        }
        // ---- the host's slot: the transaction layer, the DL, a new beat
        if e.is_multiple_of(4) {
            let t = e * CYCLE_PS;
            self.n += 1;
            // the transaction layer reacts every second slot
            if self.n.is_multiple_of(2) && self.ep.queued() < 4 {
                for f in self.host.tick(t) {
                    self.ep.submit(f);
                }
            }
            while let Some(f) = self.ep.poll() {
                self.host.on_frame(&f);
            }
            while let Some(&(at, w)) = self.pmreq.first() {
                if self.n < at || !self.ep.pmf.request(w) {
                    break;
                }
                self.pmreq.remove(0);
            }
            let (beat, _dur) = self.ep.tx(t);
            let mut hit = false;
            if let Beat::Flit(_) = &beat {
                let i = self.flits[0];
                self.flits[0] += 1;
                if self.hit[0].contains(&i) {
                    hit = true;
                    self.cnt_hits[0] += 1;
                }
            }
            self.dl.beat(0, t, &beat, hit);
            let cycles = self.ptx.beat(t, &beat);
            self.pchk.beat(0, t, &beat, &cycles);
            for (k, mut cy) in cycles.into_iter().enumerate() {
                if hit && k == 0 {
                    wire_flip(&mut cy);
                }
                self.txq.push_back((cy, if k == 0 { Some(beat) } else { None }));
            }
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
                let vp = self.pchk.violations();
                while self.printed.2 < vp.len() && self.printed.2 < 40 {
                    io.print(&format!("OC VIOLATION [{}] {}\n", self.name, vp[self.printed.2]));
                    self.printed.2 += 1;
                }
            }
            // the run ends a little after the last response (credits and ACKs settle), or at the time limit
            if self.host.idle() && self.nreq > 0 && self.pmreq.is_empty() && !self.ep.pmf.in_proc() {
                let s = *self.idle_since.get_or_insert(t);
                if t > s + 400 * SLOT_PS {
                    self.report(t, io);
                    return;
                }
            }
            if t >= self.run_ps {
                self.report(t, io);
                return;
            }
        }
        // ---- drive the next cycle
        match self.txq.pop_front() {
            Some((cy, sb)) => write_cycle(io, &self.tx, &cy, sb.as_ref()),
            None => write_cycle(io, &self.tx, &Cycle::raw(e * CYCLE_PS, 0, 0), None),
        }
    }
}

impl OcHost {
    /// True when the lane checker reported a scrambling or multiplexing error since `n0` violations: the receiver at the other end gets a corrupted flit, which the DL
    /// checker has to treat as a wire error (the recovery, not the error, is judged).
    fn phy_corrupts(&self, n0: usize) -> bool {
        use opencapi::phyrules::PhyRule;
        self.pchk.violations()[n0..].iter().any(|v| matches!(v.rule, PhyRule::Scrambler | PhyRule::LaneMux))
    }

    fn report(&mut self, now: Ps, io: &mut Io<'_>) {
        self.done = true;
        self.tl.finish(now);
        let mut rules: Vec<String> = self.dl.rules().iter().map(|r| r.id().to_string()).collect();
        rules.extend(self.tl.rules().iter().map(|r| r.id().to_string()));
        rules.extend(self.pchk.rules().iter().map(|r| r.id().to_string()));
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
        if self.phy_mis != 0 && self.pchk.violations().is_empty() {
            why.push(format!("{} lane decodes differ from the device beat", self.phy_mis));
        }
        if !self.ep.is_run() {
            why.push("the link is not in the run state".to_string());
        }
        let counters = format!(
            "w_host={} w_dev={} n_width={} n_recal={} rev={} frames_h={} frames_d={} completed={} mismatches={} nacks={} replays={} retrains={} hits_h={} hits_d={} beats={}",
            self.ep.pmf.width.code(),
            self.ep.pmf.rx_pm,
            self.ep.pmf.n_width,
            self.ep.pmf.n_recal,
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
