// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB Type-C / USB PD rule checker. It watches both ends of the cable at the pin level (what each side drives on CC1 / CC2, VBUS, VCONN, see [`crate::ev`]), decodes every
//! transmission from the line transitions and judges the device under test (`Side::Dut`) against the rules of [`Rule`]. It does not know the DUT: a rule is checked on what is on the
//! wires; the only configuration is what kind of port the DUT is (`Cfg`). Events are delivered in time order, times in ps.

mod cc;
mod pe;

use crate::bmc::{self, Defect, Sop};
use crate::cc::{Cable, MS, PinDrive, Ps, US};
use crate::ev::{Event, Side};
use crate::msg::{Msg, ctl, dat};
pub use crate::rules::Rule;
use periph::rules::Violation;
use std::collections::BTreeSet;

pub(crate) use crate::mutation::{limu, off};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Source,
    Sink,
    Drp,
}

/// What the checker knows about the DUT.
#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    pub class: Class,
    pub cable: Cable,
    /// The DUT supplies VCONN in Attached.SRC (a port with USB signalling, TC 4.5.2.2.9.1).
    pub vconn_required: bool,
    /// The DUT's Source_Capabilities advertise unchunked extended message support (PDO bit 24) and the partner's Request does too.
    pub unchunked_ok: bool,
    /// The DUT speaks USB PD: the PD obligations that start from the Type-C state (the first Source_Capabilities) apply.
    pub pd: bool,
}

impl Cfg {
    pub fn new(class: Class) -> Cfg {
        Cfg { class, cable: Cable { a_pin: 0, b_pin: 1, plug_ra: true }, vconn_required: true, unchunked_ok: false, pd: true }
    }
}

/// One decoded transmission on the CC wire.
#[derive(Clone, Debug)]
pub struct Frame {
    pub side: Side,
    pub start: Ps,
    /// End of the last bit.
    pub end: Ps,
    /// The driver let go of the line.
    pub release: Ps,
    pub sop: Option<Sop>,
    pub payload: Vec<u8>,
    pub defects: Vec<Defect>,
    pub nbits: usize,
    pub last_level: bool,
    pub last_edge: Ps,
    pub carrier: bool,
    /// The Fast Role Swap signal: the strong driver held CC low without a bit transition (`start .. release`).
    pub frs: bool,
}

/// A message on the wire, as the protocol layer sees it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub side: Side,
    pub msg: Msg,
    pub start: Ps,
    pub end: Ps,
    /// The end of the GoodCRC that acknowledged it.
    pub gc_end: Option<Ps>,
    pub attempts: u32,
}

struct Burst {
    start: Ps,
    edges: Vec<(Ps, bool)>,
    level: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    FirstCap,
    VbusOn,
    VbusOff,
    VconnOn,
    VconnOff,
    GoodCrc(usize),
    Resp(usize),
    PsRdy,
    HrVbusOff,
    HrRecover,
    PrsOld,
    PrsNew,
    VcsPsRdy,
    VcsOff,
    EprAck(usize),
    EprDone,
    EprCaps,
    Chunk(usize),
    Bist(usize),
    SoftCaps,
    Req(usize),
    PsTrans,
    PrsOffEr,
    PrsOnEr,
    FrsInit,
    FrsVbus,
    Frs5V,
    FrsComplete,
    FrsResp,
    DrOff,
    DrOn,
    DrFail,
    DrFailUfp,
    PpsReq,
    PpsTimeout,
    EprKa,
    EprSrcKa,
}

#[derive(Clone, Debug)]
pub(crate) struct Obl {
    pub key: Key,
    pub due: Ps,
    pub grace: Ps,
    pub rule: Rule,
    pub what: String,
}

pub struct Checker {
    pub viol: Vec<Violation<Rule>>,
    pub cfg: Cfg,
    pub(crate) t: Ps,
    pub(crate) drive: [[PinDrive; 2]; 2],
    vbus_hist: [Vec<(Ps, u32)>; 2],
    vconn_hist: [[Vec<(Ps, bool)>; 2]; 2],
    bursts: [[Option<Burst>; 2]; 2],
    pub frames: Vec<Frame>,
    pub log: Vec<Entry>,
    pub(crate) obl: Vec<Obl>,
    pub(crate) cc: cc::CcSt,
    pub(crate) pe: pe::PeSt,
    pub carriers: Vec<(Side, Ps, Ps)>,
    /// The Rp code each side presented on each pin, with the time.
    pub(crate) rp_hist: [[Vec<(Ps, u8)>; 2]; 2],
    /// The termination each side presented on each pin, with the time (`None`: undefined / conflicting controls).
    /// A strong driver started with CC low and has not raised it yet: possibly the Fast Role Swap signal.
    pub(crate) frs_cand: bool,
    pub(crate) term_hist: [[Vec<(Ps, Option<crate::cc::Term>)>; 2]; 2],
}

