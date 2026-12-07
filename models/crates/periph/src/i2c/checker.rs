// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The I2C bus checker: UM10204 rev 7.0 timing rules (Tables 11 and 13) and protocol rules (section 3.1) as named [`Rule`]s.
//!
//! Hs-mode (UM10204 5.3): [`Checker::new_dual`] knows both the F/S and the Hs timing set. It follows the sequence `S 0000 1XXX A`
//! (controller code, not acknowledged, judged with the F/S timing), then switches to the Hs timing set at the repeated START (the
//! SCL LOW before it is still F/S) and back to the F/S set at the STOP; between them it also applies the 1:2 HIGH:LOW rule and
//! forbids a second controller code after the Sr.
//!
//! The checker is a passive observer of the resolved SDA / SCL levels. Call [`Checker::eval`] with the simulation time whenever
//! either level may have changed (calls with unchanged levels are no-ops). Defined here: when SCL and SDA change in the same
//! evaluation the SCL edge is processed first, then the SDA edge against the new SCL level (so SDA changing together with an SCL
//! rise is a START/STOP at tSU = 0, and together with an SCL fall is a data change at tHD;DAT = 0).

use super::timing::Timing;
use crate::{Ps, Violation, rule_enum};

rule_enum! {
    /// An I2C bus rule. IDs `I2C-T*` are timing (UM10204 section 6), `I2C-P*` protocol (section 3.1, 5.3).
    pub enum Rule {
        TsuSta => ("I2C-T1", "UM10204 Table 11 / 13 tSU;STA", "SDA falls for a repeated START at least tSU;STA after SCL rose"),
        ThdSta => ("I2C-T2", "UM10204 Table 11 / 13 tHD;STA", "SCL falls at least tHD;STA after the (repeated) START"),
        Tlow => ("I2C-T3", "UM10204 Table 11 / 13 tLOW", "SCL stays LOW at least tLOW"),
        Thigh => ("I2C-T4", "UM10204 Table 11 / 13 tHIGH", "SCL stays HIGH at least tHIGH (high phases that contain a START are covered by tSU;STA + tHD;STA)"),
        TsuDat => ("I2C-T5", "UM10204 Table 11 / 13 tSU;DAT", "an SDA data change precedes the SCL rise by at least tSU;DAT"),
        ThdDatMax => ("I2C-T6", "UM10204 Table 13 tHD;DAT max (Hs-mode)", "Hs-mode: the SDA data change follows the SCL fall within tHD;DAT max (Table 11's minimum is 0 and cannot fail)"),
        TvdDat => ("I2C-T7", "UM10204 Table 11 tVD;DAT max", "F/S/Fm+: SDA data is valid within tVD;DAT max after the SCL fall (assuming the LOW period is not stretched, note [3])"),
        TvdAck => ("I2C-T8", "UM10204 Table 11 tVD;ACK max", "F/S/Fm+: the acknowledge bit is valid within tVD;ACK max after the SCL fall (assuming no stretching)"),
        TsuSto => ("I2C-T9", "UM10204 Table 11 / 13 tSU;STO", "SDA rises for a STOP at least tSU;STO after SCL rose"),
        Tbuf => ("I2C-T10", "UM10204 Table 11 tBUF", "a START follows a STOP by at least tBUF (not specified for Hs-mode)"),
        ByteLen => ("I2C-P1", "UM10204 3.1.5, 3.1.4", "every byte is eight bits plus the acknowledge clock: a START, repeated START or STOP does not occur inside a byte"),
        StartByteAcked => ("I2C-P2", "UM10204 3.1.15, Table 4 note [2]", "the START byte 0000 0001 is not acknowledged (dummy acknowledge stays HIGH)"),
        CbusAcked => ("I2C-P3", "UM10204 3.1.12, Table 4 note [3]", "an address byte 0000 001x (CBUS) is not acknowledged by I2C-bus devices"),
        HsCodeAcked => ("I2C-P4", "UM10204 5.3.2", "an Hs-mode controller code 0000 1XXX is followed by a not-acknowledge"),
        TenBitReadHeader => ("I2C-P5", "UM10204 3.1.11", "a 10-bit read header 1111 0XX1 follows a repeated START after the same XX was addressed for write"),
        GcSecondZero => ("I2C-P6", "UM10204 3.1.13", "the second byte after the general call address is not 0000 0000"),
        NackContinue => ("I2C-P7", "UM10204 3.1.6", "after a not-acknowledge the controller generates a STOP or repeated START, not another clock pulse"),
        HsCodeInHs => ("I2C-P8", "UM10204 5.3.2", "the first byte after the repeated START that follows an Hs-mode controller code is a target address, not another controller code 0000 1XXX (needs the dual checker)"),
        HsRatio => ("I2C-T11", "UM10204 5.3.1 (SCLH HIGH to LOW ratio of 1 to 2), tolerance defined here", "in Hs-mode (between the controller code's repeated START and the STOP) each SCL HIGH period is at most 5/8 of the LOW period that follows it (needs the dual checker)"),
    }
}

