// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LT-tunable PHY repeaters (LTTPR, DP2 3.6): the AUX behaviour of a chain of `n` repeaters between a DPTX and a DPRX (the capability field F0000h..F0007h in both modes, the
//! PHY_REPEATERx configuration and status fields F0010h.. in Non-transparent mode, the snooped DPRX registers) and the DPTX side of the per-hop link training
//! (`train_chain`: every link is trained fully, starting nearest to the DPTX, with the PHY_REPEATERx registers in place of the DPRX's TRAINING_PATTERN_SET / TRAINING_LANEx_SET /
//! status registers). Each repeater's receiver is a pseudo sink (`Sink`) whose status logic, adjust requests and channel model are those of a DPRX; the main-link symbols between
//! the hops are not modelled (the harness tells a hop what pattern and drive level it receives, README section 10's drive-level model).
//!
//! Numbering (3.6.1.4): LTTPR1 is the repeater nearest the DPRX, LTTPR`n` the one nearest the DPTX; PHY_REPEATER_CNT reads `80h >> (n - 1)` (one LTTPR: 80h, two: 40h, ...). The
//! registers of repeater `x` are `F0010h + 50h * (x - 1)` + offset: 00h TRAINING_PATTERN_SET, 01h..04h TRAINING_LANEx_SET (the link INTO repeater `x`, driven by the DPTX when `x = n`,
//! by repeater `x + 1` otherwise), 10h TRAINING_AUX_RD_INTERVAL, 11h TRANSMITTER_CAPABILITY, 12h 128b/132b_TRAINING_AUX_RD_INTERVAL, 20h LANE0_1_STATUS, 21h LANE2_3_STATUS,
//! 22h LANE_ALIGN_STATUS_UPDATED, 23h / 24h ADJUST_REQUEST_LANE0_1 / 2_3 (Table 2-198). The link into the DPRX is trained with the DPRX's own registers (00102h ..).

use crate::aux::{Rep, Req};
use crate::lt::{Io, LtResult, SourceLt, SrcCfg};
use crate::sink::{LaneObs, Pat, Sink, SinkCfg};

/// First address of the LTTPR DPCD field and the first address after the PHY_REPEATER8 field.
pub const CAP: u32 = 0xF0000;
pub const END: u32 = 0xF0290;

/// Address of register `off` of the configuration and status field of repeater `x` (1 = nearest the DPRX).
pub const fn rep_reg(x: usize, off: u32) -> u32 {
    0xF0010 + 0x50 * (x as u32 - 1) + off
}

/// PHY_REPEATER_CNT of `n` repeaters.
pub fn cnt_of(n: usize) -> u8 {
    0x80u8 >> (n - 1)
}

