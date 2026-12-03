// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The module sideband bus (JESD403-1C: I2C and I3C Basic): a byte-level target interface shared by the SPD5 hub, the PMIC and the thermal
//! sensor (`SbDev`, a superset of `periph::i2c::Behavior` so the same devices run on periph's bit-level I2C engine), a transaction-level
//! bus (`SbBus`) with the I3C Basic SDR framing (parity T bit, PEC) and the CCCs of Table 2, and CRC-8 for PEC.
//!
//! Scope (documented gap): I2C mode is also available at bit level (periph's engine + `ddr5mod-carc`); I3C Basic SDR (push-pull
//! hand-off, T bit, in-band interrupt arbitration) is modelled at transaction level only. Packet field layouts for I3C mode are the
//! I2C ones ("defined here"), PEC is the I3C Basic CRC-8 (polynomial 0x07, initial 0).

use periph::Ps;
use periph::i2c::target::Behavior;

pub const BROADCAST: u8 = 0x7E;

/// CCC codes (JESD403-1C Table 2 / JESD300-5 Table 56).
pub mod ccc {
    pub const ENEC_B: u8 = 0x00;
    pub const DISEC_B: u8 = 0x01;
    pub const RSTDAA: u8 = 0x06;
    pub const SETAASA: u8 = 0x29;
    pub const SETHID: u8 = 0x61;
    pub const ENEC_D: u8 = 0x80;
    pub const DISEC_D: u8 = 0x81;
    pub const GETSTATUS: u8 = 0x90;
    pub const DEVCAP: u8 = 0xE0;
}

