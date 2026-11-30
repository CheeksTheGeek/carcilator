// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sink side of the Display Data Channel (8.4) and Hot Plug Detect (8.5): the E-DDC target (an I2C EEPROM from `periph` holding the E-EDID at 0xA0 / 0xA1,
//! plus the write-only segment pointer at 0x60), the HPD driver of a sink, a source-side transaction builder for E-EDID reads, and the DDC / HPD checker.
//!
//! The I2C timing is judged by `periph::i2c::Checker` in Standard mode (HDMI 8.4.1: 100 kHz maximum); the rules here are the E-DDC and HPD ones ([`DdcRule`]).

use crate::mutation::{enabled, lim};
use crate::rules::DdcRule;
use crate::{MS, Ps, Violation};
use periph::i2c::checker::{Checker as I2cChecker, Event};
use periph::i2c::controller::{Bus, Cmd, Drive, Txn};
use periph::i2c::target::{Behavior, Target, TargetCfg};
use periph::i2c::{Eeprom, Mode, Timing};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// 7-bit address of the E-EDID (0xA0 / 0xA1 on the wire).
pub const EDID_ADDR: u8 = 0x50;
/// 7-bit address of the E-DDC segment pointer (0x60 on the wire).
pub const SEGMENT_ADDR: u8 = 0x30;

/// The E-EDID memory: the `periph` EEPROM (write protected) addressed by offset within the segment pointer's 256-byte segment (8.4.3).
pub struct EdidRom {
    pub inner: Eeprom,
    seg: Arc<AtomicU8>,
    expect_offset: bool,
}

impl EdidRom {
    pub fn new(edid: &[u8], seg: Arc<AtomicU8>) -> EdidRom {
        let size = edid.len().div_ceil(256).max(1) * 256;
        let mut e = Eeprom::new(size, 8, 1, 0);
        e.mem.fill(0);
        e.mem[..edid.len()].copy_from_slice(edid);
        e.wp = true;
        e.twc = 0;
        EdidRom { inner: e, seg, expect_offset: false }
    }
}

impl Behavior for EdidRom {
    fn select(&mut self, t: Ps, a7: u8, read: bool) -> bool {
        self.expect_offset = !read;
        self.inner.select(t, a7, read)
    }
    fn write(&mut self, t: Ps, byte: u8) -> bool {
        let r = self.inner.write(t, byte);
        if self.expect_offset {
            self.expect_offset = false;
            let seg = self.seg.load(Ordering::Relaxed) as usize;
            self.inner.set_pointer(seg * 256 + byte as usize);
        }
        r
    }
    fn read(&mut self, t: Ps) -> u8 {
        let before = self.inner.pointer();
        let v = self.inner.read(t);
        if self.inner.pointer().is_multiple_of(256) {
            // the pointer wraps inside the 256-byte segment (defined here)
            let seg_base = before - before % 256;
            self.inner.set_pointer(seg_base);
        }
        v
    }
    fn start(&mut self, t: Ps) {
        self.inner.start(t);
    }
    fn stop(&mut self, t: Ps) {
        self.inner.stop(t);
    }
}

/// The write-only segment pointer register (8.4.3): one data byte, not readable.
pub struct SegPtr {
    seg: Arc<AtomicU8>,
}

impl Behavior for SegPtr {
    fn select(&mut self, _t: Ps, _a7: u8, read: bool) -> bool {
        !read
    }
    fn write(&mut self, _t: Ps, byte: u8) -> bool {
        self.seg.store(byte, Ordering::Relaxed);
        true
    }
    fn read(&mut self, _t: Ps) -> u8 {
        0xFF
    }
}

/// The DDC pins of an HDMI sink: both I2C targets (0x30 segment pointer, 0x50 E-EDID), the segment pointer reset at every STOP (8.4.3).
pub struct DdcSink {
    seg_t: Target<SegPtr>,
    rom_t: Target<EdidRom>,
    seg: Arc<AtomicU8>,
    last: Bus,
}

impl DdcSink {
    pub fn new(edid: &[u8]) -> DdcSink {
        let seg = Arc::new(AtomicU8::new(0));
        DdcSink {
            seg_t: Target::new(TargetCfg::seven(SEGMENT_ADDR), SegPtr { seg: seg.clone() }),
            rom_t: Target::new(TargetCfg::seven(EDID_ADDR), EdidRom::new(edid, seg.clone())),
            seg,
            last: Bus::default(),
        }
    }

    pub fn segment(&self) -> u8 {
        self.seg.load(Ordering::Relaxed)
    }

