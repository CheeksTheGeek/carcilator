// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 8b/10b SST main-link transmitter at the logical-symbol level (DP2 2.2, 3.1.6, 3.5.1.2): the training patterns (TPS1..TPS4), the Idle Pattern, and the video stream
//! (lines of BE, pixel data in transfer units with FS / FE stuffing, BS, VB-ID, Mvid, Maud, dummy symbols, the MSA packet in the vertical blanking period), per-lane scrambling
//! and the two-symbol inter-lane skew. `MlFault` injects the defects the negative tests and the fault runs use.

use crate::sym::*;
use std::collections::VecDeque;

/// The video timing the MSA packet describes (Table 2-94). Pixel format RGB 8 bpc, three bytes per pixel ("defined here").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Video {
    pub hw: u16,
    pub vh: u16,
    pub htotal: u16,
    pub vtotal: u16,
    pub hstart: u16,
    pub vstart: u16,
    pub hsw: u16,
    pub vsw: u16,
    pub hsp: bool,
    pub vsp: bool,
    pub misc0: u8,
    pub misc1: u8,
    pub mvid: u32,
    pub nvid: u32,
}

impl Default for Video {
    fn default() -> Self {
        Video { hw: 32, vh: 6, htotal: 48, vtotal: 9, hstart: 6, vstart: 2, hsw: 2, vsw: 1, hsp: true, vsp: true, misc0: 0x21, misc1: 0, mvid: 0x01_2345, nvid: 0x08_0000 }
    }
}

impl Video {
    /// The MSA timing of an interlaced stream of `frame_lines` lines per frame (DP2 2.2.4.2: "the timing parameters of the top field shall always be conveyed in the MSA packet"):
    /// Vertical Total is the number of lines of the top field, `frame_lines / 2` (Figure 2-20: 25 lines per frame, Vertical Total 12; Figure 2-21: 26 lines, 13), and MISC1 bit 0
    /// is set when the number of lines per frame is even (Table 2-94). `vh` is the number of active lines of one field.
    pub fn interlaced(mut self, frame_lines: u16) -> Video {
        self.vtotal = frame_lines / 2;
        self.misc1 = (self.misc1 & !1) | u8::from(frame_lines.is_multiple_of(2));
        self
    }
}

pub const BPP: usize = 3;

/// The test pattern pixel (x, y) (defined here): red ramps along x, green along y, blue is a checker.
pub fn pixel(x: usize, y: usize) -> [u8; 3] {
    [(x * 16 + y) as u8, (y * 32 + x) as u8, if (x / 2 + y).is_multiple_of(2) { 0xc3 } else { 0x3c }]
}

