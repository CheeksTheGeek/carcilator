// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A software harness of two Type-C ports on one cable (no BMC): used by the unit tests and as the golden reference of the Type-C state machines.

use crate::cc::{Cable, PinDrive, Ps, Term, US};
use crate::typec::{Cfg, In, Out, Port, St};

pub struct TcSim {
    pub t: Ps,
    pub a: Port,
    pub b: Port,
    pub cable: Cable,
    pub plugged: bool,
    pub out_a: Out,
    pub out_b: Out,
    /// VBUS voltage in mV as the ports see it.
    pub vbus_mv: u32,
    pub log: Vec<(Ps, &'static str, St, St)>,
}

impl TcSim {
    pub fn new(a: Cfg, b: Cfg) -> TcSim {
        let a = Port::new(a, 0);
        let b = Port::new(b, 0);
        let cable = Cable { a_pin: 0, b_pin: 1, plug_ra: true };
        let mut s = TcSim {
            t: 0,
            out_a: Out { term: [Term::Open; 2], vbus: false, vconn: [false; 2], st: a.st },
            out_b: Out { term: [Term::Open; 2], vbus: false, vconn: [false; 2], st: b.st },
            a,
            b,
            cable,
            plugged: true,
            vbus_mv: 0,
            log: vec![],
        };
        s.settle();
        s
    }

    fn drives(o: &Out) -> [PinDrive; 2] {
        [PinDrive::of(o.term[0]), PinDrive::of(o.term[1])]
    }

    /// Evaluate both ports at the current time until nothing changes.
    pub fn settle(&mut self) {
        for _ in 0..8 {
            let (da, db) = (Self::drives(&self.out_a), Self::drives(&self.out_b));
            let (sa, sb) = if self.plugged {
                self.cable.sense(&da, &db)
            } else {
                let open = [PinDrive::open(); 2];
                let c = Cable { plug_ra: false, ..self.cable };
                (c.sense(&da, &open).0, c.sense(&open, &db).1)
            };
            self.vbus_mv = if self.out_a.vbus || self.out_b.vbus { 5000 } else { 0 };
            let (pa, pb) = (self.a.st, self.b.st);
            let oa = self.a.eval(self.t, &In { sense: sa, vbus_mv: self.vbus_mv });
            let ob = self.b.eval(self.t, &In { sense: sb, vbus_mv: self.vbus_mv });
            if oa.st != pa {
                self.log.push((self.t, "a", pa, oa.st));
            }
            if ob.st != pb {
                self.log.push((self.t, "b", pb, ob.st));
            }
            let same = oa == self.out_a && ob == self.out_b;
            self.out_a = oa;
            self.out_b = ob;
            if same {
                break;
            }
        }
    }

    /// Advance to `until` following the ports' wakes.
    pub fn run_to(&mut self, until: Ps) {
        while self.t < until {
            let w = [self.a.wake(), self.b.wake()].into_iter().flatten().min().unwrap_or(until);
            self.t = w.max(self.t + US).min(until);
            self.settle();
        }
    }

    pub fn enter_time(&self, who: &str, to: St) -> Option<Ps> {
        self.log.iter().find(|e| e.1 == who && e.3 == to).map(|e| e.0)
    }
}

// ---- two complete nodes ----------------------------------------------------------------------------------------------------------

use crate::cc::PinDrive as Pd;
use crate::ev::{Event, Side, Tracker};
use crate::node::{Node, NodeCfg, NodeOut};

/// Two complete USB PD ports on one cable. Side `Dut` is node `a`, side `Lp` node `b`. Every change of what a side drives is recorded as an event.
pub struct PdSim {
    pub t: Ps,
    pub a: Node,
    pub b: Node,
    pub cable: Cable,
    pub plugged: bool,
    pub oa: NodeOut,
    pub ob: NodeOut,
    pub vbus_mv: u32,
    pub events: Vec<Event>,
    ta: Tracker,
    tb: Tracker,
    pub vbus_drop_ps: Option<Ps>,
}

impl PdSim {
    pub fn new(a: NodeCfg, b: NodeCfg) -> PdSim {
        let blank = NodeOut { drive: [Pd::open(); 2], vbus_mv: 0, vconn: [false; 2] };
        let mut s = PdSim {
            t: 0,
            a: Node::new(a),
            b: Node::new(b),
            cable: Cable { a_pin: 0, b_pin: 1, plug_ra: true },
            plugged: true,
            oa: blank,
            ob: blank,
            vbus_mv: 0,
            events: vec![],
            ta: Tracker::default(),
            tb: Tracker::default(),
            vbus_drop_ps: None,
        };
        s.settle();
        s
    }

    pub fn settle(&mut self) {
        for _ in 0..16 {
            let (sa, sb) = if self.plugged {
                self.cable.sense(&self.oa.drive, &self.ob.drive)
            } else {
                let open = [Pd::open(); 2];
                let c = Cable { plug_ra: false, ..self.cable };
                (c.sense(&self.oa.drive, &open).0, c.sense(&open, &self.ob.drive).1)
            };
            let supplied = if self.plugged { self.oa.vbus_mv.max(self.ob.vbus_mv) } else { 0 };
            self.vbus_mv = supplied;
            let na = self.a.eval(self.t, &sa, self.vbus_mv);
            let nb = self.b.eval(self.t, &sb, self.vbus_mv);
            self.ta.push(&mut self.events, self.t, Side::Dut, &na.drive, na.vbus_mv, &na.vconn);
            self.tb.push(&mut self.events, self.t, Side::Lp, &nb.drive, nb.vbus_mv, &nb.vconn);
            let same = na == self.oa && nb == self.ob;
            self.oa = na;
            self.ob = nb;
            if same {
                break;
            }
        }
    }

    pub fn run_to(&mut self, until: Ps) {
        while self.t < until {
            let w = [self.a.wake(), self.b.wake()].into_iter().flatten().min().unwrap_or(until);
            self.t = w.max(self.t + 1).min(until);
            self.settle();
        }
    }

    /// Run until `f` holds or `until` is reached; returns whether `f` held.
    pub fn run_until(&mut self, until: Ps, f: impl Fn(&PdSim) -> bool) -> bool {
        while self.t < until {
            if f(self) {
                return true;
            }
            let w = [self.a.wake(), self.b.wake()].into_iter().flatten().min().unwrap_or(until);
            self.t = w.max(self.t + 1).min(until);
            self.settle();
        }
        f(self)
    }
}
