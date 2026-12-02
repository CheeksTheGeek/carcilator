// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB Video Class 1.1 / 1.5 (`USB_Video_Class_1.1.txt`, `UVC_1.5_Class_specification.txt`, `USB_Video_Payload_Uncompressed_1.1.txt`,
//! `USB_Video_Transport_1.1.txt`): VideoControl and VideoStreaming descriptor validators, the probe / commit negotiation, the payload
//! header (FID, EOF, PTS, SCR, ERR, EOH) and frame checker for isochronous and bulk streaming, a camera function (uncompressed frames)
//! and the host driver. Every parser is bounded and reads through [`crate::bytes::B`].

use crate::Ps;
use crate::bytes::B;
use crate::cdc::{ep_desc, iface_desc};
use crate::dev::{Ctl, DevInfo, Function, In, Out};
use crate::mon::ClassCheck;
use crate::rules::{Rule, Vs};
use crate::walk::{Cfg, T_CS_INTERFACE};
use crate::xfer::{Ev, Pipe, R, Rate, XErr};
use periph::Violation;
use usb::desc::Setup;

pub const CLS_VIDEO: u8 = 0x0E;
pub const SUB_VC: u8 = 1;
pub const SUB_VS: u8 = 2;

pub mod vc {
    pub const HEADER: u8 = 1;
    pub const INPUT_TERMINAL: u8 = 2;
    pub const OUTPUT_TERMINAL: u8 = 3;
}
pub mod vs {
    pub const INPUT_HEADER: u8 = 1;
    pub const FORMAT_UNCOMPRESSED: u8 = 4;
    pub const FRAME_UNCOMPRESSED: u8 = 5;
}

fn cs(sub: u8, p: &[u8]) -> Vec<u8> {
    let mut v = vec![(3 + p.len()) as u8, T_CS_INTERFACE, sub];
    v.extend_from_slice(p);
    v
}

/// The Video Probe and Commit control (UVC 1.1 Table 4-47), 34 bytes (26 for UVC 1.0, 48 for UVC 1.5).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Probe {
    pub hint: u16,
    pub format: u8,
    pub frame: u8,
    pub interval: u32,
    pub max_frame: u32,
    pub max_payload: u32,
}

impl Probe {
    pub fn bytes(&self, len: usize) -> Vec<u8> {
        let mut v = vec![0u8; len];
        let mut put = |at: usize, d: &[u8]| {
            for (k, b) in d.iter().enumerate() {
                if let Some(x) = v.get_mut(at + k) {
                    *x = *b;
                }
            }
        };
        put(0, &self.hint.to_le_bytes());
        put(2, &[self.format, self.frame]);
        put(4, &self.interval.to_le_bytes());
        put(18, &self.max_frame.to_le_bytes());
        put(22, &self.max_payload.to_le_bytes());
        v
    }
    pub fn parse(d: &[u8]) -> Probe {
        let b = B(d);
        Probe { hint: b.u16(0), format: b.u8(2), frame: b.u8(3), interval: b.u32(4), max_frame: b.u32(18), max_payload: b.u32(22) }
    }
}

/// What the descriptors of the streaming interface say.
#[derive(Clone, Debug, Default)]
pub struct Stream {
    pub vc_if: u8,
    pub vs_if: u8,
    pub bcd: u16,
    pub ep: u8,
    pub bulk: bool,
    pub formats: u8,
    /// (frame index, width, height, bits per pixel, intervals)
    pub frames: Vec<(u8, u16, u16, u8, Vec<u32>)>,
    /// (alternate setting, wMaxPacketSize)
    pub alts: Vec<(u8, usize)>,
}

