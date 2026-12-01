// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SuperSpeedPlus hub store and forward behaviour (USB 3.2 10.8): the arbitration weight of a downstream port (10.8.6.1), the selection of the next packet for the upstream port (10.8.6.2,
//! 10.8.6.4: a TP before any DP, an Interrupt / Isochronous DP before a Control / Bulk DP, a simple round robin among the ports for the former and the weighted round robin
//! `selectPacket()` of 10.8.6.4.2 for the latter), the buffer counts of 10.8.4 / 10.8.5 and the packet modifications of 10.8.7 (the Arbitration Weight field of an upstream DPH, bits 5..20
//! of DWORD 0, and the sum of the candidates' weights). A Gen 2 hub (upstream port Gen 2x1 or Gen 2x2, downstream ports of any speed) is the `Hub` of `hub.rs` with `Timing::gen2()`; this
//! module is what makes it a SuperSpeedPlus hub in the sense of 10.8.
//!
//! **Defined here**: the weight of a port is `link_mbps / 1250` (10.8.6.1; 5 Gb/s: 4, 10 Gb/s: 8, 20 Gb/s: 16); in `selectPacket` the loop skips a port that has no candidate (the
//! pseudo code compares only `DFPi.AW >= curr_weight` and says nothing of an empty port); the number of Gen 2x2 lanes enters through the upstream speed (10.8.5: "upstream port speed").

/// ArbitrationWeightBase (Table 10-19), Mb/s.
pub const ARBITRATION_WEIGHT_BASE_MBPS: u32 = 1250;

/// The arbitration weight of a downstream port whose link runs at `link_mbps` (10.8.6.1).
pub fn arbitration_weight(link_mbps: u32) -> u32 {
    link_mbps / ARBITRATION_WEIGHT_BASE_MBPS
}

/// 10.8.5: the number of ports that saturate the upstream port, `N = Ceil(SpeedRatio)` with `SpeedRatio = upstream speed / Gen 1x1 speed`, and the number of 1 KB DPP buffers (and as many
/// header buffers) the hub needs per transfer type for downstream flowing traffic: `NBuf = sum over i of (MaxBurst - i * PCR) while positive, plus N`, `PCR = MaxBurst / SpeedRatio`.
pub fn downstream_buffers(upstream_mbps: u32, max_burst: u32) -> (u32, u32) {
    let ratio = f64::from(upstream_mbps) / 5000.0;
    let n = ratio.ceil() as u32;
    let pcr = f64::from(max_burst) / ratio;
    let mut nbuf = 0.0;
    let mut i = 1.0;
    while f64::from(max_burst) - (i * pcr).abs() > 0.0 {
        nbuf += f64::from(max_burst) - (i * pcr).abs();
        i += 1.0;
    }
    (n, nbuf as u32 + n)
}

/// The buffers 10.8.4 asks of the upstream flowing direction for every downstream port: 16 Control / Bulk DPP buffers of 1 KB and 16 Interrupt / Isochronous ones, 16 + 16 header buffers.
pub const UPSTREAM_DPP_BUFFERS_PER_TYPE: u32 = 16;
pub const UPSTREAM_HEADER_BUFFERS_PER_TYPE: u32 = 16;

/// A packet waiting for the upstream port, as the arbiter sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A transaction packet (10.8.6.2: before any data packet; first in, first out per port).
    Tp,
    /// An Interrupt or Isochronous data packet (before Control / Bulk; simple round robin among the ports).
    Periodic,
    /// A Control or Bulk data packet (weighted round robin).
    Async,
}

/// The state of the weighted round robin of the upstream controller (10.8.6.4.2): `i` and `curr_weight`, initially -1 and 0.
#[derive(Clone, Debug)]
pub struct UpArbiter {
    i: i32,
    curr_weight: u32,
    /// The port the simple round robin for periodic data packets served last.
    rr: usize,
    pub weights: Vec<u32>,
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl UpArbiter {
    /// An arbiter for ports of the given arbitration weights.
    pub fn new(weights: Vec<u32>) -> UpArbiter {
        let n = weights.len();
        UpArbiter { i: -1, curr_weight: 0, rr: n.saturating_sub(1), weights }
    }

    /// `selectPacket()` for the Control / Bulk data packets: `cand[i]` is true when port `i` has a candidate buffered. Returns the port whose packet is sent next.
    pub fn select_async(&mut self, cand: &[bool]) -> Option<usize> {
        let n = self.weights.len();
        let ports: Vec<usize> = (0..n).filter(|&p| cand.get(p).copied().unwrap_or(false)).collect();
        // 1) nothing buffered: reset
        if ports.is_empty() {
            self.i = -1;
            self.curr_weight = 0;
            return None;
        }
        // 3) one port only: it is sent, i and the current weight follow it
        if ports.len() == 1 {
            self.i = ports[0] as i32;
            self.curr_weight = self.weights[ports[0]];
            return Some(ports[0]);
        }
        // 4) the loop
        loop {
            self.i = (self.i + 1).rem_euclid(n as i32);
            if self.i == 0 {
                let g = ports.iter().map(|&p| self.weights[p]).fold(0, gcd);
                self.curr_weight = self.curr_weight.saturating_sub(g);
                if self.curr_weight == 0 {
                    self.curr_weight = ports.iter().map(|&p| self.weights[p]).max().unwrap_or(0);
                    if self.curr_weight == 0 {
                        return None;
                    }
                }
            }
            let p = self.i as usize;
            if cand.get(p).copied().unwrap_or(false) && self.weights[p] >= self.curr_weight {
                return Some(p);
            }
        }
    }

    /// The next packet for the upstream port among everything the downstream ports hold: `tp[i]` a TP waits on port `i`, `periodic[i]` an Interrupt / Isochronous DP, `asynch[i]` a Control /
    /// Bulk DP. A TP goes before every DP (the lowest port first: 10.8.6.2 leaves the order among ports open), an Interrupt / Isochronous DP before a Control / Bulk DP (simple round robin).
    pub fn select(&mut self, tp: &[bool], periodic: &[bool], asynch: &[bool]) -> Option<(usize, Class)> {
        if let Some(p) = tp.iter().position(|&b| b) {
            return Some((p, Class::Tp));
        }
        let n = self.weights.len();
        for k in 1..=n {
            let p = (self.rr + k) % n;
            if periodic.get(p).copied().unwrap_or(false) {
                self.rr = p;
                return Some((p, Class::Periodic));
            }
        }
        self.select_async(asynch).map(|p| (p, Class::Async))
    }
}

/// 10.8.7: the Arbitration Weight field (DWORD 0 bits 5..20) of an upstream DPH of a port that sent it with the field zero is set to the port's weight when the transfer type is Control or Bulk;
/// the returned DWORD 0 has the field set (the CRC-16 of the header has to be recomputed by the caller).
pub fn set_aw(dw0: u32, aw: u32) -> u32 {
    (dw0 & !(0xffff << 5)) | ((aw & 0xffff) << 5)
}

/// The Arbitration Weight field of an upstream DPH.
pub fn aw_field(dw0: u32) -> u32 {
    (dw0 >> 5) & 0xffff
}

/// 10.8.7: when the Upstream Controller selects a Control / Bulk DP and several ports have one buffered, the field becomes the sum of the weights of the candidates of all those ports.
pub fn sum_aw(weights: &[u32], cand: &[bool]) -> u32 {
    weights.iter().zip(cand).filter(|(_, c)| **c).map(|(w, _)| *w).sum()
}
