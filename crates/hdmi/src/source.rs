// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A complete HDMI (or DVI) source at the TMDS-character level: a raster generator that emits one `[Ch; 3]` per TMDS clock with control periods, preambles,
//! video guard bands and pixels (24 / 30 / 36 / 48 bit packing, pixel repetition), data islands carrying the General Control packet, AVI / Audio / Vendor
//! InfoFrames, Audio Clock Regeneration packets and audio sample packets. With `hdmi = false` it is a DVI 1.0 source: RGB, no guard bands, no islands (C.2).
//!
//! Layout of a frame ("defined here"): each line is `hactive` active pixels followed by front porch, sync and back porch; each frame `vactive` active lines then
//! front porch, sync and back porch lines. VSYNC changes at the start of a line. One data island per blanking segment, starting 12 characters into the segment
//! (an 8-character preamble ends the 12-character control run). The frame's InfoFrames and General Control packet go into the first island of the VSYNC line.

use crate::deepcolor::{self, Depth};
use crate::infoframe::{AudioIf, Avi, Vsi};
use crate::packet::{AudioSub, Packet};
use crate::stream::{Stream, Triple};
use crate::tmds::{self, VideoEnc};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raster {
    pub hactive: u32,
    pub hfront: u32,
    pub hsync: u32,
    pub hback: u32,
    pub vactive: u32,
    pub vfront: u32,
    pub vsync: u32,
    pub vback: u32,
    /// Sync polarity: true = active high.
    pub hpol: bool,
    pub vpol: bool,
}

impl Raster {
    /// The small raster of the end-to-end tests (VIC 0, defined here): 32 x 8 active, 112 x 16 total, negative sync.
    pub const fn tiny() -> Raster {
        Raster { hactive: 32, hfront: 16, hsync: 16, hback: 48, vactive: 8, vfront: 2, vsync: 2, vback: 4, hpol: false, vpol: false }
    }
    /// 640x480p at 59.94 / 60 Hz (the format every Sink must support, 6.2.1; the timing numbers are CEA-861-D's, which is not in the HDMI text: defined here).
    pub const fn vga() -> Raster {
        Raster { hactive: 640, hfront: 16, hsync: 96, hback: 48, vactive: 480, vfront: 10, vsync: 2, vback: 33, hpol: false, vpol: false }
    }
    pub fn htotal(&self) -> u32 {
        self.hactive + self.hfront + self.hsync + self.hback
    }
    pub fn vtotal(&self) -> u32 {
        self.vactive + self.vfront + self.vsync + self.vback
    }
    pub fn hs_level(&self, x: u32) -> bool {
        let act = x >= self.hactive + self.hfront && x < self.hactive + self.hfront + self.hsync;
        if act { self.hpol } else { !self.hpol }
    }
    pub fn vs_level(&self, y: u32) -> bool {
        let act = y >= self.vactive + self.vfront && y < self.vactive + self.vfront + self.vsync;
        if act { self.vpol } else { !self.vpol }
    }
}

/// The IEC 60958 sampling frequency bits 24..27 of the channel status (Table 7-4), as `[b24, b25, b26, b27]`.
pub fn fs_code(fs_hz: u32) -> Option<[bool; 4]> {
    let c = match fs_hz {
        32000 => [1, 1, 0, 0],
        44100 => [0, 0, 0, 0],
        88200 => [0, 0, 0, 1],
        176400 => [0, 0, 1, 1],
        48000 => [0, 1, 0, 0],
        96000 => [0, 1, 0, 1],
        192000 => [0, 1, 1, 1],
        768000 => [1, 0, 0, 1],
        _ => return None,
    };
    Some(c.map(|b| b == 1))
}

/// The sample rate of a Table 7-4 channel status code `[b24, b25, b26, b27]`.
pub fn fs_of_code(c: [bool; 4]) -> Option<u32> {
    [32000, 44100, 88200, 176400, 48000, 96000, 192000, 768000].into_iter().find(|&f| fs_code(f) == Some(c))
}

/// Consumer-format channel status block (192 bits) of a 2-channel L-PCM stream at `fs_hz` (IEC 60958-3 layout, defined here: only bits 24..27 are
/// constrained by HDMI).
pub fn channel_status(fs_hz: u32) -> [bool; 192] {
    let mut cs = [false; 192];
    if let Some(c) = fs_code(fs_hz) {
        cs[24..28].copy_from_slice(&c);
    }
    cs
}