/// A decoded bus event, recorded for scoreboards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Start,
    Repeated,
    /// A byte and whether it was acknowledged (SDA LOW during the ninth clock).
    Byte { value: u8, ack: bool },
    Stop,
}

/// A decoded transaction: the events from a START to a STOP.
pub type Violations = Vec<Violation<Rule>>;

#[derive(Debug)]
pub struct Checker {
    t: Timing,
    /// The F/S timing set of a dual checker (restored at the STOP) and its Hs set.
    fs_t: Timing,
    hs_t: Option<Timing>,
    /// `S 0000 1XXX A` seen: the next repeated START enters Hs timing.
    hs_pending: bool,
    hs_active: bool,
    /// Instants of the switches: (time, true = into Hs, false = back to F/S).
    pub hs_switches: Vec<(Ps, bool)>,
    /// The length of the last SCL HIGH period that held no START (for the ratio rule).
    last_high: Option<Ps>,
    /// F/S/Fm+: apply tVD;DAT / tVD;ACK (the low phase is assumed not to be stretched).
    pub assume_no_stretch: bool,
    scl: bool,
    sda: bool,
    last_rise: Option<Ps>,
    last_fall: Option<Ps>,
    last_stop: Option<Ps>,
    start_t: Option<Ps>,
    start_in_phase: bool,
    /// The last SDA change that happened while SCL was LOW.
    last_data_change: Option<Ps>,
    in_txn: bool,
    pulses: u32,
    cur: u8,
    byte_idx: u32,
    first: u8,
    prev_nack: bool,
    ten_prev: Option<u8>,
    ten_pending: Option<u8>,
    pub events: Vec<Event>,
    pub violations: Violations,
}

impl Checker {
    pub fn new(t: Timing) -> Checker {
        Checker {
            t,
            fs_t: t,
            hs_t: None,
            hs_pending: false,
            hs_active: false,
            hs_switches: Vec::new(),
            last_high: None,
            assume_no_stretch: true,
            scl: true,
            sda: true,
            last_rise: None,
            last_fall: None,
            last_stop: None,
            start_t: None,
            start_in_phase: false,
            last_data_change: None,
            in_txn: false,
            pulses: 0,
            cur: 0,
            byte_idx: 0,
            first: 0,
            prev_nack: false,
            ten_prev: None,
            ten_pending: None,
            events: Vec::new(),
            violations: Vec::new(),
        }
    }

    /// A checker for a bus with Hs-mode controllers: `fs` is the timing of F/S transfers and of the controller code, `hs` the
    /// Hs-mode column used between the repeated START after the code and the STOP.
    pub fn new_dual(fs: Timing, hs: Timing) -> Checker {
        let mut c = Checker::new(fs);
        c.hs_t = Some(hs);
        c
    }

    /// The timing set in force.
    pub fn timing(&self) -> &Timing {
        &self.t
    }

    /// In Hs timing (a dual checker between the Sr after a controller code and the STOP).
    pub fn hs_active(&self) -> bool {
        self.hs_active
    }

    fn v(&mut self, rule: Rule, t: Ps, msg: String) {
        self.violations.push(Violation { rule, t, msg });
    }

