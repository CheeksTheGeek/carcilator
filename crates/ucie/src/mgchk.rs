// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Management Transport rules of the checker (UCIe 4.0 8.2.3, 8.2.4.1): initialization order, credits, VCs and RxQ-IDs, for one path (sideband or mainband), judged from the
//! Management Port Messages the two modules transmit.

use crate::mpg::{CREDIT_INFINITE, Mpm, Ret};
use crate::rules::Rule;

/// What a rule violation of the path looks like: the rule and a message.
pub type Finding = (Rule, String);

/// Observed state of one management path (two modules).
#[derive(Debug, Default)]
pub struct MgPath {
    /// A Management Port Message of module `i` was seen.
    sent_any: [bool; 2],
    cap: [Option<(u8, u16)>; 2],
    init_done: [bool; 2],
    /// Initial credit returns module `i` made for its RxQ, per VC and response type.
    cred_init: [[[bool; 2]; 8]; 2],
    /// Credits module `i` may use for MTPs towards its partner (the partner's credit returns), and the maximum the partner advertised.
    avail: [[[i64; 2]; 8]; 2],
    maxc: [[[i64; 2]; 8]; 2],
    /// Encapsulated MTPs seen.
    pub mtps: [u64; 2],
}

impl MgPath {
    /// The initialization phase of module `i` is complete (it sent Init Done).
    pub fn init_done(&self, i: usize) -> bool {
        self.init_done[i]
    }

    /// Both Capabilities messages are through: the number of VCs enabled, MIN{NumVC} + 1.
    pub fn enabled(&self) -> Option<u8> {
        Some(self.cap[0]?.0.min(self.cap[1]?.0) + 1)
    }

    /// Restart (the path went down and up).
    pub fn reset(&mut self) {
        *self = MgPath::default();
    }

    /// The credit return of a Management flit's CRD or of a Credit message, sent by module `i` for its own RxQ.
    pub fn credit(&mut self, i: usize, rxq: u8, a: Option<Ret>, b: Option<Ret>) -> Vec<Finding> {
        let j = 1 - i;
        let mut out = Vec::new();
        self.sent_any[i] = true;
        if self.cap[i].is_none() {
            out.push((Rule::MpgInit, format!("module {i}: credit return before the Capabilities message")));
        }
        if rxq != 0 {
            out.push((Rule::MpgVc, format!("module {i}: credit return for RxQ-ID {rxq}, only RxQ-ID 0 was negotiated")));
        }
        for r in [a, b].into_iter().flatten() {
            if let Some(n) = self.enabled()
                && r.vc >= n
            {
                out.push((Rule::MpgVc, format!("module {i}: credit return for VC {} of {n} enabled", r.vc)));
                continue;
            }
            let (v, rs) = (usize::from(r.vc), usize::from(r.resp));
            if r.cr == CREDIT_INFINITE && self.init_done[i] {
                out.push((Rule::MpgCredit, format!("module {i}: infinite credits (3FFh) returned after Init Done")));
                continue;
            }
            if !self.init_done[i] {
                // initialization: the latest credit return overwrites (8.2.4.1)
                self.cred_init[i][v][rs] = true;
                self.maxc[j][v][rs] = i64::from(r.cr);
                self.avail[j][v][rs] = i64::from(r.cr);
            } else if self.maxc[j][v][rs] != i64::from(CREDIT_INFINITE) {
                self.avail[j][v][rs] = (self.avail[j][v][rs] + i64::from(r.cr)).min(self.maxc[j][v][rs]);
            }
        }
        out
    }

    /// A message of module `i` other than a credit return.
    pub fn mpm(&mut self, i: usize, m: &Mpm) -> Vec<Finding> {
        let j = 1 - i;
        let mut out = Vec::new();
        let first = !self.sent_any[i];
        self.sent_any[i] = true;
        match m {
            Mpm::Cap { num_vc, .. } => {
                if !first {
                    out.push((Rule::MpgInit, format!("module {i}: the Capabilities message is not the first message")));
                }
                if self.cap[i].is_some() {
                    out.push((Rule::MpgInit, format!("module {i}: second Capabilities message")));
                }
                self.cap[i] = Some((*num_vc, 0));
            }
            Mpm::Credit { rxq, a, b } => {
                self.sent_any[i] = !first;
                out.extend(self.credit(i, *rxq, *a, *b));
            }
            Mpm::InitDone { rxq } => {
                if self.cap[i].is_none() || self.cap[j].is_none() {
                    out.push((Rule::MpgInit, format!("module {i}: Init Done before the Capabilities messages of both modules")));
                }
                if let Some(n) = self.enabled() {
                    let missing = (0..n).flat_map(|v| [(v, false), (v, true)]).filter(|&(v, r)| !self.cred_init[i][usize::from(v)][usize::from(r)]).count();
                    if missing > 0 {
                        out.push((Rule::MpgInit, format!("module {i}: Init Done with {missing} credit types not initialized")));
                    }
                }
                if *rxq != 0 {
                    out.push((Rule::MpgVc, format!("module {i}: Init Done for RxQ-ID {rxq}")));
                }
                self.init_done[i] = true;
            }
            Mpm::Mtp { rxq, vc, resp, payload } => {
                self.mtps[i] += 1;
                if !self.init_done[j] {
                    out.push((Rule::MpgInit, format!("module {i}: Encapsulated MTP before the partner's Init Done")));
                }
                if *rxq != 0 {
                    out.push((Rule::MpgVc, format!("module {i}: Encapsulated MTP for RxQ-ID {rxq}")));
                }
                if let Some(n) = self.enabled()
                    && *vc >= n
                {
                    out.push((Rule::MpgVc, format!("module {i}: Encapsulated MTP on VC {vc} of {n} enabled")));
                    return out;
                }
                let (v, rs) = (usize::from(*vc), usize::from(*resp));
                if self.maxc[i][v][rs] != i64::from(CREDIT_INFINITE) {
                    let need = payload.len() as i64;
                    if self.avail[i][v][rs] < need {
                        out.push((Rule::MpgCredit, format!("module {i}: Encapsulated MTP of {need} QWORDs with {} credits (VC {vc}, resp {})", self.avail[i][v][rs], u8::from(*resp))));
                    }
                    // a violation does not carry on into the next messages: the count stops at zero
                    self.avail[i][v][rs] = (self.avail[i][v][rs] - need).max(0);
                }
            }
        }
        out
    }
}
