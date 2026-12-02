// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The class checker: it consumes the transfers a host driver performed ([`Ev`]) and judges them against the rules of the classes the
//! configuration descriptor announces. [`Checked`] wraps any [`Pipe`] and feeds the checker with what actually happened on it, so the
//! same checker runs on the in-memory pipe, on the USB 2.0 host model and on the UTMI PHY of the Carcilator foreign module.

use crate::Ps;
use crate::rules::{Rule, Vs};
use crate::walk::Cfg;
use crate::xfer::{Ev, Pipe, PktRec, R, Rate};
use periph::Violation;
use usb::desc::Setup;

/// A per-class checker.
pub trait ClassCheck: Send {
    fn ev(&mut self, t: Ps, e: &Ev);
    fn finish(&mut self, t: Ps);
    fn violations(&self) -> &[Violation<Rule>];
}

/// Whose behaviour is judged: a stimulus run that sends host defects on purpose, to see how a device reacts, leaves the host rules out
/// ([`crate::rules::HOST_RULES`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Both,
    DeviceOnly,
    HostOnly,
}

/// The class checker of one device.
#[derive(Default)]
pub struct Checker {
    pub vs: Vs,
    pub cfg: Option<Cfg>,
    pub cx: crate::msc::Ctx,
    pub side: Side,
    /// Keep every event (the sweeps replay them).
    pub record: bool,
    pub log: Vec<Ev>,
    subs: Vec<Box<dyn ClassCheck>>,
    pub events: u64,
}

impl Checker {
    pub fn new() -> Checker {
        Checker::default()
    }

    /// A checker for a known configuration (descriptor rules run at once).
    pub fn for_config(raw: &[u8]) -> Checker {
        let mut c = Checker::new();
        c.ev(0, &Ev::Config(raw.to_vec()));
        c
    }

    /// A checker for a known configuration on a bus of speed `rate`.
    pub fn for_config_at(raw: &[u8], rate: crate::xfer::Rate) -> Checker {
        let mut c = Checker::new();
        c.ev(0, &Ev::Rate(rate));
        c.ev(0, &Ev::Config(raw.to_vec()));
        c
    }

    pub fn ev(&mut self, t: Ps, e: &Ev) {
        self.events += 1;
        self.vs.t = t;
        if self.record {
            self.log.push(e.clone());
        }
        if let Ev::Rate(r) = e {
            self.cx.rate = Some(*r);
        }
        if let Ev::Device(d) = e {
            self.cx.serial = Some(crate::bytes::B(d).u8(16));
            self.cx.mps0 = crate::bytes::B(d).u8(7);
            crate::validate_device(d, &mut self.vs);
        }
        if let Ev::Config(raw) = e {
            let cfg = Cfg::parse(raw);
            crate::validate(&cfg, &self.cx, &mut self.vs);
            self.subs = crate::checkers_for(&cfg, &self.cx);
            self.cfg = Some(cfg);
        }
        for s in &mut self.subs {
            s.ev(t, e);
        }
    }

    pub fn finish(&mut self, t: Ps) {
        for s in &mut self.subs {
            s.finish(t);
        }
    }

    /// Every violation so far, in time order.
    pub fn violations(&self) -> Vec<Violation<Rule>> {
        let mut v: Vec<Violation<Rule>> = self.vs.list.clone();
        for s in &self.subs {
            v.extend_from_slice(s.violations());
        }
        v.retain(|x| match self.side {
            Side::Both => true,
            Side::DeviceOnly => !crate::rules::HOST_RULES.contains(&x.rule),
            Side::HostOnly => crate::rules::HOST_RULES.contains(&x.rule),
        });
        v.sort_by_key(|x| x.t);
        v
    }

    /// The sorted set of rule IDs violated.
    pub fn rules(&self) -> Vec<Rule> {
        let mut r: Vec<Rule> = self.violations().iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.rules().iter().map(|r| r.id()).collect()
    }
}

/// A [`Pipe`] with the checker attached.
pub struct Checked<P: Pipe> {
    pub p: P,
    pub ck: Checker,
}

impl<P: Pipe> Checked<P> {
    pub fn new(p: P) -> Checked<P> {
        let mut p = p;
        // the packets of the enumeration before the checker existed are not part of any transfer it judges
        let _ = p.take_pkts();
        let mut ck = Checker::new();
        ck.ev(p.now(), &Ev::Rate(p.rate()));
        ck.ev(p.now(), &Ev::Device(p.device()));
        ck.ev(p.now(), &Ev::Config(p.config()));
        Checked { p, ck }
    }

    /// Re-announce the configuration descriptor (after the host read it again, or a fault changed it).
    pub fn announce(&mut self, raw: Vec<u8>) {
        let t = self.p.now();
        self.ck.ev(t, &Ev::Config(raw));
    }

    fn rec(&mut self, e: Ev) {
        let t = self.p.now();
        self.ck.ev(t, &e);
        let pk = self.p.take_pkts();
        if !pk.is_empty() {
            self.ck.ev(t, &Ev::Pkts(pk));
        }
    }
}

impl<P: Pipe> Pipe for Checked<P> {
    fn now(&self) -> Ps {
        self.p.now()
    }
    fn rate(&self) -> Rate {
        self.p.rate()
    }
    fn config(&self) -> Vec<u8> {
        self.p.config()
    }
    fn device(&self) -> Vec<u8> {
        self.p.device()
    }
    async fn control(&mut self, s: Setup, out: &[u8]) -> R<Vec<u8>> {
        let res = self.p.control(s, out).await;
        self.rec(Ev::Ctl { s, out: out.to_vec(), res: res.clone() });
        res
    }
    async fn bulk_out(&mut self, ep: u8, sid: u16, data: &[u8], zlp: bool) -> R<()> {
        let res = self.p.bulk_out(ep, sid, data, zlp).await;
        self.rec(Ev::BulkOut { ep, sid, data: data.to_vec(), zlp, res: res.clone() });
        res
    }
    async fn bulk_in(&mut self, ep: u8, sid: u16, max: usize) -> R<Vec<u8>> {
        let res = self.p.bulk_in(ep, sid, max).await;
        self.rec(Ev::BulkIn { ep, sid, max, res: res.clone() });
        res
    }
    async fn int_in(&mut self, ep: u8) -> R<Vec<u8>> {
        let res = self.p.int_in(ep).await;
        self.rec(Ev::IntIn { ep, res: res.clone() });
        res
    }
    async fn iso_out(&mut self, ep: u8, data: &[u8]) -> R<()> {
        let res = self.p.iso_out(ep, data).await;
        self.rec(Ev::IsoOut { ep, data: data.to_vec() });
        res
    }
    async fn iso_in(&mut self, ep: u8) -> R<Option<Vec<u8>>> {
        let res = self.p.iso_in(ep).await;
        if let Ok(r) = &res {
            self.rec(Ev::IsoIn { ep, res: r.clone() });
        }
        res
    }
    async fn set_interface(&mut self, iface: u8, alt: u8) -> R<()> {
        let res = self.p.set_interface(iface, alt).await;
        self.rec(Ev::SetIf { iface, alt, res: res.clone() });
        res
    }
    async fn clear_halt(&mut self, ep: u8) -> R<()> {
        let res = self.p.clear_halt(ep).await;
        self.rec(Ev::ClearHalt { ep, res: res.clone() });
        res
    }
    async fn wait(&mut self, ps: Ps) {
        self.p.wait(ps).await;
        self.rec(Ev::Wait { ps });
    }
    fn take_pkts(&mut self) -> Vec<PktRec> {
        self.p.take_pkts()
    }
}
