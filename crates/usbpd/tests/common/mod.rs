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
            Item::F(f) => (if f.frs { f.start } else { f.release }, 1),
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
    pub src_pdos: Option<Vec<usbpd::msg::Pdo>>,
    pub dut_frs: bool,
    pub lp_frs: bool,
    /// Changes of the node configuration of the DUT / the LP made before the run.
    pub dut_cfg: Option<fn(&mut NodeCfg)>,
    pub lp_cfg: Option<fn(&mut NodeCfg)>,
}

impl Setup {
    pub fn src(lp_script: Vec<(u64, Act)>, ms: u64) -> Setup {
        Setup { dut: PortRole::Source, lp: PortRole::Sink, class: Class::Source, dut_script: vec![], lp_script, epr: false, ms, seed: 1, lp_faults: vec![], dut_faults: vec![], unplug_at: None, src_pdos: None, dut_frs: false, lp_frs: false, dut_cfg: None, lp_cfg: None }
    }
    pub fn snk(lp_script: Vec<(u64, Act)>, dut_script: Vec<(u64, Act)>, ms: u64) -> Setup {
        Setup { dut: PortRole::Sink, lp: PortRole::Source, class: Class::Sink, dut_script, lp_script, epr: false, ms, seed: 2, lp_faults: vec![], dut_faults: vec![], unplug_at: None, src_pdos: None, dut_frs: false, lp_frs: false, dut_cfg: None, lp_cfg: None }
    }
    pub fn drp(lp_script: Vec<(u64, Act)>, dut_script: Vec<(u64, Act)>, ms: u64) -> Setup {
        Setup { dut: PortRole::Drp, lp: PortRole::Drp, class: Class::Drp, dut_script, lp_script, epr: false, ms, seed: 3, lp_faults: vec![], dut_faults: vec![], unplug_at: None, src_pdos: None, dut_frs: false, lp_frs: false, dut_cfg: None, lp_cfg: None }
    }
    pub fn sim(&self) -> PdSim {
        let mut a = NodeCfg::new(self.dut, self.seed);
        let mut b = NodeCfg::new(self.lp, self.seed + 100);
        a.script = self.dut_script.clone();
        b.script = self.lp_script.clone();
        a.epr = self.epr;
        b.epr = self.epr;
        a.frs = self.dut_frs;
        b.frs = self.lp_frs;
        a.faults = self.dut_faults.clone();
        if let Some(p) = &self.src_pdos {
            a.src_pdos = p.clone();
        }
        b.faults = self.lp_faults.clone();
        if self.dut == PortRole::Drp && self.lp == PortRole::Drp {
            a.tc.timers.drp = 61 * MS;
            b.tc.timers.drp = 83 * MS;
        }
        if let Some(f) = self.dut_cfg {
            f(&mut a);
        }
        if let Some(f) = self.lp_cfg {
            f(&mut b);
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
    /// The trace of a run whose own traffic already breaks a rule (the negative is the base).
    pub fn trace_raw(&self) -> Trace {
        let s = self.sim();
        Trace::from_sim_opt(&s, self.class, false)
    }
}

pub fn at(ms: u64, a: Act) -> (u64, Act) {
    (ms * MS, a)
}

impl Trace {
    pub fn from_sim(s: &PdSim, class: Class) -> Trace {
        Trace::from_sim_opt(s, class, true)
    }

    pub fn from_sim_opt(s: &PdSim, class: Class, clean: bool) -> Trace {
        let cfg = cfg_of(class);
        let mut c = Checker::new(cfg);
        c.run(&s.events, s.t);
        if clean {
            assert!(c.viol.is_empty(), "the base trace is not clean: {:?}", c.viol.iter().map(|v| (v.rule.id(), v.t / MS, v.msg.clone())).collect::<Vec<_>>());
        }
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
            if let Item::F(f) = it
                && f.side == side && f.defects.is_empty() && !f.carrier
                    && let Some(sop) = f.sop
                        && let Some(m) = Msg::parse(sop, &f.payload)
                            && p(&m) {
                                if n == nth {
                                    return i;
                                }
                                n += 1;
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
            Item::F(f) => f.sop.and_then(|s| Msg::parse(s, &f.payload)).unwrap(),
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

    /// Add `delta` (mod 8) to the MessageID of every DUT message after item `i` and of the partner's GoodCRCs for them (the numbering goes on from a changed message).
    pub fn renumber_dut_after(&mut self, i: usize, delta: u8) {
        for k in i + 1..self.items.len() {
            if let Item::F(f) = &mut self.items[k] {
                let Some(sop) = f.sop else { continue };
                if sop != usbpd::bmc::Sop::Sop || !f.defects.is_empty() || f.carrier {
                    continue;
                }
                let Some(mut m) = Msg::parse(sop, &f.payload) else { continue };
                let gc = m.hdr.is_control() && m.hdr.mtype == ctl::GOOD_CRC;
                if (f.side == Side::Dut && !gc) || (f.side == Side::Lp && gc) {
                    m.hdr.id = (m.hdr.id + delta) & 7;
                    f.payload = m.payload();
                }
            }
        }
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
            Item::F(f) if f.side == Side::Dut && f.sop == Some(usbpd::bmc::Sop::Sop) && f.defects.is_empty() => f.sop.and_then(|s| Msg::parse(s, &f.payload)).filter(|m| !(m.hdr.is_control() && m.hdr.mtype == ctl::GOOD_CRC)),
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
    Frame { side, start, end, release: end + 5 * US, sop: Some(m.sop), payload: m.payload(), defects: vec![], nbits: bits as usize, last_level: false, last_edge: end - usbpd::bmc::UI_NOM / 2, carrier: false, frs: false }
}

// ---- the base scenarios -----------------------------------------------------------------------------------------------------------------------------

pub fn src_nego() -> Trace {
    Setup::src(vec![], 1500).trace()
}

pub fn src_misc() -> Trace {
    let s = vec![
        at(100, Act::GetSourceCap),
        at(500, Act::Reserved(28)),
        at(800, Act::GetSinkCap),
        at(1100, Act::GetSourceCapExt),
        at(1500, Act::Request(1, 90)),
        at(2000, Act::DrSwap),
        at(2400, Act::DiscoverIdentity),
        at(2800, Act::SoftReset),
    ];
    Setup::src(s, 4500).trace()
}

pub fn src_dup() -> Trace {
    Setup::src(vec![at(100, Act::Reserved(28))], 1200).trace()
}

pub fn src_vconn() -> Trace {
    Setup::src(vec![at(100, Act::VconnSwap)], 1500).trace()
}

pub fn snk_vconn() -> Trace {
    Setup::snk(vec![at(100, Act::VconnSwap)], vec![], 1500).trace()
}

pub fn snk_nego() -> Trace {
    Setup::snk(vec![], vec![at(100, Act::GetSourceCap)], 1500).trace()
}

pub fn src_hr() -> Trace {
    Setup::src(vec![at(100, Act::HardReset)], 6000).trace()
}

pub fn snk_hr() -> Trace {
    Setup::snk(vec![], vec![at(100, Act::HardReset)], 6000).trace()
}

pub fn src_epr() -> Trace {
    let mut s = Setup::src(vec![at(100, Act::EnterEpr)], 3000);
    s.epr = true;
    s.trace()
}

pub fn snk_epr() -> Trace {
    let mut s = Setup::snk(vec![], vec![at(100, Act::EnterEpr)], 3000);
    s.epr = true;
    s.trace()
}

pub fn src_ca() -> Trace {
    Setup { dut_script: vec![at(1000, Act::GetSinkCap)], ..Setup::src(vec![], 2500) }.trace()
}

pub fn src_repeat() -> Trace {
    Setup { dut_script: vec![at(1000, Act::GetSourceCap), at(1400, Act::GetSourceCapAgain)], ..Setup::src(vec![], 3000) }.trace()
}

pub fn snk_ca() -> Trace {
    Setup::snk(vec![], vec![at(100, Act::GetSourceCap), at(500, Act::GetSourceCap)], 2000).trace()
}

pub fn src_bist(o: u32) -> Trace {
    Setup::src(vec![at(100, Act::BistRaw(o))], 1500).trace()
}

/// DRP / DRP with the DUT as the old Source (the LP, the new Source, initiates nothing: the DUT sink side is the LP's initiator) or as the new Source.
pub fn prs(dut_old_src: bool) -> Trace {
    for (da, db) in [(61, 83), (83, 61)] {
        let mut st = Setup::drp(vec![at(100, Act::PrSwap)], vec![], 9000);
        st.seed = 3;
        let mut a = NodeCfg::new(st.dut, st.seed);
        let mut b = NodeCfg::new(st.lp, st.seed + 100);
        a.tc.timers.drp = da * MS;
        b.tc.timers.drp = db * MS;
        b.script = st.lp_script.clone();
        let mut s = PdSim::new(a, b);
        s.run_to(400 * MS);
        let dut_src_first = s.a.pr_src;
        if dut_src_first == dut_old_src {
            s.run_to(9000 * MS);
            return Trace::from_sim(&s, Class::Drp);
        }
    }
    panic!("no DRP combination gives the wanted roles");
}

/// Fast Role Swap with the DUT (a DRP, the Initial Sink) as the New Source: the LP, a Source, loses its power at 100 ms and signals.
pub fn frs_new_source() -> Trace {
    Setup { dut: PortRole::Drp, class: Class::Drp, dut_frs: true, ..Setup::snk(vec![at(100, Act::FastRoleSwap)], vec![], 2500) }.trace()
}

/// Fast Role Swap with the DUT (a DRP, the Initial Source) as the New Sink.
pub fn frs_new_sink() -> Trace {
    Setup { dut: PortRole::Drp, class: Class::Drp, lp_frs: true, dut_script: vec![at(100, Act::FastRoleSwap)], ..Setup::src(vec![], 2500) }.trace()
}

/// The Source_Capabilities of a Source with PPS: the fixed PDOs, the SPR AVS APDO and a PPS APDO (21 V, 3 A).
pub fn pps_pdos() -> Vec<usbpd::msg::Pdo> {
    use usbpd::msg::Pdo;
    vec![Pdo::fixed(5000, 3000), Pdo::fixed(9000, 3000), Pdo::fixed(15000, 3000), Pdo::fixed(20000, 3250), Pdo::SprAvs { peak: 0, ma10_15v: 300, ma10_20v: 325 }, Pdo::Pps { limited: false, max_mv100: 210, min_mv100: 33, ma50: 60 }]
}

/// The DUT, a Sink, asks for the PPS APDO and keeps the PPS Mode alive (12 s: one keep alive Request).
pub fn pps_snk() -> Trace {
    Setup { dut_cfg: Some(|c| c.snk_pps = true), lp_cfg: Some(|c| c.src_pdos = pps_pdos()), ..Setup::snk(vec![], vec![], 12000) }.trace()
}

/// The DUT, a Source with PPS, whose Sink asks for the PPS APDO and then goes quiet: the DUT sends Hard Reset when its SourcePPSCommTimer expires.
pub fn pps_src() -> Trace {
    Setup { src_pdos: Some(pps_pdos()), lp_cfg: Some(|c| {
        c.snk_pps = true;
        c.faults.push(Fault::NoPpsKeepAlive);
    }), ..Setup::src(vec![], 18500) }.trace()
}

/// The DUT, a Source in EPR Mode, whose Sink never sends EPR_KeepAlive: the DUT sends Hard Reset when its SourceEPRKeepAliveTimer expires.
pub fn epr_src_timeout() -> Trace {
    Setup { epr: true, lp_cfg: Some(|c| c.faults.push(Fault::NoEprKeepAlive)), ..Setup::src(vec![at(100, Act::EnterEpr)], 5500) }.trace()
}

#[test]
fn every_base_is_clean() {
    let _ = (frs_new_source(), frs_new_sink(), pps_snk(), pps_src(), epr_src_timeout());
    let _ = (src_nego(), src_misc(), src_vconn(), snk_vconn(), snk_nego(), src_hr(), snk_hr(), src_epr(), snk_epr(), src_ca(), src_repeat(), snk_ca(), prs(true), prs(false));
    for o in [5u32 << 28, 8 << 28, 9 << 28] {
        let _ = src_bist(o);
    }
}