/// The number of repeaters a PHY_REPEATER_CNT value announces (80h .. 01h), `None` for a reserved value (FFh: nine or more).
pub fn count_of(cnt: u8) -> Option<usize> {
    (1..=8).find(|&n| cnt_of(n) == cnt)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LttprFault {
    #[default]
    None,
    /// A write to a PHY_REPEATERx register is NACKed although the LTTPR is in Non-transparent mode (R10).
    NackWrite,
    /// PHY_REPEATER_CNT reads 30h (R9).
    BadCnt,
    /// MAX_LANE_COUNT_PHY_REPEATER reads 3 (R9).
    BadLanes,
    /// EXTENDED_WAKE_TIMEOUT_REQUEST (F0005h) reads three units more than the chain can request (R11).
    BadWake,
    /// The first AUX transaction after the DPRX was put in a power-saving state is lost by the LTTPR although no extended wake timeout was granted (W3).
    LoseWake,
}

pub struct Lttpr {
    pub n: usize,
    /// PHY_REPEATER_MODE: 55h transparent (default), AAh non-transparent.
    pub mode: u8,
    /// `hops[x - 1]` is the receiver of repeater `x` (the pseudo DPRX of the link into that repeater).
    pub hops: Vec<Sink>,
    pub fault: LttprFault,
    pub rev: u8,
    pub max_rate: u8,
    pub max_lanes: u8,
    /// TRAINING_AUX_RD_INTERVAL_PHY_REPEATERx of every repeater (4 ms units, 0 = 400 us).
    pub rd_interval: u8,
    /// EXTENDED_WAKE_TIMEOUT_REQUEST of every repeater (10 ms units, at most five): F0005h reads the cumulative request of the chain (3.6.10.3), `wake_grant` is bit 7.
    pub wake_units: u8,
    pub wake_grant: bool,
    /// Units added to the cumulative request on top of the chain's (a defective repeater, R11; `BadWake` sets three).
    pub wake_extra: u8,
    /// The DPRX was put in a power-saving state by a write snooped here; the LTTPR wakes with the first AUX activity (3.6.10.2).
    asleep: bool,
}

impl Lttpr {
    pub fn new(n: usize, cfg: SinkCfg) -> Lttpr {
        assert!((1..=8).contains(&n));
        let (max_rate, max_lanes) = (cfg.max_rate, cfg.max_lanes);
        Lttpr { n, mode: 0x55, hops: (0..n).map(|_| Sink::new(cfg.clone())).collect(), fault: LttprFault::None, rev: 0x14, max_rate, max_lanes, rd_interval: 0, wake_units: 0, wake_grant: false, wake_extra: 0, asleep: false }
    }

    /// The capability and ID field byte `a` (F0000h .. F000Fh).
    fn cap_byte(&self, a: u32) -> u8 {
        match a - CAP {
            0 => self.rev,
            1 => self.max_rate,
            2 => {
                if self.fault == LttprFault::BadCnt { 0x30 } else { cnt_of(self.n) }
            }
            3 => self.mode,
            4 => {
                if self.fault == LttprFault::BadLanes { 3 } else { self.max_lanes }
            }
            5 => {
                let req = (u32::from(self.wake_units) * self.n as u32 + u32::from(self.wake_extra) + if self.fault == LttprFault::BadWake { 3 } else { 0 }).min(0x7f) as u8;
                req | if self.wake_grant { 0x80 } else { 0 }
            }
            6 => u8::from(self.rev == 0x20),
            7 if self.rev == 0x20 => 7,
            _ => 0,
        }
    }

    /// One AUX request addressed to the DPRX side of the chain: the LTTPR field is answered here, the snooped registers are noted, everything else goes to the DPRX.
    pub fn aux(&mut self, req: &Req, malformed: bool, dprx: &mut Sink) -> Option<Rep> {
        if !req.is_native() || malformed {
            return dprx.aux(req, malformed);
        }
        if self.asleep {
            // the LTTPR wakes with the first AUX activity and "no AUX transactions are lost" (3.6.10.2); the lossy repeater drops that first transaction
            self.asleep = false;
            if self.fault == LttprFault::LoseWake && !self.wake_grant {
                return None;
            }
        }
        let (a, n) = (req.addr, req.count() as u32);
        if (CAP..END).contains(&a) {
            if a < rep_reg(1, 0) {
                return Some(self.cap_field(req));
            }
            if self.mode != 0xAA {
                // Transparent mode: the request passes through (the DPRX answers: reserved space)
                return dprx.aux(req, malformed);
            }
            let _ = n;
            return Some(self.rep_regs(req));
        }
        if req.is_write() {
            self.snoop(req);
        }
        dprx.aux(req, malformed)
    }

    fn cap_field(&mut self, req: &Req) -> Rep {
        if req.is_read() {
            let d: Vec<u8> = (0..req.count() as u32).map(|i| if req.addr + i < CAP + 16 { self.cap_byte(req.addr + i) } else { 0 }).collect();
            return Rep::ack(&d);
        }
        let mut done = 0u8;
        for (i, &b) in req.data.iter().enumerate() {
            let a = req.addr + i as u32;
            if a == CAP + 5 {
                self.wake_grant = b & 0x80 != 0;
                done += 1;
            } else if a == CAP + 3 && (b == 0x55 || b == 0xAA) {
                if b == 0x55 && self.mode == 0xAA {
                    // back to Transparent mode: the internal state is reset (3.6.7)
                    for h in &mut self.hops {
                        *h = Sink::new(h.cfg.clone());
                    }
                }
                self.mode = b;
                done += 1;
            } else {
                break;
            }
        }
        if usize::from(done) == req.data.len() { Rep::ack(&[]) } else { Rep::nack(Some(done)) }
    }

    /// The hop register behind offset `off` of a repeater field: the DPCD address of the hop's pseudo DPRX, or a constant.
    fn map(&self, off: u32) -> Result<u32, u8> {
        match off {
            0..=4 => Ok(0x102 + off),
            0x10 | 0x12 => Err(self.rd_interval),
            0x11 => Err(0x03),
            0x20..=0x22 => Ok(0x202 + off - 0x20),
            0x23 | 0x24 => Ok(0x206 + off - 0x23),
            _ => Err(0),
        }
    }

    fn rep_regs(&mut self, req: &Req) -> Rep {
        let rel = req.addr - rep_reg(1, 0);
        let (x, off0) = (rel / 0x50 + 1, rel % 0x50);
        let ix = x as usize;
        if ix > self.n {
            return Rep::ack(&vec![0; req.count()]);
        }
        if req.is_read() {
            let mut d = vec![];
            for i in 0..req.count() as u32 {
                let off = off0 + i;
                d.push(match self.map(off) {
                    Ok(a) => self.hops[ix - 1].aux(&Req::native_read(a, 1), false).map_or(0, |r| r.data.first().copied().unwrap_or(0)),
                    Err(v) => v,
                });
            }
            return Rep::ack(&d);
        }
        if self.fault == LttprFault::NackWrite {
            return Rep::nack(Some(0));
        }
        let mut done = 0u8;
        for (i, &b) in req.data.iter().enumerate() {
            let off = off0 + i as u32;
            match self.map(off) {
                Ok(a) if off <= 4 => {
                    self.hops[ix - 1].aux(&Req::native_write(a, &[b]), false);
                    done += 1;
                }
                _ => break,
            }
        }
        if usize::from(done) == req.data.len() { Rep::ack(&[]) } else { Rep::nack(Some(done)) }
    }

    /// An LTTPR snoops the DPRX's LINK_BW_SET, LANE_COUNT_SET and MAIN_LINK_CHANNEL_CODING_SET (Table 3-65): every hop receiver takes the link parameters.
    fn snoop(&mut self, req: &Req) {
        for (i, &b) in req.data.iter().enumerate() {
            let a = req.addr + i as u32;
            if matches!(a, 0x100 | 0x101 | 0x108) {
                for h in &mut self.hops {
                    h.aux(&Req::native_write(a, &[b]), false);
                }
            }
            // SET_POWER & SET_DP_PWR_VOLTAGE: "LTTPRs shall snoop this field to detect entering a power-saving state" (Table 2-198, 3.6.10.1)
            if a == 0x600 {
                self.asleep = matches!(b & 7, 2 | 5);
            }
        }
    }

    /// What the receiver of repeater `x` sees on its lanes (the pattern, the drive level of its transmitter).
    pub fn observe(&mut self, x: usize, pat: Pat, vs: [u8; 4], pe: [u8; 4]) {
        let h = &mut self.hops[x - 1];
        for l in 0..4 {
            h.obs.lanes[l] = LaneObs { pat, vs: vs[l], pe: pe[l] };
        }
        h.obs.aligned = true;
    }
}

/// The DPTX side of the training of one link: the repeater `rep` (1 = nearest the DPRX) the link goes into, or the DPRX (`None`). It presents the registers of the receiver under the
/// DPRX's addresses to `SourceLt` and translates them to the PHY_REPEATERx field: the capability read at 00000h is built from the LTTPR capability registers (read over AUX), a
/// write of TRAINING_PATTERN_SET / TRAINING_LANEx_SET goes to F00x0h.., the status read of 00202h.. is a read of F00x0h + 20h...
pub struct HopIo<'a> {
    pub l: &'a mut crate::link::Link,
    pub rep: Option<usize>,
    pat: Option<u8>,
    vs: [u8; 4],
    pe: [u8; 4],
}

