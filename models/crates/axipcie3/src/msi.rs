// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The legacy / MSI / MSI-X interrupt handshakes of the Gen3 core (PG194 v3.0 "Endpoint / Interrupts", Tables 7, 8, 57): the bridge side
//! ([`IntxMsi`], the grant generator) as a clocked state machine. The user-side obligations are checked by `chk::Monitor`.

use crate::fault::{self, Fault};

/// `msi_vector_width[2:0]` for the number of MSI vectors the host enabled (Table 57).
pub fn vector_width(vectors: u32) -> u8 {
    let w = vectors.max(1).trailing_zeros().min(5) as u8;
    if fault::current() == Fault::MsiWidthWrong { w.saturating_add(1).min(5) } else { w }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Legacy,
    Msi,
}

/// What the core does with `intx_msi_request` each `axi_aclk`: a send on the link takes `link_cycles` before the grant.
#[derive(Clone, Debug)]
pub struct IntxMsi {
    link_cycles: u32,
    prev_req: bool,
    /// MSI: cycles until the grant of the accepted request.
    msi_wait: Option<u32>,
    /// Legacy: asserted message sent, deassert message pending.
    legacy_asserted: bool,
    legacy_wait: Option<(u32, bool)>,
    pub grant: bool,
    /// Sent MSI vectors (vector number of every accepted request).
    pub sent: Vec<u8>,
    /// Legacy messages sent: `true` = Assert_INTx, `false` = Deassert_INTx.
    pub legacy_sent: Vec<bool>,
}

impl IntxMsi {
    pub fn new(link_cycles: u32) -> IntxMsi {
        IntxMsi { link_cycles, prev_req: false, msi_wait: None, legacy_asserted: false, legacy_wait: None, grant: false, sent: Vec::new(), legacy_sent: Vec::new() }
    }

    /// One edge: `req` / `vector` are the pins as sampled, `mode` what the host enabled (MSI wins when both are, "the core uses the MSI interrupt over Legacy").
    /// Returns `intx_msi_grant` to drive after this edge.
    pub fn tick(&mut self, req: bool, vector: u8, mode: Mode) -> bool {
        let f = fault::current();
        self.grant = false;
        match mode {
            Mode::Msi => {
                // the request is positive-edge detected (A3-MSI-1)
                let edge = req && !self.prev_req;
                if edge && self.msi_wait.is_none() {
                    self.sent.push(vector);
                    self.msi_wait = Some(self.link_cycles);
                }
                if let Some(w) = self.msi_wait {
                    if w == 0 {
                        self.grant = true;
                        self.msi_wait = None;
                        if f == Fault::MsiDoubleGrant {
                            self.msi_wait = Some(1);
                            self.sent.pop();
                        }
                    } else {
                        self.msi_wait = Some(w - 1);
                    }
                }
            }
            Mode::Legacy => {
                // Assert_INTx on the request, the first grant when it is sent; Deassert_INTx when the request falls, the second grant when that is sent
                if req && !self.legacy_asserted && self.legacy_wait.is_none() {
                    self.legacy_wait = Some((self.link_cycles, true));
                } else if !req && self.prev_req && self.legacy_asserted && self.legacy_wait.is_none() {
                    self.legacy_wait = Some((self.link_cycles, false));
                }
                if let Some((w, assert)) = self.legacy_wait {
                    if w == 0 {
                        self.legacy_sent.push(assert);
                        self.legacy_asserted = assert;
                        self.grant = true;
                        self.legacy_wait = None;
                    } else {
                        self.legacy_wait = Some((w - 1, assert));
                    }
                }
            }
        }
        self.prev_req = req;
        self.grant
    }
}
