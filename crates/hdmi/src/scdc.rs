// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Status and Control Data Channel (HDMI 2.1 section 10.4; the 2.0 text is the same for TMDS): the sink's register file `Scdc` (Table 10-15 .. 10-26) with the
//! semantics of update flags (write 1 clears), resets (5 V loss, HPD low for 100 ms), the character error detection registers (read clears, checksum, Valid bits), the
//! Read Request machinery, the I2C target at 7-bit address 0x54 (`ScdcTarget`, a `periph` [`Behavior`]) sharing the register file with the E-DDC target through an `Arc<Mutex<_>>`
//! (`Shared`), and the sink side of the Read Request itself (`ReadRequest`, a bus level driver that pulls SDA low to start a transaction).
//!
//! "Defined here": the byte level semantics of "cleared on read" for the 15 bit error counters (the pair of bytes is latched and the counter cleared when the first CED byte of a
//! transaction is read; the checksum is computed over the latched bytes), the nominal moment of a test Read Request (exactly TestReadRequestDelay ms after the write completed,
//! inside the window of 10.4.4), and which register bits the Source may write (the others ignore a write).

use crate::mutation::lim;
use crate::{MS, Ps, US};
use periph::i2c::target::Behavior;
use std::sync::{Arc, Mutex};

/// 7-bit I2C address of the SCDC (0xA8 / 0xA9 on the wire, 10.4.3).
pub const SCDC_ADDR: u8 = 0x54;

/// Register offsets (Table 10-15).
pub mod off {
    pub const SINK_VERSION: u8 = 0x01;
    pub const SOURCE_VERSION: u8 = 0x02;
    pub const UPDATE_0: u8 = 0x10;
    pub const UPDATE_1: u8 = 0x11;
    pub const TMDS_CONFIG: u8 = 0x20;
    pub const SCRAMBLER_STATUS: u8 = 0x21;
    pub const CONFIG_0: u8 = 0x30;
    pub const CONFIG_1: u8 = 0x31;
    pub const SOURCE_TEST: u8 = 0x35;
    pub const STATUS_0: u8 = 0x40;
    pub const STATUS_1: u8 = 0x41;
    pub const STATUS_2: u8 = 0x42;
    /// Lane / channel 0 error count low byte; the registers continue 0x51 .. 0x5A.
    pub const CED_0: u8 = 0x50;
    pub const CED_CHECKSUM: u8 = 0x56;
    pub const RSCC_LO: u8 = 0x59;
    pub const TEST_READ_REQUEST: u8 = 0xC0;
    pub const MFR_OUI_1: u8 = 0xD0;
    pub const MFR_SPECIFIC: u8 = 0xDE;
}

/// Update flag bits of offset 0x10 (Table 10-18).
pub mod upd {
    pub const STATUS_UPDATE: u8 = 1;
    pub const CED_UPDATE: u8 = 2;
    pub const RR_TEST: u8 = 4;
    pub const SOURCE_TEST_UPDATE: u8 = 8;
    pub const FRL_START: u8 = 0x10;
    pub const FLT_UPDATE: u8 = 0x20;
    pub const RSED_UPDATE: u8 = 0x40;
    pub const ALL: u8 = 0x7F;
}

/// Injected sink defects, for the negative tests of the sink rules (never set by a model that is meant to be compliant).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SinkBug {
    #[default]
    None,
    /// Sink_Version reads 2.
    BadVersion,
    /// A reserved offset reads non-zero.
    ReservedNonZero,
    /// Writing 1 to an update flag does not clear it.
    FlagStuck,
    /// The CED counters are not cleared by a read.
    CedNotCleared,
    /// The CED checksum is off by one.
    CedBadChecksum,
    /// The Source Version survives a long HPD low.
    VersionSurvivesHpd,
    /// The TMDS configuration survives the loss of +5 V.
    ConfigSurvives5v,
    /// TMDS_Scrambler_Status stays set after Scrambling_Enable is cleared.
    ScramblerStatusSticky,
    /// A change of the status flags does not set Status_Update.
    NoStatusUpdate,
    /// RR_Enable is not cleared by the loss of +5 V.
    RrEnableSurvives5v,
    /// A CED rate above 4 per second does not set CED_Update.
    NoCedUpdate,
}