impl<'a> HopIo<'a> {
    pub fn new(l: &'a mut crate::link::Link, rep: Option<usize>) -> HopIo<'a> {
        HopIo { l, rep, pat: None, vs: [0; 4], pe: [0; 4] }
    }

    fn rd(&mut self, a: u32, n: usize) -> Vec<u8> {
        match self.l.aux(&Req::native_read(a, n)) {
            Some(r) if r.native == 0 && r.data.len() == n => r.data,
            _ => vec![0; n],
        }
    }

    fn show(&mut self) {
        if let Some(x) = self.rep {
            let pat = match self.pat {
                Some(1) => Pat::Tps1,
                Some(2) => Pat::Tps2,
                Some(3) => Pat::Tps3,
                Some(_) => Pat::Tps4,
                None => Pat::Normal,
            };
            let (vs, pe) = (self.vs, self.pe);
            if let Some(t) = self.l.lttpr.as_mut() {
                t.observe(x, pat, vs, pe);
            }
        }
    }
}

impl Io for HopIo<'_> {
    fn xfer(&mut self, req: &Req) -> Option<Rep> {
        let Some(x) = self.rep else {
            return self.l.aux(req);
        };
        let b = rep_reg(x, 0);
        if req.is_native() && req.is_read() && req.addr == 0 && req.count() == 16 {
            // the capabilities of the hop's receiver (an LTTPR UFP: HBR3 as far as the repeater goes, two or four lanes, TPS3 and TPS4 mandatory-or-supported, 3.6.6.2)
            let rate = self.rd(CAP + 1, 1)[0];
            let lanes = self.rd(CAP + 4, 1)[0];
            let rdi = self.rd(rep_reg(x, 0x10), 1)[0];
            let mut caps = [0u8; 16];
            caps[..4].copy_from_slice(&[0x14, rate, lanes | 0xc0, 0x80]);
            caps[0x0e] = rdi;
            return Some(Rep::ack(&caps));
        }
        if req.is_native() && req.is_read() && req.addr == 0x202 && req.count() == 6 {
            let r = self.l.aux(&Req::native_read(b + 0x20, 5))?;
            if r.native != 0 || r.data.len() != 5 {
                return Some(r);
            }
            let d = &r.data;
            return Some(Rep::ack(&[d[0], d[1], d[2], 0, d[3], d[4]]));
        }
        if req.is_native() && req.is_write() && req.addr == 0x102 {
            return self.l.aux(&Req::native_write(b, &req.data));
        }
        if req.is_native() && req.is_write() && (0x103..=0x106).contains(&req.addr) {
            return self.l.aux(&Req::native_write(b + 1 + (req.addr - 0x103), &req.data));
        }
        self.l.aux(req)
    }