#[derive(Clone, Copy, Debug)]
pub struct AudioCfg {
    pub fs_hz: u32,
    pub n: u32,
    /// The audio words for sample number `i`: `(left, right)`, 24 bits each.
    pub sample: fn(u64) -> (u32, u32),
}

pub fn default_sample(i: u64) -> (u32, u32) {
    (((i.wrapping_mul(0x9E37) ^ 0x123456) & 0xFF_FFFF) as u32, ((i.wrapping_mul(0x51ED) ^ 0xABCDEF) & 0xFF_FFFF) as u32)
}

/// The pixel components `[ch0 (B), ch1 (G), ch2 (R)]` at logical pixel `x`, line `y`, frame `frame` (masked to the colour depth by the packer).
pub fn default_pixel(x: u32, y: u32, frame: u32) -> [u16; 3] {
    [(x.wrapping_mul(7) ^ y.wrapping_mul(13) ^ frame) as u16, x.wrapping_add(y.wrapping_mul(5)).wrapping_add(frame.wrapping_mul(3)) as u16, (x ^ (y << 3) ^ (frame << 5)) as u16]
}

/// The Source Product Descriptor InfoFrame of the reference source (HB0 0x83, version 1, length 25; the layout vendor name 8 bytes, product description 16 bytes, source device
/// information 1 byte is CEA-861-D's, not HDMI's: defined here, together with the text: vendor `CARCMODL`, product `HDMI-SV-REF-SRC`, device information 09h "PC general").
pub fn default_spd() -> Packet {
    let mut d = [0u8; 25];
    d[..8].copy_from_slice(b"CARCMODL");
    d[8..23].copy_from_slice(b"HDMI-SV-REF-SRC");
    d[24] = 9;
    Packet::infoframe(crate::packet::ty::IF_SPD, 1, &d)
}

/// The MPEG Source InfoFrame of the reference source (HB0 0x85, version 1, length 10): PB1..PB4 the MPEG bit rate in Hz (big endian: 20 Mbit/s), PB5 = MF1 MF0 (bits 1:0) = 01b
/// (I picture) and FR (bit 4) = 1. The body layout is CEA-861-D's, not HDMI's (Table 5-8 only has the type 85h): defined here.
pub fn default_mpeg() -> Packet {
    let mut d = [0u8; 10];
    d[..4].copy_from_slice(&20_000_000u32.to_be_bytes());
    d[4] = 0x11;
    Packet::infoframe(crate::packet::ty::IF_MPEG, 1, &d)
}

/// The Audio Content Protection packet of the reference source: ACP_Type 2 (DVD-Audio, 9.3.5, Table 9-1): PB0 = 1 (generation), PB1 = Copy_Permission 01b, Copy_Number 010b, Quality
/// 01b, Transaction 0 (defined here), the rest reserved zero.
pub fn default_acp() -> Packet {
    let mut b = [0u8; 28];
    b[0] = 1;
    b[1] = 1 << 6 | 2 << 3 | 1 << 1;
    Packet::acp(2, &b)
}

/// The ISRC1 and ISRC2 packets of the reference source (8.8): UPC_EAN_ISRC_0..31 = `3 i + 1` (defined here), fields 16..31 carry effective data so ISRC_Cont is set; ISRC_Valid,
/// ISRC_Status 010b (the bulk of a track).
pub fn default_isrc() -> (Packet, Packet) {
    let a: [u8; 16] = std::array::from_fn(|i| (3 * i + 1) as u8);
    let b: [u8; 16] = std::array::from_fn(|i| (3 * (i + 16) + 1) as u8);
    (Packet::isrc1(true, true, 2, &a), Packet::isrc2(&b))
}

/// The Gamut Metadata packet of the reference source (defined here): profile P0, Affected_Gamut_Seq_Num = Current_Gamut_Seq_Num = 1, Packet_Seq = 3 (5.3.12), body bytes `5 i + 3`.
pub fn default_gamut() -> Packet {
    let body: Vec<u8> = (0..28u32).map(|i| (i * 5 + 3) as u8).collect();
    Packet::gamut(false, false, 0, 1, 3, 1, &body)
}

/// The three channel bytes of pixel `(x, y)` of frame `frame` in YCbCr 4:2:2 (6.5.4, Figure 6-2; the 12-bit Y and C values are `default_pixel`'s G and R components, defined here).
pub fn default_pixel_422(x: u32, y: u32, frame: u32) -> [u16; 3] {
    let p = default_pixel(x, y, frame);
    let c = deepcolor::ycbcr422_channels(p[1] & 0xFFF, p[2] & 0xFFF);
    [u16::from(c[0]), u16::from(c[1]), u16::from(c[2])]
}