/// The register file of an SCDC sink.
#[derive(Clone, Debug)]
pub struct Scdc {
    regs: [u8; 256],
    pub bug: SinkBug,
    /// Test equipment may set FLT_no_retrain (10.4.1.6); a Source model may not.
    pub test_equipment: bool,
    now: Ps,
    p5v: bool,
    hpd: bool,
    hpd_low_since: Option<Ps>,
    ced: [u16; 4],
    ced_valid: [bool; 4],
    ced_times: [Vec<Ps>; 4],
    rscc: u16,
    rs_valid: bool,
    rs_times: Vec<Ps>,
    snap: Option<[u8; 11]>,
    /// Update flag transitions 0 to 1 since the Read Request engine last looked (RR_Enable set).
    pub rr_events: u32,
    test_rr_at: Option<Ps>,
    /// Time of the last read of offset 0x10 / 0x11, and of the last write that completed (for the Read Request acknowledge and the TestReadRequest window).
    pub last_update_read: Option<Ps>,
    pub last_write_done: Ps,
    /// Time stamped log of every register access made through the I2C target: `(t, write, offset, value)`.
    pub log: Vec<(Ps, bool, u8, u8)>,
    /// `(t, mask)` of every update flag raise and `t` of every change of the status flags (read by the checker wrappers through `drain_events`).
    pub set_log: Vec<(Ps, u8)>,
    pub status_log: Vec<Ps>,
    /// The sink's view of the scrambled stream (set by the link receiver): see `set_scrambler_status`.
    scrambler_status: bool,
}

/// The register file shared by the E-DDC target, the SCDC target, the link receiver and the Read Request driver.
pub type Shared = Arc<Mutex<Scdc>>;

impl Default for Scdc {
    fn default() -> Scdc {
        Scdc::new()
    }
}

impl Scdc {
    pub fn new() -> Scdc {
        let mut s = Scdc {
            regs: [0; 256],
            bug: SinkBug::None,
            test_equipment: false,
            now: 0,
            p5v: true,
            hpd: true,
            hpd_low_since: None,
            ced: [0; 4],
            ced_valid: [false; 4],
            ced_times: Default::default(),
            rscc: 0,
            rs_valid: false,
            rs_times: Vec::new(),
            snap: None,
            rr_events: 0,
            test_rr_at: None,
            last_update_read: None,
            last_write_done: 0,
            log: Vec::new(),
            scrambler_status: false,
            set_log: Vec::new(),
            status_log: Vec::new(),
        };
        s.regs[off::SINK_VERSION as usize] = 1;
        s
    }

    pub fn shared() -> Shared {
        Arc::new(Mutex::new(Scdc::new()))
    }

    // ---- register views -------------------------------------------------------------------------------------------------------------------------------------

    pub fn scrambling_enable(&self) -> bool {
        self.regs[off::TMDS_CONFIG as usize] & 1 != 0
    }
    /// TMDS_Bit_Clock_Ratio: false 1/10, true 1/40.
    pub fn bit_clock_ratio_40(&self) -> bool {
        self.regs[off::TMDS_CONFIG as usize] & 2 != 0
    }
    pub fn rr_enable(&self) -> bool {
        self.regs[off::CONFIG_0 as usize] & 1 != 0
    }
    pub fn frl_rate(&self) -> u8 {
        self.regs[off::CONFIG_1 as usize] & 0xF
    }
    pub fn ffe_levels(&self) -> u8 {
        self.regs[off::CONFIG_1 as usize] >> 4
    }
    pub fn update_flags(&self) -> u8 {
        self.regs[off::UPDATE_0 as usize]
    }
    pub fn raw(&self, o: u8) -> u8 {
        self.regs[o as usize]
    }
    pub fn source_version(&self) -> u8 {
        self.regs[off::SOURCE_VERSION as usize]
    }
    pub fn p5v(&self) -> bool {
        self.p5v
    }

    // ---- sink side events -----------------------------------------------------------------------------------------------------------------------------------