    /// Check that `t - since >= min`, reporting `rule` otherwise.
    fn min_gap(&mut self, rule: Rule, t: Ps, since: Option<Ps>, min: Ps, what: &str) {
        if min == 0 {
            return;
        }
        if let Some(s) = since {
            let d = t.saturating_sub(s);
            if d < min {
                self.v(rule, t, format!("{what}: {d} ps < min {min} ps"));
            }
        }
    }

    /// Observe the bus levels at time `t`.
    pub fn eval(&mut self, t: Ps, scl: bool, sda: bool) {
        if scl != self.scl {
            if scl {
                self.scl_rise(t);
            } else {
                self.scl_fall(t);
            }
            self.scl = scl;
        }
        if sda != self.sda {
            if self.scl {
                if sda { self.stop(t) } else { self.start(t) }
            } else {
                self.data_change(t);
            }
            self.sda = sda;
        }
    }

    fn scl_rise(&mut self, t: Ps) {
        let tm = self.t;
        self.min_gap(Rule::Tlow, t, self.last_fall, tm.tlow, "SCL LOW period");
        if self.hs_active
            && let (Some(h), Some(f)) = (self.last_high, self.last_fall)
        {
            let low = t.saturating_sub(f);
            if h * 8 > low * 5 {
                self.v(Rule::HsRatio, t, format!("Hs-mode SCL HIGH {h} ps against the LOW {low} ps that follows: more than 5/8"));
            }
        }
        if self.in_txn {
            self.min_gap(Rule::TsuDat, t, self.last_data_change.filter(|d| self.last_fall.is_none_or(|f| *d >= f)), tm.tsu_dat, "SDA data set-up");
            self.pulses += 1;
        }
        self.last_rise = Some(t);
        self.start_in_phase = false;
    }

    fn scl_fall(&mut self, t: Ps) {
        let tm = self.t;
        if !self.start_in_phase {
            self.min_gap(Rule::Thigh, t, self.last_rise, tm.thigh, "SCL HIGH period");
            self.last_high = self.last_rise.map(|r| t.saturating_sub(r));
        } else {
            self.last_high = None;
            self.min_gap(Rule::ThdSta, t, self.start_t, tm.thd_sta, "START hold");
        }
        if self.in_txn && self.pulses > 0 && !self.start_in_phase {
            // a clock pulse that ends without a START or STOP in its HIGH phase is a real pulse (the SCL rise of a repeated START
            // or STOP preamble looks the same until SDA moves, so the judgement is made here)
            if self.prev_nack {
                self.v(Rule::NackContinue, t, "another clock pulse follows a not-acknowledge".into());
                self.prev_nack = false;
            }
            // the bit of the clock pulse that ends here is the SDA level right now (before any change at this instant)
            self.decode_bit(t);
        }
        self.start_in_phase = false;
        self.last_fall = Some(t);
    }

    fn decode_bit(&mut self, t: Ps) {
        let p = self.pulses % 9;
        if p != 0 {
            self.cur = (self.cur << 1) | u8::from(self.sda);
            return;
        }
        let ack = !self.sda;
        let value = self.cur;
        self.cur = 0;
        self.events.push(Event::Byte { value, ack });
        if self.byte_idx == 0 {
            self.first = value;
            self.address_byte(t, value, ack);
        } else if self.byte_idx == 1 && self.first == 0 && value == 0 {
            self.v(Rule::GcSecondZero, t, "general call second byte 0x00".into());
        } else if self.byte_idx == 1 {
            // the second byte of a 10-bit write header
            if let Some(xx) = self.ten_pending.take() {
                self.ten_prev = Some(xx);
            }
        }
        self.byte_idx += 1;
        self.prev_nack = !ack;
    }

    fn address_byte(&mut self, t: Ps, value: u8, ack: bool) {
        if value == 0x01 && ack {
            self.v(Rule::StartByteAcked, t, "START byte 0x01 acknowledged".into());
        }
        if value >> 1 == 0x01 && ack {
            self.v(Rule::CbusAcked, t, format!("CBUS address byte {value:#04x} acknowledged"));
        }
        if value >> 3 == 0x01 && ack {
            self.v(Rule::HsCodeAcked, t, format!("Hs controller code {value:#04x} acknowledged"));
        }
        if value >> 3 == 0x01 {
            if self.hs_active {
                self.v(Rule::HsCodeInHs, t, format!("controller code {value:#04x} after the repeated START of an Hs-mode transfer"));
            } else if !ack && self.hs_t.is_some() {
                self.hs_pending = true;
            }
        }
        if value >> 3 == 0b11110 {
            let xx = (value >> 1) & 3;
            if value & 1 == 0 {
                self.ten_pending = Some(xx);
            } else if self.ten_prev != Some(xx) {
                self.v(Rule::TenBitReadHeader, t, format!("10-bit read header {value:#04x} without a matching write header"));
            }
        }
    }

