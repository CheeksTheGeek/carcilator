// SPDX-License-Identifier: GPL-3.0-or-later
//! C: mem.c. Engine port (PORTING.md sections 5 and 6): the node's sparse memory (a 4096-entry hashed primary table of
//! secondary tables of 4K pages), its 4K configuration space and the configuration space write mask.
//!
//! `PrimaryTable[node]`, `pCfgSpace[node]` and `pCfgSpaceMask[node]` are the fields of [`MemState`] (`Engine::mem`). The C
//! global `pCfgSpace`/`pCfgSpaceMask` pointer tables (allocated by the first node to write) have no per-node meaning: a node's
//! config space exists exactly when its own `pCfgSpace[node]` does, so only that is kept.
//!
//! Deviations from C that cannot change a defined run: memory the C leaves uninitialised after `malloc` is zero here, and an
//! index past the end of a 4K config space page (undefined in C) is ignored on write and reads as zero.

#![allow(clippy::needless_return, clippy::collapsible_if, clippy::collapsible_else_if)]

use crate::bus::addr::PVH_FATAL;
use crate::displink::{FMT_NORMAL, FMT_RED};
use crate::node::Engine;
#[allow(unused_imports)]
use crate::types::*;

/// `TABLESIZE`.
pub const TABLESIZE: usize = 4096;
/// `TABLEMASK`.
pub const TABLEMASK: u64 = (TABLESIZE as u64) - 1;
/// `MEM_BAD_STATUS`.
pub const MEM_BAD_STATUS: i32 = 1;
/// `MEM_GOOD_STATUS`.
pub const MEM_GOOD_STATUS: i32 = 0;

/// The address tag of a primary table entry (`addr & 0xffffffffff000000`).
const PRIMARY_TAG_MASK: u64 = 0xffff_ffff_ff00_0000;

/// `PrimaryTbl_t`: one primary table entry. `p` is the secondary table (4096 page pointers, each a 4K page).
#[derive(Clone, Debug, Default)]
pub struct PrimaryEntry {
    pub p: Option<Vec<Option<Vec<u8>>>>,
    pub addr: u64,
    pub valid: bool,
}

/// mem.c per-node state (`PrimaryTable[node]`, `pCfgSpace[node]`, `pCfgSpaceMask[node]`); `None` is the C `NULL`.
#[derive(Clone, Debug, Default)]
pub struct MemState {
    pub primary: Option<Vec<PrimaryEntry>>,
    pub cfg_space: Option<Vec<u8>>,
    pub cfg_mask: Option<Vec<u8>>,
    /// Write-1-to-clear bits of the configuration space (`link_opts`: Link Status bits 14 and 15), `None` = none (the C behaviour).
    pub cfg_w1c: Option<Vec<u8>>,
}

/// The byte-enable test shared by `WriteRamByteBlock` and `WriteConfigSpaceBuf`: first-DW enables for the first four bytes,
/// last-DW enables for the last four, everything in between.
fn byte_enabled(idx: i32, length: i32, fbe: i32, lbe: i32) -> bool {
    (idx < 4 && ((1 << idx) & fbe) != 0)
        || (idx >= (length - 4) && ((1 << (4 - (length - idx))) & lbe) != 0)
        || (idx >= 4 && idx < (length - 4))
}

/// `data[idx] & 0xff` of a possibly short buffer.
fn byte_of(data: &[PktData], idx: i32) -> u8 {
    data.get(idx as usize).copied().unwrap_or(0) as u8
}

/// The four bytes of a word, least significant first (the `buff[0..4]` of `WriteConfigSpace`/`WriteConfigSpaceMask`).
fn word_bytes(data: u32) -> [PktData; 4] {
    [(data & 0xff) as PktData, ((data >> 8) & 0xff) as PktData, ((data >> 16) & 0xff) as PktData, ((data >> 24) & 0xff) as PktData]
}

/// The word of four bytes, least significant first.
fn bytes_word(buff: &[PktData; 4]) -> u32 {
    ((buff[3] as u32 & 0xff) << 24) | ((buff[2] as u32 & 0xff) << 16) | ((buff[1] as u32 & 0xff) << 8) | (buff[0] as u32 & 0xff)
}

impl Engine {
    /// C: mem.c:InitialiseMem
    pub fn initialise_mem(&mut self) {
        self.mem.primary = None;
    }

    /// C: mem.c:InitialisePrimaryTable (static: reshaped to take the table slice)
    pub(crate) fn initialise_primary_table(table: &mut [PrimaryEntry]) {
        for e in table.iter_mut().take(TABLESIZE) {
            e.valid = false;
        }
    }