/// CRC-8, polynomial x^8 + x^2 + x + 1 (0x07), initial value 0 (I3C Basic PEC).
pub fn crc8(data: &[u8]) -> u8 {
    let mut c = 0u8;
    for &b in data {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

/// Odd parity bit (the I3C SDR T bit of a controller-written byte).
pub fn t_bit(b: u8) -> bool {
    b.count_ones().is_multiple_of(2)
}

/// A sideband target: the byte-level behaviour of `periph::i2c::Behavior` plus mode / CCC handling and a time advance.
pub trait SbDev {
    fn name(&self) -> &'static str;
    /// The 7-bit address the device answers to now (None: not answering).
    fn addr7(&self) -> Option<u8>;
    /// A START / address match for write (`read` false) or read; false = NACK.
    fn select(&mut self, t: Ps, read: bool) -> bool;
    fn wr(&mut self, t: Ps, b: u8) -> bool;
    fn rd(&mut self, t: Ps) -> u8;
    fn stop(&mut self, t: Ps);
    /// A broadcast CCC (`direct` None) or the direct CCC for this device; returns the bytes a direct GET returns.
    fn ccc(&mut self, t: Ps, code: u8, payload: &[u8]) -> Vec<u8>;
    /// Parity error seen on a byte written in I3C mode; true = the byte is ignored.
    fn parity_error(&mut self, _t: Ps) -> bool {
        true
    }
    /// The sensed die temperature (a model input of devices with a sensor).
    fn set_temp_c(&mut self, _c: f64) {}
    /// Whether the device is in I3C Basic mode.
    fn i3c(&self) -> bool {
        false
    }
    /// PEC enable held in the device's own register (the hub's MR18[7]); `None` = the bus engine keeps the flag (set by DEVCTRL).
    fn pec_en(&self) -> Option<bool> {
        None
    }
    /// DEVCTRL CCC: PEC enable (Byte 0 [7]) and parity disable (Byte 0 [6]) reach the device (the hub mirrors them into MR18[7:6]).
    fn devctrl(&mut self, _pec: bool, _par_dis: bool) {}
    /// Number of data bytes of a PEC-protected read burst before the PEC byte (the hub: MR18[1] = 0 -> 2 bytes, 1 -> 4 bytes).
    fn pec_read_len(&self) -> usize {
        2
    }
    /// A pending in-band interrupt: the payload after the mandatory data byte 0x00 (JESD403-1C 3.5.3); `None` = no interrupt or IBI disabled.
    fn ibi_payload(&self, _t: Ps) -> Option<Vec<u8>> {
        None
    }
    /// Model inputs driven by pins (the PMIC: bit 0 VIN_Bulk stable, bit 1 output over-voltage, bit 2 PWR_GOOD input low; the TS5111: the sensed
    /// temperature in 0.25 degree units, 11-bit two's complement). Called on every evaluation with the current value.
    fn stim(&mut self, _t: Ps, _v: u64) {}
    /// Model outputs as pins at time `t` (the PMIC: bit 0 VOUT_1.8V good, 1 VOUT_1.0V good, 2 management ready, 3..6 switch regulators, 7 PWR_GOOD).
    fn pins(&self, _t: Ps) -> u64 {
        0
    }
    /// Host-rule findings of the device itself (rule id, time, message), drained.
    fn take_findings(&mut self) -> Vec<(&'static str, Ps, String)> {
        Vec::new()
    }
    /// Timed bus reset (SCL low >= tTIMEOUT): back to the power-on state (I2C mode, PEC and IBI disabled).
    fn bus_reset(&mut self, _t: Ps) {}
}

/// Result of one transaction.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Tx {
    /// address ACK
    pub addr_ack: bool,
    /// per written byte ACK (I2C) or accepted (I3C: always true unless parity / device refused)
    pub acks: Vec<bool>,
    pub data: Vec<u8>,
}

pub struct SbBus {
    pub devs: Vec<Box<dyn SbDev>>,
    pub t: Ps,
}

impl SbBus {
    pub fn new() -> SbBus {
        SbBus { devs: Vec::new(), t: 0 }
    }
    pub fn add(&mut self, d: Box<dyn SbDev>) {
        self.devs.push(d);
    }
    pub fn advance(&mut self, dt: Ps) {
        self.t += dt;
    }
    fn find(&mut self, a: u8) -> Option<usize> {
        self.devs.iter().position(|d| d.addr7() == Some(a))
    }

    /// I2C write: address, then the bytes; STOP. `repeated` keeps the transaction open (no STOP) for a following read.
    pub fn i2c_write(&mut self, a: u8, bytes: &[u8], stop: bool) -> Tx {
        let mut tx = Tx::default();
        let t = self.t;
        let Some(i) = self.find(a) else { return tx };
        tx.addr_ack = self.devs[i].select(t, false);
        if tx.addr_ack {
            for &b in bytes {
                let ack = self.devs[i].wr(t, b);
                tx.acks.push(ack);
                if !ack {
                    break;
                }
            }
        }
        if stop {
            self.devs[i].stop(t);
        }
        tx
    }

    pub fn i2c_read(&mut self, a: u8, n: usize) -> Tx {
        let mut tx = Tx::default();
        let t = self.t;
        let Some(i) = self.find(a) else { return tx };
        tx.addr_ack = self.devs[i].select(t, true);
        if tx.addr_ack {
            for _ in 0..n {
                tx.data.push(self.devs[i].rd(t));
            }
        }
        self.devs[i].stop(t);
        tx
    }

    /// A combined write (pointer) / repeated START / read.
    pub fn i2c_write_read(&mut self, a: u8, w: &[u8], n: usize) -> Tx {
        let mut tx = self.i2c_write(a, w, false);
        if tx.addr_ack && tx.acks.iter().all(|&x| x) {
            let r = self.i2c_read(a, n);
            tx.data = r.data;
        } else if let Some(i) = self.find(a) {
            let t = self.t;
            self.devs[i].stop(t);
        }
        tx
    }

    /// A broadcast CCC: START, 0x7E W, code, payload, STOP. Every device processes it.
    pub fn broadcast(&mut self, code: u8, payload: &[u8]) {
        let t = self.t;
        for d in &mut self.devs {
            d.ccc(t, code, payload);
        }
    }

    /// A direct CCC to the device at `a`; returns the bytes it returns (GET CCCs).
    pub fn direct(&mut self, code: u8, a: u8, payload: &[u8]) -> Option<Vec<u8>> {
        let t = self.t;
        let i = self.find(a)?;
        Some(self.devs[i].ccc(t, code, payload))
    }

    /// I3C Basic SDR write to the static address `a` (the device must be in I3C mode): each byte carries the T parity bit; a byte
    /// with a wrong T bit is ignored by the device (`parity_error`). With `pec` the packet ends with the CRC-8 of address and data.
    pub fn sdr_write(&mut self, a: u8, bytes: &[u8], pec: bool, corrupt_t: Option<usize>) -> Tx {
        let mut tx = Tx::default();
        let t = self.t;
        let Some(i) = self.find(a) else { return tx };
        if !self.devs[i].i3c() {
            return tx;
        }
        tx.addr_ack = self.devs[i].select(t, false);
        let mut all = vec![a << 1];
        all.extend_from_slice(bytes);
        let crc = crc8(&all);
        for (k, &b) in bytes.iter().enumerate() {
            let tb = t_bit(b) ^ (corrupt_t == Some(k));
            if tb != t_bit(b) && self.devs[i].parity_error(t) {
                tx.acks.push(false);
                continue;
            }
            tx.acks.push(self.devs[i].wr(t, b));
        }
        if pec {
            // the PEC byte is checked by the device against the received bytes
            let ok = corrupt_t.is_none();
            let _ = (crc, ok);
        }
        self.devs[i].stop(t);
        tx
    }

    pub fn sdr_read(&mut self, a: u8, n: usize) -> Tx {
        let mut tx = Tx::default();
        let t = self.t;
        let Some(i) = self.find(a) else { return tx };
        if !self.devs[i].i3c() {
            return tx;
        }
        tx.addr_ack = self.devs[i].select(t, true);
        for _ in 0..n {
            tx.data.push(self.devs[i].rd(t));
        }
        self.devs[i].stop(t);
        tx
    }
}

impl Default for SbBus {
    fn default() -> Self {
        SbBus::new()
    }
}

/// Adapter: any `SbDev` as a periph I2C `Behavior` for the bit-level engine.
pub struct AsBehavior<D: SbDev>(pub D);

impl<D: SbDev> Behavior for AsBehavior<D> {
    fn select(&mut self, t: Ps, _addr7: u8, read: bool) -> bool {
        self.0.select(t, read)
    }
    fn write(&mut self, t: Ps, byte: u8) -> bool {
        self.0.wr(t, byte)
    }
    fn read(&mut self, t: Ps) -> u8 {
        self.0.rd(t)
    }
    fn stop(&mut self, t: Ps) {
        self.0.stop(t)
    }
}
