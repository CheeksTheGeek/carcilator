// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 128b/132b Link Layer video mapping (DP2 2.7): one stream of 8 bpc RGB video on four lanes mapped to 32-bit link symbols (Figure 2-107), control link symbols BE / BS / SS /
//! SE (Table 2-147, Table 3-21 values), the VB-ID symbol (Figure 2-110), the MSA packet (Figure 2-109), SDPs with zero-padded parity positions (Figure 2-111) and the
//! Audio_TimeStamp SDP with its AFREQ field (Figure 2-112), the Link Layer frame (an LLCP, Table 2-148, then 1024 MTPs of 64 link symbol cycles, 2.7.2) and the time slot
//! discipline (a stream owns the first `slots` link symbol cycles of every MTP, the other cycles carry zero data link symbols, Table 2-147 "unallocated time slots populated with 0s").
//! A link symbol cycle carries the same symbol type on all four lanes (2.7.1).
//!
//! **Defined here**: the test video (32 x 6 active, 9 lines in all, `ml::pixel` pattern), the stream's use of its slots (an allocated slot without stream data carries the Active
//! Video Fill control symbol, Table 3-21 value 1011b), the reading of the MSA data symbols of Figure 2-109 (the extraction scrambles the figure's geometry: three data symbols; symbol 0 has
//! VFREQ[47:24] on lane 3, symbol 1 HTotal / VTotal, HStart / VStart, HWidth / VHeight on lanes 0..2 with VFREQ[23:0] on lane 3, symbol 2 HSP|HSW, VSP|VSW on lanes 0, 1 and MISC0 / MISC1 on lane 3).
//! The 8b/10b MST / multi-stream allocation, ECF, scrambling and the RS FEC are not part of this model (c128.rs has the PHY layer).

use crate::rules::Rule;

/// Control link symbol values (DP2 Table 3-21).
pub mod ctl {
    pub const BS: u8 = 2;
    pub const SE: u8 = 5;
    pub const SS: u8 = 6;
    pub const BE: u8 = 8;
    pub const LLCP_MARKER: u8 = 10;
    pub const AVF: u8 = 11;
}

/// One link symbol cycle: a control link symbol on all four lanes, or a 32-bit data link symbol per lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C {
    Ctl(u8),
    Data([u32; 4]),
}

pub const MTP_LEN: usize = 64;
pub const MTPS_PER_FRAME: usize = 1024;

/// Link symbol cycles of one Link Layer frame: the LLCP (four cycles) and the MTPs (DP2 2.7.2).
pub fn frame_len() -> usize {
    4 + crate::mutation::limu("V_mtps", MTPS_PER_FRAME as u64) as usize * crate::mutation::limu("V_mtp_len", MTP_LEN as u64) as usize
}
pub const HW: usize = 32;
pub const VH: usize = 6;
pub const VT: usize = 9;

/// The test pattern pixel (R, G, B) at (x, y).
pub fn pixel(x: usize, y: usize) -> [u8; 3] {
    [((x * 16 + y) & 255) as u8, ((y * 32 + x) & 255) as u8, if (x / 2 + y).is_multiple_of(2) { 0xc3 } else { 0x3c }]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fault {
    #[default]
    None,
    /// A reserved bit of LLCP data symbol 0 set (V1).
    LlcpReserved,
    /// A non-zero data link symbol in an unallocated time slot (V2).
    UnallocNonZero,
    /// The zero padding of the last pixel data link symbol is not zero (V3).
    PadNonZero,
    /// The BS symbol does not follow the last pixel symbol of a line (V3).
    NoBs,
    /// The VB-ID symbol has bits above bit 7 set (V4).
    VbidHigh,
    /// An SDP parity position is not zero (V5).
    SdpParity,
    /// The Audio_TimeStamp AFREQ is 2 % off (V6).
    AfreqOff,
    /// VFREQ in the MSA packet is 2 % off (V7).
    VfreqOff,
}

/// Parameters of the stream.
#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    /// Time slots (link symbol cycles per MTP) allocated to the stream.
    pub slots: usize,
    /// Pixels the test pattern is shifted by (stream `id` of a multi-stream link shows it shifted by `8 (id - 1)`).
    pub shift: usize,
    pub pixel_rate_hz: u64,
    pub audio_fs_hz: u64,
    pub fault: Fault,
}

impl Default for Cfg {
    fn default() -> Cfg {
        Cfg { slots: 32, shift: 0, pixel_rate_hz: 148_500_000, audio_fs_hz: 48_000, fault: Fault::None }
    }
}

fn pack4(b: [u8; 4]) -> u32 {
    u32::from_le_bytes(b)
}

