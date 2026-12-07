// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The module sideband bus at pin level (JESD403-1C: I2C mode and I3C Basic SDR): a target engine (`tgt`), a controller engine (`ctl`),
//! an independent pin monitor with its rules (`mon`) and a wired-bus simulation for the unit tests (`sim`).
//!
//! Pin model: SCL is driven by the controller only; SDA is a wired line with open-drain (pull-low / release) and push-pull drivers
//! (`Drv`). The engines are evaluated with the resolved levels and return what they drive; the resolution (and the contention flag) is
//! `resolve`. Time is in ps.
//!
//! Defined here (the spec leaves them to MIPI I3C Basic, which is not in the licensed set): the T bit of a read byte is driven by the
//! target (1 = continue) and released at the SCL rise, the controller ends an open read by pulling SDA low in the T bit window; with PEC
//! enabled the read burst is the device's burst length (`SbDev::pec_read_len`, the hub's MR18[1]) followed by the PEC byte with T = 0.
//! The packet layout of an I3C transaction equals the I2C one (address byte, register bytes, data bytes).

pub mod ctl;
pub mod mon;
pub mod scen;
pub mod sim;
pub mod tgt;

use crate::rules;
pub type Ps = i64;

/// The resolved bus levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pins {
    pub scl: bool,
    pub sda: bool,
}

impl Pins {
    pub const IDLE: Pins = Pins { scl: true, sda: true };
}

/// What one agent drives on SDA: released (`oe` false), pulled low (`oe`, `!v`: open-drain low or push-pull low) or driven high
/// push-pull (`oe`, `v`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drv {
    pub oe: bool,
    pub v: bool,
}

impl Drv {
    pub const Z: Drv = Drv { oe: false, v: true };
    pub const LOW: Drv = Drv { oe: true, v: false };
    pub const HIGH: Drv = Drv { oe: true, v: true };
    /// Open-drain output of a data bit: low for 0, released for 1.
    pub fn od(bit: bool) -> Drv {
        if bit { Drv::Z } else { Drv::LOW }
    }
    /// Push-pull output of a data bit.
    pub fn pp(bit: bool) -> Drv {
        Drv { oe: true, v: bit }
    }
    pub fn low(self) -> bool {
        self.oe && !self.v
    }
    pub fn high_pp(self) -> bool {
        self.oe && self.v
    }
}

/// Wired resolution: the level is low when any agent pulls low, high otherwise (pull-up / push-pull high); the flag is set when one
/// agent drives high push-pull while another pulls low (contention).
pub fn resolve(ds: &[Drv]) -> (bool, bool) {
    let low = ds.iter().any(|d| d.low());
    let high = ds.iter().any(|d| d.high_pp());
    (!low, low && high)
}

/// CCC codes used here in addition to `sb::ccc` (JESD403-1C Table 2).
pub mod code {
    pub const SETBUSCON: u8 = 0x0C;
    pub const DEVCTRL: u8 = 0x62;
}

