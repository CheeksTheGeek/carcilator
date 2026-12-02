// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RX Compliance rules (README section 15): U4L-K2 (no Training timeout in RX Compliance mode), U4L-K3 (the Completion Data of SET_RX_COMPLIANCE, Table 8-68), U4L-K4 (the
//! Receiver State follows the operations received), U4L-K5 (a Gen 4 Port in RX Compliance mode enables its receivers without the LFPS handshake). The operation itself is a
//! Configuration Layer Port Operation: the test harness tells the checker through the `rxcm_hook_*` interface when the operation arrived at the Port that drives direction `d`
//! and what its Completion carried.

use super::*;

#[derive(Clone, Debug, Default)]
pub(super) struct RxcChk {
    pub on: [bool; 2],
    pub seen: [[bool; 4]; 2],
    pub t_on: [u64; 2],
    /// SBRX of this Port went low at the partner's Disconnect: the mode ends tDisconnectRx later.
    pub off_at: [u64; 2],
}

impl Checker {
    /// The Port that drives direction `d` received SET_RX_COMPLIANCE with Transmitter State `tx_state` at `t`.
    pub fn rxcm_hook_op(&mut self, d: usize, t: u64, tx_state: u8) {
        if !self.ext.rxc.on[d] {
            self.ext.rxc.seen[d] = [false; 4];
            self.ext.rxc.t_on[d] = t;
        }
        self.ext.rxc.on[d] = true;
        self.ext.rxc.off_at[d] = 0;
        self.ext.rxc.seen[d][(tx_state & 3) as usize] = true;
    }

    /// SBRX of the Port that drives direction `d` was low for tDisconnectRx: the mode ends.
    pub fn rxcm_hook_exit(&mut self, d: usize) {
        self.ext.rxc.on[d] = false;
    }

    /// The Completion of a SET_RX_COMPLIANCE operation at the Port that drives direction `d`: `data` is the Completion Data of a Gen 4 Link, `None` when it has none.
    pub fn rxcm_hook_completion(&mut self, d: usize, t: u64, data: Option<u32>) {
        let gen4 = self.gnr[d] == Some(Gen::G4);
        match (gen4, data) {
            (true, Some(v)) => {
                if v >> 4 != 0 || (v & 0xF) > 2 {
                    self.flag(Rule::RxcData, t, format!("dir {d}: Completion Data {v:#x} (Receiver State 000b .. 010b, bits 31:4 reserved)"));
                } else {
                    let s = self.ext.rxc.seen[d];
                    let st = v & 0xF;
                    if (st == 2 && !(s[2] || s[3])) || (st >= 1 && !s.iter().any(|&x| x)) {
                        self.flag(Rule::RxcState, t, format!("dir {d}: Receiver State {st} without the Transmitter State that it follows (seen {s:?})"));
                    }
                }
            }
            (true, None) => self.flag(Rule::RxcData, t, format!("dir {d}: a Gen 4 Link has Completion Data (Table 8-68)")),
            (false, Some(_)) => self.flag(Rule::RxcData, t, format!("dir {d}: a Gen 2 or Gen 3 Link has no Completion Data")),
            (false, None) => {}
        }
    }

    /// SBTX of direction `d` fell for a Disconnect that the Port itself drives.
    pub(super) fn rxc_disconnect(&mut self, d: usize, t: u64) {
        if self.rxc_active(d, t) {
            self.flag(Rule::RxcAbort, t, format!("dir {d}: Disconnect while in RX Compliance mode (the Training timeouts are disabled)"));
        }
        self.ext.rxc.on[d] = false;
        // SBRX of the partner is low now: its RX Compliance mode ends after tDisconnectRx
        self.ext.rxc.off_at[1 - d] = t + T_DISCONNECT_RX_MIN;
    }

    /// The Port that drives direction `d` is in RX Compliance mode at `t`.
    pub(super) fn rxc_active(&self, d: usize, t: u64) -> bool {
        self.ext.rxc.on[d] && !(self.ext.rxc.off_at[d] != 0 && t >= self.ext.rxc.off_at[d])
    }

    /// A Gen 4 LFPS cycle in direction `d` while the Port is in RX Compliance mode.
    pub(super) fn rxc_lfps(&mut self, d: usize, t: u64) {
        if self.rxc_active(d, t) && self.gnr[d] == Some(Gen::G4) && t > self.ext.rxc.t_on[d] {
            self.flag(Rule::RxcLfps, t, format!("dir {d}: LFPS in RX Compliance mode (receivers are enabled without the LFPS handshake)"));
        }
    }
}
