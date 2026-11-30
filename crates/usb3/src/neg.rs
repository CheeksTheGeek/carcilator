// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SuperSpeedPlus capability negotiation signalling (USB 3.2 6.9.4, 6.9.5, 7.5.4.3..7.5.4.6): the SCD1 / SCD2 burst trains of Polling.LFPS / Polling.LFPSPlus and the LFPS
//! based PWM messages (LBPM) of Polling.PortMatch / Polling.PortConfig. Everything here is pure: the transmit side builds `(level, ticks)` segments in picoseconds, the receive
//! side decodes burst lengths and burst-to-burst intervals; the MAC (`mac.rs`) and the checker (`checker.rs`) both use the same constants.

use std::collections::VecDeque;

/// SCD1 = 0010b and SCD2 = 1101b, transmitted LSb first (6.9.4.2): the first logic value on the line is bit 0.
pub const SCD1: [bool; 4] = [false, true, false, false];
pub const SCD2: [bool; 4] = [true, false, true, true];

/// Logic value of a Polling.LFPS `tRepeat` in ps (Table 6-32): 6..9 us = 0, 11..14 us = 1, 9..11 us illegal (the guard band; ordinary Polling.LFPS at the 10 us typical lies in it).
pub fn bit_of_repeat_ps(ps: u64) -> Option<bool> {
    match ps {
        6_000_000..=9_000_000 => Some(false),
        11_000_000..=14_000_000 => Some(true),
        _ => None,
    }
}

/// tRepeat (ps) the transmitter uses for a logic value (the middle of the band, defined here).
pub fn repeat_ps(bit: bool) -> u64 {
    if bit { 12_500_000 } else { 7_500_000 }
}

/// An end-of-SCD burst is longer than 28 us (Figure 6-36 (c)) and followed by at least 2 x 14 us of electrical idle; the transmitter uses 30 us and 30 us (defined here).
pub const END_SCD_BURST_PS: u64 = 30_000_000;
pub const END_SCD_IDLE_PS: u64 = 30_000_000;
pub const END_SCD_MIN_PS: u64 = 28_000_000;

/// tPWM typical (Table 6-33, 2.0..2.4 us); logic 0 = 1/3 LFPS then idle, logic 1 = 2/3 LFPS then idle, the delimiter one tPWM of LFPS then one tPWM of idle.
pub const PWM_PS: u64 = 2_200_000;

/// Burst length (ps) the transmitter uses for a logic value / the delimiter.
pub fn lbps_burst_ps(bit: Lb) -> u64 {
    match bit {
        Lb::Zero => PWM_PS / 3,
        Lb::One => PWM_PS * 2 / 3,
        Lb::Delim => PWM_PS,
    }
}

/// What one LBPS burst is, by its length (receive limits of Table 6-33: logic 0 0.45..0.85 us, logic 1 1.28..1.85 us; a delimiter is a full tPWM, 2.0 us and above).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lb {
    Zero,
    One,
    Delim,
}

pub fn lb_of_burst_ps(len: u64) -> Option<Lb> {
    match len {
        450_000..=850_000 => Some(Lb::Zero),
        1_280_000..=1_850_000 => Some(Lb::One),
        1_950_000..=2_600_000 => Some(Lb::Delim),
        _ => None,
    }
}

/// PHY capability of the single-lane models: `true` = Gen 2x1 (b3:b2 = 01), `false` = Gen 1x1 (00). Table 7-13: b1:b0 = 00, b6 = 0 (single lane), everything else reserved zero.
pub fn cap_byte(gen2: bool) -> u8 {
    if gen2 { 0x04 } else { 0x00 }
}

/// PHY Capability LBPM of a port that may be dual-lane (Table 7-13: b6 = 1 dual-lane): `gen2` = b3:b2 01b (10 Gb/s), `x2` = b6.
pub fn cap_byte2(gen2: bool, x2: bool) -> u8 {
    cap_byte(gen2) | if x2 { 0x40 } else { 0 }
}

