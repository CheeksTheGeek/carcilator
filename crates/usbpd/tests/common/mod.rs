// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Trace surgery for the negative and boundary tests: a clean run of the golden node pair is captured as a list of decoded frames and pin events, one thing is changed (a
//! time, a header field, a missing event) and the trace is replayed through a fresh checker. A negative test then expects exactly the rule that the change violates.
#![allow(dead_code)]

use std::collections::BTreeSet;
use usbpd::cc::{Cable, MS, PinDrive, Ps, US};
use usbpd::chk::{Cfg, Checker, Class, Frame};
use usbpd::ev::{Event, Side};
use usbpd::harness::PdSim;
use usbpd::msg::{Hdr, Msg, ctl, dat};
use usbpd::node::{Act, Fault, NodeCfg};
use usbpd::rules::Rule;
use usbpd::typec::PortRole;

#[derive(Clone, Debug)]
pub enum Item {
    F(Frame),
    E(Event),
}

impl Item {
    pub fn key(&self) -> (Ps, u8) {
        match self {
            Item::F(f) => (f.release, 1),
            Item::E(e) => (e.t(), 0),
        }
    }
}

#[derive(Clone)]
pub struct Trace {
    pub items: Vec<Item>,
    pub class: Class,
    pub t_end: Ps,
    pub cfg: Cfg,
}

pub fn cfg_of(class: Class) -> Cfg {
    Cfg { class, cable: Cable { a_pin: 0, b_pin: 1, plug_ra: true }, vconn_required: true, unchunked_ok: false, pd: true }
}

pub struct Setup {
    pub dut: PortRole,
    pub lp: PortRole,
    pub class: Class,
    pub dut_script: Vec<(u64, Act)>,
    pub lp_script: Vec<(u64, Act)>,
    pub epr: bool,
    pub ms: u64,
    pub seed: u64,
    pub lp_faults: Vec<Fault>,
    pub dut_faults: Vec<Fault>,
    pub unplug_at: Option<u64>,
}

impl Setup {
    pub fn src(lp_script: Vec<(u64, Act)>, ms: u64) -> Setup {
        Setup { dut: PortRole::Source, lp: PortRole::Sink, class: Class::Source, dut_script: vec![], lp_script, epr: false, ms, seed: 1, lp_faults: vec![], dut_faults: vec![], unplug_at: None }
    }
    pub fn snk(lp_script: Vec<(u64, Act)>, dut_script: Vec<(u64, Act)>, ms: u64) -> Setup {
        Setup { dut: PortRole::Sink, lp: PortRole::Source, class: Class::Sink, dut_script, lp_script, epr: false, ms, seed: 2, lp_faults: vec![], dut_faults: vec![], unplug_at: None }
    }
    pub fn drp(lp_script: Vec<(u64, Act)>, dut_script: Vec<(u64, Act)>, ms: u64) -> Setup {
        Setup { dut: PortRole::Drp, lp: PortRole::Drp, class: Class::Drp, dut_script, lp_script, epr: false, ms, seed: 3, lp_faults: vec![], dut_faults: vec![], unplug_at: None }
    }
    pub fn sim(&self) -> PdSim {
        let mut a = NodeCfg::new(self.dut, self.seed);
        let mut b = NodeCfg::new(self.lp, self.seed + 100);
        a.script = self.dut_script.clone();
        b.script = self.lp_script.clone();
        a.epr = self.epr;
        b.epr = self.epr;
        a.faults = self.dut_faults.clone();
        b.faults = self.lp_faults.clone();
        if self.dut == PortRole::Drp && self.lp == PortRole::Drp {
            a.tc.timers.drp = 61 * MS;
            b.tc.timers.drp = 83 * MS;
        }
        let mut s = PdSim::new(a, b);
        if let Some(u) = self.unplug_at {
            s.run_to(u * MS);
            s.plugged = false;
            s.settle();
        }
        s.run_to(self.ms * MS);
        s
    }
    pub fn trace(&self) -> Trace {
        let s = self.sim();
        Trace::from_sim(&s, self.class)
    }
}

