// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The address map (HMC 2.1 "Memory Addressing", Tables 9 .. 11): the 34-bit request address ADRS to vault, bank, DRAM address and byte offset.
//! The default maps are "low interleave": the vault address sits just above the maximum block size, the bank address above the vault address. The user-defined map
//! (Address Mapping Mode Register, whose layout is in the Register Addendum that is not on disk) is modelled as two 5-bit LSB positions, as the text describes.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Density {
    G4,
    G8,
}

impl Density {
    pub fn bank_bits(self) -> u32 {
        match self {
            Density::G4 => 3,
            Density::G8 => 4,
        }
    }
    pub fn bytes(self) -> u64 {
        match self {
            Density::G4 => 4 << 30,
            Density::G8 => 8 << 30,
        }
    }
}

/// Maximum block size (32 / 64 / 128 / 256 bytes) of the Address Configuration register.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MaxBlock {
    B32,
    B64,
    B128,
    B256,
}

impl MaxBlock {
    pub fn bytes(self) -> u64 {
        match self {
            MaxBlock::B32 => 32,
            MaxBlock::B64 => 64,
            MaxBlock::B128 => 128,
            MaxBlock::B256 => 256,
        }
    }
    /// LSB position of the vault address in the default map
    pub fn vault_lsb(self) -> u32 {
        self.bytes().trailing_zeros()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Map {
    pub density: Density,
    pub block: MaxBlock,
    /// user-defined (vault LSB, bank LSB) of the ADRS field; None: the default map
    pub user: Option<(u32, u32)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Decoded {
    pub vault: u8,
    pub bank: u8,
    /// the 20-bit DRAM address (row and column)
    pub dram: u32,
    /// byte offset within the maximum block (bits [3:0] included)
    pub byte: u16,
}

impl Decoded {
    pub fn quadrant(&self) -> u8 {
        self.vault >> 3
    }
}

pub const ADRS_BITS: u32 = 34;

impl Map {
    pub fn new(density: Density, block: MaxBlock) -> Map {
        Map { density, block, user: None }
    }

    fn lsbs(&self) -> (u32, u32) {
        match self.user {
            Some(u) => u,
            None => {
                let v = self.block.vault_lsb();
                (v, v + 5)
            }
        }
    }

    pub fn decode(&self, adrs: u64) -> Decoded {
        let a = adrs & ((1u64 << ADRS_BITS) - 1);
        let (vl, bl) = self.lsbs();
        let bb = self.density.bank_bits();
        let vault = ((a >> vl) & 0x1F) as u8;
        let bank = ((a >> bl) & ((1 << bb) - 1)) as u8;
        // DRAM address: every bit of ADRS[33:4] that is neither vault nor bank (nor beyond the density), in order
        let mut dram = 0u32;
        let mut n = 0;
        for i in 4..ADRS_BITS {
            let in_v = i >= vl && i < vl + 5;
            let in_b = i >= bl && i < bl + bb;
            if in_v || in_b {
                continue;
            }
            if n < 20 {
                dram |= (((a >> i) & 1) as u32) << n;
                n += 1;
            }
        }
        Decoded { vault, bank, dram, byte: (a & (self.block.bytes() - 1)) as u16 }
    }

    /// Does `adrs` address memory inside the density of the cube? Bits above the density are ignored by the cube.
    pub fn in_range(&self, adrs: u64) -> bool {
        adrs < self.density.bytes()
    }

    /// The 16-byte block addresses (ADRS with the low 4 bits cleared) a request of `bytes` bytes at `adrs` touches: the address wraps inside its maximum block
    /// ("the DRAM column addressing will wrap within the maximum block size").
    pub fn blocks(&self, adrs: u64, bytes: usize) -> Vec<u64> {
        let b = self.block.bytes();
        let base = adrs & !(b - 1);
        let mut off = adrs & (b - 1) & !15;
        let mut v = Vec::with_capacity(bytes / 16);
        for _ in 0..bytes / 16 {
            v.push(base | off);
            off = (off + 16) & (b - 1);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_map_4gb_matches_table_10() {
        // 128 B max block, 4 GB: vault[4:0] = ADRS[11:7], bank[2:0] = ADRS[14:12]
        let m = Map::new(Density::G4, MaxBlock::B128);
        let d = m.decode((0b10110u64 << 7) | (0b101u64 << 12));
        assert_eq!((d.vault, d.bank), (0b10110, 0b101));
        assert_eq!(d.quadrant(), 2);
        // 32 B: vault [9:5], bank [12:10]
        let m = Map::new(Density::G4, MaxBlock::B32);
        let d = m.decode((0b00011u64 << 5) | (0b011u64 << 10));
        assert_eq!((d.vault, d.bank), (3, 3));
    }

    #[test]
    fn default_map_8gb_has_four_bank_bits() {
        let m = Map::new(Density::G8, MaxBlock::B256);
        let d = m.decode((0b11111u64 << 8) | (0b1001u64 << 13));
        assert_eq!((d.vault, d.bank), (31, 9));
        let d = m.decode(1u64 << 33);
        assert_eq!(d.dram, 0, "bit 33 is ignored for 8 GB");
        let d = m.decode(1u64 << 32);
        assert_eq!(d.dram, 1 << 19);
    }

    #[test]
    fn dram_bits_follow_the_table() {
        // 256 B, 4 GB: DRAM[3:0] = ADRS[7:4], DRAM[19:4] = ADRS[31:16]
        let m = Map::new(Density::G4, MaxBlock::B256);
        assert_eq!(m.decode(0x10).dram, 1);
        assert_eq!(m.decode(0x80).dram, 8);
        assert_eq!(m.decode(1 << 16).dram, 1 << 4);
        assert_eq!(m.decode(1 << 31).dram, 1 << 19);
        // 64 B, 4 GB: DRAM[1:0] = ADRS[5:4], DRAM[19:2] = ADRS[31:14]; bits 33:32 ignored
        let m = Map::new(Density::G4, MaxBlock::B64);
        assert_eq!(m.decode(0x30).dram, 3);
        assert_eq!(m.decode(1 << 14).dram, 1 << 2);
        assert_eq!(m.decode(3u64 << 32).dram, 0);
    }

    #[test]
    fn requests_wrap_inside_the_maximum_block() {
        // "a 48-byte READ starting at byte 32 of a 64-byte block: bytes 32..63 then 0..15"
        let m = Map::new(Density::G4, MaxBlock::B64);
        assert_eq!(m.blocks(0x1000 + 32, 48), vec![0x1020, 0x1030, 0x1000]);
    }

    #[test]
    fn user_map_uses_the_given_lsbs() {
        let m = Map { density: Density::G4, block: MaxBlock::B64, user: Some((20, 25)) };
        let d = m.decode((7u64 << 20) | (5u64 << 25));
        assert_eq!((d.vault, d.bank), (7, 5));
    }
}