/// The PHY capability a port that fell back from `cap` advertises next (Table 7-15 and 7.5.4.5.1): Gen 2x2 -> Gen 2x1 -> Gen 1x2 -> Gen 1x1 (`(gen2, x2)`); Gen 2x1 and
/// Gen 1x2 go to Gen 1x1. `None` below Gen 1x1 (Gen 1x1 falls to USB 2.0 or Compliance, 7.5.4.8.2).
pub fn fallback(cap: (bool, bool)) -> Option<(bool, bool)> {
    match cap {
        (true, true) => Some((true, false)),
        (true, false) => Some((false, true)),
        (false, true) => Some((false, false)),
        (false, false) => None,
    }
}

/// PHY Ready LBPM of a single-lane port: b1:b0 = 01, re-timer count 0, bit 6 (DFP / UFP) and bit 7 are x2 only and zero.
pub const READY_BYTE: u8 = 0x01;

/// What an LBPM byte announces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lbpm {
    /// PHY Capability LBPM: speed (`true` = 10 Gb/s), dual lane.
    Cap { gen2: bool, x2: bool },
    Ready,
    /// A reserved type or a reserved field set.
    Bad,
}

pub fn decode_lbpm(b: u8) -> Lbpm {
    match b & 3 {
        0 => {
            let speed = (b >> 2) & 3;
            if speed > 1 || b & 0x30 != 0 || b & 0x80 != 0 {
                Lbpm::Bad
            } else {
                Lbpm::Cap { gen2: speed == 1, x2: b & 0x40 != 0 }
            }
        }
        1 => {
            // b4:b2 retimers (zero: none), b5 reserved, b6 x2 DFP / UFP, b7 DFP config
            if b & 0x3c != 0 { Lbpm::Bad } else { Lbpm::Ready }
        }
        _ => Lbpm::Bad,
    }
}

/// Start-up PHY capability match (Table 7-14): the common capability of two ports, per component the lower speed and the lower lane count.
pub fn startup_match(a: (bool, bool), b: (bool, bool)) -> (bool, bool) {
    (a.0 && b.0, a.1 && b.1)
}

/// A transmit segment: the line is LFPS (`on`) or electrical idle for `ticks`; `tag` is reported when the segment is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seg {
    pub on: bool,
    pub ticks: u64,
    pub tag: Tag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    None,
    /// The burst of an ordinary Polling.LFPS burst train.
    Plain,
    /// The burst of the last logic value of an SCD1 / SCD2.
    ScdLast,
    /// The final logic value of an LBPM.
    LbpmEnd,
}

/// The transmit script: a queue of segments played one tick at a time.
#[derive(Default)]
pub struct Script {
    q: VecDeque<Seg>,
    left: u64,
    on: bool,
}

impl Script {
    pub fn clear(&mut self) {
        self.q.clear();
        self.left = 0;
        self.on = false;
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty() && self.left == 0
    }
    pub fn push(&mut self, on: bool, ticks: u64, tag: Tag) {
        self.q.push_back(Seg { on, ticks: ticks.max(1), tag });
    }
    /// One tick: the level of this tick and the tag of a segment started now; `None` when the script is empty.
    pub fn tick(&mut self) -> Option<(bool, Tag)> {
        let mut tag = Tag::None;
        if self.left == 0 {
            let s = self.q.pop_front()?;
            self.left = s.ticks;
            self.on = s.on;
            tag = s.tag;
        }
        self.left -= 1;
        Some((self.on, tag))
    }
}

/// Receive side of the SCD train: logic values are decoded from the interval between consecutive burst starts; a 4-bit window equal to SCD1 or SCD2 (at any alignment)
/// is one received SCD, and the next one needs four further values.
#[derive(Default, Clone, Debug)]
pub struct ScdRx {
    win: [bool; 4],
    n: u8,
    since: u8,
    prev_start: Option<u64>,
    pub scd1: u32,
    pub scd2: u32,
}

impl ScdRx {
    pub fn reset_train(&mut self) {
        self.n = 0;
        self.since = 0;
        self.prev_start = None;
    }
    /// A burst of `len_ps` starting at `start_ps`; returns `Some(1)` / `Some(2)` when it completes an SCD1 / SCD2.
    pub fn burst(&mut self, start_ps: u64, len_ps: u64) -> Option<u8> {
        // the interval up to the start of this burst decodes the previous burst's logic value, also when this burst is the end-of-SCD burst
        let r = self.decode(start_ps);
        if len_ps > END_SCD_MIN_PS {
            self.reset_train();
        }
        r
    }

