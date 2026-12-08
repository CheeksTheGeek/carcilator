// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A PL handshake master, the PS register script, the model and the monitor in one loop (the fault-isolation unit). The Carcilator foreign module uses
//! [`Ps`] and the model/monitor directly; its PL master is `rtl/versal_uref/tb_uref.sv`.
//!
//! PS script (cycle numbers from `Cfg::cal_cycles` = C): at C+50 `ref_en` is cleared, at C+60 `ref_mode` is set, at C+70 `ref_en` is set again (the sequence of the guide); two cycles after
//! the first ack `ref_en` is cleared for 100 cycles with a request pending (the refresh must wait). Faults: [`Fault::ModeOn`] writes `ref_mode` with refresh enabled,
//! [`Fault::LongChangeover`] keeps refresh disabled for 9 * tREFI + 20 cycles (the mode is written at the end, so that no request backlog builds up).

use crate::chk::{Ev, Monitor, Pins, Viol};
use crate::model::{Cfg, In, MAXCH, Model, Out, Reg1};
use crate::Fault;

pub const PL_RANKS: usize = 3;

pub struct Ps {
    cfg: Cfg,
    reg: Reg1,
    first_ack: Option<u64>,
}

impl Ps {
    pub fn new(cfg: Cfg) -> Ps {
        Ps { cfg, reg: Reg1::default(), first_ack: None }
    }

    pub fn reg(&self) -> Reg1 {
        self.reg
    }

