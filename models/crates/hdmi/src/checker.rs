// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TMDS link rule checker: feeds every clock's `[Ch; 3]` to the period tracker ([`crate::link::Rx`]) and judges periods, guard bands, island structure,
//! BCH parity, packet contents, InfoFrame cadence, audio clock regeneration, deep colour fields and the DVI / HDMI mode against [`Rule`]. Every numeric limit goes
//! through [`crate::mutation::lim`] and every report through [`crate::mutation::enabled`].
//!
//! One defect gives one rule: after a fault the tracker resynchronises (see `link.rs`) and the packet rules only look at packets whose BCH parity is intact.

use crate::deepcolor::Depth;
use crate::infoframe::{Avi, Vsi};
use crate::link::{Ev, Fault, Rx};
use crate::mutation::{enabled, lim};
use crate::rev::Rev;
use crate::packet::{AudioSub, Kind, Packet, Raw};
use crate::rules::Rule;
use crate::source::fs_of_code;
use crate::stream::Triple;
use crate::{Ps, Violation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkMode {
    /// The sink type is not known yet (or not constrained): no DVI / HDMI mode rule applies.
    Unknown,
    Dvi,
    Hdmi,
}

#[derive(Clone, Debug)]
pub struct CheckCfg {
    pub mode: LinkMode,
    pub tmds_hz: u64,
    /// tEXTS,max_delay in TMDS clocks (50 ms by default).
    pub ext_gap_chars: u64,
    /// The audio sample rate the stream is expected to carry (A rules); `None` skips the rules that need it.
    pub fs_hz: Option<u32>,
    /// The nominal N used for the ACR rate rule before any ACR packet was seen.
    pub nominal_n: Option<u32>,
    pub vs_active_high: bool,
    /// The colour depths the sink declares in its EDID (30, 36, 48 bit); `None`: not constrained.
    pub sink_depths: Option<[bool; 3]>,
    /// The source must send AVI InfoFrames (8.2.1: a source that is ever capable of sending them or any listed feature); false for a plain RGB source.
    pub avi_required: bool,
    /// Supports_AI of the Sink's HDMI VSDB when known (`Some(false)`: ACP / ISRC packets are a violation, HDMI-M4).
    pub supports_ai: Option<bool>,
    /// The specification revision the stream is held to (default 1.4; 2.0 / 2.1 accept the 8-bit AVI VIC and Y = 4:2:0).
    pub rev: Rev,
}

impl CheckCfg {
    pub fn new(tmds_hz: u64) -> CheckCfg {
        CheckCfg { mode: LinkMode::Unknown, tmds_hz, ext_gap_chars: tmds_hz / 20, fs_hz: None, nominal_n: None, vs_active_high: false, sink_depths: None, avi_required: true, supports_ai: None, rev: Rev::V14 }
    }
}

#[derive(Debug)]
pub struct Checker {
    pub cfg: CheckCfg,
    rx: Rx,
    pub violations: Vec<Violation<Rule>>,
    t: Ps,
    // control / extended control
    ctl_run: u64,
    ext_reset_this_run: bool,
    since_ext: u64,
    // fields
    last_vs: Option<bool>,
    since_vs: u64,
    fields: u64,
    video_in_field: bool,
    islands_in_field: u32,
    island_gap_fields: u32,
    avi_in_field: bool,
    avi_gap: u32,
    audio_if_in_field: bool,
    audio_if_gap: u32,
    vsi_seen: bool,
    vsi_in_field: bool,
    vsi_gap: u32,
    audio_this_field: bool,
    audio_prev_field: bool,
    gcp_cd_seen: bool,
    gcp_cd_in_field: bool,
    // audio
    audio_seen: bool,
    since_acr: u64,
    last_n: Option<u32>,
    cs_idx: Option<usize>,
    cs_bits: [bool; 28],
    // deep colour / video
    depth: Depth,
    last_video_chars: Option<u32>,
    pr: u8,
    pixels: Vec<[u8; 3]>,
    gamut_cur: Option<u8>,
    isrc_cont_open: bool,
    /// The data bytes (PB1..PB13) of the last AVI InfoFrame and the CD of the last General Control packet (read by the 2.0 checker).
    pub last_avi: Option<[u8; 13]>,
    pub last_cd: u8,
}

impl Checker {
    pub fn new(cfg: CheckCfg) -> Checker {
        Checker {
            cfg,
            rx: Rx::new(),
            violations: Vec::new(),
            t: 0,
            ctl_run: 0,
            ext_reset_this_run: false,
            since_ext: 0,
            last_vs: None,
            since_vs: u64::MAX / 2,
            fields: 0,
            video_in_field: false,
            islands_in_field: 0,
            island_gap_fields: 0,
            avi_in_field: false,
            avi_gap: 0,
            audio_if_in_field: false,
            audio_if_gap: 0,
            vsi_seen: false,
            vsi_in_field: false,
            vsi_gap: 0,
            audio_this_field: false,
            audio_prev_field: false,
            gcp_cd_seen: false,
            gcp_cd_in_field: false,
            audio_seen: false,
            since_acr: 0,
            last_n: None,
            cs_idx: None,
            cs_bits: [false; 28],
            depth: Depth::D24,
            last_video_chars: None,
            pr: 0,
            pixels: Vec::new(),
            gamut_cur: None,
            isrc_cont_open: false,
            last_avi: None,
            last_cd: 0,
        }
    }

    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.violations.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    fn flag(&mut self, rule: Rule, msg: String) {
        if enabled(rule.id()) {
            self.violations.push(Violation { rule, t: self.t, msg });
        }
    }

    /// Process one TMDS clock at time `t` (ps).
    pub fn step(&mut self, t: Ps, tr: Triple) {
        self.t = t;
        self.rx.step(tr);
        self.since_vs = self.since_vs.saturating_add(1);
        self.since_ext += 1;
        if self.audio_seen {
            self.since_acr += 1;
        }
        let evs = std::mem::take(&mut self.rx.out);
        let mut saw_ctrl = false;
        for e in &evs {
            if matches!(e, Ev::Control { .. }) {
                saw_ctrl = true;
            }
            self.event(e);
        }
        self.rx.out = evs;
        if !saw_ctrl {
            self.ctl_run = 0;
            self.ext_reset_this_run = false;
        }
        // extended control period
        if saw_ctrl && !self.ext_reset_this_run && self.ctl_run >= lim("P4.min_len", 32) as u64 {
            self.ext_reset_this_run = true;
            self.since_ext = 0;
        }
        if self.since_ext > lim("P4.gap_chars", self.cfg.ext_gap_chars as i64) as u64 {
            self.flag(Rule::ExtendedControl, format!("no control period of {} characters for {} clocks", lim("P4.min_len", 32), self.since_ext));
            self.since_ext = 0;
        }
        // audio clock regeneration rate
        if self.audio_seen
            && let Some(n) = self.last_n.or(self.cfg.nominal_n)
            && let Some(fs) = self.cfg.fs_hz
        {
            let exp = self.expected_cts(n, fs);
            if self.since_acr > lim("A4.factor", 2) as u64 * exp {
                self.flag(Rule::AcrRate, format!("no Audio Clock Regeneration packet for {} clocks (expected CTS {exp})", self.since_acr));
                self.since_acr = 0;
            }
        }
    }

    fn expected_cts(&self, n: u32, fs: u32) -> u64 {
        ((self.cfg.tmds_hz as u128 * n as u128 * 2 + 128 * fs as u128) / (2 * 128 * fs as u128)) as u64
    }

    fn event(&mut self, e: &Ev) {
        match e {
            Ev::Control { hs: _, vs, .. } => {
                self.ctl_run += 1;
                self.on_vs(*vs);
            }
            Ev::ControlEnd { island, .. } => {
                if *island && self.cfg.mode == LinkMode::Dvi {
                    self.flag(Rule::DviNoIsland, "a data island to a DVI sink".into());
                }
                if !*island && self.cfg.mode == LinkMode::Dvi && self.rx_guarded_video() {
                    self.flag(Rule::DviNoGuard, "a video guard band to a DVI sink".into());
                }
            }
            Ev::VideoGuardEnd | Ev::IslandGuardEnd => {}
            Ev::Pixel(p) => {
                self.video_in_field = true;
                if self.depth == Depth::D24 && self.pr > 0 {
                    self.pixels.push(*p);
                }
            }
            Ev::VideoEnd { chars } => {
                self.last_video_chars = Some(*chars);
                self.check_repetition();
            }
            Ev::Packet { raw, hs: _, vs, first_vs, .. } => {
                self.on_vs(*first_vs);
                self.on_vs(*vs);
                self.packet(raw);
            }
            Ev::IslandEnd { .. } => {
                self.islands_in_field += 1;
            }
            Ev::Fault(f) => self.fault(*f),
        }
    }

    fn rx_guarded_video(&self) -> bool {
        true
    }

    fn fault(&mut self, f: Fault) {
        let mode = self.cfg.mode;
        match f {
            Fault::BadControl => self.flag(Rule::ControlChar, "a character that is neither a control character nor a guard band start".into()),
            Fault::BadVideoChar => self.flag(Rule::VideoChar, "a character that is not one of the 460 video characters".into()),
            Fault::VideoBalance => self.flag(Rule::VideoBalance, "a video character differs from the Figure 5-7 encoder output".into()),
            Fault::BadTerc4 => self.flag(Rule::Terc4Char, "a data island character that is not TERC4".into()),
            Fault::ControlShort { len } => self.flag(Rule::MinControl, format!("control period of {len} characters")),
            Fault::PreambleBad { island } => self.flag(Rule::Preamble, format!("the preamble before a {} guard band is not 8 identical {} characters", if island { "data island" } else { "video" }, if island { "1010" } else { "1000" })),
            Fault::StrayPreamble => self.flag(Rule::StrayIslandPreamble, "a CTL = 1010 run that precedes no data island".into()),
            Fault::EncEn => self.flag(Rule::EncEn, "CTL = 1001 (ENC_EN) outside an HDCP window".into()),
            Fault::VideoGuardBad => self.flag(Rule::VideoGuard, "the video leading guard band is not two guard characters".into()),
            Fault::IslandLeadGuardBad => self.flag(Rule::IslandLeadGuard, "the data island leading guard band is not two guard characters".into()),
            Fault::IslandTrailGuardBad => self.flag(Rule::IslandTrailGuard, "the data island trailing guard band is not two guard characters".into()),
            Fault::IslandEmpty => self.flag(Rule::IslandPackets, "a data island without a packet".into()),
            Fault::IslandTooLong => self.flag(Rule::IslandPackets, format!("a data island with more than {} packets", lim("I1.max_packets", 18))),
            Fault::IslandPartial => self.flag(Rule::IslandWhole, "a data island body that is not a whole number of 32-character packets".into()),
            Fault::PacketStart => self.flag(Rule::PacketStart, "channel 0 bit 3 does not mark the packet start".into()),
            Fault::VideoNoGuard => {
                if mode == LinkMode::Hdmi {
                    self.flag(Rule::HdmiNeedsGuard, "a video data period without a guard band to an HDMI sink".into());
                }
            }
        }
    }

    // ---- fields and cadence ----

    fn on_vs(&mut self, vs: bool) {
        let active = vs == self.cfg.vs_active_high;
        let edge = active && self.last_vs == Some(!vs);
        self.last_vs = Some(vs);
        if !edge {
            return;
        }
        self.since_vs = 0;
        self.field_edge();
    }

    fn field_edge(&mut self) {
        self.fields += 1;
        let hdmi = self.cfg.mode != LinkMode::Dvi;
        let n = lim("F1.fields", 2) as u32;
        // AVI
        if self.avi_in_field {
            self.avi_gap = 0;
        } else {
            self.avi_gap += 1;
            if hdmi && self.cfg.avi_required && self.video_in_field_or_prev() && self.avi_gap == n {
                self.flag(Rule::AviCadence, format!("no AVI InfoFrame for {n} video fields"));
            }
        }
        // islands
        if self.islands_in_field > 0 || !self.video_in_field {
            self.island_gap_fields = 0;
        } else {
            self.island_gap_fields += 1;
            if hdmi && self.island_gap_fields == lim("I4.fields", 2) as u32 {
                self.flag(Rule::IslandPerFields, "no data island for 2 video fields".into());
            }
        }
        // audio InfoFrame
        let audio_active = self.audio_this_field || self.audio_prev_field;
        if self.audio_if_in_field || !audio_active {
            self.audio_if_gap = 0;
        } else {
            self.audio_if_gap += 1;
            if self.audio_if_gap == lim("F2.fields", 2) as u32 {
                self.flag(Rule::AudioIfCadence, "no Audio InfoFrame for 2 video fields while audio is sent".into());
            }
        }
        // vendor specific
        if self.vsi_in_field || !self.vsi_seen {
            self.vsi_gap = 0;
        } else {
            self.vsi_gap += 1;
            if self.vsi_gap == lim("F3.fields", 2) as u32 {
                self.flag(Rule::VsiCadence, "no Vendor Specific InfoFrame for 2 video fields".into());
            }
        }
        // GCP with a colour depth
        if self.gcp_cd_seen && !self.gcp_cd_in_field {
            self.flag(Rule::GcpCadence, "no General Control packet with CD != 0 in a video field".into());
        }
        self.avi_in_field = false;
        self.audio_if_in_field = false;
        self.vsi_in_field = false;
        self.gcp_cd_in_field = false;
        self.islands_in_field = 0;
        self.audio_prev_field = self.audio_this_field;
        self.audio_this_field = false;
        self.video_in_field = false;
    }

    fn video_in_field_or_prev(&self) -> bool {
        self.video_in_field || self.fields > 1
    }

    fn check_repetition(&mut self) {
        let px = std::mem::take(&mut self.pixels);
        let rep = self.pr as usize + 1;
        if rep < 2 || px.is_empty() {
            return;
        }
        let ok = px.len().is_multiple_of(rep) && px.chunks(rep).all(|c| c.iter().all(|p| *p == c[0]));
        if !ok {
            self.flag(Rule::PixelRepetition, format!("pixels are not repeated {rep} times as the AVI InfoFrame says"));
        }
    }

    // ---- packets ----

    fn packet(&mut self, raw: &Raw) {
        let p = raw.pkt;
        if !raw.header_ok() {
            self.flag(Rule::HeaderParity, "header BCH parity".into());
        }
        if (0..4).any(|i| !raw.sub_ok(i)) {
            self.flag(Rule::SubpacketParity, "subpacket BCH parity".into());
        }
        let parity_ok = raw.header_ok() && (0..4).all(|i| raw.sub_ok(i));
        if !parity_ok {
            // a packet whose parity is wrong is not interpreted further (one defect, one rule)
            return;
        }
        match p.kind() {
            Kind::Null => {
                if p.hb[1] != 0 || p.hb[2] != 0 || p.sb.iter().any(|s| s.iter().any(|b| *b != 0)) {
                    self.flag(Rule::NullPacket, "a Null packet with a non-zero byte".into());
                }
            }
            Kind::Acr => self.acr(&p),
            Kind::AudioSample => self.audio_sample(&p),
            Kind::Gcp => self.gcp(&p),
            Kind::Gamut => self.gamut(&p),
            Kind::Acp => self.acp(&p),
            Kind::Isrc1 | Kind::Isrc2 => self.isrc(&p),
            Kind::InfoFrame(t) => self.infoframe(&p, t),
            _ => {}
        }
        if !matches!(p.kind(), Kind::Isrc2) && self.isrc_cont_open && !matches!(p.kind(), Kind::Isrc1) {
            // an ISRC1 packet with ISRC_Cont set had to be followed by its ISRC2 packet in the next packet of the island
            self.flag(Rule::IsrcSequence, "ISRC1 with ISRC_Cont set not followed by an ISRC2 packet".into());
            self.isrc_cont_open = false;
        }
    }

    fn needs_ai(&mut self, what: &str) {
        if self.cfg.supports_ai == Some(false) {
            self.flag(Rule::AiRequired, format!("{what} packet sent to a Sink with Supports_AI = 0"));
        }
    }

    fn acp(&mut self, p: &Packet) {
        self.needs_ai("ACP");
        let body = p.body();
        let ok = p.hb[1] <= 3 && p.hb[2] == 0 && match p.hb[1] {
            0 | 1 => body.iter().all(|b| *b == 0),
            2 => body[0] == 1 && body[2..].iter().all(|b| *b == 0),
            _ => true,
        };
        if !ok {
            self.flag(Rule::AcpFormat, format!("ACP_Type {}, HB2 {:#04x}, PB0 {:#04x}", p.hb[1], p.hb[2], body[0]));
        }
    }

    fn isrc(&mut self, p: &Packet) {
        self.needs_ai("ISRC");
        let first = p.kind() == Kind::Isrc1;
        let ok = if first {
            let (cont, valid, status) = (p.hb[1] & 0x80 != 0, p.hb[1] & 0x40 != 0, p.hb[1] & 7);
            let _ = cont;
            p.hb[1] & 0x38 == 0 && p.hb[2] == 0 && (!valid || matches!(status, 1 | 2 | 4))
        } else {
            p.hb[1] == 0 && p.hb[2] == 0
        };
        if !ok {
            self.flag(Rule::IsrcFormat, format!("{} HB1 {:#04x}, HB2 {:#04x}", if first { "ISRC1" } else { "ISRC2" }, p.hb[1], p.hb[2]));
        }
        if first {
            if self.isrc_cont_open {
                self.flag(Rule::IsrcSequence, "ISRC1 with ISRC_Cont set followed by another ISRC1 packet".into());
            }
            self.isrc_cont_open = p.hb[1] & 0x80 != 0;
        } else {
            if !self.isrc_cont_open {
                self.flag(Rule::IsrcSequence, "ISRC2 packet without a preceding ISRC1 packet with ISRC_Cont set".into());
            }
            self.isrc_cont_open = false;
        }
    }

    fn acr(&mut self, p: &Packet) {
        let s0 = p.sb[0];
        if p.hb[1] != 0 || p.hb[2] != 0 || s0[0] != 0 || s0[1] & 0xF0 != 0 || s0[4] & 0xF0 != 0 || p.sb.iter().any(|s| *s != s0) {
            self.flag(Rule::AcrFormat, "malformed Audio Clock Regeneration packet".into());
        }
        let (n, cts) = p.acr_values();
        self.since_acr = 0;
        self.audio_seen = true;
        self.last_n = Some(n);
        if let Some(fs) = self.cfg.fs_hz {
            let num = 128 * fs as i64;
            if (n as i64) * lim("A2.lo_div", 1500) < num || (n as i64) * lim("A2.hi_div", 300) > num {
                self.flag(Rule::AcrN, format!("N = {n} outside 128 fS/1500 .. 128 fS/300 for fS = {fs}"));
            }
            let exp = self.expected_cts(n, fs) as i64;
            if cts != 0 && (cts as i64 - exp).abs() > lim("A3.tol", 2) {
                self.flag(Rule::AcrCts, format!("CTS = {cts}, expected about {exp}"));
            }
        }
    }

    fn audio_sample(&mut self, p: &Packet) {
        let present = p.hb[1] & 0xF;
        let flat = p.hb[2] & 0xF;
        let b = p.hb[2] >> 4;
        let layout1 = p.hb[1] & 0x10 != 0;
        let valid_present = layout1 || matches!(present, 0b0000 | 0b0001 | 0b0011 | 0b0111 | 0b1111);
        if p.hb[1] & 0xE0 != 0 || !valid_present || flat & !present != 0 || b & !present != 0 {
            self.flag(Rule::AudioSampleFormat, format!("sample_present {present:04b}, sample_flat {flat:04b}, B {b:04b}"));
        }
        if present != 0 {
            self.audio_seen = true;
            self.audio_this_field = true;
        }
        for i in 0..4 {
            if present & (1 << i) == 0 {
                continue;
            }
            if !AudioSub::parity_ok(&p.sb[i]) {
                self.flag(Rule::AudioParity, format!("subpacket {i}"));
            }
            let s = AudioSub::from_bytes(&p.sb[i]);
            if b & (1 << i) != 0 {
                self.cs_idx = Some(0);
            } else if let Some(k) = self.cs_idx {
                self.cs_idx = Some((k + 1) % 192);
            }
            if let Some(k) = self.cs_idx
                && k < 28
            {
                self.cs_bits[k] = s.cl;
                if k == 27 {
                    let code = [self.cs_bits[24], self.cs_bits[25], self.cs_bits[26], self.cs_bits[27]];
                    match fs_of_code(code) {
                        None => self.flag(Rule::ChannelStatusFs, format!("channel status bits 24..27 = {code:?} is not a Table 7-4 value")),
                        Some(f) => {
                            if let Some(want) = self.cfg.fs_hz
                                && f != want
                            {
                                self.flag(Rule::ChannelStatusFs, format!("channel status says {f} Hz, the stream is {want} Hz"));
                            }
                        }
                    }
                }
            }
        }
    }

    fn gcp(&mut self, p: &Packet) {
        let s = p.sb[0];
        let set = s[0] & 1 != 0;
        let clear = s[0] & 0x10 != 0;
        let cd = s[1] & 0xF;
        self.last_cd = cd;
        let pp = s[1] >> 4;
        let dp = s[2] & 1 != 0;
        if p.sb.iter().any(|x| *x != s) || s[0] & 0xEE != 0 || s[2] & 0xFE != 0 || s[3..].iter().any(|b| *b != 0) || (set && clear) || p.hb[1] != 0 || p.hb[2] != 0 {
            self.flag(Rule::GcpFormat, "malformed General Control packet".into());
        }
        if (set || clear) && self.since_vs > (lim("D1.window", 384) as u64) * self.depth.fragments() as u64 / self.depth.pixels() as u64 {
            self.flag(Rule::GcpAvmuteWindow, format!("AVMUTE {} chars after the VSYNC edge", self.since_vs));
        }
        let cd_ok = matches!(cd, 0 | 4..=7);
        if !cd_ok || (cd == 0 && pp != 0) || pp > 3 {
            self.flag(Rule::GcpDepthFields, format!("CD = {cd}, PP = {pp}"));
        }
        if cd != 0 {
            self.gcp_cd_seen = true;
            self.gcp_cd_in_field = true;
        }
        if let Some(d) = Depth::from_cd(cd) {
            self.depth = d;
            if let Some(sup) = self.cfg.sink_depths {
                let ok = match d {
                    Depth::D24 => true,
                    Depth::D30 => sup[0],
                    Depth::D36 => sup[1],
                    Depth::D48 => sup[2],
                };
                if !ok {
                    self.flag(Rule::DeepColorSupported, format!("colour depth CD = {cd} not declared by the sink"));
                }
            }
            if d != Depth::D24
                && let Some(n) = self.last_video_chars
            {
                let l = d.fragments() as u32;
                if dp {
                    if n % l != 0 || pp != d.pp_of_phase(d.last_phase()).unwrap_or(0) {
                        self.flag(Rule::GcpDefaultPhase, format!("Default_Phase set but the last video period had {n} characters, PP = {pp}"));
                    }
                } else {
                    let want = if n == 0 { None } else { d.pp_of_phase((n as usize - 1) % l as usize) };
                    if want != Some(pp) {
                        self.flag(Rule::GcpPhase, format!("PP = {pp}, the last video period of {n} characters ends at phase {}", (n.max(1) - 1) % l));
                    }
                }
            }
        }
    }

    fn gamut(&mut self, p: &Packet) {
        let profile = (p.hb[1] >> 4) & 7;
        let affected = p.hb[1] & 0xF;
        let current = p.hb[2] & 0xF;
        let seq = (p.hb[2] >> 4) & 3;
        let no_cur = p.hb[2] & 0x80 != 0;
        let _ = no_cur;
        let bad = profile > 3 || (affected != current && affected != (current + 1) % 16) || (profile == 0 && seq != 3);
        if bad {
            self.flag(Rule::GamutFormat, format!("profile {profile}, affected {affected}, current {current}, Packet_Seq {seq}"));
        }
        self.gamut_cur = Some(current);
    }

    fn infoframe(&mut self, p: &Packet, t: u8) {
        if !(1..=5).contains(&t) {
            self.flag(Rule::InfoFrameType, format!("InfoFrame type {t:#x}"));
            return;
        }
        let len = (p.hb[2] & 0x1F) as usize;
        if p.hb[2] & 0xE0 != 0 || len > lim("K4.max_len", 27) as usize {
            self.flag(Rule::InfoFrameLength, format!("HB2 = {:#04x}", p.hb[2]));
            return;
        }
        if !p.infoframe_checksum_ok() {
            self.flag(Rule::InfoFrameChecksum, "InfoFrame checksum".into());
            return;
        }
        let body = p.body();
        let tail_zero = |from: usize| body[from..].iter().all(|b| *b == 0);
        match t {
            1 => {
                self.vsi_seen = true;
                self.vsi_in_field = true;
                let fmt = body[4] >> 5;
                let ok = p.hb[1] == 1 && len >= 4 && body[1..4] == Vsi::IEEE && fmt <= 2 && body[4] & 0x1F == 0 && (fmt != 1 || (1..=4).contains(&body[5]));
                if !ok {
                    self.flag(Rule::VsiFormat, format!("version {}, id {:02x}{:02x}{:02x}, format {fmt}", p.hb[1], body[3], body[2], body[1]));
                }
            }
            2 => {
                self.avi_in_field = true;
                if let Some(a) = Avi::from_packet(p) {
                    self.pr = a.pr;
                    let mut d = [0u8; 13];
                    d.copy_from_slice(&body[1..14]);
                    self.last_avi = Some(d);
                }
                let ok = p.hb[1] == Avi::VERSION && len == lim("K5.avi_len", Avi::LENGTH as i64) as usize && body[1] & 0x80 == 0 && (body[4] & 0x80 == 0 || self.cfg.rev >= Rev::V20) && tail_zero(14);
                if !ok {
                    self.flag(Rule::AviFormat, format!("version {}, length {len}", p.hb[1]));
                }
            }
            5 => {
                let ok = p.hb[1] == 1 && len == 10 && body[5] & 0xEC == 0 && tail_zero(6);
                if !ok {
                    self.flag(Rule::MpegIfFormat, format!("version {}, length {len}, PB5 {:#04x}", p.hb[1], body[5]));
                }
            }
            4 => {
                self.audio_if_in_field = true;
                let d = &body[1..11.min(body.len())];
                let ok = p.hb[1] == 1 && len == 10 && d[0] >> 4 == 0 && d[1] == 0 && d[2] == 0 && d[4] & 4 == 0 && tail_zero(6 + 5);
                if !ok {
                    self.flag(Rule::AudioIfFormat, format!("version {}, length {len}", p.hb[1]));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::Stream;

    pub fn feed(c: &mut Checker, s: &Stream) {
        for (i, t) in s.v.iter().enumerate() {
            c.step(i as u64 * 39_683, *t);
        }
    }

    #[test]
    fn clean_island_and_video_pass() {
        let mut s = Stream::new();
        s.control(20, 0, true, false);
        s.preamble(true, true, false);
        s.island(&[Packet::null()], true, false);
        s.control(4, 0, true, false);
        s.preamble(false, true, false);
        s.video_guard();
        s.video(&[[1, 2, 3]; 8]);
        s.control(14, 0, false, false);
        let mut c = Checker::new(CheckCfg::new(25_200_000));
        feed(&mut c, &s);
        assert!(c.violations.is_empty(), "{:?}", c.violations);
    }
}