    /// Raise update flags (a 0 to 1 transition of any flag makes a Read Request when RR_Enable is set).
    pub fn set_update(&mut self, mask: u8) {
        let before = self.regs[off::UPDATE_0 as usize];
        let new = mask & upd::ALL & !before;
        if mask & upd::ALL != 0 {
            self.set_log.push((self.now, mask & upd::ALL));
        }
        self.regs[off::UPDATE_0 as usize] = before | (mask & upd::ALL);
        if new != 0 && self.rr_enable() {
            self.rr_events += 1;
        }
    }

    /// The link receiver reports the scrambler state (TMDS_Scrambler_Status, 10.4.1.5; always 0 while Scrambling_Enable is 0, 6.1.3.1).
    pub fn set_scrambler_status(&mut self, on: bool) {
        self.scrambler_status = on;
        self.refresh_scrambler_status();
    }

    fn refresh_scrambler_status(&mut self) {
        let on = self.scrambler_status && (self.scrambling_enable() || self.bug == SinkBug::ScramblerStatusSticky);
        self.regs[off::SCRAMBLER_STATUS as usize] = u8::from(on);
    }

    /// Change a bit of the status flags 0x40 (Clock_Detected, lock bits, FLT_ready, DSC_DecodeFail) and raise Status_Update on a change (10.4.1.3).
    pub fn set_status(&mut self, mask: u8, on: bool) {
        let old = self.regs[off::STATUS_0 as usize];
        let new = if on { old | mask } else { old & !mask };
        self.regs[off::STATUS_0 as usize] = new;
        if new != old {
            self.status_log.push(self.now);
        }
        if new != old && self.bug != SinkBug::NoStatusUpdate {
            self.set_update(upd::STATUS_UPDATE);
        }
    }

    /// Set the link training pattern requests of offsets 0x41 / 0x42 (each lane 4 bits) and raise FLT_update on a change.
    pub fn set_ltp_req(&mut self, lane: usize, code: u8) {
        let o = if lane < 2 { off::STATUS_1 } else { off::STATUS_2 } as usize;
        let sh = if lane.is_multiple_of(2) { 0 } else { 4 };
        let old = self.regs[o];
        let new = old & !(0xF << sh) | (code & 0xF) << sh;
        self.regs[o] = new;
        if new != old {
            self.set_update(upd::FLT_UPDATE);
        }
    }

    /// Sink internal update of any register (the `ScdcPort::sink_set` of the FRL slice): no side effects.
    pub fn sink_set(&mut self, o: u8, v: u8) {
        self.regs[o as usize] = v;
    }

    /// The Valid bit of a CED counter (lane 0..3): a 0 to 1 transition clears the counter (10.4.1.8).
    pub fn set_ced_valid(&mut self, lane: usize, valid: bool) {
        if valid && !self.ced_valid[lane] {
            self.ced[lane] = 0;
            self.ced_times[lane].clear();
        }
        self.ced_valid[lane] = valid;
    }

    pub fn set_rs_valid(&mut self, valid: bool) {
        if valid && !self.rs_valid {
            self.rscc = 0;
            self.rs_times.clear();
        }
        self.rs_valid = valid;
    }

    /// A character error on lane / channel `lane` at time `t` (the counter saturates at 0x7FFF; more than 4 in one second, or the maximum, sets CED_Update, 10.4.1.8).
    pub fn ced_error(&mut self, t: Ps, lane: usize) {
        if self.ced[lane] < 0x7FFF {
            self.ced[lane] += 1;
        }
        let win = lim("V20.ced_window_ps", 1000 * MS as i64) as u64;
        self.ced_times[lane].push(t);
        self.ced_times[lane].retain(|x| t - *x < win);
        let thr = lim("V20.ced_threshold", 4) as usize;
        if (self.ced_times[lane].len() > thr || self.ced[lane] == 0x7FFF) && self.bug != SinkBug::NoCedUpdate {
            self.set_update(upd::CED_UPDATE);
        }
    }

    /// A Reed-Solomon correction (FRL) at time `t` (RSED_Update on the same rule as CED_Update).
    pub fn rs_correction(&mut self, t: Ps) {
        if self.rscc < 0x7FFF {
            self.rscc += 1;
        }
        let win = lim("V20.ced_window_ps", 1000 * MS as i64) as u64;
        self.rs_times.push(t);
        self.rs_times.retain(|x| t - *x < win);
        if self.rs_times.len() > lim("V20.ced_threshold", 4) as usize || self.rscc == 0x7FFF {
            self.set_update(upd::RSED_UPDATE);
        }
    }