    /// Clock pulses completed before a START or STOP: the SCL rise that precedes the SDA change in the same HIGH phase is the
    /// START/STOP preamble, not a data clock (unless the phase already holds a START, which has no such rise).
    fn completed_pulses(&self) -> u32 {
        if self.start_in_phase { self.pulses } else { self.pulses.saturating_sub(1) }
    }

    fn start(&mut self, t: Ps) {
        if self.hs_pending {
            // the repeated START after the not-acknowledged controller code: Hs timing from here (tH was before it)
            self.hs_pending = false;
            if let Some(h) = self.hs_t {
                self.t = h;
                self.hs_active = true;
                self.hs_switches.push((t, true));
            }
        }
        let tm = self.t;
        if self.in_txn {
            let done = self.completed_pulses();
            if !done.is_multiple_of(9) {
                self.v(Rule::ByteLen, t, format!("repeated START after {} clock pulses of a byte", done % 9));
            }
            self.min_gap(Rule::TsuSta, t, self.last_rise, tm.tsu_sta, "repeated START set-up");
            self.events.push(Event::Repeated);
        } else {
            self.min_gap(Rule::Tbuf, t, self.last_stop, tm.tbuf, "bus free time");
            self.events.push(Event::Start);
            self.ten_prev = None;
        }
        self.in_txn = true;
        self.pulses = 0;
        self.cur = 0;
        self.byte_idx = 0;
        self.prev_nack = false;
        self.ten_pending = None;
        self.start_t = Some(t);
        self.start_in_phase = true;
    }

    fn stop(&mut self, t: Ps) {
        let tm = self.t;
        if self.in_txn {
            let done = self.completed_pulses();
            if !done.is_multiple_of(9) {
                self.v(Rule::ByteLen, t, format!("STOP after {} clock pulses of a byte", done % 9));
            }
            self.min_gap(Rule::TsuSto, t, self.last_rise, tm.tsu_sto, "STOP set-up");
            self.events.push(Event::Stop);
        }
        self.hs_pending = false;
        if self.hs_active {
            // the STOP of an Hs-mode transfer brings the bus back to F/S-mode (UM10204 5.3.3: tFS)
            self.hs_active = false;
            self.t = self.fs_t;
            self.hs_switches.push((t, false));
        }
        self.in_txn = false;
        self.last_stop = Some(t);
    }

    fn data_change(&mut self, t: Ps) {
        self.last_data_change = Some(t);
        // every SDA change in the LOW phase is judged (a transmitter's release and the receiver's acknowledge both count)
        if self.in_txn {
            let since = t.saturating_sub(self.last_fall.unwrap_or(t));
            let tm = self.t;
            if let Some(m) = tm.thd_dat_max
                && since > m
            {
                self.v(Rule::ThdDatMax, t, format!("SDA changed {since} ps after the SCL fall > max {m} ps"));
            }
            if self.assume_no_stretch {
                // the change that precedes the ninth clock carries the acknowledge
                let ack_slot = self.pulses % 9 == 8;
                if ack_slot {
                    if let Some(m) = tm.tvd_ack_max
                        && since > m
                    {
                        self.v(Rule::TvdAck, t, format!("acknowledge valid {since} ps after the SCL fall > max {m} ps"));
                    }
                } else if let Some(m) = tm.tvd_dat_max
                    && since > m
                {
                    self.v(Rule::TvdDat, t, format!("data valid {since} ps after the SCL fall > max {m} ps"));
                }
            }
        }
    }

    /// The transactions seen so far (each from START to STOP, repeated STARTs kept inside).
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    pub fn take_violations(&mut self) -> Violations {
        std::mem::take(&mut self.violations)
    }
}
