// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Binds `pcie-flit` to the spec-correct Gen6 PHY of `pcie-flit-phy` (GPL-3.0-or-later; `pcievhost::specphy`): [`SpecPhy`] is a
//! [`pcie_flit::phy::FlitPhy`] over one end of a `pcie-flit-phy` link ([`spec_pair`]); [`NodePort`] is a `pcie_flit::node::FlitNode` as the Flit Mode Port of a
//! spec-mode training node and `pcie_flit_phy::retimer` is the Retimer's flit data path. The GPL crates never depend on this one.
//!
//! The flit port, the Retimer data path and the integration scenarios are GPL code in `pcie-flit-phy`, generic over its `node` traits; [`node::Node`] implements them for `pcie-flit`'s
//! `FlitNode`, and `tests/suite_with_pcie_flit.rs` runs every scenario of `pcie_flit_phy::suite` with it.

pub mod node;

/// A `pcie-flit` node as the flit port of a spec-mode training node.
pub type NodePort = pcie_flit_phy::port::NodePort<node::Node>;

use std::ops::{Deref, DerefMut};

use pcie_flit::phy::{FlitPhy, PhyRx};
pub use pcie_flit_phy::LaneFault;
use pcie_flit_phy::SpecPhyEnd;

/// One end of the spec PHY link as a `FlitPhy` (the counters and fault hooks of [`SpecPhyEnd`] through `Deref`).
pub struct SpecPhy(pub SpecPhyEnd);

impl Deref for SpecPhy {
    type Target = SpecPhyEnd;
    fn deref(&self) -> &SpecPhyEnd {
        &self.0
    }
}

impl DerefMut for SpecPhy {
    fn deref_mut(&mut self) -> &mut SpecPhyEnd {
        &mut self.0
    }
}

impl FlitPhy for SpecPhy {
    fn send(&mut self, body: &[u8; 242]) {
        self.0.send_body(body);
    }

    fn recv(&mut self) -> Option<PhyRx> {
        self.0.recv_body().map(|(body, valid)| PhyRx { body, valid })
    }
}

/// A pair of connected ends over `width` lanes with `latency` flit times of pipeline; `precode` enables 64 GT/s precoding.
pub fn spec_pair(width: usize, precode: bool, latency: usize) -> (SpecPhy, SpecPhy) {
    let (a, b) = pcie_flit_phy::spec_pair(width, precode, latency);
    (SpecPhy(a), SpecPhy(b))
}
