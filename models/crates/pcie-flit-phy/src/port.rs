// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! A [`pcie_flit::node::FlitNode`] as the Flit Mode Port of a spec-mode training node
//! ([`pcievhost::specphy::trainnode::TrainNode::set_flit_port`]): the node trains the link from Detect (equalization, Recovery.Idle,
//! the IDLE flits) and its L0 data stream then carries the Data Link / Transaction Layer flits of the port, at 64.0 GT/s in 1b/1b and
//! at 8.0 / 16.0 / 32.0 GT/s as Flit Mode over 128b/130b Data Blocks.

use std::cell::RefCell;
use std::rc::Rc;

use pcie_flit::l0p::L0pEvent;
use pcie_flit::node::{FlitNode, NodeEvent};
use pcie_flit::phy::PhyRx;
use pcievhost::specphy::trainnode::FlitPort;

/// Shared handle: the test (or the model) keeps the other `Rc` to submit TLPs and read what arrived.
pub struct NodePort(pub Rc<RefCell<FlitNode>>, usize);

impl NodePort {
    pub fn new(n: FlitNode) -> (NodePort, Rc<RefCell<FlitNode>>) {
        let rc = Rc::new(RefCell::new(n));
        rc.borrow_mut().dll.enter_idle_handshake();
        (NodePort(rc.clone(), 0), rc)
    }
}

impl FlitPort for NodePort {
    fn tx(&mut self) -> [u8; 242] {
        self.0.borrow_mut().tx_flit()
    }

    fn rx(&mut self, body: &[u8; 242], valid: bool) {
        self.0.borrow_mut().rx_flit(&PhyRx { body: *body, valid });
    }

    fn l0(&mut self) {
        self.0.borrow_mut().ltssm_l0();
    }

    /// The L0p engine of the Data Link Layer agreed a width (`L0pEvent::WidthChange`): hand it to the PHY, which turns the lanes off / on at the next
    /// SKP Ordered Set (4.2.6.7).
    fn l0p_width(&mut self) -> Option<(u8, bool)> {
        let n = self.0.borrow();
        let mut found = None;
        for e in n.events.iter().skip(self.1) {
            if let NodeEvent::L0p(L0pEvent::WidthChange { to, .. }) = e {
                found = Some((*to, !n.l0p.last_resize_by_remote()));
            }
        }
        self.1 = n.events.len();
        found
    }

    /// An entry to Recovery brings the Link back to its configured width: the engine forgets what it negotiated (`L0pEngine::recovery`).
    fn recovery(&mut self) {
        self.0.borrow_mut().l0p.recovery();
    }
}