    /// +5 V power from the Source (10.4.1.3 .. 10.4.5): a loss resets every register that the text lists (including the CED fields and RR_Enable).
    pub fn set_p5v(&mut self, t: Ps, on: bool) {
        self.now = t;
        if self.p5v && !on {
            self.reset_config(true);
            self.ced = [0; 4];
            self.rscc = 0;
            self.ced_times = Default::default();
            self.rs_times.clear();
            self.regs[0x50..0x5B].fill(0);
        }
        self.p5v = on;
    }

    /// Hot Plug Detect level at the sink; a low of 100 ms or more resets the registers (10.4.1.2 .. 10.4.1.9); the CED fields are NOT reset by HPD (10.4.1.8).
    pub fn set_hpd(&mut self, t: Ps, level: bool) {
        self.now = t;
        if !level {
            self.hpd_low_since.get_or_insert(t);
        } else {
            self.tick(t);
            self.hpd_low_since = None;
        }
        self.hpd = level;
    }

    /// Advance time: applies the 100 ms HPD reset and a pending TestReadRequest.
    pub fn tick(&mut self, t: Ps) {
        self.now = t;
        if let Some(s) = self.hpd_low_since
            && t >= s + lim("V20.hpd_reset_ps", 100 * MS as i64) as u64 {
                self.reset_config(false);
                self.hpd_low_since = Some(u64::MAX / 2);
            }
        if let Some(at) = self.test_rr_at
            && t >= at {
                self.test_rr_at = None;
                self.regs[off::TEST_READ_REQUEST as usize] &= 0x7F;
                self.set_update(upd::RR_TEST);
            }
    }

    fn reset_config(&mut self, p5v_loss: bool) {
        if self.bug == SinkBug::ConfigSurvives5v && p5v_loss {
            return;
        }
        if !(self.bug == SinkBug::VersionSurvivesHpd && !p5v_loss) {
            self.regs[off::SOURCE_VERSION as usize] = 0;
        }
        for o in [off::UPDATE_0, off::UPDATE_1, off::TMDS_CONFIG, off::SCRAMBLER_STATUS, off::CONFIG_0, off::CONFIG_1, off::SOURCE_TEST, off::STATUS_0, off::STATUS_1, off::STATUS_2, off::TEST_READ_REQUEST] {
            if o == off::CONFIG_0 && p5v_loss && self.bug == SinkBug::RrEnableSurvives5v {
                continue;
            }
            self.regs[o as usize] = 0;
        }
        self.scrambler_status = false;
        self.test_rr_at = None;
        self.rr_events = 0;
    }