rules! { I3cRule;
    H1 => ("I3C-H1", "SCL low pulse shorter than tLOW (open drain 500 ns, push-pull 35 ns)", "JESD403-1C Table 37 (tLOW, note 15)"),
    H2 => ("I3C-H2", "SCL high pulse shorter than tHIGH (open drain 260 ns, push-pull 35 ns)", "JESD403-1C Table 37 (tHIGH, note 15)"),
    H3 => ("I3C-H3", "START / repeated START / STOP timing: tSU:STA, tHD:STA, tSU:STO (open drain 260 ns each, push-pull 19.2 / 38.4 / 19.2 ns)", "JESD403-1C Table 37 (tSU:STA, tHD:STA, tSU:STO, note 9)"),
    H4 => ("I3C-H4", "START earlier than tBUF (500 ns) after a STOP", "JESD403-1C Table 37 (tBUF)"),
    H5 => ("I3C-H5", "controller SDA change closer than tSU:DAT to the SCL rise (open drain 50 ns, push-pull 8 ns)", "JESD403-1C Table 37 (tSU:DAT)"),
    H6 => ("I3C-H6", "T bit of a controller-written byte is not the odd parity of the byte while parity checking is enabled", "JESD403-1C 3.6.1 (odd parity; the host shall always send the parity on the T bit)"),
    H7 => ("I3C-H7", "PEC byte of a controller write differs from the CRC-8 (x^8 + x^2 + x + 1, seed 0) of the message bytes while PEC is enabled", "JESD403-1C 3.6.2, 3.5.2.1"),
    H8 => ("I3C-H8", "SDA driven high push-pull by the controller in the open-drain phase (address byte and its ACK bit)", "JESD403-1C 3.6 (only the first byte after START and the ACK/NACK bit are open drain)"),
    H9 => ("I3C-H9", "a repeated START (instead of a STOP) right after ENEC, DISEC, SETAASA, RSTDAA or SETHID, or between a direct CCC and a broadcast CCC", "JESD403-1C 3.5 (a host shall issue a STOP in the following conditions)"),
    D1 => ("I3C-D1", "device SDA output delay after the SCL fall outside tDOUT / tHD:DAT (push-pull 0.5 ... 12 ns, open drain 0.5 ... 350 ns)", "JESD403-1C Table 37 (tDOUT, tHD:DAT)"),
    D2 => ("I3C-D2", "device drives SDA high push-pull in the open-drain phase (address ACK / NACK)", "JESD403-1C 3.6, 3.5 (the ACK bit is open drain)"),
    D3 => ("I3C-D3", "SDA contention: one agent drives high push-pull while another drives low", "JESD403-1C 3.5 (hand-off from the address ACK to push-pull data)"),
    D4 => ("I3C-D4", "T bit of a device-driven I3C byte: 1 while more data follows (the burst continues), 0 on the last byte of a response", "JESD403-1C 3.6 Tables 24~29 (T = 0 on the last byte / PEC)"),
    D5 => ("I3C-D5", "PEC byte of a device read differs from the CRC-8 of the message bytes while PEC is enabled", "JESD403-1C 3.6.2"),
    D6 => ("I3C-D6", "a write with a parity or PEC error takes effect (the device shall discard the transaction until STOP)", "JESD403-1C 3.7.2"),
    D7 => ("I3C-D7", "GETSTATUS does not report the parity error (bit 5) or PEC error (bit 15), or clears it by itself", "JESD403-1C 3.5.2.5 Table 10, 3.7.2"),
    D8 => ("I3C-D8", "in-band interrupt: first data byte after the address is not the MDB 0x00, or the interrupt is sent while disabled (ENEC) or in I2C mode", "JESD403-1C 3.5.3, 3.5.2.2"),
    D9 => ("I3C-D9", "after SCL low for tTIMEOUT (50 ms) the device is not back in the power-on state (I2C mode, PEC disabled, IBI disabled, errors cleared)", "JESD403-1C 3.3.1, Table 10 (PEC_ERR cleared by timeout reset)"),
}

/// Timing of the controller waveform (ps), derived from the two clock periods; every field can be overridden to build a violation.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub lo_od: Ps,
    pub hi_od: Ps,
    pub lo_pp: Ps,
    pub hi_pp: Ps,
    /// SDA change after the SCL fall (data set-up = low time - this).
    pub dly_od: Ps,
    pub dly_pp: Ps,
    pub su_sta: Ps,
    pub hd_sta: Ps,
    pub su_sto: Ps,
    pub t_buf: Ps,
}

impl Timing {
    /// Open-drain clock of `od_hz` and push-pull clock of `pp_hz`, every phase a multiple of `q` ps (the wake grid of the foreign modules).
    pub fn new(od_hz: u64, pp_hz: u64, q: Ps) -> Timing {
        let up = |x: Ps| (x + q - 1) / q * q;
        let per = |hz: u64| up((1_000_000_000_000u64 / hz) as Ps);
        let (po, pp) = (per(od_hz), per(pp_hz));
        Timing {
            lo_od: up(po / 2).max(up(500_000)),
            hi_od: up(po - po / 2).max(up(260_000)),
            lo_pp: up(pp / 2).max(up(35_000)),
            hi_pp: up(pp - pp / 2).max(up(35_000)),
            dly_od: up(100_000),
            dly_pp: up(14_000).min(up(pp / 2 - 8_000)),
            su_sta: up(260_000),
            hd_sta: up(260_000),
            su_sto: up(260_000),
            t_buf: up(500_000),
        }
    }
}
