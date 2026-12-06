// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eARC foreign modules: `Hdmi2EarcTx` (the eARC TX model of `hdmi::earc`: drives HPD, discovers the RX, sends the heartbeat, reads the Capabilities Data Structure and writes
//! the latency request) and `Hdmi2EarcMon` (the Common Mode Data Channel checker, which ends the run). Both are combinational with a `wake` clock input (10 MHz in the
//! testbench); the line is `m_en ? m_lvl : s_en ? s_lvl : 1`, assembled by the testbench.
//!
//! `Hdmi2EarcTx` ports: `wake`, `line` in, `hpd`, `m_en`, `m_lvl` out. Parameters: `MIN_COMMAS`, `READ_CDS`, `WAKE_PS`, `TIME_UNIT_FS`. Plusarg `+SEED=n` draws the HPD time,
//! the first heartbeat delay (1.5 .. 6.5 ms after COMMA OFF), the heartbeat period (46 .. 54 ms) and the latency request inside their legal ranges.
//! `Hdmi2EarcMon` ports: `wake`, `hpd`, `m_en`, `m_lvl`, `s_en`, `s_lvl`, `done` in (rising edge ends the run), `viol[31:0]` out. Parameters: `TX_READS_CDS`, `MIN_HB`
//! (heartbeats the run must have seen), `MIN_CDS` (Capabilities Data Structure reads).

use crate::common::{Reporter, TimeBase, bit, finish, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use hdmi::earc::{CmChecker, EarcTx, TxCfg};
use hdmi::rev::Rev;
use hdmi::{MS, Ps, US};

/// A parameter that a plusarg of the same name overrides (one build serves every configuration).
fn arg(init: &Init<'_>, name: &str, def: i64) -> i64 {
    init.plusarg(&format!("{name}=")).and_then(|v| v.parse().ok()).unwrap_or_else(|| param(init, name, def))
}

pub struct Hdmi2EarcTx {
    tx: EarcTx,
    tb: TimeBase,
    wake: usize,
    line: usize,
    o_hpd: usize,
    o_en: usize,
    o_lvl: usize,
}

impl Foreign for Hdmi2EarcTx {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let seed = init.plusarg("SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let mut r = periph::Rng::new(seed ^ 0xEA2C_0001);
        let mut cfg = TxCfg { min_commas: arg(init, "MIN_COMMAS", 3) as u32, read_cds: arg(init, "READ_CDS", 1) != 0, ..TxCfg::default() };
        if seed != 0 {
            cfg.hpd_at = (5 + r.below(20)) * MS;
            cfg.first_hb_delay = 1_500 * US + r.below(5_000) * US;
            cfg.hb_period = 46 * MS + r.below(8) * MS;
            cfg.latency_req = Some(r.below(251) as u8);
        }
        cfg.probe_bad_device = arg(init, "PROBE_DEV", 0) != 0;
        let hb = arg(init, "HEARTBEATS", 0);
        cfg.heartbeats = (hb > 0).then_some(hb as u32);
        Hdmi2EarcTx { tx: EarcTx::new(cfg), tb: TimeBase::new(init), wake: idx_in(init, "wake"), line: idx_in(init, "line"), o_hpd: idx_out(init, "hpd"), o_en: idx_out(init, "m_en"), o_lvl: idx_out(init, "m_lvl") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_hpd, 0);
        io.set_output(self.o_en, 0);
        io.set_output(self.o_lvl, 1);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "eARC TX", w);
        let t: Ps = self.tb.ps(io);
        let line = bit(io, self.line, true);
        let (hpd, m) = self.tx.eval(t, line);
        io.set_output(self.o_hpd, u64::from(hpd));
        io.set_output(self.o_en, u64::from(m.is_some()));
        io.set_output(self.o_lvl, u64::from(m.unwrap_or(true)));
    }
}

/// `Hdmi2DmacMon`: the Differential Mode Audio Channel checker (`hdmi::earc::dmac::DmacChecker`). Combinational: evaluated on every change of `dm` (the single-ended sign of the
/// differential signal), time from the simulation. Ports: `dm`, `done` (rising edge ends the run) in, `viol[31:0]` out. Parameters: `NOMINAL_PS` (the nominal cell period for the
/// bit rate accuracy rule, 0: not judged), `MIN_BLOCKS` / `MIN_SUBFRAMES`, `TIME_UNIT_FS`.
pub struct Hdmi2DmacMon {
    chk: hdmi::earc::dmac::DmacChecker,
    rep: Reporter,
    tb: TimeBase,
    printed: usize,
    prev_done: bool,
    done: bool,
    min_blocks: u32,
    min_sf: u32,
    hash: u64,
    last_dm: Option<bool>,
    i_dm: usize,
    i_done: usize,
    o_viol: usize,
}

