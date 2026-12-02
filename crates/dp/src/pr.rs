// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Panel Replay (DP2 2.17; rules `DP-P1` .. `DP-P8`): the VSC SDP for Panel Replay (Tables 2-233, 2-234), the capability / enable / status registers (000B0h .. 000B4h, 001B0h,
//! 02020h .. 02024h, Table 2-235) and the entry / exit / selective update timing. Not covered: the CRC algorithm and the RFB storage error (defined by eDP, which is not in hand),
//! the sink's display behaviour and the PSR payload bytes of VSC revisions 02h / 03h / 05h (eDP; only their header pairs are judged, DP-Q1).

use crate::mutation::limu;
use crate::rules::Rule;
use crate::rx::PrEv;
use crate::sdp::Sdp;

const US: u64 = 1_000_000;
const NS: u64 = 1_000;

pub const CAP: u32 = 0xb0;
pub const ENABLE: u32 = 0x1b0;
pub const ERR_STATUS: u32 = 0x2020;
pub const SINK_STATUS: u32 = 0x2022;

/// The PR fields of a VSC SDP (revision 06h or 07h, DB1 .. DB15).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vsc {
    pub rev: u8,
    pub pr_state: bool,
    pub crc_valid: bool,
    pub su_valid: bool,
    /// Reserved bits to set (DB1 bit 1, bits 7:4): defect injection.
    pub db1_reserved: u8,
    pub crc: [u16; 3],
    pub x: u16,
    pub w: u16,
    pub y: u16,
    pub h: u16,
}

/// The VSC SDP of Panel Replay: HB = 00h, 07h, revision, 10h (13h for revision 07h), DB0 = 0 (no stereo).
pub fn build(v: &Vsc) -> Sdp {
    let mut p = [0u8; 19];
    p[1] = u8::from(v.pr_state) | u8::from(v.crc_valid) << 2 | u8::from(v.su_valid) << 3 | v.db1_reserved;
    for (i, c) in v.crc.iter().enumerate() {
        p[2 + 2 * i] = (c & 0xff) as u8;
        p[3 + 2 * i] = (c >> 8) as u8;
    }
    for (i, f) in [v.x, v.w, v.y, v.h].iter().enumerate() {
        p[8 + 2 * i] = (f & 0xff) as u8;
        p[9 + 2 * i] = (f >> 8) as u8;
    }
    let (rev, valid) = if v.rev == 7 { (7, 0x13) } else { (6, 0x10) };
    Sdp::new([0, 7, rev, valid], &p[..if rev == 7 { 19 } else { 16 }])
}

/// Parse a VSC SDP of revision 06h / 07h.
pub fn parse(s: &Sdp) -> Option<Vsc> {
    if s.header[1] != 7 || !matches!(s.header[2] & 0x1f, 6 | 7) || s.payload.len() < 16 {
        return None;
    }
    let p = &s.payload;
    let w = |i: usize| u16::from(p[i]) | u16::from(p[i + 1]) << 8;
    Some(Vsc {
        rev: s.header[2] & 0x1f,
        pr_state: p[1] & 1 != 0,
        crc_valid: p[1] & 4 != 0,
        su_valid: p[1] & 8 != 0,
        db1_reserved: p[1] & 0xf2,
        crc: [w(2), w(4), w(6)],
        x: w(8),
        w: w(10),
        y: w(12),
        h: w(14),
    })
}

/// The registers 000B0h .. 000B4h of a Panel Replay capable sink.
pub fn caps_regs(su: bool, granularity: Option<(u16, u8)>) -> [u8; 5] {
    let mut r = [0u8; 5];
    r[0] = 1 | u8::from(su) << 1;
    if let Some((gx, gy)) = granularity {
        r[1] = 0x20;
        r[2] = (gx & 0xff) as u8;
        r[3] = (gx >> 8) as u8;
        r[4] = gy;
    }
    r
}

/// What the stream and the link tell the Panel Replay checker when it judges an event.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ctx {
    /// FEC is running on the link (8b/10b RS(254,250) or 128b/132b RS(198,194)).
    pub fec_on: bool,
    /// Completed link trainings so far, and the frame's active width / height (MSA).
    pub trainings: u64,
    pub hw: u16,
    pub vh: u16,
}

#[derive(Default)]
pub struct PrChk {
    pub viol: Vec<(Rule, String)>,
    caps: [u8; 5],
    caps_read: bool,
    /// Bits of 001B0h written with bit 0 clear, and whether such a write happened.
    cfg_bits: u8,
    cfg_written: bool,
    /// The enable write was acknowledged, with the number of completed trainings at that time.
    pub enabled: bool,
    trainings_at_enable: u64,
    /// PR_STATE as last signalled, counters.
    pub active: bool,
    pub entries: u64,
    pub exits: u64,
    pub vscs: u64,
    pub su_vscs: u64,
    pub crc_vscs: u64,
    /// Active frames (first active line BE) since the entry.
    frames_since_entry: u64,
    /// The end time of a transition VSC waiting for the first BE of the next frame (DP-P4), the SU VSCs waiting for the BE of their first line (y, end time) (DP-P6).
    trans: Option<u64>,
    su_wait: Vec<(u16, u64)>,
}

