// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Video in MST VC payloads (DP2 2.6.9, 2.2.1): the symbol sequence of one video stream at the time slot level of `mst.rs`. **Defined here**: the layout of a stream's symbols is that of
//! an SST line on one lane (the specification gives the single-lane framing of 2.2.1.3 / 2.2.1.4 and the control symbols as the index-coded Cx of Table 2-143): an active line is
//! BE (C1), the pixels of the line as R G B bytes in pixel order, BS (C0), the VB-ID byte; a blanking line is BS and the VB-ID byte; a frame is nine lines of which six are active; the
//! stream repeats frame after frame without gaps (an allocated slot without video would carry VCPF; the model never needs one). Stream `id` shows the test pattern of `ml::pixel`
//! shifted by `8 (id - 1)` pixels, so two streams are told apart.

use crate::ml::pixel as ml_pixel;
use crate::mst::Slot;
use crate::rules::Rule;

pub const HW: usize = 32;
pub const VH: usize = 6;
pub const VT: usize = 9;
/// Symbols of one frame of a stream: six active lines of BE + 96 pixel bytes + BS + VB-ID and three blanking lines of BS + VB-ID.
pub const FRAME_LEN: usize = VH * (1 + 3 * HW + 2) + (VT - VH) * 2;

const C_BS: u8 = 0;
const C_BE: u8 = 1;

/// The pixel (x, y) of stream `id`.
pub fn pixel(id: u8, x: usize, y: usize) -> [u8; 3] {
    ml_pixel(x + 8 * usize::from(id.saturating_sub(1)), y)
}

/// The VB-ID byte of line `y` (bit 0: vertical blanking).
pub fn vbid(y: usize) -> u8 {
    u8::from(y + 1 >= VH)
}

/// One frame of stream `id`.
pub fn frame(id: u8) -> Vec<Slot> {
    let mut v = Vec::with_capacity(FRAME_LEN);
    for y in 0..VT {
        if y < VH {
            v.push(Slot::Idx(C_BE));
            for x in 0..HW {
                for b in pixel(id, x, y) {
                    v.push(Slot::Data(b));
                }
            }
        }
        v.push(Slot::Idx(C_BS));
        v.push(Slot::Data(vbid(y)));
    }
    v
}

/// Symbol `n` (counted from the ACT that allocated the stream) of stream `id`.
pub fn symbol(id: u8, n: u64) -> Slot {
    frame(id)[(n % FRAME_LEN as u64) as usize]
}

/// The rules judge one received frame: every line has its framing symbols, the pixels of the stream and the VB-ID (DP-T13). The observed symbols are never indexed unchecked.
pub fn check_frame(id: u8, s: &[Slot]) -> Vec<(Rule, String)> {
    let mut v = vec![];
    let mut bad = |m: String| {
        if !crate::mutation::off(Rule::MstVideo.id()) {
            v.push((Rule::MstVideo, m));
        }
    };
    let mut i = 0;
    for y in 0..VT {
        if y < VH {
            if s.get(i) != Some(&Slot::Idx(C_BE)) {
                bad(format!("line {y} does not start with BE: {:?}", s.get(i)));
                return v;
            }
            i += 1;
            for x in 0..HW {
                for (c, want) in pixel(id, x, y).into_iter().enumerate() {
                    if s.get(i) != Some(&Slot::Data(want)) {
                        bad(format!("pixel ({x}, {y}) component {c} of stream {id}: {:?}, {want:02x} expected", s.get(i)));
                        return v;
                    }
                    i += 1;
                }
            }
        }
        if s.get(i) != Some(&Slot::Idx(C_BS)) {
            bad(format!("line {y} has no BS after its pixels: {:?}", s.get(i)));
            return v;
        }
        i += 1;
        if s.get(i) != Some(&Slot::Data(vbid(y))) {
            bad(format!("VB-ID of line {y}: {:?}, {:02x} expected", s.get(i), vbid(y)));
            return v;
        }
        i += 1;
    }
    if s.len() != i {
        bad(format!("{} symbols in a frame of {i}", s.len()));
    }
    v
}

/// The receiver of one stream: collects its symbols and judges every complete frame; `frames` counts the clean ones, `bit_exact` those equal to the transmitted frame.
pub struct StreamRx {
    pub id: u8,
    buf: Vec<Slot>,
    want: Vec<Slot>,
    pub frames: u64,
    pub bit_exact: u64,
    pub viol: Vec<(Rule, String)>,
}

impl StreamRx {
    pub fn new(id: u8) -> StreamRx {
        StreamRx { id, buf: vec![], want: frame(id), frames: 0, bit_exact: 0, viol: vec![] }
    }

    pub fn push(&mut self, s: Slot) {
        self.buf.push(s);
        if self.buf.len() == FRAME_LEN {
            let v = check_frame(self.id, &self.buf);
            if v.is_empty() {
                self.frames += 1;
            }
            if self.buf == self.want {
                self.bit_exact += 1;
            }
            self.viol.extend(v);
            self.buf.clear();
        }
    }

    /// The allocation changed: the next symbol is the first of a frame.
    pub fn restart(&mut self) {
        self.buf.clear();
    }
}
