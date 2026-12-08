// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin level system: the controller ([`Lpddr4Mc`]) and an `lpddr4::Device` (one channel) joined by an ideal pin driver. There is no DFI LPDDR4 PHY in this repository,
//! so this is the controller side of the pins: the command bus (CS / CA / CKE centred on the rising edge of CK), the write waveform of a column command (DQS_t / DQS_c
//! preamble and toggling, DQ / DMI centred on the DQS edge), and the capture of the read burst (DQ at every CK edge while the device drives DQ and DQS).
//!
//! Time: cycle `k` has its rising CK edge at `T0 + k x tCK` and its command pins valid from a quarter clock before it.

use std::collections::BTreeMap;

use crate::ctrl::{ColEv, Cycle, Lpddr4Mc, McConfig};
use lpddr4::{Bits, ChanOut, Device, PinsIn, Violation};

#[derive(Clone, Copy)]
enum Pin {
    Reset,
    Ck,
    Cke,
    Cs,
    Ca,
    Dq,
    DqsT,
    DqsC,
    Dmi,
}

#[derive(Clone, Copy)]
struct Ev {
    pin: Pin,
    v: Bits,
    en: u32,
}

#[derive(Clone, Copy, Default)]
struct Ctl {
    dq: Bits,
    dq_en: u32,
    dqs_t: Bits,
    dqs_c: Bits,
    dqs_en: u32,
    dmi: Bits,
    dmi_en: u32,
}

struct PendRead {
    /// Cycle at which the data of this read is complete (collect then).
    due: i64,
    t0: u64,
}

pub struct Link {
    pub dev: Device,
    pub mc: Lpddr4Mc,
    pub violations: Vec<Violation>,
    tck: u64,
    t0: u64,
    cyc: i64,
    ev: BTreeMap<u64, Vec<Ev>>,
    pins: PinsIn,
    ctl: Ctl,
    out: ChanOut,
    edge_now: bool,
    beats: Vec<(u64, u16)>,
    reads: Vec<PendRead>,
    last_reset: bool,
    last_cke: bool,
    /// Reads whose burst did not show exactly 16 beats (a fault run that reads a closed bank).
    pub short_reads: u64,
    pub cycles: u64,
}

impl Link {
    pub fn new(cfg: McConfig) -> Link {
        let dcfg = cfg.cfg.clone();
        assert_eq!(dcfg.channels, 1, "the controller drives one channel");
        let tck = dcfg.tck_ps as u64;
        let mut l = Link {
            dev: Device::new(dcfg),
            mc: Lpddr4Mc::new(cfg),
            violations: vec![],
            tck,
            t0: 2 * tck,
            cyc: 0,
            ev: BTreeMap::new(),
            pins: PinsIn::default(),
            ctl: Ctl::default(),
            out: ChanOut::default(),
            edge_now: false,
            beats: vec![],
            reads: vec![],
            last_reset: false,
            last_cke: false,
            short_reads: 0,
            cycles: 0,
        };
        l.pins.reset_n = Bits::known(0);
        l.pins.ch[0].ck_t = Bits::known(0);
        l.pins.ch[0].ck_c = Bits::known(1);
        l.pins.ch[0].cke = Bits::known(0);
        l.pins.ch[0].cs = Bits::known(0);
        l.pins.ch[0].ca = Bits::known(0);
        l.eval_at(0);
        l
    }

    fn edge(&self, cyc: i64) -> u64 {
        self.t0 + cyc as u64 * self.tck
    }

    fn put(&mut self, t: u64, pin: Pin, v: Bits, en: u32) {
        self.ev.entry(t).or_default().push(Ev { pin, v, en });
    }

    fn apply(&mut self, e: Ev) {
        let c = &mut self.pins.ch[0];
        match e.pin {
            Pin::Reset => self.pins.reset_n = e.v,
            Pin::Ck => {
                self.edge_now = true;
                c.ck_t = e.v;
                c.ck_c = Bits::new(!e.v.val & 1, e.v.unk);
            }
            Pin::Cke => c.cke = e.v,
            Pin::Cs => c.cs = e.v,
            Pin::Ca => c.ca = e.v,
            Pin::Dq => {
                self.ctl.dq = e.v;
                self.ctl.dq_en = e.en;
            }
            Pin::DqsT => {
                self.ctl.dqs_t = e.v;
                self.ctl.dqs_en = e.en;
            }
            Pin::DqsC => self.ctl.dqs_c = e.v,
            Pin::Dmi => {
                self.ctl.dmi = e.v;
                self.ctl.dmi_en = e.en;
            }
        }
    }

    fn merge(&mut self) {
        let (k, o) = (self.ctl, self.out);
        let net = |ctl: Bits, en: u32, dev: Bits, oe: u32, width: u32| -> Bits {
            let (mut v, mut u) = (0, 0);
            for i in 0..width {
                let m = 1 << i;
                if oe & m != 0 {
                    v |= dev.val & m;
                    u |= dev.unk & m;
                } else if en & m != 0 {
                    v |= ctl.val & m;
                    u |= ctl.unk & m;
                } else {
                    u |= m;
                }
            }
            Bits::new(v, u)
        };
        let p = &mut self.pins.ch[0];
        p.dq = net(k.dq, k.dq_en, o.dq, o.dq_oe, 16);
        p.dqs_t = net(k.dqs_t, k.dqs_en, o.dqs_t, o.dqs_oe, 2);
        p.dqs_c = net(k.dqs_c, k.dqs_en, o.dqs_c, o.dqs_oe, 2);
        p.dmi = net(k.dmi, k.dmi_en, o.dmi, o.dmi_oe, 2);
    }

