// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The independent pin monitor of the sideband bus: it sees SCL, the resolved SDA and what the controller and the devices drive on it, and
//! judges the timing (Table 37), the open-drain / push-pull phases, the T bit parity, the PEC bytes, the STOP-required sequences, the
//! in-band interrupt and contention. It rebuilds the protocol state (I3C mode, PEC, parity disable, IBI enable) from the CCCs it sees on the
//! wire; nothing is taken from the engines.

use super::{Drv, I3cRule, code};
use crate::mutation::lim;
use crate::rule::Finding;
use crate::sb::{ccc, crc8, t_bit};
use super::Ps;

pub type Fnd = Finding<I3cRule>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Grp {
    None,
    Private,
    Bcast,
    Direct,
}

pub struct I3cMon {
    pub findings: Vec<Fnd>,
    checks: u64,
    scl: bool,
    sda: bool,
    h: Drv,
    d: Drv,
    sda_pre: bool,
    d_pre: Drv,
    t_rise: Ps,
    t_fall: Ps,
    t_h_chg: Ps,
    t_stop: Option<Ps>,
    t_start: Option<Ps>,
    hd_pending: bool,
    started: bool,
    // frame decode
    in_frame: bool,
    rise_n: u32,
    fall_n: u32,
    sh: u8,
    bit_pos: u32,
    addr_byte: u8,
    rd: bool,
    bcast_frame: bool,
    frame_sdr: bool,
    /// a push-pull drive was seen in the data clocks (or the frame is a CCC): the SDR byte rules apply
    sdr_seen: bool,
    ack: bool,
    bytes: Vec<u8>,
    last_who_dev: bool,
    last_t0_dev: bool,
    last_clock_pp: bool,
    od_flagged: bool,
    ibi_frame: bool,
    ibi_done_bytes: usize,
    // protocol state
    i3c: bool,
    pec_en: bool,
    par_dis: bool,
    ibi_en: bool,
    grp: Grp,
    pre_grp: Grp,
    ccc_code: Option<u8>,
    prev_frame_ccc: Option<(u8, bool)>,
    contend: Option<Ps>,
    contend_rep: bool,
    low_since: Option<Ps>,
    low_reset: bool,
    d_chk_done: bool,
}

impl I3cMon {
    pub fn new() -> I3cMon {
        I3cMon {
            findings: Vec::new(),
            checks: 0,
            scl: true,
            sda: true,
            h: Drv::Z,
            d: Drv::Z,
            sda_pre: true,
            d_pre: Drv::Z,
            t_rise: 0,
            t_fall: 0,
            t_h_chg: 0,
            t_stop: None,
            t_start: None,
            hd_pending: false,
            started: false,
            in_frame: false,
            rise_n: 0,
            fall_n: 0,
            sh: 0,
            bit_pos: 0,
            addr_byte: 0,
            rd: false,
            bcast_frame: false,
            frame_sdr: false,
            sdr_seen: false,
            ack: false,
            bytes: Vec::new(),
            last_who_dev: false,
            last_t0_dev: false,
            last_clock_pp: false,
            od_flagged: false,
            ibi_frame: false,
            ibi_done_bytes: 0,
            i3c: false,
            pec_en: false,
            par_dis: false,
            ibi_en: false,
            grp: Grp::None,
            pre_grp: Grp::None,
            ccc_code: None,
            prev_frame_ccc: None,
            contend: None,
            contend_rep: false,
            low_since: None,
            low_reset: false,
            d_chk_done: false,
        }
    }

    /// The mode the monitor has rebuilt from the CCCs on the wire.
    pub fn i3c_mode(&self) -> bool {
        self.i3c
    }
    pub fn pec_enabled(&self) -> bool {
        self.pec_en
    }

    pub fn checks(&self) -> u64 {
        self.checks
    }
    pub fn take_findings(&mut self) -> Vec<Fnd> {
        std::mem::take(&mut self.findings)
    }
    fn v(&mut self, r: I3cRule, t: Ps, msg: String) {
        self.findings.push(Finding { rule: r, t_ps: t, msg });
    }
    fn ok(&mut self) {
        self.checks += 1;
    }