#[derive(Clone, Copy, Debug)]
pub struct SourceCfg {
    pub raster: Raster,
    pub depth: Depth,
    /// Pixel repetition count (AVI PR): every pixel is sent `pr + 1` times.
    pub pr: u8,
    /// Fault injection: the PR value the AVI InfoFrame carries instead of `pr`.
    pub avi_pr: Option<u8>,
    /// false: a DVI source (no guard bands, no islands).
    pub hdmi: bool,
    pub tmds_hz: u64,
    pub avi: Option<Avi>,
    pub audio_if: Option<AudioIf>,
    pub vsi: Option<Vsi>,
    /// A Source Product Descriptor InfoFrame (type 0x83) and a Gamut Metadata packet sent once per frame after the Vendor Specific InfoFrame.
    pub spd: Option<Packet>,
    pub gamut: Option<Packet>,
    /// An MPEG Source InfoFrame, an ACP packet and an ISRC1 + ISRC2 pair, once per frame after the Gamut Metadata packet.
    pub mpeg: Option<Packet>,
    pub acp: Option<Packet>,
    pub isrc: Option<(Packet, Packet)>,
    /// Send a General Control packet each frame (CD / PP / Default_Phase when `depth` is not 24 bit; with 24 bit CD = 4 only if `gcp_cd24`).
    pub gcp: bool,
    pub gcp_cd24: bool,
    pub audio: Option<AudioCfg>,
    pub pixel: fn(u32, u32, u32) -> [u16; 3],
}