    pub fn wake(&self) -> Option<Ps> {
        match (self.seg_t.wake(), self.rom_t.wake()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Evaluate at time `t` with the resolved bus; returns the sink's pull-low outputs.
    pub fn eval(&mut self, t: Ps, bus: Bus) -> Drive {
        let a = self.seg_t.eval(t, bus);
        let b = self.rom_t.eval(t, bus);
        if bus.scl && bus.sda && !self.last.sda {
            // STOP: the segment pointer is reset at the completion of each command
            self.seg.store(0, Ordering::Relaxed);
        }
        self.last = bus;
        Drive { scl_lo: a.scl_lo || b.scl_lo, sda_lo: a.sda_lo || b.sda_lo }
    }
}

/// A source's E-EDID read as I2C transactions (8.4.5): block pair `segment`, `n` bytes starting at `offset` of the segment.
pub fn read_txn(segment: u8, offset: u8, n: usize) -> Txn {
    let mut c = vec![Cmd::Start];
    if segment != 0 {
        c.extend([Cmd::Write(SEGMENT_ADDR << 1), Cmd::Write(segment), Cmd::Start]);
    }
    c.extend([Cmd::Write(EDID_ADDR << 1), Cmd::Write(offset), Cmd::Start, Cmd::Write(EDID_ADDR << 1 | 1)]);
    c.extend((0..n).map(|i| Cmd::Read { ack: i + 1 < n }));
    c.push(Cmd::Stop);
    Txn::raw(c)
}

/// The Hot Plug Detect output of a sink (8.5): asserted `assert_delay` after +5 V appears (and only while it is present, unless `fault_ignore_5v`), a low
/// pulse of `pulse` signals an EDID change.
#[derive(Clone, Debug)]
pub struct HpdSink {
    pub assert_delay: Ps,
    pub pulse: Ps,
    /// Fault: ignore the +5 V gating (H1).
    pub fault_ignore_5v: bool,
    hpd: bool,
    p5v_since: Option<Ps>,
    pulse_until: Option<Ps>,
}

impl HpdSink {
    pub fn new(assert_delay: Ps, pulse: Ps) -> HpdSink {
        HpdSink { assert_delay, pulse, fault_ignore_5v: false, hpd: false, p5v_since: None, pulse_until: None }
    }

    /// The contents of the E-EDID changed: a low pulse follows.
    pub fn edid_changed(&mut self, t: Ps) {
        if self.hpd {
            self.pulse_until = Some(t + self.pulse);
        }
    }

    pub fn wake(&self) -> Option<Ps> {
        let a = self.p5v_since.filter(|_| !self.hpd).map(|s| s + self.assert_delay);
        match (a, self.pulse_until) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        }
    }

    pub fn eval(&mut self, t: Ps, p5v: bool) -> bool {
        if p5v {
            self.p5v_since.get_or_insert(t);
        } else {
            self.p5v_since = None;
            if !self.fault_ignore_5v {
                self.hpd = false;
            }
        }
        if let Some(u) = self.pulse_until
            && t >= u
        {
            self.pulse_until = None;
        }
        let ready = self.fault_ignore_5v || self.p5v_since.is_some_and(|s| t >= s + self.assert_delay);
        let want = ready && self.pulse_until.is_none();
        if self.pulse_until.is_some() {
            self.hpd = false;
        } else if want {
            self.hpd = true;
        }
        self.hpd
    }
}

/// The DDC / HPD rule checker: judges the I2C timing with the `periph` checker in Standard mode, then the E-DDC sequence and HPD rules.
pub struct DdcChecker {
    i2c: I2cChecker,
    pub violations: Vec<Violation<DdcRule>>,
    pub i2c_violations: Vec<periph::Violation<periph::i2c::Rule>>,
    hpd: Option<bool>,
    p5v: Option<bool>,
    fall_t: Option<Ps>,
    was_high: bool,
    pending_seg: bool,
    in_seg_addr: bool,
    /// The next byte is the address byte of a transaction (the first after a START or repeated START); later bytes are data.
    expect_addr: bool,
    seg_value: Option<u8>,
    t: Ps,
}

impl DdcChecker {
    pub fn new() -> DdcChecker {
        DdcChecker {
            i2c: I2cChecker::new(Timing::for_mode(Mode::Standard)),
            violations: Vec::new(),
            i2c_violations: Vec::new(),
            hpd: None,
            p5v: None,
            fall_t: None,
            was_high: false,
            pending_seg: false,
            in_seg_addr: false,
            expect_addr: false,
            seg_value: None,
            t: 0,
        }
    }

    fn flag(&mut self, rule: DdcRule, msg: String) {
        if enabled(rule.id()) {
            self.violations.push(Violation { rule, t: self.t, msg });
        }
    }