pub fn at(ms: u64, a: Act) -> (u64, Act) {
    (ms * MS, a)
}

impl Trace {
    pub fn from_sim(s: &PdSim, class: Class) -> Trace {
        let cfg = cfg_of(class);
        let mut c = Checker::new(cfg);
        c.run(&s.events, s.t);
        assert!(c.viol.is_empty(), "the base trace is not clean: {:?}", c.viol.iter().map(|v| (v.rule.id(), v.t / MS, v.msg.clone())).collect::<Vec<_>>());
        let mut items: Vec<Item> = c.frames.iter().cloned().map(Item::F).collect();
        // the pin events without the strong driver (the frames replace the bursts)
        let mut last: [[Option<PinDrive>; 2]; 2] = Default::default();
        for e in &s.events {
            match *e {
                Event::Pin { t, side, pin, mut d } => {
                    d.oe = false;
                    d.tx = false;
                    if last[side.idx()][pin] != Some(d) {
                        last[side.idx()][pin] = Some(d);
                        items.push(Item::E(Event::Pin { t, side, pin, d }));
                    }
                }
                other => items.push(Item::E(other)),
            }
        }
        let mut t = Trace { items, class, t_end: s.t, cfg };
        t.sort();
        t
    }

    pub fn sort(&mut self) {
        self.items.sort_by_key(|i| i.key());
    }

    pub fn replay(&self) -> Checker {
        let mut c = Checker::new(self.cfg);
        for it in &self.items {
            match it {
                Item::F(f) => c.push_frame(f.clone()),
                Item::E(e) => c.event(e),
            }
        }
        c.finish(self.t_end);
        c
    }

    pub fn rules(&self) -> BTreeSet<Rule> {
        let c = self.replay();
        let r = c.rules();
        if r.len() != 1 {
            for v in &c.viol {
                eprintln!("  {} {:?} t={} us: {}", v.rule.id(), v.rule, v.t / US, v.msg);
            }
        }
        r
    }

    /// Index of the `nth` frame (0-based) of `side` whose message satisfies `p`.
    pub fn find(&self, side: Side, nth: usize, p: impl Fn(&Msg) -> bool) -> usize {
        let mut n = 0;
        for (i, it) in self.items.iter().enumerate() {
            if let Item::F(f) = it {
                if f.side == side && f.defects.is_empty() && !f.carrier {
                    if let Some(sop) = f.sop {
                        if let Some(m) = Msg::parse(sop, &f.payload) {
                            if p(&m) {
                                if n == nth {
                                    return i;
                                }
                                n += 1;
                            }
                        }
                    }
                }
            }
        }
        panic!("no such frame ({side:?}, {nth})");
    }

    pub fn frame(&mut self, i: usize) -> &mut Frame {
        match &mut self.items[i] {
            Item::F(f) => f,
            _ => panic!("not a frame"),
        }
    }

    pub fn msg(&self, i: usize) -> Msg {
        match &self.items[i] {
            Item::F(f) => Msg::parse(f.sop.unwrap(), &f.payload).unwrap(),
            _ => panic!("not a frame"),
        }
    }

    pub fn set_msg(&mut self, i: usize, m: &Msg) {
        let f = self.frame(i);
        f.payload = m.payload();
    }

    pub fn edit(&mut self, i: usize, f: impl FnOnce(&mut Msg)) {
        let mut m = self.msg(i);
        f(&mut m);
        self.set_msg(i, &m);
    }

    pub fn hdr(&mut self, i: usize, f: impl FnOnce(&mut Hdr)) {
        self.edit(i, |m| f(&mut m.hdr));
    }

    /// Move a frame so that it starts at `start` (keeps its length).
    pub fn retime(&mut self, i: usize, start: Ps) {
        let f = self.frame(i);
        let d = f.release - f.start;
        let e = f.end - f.start;
        let l = f.last_edge - f.start;
        f.start = start;
        f.end = start + e;
        f.release = start + d;
        f.last_edge = start + l;
        self.sort();
    }

