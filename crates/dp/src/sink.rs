// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DPRX side: the DPCD of a sink (DP2 2.12.3), the AUX replier (native and I2C-over-AUX with an EDID EEPROM) and the link training status logic (DP2 3.5.1.2, 3.5.1.3).
//! What the sink sees of the main link is handed in as `LinkObs` (per lane: the detected pattern and the drive level of the transmitter, the "drive-level model" of README section 10).

use crate::aux::{Rep, Req};
use crate::dpcd_table as r;

pub const EDID_ADDR: u8 = 0x50;
const MEM: usize = 0x3000;

/// The pattern a lane receives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Pat {
    #[default]
    None,
    Tps1,
    Tps2,
    Tps3,
    Tps4,
    /// 128b/132b_TPS1, 128b/132b_TPS2 and the 128b/132b stream after training.
    T128_1,
    T128_2,
    N128,
    /// Idle pattern / video / anything else that is not a training pattern.
    Normal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaneObs {
    pub pat: Pat,
    pub vs: u8,
    pub pe: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkObs {
    pub lanes: [LaneObs; 4],
    /// The lanes' commas line up within the receiver's alignment range.
    pub aligned: bool,
}

/// The sink's capabilities (receiver capability field).
#[derive(Clone, Debug)]
pub struct SinkCfg {
    pub dpcd_rev: u8,
    pub max_rate: u8,
    pub max_lanes: u8,
    pub tps3: bool,
    pub tps4: bool,
    pub enh_frame: bool,
    pub rd_interval: u8,
    /// 128b/132b capable (MAIN_LINK_CHANNEL_CODING_CAP bit 1) and the supported rates (02215h: bit 0 UHBR10, 1 UHBR20, 2 UHBR13.5).
    pub c128: bool,
    pub rates128: u8,
    /// FEC capable (FEC_CAPABILITY_0, DP2 Table 2-183).
    pub fec: bool,
    /// DSC capable (DSC capability registers 00060h..0006Fh).
    pub dsc: bool,
    /// Panel Replay capable (000B0h .. 000B4h, DP2 2.17.11): Selective Update support, and the X / Y granularity (SU_X_GRANULARITY, SU_Y_GRANULARITY) when needed.
    pub pr: bool,
    pub pr_su: bool,
    pub pr_gran: Option<(u16, u8)>,
    /// The channel the sink models (README section 10): lanes physically connected, the highest rate code at which clock recovery / equalization can work, the minimum voltage
    /// swing level for clock recovery and pre-emphasis level for equalization, the largest lane count at which equalization works.
    pub ch: Channel,
    pub edid: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub struct Channel {
    pub lanes: u8,
    pub cr_max_rate: u8,
    pub eq_max_rate: u8,
    pub eq_max_lanes: u8,
    pub need_vs: u8,
    pub need_pe: u8,
}

impl Default for Channel {
    fn default() -> Self {
        Channel { lanes: 4, cr_max_rate: 0x1e, eq_max_rate: 0x1e, eq_max_lanes: 4, need_vs: 1, need_pe: 1 }
    }
}

impl Default for SinkCfg {
    fn default() -> Self {
        SinkCfg { dpcd_rev: 0x14, max_rate: 0x1e, max_lanes: 4, tps3: true, tps4: true, enh_frame: true, rd_interval: 0, c128: true, rates128: 7, fec: true, dsc: false, pr: false, pr_su: false, pr_gran: None, ch: Channel::default(), edid: edid_block() }
    }
}

/// A valid 128-byte EDID base block (header, version 1.4, checksum), a 1920x1080 style placeholder with defined-here content.
pub fn edid_block() -> Vec<u8> {
    let mut e = vec![0u8; 128];
    e[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
    e[8] = 0x10;
    e[9] = 0xac;
    e[18] = 1;
    e[19] = 4;
    for (i, b) in e.iter_mut().enumerate().take(126).skip(20) {
        *b = (i as u8).wrapping_mul(3);
    }
    let s: u32 = e[..127].iter().map(|&x| u32::from(x)).sum();
    e[127] = (256 - (s & 255)) as u8;
    e
}

/// Faults a sink can be told to have (negative runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SinkFault {
    #[default]
    None,
    /// Accepts writes to the read-only capability field (D1).
    WriteRo,
    /// NACKs a read of an unsupported address (X8).
    NackUnsupportedRead,
    /// Reports EQ_DONE / SYMBOL_LOCKED without CR_DONE (D6).
    EqWithoutCr,
    /// Sets reserved bits in LANEx_y_STATUS (D2).
    ReservedStatusBit,
    /// Asks for VS + PE > 3 (D7).
    BadAdjustRequest,
    /// Reports CR_DONE with no training pattern selected (L16).
    CrDoneEarly,
    /// Defers more than seven times in a row during training (X12).
    DeferTooMuch,
    /// Advertises a lane count of 3 (D3).
    BadLaneCap,
    /// A write ACK carrying a data byte (X6).
    WriteAckData,
    /// A reply with a reserved native reply field (X5).
    ReservedReply,
    /// A read ACK with more bytes than requested (X7).
    LongReadReply,
    /// I2C write answered with an I2C DEFER carrying data (X9).
    I2cDeferData,
    /// Replies to a request that had no STOP (X11).
    ReplyToMalformed,
    /// FEC_CAPABLE without the counter capability bits (F10).
    FecCapPartial,
    /// Never sets FEC_RUNNING_INDICATOR (F9).
    FecNoRunning,
    /// Sets FEC_RUNNING_INDICATOR 6 ms after the FEC_DECODE_EN sequence (F9).
    FecSlowRunning,
    /// DSC SUPPORT set but no RGB in the pixel encoding capability (Q5).
    DscNoRgb,
    /// Reports a reserved bit in PANEL REPLAY ERROR STATUS (P8).
    PrReserved,
    /// Needs its full wake time from SLEEP although no extended wake timeout was granted (W3).
    WakeSlow,
}

pub struct Sink {
    pub cfg: SinkCfg,
    pub mem: Vec<u8>,
    pub fault: SinkFault,
    pub obs: LinkObs,
    /// EDID read pointer and the I2C transaction state.
    ptr: usize,
    last_i2c_write: Option<(u8, usize, Option<u8>)>,
    defers: u32,
    /// Training state of the sink: the DPCD status registers have been set since TRAINING_PATTERN_SET was written.
    pub trained: bool,
    pub irq_pending: bool,
    pub writes: Vec<(u32, Vec<u8>)>,
    /// Simulation time (ps) of the request being handled (set by the harness before `aux`), used for the FEC running indicator.
    pub now: u64,
    /// When the FEC_DECODE_EN sequence was detected.
    pub fec_en_t: Option<u64>,
    /// The FEC error counters per lane (DP2 3.5.3.3), set by the harness.
    pub fec_cnt: [crate::fec::Counters; 4],
    /// MST: sideband messages written to DOWN_REQ (for the checker), (VC payload id, PBN) of the ALLOCATE_PAYLOAD requests, and (PBN, slots) of every allocation written to the
    /// VC payload ID table (for the PBN rule).
    pub sideband_in: Vec<Vec<u8>>,
    pub pbns: Vec<(u8, u32)>,
    pub allocs: Vec<(u32, u32)>,
    /// The VC payload ID table writes (id, start slot, slot count) in order, for a branch device behind the DPRX.
    pub table_writes: Vec<(u8, u8, u8)>,
    /// The sideband device behind DOWN_REQ / DOWN_REP / UP_REQ / UP_REP (`sbdev`), and the number of executed message transactions after which it raises its up requests (0: never).
    pub sb: crate::sbdev::SbDev,
    pub sb_up_after: u64,
    sb_up_done: bool,
    /// Power state (DP2 5.2.5): the time (ps) the DPRX needs to wake its AUX block from the SLEEP state (D3, 010b), and the state of that wake: the AUX block is awake
    /// (`aux_awake`), or the first request after the entry started the wake at `wake_t0`.
    pub wake_need_ps: u64,
    aux_awake: bool,
    wake_t0: Option<u64>,
    asleep: bool,
    /// Link maintenance (CTS-LL 5.3.2): a lost lock the DPRX reports with LINK_STATUS_UPDATED until a training pattern is selected again: 1 symbol lock, 2 clock recovery lock, 3 inter-lane alignment.
    pub lost: u8,
    /// Acknowledged writes of 01h to SET_POWER_STATE that took the DPRX out of D3.
    pub wakes: u64,
}

fn normal(p: Pat) -> bool {
    matches!(p, Pat::Normal | Pat::N128)
}

pub fn rate_idx(code: u8) -> u8 {
    match code {
        0x06 => 0,
        0x0a => 1,
        0x14 => 2,
        0x1e => 3,
        _ => 255,
    }
}

impl Sink {
    pub fn new(cfg: SinkCfg) -> Sink {
        let mut s = Sink {
            cfg,
            mem: vec![0; MEM],
            fault: SinkFault::None,
            obs: LinkObs::default(),
            ptr: 0,
            last_i2c_write: None,
            defers: 0,
            trained: false,
            irq_pending: false,
            writes: vec![],
            now: 0,
            fec_en_t: None,
            fec_cnt: [crate::fec::Counters::default(); 4],
            sideband_in: vec![],
            pbns: vec![],
            allocs: vec![],
            table_writes: vec![],
            sb: crate::sbdev::SbDev::default(),
            sb_up_after: 0,
            sb_up_done: false,
            wake_need_ps: 900_000_000,
            aux_awake: true,
            wake_t0: None,
            asleep: false,
            lost: 0,
            wakes: 0,
        };
        s.init_caps();
        s
    }

    /// MST side effects of a DPCD write (DP2 2.6.5, 2.14): a VC payload ID table write (001C0h..001C2h: id, start slot, slot count) updates the table registers 002C1h.. and sets
    /// "table updated" (002C0h bit 0); a message written to DOWN_REQ (01000h..) is recorded for the checker and answered in DOWN_REP (01400h..) with DOWN_REP_MSG_RDY (02003h bit 4).
    fn mst_write(&mut self, addr: u32, d: &[u8]) {
        if addr == 0x1c0 && d.len() >= 3 {
            let (id, start, count) = (d[0], d[1], d[2]);
            self.table_writes.push((id, start, count));
            if id == 0 && start == 0 && count == 0x3f {
                self.mem[0x2c1..0x300].fill(0);
            } else {
                for s in start..start.saturating_add(count) {
                    if (1..64).contains(&s) {
                        self.mem[0x2c0 + s as usize] = id;
                    }
                }
                if let Some(&(_, pbn)) = self.pbns.iter().rev().find(|p| p.0 == id) {
                    self.allocs.push((pbn, u32::from(count)));
                }
            }
            self.mem[0x2c0] |= 1;
        }
        if (0x1000..0x1200).contains(&addr) {
            // sideband MSG packets, possibly in several AUX writes: the device model puts them together and executes the message transactions
            if let Some(p) = self.sb.down_write((addr - 0x1000) as usize, d) {
                self.sideband_in.push(p);
                if let Some(crate::sbmsg::Req::Alloc { vcpi, pbn, .. }) = self.sb.last_req.take() {
                    self.pbns.push((vcpi, u32::from(pbn)));
                }
                self.sb_load_down_rep();
                if self.sb_up_after > 0 && !self.sb_up_done && self.sb.executed >= self.sb_up_after {
                    self.sb_up_done = true;
                    for e in self.sb.up_events() {
                        self.sb.originate(&e);
                    }
                    self.sb_load_up_req();
                }
            }
        }
        if (0x1200..0x1400).contains(&addr) && crate::sbchk::parse_hdr(d).is_some_and(|h| d.len() >= h.hl + h.len) {
            self.sideband_in.push(d.to_vec());
            self.sb.up_rep(d);
        }
        if (addr == 0x201 || addr == 0x2003) && let Some(&b) = d.first() {
            // the ready bits are write-one-to-clear; the two registers mirror each other
            if b & 0x10 != 0 {
                self.mem[0x201] &= !0x10;
                self.mem[0x2003] &= !0x10;
                self.sb_load_down_rep();
            }
            if b & 0x20 != 0 {
                self.mem[0x201] &= !0x20;
                self.mem[0x2003] &= !0x20;
                self.sb_load_up_req();
            }
        }
    }

    /// The next reply packet of the sideband device into DOWN_REP with DOWN_REP_MSG_RDY (DP2 2.14.4.1.3), when the buffer is free.
    fn sb_load_down_rep(&mut self) {
        if self.mem[0x2003] & 0x10 == 0
            && let Some(p) = self.sb.next_down_rep()
        {
            self.mem[0x1400..0x1400 + p.len()].copy_from_slice(&p);
            self.mem[0x2003] |= 0x10;
            self.mem[0x201] |= 0x10;
        }
    }

    /// The next up request packet into UP_REQ with UP_REQ_MSG_RDY (DP2 2.14.4.1.4).
    fn sb_load_up_req(&mut self) {
        if self.mem[0x2003] & 0x20 == 0
            && let Some(p) = self.sb.next_up_req()
        {
            self.mem[0x1600..0x1600 + p.len()].copy_from_slice(&p);
            self.mem[0x2003] |= 0x20;
            self.mem[0x201] |= 0x20;
        }
    }

    /// The DPRX detected a FEC_DECODE_EN sequence at time `t` (ps): FEC_DECODE_EN_DETECTED is set and the FEC decoding logic starts (DP2 3.5.1.5.5).
    pub fn fec_enable(&mut self, t: u64) {
        self.mem[0x280] |= 1;
        self.fec_en_t = Some(t);
    }

    /// The DPRX detected a FEC_DECODE_DIS sequence: FEC_DECODE_DIS_DETECTED is set and FEC_RUNNING_INDICATOR drops.
    pub fn fec_disable(&mut self) {
        self.mem[0x280] |= 2;
        self.fec_en_t = None;
    }

    /// FEC_STATUS bit 2 (FEC_RUNNING_INDICATOR) and the FEC_ERROR_COUNT register follow the FEC state and FEC_CONFIGURATION.
    fn refresh_fec(&mut self) {
        let delay = if self.fault == SinkFault::FecSlowRunning { 6_000_000_000 } else { 1_000_000_000 };
        let running = self.fault != SinkFault::FecNoRunning && self.fec_en_t.is_some_and(|t| self.now >= t + delay);
        if running {
            self.mem[0x280] |= 4;
        } else {
            self.mem[0x280] &= !4;
        }
        let cfg = self.mem[0x120];
        let sel = (cfg >> 1) & 7;
        let lane = ((cfg >> 4) & 3) as usize;
        let agg = cfg & 0x40 != 0;
        let pick = |c: &crate::fec::Counters| match sel {
            1 => c.uncorrected_block,
            2 => c.corrected_block,
            3 => c.corrected_bit,
            4 => c.parity_block,
            5 => c.parity_bit,
            _ => 0,
        };
        let v: u32 = if agg { self.fec_cnt.iter().map(|c| u32::from(pick(c))).sum::<u32>().min(0x7fff) } else { u32::from(pick(&self.fec_cnt[lane])) };
        let valid = cfg & 1 != 0 && (1..=5).contains(&sel);
        self.mem[0x281] = if valid { (v & 0xff) as u8 } else { 0 };
        self.mem[0x282] = if valid { ((v >> 8) & 0x7f) as u8 | 0x80 } else { 0 };
    }

    pub fn init_caps(&mut self) {
        let c = self.cfg.clone();
        self.mem[r::DPCD_REV as usize] = c.dpcd_rev;
        self.mem[r::R_8B_10B_MAX_LINK_RATE as usize] = c.max_rate;
        let lanes = if self.fault == SinkFault::BadLaneCap { 3 } else { c.max_lanes };
        self.mem[r::MAX_LANE_COUNT as usize] = lanes | if c.tps3 { 0x40 } else { 0 } | if c.enh_frame { 0x80 } else { 0 };
        self.mem[r::MAX_DOWNSPREAD as usize] = if c.tps4 { 0x80 } else { 0 } | 1;
        self.mem[r::R_8B_10B_TRAINING_AUX_RD_INTERVAL as usize] = c.rd_interval;
        self.mem[r::SINK_COUNT as usize] = 1;
        self.mem[r::MAIN_LINK_CHANNEL_CODING_CAP as usize] = 1 | if c.c128 { 2 } else { 0 };
        self.mem[0x02206] = self.mem[r::MAIN_LINK_CHANNEL_CODING_CAP as usize];
        self.mem[0x02215] = if c.c128 { c.rates128 } else { 0 };
        if c.dsc {
            let r = crate::dsc::caps_regs(self.fault != SinkFault::DscNoRgb);
            self.mem[0x60..0x70].copy_from_slice(&r);
        }
        // Panel Replay capability registers (DP2 Table 2-183)
        if c.pr {
            let r = crate::pr::caps_regs(c.pr_su, c.pr_gran);
            self.mem[0xb0..0xb5].copy_from_slice(&r);
        }
        if self.fault == SinkFault::PrReserved {
            self.mem[0x2020] = 0x08;
        }
        // EXTENDED_DPRX_SLEEP_WAKE_TIMEOUT_REQUEST (02211h): the minimum timeout that covers the time this DPRX needs to wake (DP2 Table 2-193)
        self.mem[0x2211] = crate::pwr::dprx_code_for_us(self.wake_need_ps / 1_000_000);
        self.mem[0x600] = 1;
        // FEC_CAPABILITY_0: FEC_CAPABLE, the five counters, the running indicator and the error reporting policy (DP2 Table 2-183)
        self.mem[0x90] = match (c.fec, self.fault) {
            (false, _) => 0,
            (true, SinkFault::FecCapPartial) => 0x01,
            (true, _) => 0xff,
        };
    }

    fn supported(addr: u32) -> bool {
        (addr as usize) < MEM
    }

    fn read_only(addr: u32) -> bool {
        matches!(addr, 0x00000..=0x000ff | 0x00200..=0x002ff | 0x01400..=0x017ff | 0x02000..=0x022ff) && !Self::rc(addr)
    }

    fn rc(addr: u32) -> bool {
        matches!(addr, 0x00201 | 0x00280 | 0x002c0 | 0x02003..=0x02005)
    }

    /// Link status / sink status registers are computed from the observation when read.
    fn refresh(&mut self) {
        let n = (self.mem[r::LANE_COUNT_SET as usize] & 0x1f) as usize;
        let pat = self.mem[r::TRAINING_PATTERN_SET as usize] & 0xf;
        let rate = self.mem[r::LINK_BW_SET as usize];
        let ch = self.cfg.ch;
        let c128 = self.mem[r::MAIN_LINK_CHANNEL_CODING_SET as usize] == 2;
        let trained_before = self.trained;
        let mut st = [0u8; 2];
        let mut adj = [0u8; 2];
        let mut all_eq = n > 0;
        let mut any = false;
        for lane in 0..4usize {
            let en = lane < n;
            let o = self.obs.lanes[lane];
            let mut bits = 0u8;
            let (mut avs, mut ape) = (o.vs, o.pe);
            if en && pat != 0 && c128 {
                any = true;
                let ri = |c: u8| match c {
                    1 => 0,
                    4 => 1,
                    2 => 2,
                    _ => 255,
                };
                let rate_ok = ri(rate) <= ri(ch.cr_max_rate);
                let cr = matches!(o.pat, Pat::T128_1 | Pat::T128_2) && (lane as u8) < ch.lanes && rate_ok && o.vs >= ch.need_vs;
                if cr {
                    bits |= 1;
                }
                let eq = cr && o.pat == Pat::T128_2 && ri(rate) <= ri(ch.eq_max_rate) && n as u8 <= ch.eq_max_lanes && o.vs >= ch.need_vs + ch.need_pe && self.obs.aligned;
                if eq {
                    bits |= 6;
                } else {
                    all_eq = false;
                }
                avs = if !cr || (!eq && o.pat == Pat::T128_2) { (o.vs + 1).min(15) } else { o.vs };
                ape = 0;
            } else if en && pat != 0 {
                any = true;
                let rate_ok = rate_idx(rate) <= rate_idx(ch.cr_max_rate);
                let cr = o.pat != Pat::None && o.pat != Pat::Normal && (lane as u8) < ch.lanes && rate_ok && o.vs >= ch.need_vs;
                if cr {
                    bits |= 1;
                }
                let eq_pat = matches!(o.pat, Pat::Tps2 | Pat::Tps3 | Pat::Tps4);
                let eq = cr && eq_pat && rate_idx(rate) <= rate_idx(ch.eq_max_rate) && n as u8 <= ch.eq_max_lanes && o.pe >= ch.need_pe && self.obs.aligned;
                if eq {
                    bits |= 2 | 4;
                } else {
                    all_eq = false;
                }
                // adjust request: raise the swing until clock recovery works, then the pre-emphasis for equalization
                if !cr {
                    avs = (o.vs + 1).min(3);
                    ape = 0;
                    if o.vs >= ch.need_vs {
                        avs = o.vs;
                    }
                } else if !eq && eq_pat {
                    ape = (o.pe + 1).min(3 - o.vs.min(3));
                }
            } else if en && normal(o.pat) && self.trained {
                bits = 7;
            } else if en {
                all_eq = false;
            }
            if self.fault == SinkFault::EqWithoutCr && en && pat >= 2 {
                bits = 6;
            }
            if self.fault == SinkFault::CrDoneEarly && lane == 0 && pat == 0 && !self.trained {
                bits |= 1;
            }
            if self.fault == SinkFault::BadAdjustRequest && en && pat != 0 {
                avs = 3;
                ape = 2;
            }
            if self.fault == SinkFault::ReservedStatusBit && lane == 0 {
                bits |= 8;
            }
            st[lane / 2] |= bits << (4 * (lane % 2));
            adj[lane / 2] |= if c128 { (avs & 15) << (4 * (lane % 2)) } else { (avs & 3) << (4 * (lane % 2)) | (ape & 3) << (4 * (lane % 2) + 2) };
        }
        let aligned = n > 0 && ((pat != 0 && any && all_eq) || (pat == 0 && self.trained && normal(self.obs.lanes[0].pat) && self.obs.aligned));
        if pat != 0 && aligned && !trained_before {
            self.trained = true;
        }
        if pat == 0 && self.trained && self.obs.lanes[0].pat == Pat::None {
            // lost the link: clear the status
            self.trained = false;
        }
        if pat == 0 && self.trained && normal(self.obs.lanes[0].pat) {
            for lane in 0..n.min(4) {
                st[lane / 2] |= 7 << (4 * (lane % 2));
            }
        }
        if pat != 0 {
            self.lost = 0;
        }
        let mut aligned = aligned;
        if self.lost != 0 && self.trained && pat == 0 {
            match self.lost {
                1 => st[0] &= !4,
                2 => st[0] &= 0xf0,
                _ => {}
            }
            aligned = false;
        }
        self.mem[r::LANE0_1_STATUS as usize] = st[0];
        self.mem[r::LANE2_3_STATUS as usize] = st[1];
        self.mem[r::ADJUST_REQUEST_LANE0_1 as usize] = adj[0];
        self.mem[r::ADJUST_REQUEST_LANE2_3 as usize] = adj[1];
        self.mem[r::LANE_ALIGN_STATUS_UPDATED as usize] = u8::from(aligned) | if self.lost != 0 { 0x80 } else { 0 };
        self.mem[r::SINK_STATUS as usize] = u8::from(aligned && pat == 0);
        for (a, b) in [(0x0200c, 0x00202), (0x0200d, 0x00203), (0x0200e, 0x00204), (0x0200f, 0x00205)] {
            self.mem[a] = self.mem[b];
        }
    }

    /// Handle one request; `None` = no reply (a malformed request is passed as `malformed`).
    pub fn aux(&mut self, req: &Req, malformed: bool) -> Option<Rep> {
        if malformed && self.fault != SinkFault::ReplyToMalformed {
            return None;
        }
        // SLEEP (SET_POWER_STATE 010b): the AUX block only watches the line; the first request starts the wake, the DPRX answers again after the time it needs (at most 1 ms
        // unless the extended timeout it requested was granted: DP2 5.2.5.1.1)
        if !self.aux_awake {
            let t0 = *self.wake_t0.get_or_insert(self.now);
            let granted = self.mem[crate::pwr::WAKE_GRANT as usize] & 1 != 0;
            let eff = if granted || self.fault == SinkFault::WakeSlow { self.wake_need_ps } else { self.wake_need_ps.min(1_000_000_000) };
            if self.now < t0 + eff.max(1) {
                return None;
            }
            self.aux_awake = true;
        }
        let training = self.mem[r::TRAINING_PATTERN_SET as usize] & 0xf != 0;
        if self.fault == SinkFault::DeferTooMuch && training && self.defers < 8 {
            self.defers += 1;
            return Some(Rep::defer());
        }
        self.defers = 0;
        let mut rep = if req.is_native() { self.native(req) } else { self.i2c(req) };
        if self.fault == SinkFault::ReservedReply && req.is_native() && req.is_read() && req.addr == 0x00200 {
            rep.native = 3;
        }
        Some(rep)
    }

    fn native(&mut self, req: &Req) -> Rep {
        let n = req.count();
        if req.is_read() {
            self.refresh();
            self.refresh_fec();
            if !Self::supported(req.addr) {
                if self.fault == SinkFault::NackUnsupportedRead {
                    return Rep::nack(Some(0));
                }
                return Rep::ack(&vec![0; n]);
            }
            let mut d = Vec::with_capacity(n);
            for i in 0..n {
                let a = req.addr as usize + i;
                d.push(if a < MEM { self.mem[a] } else { 0 });
            }
            if self.fault == SinkFault::LongReadReply && req.addr == r::SINK_COUNT {
                d.push(0);
            }
            return Rep::ack(&d);
        }
        if !req.is_write() {
            return Rep::nack(Some(0));
        }
        let mut done = 0usize;
        for (i, &b) in req.data.iter().enumerate() {
            let a = req.addr + i as u32;
            if !Self::supported(a) || (Self::read_only(a) && self.fault != SinkFault::WriteRo) {
                break;
            }
            if Self::rc(a) {
                self.mem[a as usize] &= !b;
            } else {
                self.mem[a as usize] = match a {
                    0x00103..=0x00106 => b & 0x3f,
                    _ => b,
                };
            }
            done += 1;
        }
        self.mst_write(req.addr, &req.data[..done]);
        if req.addr <= crate::pwr::SET_POWER && req.addr + done as u32 > crate::pwr::SET_POWER {
            match self.mem[crate::pwr::SET_POWER as usize] & 7 {
                2 => {
                    self.aux_awake = false;
                    self.wake_t0 = None;
                    self.trained = false;
                    self.asleep = true;
                }
                5 => {
                    self.trained = false;
                    self.asleep = true;
                }
                1 => {
                    self.aux_awake = true;
                    self.wake_t0 = None;
                    if self.asleep {
                        self.wakes += 1;
                    }
                    self.asleep = false;
                }
                _ => {}
            }
        }
        self.writes.push((req.addr, req.data[..done].to_vec()));
        if done == req.data.len() {
            if self.fault == SinkFault::WriteAckData {
                return Rep::ack(&[done as u8]);
            }
            Rep::ack(&[])
        } else {
            Rep::nack(Some(done as u8))
        }
    }

    fn i2c(&mut self, req: &Req) -> Rep {
        let a7 = req.addr as u8 & 0x7f;
        let mut rep = Rep::default();
        if a7 != EDID_ADDR {
            rep.i2c = 1;
            return rep;
        }
        if req.is_status() {
            // the status of the last write: all bytes written
            return rep;
        }
        if req.is_write() {
            if let Some(&o) = req.data.first() {
                self.ptr = o as usize;
            }
            self.last_i2c_write = Some((a7, req.data.len(), None));
            if self.fault == SinkFault::I2cDeferData {
                rep.i2c = 2;
                rep.data = vec![0];
            }
            return rep;
        }
        if req.is_read() {
            let n = req.count();
            let e = &self.cfg.edid;
            let d: Vec<u8> = (0..n).map(|i| e.get(self.ptr + i).copied().unwrap_or(0xff)).collect();
            self.ptr += n;
            rep.data = d;
        }
        rep
    }

    pub fn reg(&self, a: u32) -> u8 {
        self.mem[a as usize]
    }
}
