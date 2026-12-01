// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A complete HDMI / DVI sink at the TMDS-character level: it decodes every clock's `[Ch; 3]` with the period tracker, collects frames (pixel components
//! per line, unpacked from the current colour depth), InfoFrames, AVMUTE, the audio clock regeneration values, audio samples and the HDMI / DVI mode. It
//! does not judge the stream (that is [`crate::checker::Checker`]); it counts what it could not decode.

use crate::deepcolor::{self, Depth};
use crate::infoframe::{AudioIf, Avi, Vsi};
use crate::link::{Ev, Fault, Rx};
use crate::packet::{AudioSub, Kind, Raw};
use crate::stream::Triple;

/// One received frame: lines of pixels, each pixel `[ch0 (B), ch1 (G), ch2 (R)]` components.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub lines: Vec<Vec<[u16; 3]>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub packets: u64,
    pub islands: u64,
    pub video_periods: u64,
    pub bch_errors: u64,
    pub faults: u64,
    pub null: u64,
    pub acr: u64,
    pub audio: u64,
    pub gcp: u64,
    pub infoframes: u64,
    pub other: u64,
}

pub struct Sink {
    rx: Rx,
    pub vs_active_high: bool,
    /// Set by the first guard band or data island (C.3: a sink assumes a DVI source until it sees one).
    pub hdmi_mode: bool,
    pub frames: Vec<Frame>,
    cur: Frame,
    line: Vec<[u8; 3]>,
    last_vs: Option<bool>,
    depth: Depth,
    pub avi: Option<Avi>,
    pub audio_if: Option<AudioIf>,
    pub vsi: Option<Vsi>,
    pub avmute: bool,
    pub gcp_cd: u8,
    pub acr: Vec<(u32, u32)>,
    /// Audio samples `(left, right)` (24 bit each) in order.
    pub audio: Vec<(u32, u32)>,
    /// Channel status left bits of the sample stream in order of arrival (block start marked by `cs_blocks`).
    pub cs_bits: Vec<bool>,
    cs_idx: Option<usize>,
    cs_cur: [bool; 192],
    /// Channel status blocks completed (192 bits each).
    pub cs_blocks: Vec<[bool; 192]>,
    pub counts: Counts,
    pub infoframes: Vec<crate::packet::Packet>,
    /// Gamut Metadata packets received (BCH correct), in order.
    pub gamut: Vec<crate::packet::Packet>,
    /// Audio Content Protection and ISRC1 / ISRC2 packets received (BCH correct), in order.
    pub acp: Vec<crate::packet::Packet>,
    pub isrc: Vec<crate::packet::Packet>,
}

impl Default for Sink {
    fn default() -> Sink {
        Sink::new()
    }
}

impl Sink {
    pub fn new() -> Sink {
        Sink {
            rx: Rx::new(),
            vs_active_high: false,
            hdmi_mode: false,
            frames: Vec::new(),
            cur: Frame::default(),
            line: Vec::new(),
            last_vs: None,
            depth: Depth::D24,
            avi: None,
            audio_if: None,
            vsi: None,
            avmute: false,
            gcp_cd: 0,
            acr: Vec::new(),
            audio: Vec::new(),
            cs_bits: Vec::new(),
            cs_idx: None,
            cs_cur: [false; 192],
            cs_blocks: Vec::new(),
            counts: Counts::default(),
            infoframes: Vec::new(),
            gamut: Vec::new(),
            acp: Vec::new(),
            isrc: Vec::new(),
        }
    }

    pub fn depth(&self) -> Depth {
        self.depth
    }

    /// Frames completed so far (a frame completes at the next VSYNC active edge).
    pub fn frames_done(&self) -> usize {
        self.frames.len()
    }

    pub fn step(&mut self, t: Triple) {
        self.rx.step(t);
        let evs = std::mem::take(&mut self.rx.out);
        for e in &evs {
            self.event(e);
        }
        self.rx.out = evs;
    }