impl SourceCfg {
    pub fn new(raster: Raster) -> SourceCfg {
        SourceCfg {
            raster,
            depth: Depth::D24,
            pr: 0,
            avi_pr: None,
            hdmi: true,
            tmds_hz: 25_200_000,
            avi: Some(Avi::default()),
            audio_if: None,
            vsi: None,
            spd: None,
            gamut: None,
            mpeg: None,
            acp: None,
            isrc: None,
            gcp: false,
            gcp_cd24: false,
            audio: None,
            pixel: default_pixel,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub frames: u64,
    pub islands: u64,
    pub packets: u64,
    pub audio_packets: u64,
    pub audio_samples: u64,
    pub acr_packets: u64,
    pub infoframes: u64,
    pub video_lines: u64,
}

pub struct Source {
    cfg: SourceCfg,
    buf: Vec<Triple>,
    pos: usize,
    frame: u32,
    samp_acc: u64,
    samp_n: u64,
    samp_pending: VecDeque<u64>,
    aclk_acc: u64,
    acycles: u32,
    since_acr: u32,
    acr_q: VecDeque<(u32, u32)>,
    cs: [bool; 192],
    pub stats: Stats,
}

impl Source {
    pub fn new(cfg: SourceCfg) -> Source {
        let r = &cfg.raster;
        let p = cfg.depth.pixels() as u32;
        for v in [r.hactive, r.hfront, r.hsync, r.hback] {
            assert!(v % p == 0, "every horizontal count must be a multiple of the pixel group ({p})");
        }
        if !cfg.hdmi {
            assert!(cfg.depth == Depth::D24 && cfg.audio.is_none(), "a DVI source is RGB 24 bit without audio (C.2)");
        }
        let cs = cfg.audio.map(|a| channel_status(a.fs_hz)).unwrap_or([false; 192]);
        Source {
            cfg,
            buf: Vec::new(),
            pos: 0,
            frame: 0,
            samp_acc: 0,
            samp_n: 0,
            samp_pending: VecDeque::new(),
            aclk_acc: 0,
            acycles: 0,
            since_acr: 0,
            acr_q: VecDeque::new(),
            cs,
            stats: Stats::default(),
        }
    }

    pub fn cfg(&self) -> &SourceCfg {
        &self.cfg
    }

    /// Change the configuration between frames (fault injection and mode changes in tests).
    pub fn cfg_mut(&mut self) -> &mut SourceCfg {
        &mut self.cfg
    }

    /// Characters per line and per frame.
    pub fn line_chars(&self) -> usize {
        let d = self.cfg.depth;
        self.cfg.raster.htotal() as usize / d.pixels() * d.fragments()
    }

    pub fn frame_chars(&self) -> usize {
        self.line_chars() * self.cfg.raster.vtotal() as usize
    }

    /// The next TMDS clock's characters.
    pub fn next_chars(&mut self) -> Triple {
        if self.pos >= self.buf.len() {
            self.render_frame();
        }
        let t = self.buf[self.pos];
        self.pos += 1;
        t
    }

    /// Render and return one whole frame of characters.
    pub fn next_frame(&mut self) -> Vec<Triple> {
        self.render_frame();
        self.pos = self.buf.len();
        self.buf.clone()
    }

    fn advance(&mut self, d: usize) {
        let Some(a) = self.cfg.audio else {
            return;
        };
        let hz = self.cfg.tmds_hz;
        for _ in 0..d {
            self.samp_acc += a.fs_hz as u64;
            if self.samp_acc >= hz {
                self.samp_acc -= hz;
                self.samp_pending.push_back(self.samp_n);
                self.samp_n += 1;
            }
            self.aclk_acc += 128 * a.fs_hz as u64;
            self.since_acr += 1;
            if self.aclk_acc >= hz {
                self.aclk_acc -= hz;
                self.acycles += 1;
                if self.acycles == a.n {
                    self.acycles = 0;
                    self.acr_q.push_back((a.n, self.since_acr));
                    self.since_acr = 0;
                }
            }
        }
    }

    fn audio_packet(&mut self, a: AudioCfg) -> Packet {
        let mut subs = [AudioSub::default(); 4];
        let mut b = 0u8;
        let mut n = 0;
        while n < 4 {
            let Some(i) = self.samp_pending.pop_front() else {
                break;
            };
            let (l, r) = (a.sample)(i);
            let f = (i % 192) as usize;
            subs[n] = AudioSub { l, r, cl: self.cs[f], cr: self.cs[f], ..Default::default() };
            if f == 0 {
                b |= 1 << n;
            }
            n += 1;
            self.stats.audio_samples += 1;
        }
        let present = ((1u16 << n) - 1) as u8;
        Packet::audio_sample(false, present, 0, b, &subs)
    }

    /// Up to `cap` packets for an island: frame packets first (when `frame_pk` is given), then ACR, then audio samples.
    fn take_packets(&mut self, cap: usize, frame_pk: Option<&mut VecDeque<Packet>>) -> Vec<Packet> {
        let mut out = Vec::new();
        let mut frame_pk = frame_pk;
        while out.len() < cap {
            if let Some(p) = frame_pk.as_mut().and_then(|q| q.pop_front()) {
                self.stats.infoframes += u64::from(p.hb[0] & 0x80 != 0);
                out.push(p);
            } else if let Some((n, cts)) = self.acr_q.pop_front() {
                self.stats.acr_packets += 1;
                out.push(Packet::acr(n, cts));
            } else if !self.samp_pending.is_empty() {
                let a = self.cfg.audio.expect("audio samples without an audio config");
                self.stats.audio_packets += 1;
                out.push(self.audio_packet(a));
            } else {
                break;
            }
        }
        out
    }

    fn frame_packets(&self) -> VecDeque<Packet> {
        let c = &self.cfg;
        let mut q = VecDeque::new();
        if c.gcp {
            let d = c.depth;
            let (cd, pp, dp) = if d == Depth::D24 { (if c.gcp_cd24 { 4 } else { 0 }, 0, false) } else { (d.cd(), d.pp_of_phase(d.last_phase()).unwrap_or(0), true) };
            q.push_back(Packet::gcp(false, false, cd, pp, dp));
        }
        if let Some(a) = c.avi {
            q.push_back(Avi { pr: c.avi_pr.unwrap_or(c.pr), ..a }.to_packet());
        }
        if let Some(a) = c.audio_if {
            q.push_back(a.to_packet());
        }
        if let Some(v) = c.vsi {
            q.push_back(v.to_packet());
        }
        if let Some(p) = c.spd {
            q.push_back(p);
        }
        if let Some(p) = c.gamut {
            q.push_back(p);
        }
        if let Some(p) = c.mpeg {
            q.push_back(p);
        }
        if let Some(p) = c.acp {
            q.push_back(p);
        }
        if let Some((a, b)) = c.isrc {
            q.push_back(a);
            q.push_back(b);
        }
        q
    }

    /// The sync levels carried by character `cx` of line `y`'s character index space (blanking only).
    fn blank_sync(&self, y: u32, cx: u32) -> (bool, bool) {
        let d = self.cfg.depth;
        let (l, p) = (d.fragments() as u32, d.pixels() as u32);
        let group = cx / l;
        let phase = (cx % l) as usize;
        let px: Vec<(bool, bool)> = (0..p).map(|i| (self.cfg.raster.hs_level(group * p + i), self.cfg.raster.vs_level(y))).collect();
        deepcolor::sync_fragment(d, phase, &px)
    }

    fn emit_video_line(&mut self, s: &mut Stream, y: u32) {
        let d = self.cfg.depth;
        let p = d.pixels() as u32;
        let rep = self.cfg.pr as u32 + 1;
        let mut enc = [VideoEnc::new(); 3];
        for g in 0..self.cfg.raster.hactive / p {
            let mut comps: [Vec<u16>; 3] = [vec![], vec![], vec![]];
            for i in 0..p {
                let px = (self.cfg.pixel)((g * p + i) / rep, y, self.frame);
                for c in 0..3 {
                    comps[c].push(px[c]);
                }
            }
            let frags: Vec<Vec<u8>> = comps.iter().map(|c| deepcolor::pack_group(d, c)).collect();
            for (f0, (f1, f2)) in frags[0].iter().zip(frags[1].iter().zip(frags[2].iter())) {
                s.v.push([enc[0].encode(*f0), enc[1].encode(*f1), enc[2].encode(*f2)]);
            }
        }
        self.stats.video_lines += 1;
    }

    fn render_frame(&mut self) {
        let r = self.cfg.raster;
        let d = self.cfg.depth;
        let (l, p) = (d.fragments() as u32, d.pixels() as u32);
        let hchars = r.htotal() / p * l;
        let achars = r.hactive / p * l;
        let hdmi = self.cfg.hdmi;
        let mut s = Stream::new();
        if self.frame == 0 {
            // prologue: the end of a blanking interval that the first line of video follows
            s.control(12, 0, r.hs_level(0), r.vs_level(r.vtotal() - 1));
            if hdmi {
                s.preamble(false, r.hs_level(0), r.vs_level(r.vtotal() - 1));
                s.video_guard();
            }
        }
        let mut frame_pk = if hdmi { self.frame_packets() } else { VecDeque::new() };
        let vs_line = r.vactive + r.vfront;
        for y in 0..r.vtotal() {
            let active = y < r.vactive;
            let next_active = (y + 1) % r.vtotal() < r.vactive;
            if active {
                self.emit_video_line(&mut s, y);
                self.advance(achars as usize);
            }
            let (seg0, seg_len) = if active { (achars, hchars - achars) } else { (0, hchars) };
            let video_tail = hdmi && next_active;
            let mut c = 0u32;
            while c < seg_len {
                if hdmi && c == 4 {
                    // an island: 8 preamble + 2 guard + 32 n + 2 guard; the control run before the next period must keep 12 characters (8 are its preamble)
                    let after = if video_tail { 30 } else { 16 };
                    let cap = if seg_len >= after { ((seg_len - after) / 32).min(18) as usize } else { 0 };
                    let pk = if cap > 0 { self.take_packets(cap, if y == vs_line { Some(&mut frame_pk) } else { None }) } else { Vec::new() };
                    if !pk.is_empty() {
                        for k in 0..8 {
                            let (hs, vs) = self.blank_sync(y, seg0 + c + k);
                            s.control(1, tmds::CTL_ISLAND, hs, vs);
                        }
                        let base = seg0 + c + 8;
                        let sy = |i: usize| self.blank_sync(y, base + i as u32);
                        let syncs: Vec<(bool, bool)> = (0..36 + 32 * (pk.len() - 1)).map(sy).collect();
                        s.island_sync(&pk, |i| syncs[i]);
                        self.stats.islands += 1;
                        self.stats.packets += pk.len() as u64;
                        let used = 8 + 2 + 32 * pk.len() as u32 + 2;
                        c += used;
                        self.advance(used as usize);
                        continue;
                    }
                }
                let (hs, vs) = self.blank_sync(y, seg0 + c);
                if video_tail && c >= seg_len - 10 {
                    if c < seg_len - 2 {
                        s.control(1, tmds::CTL_VIDEO, hs, vs);
                    } else {
                        s.video_guard_one();
                    }
                } else {
                    s.control(1, 0, hs, vs);
                }
                c += 1;
                self.advance(1);
            }
        }
        self.stats.frames += 1;
        self.frame += 1;
        self.buf = s.v;
        self.pos = 0;
        debug_assert_eq!(self.buf.len(), self.frame_chars() + if self.frame == 1 { 12 + if hdmi { 10 } else { 0 } } else { 0 });
    }
}