    fn wait_us(&mut self, us: u64) {
        self.l.wait_us(us);
    }

    fn pattern(&mut self, p: Option<u8>) {
        if self.rep.is_some() {
            self.pat = p;
            self.show();
        }
        // the DPTX drives the training pattern of every hop and the LTTPRs pass it on (DP2 3.6.6.1: "DPTX shall drive the training patterns"; 3.6.6.2: an LTTPR "does not
        // create training patterns"): the main link of the DPTX carries the pattern of the hop under training
        self.l.pattern(p);
    }

    fn drive(&mut self, vs: [u8; 4], pe: [u8; 4]) {
        if self.rep.is_some() {
            self.vs = vs;
            self.pe = pe;
            self.show();
        }
        self.l.drive(vs, pe);
    }

    fn config(&mut self, _bw: u8, _lanes: usize) {}
}

/// The outcome of a chain training.
#[derive(Clone, Debug, Default)]
pub struct ChainResult {
    pub ok: bool,
    /// The result of each link in order of training (the link into LTTPR`n`, ..., the link into LTTPR1, the link into the DPRX).
    pub hops: Vec<LtResult>,
}

/// Defects of the DPTX's LTTPR handling for the negative tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ChainFault {
    #[default]
    None,
    /// The capability field is read with 8 bytes instead of the 5-byte read of F0000h..F0004h (R1).
    LongRecognition,
    /// PHY_REPEATER_MODE is first written with 11h (R2).
    BadMode,
    /// PHY_REPEATER_MODE is not written: the repeaters stay Transparent and the PHY_REPEATERx registers are used anyway (R3).
    NoMode,
    /// The link into LTTPR1 is skipped: the DPRX is trained after the first link only (R5).
    SkipLast,
    /// The repeater capability registers (F0020h, F0021h) are not read (R7).
    SkipCaps,
}

