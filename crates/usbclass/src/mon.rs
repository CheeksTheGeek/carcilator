// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The class checker: it consumes the transfers a host driver performed ([`Ev`]) and judges them against the rules of the classes the
//! configuration descriptor announces. [`Checked`] wraps any [`Pipe`] and feeds the checker with what actually happened on it, so the
//! same checker runs on the in-memory pipe, on the USB 2.0 host model and on the UTMI PHY of the Carcilator foreign module.

use crate::Ps;
use crate::rules::{Rule, Vs};
use crate::walk::Cfg;
use crate::xfer::{Ev, Pipe, R, Rate};
use periph::Violation;
use usb::desc::Setup;

/// A per-class checker.
pub trait ClassCheck: Send {
    fn ev(&mut self, t: Ps, e: &Ev);
    fn finish(&mut self, t: Ps);
    fn violations(&self) -> &[Violation<Rule>];
}

/// The class checker of one device.
#[derive(Default)]
pub struct Checker {
    pub vs: Vs,
    pub cfg: Option<Cfg>,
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

    pub fn ev(&mut self, t: Ps, e: &Ev) {
        self.events += 1;
        self.vs.t = t;
        if let Ev::Device(d) = e {
            crate::validate_device(d, &mut self.vs);
        }
        if let Ev::Config(raw) = e {
            let cfg = Cfg::parse(raw);
            crate::validate(&cfg, &mut self.vs);
            self.subs = crate::checkers_for(&cfg);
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
        let mut ck = Checker::new();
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
}
