// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TLP placement in the 236 TLP bytes of a flit (PCIe 6.0 4.2.3.4.1, pp.357-359, Table 4-15): the transmit packer and the
//! receive deframer. There is no per-flit length: TLPs follow each other and may span flits; the receiver finds boundaries by
//! decoding each TLP's own length from its header.
//!
//! Rules implemented by the packer and checked by [`scan_violations`]:
//! * with nothing to send the Transaction Layer sends NOP TLPs (1 DW); once a NOP is scheduled NOPs continue to the next 4 DW
//!   aligned boundary inside the flit (byte offset multiple of 16) or to the end of the TLP bytes, whichever is earlier;
//! * at most 8 non-NOP TLPs, partial ones included, in each flit half (first 32 DW = bytes 0..127, last 27 DW = bytes 128..235);
//! * a Reserved Local Suffix (Type 128..=135) must not follow a NOP.

use crate::tlp::{FmTlp, TlpError, is_prefix_type, is_suffix_type};
use crate::typetab::tlp_len_dw;
use std::collections::VecDeque;

/// TLP bytes per flit.
pub const FLIT_TL_BYTES: usize = 236;
/// Bytes of the first flit half (32 DW).
pub const HALF0_BYTES: usize = 128;
/// Maximum non-NOP TLPs per flit half.
pub const MAX_TLPS_PER_HALF: u8 = 8;

/// What the packer produced for one flit.
#[derive(Clone, Debug)]
pub struct TlFlit {
    /// The 236 TLP bytes.
    pub bytes: [u8; FLIT_TL_BYTES],
    /// True if at least one non-NOP TLP (or a portion of one) is in the bytes: a Payload Flit rather than a NOP Flit.
    pub payload: bool,
    /// Number of TLPs that end in this flit.
    pub tlps_ending: usize,
}

/// Transmit side: queue encoded TLPs, produce flit TLP bytes.
#[derive(Default)]
pub struct TlpPacker {
    queue: VecDeque<Vec<u8>>,
    cur: Vec<u8>,
    cur_pos: usize,
}

impl TlpPacker {
    /// New, empty packer.
    pub fn new() -> TlpPacker {
        TlpPacker::default()
    }

    /// Queue a TLP.
    pub fn push(&mut self, t: &FmTlp) -> Result<(), TlpError> {
        self.queue.push_back(t.encode()?);
        Ok(())
    }

    /// Queue already-encoded bytes (whole TLPs including prefixes; used by error-injection tests).
    pub fn push_raw(&mut self, bytes: Vec<u8>) {
        self.queue.push_back(bytes);
    }

    /// True if no TLP bytes are waiting.
    pub fn idle(&self) -> bool {
        self.queue.is_empty() && self.cur_pos >= self.cur.len()
    }

