// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SPD memory device on an I2C bus, built on `periph::i2c`: a [`SpdHub`] is the `periph::i2c::Eeprom` array (page write, write cycle,
//! acknowledge polling, sequential read) behind a block-protect mask.
//!
//! JESD406-5D defines contents, not a bus: it names the SPD5118 / ESPD5216 devices and their 16 write-protection blocks of 64 bytes, says that
//! the supplier must set the protect bits of blocks 0~8 after programming and that blocks 10~15 should stay unprotected, and defers to
//! JESD300-5 for the block protect command protocol (not available here). Everything below beyond that is "defined here"
//! (`docs/ref/spd/README.md`): 7-bit address `0b1010_HID`, two address bytes, 8-byte pages, a 5 ms write cycle, the protect mask fixed at
//! power-up, and a data byte for a protected block answered with a not-acknowledge.

use crate::layout::{BLOCK_LEN, IMAGE_LEN};
use periph::Ps;
use periph::i2c::devices::Eeprom;
use periph::i2c::target::{Behavior, Target, TargetCfg};

/// Block-protect mask of a delivered module: blocks 0 through 8 (section 7).
pub const DELIVERED_PROTECT: u16 = 0x01FF;

/// Default 7-bit device address (`0b1010_000`, HID 0).
pub const DEFAULT_ADDR: u8 = 0x50;

pub struct SpdHub {
    /// The array: `periph`'s 24Cxx model (1024 bytes, two address bytes, 8-byte pages).
    pub eeprom: Eeprom,
    /// Bit n set = block n (bytes 64n ..= 64n+63) is write protected.
    pub protect: u16,
    n_addr: u8,
    /// Data bytes refused because their block is protected.
    pub refused: u64,
    /// Defect injection for the scoreboard negative control: the byte at this address reads with bit 0 inverted on every second read of it.
    pub glitch: Option<usize>,
    glitch_reads: u64,
}

impl SpdHub {
    pub fn new(image: &[u8; IMAGE_LEN], protect: u16) -> SpdHub {
        let mut eeprom = Eeprom::new(IMAGE_LEN, 8, 2, 0);
        eeprom.mem.copy_from_slice(image);
        SpdHub { eeprom, protect, n_addr: 0, refused: 0, glitch: None, glitch_reads: 0 }
    }
    /// The array contents.
    pub fn image(&self) -> &[u8] {
        &self.eeprom.mem
    }
    fn blocked(&self, addr: usize) -> bool {
        self.protect >> (addr / BLOCK_LEN) & 1 == 1
    }
}

impl Behavior for SpdHub {
    fn select(&mut self, t: Ps, a7: u8, read: bool) -> bool {
        if !read {
            self.n_addr = 0;
        }
        self.eeprom.select(t, a7, read)
    }
    fn write(&mut self, t: Ps, byte: u8) -> bool {
        if self.n_addr < 2 {
            self.n_addr += 1;
            return self.eeprom.write(t, byte);
        }
        if self.blocked(self.eeprom.pointer()) {
            self.refused += 1;
            return false;
        }
        self.eeprom.write(t, byte)
    }
    fn read(&mut self, t: Ps) -> u8 {
        let a = self.eeprom.pointer() % IMAGE_LEN;
        let v = self.eeprom.read(t);
        if self.glitch == Some(a) {
            self.glitch_reads += 1;
            if self.glitch_reads.is_multiple_of(2) {
                return v ^ 1;
            }
        }
        v
    }
    fn start(&mut self, t: Ps) {
        self.eeprom.start(t)
    }
    fn stop(&mut self, t: Ps) {
        self.eeprom.stop(t)
    }
    fn stretch(&mut self, t: Ps) -> Ps {
        self.eeprom.stretch(t)
    }
}

/// An SPD device target at 7-bit address `addr`.
pub fn target(image: &[u8; IMAGE_LEN], protect: u16, addr: u8) -> Target<SpdHub> {
    Target::new(TargetCfg::seven(addr), SpdHub::new(image, protect))
}

periph::rule_enum! {
    /// Rules about the device as a host sees it (a probe writes the byte it just read, so a protected block keeps its data either way).
    pub enum DeviceRule {
        ProtectedBlocks => ("SPD-P1", "Section 7 (\"must set the write protect bits for SPD device blocks 0 through 8\"); NACK of the data byte defined here", "a data byte written into blocks 0 through 8 of a delivered module is refused (not acknowledged) and the byte keeps its value"),
        UserBlocksOpen => ("SPD-P2", "Section 7 and Blocks 10~15 (\"should not assert write protect on blocks 10~15\")", "a data byte written into blocks 10 through 15 is accepted (acknowledged) unless the customer asked for protection"),
    }
}

/// One probe of a block: a write of the byte read there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Probe {
    pub block: u8,
    pub data_acked: bool,
    /// The byte read back after the probe equals the byte read before it.
    pub unchanged: bool,
}

/// Judge probes of a delivered module. Blocks 9 is not constrained by the spec (only 0~8 must be protected, 10~15 should not be).
pub fn device_check(probes: &[Probe]) -> Vec<(DeviceRule, u8, String)> {
    let mut out = Vec::new();
    for p in probes {
        if p.block <= 8 && (p.data_acked || !p.unchanged) {
            out.push((DeviceRule::ProtectedBlocks, p.block, format!("block {} accepted a write", p.block)));
        }
        if p.block >= 10 && !p.data_acked {
            out.push((DeviceRule::UserBlocksOpen, p.block, format!("block {} refused a write", p.block)));
        }
    }
    out
}