impl PrChk {
    pub fn new() -> PrChk {
        PrChk::default()
    }

    fn v(&mut self, r: Rule, m: impl Into<String>) {
        self.viol.push((r, m.into()));
    }

    /// The link went away: the sink's PR state is reset (2.17.6).
    pub fn reset(&mut self) {
        *self = PrChk { viol: std::mem::take(&mut self.viol), vscs: self.vscs, entries: self.entries, exits: self.exits, ..Default::default() };
    }

    /// A native read that was answered.
    pub fn aux_read(&mut self, addr: u32, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            let a = addr + i as u32;
            if (CAP..CAP + 5).contains(&a) {
                self.caps[(a - CAP) as usize] = b;
                if a == CAP {
                    self.caps_read = true;
                }
            }
        }
        let g = |a: u32| (addr..addr + data.len() as u32).contains(&a);
        let at = |a: u32| data[(a - addr) as usize];
        if g(CAP) {
            let b = at(CAP);
            if b & 0xfc != 0 || (b & 2 != 0 && b & 1 == 0) {
                self.v(Rule::PrSinkRegs, format!("PANEL REPLAY CAPABILITY SUPPORTED reads {b:02x} (bits 7:2 are reserved, Selective Update implies Panel Replay)"));
            }
        }
        if g(CAP + 1) {
            let b = at(CAP + 1);
            if b & 0xdf != 0 {
                self.v(Rule::PrSinkRegs, format!("PANEL REPLAY CAPABILITY reads {b:02x} (only bit 5 is defined)"));
            }
        }
        if g(CAP + 4) {
            let b = at(CAP + 4);
            if !matches!(b, 0 | 1 | 2 | 4 | 8 | 0x10) {
                self.v(Rule::PrSinkRegs, format!("SU_Y_GRANULARITY reads {b:02x} (00h 01h 02h 04h 08h 10h)"));
            }
        }
        if g(ERR_STATUS) && at(ERR_STATUS) & 0xf8 != 0 {
            self.v(Rule::PrSinkRegs, format!("PANEL REPLAY ERROR STATUS reads {:02x} (bits 7:3 are reserved)", at(ERR_STATUS)));
        }
        if g(SINK_STATUS) && !matches!(at(SINK_STATUS), 0 | 7) {
            self.v(Rule::PrSinkRegs, format!("SINK DEVICE PANEL REPLAY STATUS reads {:02x} (000b inactive, 111b internal error)", at(SINK_STATUS)));
        }
    }

    /// An acknowledged native write; `link_started`: link training was started (a training pattern selected or completed) on this link.
    pub fn aux_write(&mut self, addr: u32, data: &[u8], link_started: bool, trainings: u64) {
        if !(addr..addr + data.len() as u32).contains(&ENABLE) {
            return;
        }
        let b = data[(ENABLE - addr) as usize];
        if b & 0x86 != 0 {
            self.v(Rule::PrConfig, format!("PANEL REPLAY ENABLE AND CONFIGURATION written with {b:02x} (bits 7, 2:1 are reserved)"));
        }
        if b & 0x40 != 0 && self.caps[0] & 2 == 0 {
            self.v(Rule::PrConfig, "Selective Update enabled in a sink that does not support it");
        }
        if b & 1 == 0 {
            self.cfg_bits = b & 0x78;
            self.cfg_written = true;
            self.enabled = false;
            return;
        }
        if !(self.caps_read && self.caps[0] & 1 != 0) {
            self.v(Rule::PrConfig, "Panel Replay enabled without reading Panel Replay Support = 1 in 000B0h");
        }
        if b & 0x78 != 0 && (!self.cfg_written || self.cfg_bits != b & 0x78) {
            self.v(Rule::PrConfig, "the configuration (001B0h bits 6:3) is written together with the enable bit: it is programmed first, then bit 0 (Figure 2-153)");
        }
        if link_started {
            self.v(Rule::PrConfig, "Panel Replay enabled after link training was started (it arms the sink before link training, 2.17.4)");
        }
        self.enabled = true;
        // an enable written after the training started is DP-P2's: the entry does not wait for another training then
        self.trainings_at_enable = if link_started { 0 } else { trainings };
    }

    /// One stream event with the link context.
    pub fn ev(&mut self, e: &PrEv, c: Ctx) {
        match e {
            PrEv::Vsc { t, vblank, sdp } => {
                let Some(v) = parse(sdp) else { return };
                self.vsc(*t, *vblank, v, c);
            }
            PrEv::Be { t, line } => {
                if *line == 0 {
                    if self.active {
                        self.frames_since_entry += 1;
                    }
                    if let Some(te) = self.trans.take() {
                        let lim = limu("P_entry_us", 50) * US;
                        if t.saturating_sub(te) < lim {
                            self.v(Rule::PrVscTiming, format!("the entry / exit VSC SDP ends {} us before the first active line (at least {} us)", t.saturating_sub(te) / US, lim / US));
                        }
                    }
                }
                let lim = limu("P_su_ns", 100) * NS;
                let mut keep = vec![];
                for (y, te) in std::mem::take(&mut self.su_wait) {
                    if u32::from(y) == *line {
                        if t.saturating_sub(te) < lim {
                            self.v(Rule::PrSuTiming, format!("the VSC SDP of the region at line {y} ends {} ns before the BE of its first line (at least {} ns)", t.saturating_sub(te) / NS, lim / NS));
                        }
                    } else {
                        keep.push((y, te));
                    }
                }
                self.su_wait = keep;
            }
        }
    }

    fn vsc(&mut self, t: u64, vblank: bool, v: Vsc, c: Ctx) {
        self.vscs += 1;
        // DP-P1: the payload
        let mut bad = vec![];
        if v.db1_reserved != 0 {
            bad.push(format!("reserved bits of DB1 set ({:02x})", v.db1_reserved));
        }
        if v.su_valid {
            let (gx, gy) = if self.caps[1] & 0x20 != 0 { (u16::from(self.caps[2]) | u16::from(self.caps[3]) << 8, u16::from(self.caps[4]).max(1)) } else { (0, 1) };
            let (xg, wg) = if gx == 0 { (limu("P_x_gran", 16) as u16, limu("P_w_gran", 4) as u16) } else { (gx, gx) };
            if v.w == 0 || v.h == 0 {
                bad.push(format!("an SU region of {} x {} pixels", v.w, v.h));
            }
            if !v.x.is_multiple_of(xg) {
                bad.push(format!("X-coordinate {} not divisible by {xg}", v.x));
            }
            if !v.w.is_multiple_of(wg) {
                bad.push(format!("width {} not divisible by {wg}", v.w));
            }
            if !v.y.is_multiple_of(gy) || !v.h.is_multiple_of(gy) {
                bad.push(format!("Y-coordinate {} / height {} not divisible by {gy}", v.y, v.h));
            }
            if c.hw != 0 && (u32::from(v.x) + u32::from(v.w) > u32::from(c.hw) || u32::from(v.y) + u32::from(v.h) > u32::from(c.vh)) {
                bad.push(format!("the region ({}, {}) {} x {} lies outside the {} x {} active frame", v.x, v.y, v.w, v.h, c.hw, c.vh));
            }
        }
        if !bad.is_empty() {
            self.v(Rule::PrVscPayload, bad.join(", "));
        }
        let transition = v.pr_state != self.active;
        if transition {
            if v.pr_state {
                // entry (DP-P3, DP-P5)
                self.entries += 1;
                if !self.enabled {
                    self.v(Rule::PrEntry, "Panel Replay entry without an acknowledged enable write");
                } else if c.trainings <= self.trainings_at_enable {
                    self.v(Rule::PrEntry, "Panel Replay entry before the link training that follows the enable write completed");
                }
                if !c.fec_on {
                    self.v(Rule::PrEntry, "Panel Replay entry without FEC on the link (mandated in Panel Replay mode, 2.17.2)");
                }
                if !v.su_valid || v.x != 0 || v.y != 0 || (c.hw != 0 && (v.w != c.hw || v.h != c.vh)) {
                    self.v(Rule::PrFullFrame, format!("the entry VSC SDP carries SU_COORDINATES_VALID {} and the region ({}, {}) {} x {} instead of the full active frame {} x {}", v.su_valid, v.x, v.y, v.w, v.h, c.hw, c.vh));
                }
                self.frames_since_entry = 0;
            } else {
                self.exits += 1;
            }
            self.active = v.pr_state;
            if !vblank {
                self.v(Rule::PrVscTiming, "the entry / exit VSC SDP is not in the vertical blanking period");
            }
            self.trans = Some(t);
        }
        if v.su_valid {
            self.su_vscs += 1;
            self.su_wait.push((v.y, t));
        }
        if v.crc_valid {
            self.crc_vscs += 1;
            if !v.pr_state || self.frames_since_entry == 0 {
                self.v(Rule::PrCrc, "CRC_VALID set outside Panel Replay or before a Panel Replay active frame was transmitted");
            }
        }
    }
}