    /// Number of TLPs waiting (not counting one partially sent).
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// Produce the next 236 TLP bytes.
    pub fn next_flit(&mut self) -> TlFlit {
        let mut out = [0u8; FLIT_TL_BYTES];
        let mut pos = 0usize;
        let mut count = [0u8; 2];
        let mut payload = false;
        let mut ending = 0usize;
        // a TLP occupying [a, b) of this flit counts in every half it touches
        fn touch(count: &mut [u8; 2], a: usize, b: usize) {
            if a < HALF0_BYTES {
                count[0] += 1;
            }
            if b > HALF0_BYTES {
                count[1] += 1;
            }
        }
        // continue a partially sent TLP
        if self.cur_pos < self.cur.len() {
            let n = (self.cur.len() - self.cur_pos).min(FLIT_TL_BYTES);
            out[..n].copy_from_slice(&self.cur[self.cur_pos..self.cur_pos + n]);
            touch(&mut count, 0, n);
            self.cur_pos += n;
            pos = n;
            payload = true;
            if self.cur_pos >= self.cur.len() {
                ending += 1;
            }
        }
        while pos < FLIT_TL_BYTES {
            let half = usize::from(pos >= HALF0_BYTES);
            let can_start = !self.queue.is_empty() && count[half] < MAX_TLPS_PER_HALF;
            if can_start {
                self.cur = self.queue.pop_front().expect("non-empty");
                self.cur_pos = 0;
                let n = self.cur.len().min(FLIT_TL_BYTES - pos);
                out[pos..pos + n].copy_from_slice(&self.cur[..n]);
                touch(&mut count, pos, pos + n);
                // a TLP that ends in the first half and the next starts in the second half: counts separately (handled by loop)
                self.cur_pos = n;
                pos += n;
                payload = true;
                if self.cur_pos >= self.cur.len() {
                    ending += 1;
                }
            } else {
                // NOP, then continue to the next 4 DW boundary or the end of the TLP bytes
                loop {
                    out[pos..pos + 4].copy_from_slice(&[0; 4]);
                    pos += 4;
                    if pos.is_multiple_of(16) || pos >= FLIT_TL_BYTES {
                        break;
                    }
                }
                // A half limit forces NOPs through the half boundary even though pos is 4 DW aligned.
                if pos < FLIT_TL_BYTES && !self.queue.is_empty() {
                    let h = usize::from(pos >= HALF0_BYTES);
                    if count[h] >= MAX_TLPS_PER_HALF {
                        let end = if h == 0 { HALF0_BYTES } else { FLIT_TL_BYTES };
                        while pos < end {
                            out[pos..pos + 4].copy_from_slice(&[0; 4]);
                            pos += 4;
                        }
                    }
                }
            }
        }
        TlFlit { bytes: out, payload, tlps_ending: ending }
    }
}

/// Classification of one occupied stretch of a flit's TLP bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    /// A 1 DW NOP.
    Nop,
    /// A Reserved Local Suffix DW (Type 128..=135).
    Suffix,
    /// Part of a TLP (prefixes included); `starts` = its first byte is in this flit, `ends` = its last byte is.
    Tlp {
        /// First byte in this flit.
        starts: bool,
        /// Last byte in this flit.
        ends: bool,
    },
}

/// One slot of a scanned flit.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    /// Byte offset in the 236 TLP bytes.
    pub off: usize,
    /// Bytes in this flit.
    pub len: usize,
    /// What it is.
    pub kind: SlotKind,
}

/// Result of feeding one flit's TLP bytes to the deframer.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    /// The layout of the 236 bytes.
    pub slots: Vec<Slot>,
    /// TLPs completed in this flit (suffix DWs are returned in `suffixes`, following their TLP in time).
    pub tlps: Vec<Result<FmTlp, TlpError>>,
    /// Suffix DWs seen.
    pub suffixes: Vec<[u8; 4]>,
    /// Non-NOP TLP count per flit half (partial TLPs included).
    pub halves: [u8; 2],
    /// NOP DWs whose Reserved bytes (everything but Type) are not zero.
    pub nop_reserved_nonzero: u32,
}

/// Receive side: cut TLPs out of the continuous byte stream of flit TLP bytes.
#[derive(Default)]
pub struct TlpDeframer {
    cur: Vec<u8>,
    need: usize,
}

impl TlpDeframer {
    /// New deframer.
    pub fn new() -> TlpDeframer {
        TlpDeframer::default()
    }

    /// Drop a partially received TLP (after a replay discards the flits it came from).
    pub fn reset(&mut self) {
        self.cur.clear();
        self.need = 0;
    }

    /// True while a TLP is partially received.
    pub fn in_tlp(&self) -> bool {
        !self.cur.is_empty()
    }

