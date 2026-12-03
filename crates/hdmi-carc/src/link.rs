// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `HdmiLinkSink`: the HDMI link receiver of the end-to-end testbenches. CLOCKED (`carc_clock = "tmds_clk"`): on each rising edge of the TMDS clock it takes the
//! three 10-bit characters of the RTL source, steps the `hdmi` sink (frames, InfoFrames, audio) and the link rule checker, and after `FRAMES` frames compares what the
//! sink received bit-exactly with the pattern the source is specified to send, then prints the closing lines (`HDMI E2E PASS|FAIL`, `HDMI RULES [..] ids`).
//!
//! Parameters: `MODE` (checker link mode 0 unknown, 1 HDMI sink, 2 DVI sink), `HACT HFP HSW HBP VACT VFP VSW VBP` (the raster the pattern check assumes), `PR` (pixel
//! repetition), `FRAMES`, `TMDS_HZ`, `FS` (audio sample rate, 0: no audio), `NOM_N`, `AVI_REQ`, `EXPECT_VIC`, `PIXELS` (1: check the pixel pattern), `MIN_AUDIO`, `EXPECT_VSI`,
//! `TIME_UNIT_FS`. Plusargs `+HDMI_QUIET` (do not print each violation), `+HDMI_MODE=n` (overrides `MODE`: the fault runs in which the sink type is not known).
//!
//! The pixel pattern is `hdmi::source::default_pixel` masked to 8 bits, the audio words `hdmi::source::default_sample`, the video starts with frame 0 at line 0.