    fn decode(&mut self, start_ps: u64) -> Option<u8> {
        let prev = self.prev_start.replace(start_ps)?;
        match bit_of_repeat_ps(start_ps - prev) {
            None => {
                self.n = 0;
                self.since = 0;
                None
            }
            Some(b) => {
                self.win = [self.win[1], self.win[2], self.win[3], b];
                self.n = (self.n + 1).min(4);
                self.since = (self.since + 1).min(4);
                if self.n == 4 && self.since >= 4 {
                    let k = if self.win == SCD1 {
                        1
                    } else if self.win == SCD2 {
                        2
                    } else {
                        return None;
                    };
                    self.since = 0;
                    if k == 1 { self.scd1 += 1 } else { self.scd2 += 1 }
                    return Some(k);
                }
                None
            }
        }
    }
}

/// Receive side of LBPM: `Delim`, eight logic values, `Delim` ... delivers a byte at the delimiter that follows eight values.
#[derive(Default, Clone, Debug)]
pub struct LbpmRx {
    n: u8,
    acc: u8,
    synced: bool,
}

impl LbpmRx {
    pub fn reset(&mut self) {
        *self = LbpmRx::default();
    }
    pub fn burst(&mut self, len_ps: u64) -> Option<u8> {
        match lb_of_burst_ps(len_ps) {
            Some(Lb::Delim) => {
                let r = if self.synced && self.n == 8 { Some(self.acc) } else { None };
                self.synced = true;
                self.n = 0;
                self.acc = 0;
                r
            }
            Some(b) if self.synced && self.n < 8 => {
                if b == Lb::One {
                    self.acc |= 1 << self.n;
                }
                self.n += 1;
                None
            }
            _ => {
                self.synced = false;
                self.n = 0;
                self.acc = 0;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(bits: &[bool], rx: &mut ScdRx, t: &mut u64) -> Vec<u8> {
        let mut got = Vec::new();
        for &b in bits {
            if let Some(k) = rx.burst(*t, 1_000_000) {
                got.push(k);
            }
            *t += repeat_ps(b);
        }
        got
    }

    #[test]
    fn scd_train_decodes_at_any_alignment() {
        let mut rx = ScdRx::default();
        let mut t = 0;
        let mut bits = Vec::new();
        for _ in 0..3 {
            bits.extend_from_slice(&SCD1);
        }
        for _ in 0..2 {
            bits.extend_from_slice(&SCD2);
        }
        let mut got = play(&bits, &mut rx, &mut t);
        // the last value is decoded by the burst that follows it (the end-of-SCD burst)
        got.extend(rx.burst(t, 30_000_000));
        assert_eq!(got, vec![1, 1, 1, 2, 2]);
        let mut rx2 = ScdRx::default();
        let mut t2 = 0;
        let got2 = play(&bits[1..], &mut rx2, &mut t2);
        assert!(!got2.is_empty());
    }

    #[test]
    fn plain_polling_lfps_is_not_an_scd() {
        let mut rx = ScdRx::default();
        for i in 0..40 {
            assert_eq!(rx.burst(i * 10_000_000, 1_000_000), None);
        }
    }

    #[test]
    fn lbpm_bytes_round_trip() {
        for byte in [0x00u8, 0x04, 0x01, 0xa5] {
            let mut rx = LbpmRx::default();
            let mut out = Vec::new();
            out.extend(rx.burst(PWM_PS));
            for _ in 0..2 {
                for i in 0..8 {
                    let b = if byte >> i & 1 == 1 { Lb::One } else { Lb::Zero };
                    out.extend(rx.burst(lbps_burst_ps(b)));
                }
                out.extend(rx.burst(PWM_PS));
            }
            assert_eq!(out, vec![byte, byte]);
        }
    }

    #[test]
    fn capability_bytes() {
        assert_eq!(decode_lbpm(cap_byte(true)), Lbpm::Cap { gen2: true, x2: false });
        assert_eq!(decode_lbpm(cap_byte(false)), Lbpm::Cap { gen2: false, x2: false });
        assert_eq!(decode_lbpm(READY_BYTE), Lbpm::Ready);
        assert_eq!(decode_lbpm(0x08), Lbpm::Bad);
        assert_eq!(startup_match((true, true), (true, false)), (true, false));
        assert_eq!(startup_match((false, true), (true, false)), (false, false));
    }
}
