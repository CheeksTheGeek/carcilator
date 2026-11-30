// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Two [`FlitNode`]s connected back to back through an identity PHY, one flit per node per tick (lock-step flit times).

use crate::check::{Checker, CheckerConfig};
use crate::dlp::Flit;
use crate::node::{FlitNode, NodeConfig};
use crate::phy::{FlitPhy, PhyEnd, identity_pair};

/// Two Flit Mode Ports and the PHY between them.
pub struct Link {
    /// Port A (the Downstream Port in L0p arbitration).
    pub a: FlitNode,
    /// Port B.
    pub b: FlitNode,
    /// A's PHY end (its transmit fault hook corrupts flits A -> B).
    pub pa: PhyEnd,
    /// B's PHY end.
    pub pb: PhyEnd,
    /// Flit times elapsed.
    pub time: u64,
    /// The rule checker watching both directions (see [`Link::attach_checker`]).
    pub checker: Option<Checker>,
}

impl Link {
    /// New link with the given pipeline latency in flit times.
    pub fn new(cfg_a: NodeConfig, cfg_b: NodeConfig, latency: usize) -> Link {
        let (pa, pb) = identity_pair(latency);
        let mut a = FlitNode::new("A", cfg_a);
        a.l0p.downstream = true;
        let b = FlitNode::new("B", cfg_b);
        Link { a, b, pa, pb, time: 0, checker: None }
    }

    /// One flit time: both ports transmit, then both receive what arrived.
    pub fn tick(&mut self) {
        let fa = self.a.tx_flit();
        let fb = self.b.tx_flit();
        if let Some(c) = self.checker.as_mut() {
            let ns = self.time * self.a.cfg.flit_ns;
            c.flit(0, ns, &Flit::from_body(&fa));
            c.flit(1, ns, &Flit::from_body(&fb));
        }
        self.pa.send(&fa);
        self.pb.send(&fb);
        if let Some(r) = self.pa.recv() {
            self.a.rx_flit(&r);
        }
        if let Some(r) = self.pb.recv() {
            self.b.rx_flit(&r);
        }
        self.time += 1;
    }

    /// Attach a rule checker; every flit either port transmits is fed to it from now on.
    pub fn attach_checker(&mut self, cfg: CheckerConfig) {
        self.checker = Some(Checker::new(cfg));
    }

    /// Run `n` ticks.
    pub fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.tick();
        }
    }

    /// Run until `pred` holds or `max` ticks passed; returns whether it held.
    pub fn run_until(&mut self, max: usize, mut pred: impl FnMut(&Link) -> bool) -> bool {
        for _ in 0..max {
            if pred(self) {
                return true;
            }
            self.tick();
        }
        pred(self)
    }

    /// LTSSM bring-up: `idle_flits` IDLE flit times (IDLE Flit Handshake Phase), then both ports enter L0 and the Sequence Number
    /// Handshake, Data Link Feature exchange and Flow Control initialisation run until both are DL_Active. Returns the number of
    /// ticks taken, or `None` on timeout.
    pub fn bring_up(&mut self, idle_flits: usize) -> Option<usize> {
        self.a.dll.enter_idle_handshake();
        self.b.dll.enter_idle_handshake();
        self.run(idle_flits);
        self.a.ltssm_l0();
        self.b.ltssm_l0();
        let start = self.time;
        if self.run_until(5000, |l| l.a.active() && l.b.active()) { Some((self.time - start) as usize) } else { None }
    }
}