    /// The register write of cycle `c` (model cycle number), if any; `acked` = an ack has been seen up to the previous cycle.
    pub fn step(&mut self, c: u64, acked: bool) -> Option<Reg1> {
        if acked && self.first_ack.is_none() {
            self.first_ack = Some(c);
        }
        let d0 = self.cfg.cal_cycles + 50;
        let n = self.cfg.channels;
        let mut r = self.reg;
        let f = self.cfg.fault;
        let long = 9 * self.cfg.trefi_cycles() + 10;
        let mut w = false;
        if f == Fault::ModeOn {
            if c == d0 + 10 {
                r.ref_mode = true;
                w = true;
            }
        } else if c == d0 {
            r.ref_en = [false; MAXCH];
            w = true;
        } else if c == d0 + 10 + if f == Fault::LongChangeover { long } else { 0 } {
            r.ref_mode = true;
            w = true;
        } else if c == d0 + 20 + if f == Fault::LongChangeover { long } else { 0 } {
            r.ref_en = [true; MAXCH];
            w = true;
        }
        if f != Fault::LongChangeover {
            if let Some(a) = self.first_ack {
                if c == a + 2 {
                    r.ref_en = [false; MAXCH];
                    w = true;
                } else if c == a + 102 {
                    r.ref_en = [true; MAXCH];
                    w = true;
                }
            }
        }
        let _ = n;
        if w {
            self.reg = r;
            Some(r)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum St {
    Idle(u64),
    WaitAck(u32),
    Hold(u32),
    Blip,
    Hold2(u32),
    WaitRel,
    Done,
}

#[derive(Clone, Copy)]
struct PlRk {
    st: St,
    nreq: u32,
}

pub struct Pl {
    cfg: Cfg,
    rk: [[PlRk; PL_RANKS]; MAXCH],
    pub en: [u8; MAXCH],
    rng: u64,
}

impl Pl {
    pub fn new(cfg: Cfg, seed: u64) -> Pl {
        let mut p = Pl { cfg, rk: [[PlRk { st: St::Done, nreq: 0 }; PL_RANKS]; MAXCH], en: [0; MAXCH], rng: seed.wrapping_mul(0x9E3779B97F4A7C15) | 1 };
        for ch in 0..MAXCH {
            for r in 0..PL_RANKS {
                let at = cfg.cal_cycles + 100 + 37 * (r as u64 + 3 * ch as u64) + p.rand(20);
                p.rk[ch][r].st = St::Idle(at);
            }
        }
        if cfg.fault == Fault::ReqEarly {
            p.rk[0][0].st = St::Idle(30);
        }
        p
    }

    fn rand(&mut self, n: u64) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng % n
    }

    /// Drives `en` for the next cycle from the outputs of the previous one.
    pub fn step(&mut self, c: u64, o: &Out) {
        let f = self.cfg.fault;
        let trefi = self.cfg.trefi_cycles();
        for ch in 0..self.cfg.channels {
            for r in 0..PL_RANKS {
                let bit = 1u8 << r;
                let ack = o.ack[ch] & bit != 0;
                let live = o.available && o.cal_done;
                let mut k = self.rk[ch][r];
                let early = f == Fault::ReqEarly && ch == 0 && r == 0 && k.nreq == 0;
                k.st = match k.st {
                    St::Idle(at) if c >= at && (live || early) => {
                        self.en[ch] |= bit;
                        St::WaitAck(0)
                    }
                    St::WaitAck(w) => {
                        if f == Fault::DropEarly && ch == 0 && r == 0 && k.nreq == 1 && w >= 3 {
                            self.en[ch] &= !bit;
                            St::WaitRel
                        } else if ack {
                            St::Hold(self.rand(4) as u32)
                        } else {
                            St::WaitAck(w + 1)
                        }
                    }
                    St::Hold(0) => {
                        self.en[ch] &= !bit;
                        if f == Fault::ReqReassert && ch == 0 && r == 1 && k.nreq == 0 { St::Blip } else { St::WaitRel }
                    }
                    St::Hold(h) => St::Hold(h - 1),
                    St::Blip => {
                        self.en[ch] |= bit;
                        St::Hold2(40)
                    }
                    St::Hold2(0) => {
                        self.en[ch] &= !bit;
                        St::WaitRel
                    }
                    St::Hold2(h) => St::Hold2(h - 1),
                    St::WaitRel if !ack => {
                        k.nreq += 1;
                        if f == Fault::Starve && ch == 0 && r == 2 && k.nreq >= 3 {
                            St::Done
                        } else {
                            let j = self.rand(trefi / 8);
                            St::Idle(c + trefi - j)
                        }
                    }
                    s => s,
                };
                self.rk[ch][r] = k;
            }
        }
    }
}

#[derive(Default)]
pub struct Report {
    pub viol: Vec<Viol>,
    pub acks: u64,
    pub refs: u64,
    pub reg_writes: u64,
    pub cycles: u64,
}

impl Report {
    /// The rules reported, deduplicated, in rule order.
    pub fn rules(&self) -> Vec<crate::Rule> {
        let mut v: Vec<_> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }
}

/// Runs `cycles` mc_clk cycles of master + script + model + monitor.
pub fn run(cfg: Cfg, seed: u64, cycles: u64) -> Report {
    let mut m = Model::new(cfg);
    let mut mon = Monitor::new(cfg);
    let mut pl = Pl::new(cfg, seed);
    let mut ps = Ps::new(cfg);
    let mut last = Out::default();
    let mut rep = Report::default();
    let mut seen_ack = false;
    for n in 0..cycles {
        let c = n + 1;
        pl.step(c, &last);
        let w = ps.step(c, seen_ack);
        if w.is_some() {
            rep.reg_writes += 1;
        }
        let toggle = if (c / 7) % 2 == 1 { [true; MAXCH] } else { [false; MAXCH] };
        let o = m.step(&In { rank_en: pl.en, ref_req: toggle, reg: ps.reg() });
        let pins = Pins { en: pl.en, ack: o.ack, available: o.available, cal_done: o.cal_done };
        mon.step(c * cfg.mc_clk_ps, &pins, &Ev { reg: w, refs: o.refs });
        if o.ack.iter().any(|&a| a != 0) {
            seen_ack = true;
        }
        last = o;
    }
    rep.cycles = cycles;
    rep.acks = mon.acks.iter().flatten().sum();
    rep.refs = mon.refs.iter().flatten().sum();
    rep.viol = std::mem::take(&mut mon.viol);
    rep
}