pub fn stream_of(cfg: &Cfg) -> Option<Stream> {
    let vcf = cfg.ifaces.iter().find(|f| f.class == CLS_VIDEO && f.sub == SUB_VC && f.alt == 0)?;
    let h = vcf.extra.iter().find(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == vc::HEADER)?;
    let vsn = B(h).u8(12);
    let mut s = Stream { vc_if: vcf.num, vs_if: vsn, bcd: B(h).u16(3), ..Default::default() };
    let f0 = cfg.iface(vsn, 0)?;
    let ih = f0.extra.iter().find(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == vs::INPUT_HEADER)?;
    s.ep = B(ih).u8(6);
    s.formats = B(ih).u8(3);
    let mut bpp = 16u8;
    for d in &f0.extra {
        if B(d).u8(1) != T_CS_INTERFACE {
            continue;
        }
        match B(d).u8(2) {
            vs::FORMAT_UNCOMPRESSED => bpp = B(d).u8(21),
            vs::FRAME_UNCOMPRESSED => {
                let n = usize::from(B(d).u8(25)).min(32);
                let iv = (0..n).map(|k| B(d).u32(26 + 4 * k)).collect();
                s.frames.push((B(d).u8(3), B(d).u16(5), B(d).u16(7), bpp, iv));
            }
            _ => {}
        }
    }
    for f in cfg.alts(vsn) {
        if let Some(e) = f.eps.first() {
            s.bulk = e.ty() == 2;
            s.alts.push((f.alt, usize::from(e.mps & 0x7FF) * (1 + usize::from((e.mps >> 11) & 3))));
        }
    }
    Some(s)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// descriptor validation
// ---------------------------------------------------------------------------------------------------------------------------------

pub fn validate(cfg: &Cfg, vs: &mut Vs) {
    for f in cfg.ifaces.iter().filter(|f| f.class == CLS_VIDEO && f.sub == SUB_VC && f.alt == 0) {
        let hs: Vec<&Vec<u8>> = f.extra.iter().filter(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == vc::HEADER).collect();
        let Some(h) = hs.first() else {
            vs.viol(Rule::UvcHeader, format!("interface {}: no VC_HEADER", f.num));
            continue;
        };
        let x = B(h);
        let n = usize::from(x.u8(11));
        if x.len() != 12 + n {
            vs.viol(Rule::UvcHeader, format!("interface {}: VC_HEADER of {} bytes for {n} streaming interfaces", f.num, x.len()));
        }
        if !matches!(x.u16(3), 0x0100 | 0x0110 | 0x0150) {
            vs.viol(Rule::UvcHeader, format!("interface {}: bcdUVC {:#06x}", f.num, x.u16(3)));
        }
        let total: usize = f.extra.iter().map(|d| d.len()).sum();
        if usize::from(x.u16(5)) != total {
            vs.viol(Rule::UvcHeader, format!("interface {}: wTotalLength {} for {total} bytes of VideoControl descriptors", f.num, x.u16(5)));
        }
        for k in 0..n.min(16) {
            let vn = x.u8(12 + k);
            if !cfg.alts(vn).any(|a| a.class == CLS_VIDEO && a.sub == SUB_VS) {
                vs.viol(Rule::UvcHeader, format!("interface {}: baInterfaceNr {vn} is not a VideoStreaming interface", f.num));
            }
        }
        // terminals
        let mut ids: Vec<u8> = Vec::new();
        for d in f.extra.iter().filter(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) != vc::HEADER) {
            ids.push(B(d).u8(3));
        }
        let cnt = ids.len();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() != cnt {
            vs.viol(Rule::UvcTerminal, format!("interface {}: entity IDs are not unique", f.num));
        }
        for d in f.extra.iter().filter(|d| B(d).u8(1) == T_CS_INTERFACE) {
            match B(d).u8(2) {
                vc::INPUT_TERMINAL => {
                    let camera = B(d).u16(4) == 0x0201;
                    let want = if camera { 15 + usize::from(B(d).u8(14)) } else { 8 };
                    if d.len() != want {
                        vs.viol(Rule::UvcTerminal, format!("Input Terminal {} of {} bytes, {want} expected", B(d).u8(3), d.len()));
                    }
                }
                vc::OUTPUT_TERMINAL => {
                    if d.len() != 9 {
                        vs.viol(Rule::UvcTerminal, format!("Output Terminal {} of {} bytes", B(d).u8(3), d.len()));
                    }
                    if !ids.contains(&B(d).u8(7)) {
                        vs.viol(Rule::UvcTerminal, format!("Output Terminal {} has source {}, which does not exist", B(d).u8(3), B(d).u8(7)));
                    }
                }
                _ => {}
            }
        }
    }
    // streaming interfaces
    for f in cfg.ifaces.iter().filter(|f| f.class == CLS_VIDEO && f.sub == SUB_VS && f.alt == 0) {
        let Some(h) = f.extra.iter().find(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == vs::INPUT_HEADER) else {
            vs.viol(Rule::UvcStreamHeader, format!("interface {}: no VS_INPUT_HEADER", f.num));
            continue;
        };
        let x = B(h);
        let (p, nfmt) = (usize::from(x.u8(12)), usize::from(x.u8(3)));
        if x.len() != 13 + p * nfmt {
            vs.viol(Rule::UvcStreamHeader, format!("interface {}: VS_INPUT_HEADER of {} bytes for {nfmt} formats of {p} control bytes", f.num, x.len()));
        }
        let fmts = f.extra.iter().filter(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == vs::FORMAT_UNCOMPRESSED).count();
        if fmts != nfmt {
            vs.viol(Rule::UvcStreamHeader, format!("interface {}: bNumFormats {nfmt}, {fmts} format descriptors", f.num));
        }
        let total: usize = f.extra.iter().map(|d| d.len()).sum();
        if usize::from(x.u16(4)) != total {
            vs.viol(Rule::UvcStreamHeader, format!("interface {}: wTotalLength {} for {total} bytes", f.num, x.u16(4)));
        }
        let ep = x.u8(6);
        let in_alt = cfg.alts(f.num).any(|a| a.eps.iter().any(|e| e.addr == ep));
        if !in_alt {
            vs.viol(Rule::UvcStreamHeader, format!("interface {}: bEndpointAddress {ep:#x} is not an endpoint of the interface", f.num));
        }
        // formats and frames
        let mut bpp = 0u32;
        let mut last_frame = 0u8;
        for d in f.extra.iter().filter(|d| B(d).u8(1) == T_CS_INTERFACE) {
            let y = B(d);
            match y.u8(2) {
                vs::FORMAT_UNCOMPRESSED => {
                    bpp = u32::from(y.u8(21));
                    last_frame = 0;
                    if d.len() != 27 || bpp == 0 {
                        vs.viol(Rule::UvcFormat, format!("uncompressed format descriptor of {} bytes, {bpp} bits per pixel", d.len()));
                    }
                }
                vs::FRAME_UNCOMPRESSED => {
                    let n = usize::from(y.u8(25));
                    if d.len() != 26 + 4 * n || n == 0 {
                        vs.viol(Rule::UvcFormat, format!("frame descriptor of {} bytes with {n} frame intervals", d.len()));
                    }
                    if y.u8(3) != last_frame.wrapping_add(1) {
                        vs.viol(Rule::UvcFormat, format!("frame index {} after {last_frame}", y.u8(3)));
                    }
                    last_frame = y.u8(3);
                    let need = u64::from(y.u16(5)) * u64::from(y.u16(7)) * u64::from(bpp) / 8;
                    if u64::from(y.u32(17)) < need {
                        vs.viol(Rule::UvcFormat, format!("dwMaxVideoFrameBufferSize {} below {need}", y.u32(17)));
                    }
                }
                _ => {}
            }
        }
        // alternate settings: zero bandwidth first (isochronous), or one bulk endpoint
        let bulk = cfg.alts(f.num).any(|a| a.eps.iter().any(|e| e.ty() == 2));
        if !bulk && f.alt == 0 && !f.eps.is_empty() {
            vs.viol(Rule::UvcEndpoint, format!("interface {}: alternate setting 0 has endpoints (zero bandwidth expected)", f.num));
        }
        if bulk && cfg.alts(f.num).any(|a| a.eps.iter().any(|e| e.ty() != 2 || !e.is_in())) {
            vs.viol(Rule::UvcEndpoint, format!("interface {}: a bulk streaming interface has a non-bulk or OUT endpoint", f.num));
        }
        let mut last = 0usize;
        for a in cfg.alts(f.num).filter(|a| a.alt != 0 && !bulk) {
            let Some(e) = a.eps.first() else {
                vs.viol(Rule::UvcEndpoint, format!("interface {} alt {}: no isochronous endpoint", f.num, a.alt));
                continue;
            };
            let mps = usize::from(e.mps & 0x7FF) * (1 + usize::from((e.mps >> 11) & 3));
            if e.ty() != 1 || !e.is_in() || mps <= last {
                vs.viol(Rule::UvcEndpoint, format!("interface {} alt {}: endpoint type {} IN {} wMaxPacketSize {mps} after {last}", f.num, a.alt, e.ty(), e.is_in()));
            }
            last = mps;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the checker
// ---------------------------------------------------------------------------------------------------------------------------------

pub struct UvcCheck {
    vs: Vs,
    s: Stream,
    probe_len: usize,
    last_probe_set: Option<Vec<u8>>,
    probe_got: Option<Probe>,
    committed: Option<Probe>,
    alt: u8,
    // frame state
    fid: Option<bool>,
    in_frame: bool,
    frame_bytes: u64,
    frames: u32,
    max_ep: usize,
}

impl UvcCheck {
    pub fn new(cfg: &Cfg, s: Stream) -> UvcCheck {
        let probe_len = match s.bcd {
            0x0100 => 26,
            0x0150 => 48,
            _ => 34,
        };
        let _ = cfg;
        UvcCheck { vs: Vs::default(), s, probe_len, last_probe_set: None, probe_got: None, committed: None, alt: 0, fid: None, in_frame: false, frame_bytes: 0, frames: 0, max_ep: 0 }
    }

    fn frame_desc(&self, fmt: u8, frame: u8) -> Option<&(u8, u16, u16, u8, Vec<u32>)> {
        let _ = fmt;
        self.s.frames.iter().find(|f| f.0 == frame)
    }

    fn check_probe(&mut self, what: &str, p: &Probe, set: bool) {
        if p.format == 0 || p.format > self.s.formats.max(1) {
            self.vs.viol(Rule::UvcProbe, format!("{what}: bFormatIndex {}", p.format));
        }
        let Some(f) = self.frame_desc(p.format, p.frame).cloned() else {
            self.vs.viol(Rule::UvcProbe, format!("{what}: bFrameIndex {}", p.frame));
            return;
        };
        if !set || p.interval != 0 {
            if !f.4.contains(&p.interval) {
                let msg = format!("{what}: dwFrameInterval {} is not one of {:?}", p.interval, f.4);
                self.vs.viol(Rule::UvcProbe, msg);
            }
        }
        if !set {
            let need = u64::from(f.1) * u64::from(f.2) * u64::from(f.3) / 8;
            if u64::from(p.max_frame) != need {
                let msg = format!("{what}: dwMaxVideoFrameSize {} for a {}x{} frame of {need} bytes", p.max_frame, f.1, f.2);
                self.vs.viol(Rule::UvcProbe, msg);
            }
            if p.max_payload == 0 || p.max_payload as usize > self.s.alts.iter().map(|a| a.1).max().unwrap_or(0).max(self.max_ep) {
                self.vs.viol(Rule::UvcProbe, format!("{what}: dwMaxPayloadTransferSize {}", p.max_payload));
            }
        }
    }

    fn ctl(&mut self, s: &Setup, out: &[u8], res: &R<Vec<u8>>) {
        if s.bm_request_type & 0x1F != 1 || s.w_index as u8 != self.s.vs_if || s.w_index >> 8 != 0 {
            return;
        }
        let cn = (s.w_value >> 8) as u8;
        if cn != 1 && cn != 2 {
            return;
        }
        let what = if cn == 1 { "probe" } else { "commit" };
        match s.b_request {
            0x01 => {
                if s.w_length as usize != self.probe_len || out.len() != self.probe_len {
                    self.vs.viol(if cn == 1 { Rule::UvcProbe } else { Rule::UvcCommit }, format!("SET_CUR {what} of {} bytes, the control is {} bytes", out.len(), self.probe_len));
                    return;
                }
                let p = Probe::parse(out);
                if cn == 1 {
                    self.check_probe("SET_CUR probe", &p, true);
                    self.last_probe_set = Some(out.to_vec());
                } else {
                    // commit: the values must be those the device returned for the last probe
                    match &self.probe_got {
                        Some(g) if g.format == p.format && g.frame == p.frame && g.interval == p.interval => {}
                        _ => self.vs.viol(Rule::UvcCommit, "SET_CUR commit differs from the last GET_CUR probe (or there was none)".into()),
                    }
                    if res.is_ok() {
                        self.committed = Some(p);
                    }
                }
            }
            0x81 | 0x82 | 0x83 | 0x87 if cn == 1 => {
                if let Ok(d) = res {
                    if d.len() != self.probe_len {
                        self.vs.viol(Rule::UvcProbe, format!("GET probe of {} bytes, the control is {}", d.len(), self.probe_len));
                        return;
                    }
                    let p = Probe::parse(d);
                    if s.b_request == 0x81 {
                        self.check_probe("GET_CUR probe", &p, false);
                        if let Some(set) = &self.last_probe_set {
                            let q = Probe::parse(set);
                            if q.format != 0 && q.format != p.format || q.frame != 0 && q.frame != p.frame {
                                self.vs.viol(Rule::UvcProbe, "GET_CUR probe changed the format or frame the host asked for".into());
                            }
                        }
                        self.probe_got = Some(p);
                    }
                }
            }
            0x85 => {
                if let Ok(d) = res
                    && (d.len() != 2 || usize::from(B(d).u16(0)) != self.probe_len)
                {
                    self.vs.viol(Rule::UvcProbe, format!("GET_LEN returned {d:02x?}, the control is {} bytes", self.probe_len));
                }
            }
            _ => {}
        }
    }

    /// One video payload (UVC payload headers: Uncompressed 1.1 2.? BFH: bHeaderLength, bmHeaderInfo, PTS, SCR).
    fn payload(&mut self, d: &[u8]) {
        let b = B(d);
        let hl = usize::from(b.u8(0));
        let info = b.u8(1);
        if d.is_empty() {
            return;
        }
        let want = 2 + 4 * usize::from(info >> 2 & 1) + 6 * usize::from(info >> 3 & 1);
        if !(2..=12).contains(&hl) || hl != want || hl > d.len() || info & 0x80 == 0 {
            self.vs.viol(Rule::UvcPayloadHeader, format!("payload header length {hl} for flags {info:#04x} in a payload of {} bytes", d.len()));
            return;
        }
        if info & 0x08 != 0 && b.u8(hl - 1) & 0xF8 != 0 {
            self.vs.viol(Rule::UvcScr, format!("SCR byte 5 is {:#04x}: reserved bits D47..D43 are not zero", b.u8(hl - 1)));
        }
        if let Some(c) = &self.committed
            && d.len() > c.max_payload as usize
        {
            self.vs.viol(Rule::UvcPayloadSize, format!("payload of {} bytes, dwMaxPayloadTransferSize {}", d.len(), c.max_payload));
        }
        if info & 0x40 != 0 {
            // ERR: the host drops the frame
            self.in_frame = false;
            return;
        }
        let fid = info & 1 != 0;
        let data = (d.len() - hl) as u64;
        if self.in_frame {
            if self.fid != Some(fid) {
                self.vs.viol(Rule::UvcFrame, "FID changed inside a frame".into());
            }
        } else {
            if self.fid == Some(fid) && self.frames > 0 {
                self.vs.viol(Rule::UvcFrame, "FID did not toggle at the start of a new frame".into());
            }
            self.fid = Some(fid);
            self.in_frame = true;
            self.frame_bytes = 0;
        }
        self.frame_bytes += data;
        if info & 2 != 0 {
            let want = self.committed.as_ref().and_then(|c| self.frame_desc(c.format, c.frame)).map(|f| u64::from(f.1) * u64::from(f.2) * u64::from(f.3) / 8);
            if let Some(w) = want
                && self.frame_bytes != w
            {
                let msg = format!("frame of {} bytes, the committed frame descriptor says {w} bytes", self.frame_bytes);
                self.vs.viol(Rule::UvcFrame, msg);
            }
            self.in_frame = false;
            self.frames += 1;
        }
    }
}

impl ClassCheck for UvcCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::Ctl { s, out, res } => self.ctl(s, out, res),
            Ev::SetIf { iface, alt, res: Ok(()) } if *iface == self.s.vs_if => {
                self.alt = *alt;
                self.max_ep = self.s.alts.iter().find(|a| a.0 == *alt).map_or(0, |a| a.1);
                if *alt != 0 && self.committed.is_none() && !self.s.bulk {
                    self.vs.viol(Rule::UvcCommit, format!("alternate setting {alt} selected before a commit"));
                }
                self.in_frame = false;
            }
            Ev::IsoIn { ep, res: Some(d) } if *ep & 0xF == self.s.ep & 0xF && self.alt != 0 => self.payload(d),
            Ev::BulkIn { ep, res: Ok(d), .. } if self.s.bulk && *ep & 0xF == self.s.ep & 0xF => self.payload(d),
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the camera function
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UvcFault {
    #[default]
    None,
    /// GET_CUR probe answers with another frame index (UVC-6).
    ProbeChangesFrame,
    /// The probe control is 33 bytes (UVC-6).
    ProbeShort,
    /// dwMaxVideoFrameSize wrong (UVC-6).
    BadFrameSize,
    /// FID never toggles (UVC-9).
    FidStuck,
    /// A frame one byte short (UVC-9).
    ShortFrame,
    /// A payload header whose length disagrees with its flags (UVC-8).
    BadHeaderLength,
    /// Payloads larger than dwMaxPayloadTransferSize (UVC-10).
    OversizePayload,
    /// Payload headers with an SCR whose reserved bits D47..D43 are set (UVC-11).
    ScrReserved,
}

pub struct UvcFn {
    pub fault: UvcFault,
    pub bulk: bool,
    pub w: u16,
    pub h: u16,
    /// A high-bandwidth isochronous camera (high speed): alternate setting 1 has three transactions of 1024 bytes per microframe (wMaxPacketSize
    /// 1400h), payloads of 3072 bytes (a 6-byte header and 3066 bytes of pixels) and frames of exactly two payloads (146 x 21 YUY2, 6132 bytes).
    pub hb: bool,
    /// Payload headers with an SCR whose last byte (D47..D40) is this (the fault [`UvcFault::ScrReserved`] uses 0xF8).
    pub scr: Option<u8>,
    probe: Probe,
    committed: bool,
    alt: u8,
    frame_no: u32,
    pos: usize,
    pub frames_sent: u32,
}

impl UvcFn {
    pub const INTERVAL: u32 = 333_333;
    pub const MAX_PAYLOAD: u32 = 256;

    pub fn new(bulk: bool) -> UvcFn {
        UvcFn { fault: UvcFault::None, bulk, w: 32, h: 16, hb: false, scr: None, probe: Probe::default(), committed: false, alt: 0, frame_no: 0, pos: 0, frames_sent: 0 }
    }

    /// The high-bandwidth variant (see [`UvcFn::hb`]).
    pub fn new_hb() -> UvcFn {
        UvcFn { w: 146, h: 21, hb: true, ..UvcFn::new(false) }
    }

    /// dwMaxPayloadTransferSize of the model.
    pub fn max_payload(&self) -> u32 {
        if self.hb { 3072 } else { UvcFn::MAX_PAYLOAD }
    }

    pub fn frame_bytes(&self) -> usize {
        usize::from(self.w) * usize::from(self.h) * 2
    }

    /// The pixel byte at `i` of frame `n` (a pattern the host can recompute).
    pub fn pixel(n: u32, i: usize) -> u8 {
        (i as u32).wrapping_mul(3).wrapping_add(n.wrapping_mul(17)) as u8
    }

    pub fn body_for(&self, rate: Rate) -> Vec<u8> {
        let _ = rate;
        let mut v = vec![8, 0x0B, 0, 2, CLS_VIDEO, 3, 0, 0];
        // VideoControl
        let mut vcb = Vec::new();
        vcb.extend(cs(vc::INPUT_TERMINAL, &[1, 0x01, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0]));
        vcb.extend(cs(vc::OUTPUT_TERMINAL, &[2, 0x01, 0x01, 0, 1, 0]));
        let total = 13 + vcb.len();
        v.extend(iface_desc(0, 0, 0, CLS_VIDEO, SUB_VC, 0));
        v.extend(cs(vc::HEADER, &[0x10, 0x01, total as u8, (total >> 8) as u8, 0x00, 0x6C, 0xDC, 0x02, 1, 1]));
        v.extend(vcb);
        // VideoStreaming: input header, format, frame
        let mut vsb = Vec::new();
        let ep = 0x81;
        vsb.extend(cs(vs::FORMAT_UNCOMPRESSED, &{
            let mut f = vec![1, 1];
            f.extend_from_slice(b"YUY2\x00\x00\x10\x00\x80\x00\x00\xAA\x00\x38\x9B\x71");
            f.extend_from_slice(&[16, 1, 0, 0, 0, 0]);
            f
        }));
        let mut fr = vec![1, 0];
        fr.extend_from_slice(&self.w.to_le_bytes());
        fr.extend_from_slice(&self.h.to_le_bytes());
        let fb = self.frame_bytes() as u32;
        fr.extend_from_slice(&(fb * 8 * 30).to_le_bytes());
        fr.extend_from_slice(&(fb * 8 * 30).to_le_bytes());
        fr.extend_from_slice(&fb.to_le_bytes());
        fr.extend_from_slice(&UvcFn::INTERVAL.to_le_bytes());
        fr.push(1);
        fr.extend_from_slice(&UvcFn::INTERVAL.to_le_bytes());
        vsb.extend(cs(vs::FRAME_UNCOMPRESSED, &fr));
        let total = 14 + vsb.len();
        let ih = cs(vs::INPUT_HEADER, &[1, total as u8, (total >> 8) as u8, ep, 0, 2, 0, 0, 0, 1, 0]);
        if self.bulk {
            v.extend(iface_desc(1, 0, 1, CLS_VIDEO, SUB_VS, 0));
            v.extend(ih);
            v.extend(vsb);
            v.extend(ep_desc(0x81, 2, crate::cdc::bulk_mps(rate), 0));
        } else {
            v.extend(iface_desc(1, 0, 0, CLS_VIDEO, SUB_VS, 0));
            v.extend(ih);
            v.extend(vsb);
            v.extend(iface_desc(1, 1, 1, CLS_VIDEO, SUB_VS, 0));
            if self.hb {
                // two additional transactions per microframe (USB 2.0 Table 9-14: bits 12..11 = 2): 3 x 1024 bytes
                v.extend(ep_desc(0x81, 1, 0x1400, 1));
            } else {
                v.extend(ep_desc(0x81, 1, 384, 1));
                v.extend(iface_desc(1, 2, 1, CLS_VIDEO, SUB_VS, 0));
                v.extend(ep_desc(0x81, 1, 512, 1));
            }
        }
        v
    }

    fn next_payload(&mut self) -> Vec<u8> {
        let fb = self.frame_bytes() - usize::from(self.fault == UvcFault::ShortFrame);
        let pl = if self.fault == UvcFault::OversizePayload { 300 } else { self.max_payload() as usize };
        let first = self.pos == 0;
        let scr = self.fault == UvcFault::ScrReserved || self.scr.is_some();
        let hdr_len = if scr { 12 } else { 6 };
        let n = (pl - hdr_len).min(fb - self.pos);
        let last = self.pos + n >= fb;
        let fid = self.fault != UvcFault::FidStuck && self.frame_no % 2 == 1;
        let mut d = vec![
            if self.fault == UvcFault::BadHeaderLength { 7 } else { hdr_len as u8 },
            0x80 | 0x04 | (u8::from(scr) << 3) | u8::from(fid) | (u8::from(last) << 1),
        ];
        d.extend_from_slice(&(self.frame_no * 1000 + (self.pos as u32)).to_le_bytes());
        if scr {
            // scrSourceClock: STC (4 bytes), SOF counter D42..D32, reserved D47..D43 (set here, UVC-11)
            d.extend_from_slice(&(self.frame_no * 1000 + (self.pos as u32)).to_le_bytes());
            d.extend_from_slice(&[0x01, self.scr.unwrap_or(0xF8)]);
        }
        let _ = first;
        d.extend((self.pos..self.pos + n).map(|i| UvcFn::pixel(self.frame_no, i)));
        self.pos += n;
        if last {
            self.pos = 0;
            self.frame_no += 1;
            self.frames_sent += 1;
        }
        d
    }
}

impl Function for UvcFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(0xEF, 2, 1)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        (self.body_for(rate), 2)
    }
    fn class_ctl(&mut self, s: &Setup, out: &[u8]) -> Ctl {
        let cn = (s.w_value >> 8) as u8;
        if s.bm_request_type & 0x1F != 1 || s.w_index as u8 != 1 || !(cn == 1 || cn == 2) {
            return Ctl::Stall;
        }
        let len = if self.fault == UvcFault::ProbeShort { 33 } else { 34 };
        let mut cur = self.probe.clone();
        if cur.format == 0 {
            cur = Probe { hint: 1, format: 1, frame: 1, interval: UvcFn::INTERVAL, max_frame: self.frame_bytes() as u32, max_payload: self.max_payload() };
        }
        cur.max_frame = if self.fault == UvcFault::BadFrameSize { cur.max_frame + 1 } else { self.frame_bytes() as u32 };
        cur.max_payload = self.max_payload();
        match s.b_request {
            0x01 if out.len() == 34 => {
                let p = Probe::parse(out);
                if p.format != 1 || p.frame != 1 {
                    return Ctl::Stall;
                }
                if cn == 1 {
                    self.probe = Probe { interval: if p.interval == 0 { UvcFn::INTERVAL } else { p.interval }, ..p };
                } else {
                    self.committed = true;
                }
                Ctl::Data(Vec::new())
            }
            0x81 | 0x82 | 0x83 | 0x84 | 0x87 if cn == 1 || self.committed => {
                let mut p = cur;
                if self.fault == UvcFault::ProbeChangesFrame && s.b_request == 0x81 {
                    p.frame = 2;
                }
                Ctl::Data(p.bytes(len))
            }
            0x85 => Ctl::Data((len as u16).to_le_bytes().to_vec()),
            0x86 => Ctl::Data(vec![3]),
            _ => Ctl::Stall,
        }
    }
    fn set_alt(&mut self, iface: u8, alt: u8) -> bool {
        if iface == 0 {
            return alt == 0;
        }
        if alt > if self.hb { 1 } else { 2 } {
            return false;
        }
        self.alt = alt;
        self.pos = 0;
        true
    }
    fn iso_in(&mut self, ep: u8) -> Option<Vec<u8>> {
        (!self.bulk && ep & 0xF == 1 && self.alt != 0 && self.committed).then(|| self.next_payload())
    }
    fn in_term(&self, _ep: u8) -> bool {
        true
    }
    fn bulk_in(&mut self, ep: u8, _sid: u16, _max: usize) -> In {
        if !self.bulk || ep & 0xF != 1 {
            return In::Stall;
        }
        if !self.committed {
            return In::Nak;
        }
        In::Data(self.next_payload())
    }
    fn bulk_out(&mut self, _ep: u8, _sid: u16, _data: &[u8]) -> Out {
        Out::Stall
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the host driver
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct UvcRun {
    pub seed: u64,
    /// Host defect: 1 SET_CUR commit before any probe (UVC-7), 2 probe of 30 bytes (UVC-6), 3 probe with a frame index that does not
    /// exist (UVC-6), 4 alternate setting selected before the commit (UVC-7).
    pub hfault: u32,
    /// A streaming source that runs on its own clock (an RTL camera core): one poll per microframe, frames of hundreds of payloads.
    pub streaming: bool,
}

/// Probe, commit, select the alternate setting that carries the payload size, receive `frames` frames and compare the pixels.
pub async fn uvc_session<P: Pipe>(p: &mut P, o: &UvcRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let s = stream_of(&cfg).ok_or("no VideoStreaming interface")?;
    let (vsi, ifw) = (s.vs_if, u16::from(s.vs_if));
    let plen = 34usize;
    // the frame interval of the probe is one the frame descriptor lists (UVC 1.1 4.3.1.1: the host proposes, the device adjusts)
    let mk = |frame: u8| Probe { hint: 1, format: 1, frame, interval: s.frames.iter().find(|f| f.0 == frame).and_then(|f| f.4.first().copied()).unwrap_or(UvcFn::INTERVAL), max_frame: 0, max_payload: 0 };
    if o.hfault == 1 {
        let _ = p.control(Setup::new(0x21, 0x01, 0x0200, ifw, plen as u16), &mk(1).bytes(plen)).await;
    }
    let l = p.control(Setup::new(0xA1, 0x85, 0x0100, ifw, 2), &[]).await.map_err(|e| format!("GET_LEN: {e:?}"))?;
    // a device that does not answer GET_LEN with a plausible length of 26 .. 48 bytes (rule UVC-6 reports it) is driven with the length of its bcdUVC
    let by_class = match s.bcd {
        0x0100 => 26,
        0x0150 => 48,
        _ => 34,
    };
    let plen = match usize::from(B(&l).u16(0)) {
        n @ 26..=48 if l.len() >= 2 => n,
        _ => by_class,
    };
    let frame = if o.hfault == 3 { 9 } else { 1 };
    let pb = if o.hfault == 2 { 30 } else { plen };
    p.control(Setup::new(0x21, 0x01, 0x0100, ifw, pb as u16), &mk(frame).bytes(pb)).await.map_err(|e| format!("SET_CUR probe: {e:?}"))?;
    let got = p.control(Setup::new(0xA1, 0x81, 0x0100, ifw, plen as u16), &[]).await.map_err(|e| format!("GET_CUR probe: {e:?}"))?;
    let pr = Probe::parse(&got);
    if o.hfault == 4 {
        let _ = p.set_interface(vsi, 1).await;
    }
    p.control(Setup::new(0x21, 0x01, 0x0200, ifw, plen as u16), &got).await.map_err(|e| format!("SET_CUR commit: {e:?}"))?;
    let alt = s.alts.iter().filter(|a| a.0 != 0 && a.1 >= pr.max_payload as usize).map(|a| a.0).min();
    if !s.bulk {
        p.set_interface(vsi, alt.ok_or("no alternate setting large enough")?).await.map_err(|e| format!("SET_INTERFACE: {e:?}"))?;
    }
    let mut frames = 0u32;
    let mut cur: Vec<u8> = Vec::new();
    let mut polls = 0;
    let want_frames = if o.streaming { 2 } else { 2 + (o.seed % 2) as u32 };
    let max_polls = if o.streaming { 2000 } else { 400 };
    let ep = s.ep & 0xF;
    let mut last_fid: Option<bool> = None;
    while frames < want_frames && polls < max_polls {
        polls += 1;
        let pkt = if s.bulk {
            match p.bulk_in(ep, 0, pr.max_payload as usize * 2).await {
                Ok(d) => Some(d),
                Err(XErr::Nak) => None,
                Err(e) => return Err(format!("bulk IN: {e:?}")),
            }
        } else {
            let r = p.iso_in(ep).await.map_err(|e| format!("iso IN: {e:?}"))?;
            if o.streaming {
                // at most one payload per microframe: a second IN in the same microframe would get data without a header
                p.wait(110_000_000).await;
            }
            r
        };
        let Some(d) = pkt else { continue };
        let hl = usize::from(B(&d).u8(0));
        let info = B(&d).u8(1);
        if hl < 2 || hl > d.len() {
            return Err(format!("payload header length {hl}"));
        }
        let fid = info & 1 != 0;
        if last_fid != Some(fid) && !cur.is_empty() {
            cur.clear();
        }
        last_fid = Some(fid);
        cur.extend_from_slice(d.get(hl..).unwrap_or(&[]));
        if info & 2 != 0 {
            let n = frames;
            if o.hfault == 0 {
                if let Some((i, b)) = cur.iter().enumerate().find(|(i, b)| **b != UvcFn::pixel(n, *i)) {
                    let bad = cur.iter().enumerate().filter(|(i, b)| **b != UvcFn::pixel(n, *i)).count();
                    // the first runs of consecutive wrong bytes: (start, length, got - want of the first byte)
                    let mut runs: Vec<(usize, usize, u8)> = Vec::new();
                    for (j, c) in cur.iter().enumerate() {
                        let want = UvcFn::pixel(n, j);
                        if *c == want {
                            continue;
                        }
                        if let Some(r) = runs.last_mut().filter(|r| r.0 + r.1 == j) {
                            r.1 += 1;
                        } else if runs.len() < 8 {
                            runs.push((j, 1, c.wrapping_sub(want)));
                        }
                    }
                    return Err(format!(
                        "frame {n} has wrong pixels ({} bytes, {bad} wrong, first at byte {i}: got {b:#04x}, want {:#04x}; runs (start, len, diff) {runs:?})",
                        cur.len(),
                        UvcFn::pixel(n, i)
                    ));
                }
            }
            cur.clear();
            frames += 1;
        }
    }
    if !s.bulk {
        p.set_interface(vsi, 0).await.map_err(|e| format!("SET_INTERFACE 0: {e:?}"))?;
    }
    Ok(format!("uvc frames={frames} packets={polls} payload={} bulk={}", pr.max_payload, u8::from(s.bulk)))
}