    /// In the open-drain phase: the address byte and its ACK clock (the first 9 clocks after a START).
    fn od_phase(&self) -> bool {
        self.in_frame && self.fall_n < 9
    }
    fn pp_clock(&self) -> bool {
        self.in_frame && self.rise_n > 9 && self.frame_sdr
    }

    /// One observation: the time, SCL, the resolved SDA and the SDA drives of the controller (`h`) and of the devices together (`d`).
    pub fn observe(&mut self, t: Ps, scl: bool, sda: bool, h: Drv, d: Drv) {
        if !self.started {
            self.started = true;
            self.scl = scl;
            self.sda = sda;
            self.sda_pre = sda;
            self.h = h;
            self.d = d;
            return;
        }
        // contention that lasts (a delta-cycle overlap at one instant is not contention)
        let cont = (h.high_pp() && d.low()) || (h.low() && d.high_pp());
        if cont {
            if self.contend.is_none() {
                self.contend = Some(t);
            }
            if let Some(s) = self.contend
                && t - s >= 1000
                && !self.contend_rep
            {
                self.contend_rep = true;
                self.v(I3cRule::D3, s, "SDA driven high push-pull and low at the same time".to_string());
            }
        } else {
            if let Some(s) = self.contend
                && t - s >= 1000
                && !self.contend_rep
            {
                self.v(I3cRule::D3, s, "SDA driven high push-pull and low at the same time".to_string());
            }
            self.contend = None;
            self.contend_rep = false;
        }
        // SCL low for tTIMEOUT: the protocol state is back at power-on
        if !scl {
            if self.low_since.is_none() {
                self.low_since = Some(t);
            }
            if let Some(s) = self.low_since
                && t - s >= lim("ttimeout_max_ps", 50_000_000_000)
                && !self.low_reset
            {
                self.low_reset = true;
                self.i3c = false;
                self.pec_en = false;
                self.par_dis = false;
                self.ibi_en = false;
            }
        } else {
            self.low_since = None;
            self.low_reset = false;
        }
        // drive changes
        if h != self.h {
            self.t_h_chg = t;
            if h.high_pp() && self.od_phase() && !self.od_flagged {
                self.od_flagged = true;
                self.v(I3cRule::H8, t, format!("controller drives SDA high push-pull in the open-drain phase (clock {})", self.rise_n));
            }
        }
        if d != self.d {
            if d.high_pp() && self.od_phase() && !self.ibi_frame && !self.od_flagged {
                self.od_flagged = true;
                self.v(I3cRule::D2, t, "device drives SDA high push-pull in the open-drain phase".to_string());
            }
            // tDOUT / tHD:DAT: the first device change after an SCL fall
            if !scl && self.in_frame && !self.d_chk_done && (d.oe || self.d.oe) {
                let dt = t - self.t_fall;
                let pp = self.frame_sdr && self.fall_n >= 9;
                let max = if pp { lim("tdout_max_ps", 12_000) } else { lim("thddat_max_ps", 350_000) };
                let min = lim("tdout_min_ps", 500);
                self.ok();
                if dt < min || dt > max {
                    self.v(I3cRule::D1, t, format!("device SDA changed {dt} ps after the SCL fall (limit {min} ... {max} ps)"));
                }
                self.d_chk_done = true;
            }
        }
        let (was_scl, was_sda) = (self.scl, self.sda);
        // pin events
        if !was_scl && scl {
            self.on_rise(t, sda);
        } else if was_scl && !scl {
            self.on_fall(t);
        } else if was_scl && scl && was_sda != sda {
            if !sda {
                self.on_start(t, d);
            } else {
                self.on_stop(t);
            }
        }
        if !scl {
            self.sda_pre = sda;
            self.d_pre = d;
        }
        self.scl = scl;
        self.sda = sda;
        self.h = h;
        self.d = d;
    }