    /// Observe the DDC bus and the HPD / +5 V pins at time `t`.
    pub fn eval(&mut self, t: Ps, scl: bool, sda: bool, p5v: bool, hpd: bool) {
        self.t = t;
        self.i2c.eval(t, scl, sda);
        self.i2c_violations.extend(self.i2c.take_violations());
        for e in self.i2c.take_events() {
            self.event(e);
        }
        self.pins(t, p5v, hpd);
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Start => {
                self.in_seg_addr = false;
                self.expect_addr = true;
            }
            Event::Repeated => {
                self.pending_seg = false;
                self.in_seg_addr = false;
                self.expect_addr = true;
            }
            Event::Stop => {
                self.expect_addr = false;
                if self.pending_seg {
                    self.flag(DdcRule::SegmentSequence, "a STOP follows the segment pointer: the pointer is reset".into());
                }
                self.pending_seg = false;
                self.in_seg_addr = false;
            }
            Event::Byte { value, ack } => {
                if self.in_seg_addr {
                    self.in_seg_addr = false;
                    self.seg_value = Some(value);
                    self.pending_seg = true;
                    if value as i64 > lim("S2.max_segment", 127) {
                        self.flag(DdcRule::SegmentRange, format!("segment pointer {value}"));
                    }
                } else if self.expect_addr {
                    self.expect_addr = false;
                    if value == SEGMENT_ADDR << 1 && ack {
                        self.in_seg_addr = true;
                    } else if (value == EDID_ADDR << 1 || value == EDID_ADDR << 1 | 1) && !ack && self.hpd == Some(true) && self.p5v == Some(true) {
                        self.flag(DdcRule::HpdEdid, "the E-EDID address is not acknowledged while HPD is high".into());
                    }
                }
            }
        }
    }

    fn pins(&mut self, t: Ps, p5v: bool, hpd: bool) {
        let prev_hpd = self.hpd;
        let prev_5v = self.p5v;
        self.hpd = Some(hpd);
        self.p5v = Some(p5v);
        if hpd && !p5v && (prev_hpd != Some(true) || prev_5v != Some(false)) {
            self.flag(DdcRule::HpdPower, "HPD is high while +5 V is absent".into());
        }
        if prev_hpd == Some(true) && !hpd && p5v {
            self.fall_t = Some(t);
        }
        if prev_hpd == Some(false)
            && hpd
            && let Some(f) = self.fall_t.take()
            && self.was_high
            && p5v
            && (t.saturating_sub(f) as i64) < lim("H2.min_ps", (100 * MS) as i64)
        {
            self.flag(DdcRule::HpdPulse, format!("HPD low pulse of {} ps", t - f));
        }
        if hpd {
            self.was_high = true;
        }
        if !p5v {
            self.fall_t = None;
        }
    }
}

impl Default for DdcChecker {
    fn default() -> DdcChecker {
        DdcChecker::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edid::{EdidBuilder, Vsdb};
    use periph::i2c::controller::{Controller, ControllerCfg};

    /// A tiny wired-AND bench: controller + DDC sink + checker.
    fn run(edid: &[u8], txns: Vec<Txn>) -> (Vec<periph::i2c::TxnResult>, DdcChecker) {
        let mut ctrl = Controller::new(ControllerCfg::standard());
        for t in txns {
            ctrl.push(t);
        }
        let mut sink = DdcSink::new(edid);
        let mut chk = DdcChecker::new();
        let mut bus = Bus::default();
        let mut t: Ps = 0;
        let quantum = 500 * periph::NS;
        for _ in 0..4_000_000 {
            for _ in 0..4 {
                let c = ctrl.eval(t, bus);
                let s = sink.eval(t, bus);
                bus = Bus { scl: !(c.scl_lo || s.scl_lo), sda: !(c.sda_lo || s.sda_lo) };
            }
            chk.eval(t, bus.scl, bus.sda, true, true);
            if ctrl.idle() && t > 100 * periph::US {
                break;
            }
            t += quantum;
        }
        (ctrl.results.clone(), chk)
    }

    #[test]
    fn reads_the_edid_with_and_without_segment_pointer() {
        let edid = {
            let mut e = EdidBuilder::hdmi(Vsdb { phys: [1, 0, 0, 0], ..Default::default() });
            // two more extension blocks so segment 1 exists
            e.more = vec![[0xAA; 128], [0x55; 128]];
            e.build()
        };
        assert_eq!(edid.len(), 512);
        let (res, chk) = run(&edid, vec![read_txn(0, 0, 256), read_txn(1, 0, 256), read_txn(1, 128, 16), read_txn(0, 0, 8)]);
        assert_eq!(res.len(), 4);
        assert_eq!(res[0].data, edid[..256]);
        assert_eq!(res[1].data, edid[256..512], "segment 1 = blocks 2 and 3");
        assert_eq!(res[2].data, edid[384..400]);
        assert_eq!(res[3].data, edid[..8], "the segment pointer is reset at the STOP");
        assert!(chk.violations.is_empty(), "{:?}", chk.violations);
        assert!(chk.i2c_violations.is_empty(), "{:?}", chk.i2c_violations);
    }

    #[test]
    fn hpd_sink_follows_5v_and_pulses() {
        let mut h = HpdSink::new(20 * MS, 100 * MS);
        assert!(!h.eval(0, false));
        assert!(!h.eval(MS, true));
        assert!(!h.eval(10 * MS, true));
        assert!(h.eval(22 * MS, true));
        h.edid_changed(30 * MS);
        assert!(!h.eval(31 * MS, true));
        assert!(!h.eval(129 * MS, true));
        assert!(h.eval(131 * MS, true));
        assert!(!h.eval(140 * MS, false), "HPD is released with +5 V");
    }
}
