// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The four-state NVM array and the address translation between the SPI linear byte address and the LPDDR4X (bank, row, column)
//! of the four read transactions (JESD326-4A §10.5 Tables 136-139; docs/design/lpddr4x-nvm.md LD8).

use crate::config::{Config, ReadProto, Uninit};
use std::collections::HashMap;

const PAGE: u64 = 64;

/// A four-state byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct B4 {
    pub val: u8,
    pub unk: u8,
}

/// Sparse array of bytes plus the interleaved ECC bytes (one per 8 data bytes).
#[derive(Clone, Debug)]
pub struct Array {
    uninit: Uninit,
    pages: HashMap<u64, ([u8; PAGE as usize], [u8; PAGE as usize])>,
    ecc: HashMap<u64, B4>,
    bytes: u64,
}

impl Array {
    pub fn new(cfg: &Config) -> Array {
        Array { uninit: cfg.opt.uninit, pages: HashMap::new(), ecc: HashMap::new(), bytes: cfg.bytes() }
    }

    fn default_byte(&self) -> B4 {
        match self.uninit {
            Uninit::X => B4 { val: 0, unk: 0xFF },
            Uninit::Zero => B4::default(),
            Uninit::Ones => B4 { val: 0xFF, unk: 0 },
            Uninit::Pattern(p) => B4 { val: p, unk: 0 },
        }
    }

    pub fn get(&self, addr: u64) -> B4 {
        match self.pages.get(&(addr / PAGE)) {
            Some((v, u)) => {
                let i = (addr % PAGE) as usize;
                B4 { val: v[i], unk: u[i] }
            }
            None => self.default_byte(),
        }
    }

    pub fn set(&mut self, addr: u64, b: B4) {
        if addr >= self.bytes {
            return;
        }
        let d = self.default_byte();
        let e = self.pages.entry(addr / PAGE).or_insert_with(|| ([d.val; PAGE as usize], [d.unk; PAGE as usize]));
        let i = (addr % PAGE) as usize;
        e.0[i] = b.val & !b.unk;
        e.1[i] = b.unk;
    }

    /// Erase: every byte of `[addr, addr + len)` to ones (§10.3.2.9) and its ECC bytes likewise.
    pub fn erase(&mut self, addr: u64, len: u64) {
        for a in addr..addr + len {
            self.set(a, B4 { val: 0xFF, unk: 0 });
        }
        for g in addr / 8..(addr + len).div_ceil(8) {
            self.ecc.insert(g, B4 { val: 0xFF, unk: 0 });
        }
    }

    /// Make a range unknown (an operation terminated by DEVRST_n).
    pub fn poison(&mut self, addr: u64, len: u64) {
        for a in addr..addr + len {
            self.set(a, B4 { val: 0, unk: 0xFF });
        }
        for g in addr / 8..(addr + len).div_ceil(8) {
            self.ecc.insert(g, B4 { val: 0, unk: 0xFF });
        }
    }

    /// ECC byte of the 8-byte group containing `addr` (unknown when never programmed).
    pub fn ecc(&self, addr: u64) -> B4 {
        self.ecc.get(&(addr / 8)).copied().unwrap_or(B4 { val: 0, unk: 0xFF })
    }

    pub fn set_ecc(&mut self, addr: u64, b: B4) {
        self.ecc.insert(addr / 8, B4 { val: b.val & !b.unk, unk: b.unk });
    }

    /// Backdoor load of `bytes` at `addr`.
    pub fn load(&mut self, addr: u64, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.set(addr + i as u64, B4 { val: *b, unk: 0 });
        }
    }

    pub fn dump(&self, addr: u64, len: usize) -> Vec<B4> {
        (0..len as u64).map(|i| self.get(addr + i)).collect()
    }

    /// Every (page index, bytes) that holds data, for images.
    pub fn used_pages(&self) -> Vec<u64> {
        let mut v: Vec<u64> = self.pages.keys().copied().collect();
        v.sort_unstable();
        v
    }
}

/// Address geometry of a part for a burst length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub addr_bits: u32,
    /// Bank = address bits [addr_bits-1 : addr_bits-3] (Tables 136-139 notes).
    pub bank_shift: u32,
    pub row_shift: u32,
}

impl Geometry {
    /// `bl` is the burst length in force (the row size of Legacy and NVR parts is the burst size).
    pub fn new(cfg: &Config, bl: u32) -> Geometry {
        let row_bytes = match cfg.proto {
            ReadProto::Legacy | ReadProto::Nvr => bl * 2,
            _ => cfg.row_bytes,
        };
        let addr_bits = cfg.addr_bits();
        Geometry { addr_bits, bank_shift: addr_bits - 3, row_shift: row_bytes.trailing_zeros() }
    }

    /// Row bits per bank (the NVR protocol addresses bank + row with R[n:0]).
    pub fn row_bits(&self) -> u32 {
        self.bank_shift - self.row_shift
    }

    pub fn row_bytes(&self) -> u64 {
        1 << self.row_shift
    }

    pub fn bank_of(&self, addr: u64) -> u32 {
        ((addr >> self.bank_shift) & 7) as u32
    }

    /// Linear byte address of the start of a row. `row` is the row within the bank (R bits).
    pub fn row_addr(&self, bank: u32, row: u32) -> u64 {
        ((bank as u64) << self.bank_shift) | ((row as u64) << self.row_shift)
    }

    /// NVR: bank and row come from one field of `addr_bits - row_shift` bits (the bank is its top three bits).
    pub fn nvr_row_addr(&self, rbits: u32) -> u64 {
        (rbits as u64) << self.row_shift
    }

    pub fn row_in_range(&self, row: u32) -> bool {
        (row as u64) < (1u64 << self.row_bits())
    }
}

/// Beat index (0..row beats) of the `i`-th beat of a burst of `bl` beats starting at `start` (a multiple of 4 beats, = 4 C2 + 8 C3 + 16 C4):
/// Table 16. BL16 wraps inside its 16-beat half; BL32 serves the half of C4 first, then the other, each wrapping at the same offset.
pub fn burst_beat(bl: u32, start: u32, i: u32) -> u32 {
    let off = start % 16;
    let half = (start / 16) % 2;
    if bl == 16 {
        half * 16 + (off + i) % 16
    } else if i < 16 {
        half * 16 + (off + i) % 16
    } else {
        (1 - half) * 16 + (off + i - 16) % 16
    }
}

/// One output beat of a read burst: DQ[15:0] and ECCO[1:0], four-state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Beat {
    pub dq: u16,
    pub dq_unk: u16,
    pub ecco: u8,
    pub ecco_unk: u8,
}

/// Read `bl` beats of the row at `row_addr`, starting at beat `start`, from `arr` (ECC syndrome per Tables 141 / 142).
pub fn read_burst(arr: &Array, row_addr: u64, bl: u32, start: u32) -> Vec<Beat> {
    (0..bl)
        .map(|i| {
            let k = burst_beat(bl, start, i) as u64;
            let a = row_addr + 2 * k;
            let (lo, hi) = (arr.get(a), arr.get(a + 1));
            let e = arr.ecc(a);
            let j = (k % 4) as u32;
            Beat {
                dq: lo.val as u16 | (hi.val as u16) << 8,
                dq_unk: lo.unk as u16 | (hi.unk as u16) << 8,
                ecco: (e.val >> (2 * j)) & 3,
                ecco_unk: (e.unk >> (2 * j)) & 3,
            }
        })
        .collect()
}
