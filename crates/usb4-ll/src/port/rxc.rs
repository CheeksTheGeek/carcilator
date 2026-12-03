// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SET_RX_COMPLIANCE Port Operation (USB4 8.3.1.x "SET_RX_COMPLIANCE", Tables 8-67 and 8-68, 4.2.1.3.2.2 Table 4-34; ECN "SET_RX_COMPLIANCE Operation Data for Re-timer"):
//! the Port is in RX Compliance mode after the operation, the transition from Training to CLd on the timeouts of 4.2.1.3.3 is disabled until SBRX has been low for
//! tDisconnectRx, a Gen 4 Port enables its receivers without the LFPS handshake, and the Completion of a Gen 4 Link carries the Receiver State.

use super::*;

/// Fields of the Operation Metadata (Table 8-67).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RxcMeta {
    /// Bits 5:0, Port.
    pub port: u8,
    /// Bits 8:6, Adapter: 0 RX0, 1 RX1, 2 RX2.
    pub adapter: u8,
    /// Bits 11:9, Transmitter State: 0 PAM2 without SSC, 1 PAM2 with SSC (Gen 2 / 3), 2 PAM3 without SSC, 3 PAM3 with SSC and Pre-Coding.
    pub tx_state: u8,
    /// Bit 12, Clock Switch (Re-timer only).
    pub clock_switch: bool,
}

impl RxcMeta {
    pub fn from_dw(dw: u32) -> RxcMeta {
        RxcMeta { port: (dw & 0x3F) as u8, adapter: ((dw >> 6) & 7) as u8, tx_state: ((dw >> 9) & 7) as u8, clock_switch: dw >> 12 & 1 != 0 }
    }

    pub fn to_dw(self) -> u32 {
        self.port as u32 | (self.adapter as u32) << 6 | (self.tx_state as u32) << 9 | (self.clock_switch as u32) << 12
    }
}

impl Port {
    /// A SET_RX_COMPLIANCE Port Operation arrived. `None`: a reserved value in the Metadata (Adapter above 010b, Transmitter State above 011b, Transmitter State 001b on a Gen 4
    /// Link, an Adapter that the Port does not have); the Operation is not performed. `Some(c)`: the Completion Data on a Gen 4 Link (Table 8-68; bits 3:0 Receiver State), 0 on a
    /// Gen 2 / Gen 3 Link, which has no Completion Data.
    pub fn set_rx_compliance(&mut self, meta: u32) -> Option<u32> {
        let m = RxcMeta::from_dw(meta);
        let rx_lanes = if self.cfg.asym3rx { 3 } else { 2 };
        // before the Link speed is known (Lane Initialization has not started) only the field ranges can be checked
        let known = self.phase == Phase::Lanes;
        if m.adapter as usize >= rx_lanes || m.tx_state > 3 || (known && self.gn == Gen::G4 && m.tx_state == 1) || (known && self.gn != Gen::G4 && m.tx_state > 1) {
            return None;
        }
        self.rx_comp = true;
        self.rx_comp_tx = m.tx_state;
        self.rx_comp_seen[m.tx_state as usize] = true;
        self.note(&format!("SET_RX_COMPLIANCE adapter {} transmitter state {}", m.adapter, m.tx_state));
        if known && self.gn == Gen::G4 && self.cfg.fault != fault::RXC_LFPS {
            // receivers are enabled without the LFPS handshake (8.3 SET_RX_COMPLIANCE)
            if self.g4_lfps < 2 {
                self.g4_lfps = 2;
                self.g4_lfps_t = 0;
            }
        }
        Some(self.rx_comp_completion())
    }

    /// Receiver State (Table 8-68): 000b not ready for PAM3, 001b ready for PAM3 (TxFFE negotiation in PAM2 completed), 010b ready for SSC activation (a Router; defined here as:
    /// the Port received the Transmitter State 010b / 011b operation and its lanes are past TS1).
    fn rx_comp_state(&self) -> u32 {
        if self.gn != Gen::G4 {
            return 0;
        }
        let n = self.n_lanes().max(1);
        let pam2_done = self.lane.iter().take(n).all(|l| l.sub >= 1 || l.st != AdapterState::Training) && self.g4_lfps >= 3 && self.lane[0].tx_on;
        let st = if !pam2_done { 0 } else if self.rx_comp_seen[2] || self.rx_comp_seen[3] { 2 } else { 1 };
        if self.cfg.fault == fault::RXC_EARLY2 {
            2
        } else {
            st
        }
    }

    fn rx_comp_completion(&self) -> u32 {
        if self.gn != Gen::G4 {
            return 0;
        }
        let d = self.rx_comp_state();
        if self.cfg.fault == fault::RXC_RESERVED {
            d | 0x10
        } else {
            d
        }
    }

    /// The Operation's Completion Data right now (a Port Operation is polled periodically by the compliance software).
    pub fn rx_compliance_completion(&self) -> Option<u32> {
        if self.rx_comp && self.gn == Gen::G4 { Some(self.rx_comp_completion()) } else { None }
    }

    /// SBRX was low for tDisconnectRx: the Port leaves RX Compliance mode.
    pub(super) fn rx_comp_exit(&mut self) {
        if self.rx_comp {
            self.note("RX Compliance mode ends (SBRX low)");
        }
        self.rx_comp = false;
        self.rx_comp_seen = [false; 4];
    }

    /// True while the timeouts that take Training to CLd are disabled.
    pub(super) fn train_timeouts_off(&self) -> bool {
        self.rx_comp && self.cfg.fault != fault::RXC_TIMEOUT
    }
}

impl Port {
    /// Test hook: the Gen 4 LFPS handshake state (0 .. 3) and the time it was reached.
    #[doc(hidden)]
    pub fn test_g4_lfps(&self) -> (u8, u64) {
        (self.g4_lfps, self.g4_lfps_t)
    }

    /// Test hook: set the Gen 4 LFPS handshake state and its time.
    #[doc(hidden)]
    pub fn test_set_g4_lfps(&mut self, n: u8, t: u64) {
        self.g4_lfps = n;
        self.g4_lfps_t = t;
    }
}