    fn on_start(&mut self, t: Ps, d: Drv) {
        let rep = self.in_frame;
        // the device that pulls SDA low while the bus is idle starts an in-band interrupt
        let ibi = !rep && d.low() && !self.h.low();
        if rep {
            let pp = self.last_clock_pp;
            let su = if pp { lim("tsu_sta_pp_ps", 19_200) } else { lim("tsu_sta_od_ps", 260_000) };
            self.ok();
            if t - self.t_rise < su {
                self.v(I3cRule::H3, t, format!("repeated START {} ps after the SCL rise (tSU:STA {su} ps)", t - self.t_rise));
            }
            self.end_frame(t, false);
        } else if let Some(s) = self.t_stop {
            self.ok();
            let tb = lim("tbuf_ps", 500_000);
            if !ibi && t - s < tb {
                self.v(I3cRule::H4, t, format!("START {} ps after the STOP (tBUF {tb} ps)", t - s));
            }
            if ibi {
                let ta = lim("taval_ps", 1_000_000);
                if t - s < ta {
                    self.v(I3cRule::D8, t, format!("interrupt request {} ps after the STOP (tAVAL {ta} ps)", t - s));
                }
            }
        }
        self.t_start = Some(t);
        self.hd_pending = true;
        self.in_frame = true;
        self.rise_n = 0;
        self.fall_n = 0;
        self.sh = 0;
        self.bit_pos = 0;
        self.bytes.clear();
        self.frame_sdr = false;
        self.sdr_seen = false;
        self.bcast_frame = false;
        self.ack = false;
        self.od_flagged = false;
        self.ibi_frame = ibi;
        self.ibi_done_bytes = 0;
        self.ccc_code = None;
        self.last_t0_dev = false;
        self.d_chk_done = false;
        if ibi && (!self.ibi_en || !self.i3c) {
            self.v(I3cRule::D8, t, format!("in-band interrupt request while {}", if self.i3c { "IBI is disabled" } else { "in I2C mode" }));
        }
    }

    fn on_stop(&mut self, t: Ps) {
        let pp = self.last_clock_pp;
        let su = if pp { lim("tsu_sto_pp_ps", 19_200) } else { lim("tsu_sto_od_ps", 260_000) };
        self.ok();
        if self.in_frame && t - self.t_rise < su {
            self.v(I3cRule::H3, t, format!("STOP {} ps after the SCL rise (tSU:STO {su} ps)", t - self.t_rise));
        }
        if self.in_frame {
            self.end_frame(t, true);
        }
        self.in_frame = false;
        self.t_stop = Some(t);
        self.grp = Grp::None;
        self.prev_frame_ccc = None;
    }

    fn on_fall(&mut self, t: Ps) {
        if self.hd_pending {
            self.hd_pending = false;
            if let Some(s) = self.t_start {
                let pp = self.last_clock_pp;
                let hd = if pp { lim("thd_sta_pp_ps", 38_400) } else { lim("thd_sta_od_ps", 260_000) };
                self.ok();
                if t - s < hd {
                    self.v(I3cRule::H3, t, format!("SCL fall {} ps after the START (tHD:STA {hd} ps)", t - s));
                }
            }
        } else if self.in_frame {
            self.fall_n += 1;
            let pp = self.pp_clock();
            let hi = if pp { lim("thigh_pp_ps", 35_000) } else { lim("thigh_od_ps", 260_000) };
            self.ok();
            if t - self.t_rise < hi {
                self.v(I3cRule::H2, t, format!("SCL high {} ps (tHIGH {hi} ps) after clock {}", t - self.t_rise, self.rise_n));
            }
        }
        self.t_fall = t;
        self.d_chk_done = false;
    }