/// The stream's link symbol cycles of one video frame: per line BE and pixel data (active lines) or nothing, BS, VB-ID; the MSA packet and the Audio_TimeStamp SDP in the first
/// blanking line, the audio InfoFrame-like SDP of `e2e` kind (28 payload bytes) in the second.
pub fn frame_cycles(cfg: &Cfg) -> Vec<C> {
    let mut v = vec![];
    for y in 0..VT {
        if y < VH {
            v.push(C::Ctl(ctl::BE));
            // lane l carries pixels l, l + 4, ..: R G B of each, four bytes per symbol
            let lane_bytes: Vec<Vec<u8>> = (0..4).map(|l| (0..HW / 4).flat_map(|k| pixel(4 * k + l + cfg.shift, y)).collect()).collect();
            let n = lane_bytes[0].len().div_ceil(4);
            for s in 0..n {
                let mut w = [0u32; 4];
                for l in 0..4 {
                    let mut b = [0u8; 4];
                    for (i, bi) in b.iter_mut().enumerate() {
                        *bi = lane_bytes[l].get(4 * s + i).copied().unwrap_or(0);
                    }
                    if cfg.fault == Fault::PadNonZero && s == n - 1 && l == 0 {
                        b[3] = 0x55;
                    }
                    w[l] = pack4(b);
                }
                v.push(C::Data(w));
            }
        }
        if !(cfg.fault == Fault::NoBs && y == 0) {
            v.push(C::Ctl(ctl::BS));
        }
        // VB-ID: bit 0 VerticalBlanking
        let vb = u32::from(y + 1 >= VH) | if cfg.fault == Fault::VbidHigh && y == 0 { 0x100 } else { 0 };
        v.push(C::Data([vb; 4]));
        if y == VH {
            msa(cfg, &mut v);
        }
        if y == VH + 1 {
            audio_ts(cfg, &mut v);
        }
        if y == VH + 2 {
            sdp(cfg, &mut v);
        }
    }
    v
}

fn msa(cfg: &Cfg, v: &mut Vec<C>) {
    let vf = if cfg.fault == Fault::VfreqOff { cfg.pixel_rate_hz * 102 / 100 } else { cfg.pixel_rate_hz };
    let b = vf.to_be_bytes(); // b[2..8] = VFREQ[47:0]
    let (ht, vt, hs, vs, hw, vh) = (48u16, 9u16, 6u16, 2u16, 32u16, 6u16);
    let w = |x: u16| [(x >> 8) as u8, x as u8];
    v.push(C::Ctl(ctl::SS));
    v.push(C::Ctl(ctl::SS));
    v.push(C::Data([0, 0, 0, pack4([b[2], b[3], b[4], 0])]));
    v.push(C::Data([
        pack4([w(ht)[0], w(ht)[1], w(vt)[0], w(vt)[1]]),
        pack4([w(hs)[0], w(hs)[1], w(vs)[0], w(vs)[1]]),
        pack4([w(hw)[0], w(hw)[1], w(vh)[0], w(vh)[1]]),
        pack4([b[5], b[6], b[7], 0x21]),
    ]));
    v.push(C::Data([pack4([0x80, 0x02, 0, 0]), pack4([0x80, 0x01, 0, 0]), 0, 0]));
    v.push(C::Ctl(ctl::SE));
}

/// The Audio_TimeStamp SDP (Figure 2-112): HB symbols, then AFREQ[47:24] and AFREQ[23:0] on all lanes.
fn audio_ts(cfg: &Cfg, v: &mut Vec<C>) {
    let af = if cfg.fault == Fault::AfreqOff { 512 * cfg.audio_fs_hz * 102 / 100 } else { 512 * cfg.audio_fs_hz };
    let b = af.to_be_bytes();
    v.push(C::Ctl(ctl::SS));
    v.push(C::Data([0x00, 0x01, 0x17, 0x48]));
    let hi = pack4([b[2], b[3], b[4], 0]);
    let lo = pack4([b[5], b[6], b[7], 0]);
    v.push(C::Data([hi; 4]));
    v.push(C::Data([lo; 4]));
    v.push(C::Ctl(ctl::SE));
}

/// A 32-byte payload SDP (Figure 2-111): header symbol {HBl, 0, 0, 0}, per group of 16 bytes a data symbol {DB(16 g + 4 l + 0..3)} and a zero symbol for the RS(15,13) parity
/// positions (deprecated in 128b/132b: zero padded).
fn sdp(cfg: &Cfg, v: &mut Vec<C>) {
    let hb = [0x00u32, 0x84, 0x1b, 0x48];
    v.push(C::Ctl(ctl::SS));
    v.push(C::Data(hb));
    let pl = |i: usize| (7 * i + 3) as u8;
    for g in 0..2 {
        let mut w = [0u32; 4];
        for (l, wl) in w.iter_mut().enumerate() {
            *wl = pack4([pl(16 * g + 4 * l), pl(16 * g + 4 * l + 1), pl(16 * g + 4 * l + 2), pl(16 * g + 4 * l + 3)]);
        }
        v.push(C::Data(w));
        v.push(C::Data(if cfg.fault == Fault::SdpParity && g == 1 { [0, 1, 0, 0] } else { [0; 4] }));
    }
    v.push(C::Ctl(ctl::SE));
}