    pub fn wake(&self) -> Option<Ps> {
        let a = self.test_rr_at;
        let b = self.hpd_low_since.filter(|s| *s < u64::MAX / 4).map(|s| s + lim("V20.hpd_reset_ps", 100 * MS as i64) as u64);
        match (a, b) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        }
    }

    // ---- Source side access (the I2C target calls these) -----------------------------------------------------------------------------------------------------

    fn four_lane(&self) -> bool {
        self.frl_rate() >= 3
    }

    fn snapshot(&mut self) {
        if self.snap.is_some() {
            return;
        }
        let mut s = [0u8; 11];
        for lane in 0..3 {
            s[2 * lane] = self.ced[lane] as u8;
            s[2 * lane + 1] = (self.ced[lane] >> 8) as u8 & 0x7F | u8::from(self.ced_valid[lane]) << 7;
        }
        s[7] = self.ced[3] as u8;
        s[8] = (self.ced[3] >> 8) as u8 & 0x7F | u8::from(self.ced_valid[3]) << 7;
        s[9] = self.rscc as u8;
        s[10] = (self.rscc >> 8) as u8 & 0x7F | u8::from(self.rs_valid) << 7;
        if self.bug != SinkBug::CedNotCleared {
            self.ced = [0; 4];
            self.rscc = 0;
        }
        self.snap = Some(s);
    }

    fn ced_checksum(&self, s: &[u8; 11]) -> u8 {
        let mut sum = 0u8;
        for b in &s[..6] {
            sum = sum.wrapping_add(*b);
        }
        if self.four_lane() {
            sum = sum.wrapping_add(s[7]).wrapping_add(s[8]);
        }
        let c = 0u8.wrapping_sub(sum);
        if self.bug == SinkBug::CedBadChecksum { c.wrapping_add(1) } else { c }
    }

    /// The value the Source reads at offset `o` at time `t`.
    pub fn read(&mut self, t: Ps, o: u8) -> u8 {
        self.tick(t);
        let v = match o {
            0x50..=0x5A => {
                self.snapshot();
                let s = self.snap.unwrap();
                match o {
                    0x50..=0x55 => s[(o - 0x50) as usize],
                    0x56 => self.ced_checksum(&s),
                    0x57 | 0x58 => s[(o - 0x57 + 7) as usize],
                    _ => s[(o - 0x59 + 9) as usize],
                }
            }
            0x01 => {
                if self.bug == SinkBug::BadVersion { 2 } else { 1 }
            }
            0x02 | 0x10 | 0x11 | 0x20 | 0x21 | 0x30 | 0x31 | 0x35 | 0x40..=0x42 | 0xC0 | 0xD0..=0xFF => self.regs[o as usize],
            _ => {
                if self.bug == SinkBug::ReservedNonZero { 0x5A } else { 0 }
            }
        };
        if o == off::UPDATE_0 || o == off::UPDATE_1 {
            self.last_update_read = Some(t);
        }
        self.log.push((t, false, o, v));
        v
    }

    /// A byte written by the Source to offset `o` at time `t`. Writes outside the writable bits are ignored.
    pub fn write(&mut self, t: Ps, o: u8, v: u8) {
        self.tick(t);
        self.log.push((t, true, o, v));
        match o {
            off::SOURCE_VERSION => self.regs[o as usize] = v,
            off::UPDATE_0 => {
                if self.bug != SinkBug::FlagStuck {
                    self.regs[o as usize] &= !(v & upd::ALL);
                }
            }
            off::TMDS_CONFIG => {
                self.regs[o as usize] = v & 3;
                self.refresh_scrambler_status();
            }
            off::CONFIG_0 => {
                let mask = if self.test_equipment { 3 } else { 1 };
                self.regs[o as usize] = v & mask;
            }
            off::CONFIG_1 => self.regs[o as usize] = v,
            off::TEST_READ_REQUEST => {
                let was = self.regs[o as usize] & 0x80 != 0;
                self.regs[o as usize] = v;
                if v & 0x80 != 0 && !was {
                    self.test_rr_at = Some(t + u64::from(v & 0x7F) * MS);
                }
            }
            0xDE..=0xFF => self.regs[o as usize] = v,
            _ => {}
        }
    }

    /// Mark the completion of an I2C transaction (STOP): the CED snapshot ends.
    pub fn stop(&mut self, t: Ps) {
        self.snap = None;
        self.last_write_done = t;
    }

    /// Set the manufacturer block (0xD0..0xDD): OUI octets (third, second, first), an 8 character Device ID string and the revisions.
    pub fn set_manufacturer(&mut self, oui: [u8; 3], id: &str, hw: (u8, u8), sw: (u8, u8)) {
        self.regs[0xD0] = oui[2];
        self.regs[0xD1] = oui[1];
        self.regs[0xD2] = oui[0];
        for i in 0..8 {
            self.regs[0xD3 + i] = id.as_bytes().get(i).copied().unwrap_or(0);
        }
        self.regs[0xDB] = hw.0 << 4 | hw.1 & 0xF;
        self.regs[0xDC] = sw.0;
        self.regs[0xDD] = sw.1;
    }
}

/// The SCDC as an I2C target at 7-bit address 0x54 (10.4.3): a one byte write sets the offset, further bytes write with auto-increment; a read after a repeated START reads from
/// the offset with auto-increment; a read directly after a START (no offset written in this transaction) is the "Update Read" from offset 0x10 (Figure 10-1).
pub struct ScdcTarget {
    s: Shared,
    ptr: u8,
    offset_written: bool,
    expect_offset: bool,
}