    fn event(&mut self, e: &Ev) {
        match e {
            Ev::Control { vs, .. } => self.on_vs(*vs),
            Ev::ControlEnd { island, .. } => {
                if *island {
                    self.hdmi_mode = true;
                }
            }
            Ev::VideoGuardEnd => self.hdmi_mode = true,
            Ev::Pixel(p) => self.line.push(*p),
            Ev::VideoEnd { .. } => self.end_line(),
            Ev::Packet { raw, vs, first_vs, .. } => {
                self.on_vs(*first_vs);
                self.on_vs(*vs);
                self.packet(raw);
            }
            Ev::IslandEnd { .. } => self.counts.islands += 1,
            Ev::IslandGuardEnd => {}
            Ev::Fault(f) => {
                if !matches!(f, Fault::VideoNoGuard) {
                    self.counts.faults += 1;
                }
            }
        }
    }

    fn on_vs(&mut self, vs: bool) {
        let active = vs == self.vs_active_high;
        let edge = active && self.last_vs == Some(!vs);
        self.last_vs = Some(vs);
        if edge && !self.cur.lines.is_empty() {
            self.frames.push(std::mem::take(&mut self.cur));
        }
    }

    fn end_line(&mut self) {
        let d = self.depth;
        let (l, p) = (d.fragments(), d.pixels());
        let chars = std::mem::take(&mut self.line);
        let mut px = Vec::new();
        for g in chars.chunks_exact(l) {
            let cols: Vec<Vec<u16>> = (0..3).map(|c| deepcolor::unpack_group(d, &g.iter().map(|t| t[c]).collect::<Vec<u8>>())).collect();
            px.extend((0..p).map(|i| [cols[0][i], cols[1][i], cols[2][i]]));
        }
        self.counts.video_periods += 1;
        self.cur.lines.push(px);
    }

    fn packet(&mut self, raw: &Raw) {
        self.counts.packets += 1;
        let ok = raw.header_ok() && (0..4).all(|i| raw.sub_ok(i));
        if !ok {
            self.counts.bch_errors += 1;
            return;
        }
        let p = raw.pkt;
        match p.kind() {
            Kind::Null => self.counts.null += 1,
            Kind::Acr => {
                self.counts.acr += 1;
                self.acr.push(p.acr_values());
            }
            Kind::AudioSample => {
                self.counts.audio += 1;
                let present = p.hb[1] & 0xF;
                let b = p.hb[2] >> 4;
                for i in 0..4 {
                    if present & (1 << i) == 0 {
                        continue;
                    }
                    let s = AudioSub::from_bytes(&p.sb[i]);
                    self.audio.push((s.l, s.r));
                    if b & (1 << i) != 0 {
                        self.cs_idx = Some(0);
                    } else if let Some(k) = self.cs_idx {
                        self.cs_idx = Some((k + 1) % 192);
                    }
                    if let Some(k) = self.cs_idx {
                        self.cs_cur[k] = s.cl;
                        self.cs_bits.push(s.cl);
                        if k == 191 {
                            self.cs_blocks.push(self.cs_cur);
                        }
                    }
                }
            }
            Kind::Gcp => {
                self.counts.gcp += 1;
                let s = p.sb[0];
                if s[0] & 1 != 0 {
                    self.avmute = true;
                }
                if s[0] & 0x10 != 0 {
                    self.avmute = false;
                }
                let cd = s[1] & 0xF;
                self.gcp_cd = cd;
                if let Some(d) = Depth::from_cd(cd) {
                    self.depth = d;
                }
            }
            Kind::InfoFrame(t) => {
                self.counts.infoframes += 1;
                if p.infoframe_checksum_ok() {
                    self.infoframes.push(p);
                    match t {
                        2 => self.avi = Avi::from_packet(&p),
                        4 => self.audio_if = AudioIf::from_packet(&p),
                        1 => self.vsi = Vsi::from_packet(&p),
                        _ => {}
                    }
                }
            }
            Kind::Gamut => {
                self.counts.other += 1;
                self.gamut.push(p);
            }
            Kind::Acp => {
                self.counts.other += 1;
                self.acp.push(p);
            }
            Kind::Isrc1 | Kind::Isrc2 => {
                self.counts.other += 1;
                self.isrc.push(p);
            }
            _ => self.counts.other += 1,
        }
    }
}