/// LTTPR recognition (5-byte read of F0000h..F0004h), the mode change to Non-transparent (55h then AAh, 3.6.6.1) and the training of every link from the DPTX to the DPRX.
/// `cfg_of(Some(x))` is the source configuration of the link into repeater `x`, `cfg_of(None)` that of the link into the DPRX. 128b/132b chains are not trained here (the
/// 128b/132b flow of `lt::SourceLt::run128` has the same per-hop structure; gap).
pub fn train_chain_with(l: &mut crate::link::Link, cfg_of: &dyn Fn(Option<usize>) -> SrcCfg, fault: ChainFault) -> ChainResult {
    let mut res = ChainResult::default();
    let len = if fault == ChainFault::LongRecognition { 8 } else { 5 };
    let Some(cap) = l.aux(&Req::native_read(CAP, len)) else {
        return res;
    };
    let n = if cap.data.len() >= 5 { count_of(cap.data[2]) } else { None };
    // the DPRX's own capability field is read after the recognition (3.6.6.6.1)
    l.aux(&Req::native_read(0, 16));
    let Some(n) = n else {
        // no (valid) LTTPR: train the DPRX link as usual
        let r = SourceLt::new(cfg_of(None)).run(l);
        res.ok = r.ok;
        res.hops.push(r);
        return res;
    };
    if fault == ChainFault::BadMode {
        l.aux(&Req::native_write(CAP + 3, &[0x11]));
    }
    if fault != ChainFault::NoMode {
        l.aux(&Req::native_write(CAP + 3, &[0x55]));
        l.aux(&Req::native_write(CAP + 3, &[0xAA]));
    }
    for x in (1..=n).rev() {
        if fault == ChainFault::SkipLast && x == 1 {
            break;
        }
        if fault != ChainFault::SkipCaps {
            // the DPTX reads the UFP and DFP capabilities of the repeater it trains (3.6.6.6.3)
            l.aux(&Req::native_read(rep_reg(x, 0x10), 1));
            l.aux(&Req::native_read(rep_reg(x, 0x11), 1));
        }
        let r = SourceLt::new(cfg_of(Some(x))).run(&mut HopIo::new(l, Some(x)));
        let ok = r.ok;
        res.hops.push(r);
        if !ok {
            return res;
        }
    }
    let r = SourceLt::new(cfg_of(None)).run(&mut HopIo::new(l, None));
    res.ok = r.ok;
    res.hops.push(r);
    res
}

/// `train_chain_with` for a DPTX that behaves.
pub fn train_chain(l: &mut crate::link::Link, cfg: SrcCfg) -> ChainResult {
    train_chain_with(l, &|_| cfg.clone(), ChainFault::None)
}
