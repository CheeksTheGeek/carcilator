// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! A Flit Mode node ([`PortNode`]) as the Flit Mode Port of a spec-mode training node
//! ([`pcievhost::specphy::trainnode::TrainNode::set_flit_port`]): the node trains the link from Detect (equalization, Recovery.Idle,
//! the IDLE flits) and its L0 data stream then carries the Data Link / Transaction Layer flits of the port, at 64.0 GT/s in 1b/1b and
//! at 8.0 / 16.0 / 32.0 GT/s as Flit Mode over 128b/130b Data Blocks.

use std::cell::RefCell;
use std::rc::Rc;

use pcievhost::specphy::trainnode::FlitPort;

use crate::node::PortNode;

/// Shared handle: the test (or the model) keeps the other `Rc` to submit TLPs and read what arrived.
pub struct NodePort<N: PortNode>(pub Rc<RefCell<N>>, usize);

impl<N: PortNode> NodePort<N> {
    pub fn new(n: N) -> (NodePort<N>, Rc<RefCell<N>>) {
        let rc = Rc::new(RefCell::new(n));
        rc.borrow_mut().start();
        (NodePort(rc.clone(), 0), rc)
    }
}

impl<N: PortNode> FlitPort for NodePort<N> {
    fn tx(&mut self) -> [u8; 242] {
        self.0.borrow_mut().tx_flit()
    }

    fn rx(&mut self, body: &[u8; 242], valid: bool) {
        self.0.borrow_mut().rx_flit(body, valid);
    }

    fn l0(&mut self) {
        self.0.borrow_mut().ltssm_l0();
    }

    /// The L0p engine of the Data Link Layer agreed a width: hand it to the PHY, which turns the lanes off / on at the next SKP Ordered Set (4.2.6.7).
    fn l0p_width(&mut self) -> Option<(u8, bool)> {
        let (seen, found) = self.0.borrow().l0p_width_since(self.1);
        self.1 = seen;
        found
    }

    /// An entry to Recovery brings the Link back to its configured width: the engine forgets what it negotiated.
    fn recovery(&mut self) {
        self.0.borrow_mut().recovery();
    }
}