    /// C: mem.c:InitialiseTable (static: reshaped to take the table slice)
    pub(crate) fn initialise_table(table: &mut [Option<Vec<u8>>]) {
        for e in table.iter_mut().take(TABLESIZE) {
            *e = None;
        }
    }

    /// C: mem.c:bitrev (static: pure, so no `self`)
    ///
    /// An efficient bit reverse, up to 32 bits.
    pub(crate) fn bitrev(data: u32, bits: i32) -> u32 {
        let mut result: u64 = data as u64;
        // Compare each of the bottom bits with reflected top bits
        let mut i = 0;
        while i < bits / 2 {
            // If top and bottom bits different, invert both bits
            if (((result >> (bits - 1 - i * 2)) ^ result) & (1u64 << i)) != 0 {
                result ^= (1u64 << i) | (1u64 << (bits - 1 - i));
            }
            i += 1;
        }
        (result & ((1u64 << bits) - 1)) as u32
    }

    /// C: mem.c:GenHash12 (static: pure, so no `self`)
    ///
    /// A cheap and cheerful hash.
    pub(crate) fn gen_hash12(addr: u64) -> u32 {
        let mut munge: u64 = 0;
        munge ^= (addr >> 52) & 0xfff;
        munge ^= (addr >> 40) & 0xfff;
        munge ^= (addr >> 32) & 0xff;
        munge ^= (addr >> 24) & 0xff;
        Self::bitrev((munge & 0xfff) as u32, 12)
    }

    /// C: mem.c:WriteRamByteBlock
    // SIG: data: pointer: slice (C length implicit); a single out-value is a one-element slice
    pub fn write_ram_byte_block(&mut self, addr: u64, data: &[PktData], fbe: i32, lbe: i32, length: i32) {
        let mut pidx = Self::gen_hash12(addr) as usize;
        let idx0 = pidx;
        let sidx = ((addr >> 12) & TABLEMASK) as usize;
        let offset = (addr & TABLEMASK) as usize;

        if (addr & !TABLEMASK) != (addr.wrapping_add(length as i64 as u64).wrapping_sub(1) & !TABLEMASK) {
            crate::vprint!(
                "WriteRamByteBlock: {}***Error --- block write crosses 4K boundary (addr=0x{:x} len=0x{:x}{}\n",
                FMT_RED,
                addr,
                length as u32,
                FMT_NORMAL
            );
            self.port.stop(PVH_FATAL);
            return;
        }

        // No primary table, so allocate some space for one and initialise
        let table = self.mem.primary.get_or_insert_with(|| {
            let mut t = vec![PrimaryEntry::default(); TABLESIZE];
            Self::initialise_primary_table(&mut t);
            t
        });

        // Whilst we have a collision, increment primary offset until an invalid entry, or we matched address
        while table[pidx].valid && table[pidx].addr != (addr & PRIMARY_TAG_MASK) {
            pidx = (pidx + 1) % TABLESIZE;

            // If we have searched through the whole table....
            if pidx == idx0 {
                crate::vprint!("WriteRamByteBlock: {}***Error --- ran out of primary table space{}\n", FMT_RED, FMT_NORMAL);
                self.port.stop(PVH_FATAL);
                return;
            }
        }

        // If first time we have written to this block, validate it
        let entry = &mut table[pidx];
        if !entry.valid {
            entry.valid = true;
            entry.addr = addr & PRIMARY_TAG_MASK;
            entry.p = None;
        }

        // No secondary table, so allocate some space for one and initialise
        let secondary = entry.p.get_or_insert_with(|| {
            let mut t = vec![None; TABLESIZE];
            Self::initialise_table(&mut t);
            t
        });

        // No memory block allocated, so allocate some space
        let page = secondary[sidx].get_or_insert_with(|| vec![0u8; TABLESIZE]);

        for idx in 0..length {
            if byte_enabled(idx, length, fbe, lbe) {
                if let Some(b) = page.get_mut(idx as usize + offset) {
                    *b = byte_of(data, idx);
                }
            }
        }
    }