impl Checker {
    pub fn new(cfg: Cfg) -> Checker {
        Checker {
            viol: vec![],
            cfg,
            t: 0,
            drive: [[PinDrive::open(); 2]; 2],
            vbus_hist: [vec![(0, 0)], vec![(0, 0)]],
            vconn_hist: Default::default(),
            bursts: Default::default(),
            frames: vec![],
            log: vec![],
            obl: vec![],
            cc: cc::CcSt::default(),
            pe: pe::PeSt::default(),
            carriers: vec![],
            rp_hist: Default::default(),
            term_hist: Default::default(),
            frs_cand: false,
        }
    }

    pub fn rules(&self) -> BTreeSet<Rule> {
        self.viol.iter().map(|v| v.rule).collect()
    }

    pub(crate) fn flag(&mut self, rule: Rule, t: Ps, msg: impl Into<String>) {
        if off(rule.id()) {
            return;
        }
        self.viol.push(Violation { rule, t, msg: msg.into() });
    }

    /// The voltage `side` supplied on VBUS at `t` (mV).
    pub fn vbus_at(&self, side: Side, t: Ps) -> u32 {
        self.vbus_hist[side.idx()].iter().rev().find(|e| e.0 <= t).map_or(0, |e| e.1)
    }

    /// The termination `side` presented on `pin` at `t` (`None`: undefined controls; an untouched pin is Open).
    pub fn term_at(&self, side: Side, pin: usize, t: Ps) -> Option<crate::cc::Term> {
        self.term_hist[side.idx()][pin].iter().rev().find(|e| e.0 <= t).map_or(Some(crate::cc::Term::Open), |e| e.1)
    }

    /// Does `side` supply VCONN on any pin at `t`?
    pub fn vconn_at(&self, side: Side, t: Ps) -> bool {
        (0..2).any(|p| self.vconn_hist[side.idx()][p].iter().rev().find(|e| e.0 <= t).is_some_and(|e| e.1))
    }

    pub fn event(&mut self, e: &Event) {
        let t = e.t();
        self.advance(t);
        self.t = t;
        match *e {
            Event::Pin { t, side, pin, d } => self.on_pin(t, side, pin, d),
            Event::Vbus { t, side, mv } => {
                let prev = self.vbus_at(side, t);
                self.vbus_hist[side.idx()].push((t, mv));
                self.att_vbus(t);
                if side == Side::Dut {
                    self.cc_vbus(t, prev, mv);
                    self.pe_dut_vbus(t, prev, mv);
                } else {
                    self.pe_lp_vbus(t, prev, mv);
                }
            }
            Event::Vconn { t, side, pin, on } => {
                self.vconn_hist[side.idx()][pin].push((t, on));
                if side == Side::Dut {
                    self.cc_vconn(t, pin, on);
                }
                self.pe_vconn(t, side, pin, on);
            }
        }
    }

    /// Feed every event of a run and finish.
    pub fn run(&mut self, events: &[Event], t_end: Ps) {
        for e in events {
            self.event(e);
        }
        self.finish(t_end);
    }

    pub fn finish(&mut self, t_end: Ps) {
        self.advance(t_end);
        self.t = t_end;
        self.cc_finish(t_end);
        self.pe_finish(t_end);
    }

    // ---- obligations ---------------------------------------------------------------------------------------------------------------------

    pub(crate) fn expect(&mut self, key: Key, due: Ps, grace: Ps, rule: Rule, what: impl Into<String>) {
        self.obl.retain(|o| o.key != key);
        self.obl.push(Obl { key, due, grace, rule, what: what.into() });
    }

    /// The obligation is met by something that started at `at`: returns whether it was in time. A missing obligation is "in time".
    pub(crate) fn resolve(&mut self, key: Key) -> Option<Obl> {
        let i = self.obl.iter().position(|o| o.key == key)?;
        Some(self.obl.remove(i))
    }

    pub(crate) fn cancel(&mut self, key: Key) {
        self.obl.retain(|o| o.key != key);
    }