use crate::common::{Reporter, finish, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use hdmi::checker::{CheckCfg, Checker, LinkMode};
use hdmi::sink::Sink;
use hdmi::infoframe::Vsi;
use hdmi::source::{default_acp, default_gamut, default_isrc, default_mpeg, default_pixel, default_pixel_422, default_sample, default_spd};

pub struct HdmiLinkSink {
    sink: Sink,
    chk: Checker,
    rep: Reporter,
    started: bool,
    done: bool,
    printed: usize,
    ch: [usize; 3],
    o_viol: usize,
    o_frames: usize,
    o_hdmi: usize,
    frames_wanted: usize,
    hact: usize,
    vact: usize,
    pr: u32,
    pixels: bool,
    fs: u32,
    min_audio: usize,
    expect_vic: Option<u8>,
    expect_vsi: bool,
    /// Expected colour depth in bits (24, 30, 36, 48), colour space (0 RGB, 1 YCbCr 4:4:4, 2 YCbCr 4:2:2), Vendor Specific InfoFrame (0 none, 1 HDMI_VIC `vsi_arg`, 2 3D structure
    /// `vsi_arg` with 3D_Ext_Data `vsi_ext`, 3 HDMI_Video_Format 0), Gamut Metadata and SPD InfoFrame presence.
    depth_bits: u32,
    csp: u8,
    vsi: u8,
    vsi_arg: u8,
    vsi_ext: u8,
    gamut: bool,
    spd: bool,
    /// MPEG Source InfoFrame, ACP and ISRC packets the source is configured to send; `ai`: the Sink's Supports_AI (the ACP / ISRC packets are expected only then).
    mpeg: bool,
    acp: bool,
    isrc: bool,
    ai: bool,
    /// 1: the sink's E-EDID changes to a DVI sink at the epoch step, 2: to an HDMI sink (the source restarts: `epoch` input); `prev`: (hdmi_mode, frames) of the epochs left behind.
    switch: u8,
    epoch: u64,
    i_epoch: usize,
    cfg: CheckCfg,
    prev: Vec<(bool, usize)>,
    clocks: u64,
    /// The TMDS clock measured on the wire: every 256 clocks the rate over the last 256 periods, in kHz (`tmds_khz` output, 0 until the first measurement).
    o_khz: usize,
    t_win: Option<u64>,
    khz: u64,
}

/// Clocks per measurement window of the TMDS clock rate.
const KHZ_WINDOW: u64 = 256;

impl Foreign for HdmiLinkSink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let tmds_hz = param(init, "TMDS_HZ", 25_200_000) as u64;
        let mut cc = CheckCfg::new(tmds_hz);
        let mode = init.plusarg("HDMI_MODE=").and_then(|v| v.parse::<i64>().ok()).unwrap_or_else(|| param(init, "MODE", 1));
        cc.mode = match mode {
            0 => LinkMode::Unknown,
            1 => LinkMode::Hdmi,
            _ => LinkMode::Dvi,
        };
        let fs = param(init, "FS", 0) as u32;
        if fs != 0 {
            cc.fs_hz = Some(fs);
            cc.nominal_n = Some(param(init, "NOM_N", 4096) as u32);
        }
        cc.avi_required = param(init, "AVI_REQ", 1) != 0;
        let ai = param(init, "AI", 0) != 0;
        cc.supports_ai = Some(ai);
        let ev = param(init, "EXPECT_VIC", -1);
        HdmiLinkSink {
            sink: Sink::new(),
            chk: Checker::new(cc.clone()),
            cfg: cc,
            rep: Reporter::new(init),
            started: false,
            done: false,
            printed: 0,
            ch: [idx_in(init, "ch0"), idx_in(init, "ch1"), idx_in(init, "ch2")],
            o_viol: idx_out(init, "viol"),
            o_frames: idx_out(init, "frames"),
            o_hdmi: idx_out(init, "hdmi_mode"),
            frames_wanted: param(init, "FRAMES", 6) as usize,
            hact: param(init, "HACT", 32) as usize,
            vact: param(init, "VACT", 8) as usize,
            pr: param(init, "PR", 0) as u32,
            pixels: param(init, "PIXELS", 1) != 0,
            fs,
            min_audio: param(init, "MIN_AUDIO", 8) as usize,
            expect_vic: if ev >= 0 { Some(ev as u8) } else { None },
            expect_vsi: param(init, "EXPECT_VSI", 0) != 0,
            depth_bits: param(init, "DEPTH", 24) as u32,
            csp: param(init, "CSP", 0) as u8,
            vsi: param(init, "VSI", 0) as u8,
            vsi_arg: param(init, "VSI_ARG", 0) as u8,
            vsi_ext: param(init, "VSI_EXT", 0) as u8,
            gamut: param(init, "GAMUT", 0) != 0,
            spd: param(init, "SPD", 0) != 0,
            mpeg: param(init, "MPEG", 0) != 0,
            acp: param(init, "ACP", 0) != 0,
            isrc: param(init, "ISRC", 0) != 0,
            ai,
            switch: param(init, "SWITCH", 0) as u8,
            epoch: 0,
            i_epoch: idx_in(init, "epoch"),
            prev: Vec::new(),
            clocks: 0,
            o_khz: idx_out(init, "tmds_khz"),
            t_win: None,
            khz: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_frames, 0);
        io.set_output(self.o_hdmi, 0);
        io.set_output(self.o_khz, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = self.ch.iter().any(|&i| io.input_has_x(i));
            if !x {
                self.started = true;
            }
            if self.started {
                let t = [(io.input_u64(self.ch[0]) & 0x3FF) as u16, (io.input_u64(self.ch[1]) & 0x3FF) as u16, (io.input_u64(self.ch[2]) & 0x3FF) as u16];
                let t = if x { [0x155, 0x155, 0x155] } else { t };
                let ep = io.input_u64(self.i_epoch);
                if self.switch != 0 && ep & 8 != 0 {
                    // the source is held in reset for the restart: nothing to judge
                    io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
                    return;
                }
                if ep != self.epoch && self.switch != 0 {
                    // the source restarted for the other kind of sink: judge the epoch left behind, then start a fresh checker and sink in the new mode
                    self.epoch = ep;
                    self.prev.push((self.sink.hdmi_mode, self.sink.frames_done()));
                    self.cfg.mode = if self.switch == 1 { LinkMode::Dvi } else { LinkMode::Hdmi };
                    self.cfg.avi_required = self.switch == 2;
                    self.chk = Checker::new(self.cfg.clone());
                    self.sink = Sink::new();
                    self.printed = 0;
                }
                let now = io.time();
                self.chk.step(now, t);
                self.sink.step(t);
                self.clocks += 1;
                if self.clocks % KHZ_WINDOW == 1 {
                    // the window starts at this edge; the previous window ended at it
                    if let Some(t0) = self.t_win.replace(now)
                        && now > t0
                    {
                        self.khz = (KHZ_WINDOW * 1_000_000_000 + (now - t0) / 2) / (now - t0);
                    }
                }
                let name = self.rep.name.clone();
                while self.printed < self.chk.violations.len() {
                    let v = &self.chk.violations[self.printed];
                    let (id, line) = (v.rule.id(), format!("{v}"));
                    self.printed += 1;
                    self.rep.violation(io, "HDMI", id, &line);
                    let _ = &name;
                }
                if self.sink.frames_done() >= self.frames_wanted && (self.switch == 0 || self.epoch != 0) {
                    self.done = true;
                    self.conclude(io);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_frames, self.sink.frames_done() as u64);
        io.set_output(self.o_hdmi, u64::from(self.sink.hdmi_mode));
        io.set_output(self.o_khz, self.khz);
    }
}

impl HdmiLinkSink {
    fn conclude(&mut self, io: &mut Io<'_>) {
        let s = &self.sink;
        let mut why: Vec<String> = Vec::new();
        let mut bad_px = 0u64;
        let mut cmp_px = 0u64;
        let mut first_bad = String::new();
        if self.pixels {
            let rep = self.pr + 1;
            if s.frames.len() < self.frames_wanted {
                why.push(format!("only {} frames received, {} wanted", s.frames.len(), self.frames_wanted));
            }
            for k in 0..self.frames_wanted.min(s.frames.len()) {
                let f = &s.frames[k];
                if f.lines.len() != self.vact {
                    why.push(format!("frame {k} has {} lines, expected {}", f.lines.len(), self.vact));
                    continue;
                }
                for (y, line) in f.lines.iter().enumerate() {
                    if line.len() != self.hact {
                        bad_px += 1;
                        if first_bad.is_empty() {
                            first_bad = format!("frame {k} line {y} has {} pixels, expected {}", line.len(), self.hact);
                        }
                        continue;
                    }
                    for (x, p) in line.iter().enumerate() {
                        cmp_px += 1;
                        let want = if self.csp == 2 {
                            default_pixel_422(x as u32 / rep, y as u32, k as u32)
                        } else {
                            let e = default_pixel(x as u32 / rep, y as u32, k as u32);
                            let m = ((1u32 << (self.depth_bits / 3)) - 1) as u16;
                            [e[0] & m, e[1] & m, e[2] & m]
                        };
                        if *p != want {
                            bad_px += 1;
                            if first_bad.is_empty() {
                                first_bad = format!("frame {k} ({x},{y}) got {p:?} want {want:?}");
                            }
                        }
                    }
                }
            }
        }
        if bad_px > 0 {
            why.push(format!("{bad_px} pixel mismatches, first: {first_bad}"));
        }
        let mut bad_audio = 0;
        let mut first_bad_audio = String::new();
        if self.fs != 0 {
            for (i, (l, r)) in s.audio.iter().enumerate() {
                if (*l, *r) != default_sample(i as u64) {
                    if bad_audio == 0 {
                        first_bad_audio = format!("first: sample {i} is ({l:06x}, {r:06x}), expected {:06x?}", default_sample(i as u64));
                    }
                    bad_audio += 1;
                }
            }
            if bad_audio > 0 {
                // where the received stream lines up with the expected one: the offset k (received[j + k] == default_sample(j)) with the most matches, and
                // the first received samples
                let (mut best_k, mut best_n) = (0usize, 0usize);
                for k in 0..64usize {
                    let n = (0..s.audio.len().saturating_sub(k)).filter(|&j| s.audio[j + k] == default_sample(j as u64)).count();
                    if n > best_n {
                        (best_k, best_n) = (k, n);
                    }
                }
                let head: Vec<String> = s.audio.iter().take(6).map(|(l, r)| format!("{l:06x}/{r:06x}")).collect();
                why.push(format!("{bad_audio} audio sample mismatches, {first_bad_audio}; best alignment: received[j + {best_k}] = expected[j] for {best_n} samples; first received: {}", head.join(" ")));
            }
            if s.audio.len() < self.min_audio {
                why.push(format!("only {} audio samples (need {})", s.audio.len(), self.min_audio));
            }
            if s.counts.acr == 0 {
                why.push("no Audio Clock Regeneration packet".into());
            }
            if s.audio_if.is_none() {
                why.push("no Audio InfoFrame".into());
            }
        }
        if let Some(v) = self.expect_vic
            && s.hdmi_mode
            && s.avi.map(|a| a.vic) != Some(v)
        {
            why.push(format!("AVI VIC {:?}, expected {v}", s.avi.map(|a| a.vic)));
        }
        if s.depth().bpc() * 3 != self.depth_bits {
            why.push(format!("colour depth {} bit, expected {}", s.depth().bpc() * 3, self.depth_bits));
        }
        let want_y = [0u8, 2, 1][usize::from(self.csp.min(2))];
        if let Some(a) = s.avi
            && a.y != want_y
        {
            why.push(format!("AVI Y1 Y0 = {}, expected {want_y}", a.y));
        }
        let want_vsi = match self.vsi {
            1 => Some(Vsi { format: 1, hdmi_vic: self.vsi_arg, ..Default::default() }),
            2 => Some(Vsi { format: 2, structure_3d: self.vsi_arg, ext_data: self.vsi_ext, ..Default::default() }),
            3 => Some(Vsi { format: 0, ..Default::default() }),
            _ => None,
        };
        if want_vsi.is_some() && s.vsi != want_vsi {
            why.push(format!("Vendor Specific InfoFrame {:?}, expected {want_vsi:?}", s.vsi));
        }
        let spd_n = s.infoframes.iter().filter(|p| p.hb[0] == 0x83).count();
        if self.spd && (spd_n == 0 || s.infoframes.iter().filter(|p| p.hb[0] == 0x83).any(|p| *p != default_spd())) {
            why.push(format!("SPD InfoFrame: {spd_n} received, none or not the expected one"));
        }
        let mpeg_n = s.infoframes.iter().filter(|p| p.hb[0] == 0x85).count();
        if self.mpeg && (mpeg_n == 0 || s.infoframes.iter().filter(|p| p.hb[0] == 0x85).any(|p| *p != default_mpeg())) {
            why.push(format!("MPEG Source InfoFrame: {mpeg_n} received, none or not the expected one"));
        }
        let (isrc_a, isrc_b) = default_isrc();
        let want_acp = self.acp && self.ai;
        let want_isrc = self.isrc && self.ai;
        if (want_acp && (s.acp.is_empty() || s.acp.iter().any(|p| *p != default_acp()))) || (!want_acp && !s.acp.is_empty()) {
            why.push(format!("ACP: {} packets, expected {}", s.acp.len(), if want_acp { "the default ones" } else { "none" }));
        }
        if (want_isrc && (s.isrc.len() < 2 || s.isrc.chunks(2).any(|c| c.len() == 2 && (c[0] != isrc_a || c[1] != isrc_b)))) || (!want_isrc && !s.isrc.is_empty()) {
            why.push(format!("ISRC: {} packets, expected {}", s.isrc.len(), if want_isrc { "ISRC1 / ISRC2 pairs" } else { "none" }));
        }
        if self.switch != 0 {
            let ok = self.prev.len() == 1 && self.prev[0].1 >= 2 && self.prev[0].0 == (self.switch == 1) && s.hdmi_mode == (self.switch == 2);
            if !ok {
                why.push(format!("mode switch {}: epochs left behind (hdmi_mode, frames) {:?}, final hdmi_mode {}", self.switch, self.prev, s.hdmi_mode));
            }
        }
        if self.gamut && (s.gamut.is_empty() || s.gamut.iter().any(|p| *p != default_gamut())) {
            why.push(format!("Gamut Metadata: {} packets, none or not the expected one", s.gamut.len()));
        }
        if self.expect_vsi && s.vsi.is_none() {
            why.push("no Vendor Specific InfoFrame".into());
        }
        if s.counts.bch_errors > 0 || s.counts.faults > 0 {
            // reported as rules by the checker; counted here for the line
        }
        let counters = format!(
            "frames={} islands={} packets={} audio_pk={} audio_samples={} acr={} gcp={} infoframes={} hdmi_mode={} pix_compared={} pix_mismatch={} spd={} gamut={} mpeg={} acp={} isrc={} switches={} depth={} clocks={} rules=[{}]",
            s.frames_done(),
            s.counts.islands,
            s.counts.packets,
            s.counts.audio,
            s.audio.len(),
            s.counts.acr,
            s.counts.gcp,
            s.counts.infoframes,
            u8::from(s.hdmi_mode),
            cmp_px,
            bad_px,
            spd_n,
            s.gamut.len(),
            mpeg_n,
            s.acp.len(),
            s.isrc.len(),
            self.prev.len(),
            s.depth().bpc() * 3,
            self.clocks,
            self.rep.counts()
        );
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "HDMI", &name, res);
    }
}