    pub fn shift(&mut self, i: usize, dt: i64) {
        let s = self.frame(i).start as i64 + dt;
        self.retime(i, s as Ps);
    }

    pub fn remove(&mut self, i: usize) {
        self.items.remove(i);
    }

    pub fn start(&self, i: usize) -> Ps {
        match &self.items[i] {
            Item::F(f) => f.start,
            Item::E(e) => e.t(),
        }
    }

    pub fn end(&self, i: usize) -> Ps {
        match &self.items[i] {
            Item::F(f) => f.end,
            Item::E(e) => e.t(),
        }
    }

    /// The first event matching `p` at or after `after`.
    pub fn find_event(&self, after: Ps, p: impl Fn(&Event) -> bool) -> usize {
        self.items.iter().position(|it| matches!(it, Item::E(e) if e.t() >= after && p(e))).expect("no such event")
    }

    pub fn set_event_time(&mut self, i: usize, t: Ps) {
        if let Item::E(e) = &mut self.items[i] {
            match e {
                Event::Pin { t: x, .. } | Event::Vbus { t: x, .. } | Event::Vconn { t: x, .. } => *x = t,
            }
        }
        self.sort();
    }

    pub fn push_frame(&mut self, f: Frame) {
        self.items.push(Item::F(f));
        self.sort();
    }

    pub fn push_event(&mut self, e: Event) {
        self.items.push(Item::E(e));
        self.sort();
    }
}

pub fn only(r: BTreeSet<Rule>, want: Rule) -> bool {
    r.len() == 1 && r.contains(&want)
}

pub fn is_ctl(ty: u8) -> impl Fn(&Msg) -> bool {
    move |m| m.hdr.is_control() && m.hdr.mtype == ty
}

pub fn is_dat(ty: u8) -> impl Fn(&Msg) -> bool {
    move |m| m.hdr.is_data() && m.hdr.mtype == ty
}

pub fn is_ext(ty: u8) -> impl Fn(&Msg) -> bool {
    move |m| m.hdr.ext && m.hdr.mtype == ty
}

pub fn is_gc() -> impl Fn(&Msg) -> bool {
    is_ctl(ctl::GOOD_CRC)
}

pub const _D: u8 = dat::SOURCE_CAP;

// ---- synthetic CC traces ----------------------------------------------------------------------------------------------------------------------------

use usbpd::cc::{RpLevel, Term};

/// A hand-written CC / VBUS / VCONN trace (only events, no frames) for the Type-C rules.
pub struct Syn {
    pub t: Trace,
}

pub fn pd(term: Term) -> PinDrive {
    PinDrive::of(term)
}

impl Syn {
    pub fn new(class: Class, t_end: Ps) -> Syn {
        Syn { t: Trace { items: vec![], class, t_end, cfg: Cfg { pd: false, ..cfg_of(class) } } }
    }
    pub fn pin(&mut self, t: Ps, side: Side, pin: usize, term: Term) -> &mut Syn {
        self.t.items.push(Item::E(Event::Pin { t, side, pin, d: pd(term) }));
        self
    }
    pub fn pins(&mut self, t: Ps, side: Side, term: Term) -> &mut Syn {
        self.pin(t, side, 0, term);
        self.pin(t, side, 1, term)
    }
    pub fn raw(&mut self, t: Ps, side: Side, pin: usize, d: PinDrive) -> &mut Syn {
        self.t.items.push(Item::E(Event::Pin { t, side, pin, d }));
        self
    }
    pub fn vbus(&mut self, t: Ps, side: Side, mv: u32) -> &mut Syn {
        self.t.items.push(Item::E(Event::Vbus { t, side, mv }));
        self
    }
    pub fn vconn(&mut self, t: Ps, side: Side, pin: usize, on: bool) -> &mut Syn {
        self.t.items.push(Item::E(Event::Vconn { t, side, pin, on }));
        self
    }
    pub fn done(mut self) -> Trace {
        self.t.sort();
        self.t
    }
}