/// One Link Layer frame: LLCP (`act` sets the ACT bit) and 1024 MTPs; the stream's symbols fill its `slots` cycles of every MTP (the frame cycles repeat), AVF when it has none.
pub fn link_frame(cfg: &Cfg, act: bool) -> Vec<C> {
    let stream = frame_cycles(cfg);
    let mut out = vec![C::Ctl(ctl::LLCP_MARKER)];
    let d0 = u32::from(act) | if cfg.fault == Fault::LlcpReserved { 1 << 7 } else { 0 };
    out.push(C::Data([d0; 4]));
    out.push(C::Data([0; 4]));
    out.push(C::Data([0; 4]));
    let mut p = 0usize;
    // the stream is sent once per frame, then fill
    for m in 0..MTPS_PER_FRAME {
        for s in 0..MTP_LEN {
            if s < cfg.slots {
                if p < stream.len() {
                    out.push(stream[p]);
                    p += 1;
                } else {
                    out.push(C::Ctl(ctl::AVF));
                }
            } else if cfg.fault == Fault::UnallocNonZero && m == 3 && s == MTP_LEN - 1 {
                out.push(C::Data([0, 0, 0xdead, 0]));
            } else {
                out.push(C::Data([0; 4]));
            }
        }
    }
    out
}

/// The 128b/132b video mapping rules over the link symbol cycles of one Link Layer frame sent with `slots` allocated time slots (`pixel_rate_hz`, `audio_fs_hz`: the expected
/// VFREQ / AFREQ values, ±1 %). Rules DP-V1 .. DP-V7.
pub fn check_frame(c: &[C], slots: usize, pixel_rate_hz: u64, audio_fs_hz: u64) -> Vec<(Rule, String)> {
    let mut v = vec![];
    let mut add = |r: Rule, m: String| {
        if !crate::mutation::off(r.id()) {
            v.push((r, m));
        }
    };
    // V1: the LLCP and the frame length
    if c.len() != frame_len() {
        add(Rule::LinkFrame128, format!("a Link Layer frame has {} link symbol cycles, expected {}", c.len(), frame_len()));
        return v;
    }
    match (c[0], c[1], c[2], c[3]) {
        (C::Ctl(m), C::Data(d0), C::Data(_), C::Data(_)) if m == ctl::LLCP_MARKER => {
            if d0.iter().any(|w| (w >> 2) & 0x3fff != 0) {
                add(Rule::LinkFrame128, format!("LLCP data symbol 0 {d0:08x?}: reserved bits 15:2 not zero"));
            }
        }
        _ => add(Rule::LinkFrame128, "no LLCP_MARKER and three data link symbols at the start of the frame".into()),
    }
    let body = &c[4..];
    // V2: unallocated time slots carry zero data link symbols
    for (i, s) in body.iter().enumerate() {
        if i % crate::mutation::limu("V_mtp_len", MTP_LEN as u64) as usize >= slots && *s != C::Data([0; 4]) {
            add(Rule::UnallocatedZero128, format!("MTP {} slot {}: {s:08x?} in an unallocated time slot", i / MTP_LEN, i % MTP_LEN));
            break;
        }
    }
    // the stream: the allocated slots in order
    let st: Vec<C> = body.iter().enumerate().filter(|(i, _)| i % MTP_LEN < slots).map(|(_, s)| *s).collect();
    for (r, m) in check_stream(&st, 0, ctl::AVF, pixel_rate_hz, audio_fs_hz) {
        add(r, m);
    }
    v
}