    fn on_rise(&mut self, t: Ps, _sda: bool) {
        if !self.in_frame {
            self.t_rise = t;
            return;
        }
        let bit = self.sda_pre;
        self.rise_n += 1;
        // the clock mode of this clock
        let pp = self.pp_clock() || (self.rise_n > 9 && (self.d_pre.high_pp() || self.h.high_pp()));
        if self.rise_n > 9 && (self.h.high_pp() || self.d_pre.high_pp()) {
            self.frame_sdr = true;
            self.sdr_seen = true;
        }
        let lo = if pp && self.rise_n > 9 { lim("tlow_pp_ps", 35_000) } else { lim("tlow_od_ps", 500_000) };
        self.ok();
        if !self.hd_pending && t - self.t_fall < lo {
            self.v(I3cRule::H1, t, format!("SCL low {} ps (tLOW {lo} ps) clock {}", t - self.t_fall, self.rise_n));
        }
        // controller data set-up
        if self.h.oe && self.t_h_chg > self.t_fall {
            let su = if pp && self.rise_n > 9 { lim("tsu_dat_pp_ps", 8_000) } else { lim("tsu_dat_od_ps", 50_000) };
            self.ok();
            if t - self.t_h_chg < su {
                self.v(I3cRule::H5, t, format!("controller SDA changed {} ps before the SCL rise (tSU:DAT {su} ps) clock {}", t - self.t_h_chg, self.rise_n));
            }
        }
        self.last_clock_pp = pp && self.rise_n > 9;
        self.t_rise = t;
        self.decode(t, bit);
    }

    fn decode(&mut self, t: Ps, bit: bool) {
        let n = self.rise_n;
        if n <= 8 {
            self.sh = self.sh << 1 | u8::from(bit);
            if n == 8 {
                self.addr_byte = self.sh;
                self.rd = self.sh & 1 == 1;
                self.bcast_frame = self.sh == 0xFC;
            }
            return;
        }
        if n == 9 {
            self.ack = !bit;
            if self.ibi_frame {
                return;
            }
            if self.ack && (self.bcast_frame || self.i3c) {
                self.frame_sdr = true;
            }
            if self.ack && self.bcast_frame {
                self.sdr_seen = true;
            }
            self.sh = 0;
            self.bit_pos = 0;
            self.classify_frame(t);
            return;
        }
        // data clocks: 9 per byte
        self.bit_pos += 1;
        if self.bit_pos <= 8 {
            self.sh = self.sh << 1 | u8::from(bit);
            return;
        }
        // the ninth clock of a byte: T bit (SDR) or ACK (I2C mode)
        self.bit_pos = 0;
        let b = self.sh;
        self.sh = 0;
        let from_dev = self.rd && !self.bcast_frame || self.ibi_frame;
        let tbit = if from_dev && self.d_pre.oe { self.d_pre.v } else { bit };
        if self.last_t0_dev {
            // the device ended the burst with T = 0 but the controller keeps clocking
            self.v(I3cRule::D4, t, "clock after a device byte with T = 0".to_string());
            self.last_t0_dev = false;
        }
        if self.sdr_seen {
            self.ok();
            self.bytes.push(b);
            if from_dev {
                if self.ibi_frame {
                    if self.ibi_done_bytes == 0 && b != 0x00 {
                        self.v(I3cRule::D8, t, format!("interrupt data starts with {b:#04x}, not the MDB 0x00"));
                    }
                    self.ibi_done_bytes += 1;
                }
                self.last_who_dev = true;
                if !tbit {
                    self.last_t0_dev = true;
                }
            } else {
                self.last_who_dev = false;
                if !self.par_dis && tbit != t_bit(b) {
                    self.v(I3cRule::H6, t, format!("byte {b:#04x} with T = {} (odd parity requires {})", u8::from(tbit), u8::from(t_bit(b))));
                }
            }
        }
    }

    /// A CCC frame names its code with the first byte; frames are classified at the first data clocks of the next byte.
    fn classify_frame(&mut self, t: Ps) {
        let k = if self.ibi_frame {
            return;
        } else if self.bcast_frame {
            Grp::Bcast
        } else {
            Grp::Private
        };
        // a repeated START opens a new frame inside a group
        self.pre_grp = self.grp;
        if self.grp != Grp::None {
            let bad = matches!((self.grp, k), (Grp::Bcast, Grp::Private) | (Grp::Private, Grp::Bcast));
            if bad {
                self.v(I3cRule::H9, t, format!("repeated START between {:?} and {:?} transactions (a STOP is required)", self.grp, k));
            }
        }
        // the group of this frame is fixed once the CCC code is known (end_frame)
        self.grp = k;
    }