    /// C: mem.c:ReadRamByteBlock
    // SIG: data: pointer: slice (C length implicit); a single out-value is a one-element slice
    pub fn read_ram_byte_block(&mut self, addr: u64, data: &mut [PktData], length: i32) -> i32 {
        let mut pidx = Self::gen_hash12(addr) as usize;
        let idx0 = pidx;
        let sidx = ((addr >> 12) & TABLEMASK) as usize;
        let offset = (addr & TABLEMASK) as usize;

        // C-BUG: the end is tested at addr+length, not addr+length-1 (as the write does), so a read that ends exactly at the
        // end of a 4K page is reported as crossing it. Ported as is.
        if (addr & !TABLEMASK) != (addr.wrapping_add(length as i64 as u64) & !TABLEMASK) {
            crate::vprint!("ReadRamByteBlock: {}***Error --- block read crosses 4K boundary{}\n", FMT_RED, FMT_NORMAL);
            self.port.stop(PVH_FATAL);
            return MEM_BAD_STATUS;
        }

        let Some(table) = self.mem.primary.as_ref() else {
            crate::vprint!("ReadRamByteBlock: {}***Error --- reading from uninitialised primary table{}\n", FMT_RED, FMT_NORMAL);
            return MEM_BAD_STATUS;
        };

        // Whilst we have detected a collision, increment primary offset until an invalid entry or we matched address
        while table[pidx].valid && table[pidx].addr != (addr & PRIMARY_TAG_MASK) {
            pidx = (pidx + 1) % TABLESIZE;

            // If we searched the whole table...
            if pidx == idx0 {
                crate::vprint!("ReadRamByteBlock: {}***Error --- address does not exist in primary table{}\n", FMT_RED, FMT_NORMAL);
                self.port.stop(PVH_FATAL);
                return MEM_BAD_STATUS;
            }
        }

        // No secondary table, so flag an error
        let Some(secondary) = table[pidx].p.as_ref() else {
            crate::vprint!("ReadRamByteBlock: {}***Error --- reading from uninitialised secondary table{}\n", FMT_RED, FMT_NORMAL);
            return MEM_BAD_STATUS;
        };

        // No memory block allocated, so flag an error
        let Some(page) = secondary[sidx].as_ref() else {
            crate::vprint!("ReadRamByteBlock: {}***Error --- reading from uninitialised memory block{}\n", FMT_RED, FMT_NORMAL);
            return MEM_BAD_STATUS;
        };

        for idx in 0..length {
            if let Some(d) = data.get_mut(idx as usize) {
                *d = page.get(idx as usize + offset).copied().unwrap_or(0) as PktData;
            }
        }

        MEM_GOOD_STATUS
    }

    /// C: mem.c:WriteRamByte
    ///
    /// Write a data byte to memory.
    pub fn write_ram_byte(&mut self, inaddr: u64, data: u32) {
        let addr = inaddr & !3u64;
        let addr_lo = (inaddr & 3) as usize;
        let fbe = 0x1 << addr_lo;
        let mut buf: [PktData; 4] = [0; 4];
        buf[addr_lo] = (data & 0xff) as PktData;

        self.write_ram_byte_block(addr, &buf, fbe, 0, 4);
    }

    /// C: mem.c:WriteRamHWord
    ///
    /// Write a data half word to memory.
    pub fn write_ram_h_word(&mut self, addr: u64, data: u32, le: i32) {
        let addr_lo = (addr & 2) as i32;
        let fbe = if le != 0 { 0x3 << addr_lo } else { 0xc >> addr_lo };
        let data_out = if addr_lo != 0 { data << 16 } else { data };
        let mut buf: [PktData; 4] = [0; 4];

        for (i, b) in buf.iter_mut().enumerate() {
            let i = i as u32;
            let v = if le != 0 { (data_out >> (i * 8)) & 0xffff } else { data_out >> ((3 - i) * 8) };
            *b = (v & 0xff) as PktData;
        }

        self.write_ram_byte_block(addr & !3u64, &buf, fbe, 0x0, 4);
    }

    /// C: mem.c:WriteRamWord
    ///
    /// Write a data word to memory.
    pub fn write_ram_word(&mut self, addr: u64, data: u32, le: i32) {
        let mut buf: [PktData; 4] = [0; 4];

        for (i, b) in buf.iter_mut().enumerate() {
            let i = i as u32;
            let v = if le != 0 { data >> (i * 8) } else { data >> ((3 - i) * 8) };
            *b = (v & 0xff) as PktData;
        }

        self.write_ram_byte_block(addr & !3u64, &buf, 0xf, 0x0, 4);
    }

    /// C: mem.c:WriteRamDWord
    ///
    /// Write a double data word (64 bits) to memory.
    pub fn write_ram_d_word(&mut self, addr: u64, data: u64, le: i32) {
        let mut buf: [PktData; 8] = [0; 8];

        for (i, b) in buf.iter_mut().enumerate() {
            let i = i as u32;
            let v = if le != 0 { data >> (i * 8) } else { data >> ((7 - i) * 8) };
            *b = (v & 0xff) as PktData;
        }

        self.write_ram_byte_block(addr & !7u64, &buf, 0xf, 0xf, 8);
    }

