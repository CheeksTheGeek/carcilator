// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! Binds `pcie-flit` to the spec-correct Gen6 PHY of `pcievhost::specphy` (owned by the PHY lane, not edited here): a
//! [`pcie_flit::phy::FlitPhy`] whose `send` assembles the 256-byte flit (8-byte CRC, 6-byte FEC) with `flitio::build_flit`, optionally
//! pushes it through the 64 GT/s lane encoder (byte striping, scrambler, Gray, precoding, PAM4 levels), and whose `recv` decodes the
//! lanes, runs the FEC correction and the CRC check with `flitio::parse_flit` and reports an uncorrectable flit as invalid.

pub mod port;
pub mod retimer;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use pcie_flit::phy::{FlitPhy, PhyRx};
use pcievhost::specphy::flitio::{Dlp as PhyDlp, LaneDecoder, LaneEncoder, build_flit, parse_flit};

/// Mutates the lane symbols of flit number `n` of one direction (fault injection).
pub type LaneFault = Box<dyn FnMut(u64, &mut Vec<Vec<u8>>)>;

struct Pipe {
    q: VecDeque<Option<Vec<Vec<u8>>>>,
    count: u64,
    fault: Option<LaneFault>,
    /// flits the receiver's FEC corrected (valid after correction)
    corrected: u64,
    invalid: u64,
}

/// One end of the spec PHY link.
pub struct SpecPhyEnd {
    tx: Rc<RefCell<Pipe>>,
    rx: Rc<RefCell<Pipe>>,
    enc: LaneEncoder,
    dec: LaneDecoder,
}

impl SpecPhyEnd {
    /// Install a fault on what this end transmits.
    pub fn set_tx_fault(&mut self, f: LaneFault) {
        self.tx.borrow_mut().fault = Some(f);
    }
    /// Remove it.
    pub fn clear_tx_fault(&mut self) {
        self.tx.borrow_mut().fault = None;
    }
    /// Flits sent.
    pub fn sent(&self) -> u64 {
        self.tx.borrow().count
    }
    /// Flits received whose errors the FEC corrected.
    pub fn corrected(&self) -> u64 {
        self.rx.borrow().corrected
    }
    /// Flits received that failed FEC / CRC.
    pub fn invalid(&self) -> u64 {
        self.rx.borrow().invalid
    }
}

impl FlitPhy for SpecPhyEnd {
    fn send(&mut self, body: &[u8; 242]) {
        let mut d = [0u8; 6];
        d.copy_from_slice(&body[236..]);
        let wire = build_flit(&body[..236], &PhyDlp::from_bytes(&d));
        let mut lanes = self.enc.flit(&wire);
        let mut p = self.tx.borrow_mut();
        let n = p.count;
        p.count += 1;
        if let Some(f) = p.fault.as_mut() {
            f(n, &mut lanes);
        }
        p.q.push_back(Some(lanes));
    }

    fn recv(&mut self) -> Option<PhyRx> {
        let lanes = self.rx.borrow_mut().q.pop_front().flatten()?;
        let wire = self.dec.flit(&lanes);
        let mut rx = self.rx.borrow_mut();
        match parse_flit(&wire) {
            Ok(p) => {
                if p.corrected > 0 {
                    rx.corrected += 1;
                }
                let mut body = [0u8; 242];
                body[..236].copy_from_slice(&p.tl);
                body[236..].copy_from_slice(&p.dlp.to_bytes());
                Some(PhyRx { body, valid: true })
            }
            Err(_) => {
                rx.invalid += 1;
                Some(PhyRx { body: [0; 242], valid: false })
            }
        }
    }
}

/// A pair of connected ends over `width` lanes with `latency` flit times of pipeline; `precode` enables 64 GT/s precoding.
pub fn spec_pair(width: usize, precode: bool, latency: usize) -> (SpecPhyEnd, SpecPhyEnd) {
    let mk = || Rc::new(RefCell::new(Pipe { q: std::iter::repeat_n(None, latency).collect(), count: 0, fault: None, corrected: 0, invalid: 0 }));
    let (ab, ba) = (mk(), mk());
    (
        SpecPhyEnd { tx: ab.clone(), rx: ba.clone(), enc: LaneEncoder::new(width, precode), dec: LaneDecoder::new(width, precode) },
        SpecPhyEnd { tx: ba, rx: ab, enc: LaneEncoder::new(width, precode), dec: LaneDecoder::new(width, precode) },
    )
}