impl ScdcTarget {
    pub fn new(s: Shared) -> ScdcTarget {
        ScdcTarget { s, ptr: off::UPDATE_0, offset_written: false, expect_offset: false }
    }
}

impl Behavior for ScdcTarget {
    fn select(&mut self, _t: Ps, _a7: u8, read: bool) -> bool {
        self.expect_offset = !read;
        if !read {
            self.offset_written = false;
        }
        // a read that does not directly follow the write of an offset in this transaction is the "Update Read" (the STOP after a NACKed read is not seen by the
        // `periph` target state machine, so the flag is consumed here rather than cleared by `stop`)
        if read && !self.offset_written {
            self.ptr = off::UPDATE_0;
        }
        if read {
            self.offset_written = false;
        }
        true
    }
    fn write(&mut self, t: Ps, byte: u8) -> bool {
        if self.expect_offset {
            self.expect_offset = false;
            self.offset_written = true;
            self.ptr = byte;
        } else {
            self.s.lock().unwrap().write(t, self.ptr, byte);
            self.ptr = self.ptr.wrapping_add(1);
        }
        true
    }
    fn read(&mut self, t: Ps) -> u8 {
        let v = self.s.lock().unwrap().read(t, self.ptr);
        self.ptr = self.ptr.wrapping_add(1);
        v
    }
    fn start(&mut self, _t: Ps) {}
    fn stop(&mut self, t: Ps) {
        self.offset_written = false;
        self.expect_offset = false;
        self.s.lock().unwrap().stop(t);
    }
}

// ---- Read Request (10.4.4) ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rr {
    Idle,
    /// SDA is pulled low since `t0`; waiting for the Source to bring SCL low.
    Driving { t0: Ps },
    /// SCL went low at `t_scl`: SDA is released; the transaction is on the bus (SCL rising edges counted to tell a STOP-only answer from a transfer).
    Released { rises: u32, flags_read_before: Option<Ps> },
    /// Not acknowledged: retry no sooner than `until` for the same flag.
    Holdoff { until: Ps },
}

/// How a Read Request ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RrOutcome {
    /// (1) the Source read the update flags, or (2) it answered with a STOP.
    Acknowledged,
    /// (3) the Source ran a transaction that did not read the update flags (retry when the bus is free).
    NotAcknowledged,
    /// (4) no SCL low within the time-out.
    TimedOut,
}

/// The sink's Read Request driver: it watches the bus, and when RR_Enable is set, an update flag made a 0 to 1 transition and the bus has been free for tBUF it pulls SDA low
/// (a START). Returns the SDA pull-low each evaluation. `outcomes` lists `(t, outcome)` of every request it made.
#[derive(Clone, Debug)]
pub struct ReadRequest {
    st: Rr,
    pub tbuf: Ps,
    pub timeout: Ps,
    pub holdoff: Ps,
    free_since: Option<Ps>,
    last_scl: bool,
    last_sda: bool,
    /// Flag events already served.
    served: u32,
    pub outcomes: Vec<(Ps, RrOutcome)>,
    /// Starts of the requests (SDA falls).
    pub starts: Vec<Ps>,
}

impl Default for ReadRequest {
    fn default() -> ReadRequest {
        ReadRequest::new()
    }
}

impl ReadRequest {
    pub fn new() -> ReadRequest {
        ReadRequest {
            st: Rr::Idle,
            tbuf: lim("V20.rr_tbuf_ps", 4_700 * 1000) as u64,
            timeout: lim("V20.rr_timeout_ps", MS as i64) as u64,
            holdoff: lim("V20.rr_holdoff_ps", 10 * MS as i64) as u64,
            free_since: None,
            last_scl: true,
            last_sda: true,
            served: 0,
            outcomes: Vec::new(),
            starts: Vec::new(),
        }
    }

    pub fn wake(&self) -> Option<Ps> {
        match self.st {
            Rr::Driving { t0 } => Some(t0 + self.timeout),
            Rr::Holdoff { until } => Some(until),
            Rr::Idle => self.free_since.map(|f| f + self.tbuf),
            Rr::Released { .. } => None,
        }
    }