    /// C: mem.c:ReadRamByte
    ///
    /// Read a byte from memory.
    pub fn read_ram_byte(&mut self, addr: u64) -> u32 {
        let mut buf: [PktData; 4] = [0; 4];

        // If ReadRamByteBlock fails, return 0
        if self.read_ram_byte_block(addr & !3u64, &mut buf, 4) != 0 {
            return 0;
        }

        buf[(addr & 3) as usize] as u32
    }

    /// C: mem.c:ReadRamHWord
    ///
    /// Read a half word from memory.
    pub fn read_ram_h_word(&mut self, addr: u64, le: i32) -> u32 {
        let mut buf: [PktData; 4] = [0; 4];
        let mut data: u32 = 0;
        let addr_lo = addr & 0x2;

        // If ReadRamByteBlock fails, return 0
        if self.read_ram_byte_block(addr & !3u64, &mut buf, 4) != 0 {
            return 0;
        }

        for (i, b) in buf.iter().enumerate() {
            let i = i as u32;
            data |= ((*b as u32) & 0xff) << (if le != 0 { i * 8 } else { (3 - i) * 8 });
        }

        (if addr_lo != 0 { data >> 16 } else { data }) & 0xffff
    }

    /// C: mem.c:ReadRamWord
    ///
    /// Read a word from memory.
    pub fn read_ram_word(&mut self, addr: u64, le: i32) -> u32 {
        let mut buf: [PktData; 4] = [0; 4];
        let mut data: u32 = 0;

        // If ReadRamByteBlock fails, return 0
        if self.read_ram_byte_block(addr & !3u64, &mut buf, 4) != 0 {
            return 0;
        }

        for (i, b) in buf.iter().enumerate() {
            let i = i as u32;
            data |= ((*b as u32) & 0xff) << (if le != 0 { i * 8 } else { (3 - i) * 8 });
        }

        data
    }

    /// C: mem.c:ReadRamDWord
    ///
    /// Read a double word (64 bits) from memory.
    pub fn read_ram_d_word(&mut self, addr: u64, le: i32) -> u64 {
        let mut buf: [PktData; 8] = [0; 8];
        let mut data: u64 = 0;

        // If ReadRamByteBlock fails, return 0
        if self.read_ram_byte_block(addr & !7u64, &mut buf, 8) != 0 {
            return 0;
        }

        for (i, b) in buf.iter().enumerate() {
            let i = i as u32;
            data |= ((*b as u64) & 0xff) << (if le != 0 { i * 8 } else { (7 - i) * 8 });
        }

        data
    }

    /// C: mem.c:WriteConfigSpace
    ///
    /// Write word to the 4K confg space page (separate from memory).
    pub fn write_config_space(&mut self, addr: u32, data: u32) {
        let buff = word_bytes(data);

        self.write_config_space_buf(addr, &buff, 0xf, 0xf, 4, false);
    }

    /// C: mem.c:WriteConfigSpaceBuf
    // SIG: data: pointer: slice (C length implicit); a single out-value is a one-element slice
    pub fn write_config_space_buf(&mut self, addr: u32, data: &[PktData], fbe: i32, lbe: i32, length: i32, use_mask: bool) {
        // No config space, so allocate some space for one and initialise (calloc: zeroed)
        let space = self.mem.cfg_space.get_or_insert_with(|| vec![0u8; TABLESIZE]);

        for idx in 0..length {
            let at = addr.wrapping_add(idx as u32) as usize;

            // Generate mask if any specified, else make all bits writable
            let mask: u8 = if use_mask {
                match self.mem.cfg_mask.as_ref() {
                    Some(m) => !m.get(at).copied().unwrap_or(0),
                    None => 0xff,
                }
            } else {
                0xff
            };

            if byte_enabled(idx, length, fbe, lbe) {
                // write-1-to-clear bits (a masked write only): a 1 clears the bit, a 0 leaves it
                let w1c: u8 = if use_mask { self.mem.cfg_w1c.as_ref().and_then(|m| m.get(at).copied()).unwrap_or(0) } else { 0 };
                if let Some(b) = space.get_mut(at) {
                    *b = (*b & !(mask & !w1c)) | (byte_of(data, idx) & mask & !w1c);
                    *b &= !(byte_of(data, idx) & w1c);
                }
            }
        }
    }

