// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Cube memory (sparse, 16-byte blocks with a poison mark: HMC 2.1 "Poisoned Data Feature") and the mode registers reached with MODE READ / MODE WRITE (Table 97).
//! The register numbers are the Register Addendum's, which is not on disk: the registers below are "defined here".

use std::collections::{HashMap, HashSet};

#[derive(Default, Clone, Debug)]
pub struct Mem {
    blocks: HashMap<u64, [u8; 16]>,
    poison: HashSet<u64>,
}

impl Mem {
    /// `adrs` is the block address (the 4 LSBs are ignored).
    pub fn read(&self, adrs: u64) -> ([u8; 16], bool) {
        let k = adrs >> 4;
        (self.blocks.get(&k).copied().unwrap_or([0; 16]), self.poison.contains(&k))
    }
    pub fn write(&mut self, adrs: u64, d: [u8; 16]) {
        let k = adrs >> 4;
        self.poison.remove(&k);
        self.blocks.insert(k, d);
    }
    pub fn poison(&mut self, adrs: u64) {
        let k = adrs >> 4;
        self.blocks.remove(&k);
        self.poison.insert(k);
    }
}

/// Mode registers (defined here): numbers, access.
pub const REG_CUBE_ID: u32 = 0x0000_0001;
pub const REG_SCRATCH: u32 = 0x0000_0002;
pub const REG_ADDR_CFG: u32 = 0x0000_0003;
pub const REG_LINK_RETRY: u32 = 0x0000_0004;
pub const REG_STATUS: u32 = 0x0000_0005;

#[derive(Clone, Debug)]
pub struct Regs {
    pub cube_id: u8,
    pub scratch: u32,
    /// bits 1:0 max block size (0 = 32 B .. 3 = 256 B), bit 2 density (0 = 4 GB), bit 3 user map, 12:8 user vault LSB, 20:16 user bank LSB
    pub addr_cfg: u32,
    /// bits 4:0 IRTRY packets to send, 12:8 IRTRY packets to receive
    pub link_retry: u32,
}

impl Regs {
    pub fn new(cube_id: u8) -> Regs {
        // the block size defaults to 64 bytes ("Because the MAX block size is defaulted to 64 bytes")
        Regs { cube_id, scratch: 0, addr_cfg: 1, link_retry: 6 | (3 << 8) }
    }

    pub fn exists(reg: u32) -> bool {
        (REG_CUBE_ID..=REG_STATUS).contains(&reg)
    }

    pub fn read(&self, reg: u32) -> u32 {
        match reg {
            REG_CUBE_ID => self.cube_id as u32,
            REG_SCRATCH => self.scratch,
            REG_ADDR_CFG => self.addr_cfg,
            REG_LINK_RETRY => self.link_retry,
            REG_STATUS => 0,
            _ => 0,
        }
    }

    /// Write `size` bits (1 ..= 32) at bit `start` of register `reg`. Read-only and non-existent registers ignore the write.
    pub fn write(&mut self, reg: u32, start: u32, size: u32, v: u32) {
        let m = if size >= 32 { u32::MAX } else { (1u32 << size) - 1 };
        let m = m.checked_shl(start).unwrap_or(0);
        let sh = |old: u32| (old & !m) | ((v << start) & m);
        match reg {
            REG_SCRATCH => self.scratch = sh(self.scratch),
            REG_ADDR_CFG => self.addr_cfg = sh(self.addr_cfg),
            REG_LINK_RETRY => self.link_retry = sh(self.link_retry),
            _ => {}
        }
    }
}

/// Decode the ADRS field of a MODE request (Table 97): (register, start, size in bits).
pub fn mode_fields(adrs: u64) -> (u32, u32, u32) {
    let reg = (adrs & 0x3F_FFFF) as u32;
    let size = ((adrs >> 22) & 0x1F) as u32;
    let start = ((adrs >> 27) & 0x1F) as u32;
    (reg, start, if size == 0 { 32 } else { size })
}

/// Encode the ADRS field of a MODE request.
pub fn mode_adrs(reg: u32, start: u32, size: u32) -> u64 {
    (reg as u64 & 0x3F_FFFF) | (((size & 31) as u64) << 22) | (((start & 31) as u64) << 27)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_adrs_roundtrip() {
        for (r, s, z) in [(2u32, 0u32, 32u32), (3, 8, 5), (0x3F_FFFF, 31, 1)] {
            assert_eq!(mode_fields(mode_adrs(r, s, z)), (r, s, z));
        }
    }

    #[test]
    fn register_write_touches_only_the_field() {
        let mut r = Regs::new(1);
        r.write(REG_SCRATCH, 0, 32, 0xFFFF_FFFF);
        r.write(REG_SCRATCH, 8, 4, 0);
        assert_eq!(r.read(REG_SCRATCH), 0xFFFF_F0FF);
        r.write(REG_CUBE_ID, 0, 32, 7);
        assert_eq!(r.read(REG_CUBE_ID), 1, "read-only");
        r.write(0x99, 0, 32, 7);
        assert_eq!(r.read(0x99), 0);
    }

    #[test]
    fn poison_marks_and_a_write_clears() {
        let mut m = Mem::default();
        m.write(0x100, [7; 16]);
        m.poison(0x100);
        assert_eq!(m.read(0x100), ([0; 16], true));
        m.write(0x100, [9; 16]);
        assert_eq!(m.read(0x10F), ([9; 16], false));
    }
}