impl Foreign for Hdmi2DmacMon {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mut chk = hdmi::earc::dmac::DmacChecker::new(Rev::V21);
        let nom = arg(init, "NOMINAL_PS", 100_000);
        if nom > 0 {
            chk.nominal = Some(nom as u64);
        }
        Hdmi2DmacMon {
            chk,
            rep: Reporter::new(init),
            tb: TimeBase::new(init),
            printed: 0,
            prev_done: false,
            done: false,
            min_blocks: param(init, "MIN_BLOCKS", 1) as u32,
            min_sf: param(init, "MIN_SUBFRAMES", 100) as u32,
            hash: 0xcbf2_9ce4_8422_2325,
            last_dm: None,
            i_dm: idx_in(init, "dm"),
            i_done: idx_in(init, "done"),
            o_viol: idx_out(init, "viol"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t: Ps = self.tb.ps(io);
        if !self.done {
            let dm = bit(io, self.i_dm, false);
            if self.last_dm != Some(dm) {
                // every edge time goes into the hash: the falling edge position carries the audio data, so two seeds give two hashes
                self.hash = (self.hash ^ t ^ u64::from(dm)).wrapping_mul(0x100_0000_01b3);
                self.last_dm = Some(dm);
            }
            self.chk.eval(t, dm);
            while self.printed < self.chk.violations.len() {
                let v = &self.chk.violations[self.printed];
                let (id, line) = (v.rule.id(), format!("{v}"));
                self.printed += 1;
                self.rep.violation(io, "EARC", id, &line);
            }
            let end = bit(io, self.i_done, false);
            if end && !self.prev_done {
                self.done = true;
                let counters = format!("subframes={} blocks={} umsgs={} hash={:016x}", self.chk.subframes, self.chk.blocks, self.chk.umsgs, self.hash);
                let mut why = Vec::new();
                if self.chk.blocks < self.min_blocks {
                    why.push(format!("only {} blocks (need {})", self.chk.blocks, self.min_blocks));
                }
                if self.chk.subframes < self.min_sf {
                    why.push(format!("only {} sub-frames (need {})", self.chk.subframes, self.min_sf));
                }
                let name = self.rep.name.clone();
                let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
                finish(io, "EARC", &name, res);
            }
            self.prev_done = end;
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
    }
}

pub struct Hdmi2EarcMon {
    chk: CmChecker,
    rep: Reporter,
    tb: TimeBase,
    printed: usize,
    prev_done: bool,
    done: bool,
    hash: u64,
    last_pins: u8,
    min_hb: u32,
    min_cds: u32,
    wake: usize,
    i_hpd: usize,
    i_men: usize,
    i_mlvl: usize,
    i_sen: usize,
    i_slvl: usize,
    i_done: usize,
    o_viol: usize,
}

impl Foreign for Hdmi2EarcMon {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mut chk = CmChecker::new(Rev::V21);
        chk.cfg.tx_reads_cds = arg(init, "READ_CDS", 1) != 0;
        Hdmi2EarcMon {
            chk,
            rep: Reporter::new(init),
            tb: TimeBase::new(init),
            printed: 0,
            prev_done: false,
            done: false,
            hash: 0xcbf2_9ce4_8422_2325,
            last_pins: 0xFF,
            min_hb: arg(init, "MIN_HB", 3) as u32,
            min_cds: arg(init, "MIN_CDS", 0) as u32,
            wake: idx_in(init, "wake"),
            i_hpd: idx_in(init, "hpd"),
            i_men: idx_in(init, "m_en"),
            i_mlvl: idx_in(init, "m_lvl"),
            i_sen: idx_in(init, "s_en"),
            i_slvl: idx_in(init, "s_lvl"),
            i_done: idx_in(init, "done"),
            o_viol: idx_out(init, "viol"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "eARC monitor", w);
        let t: Ps = self.tb.ps(io);
        if !self.done {
            let drv = |en: bool, lvl: bool| en.then_some(lvl);
            let m = drv(bit(io, self.i_men, false), bit(io, self.i_mlvl, true));
            let s = drv(bit(io, self.i_sen, false), bit(io, self.i_slvl, true));
            let hpd = bit(io, self.i_hpd, false);
            let pins = u8::from(hpd) | u8::from(m.is_some()) << 1 | u8::from(m == Some(true)) << 2 | u8::from(s.is_some()) << 3 | u8::from(s == Some(true)) << 4;
            if pins != self.last_pins {
                self.hash = (self.hash ^ t ^ u64::from(pins)).wrapping_mul(0x100_0000_01b3);
                self.last_pins = pins;
            }
            self.chk.eval(t, hpd, m, s);
            while self.printed < self.chk.violations.len() {
                let v = &self.chk.violations[self.printed];
                let (id, line) = (v.rule.id(), format!("{v}"));
                self.printed += 1;
                self.rep.violation(io, "EARC", id, &line);
            }
            let end = bit(io, self.i_done, false);
            if end && !self.prev_done {
                self.done = true;
                let counters = format!("heartbeats={} commas={} packets={} cds_reads={} hash={:016x}", self.chk.heartbeats, self.chk.commas, self.chk.packets, self.chk.cds_reads, self.hash);
                let mut why = Vec::new();
                if self.chk.heartbeats < self.min_hb {
                    why.push(format!("only {} heartbeats (need {})", self.chk.heartbeats, self.min_hb));
                }
                if self.chk.cds_reads < self.min_cds {
                    why.push(format!("only {} Capabilities Data Structure reads (need {})", self.chk.cds_reads, self.min_cds));
                }
                let name = self.rep.name.clone();
                let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
                finish(io, "EARC", &name, res);
            }
            self.prev_done = end;
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
    }
}