    /// Mark the bits of the configuration word at `addr` that are write-1-to-clear (`mask` bit set) for masked (host) writes.
    /// The bits must be writable in the read-only mask. Not in the C model.
    pub fn write_config_space_w1c(&mut self, addr: u32, mask: u32) {
        let m = self.mem.cfg_w1c.get_or_insert_with(|| vec![0u8; TABLESIZE]);
        for (i, v) in mask.to_le_bytes().into_iter().enumerate() {
            if let Some(b) = m.get_mut(addr as usize + i) {
                *b = v;
            }
        }
    }

    /// C: mem.c:ReadConfigSpace
    ///
    /// Read word from the 4K config space page (separate from memory).
    pub fn read_config_space(&mut self, addr: u32) -> u32 {
        let mut buff: [PktData; 4] = [0; 4];

        self.read_config_space_buf(addr & 0xffc, &mut buff, 4);

        bytes_word(&buff)
    }

    /// C: mem.c:ReadConfigSpaceBuf
    ///
    /// Read a number of words from the configuration space into a data buffer with checking for unconfigured configuration
    /// space.
    // SIG: data: pointer: slice (C length implicit); a single out-value is a one-element slice
    pub fn read_config_space_buf(&mut self, addr: u32, data: &mut [PktData], len: i32) {
        let _valid_config_space = self.read_config_space_buf_chk(addr, data, len, true);
    }

    /// C: mem.c:ReadConfigSpaceBufChk
    ///
    /// Read a number of words from the configuration space into a data buffer with configurable checking for unconfigured
    /// configuration space.
    // SIG: data: pointer: slice (C length implicit); a single out-value is a one-element slice
    pub fn read_config_space_buf_chk(&mut self, addr: u32, data: &mut [PktData], len: i32, check: bool) -> bool {
        let Some(space) = self.mem.cfg_space.as_ref() else {
            if check {
                crate::vprint!("ReadConfigSpaceBufChk: {}***Error --- reading from uninitialised config space{}\n", FMT_RED, FMT_NORMAL);
                self.port.stop(PVH_FATAL);
            }
            return false;
        };

        for idx in 0..len {
            if let Some(d) = data.get_mut(idx as usize) {
                *d = space.get(addr.wrapping_add(idx as u32) as usize).copied().unwrap_or(0) as PktData;
            }
        }

        true
    }

    /// C: mem.c:WriteConfigSpaceMask
    ///
    /// Write word to the 4K confg space page mask.
    pub fn write_config_space_mask(&mut self, addr: u32, data: u32) {
        let buff = word_bytes(data);

        self.write_config_space_mask_buf(addr, &buff, 4);
    }

    /// C: mem.c:WriteConfigSpaceMaskBuf
    // SIG: data: pointer: slice (C length implicit); a single out-value is a one-element slice
    pub fn write_config_space_mask_buf(&mut self, addr: u32, data: &[PktData], length: i32) {
        // No config space mask, so allocate some space for one and initialise (calloc: zeroed)
        let mask = self.mem.cfg_mask.get_or_insert_with(|| vec![0u8; TABLESIZE]);

        for idx in 0..length {
            if let Some(b) = mask.get_mut(addr.wrapping_add(idx as u32) as usize) {
                *b = byte_of(data, idx);
            }
        }
    }

    /// C: mem.c:ReadConfigSpaceMask
    ///
    /// Read word from the 4K config space mask page.
    pub fn read_config_space_mask(&mut self, addr: u32) -> u32 {
        let mut buff: [PktData; 4] = [0; 4];

        self.read_config_space_mask_buf(addr & 0xffc, &mut buff, 4);

        bytes_word(&buff)
    }

    /// C: mem.c:ReadConfigSpaceMaskBuf
    ///
    /// Read a number of words from the configuration space mask buffer into a data buffer with checking for unconfigured
    /// configuration space.
    // SIG: data: pointer: slice (C length implicit); a single out-value is a one-element slice
    pub fn read_config_space_mask_buf(&mut self, addr: u32, data: &mut [PktData], len: i32) {
        let _valid_config_space = self.read_config_space_mask_buf_chk(addr, data, len, true);
    }