/// The MSA packet bytes of Figure 2-18 per lane (`lanes` 1, 2 or 4), including the two SS and the SE (`Sym`s of one lane in order).
pub fn msa_lane_syms(v: &Video, lanes: usize) -> Vec<Vec<Sym>> {
    let d = |x: u8| Sym::d(x);
    let (mv, nv) = (v.mvid, v.nvid);
    let hsp = d((u8::from(v.hsp) << 7) | ((v.hsw >> 8) & 0x7f) as u8);
    let vsp = d((u8::from(v.vsp) << 7) | ((v.vsw >> 8) & 0x7f) as u8);
    let (m2, m1, m0) = (d((mv >> 16) as u8), d((mv >> 8) as u8), d(mv as u8));
    let (n2, n1, n0) = (d((nv >> 16) as u8), d((nv >> 8) as u8), d(nv as u8));
    let (ht, hs, hw) = ([d((v.htotal >> 8) as u8), d(v.htotal as u8)], [d((v.hstart >> 8) as u8), d(v.hstart as u8)], [d((v.hw >> 8) as u8), d(v.hw as u8)]);
    let (vt, vs, vh) = ([d((v.vtotal >> 8) as u8), d(v.vtotal as u8)], [d((v.vstart >> 8) as u8), d(v.vstart as u8)], [d((v.vh >> 8) as u8), d(v.vh as u8)]);
    let (hswl, vswl) = (d(v.hsw as u8), d(v.vsw as u8));
    let (mi0, mi1, z) = (d(v.misc0), d(v.misc1), d(0));
    let ss = Sym::k(SS);
    let se = Sym::k(SE);
    match lanes {
        4 => {
            let rows: Vec<[Sym; 4]> = vec![
                [ss; 4], [ss; 4], [m2; 4], [m1; 4], [m0; 4], [ht[0], hs[0], hw[0], n2], [ht[1], hs[1], hw[1], n1], [vt[0], vs[0], vh[0], n0], [vt[1], vs[1], vh[1], mi0],
                [hsp, vsp, z, mi1], [hswl, vswl, z, z], [se; 4],
            ];
            (0..4).map(|l| rows.iter().map(|r| r[l]).collect()).collect()
        }
        2 => {
            let rows: Vec<[Sym; 2]> = vec![
                [ss; 2], [ss; 2], [m2; 2], [m1; 2], [m0; 2], [ht[0], hs[0]], [ht[1], hs[1]], [vt[0], vs[0]], [vt[1], vs[1]], [hsp, vsp], [hswl, vswl], [m2; 2], [m1; 2], [m0; 2],
                [hw[0], n2], [hw[1], n1], [vh[0], n0], [vh[1], mi0], [z, mi1], [z, z], [se; 2],
            ];
            (0..2).map(|l| rows.iter().map(|r| r[l]).collect()).collect()
        }
        _ => {
            let mut s = vec![ss, ss];
            for g in [vec![ht[0], ht[1], vt[0], vt[1], hsp, hswl], vec![hs[0], hs[1], vs[0], vs[1], vsp, vswl], vec![hw[0], hw[1], vh[0], vh[1], z, z]] {
                s.extend([m2, m1, m0]);
                s.extend(g);
            }
            s.extend([m2, m1, m0, n2, n1, n0, mi0, mi1, z, se]);
            vec![s]
        }
    }
}

/// Where an `MlFault` strikes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MlFault {
    #[default]
    None,
    /// A reserved K28.4 inside a dummy run (M1).
    ReservedK,
    /// BS sequence BS BF BS BS (M2).
    BsSeq,
    /// BE on one lane only in the middle of a line (M3).
    LaneMismatch,
    /// VB-ID, Mvid, Maud sent once on a 1-lane link only (M4).
    VbidOnce,
    /// VB-ID with reserved bit 7 set (M5).
    VbidReserved,
    /// The first idle BS is BS instead of SR (M6).
    NoFirstSr,
    /// SR after 100 BS sequences instead of 512 (M6).
    EarlySr,
    /// A dummy symbol 5Ah (M7).
    DummyNonZero,
    /// A transfer unit of 70 symbols (M8).
    BigTu,
    /// FS / FE in the last TU (M8).
    StuffLastTu,
    /// Blank line with a BE (M9).
    BlankBe,
    /// An active line missing a pixel (M10).
    ShortLine,
    /// MSA packet with one row missing (M11).
    MsaShort,
    /// MSA HWidth does not match the lines transported (M10).
    MsaWrongWidth,
    /// Idle BS spacing 4096 (M12).
    IdleSpacing,
    /// SS without SE (M13).
    SsNoSe,
    /// TPS2 sent while TPS3 is selected (L14): the encoder sends the previous pattern for the lane.
    WrongPattern,
    /// The Idle Pattern is not sent after training: TPS2 continues (L13).
    KeepTps,
    /// MSA missing in the whole run (M11).
    NoMsa,
    /// VerticalBlanking flag wrong (M5).
    VbFlag,
    /// Interlaced: Interlace_Flag cleared in one line of the first frame (I1).
    IlaceFlagDrop,
    /// Interlaced: FieldID_Flag does not change after the last active line of the top field (I2).
    FieldIdStuck,
    /// Interlaced: the bottom field has one blanking line too many (I3).
    FieldLinesLong,
    /// Interlaced: MISC1 bit 2:1 (stereo attribute) set (I4).
    IlaceStereo,
    /// Progressive: FieldID_Flag set in a line (I2).
    ProgFieldId,
}

/// Which framing the encoder uses (DP 1.1 2.2.1.1 / 2.2.1.2): `Follow` the ENHANCED_FRAME_EN the link configuration wrote (`SstEnc::set_enhanced`, kept up to date by `Link`), or force one of
/// them (a test of a source that disagrees with its own link configuration).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Framing {
    #[default]
    Follow,
    Default,
    Enhanced,
}