    fn advance(&mut self, t: Ps) {
        let mut i = 0;
        while i < self.obl.len() {
            if t > self.obl[i].due + self.obl[i].grace {
                let o = self.obl.remove(i);
                self.flag(o.rule, o.due, format!("{} (due at {} ps)", o.what, o.due));
            } else {
                i += 1;
            }
        }
    }

    // ---- pins and bursts ------------------------------------------------------------------------------------------------------------------

    fn on_pin(&mut self, t: Ps, side: Side, pin: usize, d: PinDrive) {
        let prev = self.drive[side.idx()][pin];
        self.drive[side.idx()][pin] = d;
        self.att_update(t);
        if self.rp_hist[side.idx()][pin].last().is_none_or(|e| e.1 != d.rp) {
            self.rp_hist[side.idx()][pin].push((t, d.rp));
        }
        if self.term_hist[side.idx()][pin].last().is_none_or(|e| e.1 != d.term()) {
            self.term_hist[side.idx()][pin].push((t, d.term()));
        }
        if side == Side::Dut && prev.term() != d.term() && d.term() == Some(crate::cc::Term::Open) {
            self.pe_dut_open(t, pin);
        }
        // the strong driver: a burst from oe rising to oe falling
        let (s, p) = (side.idx(), pin);
        if d.oe && !prev.oe {
            let mut b = Burst { start: t, edges: vec![], level: false };
            if d.tx {
                b.edges.push((t, true));
                b.level = true;
            } else {
                self.frs_cand = true;
            }
            self.bursts[s][p] = Some(b);
        } else if d.oe && prev.oe {
            if let Some(b) = self.bursts[s][p].as_mut() {
                if d.tx != b.level {
                    b.edges.push((t, d.tx));
                    b.level = d.tx;
                    self.frs_cand = false;
                }
            }
        } else if !d.oe && prev.oe {
            if let Some(b) = self.bursts[s][p].take() {
                self.burst_done(side, b, t);
            }
        }
        if side == Side::Dut {
            self.cc_pin(t, pin, prev, d);
        } else {
            self.cc_lp_pin(t, pin, prev, d);
        }
    }

    fn burst_done(&mut self, side: Side, b: Burst, release: Ps) {
        self.frs_cand = false;
        if b.edges.is_empty() {
            // the strong driver held CC low and never raised it: the Fast Role Swap signal
            let f = Frame { side, start: b.start, end: release, release, sop: None, payload: vec![], defects: vec![], nbits: 0, last_level: false, last_edge: release, carrier: false, frs: true };
            self.push_frame(f);
            return;
        }
        if b.edges.len() < 4 {
            return;
        }
        let rx = bmc::decode(&b.edges, release);
        let carrier = rx.nbits > 400 && rx.defects.contains(&Defect::OrderedSet) && bmc_is_carrier(&b.edges);
        let last_edge = b.edges.last().map_or(release, |e| e.0);
        let f = Frame {
            side,
            start: b.edges[0].0,
            end: rx.end,
            release,
            sop: rx.sop,
            payload: rx.payload.clone(),
            defects: if carrier { vec![] } else { rx.defects.clone() },
            nbits: rx.nbits,
            last_level: rx.last_level,
            last_edge,
            carrier,
            frs: false,
        };
        self.push_frame(f);
    }

    /// A transmission is complete: judge its coding and dispatch it to the protocol / policy layers. Public so that tests can hand in frames with exact times.
    pub fn push_frame(&mut self, f: Frame) {
        let t = f.release;
        if f.frs {
            self.advance(t);
            self.t = self.t.max(t);
            self.frs_signal(f.side, f.start, f.release);
            self.frames.push(f);
            return;
        }
        if f.carrier {
            // a carrier is a long burst: it is judged by the time it started at, before the obligations that fell due while it lasted
            self.carriers.push((f.side, f.start, f.release));
            if f.side == Side::Dut {
                self.pe_carrier(&f);
            }
            self.advance(t);
            self.t = self.t.max(t);
            self.frames.push(f);
            return;
        }
        self.advance(t);
        self.t = self.t.max(t);
        if f.side == Side::Dut {
            self.judge_phy(&f);
        }
        // USB PD is permitted only in Attached.SNK / Attached.SRC (TC Table 4-18): what a port that cannot be attached sends is a violation of the DUT, and what the partner
        // sends then is not a message the DUT can receive (it is not judged by the protocol and policy layers, and no GoodCRC is due)
        if self.cfg.pd && self.dut_unattached(f.start) {
            if f.side == Side::Dut {
                self.flag(Rule::PdUnattached, f.start, format!("a USB PD frame sent while the port cannot be attached (attach bound {:?})", self.dut_attach_from(f.start)));
            }
            self.frames.push(f);
            return;
        }
        let valid = f.defects.is_empty();
        let crc_only = f.defects == [Defect::Crc] && !f.payload.is_empty();
        self.frames.push(f.clone());
        if valid {
            if let Some(sop) = f.sop {
                if sop.is_reset() {
                    self.pe_reset_signal(&f, sop);
                } else if let Some(m) = Msg::parse(sop, &f.payload) {
                    self.on_message(&f, m);
                }
            }
        } else if let (Some(sop), true) = (f.sop, crc_only) {
            // a transmission whose only defect is a bad CRC is an attempt the receiver cannot acknowledge
            if let Some(m) = Msg::parse(sop, &f.payload) {
                self.pe_bad_attempt(&f, &m);
            }
        }
    }