/// The video mapping rules over the link symbol cycles of one stream (its allocated time slots in order), the test pattern shifted by `shift` pixels; `fill` is the control link
/// symbol the stream's idle slots carry (the multi-stream `mst128` passes VCPF and judges it there). Rules DP-V3 .. DP-V6.
pub fn check_stream(st: &[C], shift: usize, fill: u8, pixel_rate_hz: u64, audio_fs_hz: u64) -> Vec<(Rule, String)> {
    let mut v = vec![];
    let mut add = |r: Rule, m: String| {
        if !crate::mutation::off(r.id()) {
            v.push((r, m));
        }
    };
    let ctl_at = |i: usize| st.get(i).copied();
    let mut i = 0;
    let mut y = 0usize;
    while i < st.len() && st[i] != C::Ctl(fill) && y < VT {
        if y < VH {
            if ctl_at(i) != Some(C::Ctl(ctl::BE)) {
                add(Rule::PixelPacking128, format!("line {y} does not start with BE: {:?}", ctl_at(i)));
                return v;
            }
            i += 1;
            let n = (HW / 4 * 3).div_ceil(4);
            for s in 0..n {
                let Some(C::Data(w)) = ctl_at(i) else {
                    add(Rule::PixelPacking128, format!("line {y}: no data link symbol in the pixel data (symbol {s} of {n}): {:?}", ctl_at(i)));
                    return v;
                };
                for (l, wl) in w.iter().enumerate() {
                    let bytes: Vec<u8> = (0..HW / 4).flat_map(|k| pixel(4 * k + l + shift, y)).collect();
                    let want: Vec<u8> = (0..4).map(|b| bytes.get(4 * s + b).copied().unwrap_or(0)).collect();
                    if wl.to_le_bytes().to_vec() != want {
                        add(Rule::PixelPacking128, format!("line {y} lane {l} symbol {s}: {wl:08x}, expected {want:02x?} (zero padded)"));
                        return v;
                    }
                }
                i += 1;
            }
        }
        if st.get(i) != Some(&C::Ctl(ctl::BS)) {
            add(Rule::PixelPacking128, format!("line {y}: no BS control link symbol after the pixel data: {:?}", st.get(i)));
            return v;
        }
        i += 1;
        // V4: VB-ID
        match st.get(i) {
            Some(C::Data(w)) if w.iter().all(|x| *x == w[0]) && w[0] <= 0x7f => {}
            other => add(Rule::VbidMapping128, format!("line {y}: VB-ID symbol {other:?} (byte 0 = VB-ID with bit 7 zero, bits 31:8 zero, all lanes alike)")),
        }
        i += 1;
        // packets in the blanking
        while ctl_at(i) == Some(C::Ctl(ctl::SS)) {
            let j = st[i..].iter().position(|s| *s == C::Ctl(ctl::SE)).map_or(st.len(), |p| i + p);
            packet(&st[i..=j.min(st.len() - 1)], pixel_rate_hz, audio_fs_hz, &mut add);
            i = j + 1;
        }
        y += 1;
    }
    if y != VT {
        add(Rule::PixelPacking128, format!("{y} lines in the frame, expected {VT}"));
    }
    v
}

fn packet(p: &[C], pixel_rate_hz: u64, audio_fs_hz: u64, add: &mut dyn FnMut(Rule, String)) {
    let within = |got: u64, want: u64| got.abs_diff(want) * 100 <= want * crate::mutation::limu("V_pct", 1);
    if p.len() == 6 && p[1] == C::Ctl(ctl::SS) {
        // MSA: VFREQ[47:0] within 1 %
        if let (C::Data(d0), C::Data(d1)) = (p[2], p[3]) {
            let (a, b) = (d0[3].to_le_bytes(), d1[3].to_le_bytes());
            let vf = u64::from_be_bytes([0, 0, a[0], a[1], a[2], b[0], b[1], b[2]]);
            if !within(vf, pixel_rate_hz) {
                add(Rule::FreqAccuracy128, format!("VFREQ {vf} Hz differs from the pixel rate {pixel_rate_hz} Hz by more than 1 %"));
            }
        }
        return;
    }
    // an SDP: SS, header symbol, data symbols, SE; every byte above the used ones of a header symbol zero, parity symbols zero
    let hb = match p.get(1) {
        Some(C::Data(h)) => *h,
        _ => {
            add(Rule::SdpMapping128, "no header symbol after SS".into());
            return;
        }
    };
    if hb.iter().any(|w| *w > 0xff) {
        add(Rule::SdpMapping128, format!("header symbol {hb:08x?}: bytes above HBx are not zero"));
    }
    if hb[1] == 0x01 {
        // Audio_TimeStamp: AFREQ
        if let (Some(C::Data(a)), Some(C::Data(b))) = (p.get(2), p.get(3)) {
            let (x, y) = (a[0].to_le_bytes(), b[0].to_le_bytes());
            let af = u64::from_be_bytes([0, 0, x[0], x[1], x[2], y[0], y[1], y[2]]);
            if !within(af, 512 * audio_fs_hz) {
                add(Rule::FreqAccuracy128, format!("AFREQ {af} Hz differs from 512 x {audio_fs_hz} Hz by more than 1 %"));
            }
        }
        return;
    }
    // data symbols come in (data, parity) pairs; the parity symbol is zero
    for (k, s) in p.get(2..p.len().saturating_sub(1)).unwrap_or(&[]).iter().enumerate() {
        if k % 2 == 1 && *s != C::Data([0; 4]) {
            add(Rule::SdpMapping128, format!("RS(15,13) parity position symbol {k} is {s:08x?}, not zero"));
        }
    }
}
