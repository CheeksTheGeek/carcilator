// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The credit model of the P-tile Avalon-ST interface (guide 4.4.4 RX flow control, 4.4.7 TX flow control).
//!
//! TX: the IP reports the link partner's cumulative credit limit for one type per cycle (`tx_cdts_limit_o` with
//! `tx_cdts_limit_tdm_idx_o`): index 000 PH, 001 NPH, 010 CPLH, 100 PD, 101 NPD, 110 CPLD. The application tracks credits consumed itself.
//! There is no "consumed" signal. RX: the application reports `rx_buffer_limit_i` per TLP type (`rx_buffer_limit_tdm_idx_i`: 00 P, 01 NP,
//! 10 CPL), in TLPs (not credits).

use crate::tlp;

/// Index into the six credit counters: header P, NP, CPL then data P, NP, CPL.
pub const PH: usize = 0;
pub const NPH: usize = 1;
pub const CPLH: usize = 2;
pub const PD: usize = 3;
pub const NPD: usize = 4;
pub const CPLD: usize = 5;

/// `tx_cdts_limit_tdm_idx_o` encodings in TDM order.
pub const TDM_IDX: [u8; 6] = [0b000, 0b001, 0b010, 0b100, 0b101, 0b110];

/// Counter index of a `tx_cdts_limit_tdm_idx_o` value (`None` for the reserved 011 and 111).
pub fn counter_of_idx(idx: u8) -> Option<usize> {
    match idx {
        0b000 => Some(PH),
        0b001 => Some(NPH),
        0b010 => Some(CPLH),
        0b100 => Some(PD),
        0b101 => Some(NPD),
        0b110 => Some(CPLD),
        _ => None,
    }
}

/// Header counters wrap at 12 bits, data counters at 16 (guide Tbl 57: "when the traffic type is header credit, only the LSB 12 bits are valid").
pub fn modulus(counter: usize) -> u32 {
    if counter < PD { 1 << 12 } else { 1 << 16 }
}

/// Flow-control class of a TLP: 0 posted, 1 non-posted, 2 completion (guide Tbl 53). `None` for a prefix Fmt.
pub fn class(dw0: u32) -> Option<usize> {
    let (fmt, ty) = (tlp::fmt(dw0), tlp::typ(dw0));
    if fmt == 4 {
        return None;
    }
    Some(match ty {
        0b01010 | 0b01011 => 2,
        0b00000 if fmt & 2 != 0 => 0,                        // MWr
        0b00000 | 0b00001 | 0b00010 | 0b00100 | 0b00101 => 1, // MRd, MRdLk, IO, Cfg (a write also carries data: still NP)
        0b01100..=0b01110 => 1,                              // AtomicOps
        t if t >> 3 == 0b10 => 0,                             // messages
        _ => 1,
    })
}

/// Credits a TLP costs: (class, header credits, data credits). One header credit per TLP (prefix and digest included), one data
/// credit per 16 bytes of payload (guide Tbl 53 for the classes; the units are PCIe's, 683501 4.3.1.2.1 spells them out).
pub fn cost(dw0: u32, payload_dws: usize) -> Option<(usize, u32, u32)> {
    class(dw0).map(|c| (c, 1, payload_dws.div_ceil(4) as u32))
}

/// The TX credit limits the application sees. `limit[c]` is the cumulative limit of counter `c` (mod [`modulus`]).
#[derive(Clone, Debug, Default)]
pub struct CdtsModel {
    /// Cumulative credits the IP has issued toward the link (all TLPs, application's and its own).
    consumed: [u32; 6],
    /// Credits the engine still has available: `None` = infinite.
    avail: [Option<u32>; 6],
    last: [Option<u32>; 6],
    tdm: usize,
    /// Credits of handed-over TLPs the engine has not issued yet (not counted as issued).
    queued: [u32; 6],
}

impl CdtsModel {
    /// The engine's remaining credits `[P, NP, CPL]` as (header, data), `None` = infinite, and the credits of the TLPs still in its
    /// transmit queue.
    pub fn set_engine(&mut self, avail: [(Option<u32>, Option<u32>); 3], queued: [(u32, u32); 3]) {
        for c in 0..3 {
            self.avail[c] = avail[c].0;
            self.avail[PD + c] = avail[c].1;
            self.queued[c] = queued[c].0;
            self.queued[PD + c] = queued[c].1;
        }
    }

    /// A TLP was handed to the engine's transmit queue (its credits count as consumed once the engine issues it: the model adds
    /// the credits of the queued TLPs back so the limit does not move until then).
    pub fn handed(&mut self, c: usize, h: u32, d: u32) {
        self.consumed[c] = self.consumed[c].wrapping_add(h);
        self.consumed[PD + c] = self.consumed[PD + c].wrapping_add(d);
    }

    /// The limit of counter `k`: issued + available, modulo the counter width; infinite credits are advertised as 0xFFF / 0xFFFF
    /// plus what has been consumed (guide Tbl 57). Never decreases (modulo arithmetic).
    fn limit(&mut self, k: usize) -> u32 {
        let m = modulus(k);
        let issued = self.consumed[k].wrapping_sub(self.queued[k]);
        let base = self.avail[k].unwrap_or(m - 1);
        let v = issued.wrapping_add(base) % m;
        // monotone in modulo arithmetic: never report a value behind the previous one
        let v = match self.last[k] {
            Some(l) if l.wrapping_add(m).wrapping_sub(v) % m != 0 && l.wrapping_add(m).wrapping_sub(v) % m < m / 2 => l,
            _ => v,
        };
        self.last[k] = Some(v);
        v
    }

    /// One cycle of the TDM stream: (`tx_cdts_limit_o`, `tx_cdts_limit_tdm_idx_o`).
    pub fn step(&mut self) -> (u16, u8) {
        let k = self.tdm;
        self.tdm = (self.tdm + 1) % 6;
        (self.limit(k) as u16, TDM_IDX[k])
    }
}

/// The application's side of the TX credits: what the checker (and a reference design) tracks. `consumed` counts credits of TLPs
/// accepted by the IP; `limit` is the latest value seen per counter.
#[derive(Clone, Debug, Default)]
pub struct AppCredits {
    pub consumed: [u32; 6],
    pub limit: [Option<u32>; 6],
}

impl AppCredits {
    pub fn observe(&mut self, limit: u16, idx: u8) {
        if let Some(k) = counter_of_idx(idx) {
            self.limit[k] = Some(u32::from(limit) % modulus(k));
        }
    }
    pub fn consume(&mut self, dw0: u32, payload_dws: usize) {
        if let Some((c, h, d)) = cost(dw0, payload_dws) {
            self.consumed[c] = self.consumed[c].wrapping_add(h);
            self.consumed[PD + c] = self.consumed[PD + c].wrapping_add(d);
        }
    }
    /// Credits available for counter `k` (limit - consumed, modulo), `None` until a limit has been seen. A value above half the
    /// modulus means "overdrawn".
    pub fn avail(&self, k: usize) -> Option<u32> {
        let m = modulus(k);
        self.limit[k].map(|l| l.wrapping_add(m).wrapping_sub(self.consumed[k] % m) % m)
    }
}
