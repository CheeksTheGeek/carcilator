// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Target behaviours: the register block that `rtl/periph_ref/i2c_target_regs.sv` implements, and a 24Cxx-style EEPROM.
//!
//! The EEPROM follows the behaviour common to the 24xx family (byte write, page write with wrap inside the page, current address
//! read, random read, sequential read wrapping at the end of the array, write cycle during which the device does not acknowledge
//! its address, so the controller can "acknowledge poll"). No datasheet PDF was available to cite section by section: every
//! behaviour here is "defined here" (README) and the numbers (page size, tWC) are parameters.

use super::target::Behavior;
use crate::{MS, Ps};

/// 16 registers behind a one-byte register pointer (defined here; the RTL implements the same): register 0 is read-only 0xA5,
/// register 1 is a read-only count of accepted data writes (mod 256), registers 2..15 are read/write. The first byte of a write
/// transfer sets the pointer, every further byte writes `regs[ptr]` and increments it, a read returns `regs[ptr]` and increments
/// it (the pointer wraps at 16). A general call with second byte 0x06 resets registers 2..15 to 0 and the pointer to 0.
#[derive(Clone, Debug)]
pub struct RegBlock {
    pub regs: [u8; 16],
    pub ptr: u8,
    got_ptr: bool,
    writes: u8,
    /// Clock stretch after each acknowledged byte.
    pub stretch: Ps,
}

impl RegBlock {
    pub const ID: u8 = 0xA5;
    pub fn new() -> RegBlock {
        let mut regs = [0; 16];
        regs[0] = RegBlock::ID;
        RegBlock { regs, ptr: 0, got_ptr: false, writes: 0, stretch: 0 }
    }
}

impl Default for RegBlock {
    fn default() -> RegBlock {
        RegBlock::new()
    }
}

impl Behavior for RegBlock {
    fn select(&mut self, _t: Ps, _a: u8, read: bool) -> bool {
        if !read {
            self.got_ptr = false;
        }
        true
    }
    fn write(&mut self, _t: Ps, byte: u8) -> bool {
        if !self.got_ptr {
            self.ptr = byte & 15;
            self.got_ptr = true;
        } else {
            let p = self.ptr as usize;
            if p >= 2 {
                self.regs[p] = byte;
            }
            self.writes = self.writes.wrapping_add(1);
            self.regs[1] = self.writes;
            self.ptr = (self.ptr + 1) & 15;
        }
        true
    }
    fn read(&mut self, _t: Ps) -> u8 {
        let v = self.regs[self.ptr as usize];
        self.ptr = (self.ptr + 1) & 15;
        v
    }
    fn general_call(&mut self, _t: Ps, index: usize, byte: u8) -> bool {
        if index == 0 && byte == 0x06 {
            for r in &mut self.regs[2..] {
                *r = 0;
            }
            self.ptr = 0;
            self.writes = 0;
            self.regs[1] = 0;
            return true;
        }
        false
    }
    fn stretch(&mut self, _t: Ps) -> Ps {
        self.stretch
    }
}

/// A 24Cxx-style EEPROM.
#[derive(Clone, Debug)]
pub struct Eeprom {
    pub mem: Vec<u8>,
    /// Page size in bytes (a power of two).
    pub page: usize,
    /// Memory address bytes after the device address (1 for 24C01..24C16, 2 for 24C32 and larger).
    pub addr_bytes: u8,
    /// Memory address bits carried in the low bits of the device address (24C04: 1, 24C08: 2, 24C16: 3).
    pub block_bits: u8,
    /// Write cycle time.
    pub twc: Ps,
    /// Write protect: data bytes are NACKed and nothing is written.
    pub wp: bool,
    pub busy_until: Ps,
    ptr: usize,
    block: usize,
    addr_got: u8,
    in_write: bool,
    buf: Vec<(usize, u8)>,
    pub writes: u64,
    pub write_cycles: u64,
    /// Address polls refused because a write cycle was running.
    pub nacked_busy: u64,
}

impl Eeprom {
    /// `size` bytes, e.g. `Eeprom::new(256, 8, 1, 0)` is a 24C02 (page 8).
    pub fn new(size: usize, page: usize, addr_bytes: u8, block_bits: u8) -> Eeprom {
        Eeprom {
            mem: vec![0xFF; size],
            page,
            addr_bytes,
            block_bits,
            twc: 5 * MS,
            wp: false,
            busy_until: 0,
            ptr: 0,
            block: 0,
            addr_got: 0,
            in_write: false,
            buf: Vec::new(),
            writes: 0,
            write_cycles: 0,
            nacked_busy: 0,
        }
    }
    /// 24C02: 256 bytes, 8-byte pages, one address byte.
    pub fn c02() -> Eeprom {
        Eeprom::new(256, 8, 1, 0)
    }
    /// 24C256: 32 KB, 64-byte pages, two address bytes.
    pub fn c256() -> Eeprom {
        Eeprom::new(32 * 1024, 64, 2, 0)
    }
    /// The current address pointer (a read without an address returns `mem[pointer]`).
    pub fn pointer(&self) -> usize {
        self.ptr
    }
    /// Move the address pointer (additive, for wrappers such as the HDMI E-DDC segment pointer).
    pub fn set_pointer(&mut self, p: usize) {
        self.ptr = p % self.mem.len();
    }
    fn next_in_page(&self, p: usize) -> usize {
        (p & !(self.page - 1)) | ((p + 1) & (self.page - 1))
    }
}

impl Behavior for Eeprom {
    fn select(&mut self, t: Ps, a7: u8, read: bool) -> bool {
        if t < self.busy_until {
            self.nacked_busy += 1;
            return false;
        }
        if self.block_bits > 0 {
            self.block = (a7 as usize & ((1 << self.block_bits) - 1)) << (8 * self.addr_bytes as usize);
        }
        if !read {
            self.addr_got = 0;
            self.in_write = true;
            self.buf.clear();
        } else {
            self.in_write = false;
            if self.block_bits > 0 {
                // the block bits of a read select the 256-byte block of the current address
                self.ptr = (self.ptr & ((1 << (8 * self.addr_bytes as usize)) - 1)) | self.block;
            }
        }
        true
    }
    fn write(&mut self, _t: Ps, byte: u8) -> bool {
        if self.addr_got < self.addr_bytes {
            let sh = 8 * (self.addr_bytes - 1 - self.addr_got) as usize;
            if self.addr_got == 0 {
                self.ptr = self.block;
            }
            self.ptr |= (byte as usize) << sh;
            self.ptr %= self.mem.len();
            self.addr_got += 1;
            return true;
        }
        if self.wp {
            return false;
        }
        self.buf.push((self.ptr, byte));
        self.ptr = self.next_in_page(self.ptr);
        true
    }
    fn read(&mut self, _t: Ps) -> u8 {
        let v = self.mem[self.ptr % self.mem.len()];
        self.ptr = (self.ptr + 1) % self.mem.len();
        v
    }
    fn start(&mut self, _t: Ps) {
        // a repeated START abandons data bytes that have not been committed by a STOP
        if self.in_write && !self.buf.is_empty() {
            self.buf.clear();
        }
    }
    fn stop(&mut self, t: Ps) {
        if self.in_write && !self.buf.is_empty() {
            for (a, b) in self.buf.drain(..) {
                self.mem[a] = b;
                self.writes += 1;
            }
            self.write_cycles += 1;
            self.busy_until = t + self.twc;
        }
        self.in_write = false;
    }
}