pub const A30: Term = Term::Rp(RpLevel::A30);
pub const A15: Term = Term::Rp(RpLevel::A15);
pub const RD: Term = Term::Rd;
pub const OPEN: Term = Term::Open;

/// A Source DUT with the Sink attached from `rd_at` (the Sink's Rd on the connected pin, Open on the other): DUT Rp on both pins from 0.
pub fn syn_attach(class: Class, rd_at: Ps, t_end: Ps) -> Syn {
    let mut s = Syn::new(class, t_end);
    s.pins(0, Side::Dut, A30);
    s.pin(0, Side::Lp, 0, OPEN);
    s.pin(rd_at, Side::Lp, 1, RD);
    s
}

impl Trace {
    /// Shift every item from index `i` on by `dt` (frames and events), keeping their order.
    pub fn shift_from(&mut self, i: usize, dt: i64) {
        for it in self.items[i..].iter_mut() {
            match it {
                Item::F(f) => {
                    f.start = (f.start as i64 + dt) as Ps;
                    f.end = (f.end as i64 + dt) as Ps;
                    f.release = (f.release as i64 + dt) as Ps;
                    f.last_edge = (f.last_edge as i64 + dt) as Ps;
                }
                Item::E(e) => match e {
                    Event::Pin { t, .. } | Event::Vbus { t, .. } | Event::Vconn { t, .. } => *t = (*t as i64 + dt) as Ps,
                },
            }
        }
        self.t_end = (self.t_end as i64 + dt).max(0) as Ps;
        self.sort();
    }

    /// Index of the first item that starts at or after `t`.
    pub fn first_at(&self, t: Ps) -> usize {
        self.items.iter().position(|it| match it {
            Item::F(f) => f.start >= t,
            Item::E(e) => e.t() >= t,
        }).unwrap_or(self.items.len())
    }

    /// Drop every frame after item `i` (events stay).
    pub fn drop_frames_after(&mut self, i: usize) {
        let mut k = 0;
        self.items.retain(|it| {
            let keep = k <= i || matches!(it, Item::E(_));
            k += 1;
            keep
        });
    }

    /// A control message of the DUT with the MessageID and role bits that follow its last message, at `start`.
    pub fn dut_ctl(&self, ty: u8, start: Ps) -> Frame {
        self.dut_msg(ty, vec![], start)
    }

    pub fn dut_msg(&self, ty: u8, objs: Vec<u32>, start: Ps) -> Frame {
        let last = self.items.iter().rev().find_map(|it| match it {
            Item::F(f) if f.side == Side::Dut && f.sop == Some(usbpd::bmc::Sop::Sop) && f.defects.is_empty() => Msg::parse(f.sop.unwrap(), &f.payload).filter(|m| !(m.hdr.is_control() && m.hdr.mtype == ctl::GOOD_CRC)),
            _ => None,
        });
        let mut h = last.map(|m| m.hdr).unwrap_or_default();
        h.id = (h.id + 1) & 7;
        h.mtype = ty;
        h.ext = false;
        let m = if objs.is_empty() { Msg::control(usbpd::bmc::Sop::Sop, h) } else { Msg::data(usbpd::bmc::Sop::Sop, h, objs) };
        frame_of(Side::Dut, &m, start)
    }
}

/// A well-formed frame of `m` starting at `start` (BMC timing of the nominal unit interval, released 5 us after the last bit).
pub fn frame_of(side: Side, m: &Msg, start: Ps) -> Frame {
    let bits = usbpd::bmc::bits(m.sop, &m.payload()).len() as u64;
    let end = start + bits * usbpd::bmc::UI_NOM;
    Frame { side, start, end, release: end + 5 * US, sop: Some(m.sop), payload: m.payload(), defects: vec![], nbits: bits as usize, last_level: false, last_edge: end - usbpd::bmc::UI_NOM / 2, carrier: false }
}