    fn judge_phy(&mut self, f: &Frame) {
        let t = f.start;
        for d in &f.defects {
            let (r, m) = match d {
                Defect::UiRange => (Rule::UiRange, "a unit interval outside 3.03 .. 3.70 us"),
                Defect::BitRate => (Rule::BitRateDrift, "bit rate after the preamble drifts"),
                Defect::Preamble => (Rule::Preamble, "preamble is not 64 alternating bits"),
                Defect::Coding => (Rule::BmcCoding, "a cell without its boundary transition or with a stray transition"),
                Defect::Symbol => (Rule::SymbolCode, "a 5-bit symbol that is not in Table 5.2 / a K-code in the payload"),
                Defect::OrderedSet => (Rule::OrderedSet, "not a valid ordered set"),
                Defect::Crc => (Rule::Crc32, "CRC-32 residual is wrong"),
                Defect::Eop => (Rule::Eop, "no EOP at the end of the message"),
                Defect::ResetPayload => (Rule::ResetSignalling, "reset signalling with a payload"),
            };
            self.flag(r, t, m);
        }
        // releasing the line
        let drive_after = f.release.saturating_sub(f.end);
        if drive_after > limu("tEndDriveBMC_us", 23) * US {
            self.flag(Rule::EndDrive, f.release, format!("line released {} ns after the last bit", drive_after / 1000));
        }
        if !f.last_level {
            let hold = f.release.saturating_sub(f.last_edge);
            if hold < limu("tHoldLowBMC_us", 1) * US {
                self.flag(Rule::HoldLow, f.release, format!("driven low for only {} ns after the last transition", hold / 1000));
            }
        }
        // the bus: against every earlier frame
        let mut worst: Option<(Ps, Side)> = None;
        let mut overlap: Option<Side> = None;
        for g in self.frames.iter().rev().take(8) {
            if g.release > f.start && g.start < f.start && g.side != f.side {
                overlap = Some(g.side);
            }
            if g.side == f.side && g.release > f.start && g.start < f.start {
                overlap = Some(g.side);
            }
            if g.end <= f.start || g.release <= f.start {
                let gap = f.start.saturating_sub(g.end);
                if worst.is_none_or(|w| gap < w.0) && g.release <= f.start {
                    worst = Some((gap, g.side));
                }
            }
        }
        if let Some(o) = overlap {
            self.flag(Rule::Collision, f.start, format!("transmission started while {:?} was still driving", o));
        } else if let Some((gap, s)) = worst {
            if gap < limu("tInterFrameGap_us", 25) * US {
                self.flag(Rule::InterFrameGap, f.start, format!("{} ns after the end of the previous frame ({:?})", gap / 1000, s));
            }
        }
    }

}

/// A burst that is purely alternating 1 / 0 BMC bits: the BIST carrier (intervals UI, UI/2, UI/2, UI, ...).
pub fn bmc_is_carrier(e: &[(Ps, bool)]) -> bool {
    if e.len() < 300 {
        return false;
    }
    let ui = (e[96].0 - e[48].0) / 32;
    if ui == 0 {
        return false;
    }
    for (i, w) in e.windows(2).take(e.len().min(2000) - 1).enumerate() {
        let d = w[1].0 - w[0].0;
        let want = if i % 3 == 0 { ui } else { ui / 2 };
        if d.abs_diff(want) > ui / 8 {
            return false;
        }
    }
    true
}

pub(crate) const _MS: Ps = MS;
pub(crate) const _MT: (u8, u8) = (ctl::GOOD_CRC, dat::SOURCE_CAP);