    /// C: mem.c:ReadConfigSpaceMaskBufChk
    ///
    /// Read a number of words from the configuration space mask buffer into a data buffer with configurable checking for
    /// unconfigured configuration space.
    // SIG: data: pointer: slice (C length implicit); a single out-value is a one-element slice
    pub fn read_config_space_mask_buf_chk(&mut self, addr: u32, data: &mut [PktData], len: i32, check: bool) -> bool {
        let Some(mask) = self.mem.cfg_mask.as_ref() else {
            if check {
                crate::vprint!("ReadConfigSpaceMaskBufChk: {}***Error --- reading from uninitialised config space{}\n", FMT_RED, FMT_NORMAL);
                self.port.stop(PVH_FATAL);
            }
            return false;
        };

        for idx in 0..len {
            if let Some(d) = data.get_mut(idx as usize) {
                *d = mask.get(addr.wrapping_add(idx as u32) as usize).copied().unwrap_or(0) as PktData;
            }
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::{Params, PinsIn};
    use crate::exec::Runner;

    /// Run `f` on a fresh engine inside a node program (one edge; `f` must not wait).
    fn with_engine(f: impl FnOnce(&mut Engine) + 'static) {
        let mut r = Runner::new(Params::default(), move |port| async move {
            let mut e = Engine::new(port);
            f(&mut e);
        });
        r.clock(PinsIn::default());
        assert!(r.finished());
    }

    #[test]
    fn bitrev_reverses_the_low_bits() {
        assert_eq!(Engine::bitrev(1, 12), 0x800);
        assert_eq!(Engine::bitrev(0x800, 12), 1);
        assert_eq!(Engine::bitrev(0b0000_0011_0101, 12), 0b1010_1100_0000);
        assert_eq!(Engine::bitrev(0xfff, 12), 0xfff);
        assert_eq!(Engine::bitrev(0x1, 8), 0x80);
        assert_eq!(Engine::bitrev(0x1234, 16), 0x2c48);
        // bits above the width are cleared
        assert_eq!(Engine::bitrev(0xff01, 8), 0x80);
    }

    #[test]
    fn gen_hash12_folds_the_high_address_bits_then_reverses() {
        assert_eq!(Engine::gen_hash12(0), 0);
        assert_eq!(Engine::gen_hash12(0x0000_0000_0100_0000), 0x800);
        // the low 24 bits of the address do not take part
        assert_eq!(Engine::gen_hash12(0x0000_0000_0000_0fff), 0);
        // (addr>>52)&0xfff ^ (addr>>40)&0xfff ^ (addr>>32)&0xff ^ (addr>>24)&0xff
        let a: u64 = (0x123u64 << 52) | (0x456u64 << 40) | (0x78u64 << 32) | (0x9au64 << 24);
        let munge = (0x123 ^ 0x456 ^ 0x78 ^ 0x9a) as u32 & 0xfff;
        assert_eq!(Engine::gen_hash12(a), Engine::bitrev(munge, 12));
    }

    #[test]
    fn ram_words_round_trip_in_both_endiannesses() {
        with_engine(|e| {
            e.write_ram_word(0x1000, 0x1122_3344, 1);
            assert_eq!(e.read_ram_byte(0x1000), 0x44);
            assert_eq!(e.read_ram_byte(0x1003), 0x11);
            assert_eq!(e.read_ram_word(0x1000, 1), 0x1122_3344);
            assert_eq!(e.read_ram_word(0x1000, 0), 0x4433_2211);
            e.write_ram_word(0x2000, 0x1122_3344, 0);
            assert_eq!(e.read_ram_byte(0x2000), 0x11);
            assert_eq!(e.read_ram_word(0x2000, 0), 0x1122_3344);
            // little-endian half words: low and high half of a word
            assert_eq!(e.read_ram_h_word(0x1000, 1), 0x3344);
            assert_eq!(e.read_ram_h_word(0x1002, 1), 0x1122);
            e.write_ram_h_word(0x1002, 0xabcd, 1);
            assert_eq!(e.read_ram_word(0x1000, 1), 0xabcd_3344);
            // big-endian half word at addr&2 == 0 uses byte enables 0xc >> 0: the C writes bytes 2 and 3 of the word
            e.write_ram_h_word(0x1000, 0xbeef, 0);
            assert_eq!(e.read_ram_word(0x1000, 0), 0x4433_beef);
            e.write_ram_byte(0x1001, 0x5a);
            assert_eq!(e.read_ram_byte(0x1001), 0x5a);
            e.write_ram_d_word(0x3000, 0x0102_0304_0506_0708, 1);
            assert_eq!(e.read_ram_d_word(0x3000, 1), 0x0102_0304_0506_0708);
            assert_eq!(e.read_ram_byte(0x3000), 0x08);
            assert_eq!(e.read_ram_d_word(0x3000, 0), 0x0807_0605_0403_0201);
        });
    }

    #[test]
    fn ram_byte_enables_select_the_written_bytes() {
        with_engine(|e| {
            e.write_ram_word(0x4000, 0xffff_ffff, 1);
            // first-DW byte enables 0b0101 of a 4-byte block: bytes 0 and 2
            let buf: [PktData; 4] = [0x11, 0x22, 0x33, 0x44];
            e.write_ram_byte_block(0x4000, &buf, 0x5, 0, 4);
            assert_eq!(e.read_ram_word(0x4000, 1), 0xff33_ff11);
            // an 8 byte block: fbe 0x2 -> byte 1, lbe 0x8 -> byte 7; bytes 4..7 are neither first nor in the middle
            let buf8: [PktData; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
            e.write_ram_byte_block(0x4100, &buf8, 0x2, 0x8, 8);
            assert_eq!(e.read_ram_byte(0x4100), 0);
            assert_eq!(e.read_ram_byte(0x4101), 2);
            assert_eq!(e.read_ram_byte(0x4107), 8);
            assert_eq!(e.read_ram_byte(0x4104), 0);
        });
    }

    #[test]
    fn unwritten_memory_reads_with_a_bad_status() {
        with_engine(|e| {
            let mut buf: [PktData; 4] = [9; 4];
            // no primary table yet
            assert_eq!(e.read_ram_byte_block(0x1000, &mut buf, 4), MEM_BAD_STATUS);
            assert_eq!(e.read_ram_word(0x1000, 1), 0);
            e.write_ram_word(0x1000, 1, 1);
            // another page of the same 16M region: no page allocated
            assert_eq!(e.read_ram_byte_block(0x3000, &mut buf, 4), MEM_BAD_STATUS);
            // a region whose primary entry is unused: no secondary table
            assert_eq!(e.read_ram_byte_block(0x0100_0000, &mut buf, 4), MEM_BAD_STATUS);
            assert_eq!(e.read_ram_byte_block(0x1000, &mut buf, 4), MEM_GOOD_STATUS);
            assert_eq!(buf, [1, 0, 0, 0]);
            // C-BUG kept: a read ending at the page end counts as crossing it (fatal stop)
            assert!(!e.port.stopped());
            assert_eq!(e.read_ram_byte_block(0x1ffc, &mut buf, 4), MEM_BAD_STATUS);
            assert!(e.port.stopped());
        });
    }

    #[test]
    fn colliding_regions_probe_linearly_and_keep_their_data() {
        with_engine(|e| {
            // two different 16M regions whose folded address bits give the same hash
            let a: u64 = 0x0000_0000_0100_0000;
            let b: u64 = 0x0000_0001_0000_0000;
            assert_eq!(Engine::gen_hash12(a), Engine::gen_hash12(b));
            e.write_ram_word(a, 0xaaaa_aaaa, 1);
            e.write_ram_word(b, 0xbbbb_bbbb, 1);
            assert_eq!(e.read_ram_word(a, 1), 0xaaaa_aaaa);
            assert_eq!(e.read_ram_word(b, 1), 0xbbbb_bbbb);
            let h = Engine::gen_hash12(a) as usize;
            let t = e.mem.primary.as_ref().expect("table");
            assert_eq!(t[h].addr, a);
            assert_eq!(t[(h + 1) % TABLESIZE].addr, b);
        });
    }

    #[test]
    fn a_write_crossing_a_4k_page_stops_the_node() {
        with_engine(|e| {
            let buf: [PktData; 8] = [0; 8];
            e.write_ram_byte_block(0x1ffc, &buf, 0xf, 0xf, 8);
            assert!(e.port.stopped());
            assert!(e.mem.primary.is_none());
        });
    }

    #[test]
    fn initialise_mem_drops_the_table() {
        with_engine(|e| {
            e.write_ram_word(0x10, 5, 1);
            assert!(e.mem.primary.is_some());
            e.initialise_mem();
            assert!(e.mem.primary.is_none());
            assert_eq!(e.read_ram_word(0x10, 1), 0);
        });
    }

    #[test]
    fn config_space_reads_and_writes_words() {
        with_engine(|e| {
            e.write_config_space(0x10, 0xdead_beef);
            assert_eq!(e.read_config_space(0x10), 0xdead_beef);
            assert_eq!(e.read_config_space(0x12), 0xdead_beef); // address & 0xffc
            let mut b: [PktData; 4] = [0; 4];
            e.read_config_space_buf(0x10, &mut b, 4);
            assert_eq!(b, [0xef, 0xbe, 0xad, 0xde]);
            assert!(e.read_config_space_buf_chk(0x10, &mut b, 4, true));
        });
    }

    #[test]
    fn config_space_before_any_write_is_invalid() {
        with_engine(|e| {
            let mut b: [PktData; 4] = [7; 4];
            // unchecked: just false, buffer untouched, no stop
            assert!(!e.read_config_space_buf_chk(0, &mut b, 4, false));
            assert_eq!(b, [7; 4]);
            assert!(!e.port.stopped());
            assert!(!e.read_config_space_mask_buf_chk(0, &mut b, 4, false));
            // checked: fatal stop
            assert!(!e.read_config_space_buf_chk(0, &mut b, 4, true));
            assert!(e.port.stopped());
        });
    }

    #[test]
    fn config_space_byte_enables_and_write_mask() {
        with_engine(|e| {
            e.write_config_space(0x40, 0x1111_1111);
            // fbe = 0b0110: bytes 1 and 2
            let d: [PktData; 4] = [0xaa, 0xbb, 0xcc, 0xdd];
            e.write_config_space_buf(0x40, &d, 0x6, 0, 4, false);
            assert_eq!(e.read_config_space(0x40), 0x11cc_bb11);
            // no mask configured: use_mask still writes everything
            e.write_config_space_buf(0x40, &d, 0xf, 0xf, 4, true);
            assert_eq!(e.read_config_space(0x40), 0xddcc_bbaa);
            // mask bytes (least significant first) 0x0f, 0x0f, 0x00, 0xff: a 1 bit is read-only
            e.write_config_space_mask(0x40, 0xff00_0f0f);
            assert_eq!(e.read_config_space_mask(0x40), 0xff00_0f0f);
            let z: [PktData; 4] = [0; 4];
            e.write_config_space_buf(0x40, &z, 0xf, 0xf, 4, true);
            // new = (old & mask) | (written & !mask): 0xaa&0x0f, 0xbb&0x0f, written 0x00, 0xdd kept
            assert_eq!(e.read_config_space(0x40), 0xdd00_0b0a);
            let mut m: [PktData; 4] = [0; 4];
            e.read_config_space_mask_buf(0x40, &mut m, 4);
            assert_eq!(m, [0x0f, 0x0f, 0x00, 0xff]);
        });
    }

    /// Write-1-to-clear bits (`write_config_space_w1c`, the Link Status bits 14 and 15 of the shell's PCI Express capability): a
    /// masked write of 1 clears, of 0 leaves them, an internal (unmasked) write sets them, and a word without the marking is
    /// unchanged from the C behaviour.
    #[test]
    fn config_space_write_one_to_clear_bits() {
        with_engine(|e| {
            // word 0x70: upper half is a status register: bits 29:16 read-only, 31:30 write-1-to-clear, the low half plain
            e.write_config_space(0x70, 0x0000_0000);
            e.write_config_space_mask(0x70, 0x3fff_0000);
            e.write_config_space(0x74, 0x1111_1111);
            e.write_config_space_mask(0x74, 0);
            e.write_config_space_w1c(0x70, 0xc000_0000);
            // the model sets the events itself (unmasked write)
            e.write_config_space(0x70, 0xc000_1234);
            let host = |e: &mut Engine, v: u32| {
                let b: [PktData; 4] = v.to_le_bytes().map(PktData::from);
                e.write_config_space_buf(0x70, &b, 0xf, 0xf, 4, true);
            };
            // a host write of 0 to the status bits leaves them, and writes the plain bits
            host(e, 0x0000_00ab);
            assert_eq!(e.read_config_space(0x70), 0xc000_00ab);
            // a write of 1 to bit 30 clears that bit only; the read-only bits 29:16 do not change
            host(e, 0x7fff_00ab);
            assert_eq!(e.read_config_space(0x70), 0x8000_00ab);
            host(e, 0xffff_0000);
            assert_eq!(e.read_config_space(0x70), 0x0000_0000);
            // a write of 1 never sets them
            host(e, 0xc000_0000);
            assert_eq!(e.read_config_space(0x70), 0x0000_0000);
            // a word without the marking behaves as before
            let b: [PktData; 4] = 0xffff_ffffu32.to_le_bytes().map(PktData::from);
            e.write_config_space_buf(0x74, &b, 0xf, 0xf, 4, true);
            assert_eq!(e.read_config_space(0x74), 0xffff_ffff, "an unmarked word with an all-writable mask takes the write");
        });
    }
}