    /// Process the 236 TLP bytes of one flit.
    pub fn push_flit(&mut self, tl: &[u8; FLIT_TL_BYTES]) -> Scan {
        let mut scan = Scan::default();
        let mut pos = 0;
        let mut slot_start = 0;
        let mut slot_starts = self.cur.is_empty();
        while pos < FLIT_TL_BYTES {
            let w = [tl[pos], tl[pos + 1], tl[pos + 2], tl[pos + 3]];
            if self.cur.is_empty() {
                if w[0] == 0 {
                    scan.nop_reserved_nonzero += u32::from(w[1..] != [0, 0, 0]);
                    scan.slots.push(Slot { off: pos, len: 4, kind: SlotKind::Nop });
                    pos += 4;
                    continue;
                }
                if is_suffix_type(w[0]) {
                    scan.slots.push(Slot { off: pos, len: 4, kind: SlotKind::Suffix });
                    scan.suffixes.push(w);
                    pos += 4;
                    continue;
                }
                slot_start = pos;
                slot_starts = true;
            }
            self.cur.extend_from_slice(&w);
            pos += 4;
            // locate DW0 (after local prefixes) once available
            let dws = self.cur.len() / 4;
            let k = (0..dws).take_while(|&i| is_prefix_type(self.cur[4 * i])).count();
            if k < dws {
                let d0 = [self.cur[4 * k], self.cur[4 * k + 1], self.cur[4 * k + 2], self.cur[4 * k + 3]];
                self.need = 4 * (k + tlp_len_dw(d0));
            } else {
                self.need = 4 * (dws + 1);
            }
            if self.cur.len() >= self.need {
                let t = FmTlp::decode(&self.cur).map(|(t, _)| t);
                scan.tlps.push(t);
                scan.slots.push(Slot { off: slot_start, len: pos - slot_start, kind: SlotKind::Tlp { starts: slot_starts, ends: true } });
                self.cur.clear();
                self.need = 0;
            }
        }
        if !self.cur.is_empty() {
            scan.slots.push(Slot { off: slot_start, len: FLIT_TL_BYTES - slot_start, kind: SlotKind::Tlp { starts: slot_starts, ends: false } });
        }
        for s in &scan.slots {
            if let SlotKind::Tlp { .. } = s.kind {
                if s.off < HALF0_BYTES {
                    scan.halves[0] += 1;
                }
                if s.off + s.len > HALF0_BYTES {
                    scan.halves[1] += 1;
                }
            }
        }
        scan
    }
}

/// A violation of the placement rules found in a scanned flit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementViolation {
    /// More than 8 non-NOP TLPs (partial included) in a flit half.
    TooManyTlpsInHalf {
        /// 0 or 1.
        half: usize,
    },
    /// A NOP run stopped before the next 4 DW aligned boundary or the end of the TLP bytes (4.2.3.4.1 first bullet).
    NopRunShort {
        /// Byte offset where the run ended.
        off: usize,
    },
    /// A Local Suffix directly after a NOP (Table 2-5: "Error if follows NOP").
    SuffixAfterNop {
        /// Byte offset.
        off: usize,
    },
}

/// Check the placement rules on a scan. `prev_nop_open` is whether the previous flit ended inside a NOP run that had not yet
/// reached a boundary (never true: a run ends at the flit boundary).
pub fn scan_violations(scan: &Scan) -> Vec<PlacementViolation> {
    let mut v = Vec::new();
    for h in 0..2 {
        if scan.halves[h] > MAX_TLPS_PER_HALF {
            v.push(PlacementViolation::TooManyTlpsInHalf { half: h });
        }
    }
    let mut prev: Option<&Slot> = None;
    for s in &scan.slots {
        match (prev.map(|p| p.kind), s.kind) {
            (Some(SlotKind::Nop), SlotKind::Tlp { .. }) | (Some(SlotKind::Nop), SlotKind::Suffix) => {
                if !s.off.is_multiple_of(16) {
                    v.push(PlacementViolation::NopRunShort { off: s.off });
                }
                if s.kind == SlotKind::Suffix {
                    v.push(PlacementViolation::SuffixAfterNop { off: s.off });
                }
            }
            _ => {}
        }
        prev = Some(s);
    }
    v
}