    /// Evaluate at time `t` with the resolved bus levels; `s` is the shared register file. Returns SDA pull-low.
    pub fn eval(&mut self, t: Ps, scl: bool, sda: bool, s: &Shared) -> bool {
        let mut sc = s.lock().unwrap();
        sc.tick(t);
        let (scl_fall, scl_rise, sda_rise) = (self.last_scl && !scl, !self.last_scl && scl, !self.last_sda && sda);
        let stop = scl && sda_rise;
        // +5 V loss: the feature is disabled, SDA released (10.4.4)
        if !sc.p5v() || !sc.rr_enable() {
            self.st = Rr::Idle;
            self.served = sc.rr_events;
            self.last_scl = scl;
            self.last_sda = sda;
            self.free_since = None;
            return false;
        }
        // bus free tracking: SCL and SDA both high
        if scl && sda {
            self.free_since.get_or_insert(t);
        } else {
            self.free_since = None;
        }
        let mut drive = false;
        match self.st {
            Rr::Idle => {
                let pending = sc.rr_events != self.served;
                if pending && self.free_since.is_some_and(|f| t >= f + self.tbuf) && scl && sda {
                    self.st = Rr::Driving { t0: t };
                    self.starts.push(t);
                    drive = true;
                }
            }
            Rr::Driving { t0 } => {
                if scl_fall {
                    // the Source saw the START and took SCL low: release SDA
                    self.st = Rr::Released { rises: 0, flags_read_before: sc.last_update_read };
                } else if t >= t0 + self.timeout {
                    self.outcomes.push((t, RrOutcome::TimedOut));
                    self.st = Rr::Holdoff { until: t + self.holdoff };
                } else {
                    drive = true;
                }
            }
            Rr::Released { rises, flags_read_before } => {
                let rises = rises + u32::from(scl_rise);
                if stop {
                    let read_flags = sc.last_update_read != flags_read_before;
                    // a STOP with at most the one SCL pulse of Figure 10-5 is an acknowledge (case 2), a transfer that read the flags is one too (case 1)
                    if rises <= 1 || read_flags {
                        self.outcomes.push((t, RrOutcome::Acknowledged));
                        self.served = sc.rr_events;
                        self.st = Rr::Idle;
                    } else {
                        self.outcomes.push((t, RrOutcome::NotAcknowledged));
                        self.st = Rr::Idle;
                    }
                } else {
                    self.st = Rr::Released { rises, flags_read_before };
                }
            }
            Rr::Holdoff { until } => {
                if t >= until {
                    self.st = Rr::Idle;
                }
            }
        }
        self.last_scl = scl;
        self.last_sda = sda;
        let _ = US;
        drive
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_reset_and_flags_are_write_one_to_clear() {
        let mut s = Scdc::new();
        s.write(0, off::TMDS_CONFIG, 3);
        assert!(s.scrambling_enable() && s.bit_clock_ratio_40());
        s.set_update(upd::STATUS_UPDATE | upd::CED_UPDATE);
        assert_eq!(s.read(1, off::UPDATE_0), 3);
        s.write(2, off::UPDATE_0, 1);
        assert_eq!(s.read(3, off::UPDATE_0), 2);
        s.set_p5v(4, false);
        assert_eq!(s.read(5, off::TMDS_CONFIG), 0);
        assert_eq!(s.read(5, off::UPDATE_0), 0);
        assert_eq!(s.read(5, off::SINK_VERSION), 1);
    }

    #[test]
    fn ced_checksum_sums_to_zero_and_a_read_clears() {
        let mut s = Scdc::new();
        s.set_ced_valid(0, true);
        s.set_ced_valid(2, true);
        for i in 0..3 {
            s.ced_error(i * 1000, 0);
        }
        s.ced_error(5, 2);
        let v: Vec<u8> = (0x50..=0x56).map(|o| s.read(10, o)).collect();
        assert_eq!(v.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0);
        assert_eq!(v[0], 3);
        assert_eq!(v[1], 0x80);
        assert_eq!(v[4], 1);
        s.stop(20);
        assert_eq!(s.read(30, 0x50), 0);
    }
}
