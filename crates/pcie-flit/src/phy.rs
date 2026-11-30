// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The binding point to the physical layer. The Gen6 PHY (flit byte layout on the lanes, 6-byte FEC, 8-byte CRC, 1b/1b encoding,
//! precoding, L0p striping) is owned by `crates/pcievhost/src/specphy`; this crate only needs the **242 flit body bytes** (236 TLP
//! bytes + DLP0..5, exactly what the flit CRC covers, 4.2.3.4.3) in each direction and a flag telling whether the receiving PHY
//! accepted the flit (CRC good after FEC correction, no uncorrectable ECC group, p.359 "valid flit").
//!
//! [`FlitPhy`] is that interface. [`identity_pair`] is a minimal identity PHY (no CRC / FEC, optional pipeline latency and a
//! fault-injection hook that can corrupt a flit, which the receiving side then sees as invalid) used by the tests. A binding to
//! `specphy` implements `FlitPhy` by running `send` through its CRC + FEC encoder and `recv` through the FEC decoder + CRC check.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use crate::dlp::FLIT_BODY_BYTES;

/// One flit as seen by the receiver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhyRx {
    /// The 242 body bytes (meaningless when `valid` is false).
    pub body: [u8; FLIT_BODY_BYTES],
    /// CRC good after FEC correction.
    pub valid: bool,
}

/// What the DLL needs from a PHY, one flit per call.
pub trait FlitPhy {
    /// Transmit one flit body.
    fn send(&mut self, body: &[u8; FLIT_BODY_BYTES]);
    /// Receive the next flit, if one has arrived.
    fn recv(&mut self) -> Option<PhyRx>;
}

/// A fault hook: called with the running flit index of one direction and the flit about to be delivered.
pub type FaultFn = Box<dyn FnMut(u64, &mut PhyRx)>;

struct Pipe {
    q: VecDeque<Option<PhyRx>>,
    count: u64,
    fault: Option<FaultFn>,
}

/// One end of the identity PHY.
pub struct PhyEnd {
    tx: Rc<RefCell<Pipe>>,
    rx: Rc<RefCell<Pipe>>,
}

impl PhyEnd {
    /// Install a fault hook on what this end transmits (it corrupts flits on the way to the partner).
    pub fn set_tx_fault(&mut self, f: FaultFn) {
        self.tx.borrow_mut().fault = Some(f);
    }
    /// Remove the transmit fault hook.
    pub fn clear_tx_fault(&mut self) {
        self.tx.borrow_mut().fault = None;
    }
    /// Flits sent so far.
    pub fn sent(&self) -> u64 {
        self.tx.borrow().count
    }
}

impl FlitPhy for PhyEnd {
    fn send(&mut self, body: &[u8; FLIT_BODY_BYTES]) {
        let mut p = self.tx.borrow_mut();
        let mut f = PhyRx { body: *body, valid: true };
        let n = p.count;
        p.count += 1;
        if let Some(fault) = p.fault.as_mut() {
            fault(n, &mut f);
        }
        p.q.push_back(Some(f));
    }
    fn recv(&mut self) -> Option<PhyRx> {
        self.rx.borrow_mut().q.pop_front().flatten()
    }
}

/// A pair of connected identity PHY ends with `latency` flit times of pipeline in each direction.
pub fn identity_pair(latency: usize) -> (PhyEnd, PhyEnd) {
    let mk = || Rc::new(RefCell::new(Pipe { q: std::iter::repeat_n(None, latency).collect(), count: 0, fault: None }));
    let ab = mk();
    let ba = mk();
    (PhyEnd { tx: ab.clone(), rx: ba.clone() }, PhyEnd { tx: ba, rx: ab })
}

/// Fault: corrupt (mark invalid, scramble) the flits whose index is in `idx`.
pub fn corrupt_indices(idx: Vec<u64>) -> FaultFn {
    Box::new(move |n, f| {
        if idx.contains(&n) {
            f.valid = false;
            for (i, b) in f.body.iter_mut().enumerate() {
                *b ^= (i as u8).wrapping_mul(37) ^ 0xa5;
            }
        }
    })
}