#[derive(Clone, Debug)]
pub struct SstCfg {
    pub lanes: usize,
    pub tu: usize,
    pub valid: usize,
    pub hblank: usize,
    /// 0: progressive video, 1: interlaced with an odd number of lines per frame, 2: interlaced with an even number (DP2 2.2.4.2, Figures 2-20, 2-21). With an interlaced stream
    /// `video` is the timing of the top field (Vertical Total lines, VHeight active lines, MISC1 bit 0 = the frame has an even number of lines, see `Video::interlaced`); the
    /// frame is the top field then the bottom field (Vertical Total + 1 lines when the frame has an odd number of lines): field `f` carries the frame lines 2 k + f.
    pub interlace: u8,
    /// Lines added to (or taken from) the top and the bottom field of an interlaced stream (a test knob for the line-count limits of `DP-I3`).
    pub field_extra: [i32; 2],
    pub video: Video,
    pub fault: MlFault,
    pub idle_period: usize,
    pub skew: usize,
    /// BS sequences between two SR sequences (512, DP2 3.1.6; a test hook).
    pub sr_period: u64,
    pub framing: Framing,
}

impl Default for SstCfg {
    fn default() -> Self {
        SstCfg { lanes: 4, tu: 32, valid: 20, hblank: 40, interlace: 0, field_extra: [0; 2], video: Video::default(), fault: MlFault::None, idle_period: 8192, skew: 2, sr_period: 512, framing: Framing::Follow }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Tps(u8),
    Idle,
    Video,
}

type Cycle = [Sym; 4];

const D10_2: u8 = 0x4a;
const D11_6: u8 = 0xcb;
const D30_3: u8 = 0x7e;

/// One period of a training pattern (logical symbols, TPS4 before scrambling).
pub fn tps_period(p: u8) -> Vec<Sym> {
    let k = Sym::k(BS);
    match p {
        1 => vec![Sym::d(D10_2)],
        2 => {
            let mut v = vec![k, Sym::d(D11_6), k, Sym::d(D11_6)];
            v.extend([Sym::d(D10_2); 6]);
            v
        }
        3 => {
            let mut v = vec![k; 4];
            v.extend([Sym::d(D10_2); 8]);
            v.extend([k, k]);
            v.extend([Sym::d(D30_3); 16]);
            v
        }
        _ => {
            let mut v = vec![Sym::k(SR), k, k, Sym::k(SR)];
            v.extend([Sym::d(0); 248]);
            v
        }
    }
}

/// Per-lane transmitter state: scrambler, the last symbols (to find the end of an SR sequence) and the skew delay line.
#[derive(Clone, Debug)]
struct LaneTx {
    scr: Scr8,
    hist: [Sym; 3],
    delay: VecDeque<Sym>,
}

pub struct SstEnc {
    pub cfg: SstCfg,
    mode: Mode,
    q: VecDeque<Cycle>,
    lane: [LaneTx; 4],
    bs_count: u64,
    /// ENHANCED_FRAME_EN as the link configuration set it (true until told otherwise).
    enhanced: bool,
    /// Next line of the frame (0..vtotal) or of the field when interlaced, and the field (0 top, 1 bottom).
    y: usize,
    fld: usize,
    pub frames: u64,
    tps_idx: usize,
    /// Cycles since the mode started (for faults).
    pub n: u64,
    fault_done: bool,
    next_mode: Option<Mode>,
}

impl SstEnc {
    pub fn new(cfg: SstCfg) -> SstEnc {
        let lane = std::array::from_fn(|l| LaneTx { scr: Scr8::default(), hist: [Sym::d(0); 3], delay: std::iter::repeat_n(Sym::d(0), cfg.skew * l).collect() });
        SstEnc { cfg, mode: Mode::Off, q: VecDeque::new(), lane, bs_count: 0, enhanced: true, y: 0, fld: 0, frames: 0, tps_idx: 0, n: 0, fault_done: false, next_mode: None }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    fn enhanced_now(&self) -> bool {
        match self.cfg.framing {
            Framing::Follow => self.enhanced,
            Framing::Default => false,
            Framing::Enhanced => true,
        }
    }

    /// ENHANCED_FRAME_EN of the link configuration (DPCD 00101h bit 7).
    pub fn set_enhanced(&mut self, e: bool) {
        self.enhanced = e;
    }

    pub fn set_mode(&mut self, m: Mode) {
        if m == self.mode {
            return;
        }
        if self.cfg.fault == MlFault::KeepTps && m == Mode::Idle {
            return;
        }
        // video waits for the end of the idle period (no overlap of BS sequences, DP2 2.2.1.2)
        if m == Mode::Video && self.mode == Mode::Idle && !self.q.is_empty() {
            self.next_mode = Some(m);
            return;
        }
        self.apply_mode(m);
    }

    fn apply_mode(&mut self, m: Mode) {
        // the BS sequence count (SR every 512th) restarts with a training; the scrambler only restarts with an SR sequence
        if matches!(self.mode, Mode::Tps(_) | Mode::Off) || matches!(m, Mode::Tps(_)) {
            self.bs_count = 0;
        }
        self.mode = m;
        self.next_mode = None;
        self.q.clear();
        self.tps_idx = 0;
        self.y = self.cfg.video.vh as usize;
        // an interlaced stream starts in the blanking that ends a frame (after the bottom field), which carries the MSA packet
        self.fld = usize::from(self.cfg.interlace != 0);
        self.fault_done = false;
        self.n = 0;
    }

    fn dummy(&mut self) -> Sym {
        Sym::d(0)
    }

    fn all(s: Sym) -> Cycle {
        [s; 4]
    }

    fn bs_seq(&mut self, out: &mut Vec<Cycle>) {
        let n = self.bs_count;
        let sr = match self.cfg.fault {
            MlFault::NoFirstSr => n > 0 && n.is_multiple_of(512),
            MlFault::EarlySr => n.is_multiple_of(100),
            _ => n.is_multiple_of(self.cfg.sr_period),
        };
        self.bs_count += 1;
        let a = Sym::k(if sr { SR } else { BS });
        let f = Sym::k(BF);
        out.push(Self::all(a));
        if !self.enhanced_now() {
            // the default framing mode: BS and SR are single symbols (DP 1.1 Table 2-1)
            return;
        }
        out.push(Self::all(f));
        if self.cfg.fault == MlFault::BsSeq && !self.fault_done && self.bs_count == 2 {
            self.fault_done = true;
            out.push(Self::all(a));
        } else {
            out.push(Self::all(f));
        }
        out.push(Self::all(a));
    }

    fn vbid(&mut self, out: &mut Vec<Cycle>, video: bool, vblank: bool) {
        let mut b = u8::from(vblank) | if video { 0 } else { 8 | 1 };
        if self.cfg.fault == MlFault::VbidReserved && !self.fault_done && self.bs_count >= 2 {
            self.fault_done = true;
            b |= 0x80;
        }
        if self.cfg.fault == MlFault::VbFlag && video && !vblank && self.y == 2 && !self.fault_done {
            self.fault_done = true;
            b |= 1;
        }
        if video && self.cfg.interlace != 0 {
            // Interlace_Flag set in every line; FieldID_Flag changes at the VB-ID of the last active line of a field (to 0 after the top field's, to 1 after the bottom field's)
            b |= 4;
            let last = self.y + 1 >= self.cfg.video.vh as usize;
            let mut fid = if last { self.fld } else { 1 - self.fld };
            if self.cfg.fault == MlFault::FieldIdStuck {
                fid = 1;
            }
            b |= (fid as u8) << 1;
            if self.cfg.fault == MlFault::IlaceFlagDrop && !self.fault_done && self.fld == 0 && self.y == 1 {
                self.fault_done = true;
                b &= !4;
            }
        }
        if video && self.cfg.interlace == 0 && self.cfg.fault == MlFault::ProgFieldId && !self.fault_done && self.y == 2 {
            self.fault_done = true;
            b |= 2;
        }
        let mv = if video { self.cfg.video.mvid as u8 } else { 0 };
        let reps = if self.cfg.fault == MlFault::VbidOnce && self.cfg.lanes == 1 && self.bs_count == 2 { 1 } else { 4 / self.cfg.lanes };
        for _ in 0..reps {
            out.push(Self::all(Sym::d(b)));
            out.push(Self::all(Sym::d(mv)));
            out.push(Self::all(Sym::d(0)));
        }
    }

    /// The cycles of the active part of a line (BE, data in TUs, up to but excluding the BS sequence); `y` selects the pixels, `None` only measures the length.
    fn active_part(&mut self, y: Option<usize>) -> Vec<Cycle> {
        let lanes = self.cfg.lanes;
        let hw = usize::from(self.cfg.video.hw);
        let mut out = vec![Self::all(Sym::k(BE))];
        let per = hw.div_ceil(lanes) * BPP;
        let mut bytes: Vec<[u8; 4]> = Vec::with_capacity(per);
        let skip = if self.cfg.fault == MlFault::ShortLine && y.is_some() { 1 } else { 0 };
        for i in 0..per {
            let (px, c) = (i / BPP, i % BPP);
            let mut e = [0u8; 4];
            for (l, slot) in e.iter_mut().enumerate().take(lanes) {
                let x = px * lanes + l;
                if x < hw && i + skip * BPP < per + BPP * 99 {
                    *slot = y.map_or(0, |y| pixel(x, y)[c]);
                }
            }
            bytes.push(e);
        }
        if skip == 1 && !bytes.is_empty() {
            // a missing pixel: the data ends one pixel early (three symbols fewer)
            bytes.truncate(per - BPP);
        }
        let (tu, valid) = if self.cfg.fault == MlFault::BigTu && !self.fault_done && y.is_some() {
            self.fault_done = true;
            (70, 20)
        } else {
            (self.cfg.tu, self.cfg.valid)
        };
        let mut i = 0;
        while i < bytes.len() {
            let rest = bytes.len() - i;
            let take = rest.min(valid);
            for b in &bytes[i..i + take] {
                out.push([Sym::d(b[0]), Sym::d(b[1]), Sym::d(b[2]), Sym::d(b[3])]);
            }
            i += take;
            if i < bytes.len() || (self.cfg.fault == MlFault::StuffLastTu && y.is_some()) {
                let stuff = tu - take;
                if stuff == 0 {
                    // a transfer unit of valid symbols only: no stuffing (the link is fully subscribed)
                } else if stuff == 1 {
                    out.push(Self::all(Sym::k(FE)));
                } else {
                    out.push(Self::all(Sym::k(FS)));
                    for _ in 0..stuff - 2 {
                        out.push(Self::all(Sym::d(0)));
                    }
                    out.push(Self::all(Sym::k(FE)));
                }
            }
        }
        out
    }

    fn line(&mut self, y: usize) {
        let v = self.cfg.video;
        let active = y < v.vh as usize;
        let ap_len = self.active_part(None).len();
        let mut out: Vec<Cycle> = Vec::new();
        let lp = ap_len + 4 + 3 * (4 / self.cfg.lanes) + self.cfg.hblank;
        if active {
            let row = if self.cfg.interlace != 0 { 2 * y + self.fld } else { y };
            out.extend(self.active_part(Some(row)));
        } else {
            for _ in 0..ap_len {
                let d = self.dummy();
                out.push(Self::all(d));
            }
            if self.cfg.fault == MlFault::BlankBe && !self.fault_done && y == v.vh as usize + 1 {
                self.fault_done = true;
                out[0] = Self::all(Sym::k(BE));
            }
        }
        if self.cfg.fault == MlFault::ReservedK && !self.fault_done && !active {
            self.fault_done = true;
            out[1] = Self::all(Sym::k(K28_4));
        }
        if self.cfg.fault == MlFault::LaneMismatch && !self.fault_done && active && y == 1 {
            self.fault_done = true;
            out[0][1] = Sym::d(0x11);
        }
        if self.cfg.fault == MlFault::DummyNonZero && !self.fault_done && !active && y == v.vh as usize + 1 {
            self.fault_done = true;
            out[2] = Self::all(Sym::d(0x5a));
        }
        self.bs_seq(&mut out);
        // VerticalBlanking: set at the end of the last active line and during the blanking
        let vblank = y + 1 >= v.vh as usize;
        self.vbid(&mut out, true, vblank);
        if !active && y == v.vh as usize && self.cfg.fault != MlFault::NoMsa && (self.cfg.interlace == 0 || self.fld == 1) {
            let mut vm = v;
            if self.cfg.fault == MlFault::IlaceStereo {
                vm.misc1 |= 2;
            }
            let mut m = msa_lane_syms(&vm, self.cfg.lanes);
            if self.cfg.fault == MlFault::MsaShort {
                // one row of the packet missing: drop the symbol before the SE on every lane
                for l in &mut m {
                    let n = l.len();
                    l.remove(n - 2);
                }
            }
            if self.cfg.fault == MlFault::MsaWrongWidth {
                let mut v2 = v;
                v2.hw += 8;
                m = msa_lane_syms(&v2, self.cfg.lanes);
            }
            let n = m[0].len();
            for i in 0..n {
                let mut c = [Sym::default(); 4];
                for (l, ml) in m.iter().enumerate() {
                    c[l] = ml[i];
                }
                out.push(c);
            }
        }
        if self.cfg.fault == MlFault::SsNoSe && !self.fault_done && !active && y == v.vh as usize + 1 {
            self.fault_done = true;
            out.push(Self::all(Sym::k(SS)));
        }
        while out.len() < lp {
            let d = self.dummy();
            out.push(Self::all(d));
        }
        self.q.extend(out);
    }

    fn refill(&mut self) {
        if let Some(m) = self.next_mode.take() {
            self.apply_mode(m);
        }
        match self.mode {
            Mode::Off => self.q.push_back(Self::all(Sym::d(0))),
            Mode::Tps(p) => {
                let sym = tps_period(if self.cfg.fault == MlFault::WrongPattern && p == 3 { 2 } else { p });
                for s in sym {
                    self.q.push_back(Self::all(s));
                }
            }
            Mode::Idle => {
                let mut out = Vec::new();
                self.bs_seq(&mut out);
                self.vbid(&mut out, false, true);
                let period = if self.cfg.fault == MlFault::IdleSpacing { 4096 } else { self.cfg.idle_period };
                while out.len() < period {
                    out.push(Self::all(Sym::d(0)));
                }
                self.q.extend(out);
            }
            Mode::Video => {
                let y = self.y;
                self.line(y);
                self.y += 1;
                // lines of this frame, or of this field: the top field has Vertical Total lines, the bottom field one more when the frame has an odd number of lines
                let mut n = self.cfg.video.vtotal as usize;
                if self.cfg.interlace == 1 && self.fld == 1 {
                    n += 1;
                }
                if self.cfg.fault == MlFault::FieldLinesLong && self.cfg.interlace != 0 && self.fld == 1 {
                    n += 1;
                }
                if self.cfg.interlace != 0 {
                    n = (n as i32 + self.cfg.field_extra[self.fld]).max(1) as usize;
                }
                if self.y >= n {
                    self.y = 0;
                    if self.cfg.interlace != 0 {
                        self.fld = 1 - self.fld;
                        if self.fld == 0 {
                            self.frames += 1;
                        }
                    } else {
                        self.frames += 1;
                    }
                }
            }
        }
    }

    /// The next symbol cycle on the lanes (index = lane).
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> [Sym; 4] {
        if self.q.is_empty() {
            self.refill();
        }
        let c = self.q.pop_front().unwrap();
        self.n += 1;
        let scr_on = !matches!(self.mode, Mode::Tps(1..=3)) && self.mode != Mode::Off;
        let enhanced = self.enhanced_now();
        let mut out = [Sym::default(); 4];
        for (l, o) in out.iter_mut().enumerate().take(self.cfg.lanes) {
            let lt = &mut self.lane[l];
            let s = c[l];
            // the scrambler advances on every symbol; K symbols are not scrambled
            let sc = if scr_on { lt.scr.step(s, true) } else { s };
            let first = lt.hist[0];
            lt.hist = [lt.hist[1], lt.hist[2], s];
            // the last symbol of an SR sequence (a K28.0 whose symbol three earlier was a K28.0) resets the scrambler
            // (in the default framing mode the SR is a single symbol and resets at once)
            if scr_on && s == Sym::k(SR) && (!enhanced || first == Sym::k(SR)) {
                lt.scr.reset();
            }
            lt.delay.push_back(sc);
            *o = lt.delay.pop_front().unwrap();
        }
        out
    }
}