    fn eval_at(&mut self, t: u64) {
        for _ in 0..4 {
            self.merge();
            let before = self.pins;
            let out = self.dev.eval(t, &before);
            self.out = out.ch[0];
            self.merge();
            if self.pins == before {
                break;
            }
        }
        let edge = std::mem::take(&mut self.edge_now);
        let o = self.out;
        if edge && o.dq_oe != 0 && o.dqs_oe != 0 && self.beats.last().map(|b| b.0) != Some(t) {
            self.beats.push((t, o.dq.val as u16));
        }
        self.violations.extend(self.dev.take_violations());
    }

    fn step_to(&mut self, t: u64) {
        while let Some(&x) = self.ev.keys().next() {
            if x > t {
                break;
            }
            for e in self.ev.remove(&x).unwrap() {
                self.apply(e);
            }
            self.eval_at(x);
        }
        self.eval_at(t);
    }

    /// The write waveform of a column command whose last cycle is `stamp`: the first DQS_t rising edge is (WL + 1) clocks after the stamp's CK edge, two clocks of
    /// preamble before it, DQ / DMI centred on every DQS edge (the sixteen beats of a BL16 burst, DMI low: no mask).
    fn drive_write(&mut self, stamp: i64, data: &[u16; 16]) {
        let tck = self.tck as i64;
        let first = (self.edge(stamp) + (self.mc.p.wl as u64 + 1) * self.tck) as i64;
        let pre = first - 2 * tck;
        // A previous burst whose release (Hi-Z) has not happened yet when this preamble would start is continued: its releases are cancelled and the strobe stays low
        // until the first edge (the chained burst, tWPST, or a long enough low time, tWPRE).
        let mut chained = false;
        for (_, v) in self.ev.range_mut(pre as u64..) {
            let n = v.len();
            v.retain(|e| !(matches!(e.pin, Pin::Dq | Pin::Dmi | Pin::DqsT | Pin::DqsC) && e.en == 0));
            chained |= v.len() != n;
        }
        if !chained {
            self.put(pre as u64, Pin::DqsT, Bits::known(0), 3);
            self.put(pre as u64, Pin::DqsC, Bits::known(3), 3);
        }
        for (i, &d) in data.iter().enumerate() {
            let te = first + (i as i64 * tck) / 2;
            let lvl = if i % 2 == 0 { 3 } else { 0 };
            self.put(te as u64, Pin::DqsT, Bits::known(lvl), 3);
            self.put(te as u64, Pin::DqsC, Bits::known(3 - lvl), 3);
            let tq = (te - tck / 4) as u64;
            self.put(tq, Pin::Dq, Bits::known(d as u32), 0xFFFF);
            self.put(tq, Pin::Dmi, Bits::known(0), 3);
        }
        let last = first + (15 * tck) / 2;
        self.put((last + tck / 4 + 1) as u64, Pin::Dq, Bits::x(16), 0);
        self.put((last + tck / 4 + 1) as u64, Pin::Dmi, Bits::x(2), 0);
        self.put((last + tck) as u64, Pin::DqsT, Bits::x(2), 0);
        self.put((last + tck) as u64, Pin::DqsC, Bits::x(2), 0);
    }

    /// One CK cycle of the whole system.
    pub fn tick(&mut self) {
        let c: Cycle = self.mc.step();
        let k = self.cyc;
        self.cyc += 1;
        self.cycles += 1;
        let (t, tck) = (self.edge(k), self.tck);
        let setup = t - tck / 4;
        if c.reset_n != self.last_reset {
            self.last_reset = c.reset_n;
            self.put(setup, Pin::Reset, Bits::known(c.reset_n as u32), 0);
        }
        if c.cke != self.last_cke {
            self.last_cke = c.cke;
        }
        self.put(setup, Pin::Cke, Bits::known(c.cke as u32), 0);
        self.put(setup, Pin::Cs, Bits::known(c.cs as u32), 0);
        self.put(setup, Pin::Ca, Bits::known(c.ca as u32), 0);
        self.put(t, Pin::Ck, Bits::known(1), 0);
        self.put(t + tck / 2, Pin::Ck, Bits::known(0), 0);
        if let Some(ColEv { write, data }) = c.col {
            if write {
                self.drive_write(k, &data);
            } else {
                self.reads.push(PendRead { due: k + self.mc.p.rl + 14, t0: t });
            }
        }
        self.step_to(t + tck - 1 - tck / 4);
        // collect the finished read bursts
        while self.reads.first().is_some_and(|r| r.due <= k) {
            let r = self.reads.remove(0);
            // the burst: the first 16 beats at or after RL - 1 clocks, all inside ten clocks
            let lo = r.t0 + (self.mc.p.rl as u64 - 1) * self.tck;
            let got: Vec<(u64, u16)> = self.beats.iter().filter(|b| b.0 >= lo).take(16).copied().collect();
            let mut d = [0u16; 16];
            if got.len() == 16 && got[15].0 <= lo + 10 * self.tck {
                for (i, g) in got.iter().enumerate() {
                    d[i] = g.1;
                }
                let last = got[15].0;
                self.beats.retain(|b| b.0 > last);
            } else {
                self.short_reads += 1;
            }
            self.mc.read_return(d);
        }
    }

    pub fn rules(&self) -> Vec<lpddr4::Rule> {
        let mut r: Vec<lpddr4::Rule> = self.violations.iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }
}