    /// Frame end at STOP (`stop`) or at a repeated START: PEC, CCC effects, STOP-required rules.
    fn end_frame(&mut self, t: Ps, stop: bool) {
        if self.ibi_frame || !self.sdr_seen && !self.bcast_frame {
            self.ibi_frame = false;
            return;
        }
        let bytes = std::mem::take(&mut self.bytes);
        let mut code_b: Option<u8> = None;
        let mut payload: Vec<u8> = Vec::new();
        let mut cover_addr: Option<u8> = None;
        let mut exempt = false;
        if self.bcast_frame {
            if let Some((&c, rest)) = bytes.split_first() {
                code_b = Some(c);
                payload = rest.to_vec();
                exempt = matches!(c, ccc::SETAASA | ccc::SETHID | code::SETBUSCON) || c >= 0x80;
            }
        } else {
            cover_addr = Some(self.addr_byte);
            payload = bytes.clone();
            if let Some(c) = self.prev_frame_ccc {
                code_b = Some(c.0);
                exempt = false;
            }
        }
        // PEC of the frame
        if self.pec_en && !exempt && !payload.is_empty() {
            let (cover, last) = payload.split_at(payload.len() - 1);
            let mut c = Vec::new();
            if let Some(a) = cover_addr {
                c.push(a);
            } else if let Some(cc) = code_b {
                c.push(cc);
            }
            c.extend_from_slice(cover);
            let want = crc8(&c);
            self.ok();
            if last[0] != want {
                let r = if self.last_who_dev { I3cRule::D5 } else { I3cRule::H7 };
                self.v(r, t, format!("PEC {:#04x}, the CRC-8 of the message is {want:#04x}", last[0]));
            }
            payload.pop();
        }
        // CCC effects and the STOP-required rules
        if self.bcast_frame {
            if let Some(c) = code_b {
                self.apply_ccc(c, &payload);
                if self.pre_grp == Grp::Direct && c < 0x80 {
                    self.v(I3cRule::H9, t, format!("broadcast CCC {c:#04x} after a direct CCC without a STOP"));
                }
                if !stop && matches!(c, ccc::ENEC_B | ccc::DISEC_B | ccc::RSTDAA | ccc::SETAASA | ccc::SETHID) {
                    self.v(I3cRule::H9, t, format!("repeated START after CCC {c:#04x} (a STOP is required)"));
                }
                self.ok();
                if c >= 0x80 {
                    self.prev_frame_ccc = Some((c, true));
                    self.grp = Grp::Direct;
                } else {
                    self.prev_frame_ccc = None;
                    self.grp = Grp::Bcast;
                }
            }
        } else if let Some((c, _)) = self.prev_frame_ccc.take() {
            self.apply_ccc(c, &payload);
            if !stop && matches!(c, ccc::ENEC_D | ccc::DISEC_D) {
                // direct ENEC / DISEC may be followed by another direct CCC by a repeated START
            }
            self.grp = Grp::Direct;
        }
    }

    fn apply_ccc(&mut self, c: u8, p: &[u8]) {
        match c {
            ccc::SETAASA => self.i3c = true,
            ccc::RSTDAA => {
                self.i3c = false;
                self.pec_en = false;
                self.par_dis = false;
                self.ibi_en = false;
            }
            ccc::ENEC_B | ccc::ENEC_D => {
                if p.first().is_some_and(|b| b & 1 == 1) {
                    self.ibi_en = true;
                }
            }
            ccc::DISEC_B | ccc::DISEC_D => {
                if p.first().is_some_and(|b| b & 1 == 1) {
                    self.ibi_en = false;
                }
            }
            code::DEVCTRL => {
                if p.len() >= 2 && p[0] >> 5 == 0b111 && p[0] & 1 == 0 {
                    let start = usize::from((p[0] >> 3) & 3);
                    for (k, &b) in p[2..].iter().enumerate() {
                        if start + k == 0 {
                            self.pec_en = b & 0x80 != 0;
                            self.par_dis = b & 0x40 != 0;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// End of the run.
    pub fn finish(&mut self, t: Ps) {
        if self.in_frame {
            // an unterminated frame is not judged
            let _ = t;
        }
    }
}

impl Default for I3cMon {
    fn default() -> Self {
        I3cMon::new()
    }
}
