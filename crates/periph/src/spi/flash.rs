// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A SPI NOR flash target following the Winbond W25Q128JV datasheet, revision F (2018-03-27), in `/mnt/ssd/carc-models-specs/periph/`.
//! Section numbers below are that datasheet's.
//!
//! Implemented: Write Enable 06h, Write Disable 04h, Volatile SR Write Enable 50h (8.2.1-8.2.3); Read Status Register 05h / 35h /
//! 15h, Write Status Register 01h / 31h / 11h (8.2.4-8.2.5, 7.1); Read Data 03h, Fast Read 0Bh, Fast Read Dual Output 3Bh, Quad
//! Output 6Bh, Dual I/O BBh, Quad I/O EBh (8.2.6-8.2.11; the continuous-read mode bits M7-M0 are accepted and ignored); Page
//! Program 02h and Quad Input Page Program 32h (8.2.13-8.2.14); Sector Erase 20h, Block Erase 52h / D8h, Chip Erase C7h / 60h
//! (8.2.15-8.2.18); Power-down B9h and Release Power-down / Device ID ABh (8.2.21-8.2.22); Manufacturer / Device ID 90h; JEDEC ID
//! 9Fh (8.1.1: EFh 40h 18h); Read Unique ID 4Bh; Read SFDP 5Ah (the content is defined here: the datasheet defers to an application
//! note); Enable Reset 66h + Reset Device 99h (8.2.37); block protection by SEC, TB, BP2..BP0 and CMP (7.1.8, 7.1.9; WPS = 0 only);
//! BUSY / WEL / QE status bits, the write-must-end-on-a-byte-boundary rule (8: "all instructions that Write, Program or Erase must
//! complete on a byte boundary otherwise the instruction will be ignored"), BUSY ignoring everything but the status reads.
//!
//! Not implemented (gaps): Erase/Program Suspend and Resume 75h / 7Ah, security registers 42h / 44h / 48h, individual block locks
//! (WPS = 1) 36h / 39h / 3Dh / 7Eh / 98h, /HOLD and /WP pins, the SRP / SRL status register protect, the `Set Burst with Wrap`
//! 77h, the non-volatile / volatile distinction of the status bits (all are volatile here; 99h keeps them), power-up timing.

use super::target::{Slave, SlavePhase};
use super::Width;
use crate::{MS, Ps, US};

/// Program and erase times (9.6: tW, tPP, tSE, tBE1, tBE2, tCE).
#[derive(Clone, Copy, Debug)]
pub struct FlashTiming {
    pub tw: Ps,
    pub tpp: Ps,
    pub tse: Ps,
    pub tbe32: Ps,
    pub tbe64: Ps,
    pub tce: Ps,
}

impl FlashTiming {
    /// The typical column of 9.6.
    pub fn typ() -> FlashTiming {
        FlashTiming { tw: 10 * MS, tpp: 400 * US, tse: 45 * MS, tbe32: 120 * MS, tbe64: 150 * MS, tce: 40_000 * MS }
    }
    /// The maximum column of 9.6.
    pub fn max() -> FlashTiming {
        FlashTiming { tw: 15 * MS, tpp: 3 * MS, tse: 400 * MS, tbe32: 1_600 * MS, tbe64: 2_000 * MS, tce: 200_000 * MS }
    }
    /// The typical column divided by `div` (defined here: shortened for simulation, the status polling logic is the same).
    pub fn scaled(div: u64) -> FlashTiming {
        let t = FlashTiming::typ();
        FlashTiming { tw: t.tw / div, tpp: t.tpp / div, tse: t.tse / div, tbe32: t.tbe32 / div, tbe64: t.tbe64 / div, tce: t.tce / div }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Out {
    None,
    Mem,
    Status(u8),
    Id,
    DevId,
    Unique,
    Sfdp,
}

#[derive(Debug)]
pub struct Flash {
    pub mem: Vec<u8>,
    pub timing: FlashTiming,
    /// Status registers 1, 2 and 3 (S7-S0, S15-S8, S23-S16).
    pub sr: [u8; 3],
    pub wel: bool,
    vol_we: bool,
    busy_until: Ps,
    power_down: bool,
    reset_enabled: bool,
    cmd: u8,
    nargs: usize,
    args: Vec<u8>,
    ignore: bool,
    got_cmd: bool,
    addr: usize,
    out: Out,
    out_idx: usize,
    page_start: usize,
    page_buf: Vec<u8>,
    now: Ps,
    pub programs: u64,
    pub erases: u64,
    /// Instructions ignored because the device was busy, protected, not write enabled, or ended off a byte boundary.
    pub ignored: u64,
}

pub const SR1_BUSY: u8 = 0x01;
pub const SR1_WEL: u8 = 0x02;
pub const SR2_QE: u8 = 0x02;

impl Flash {
    /// A W25Q128JV (16 MiB) with an erased array.
    pub fn new() -> Flash {
        Flash::with_size(16 << 20)
    }

    /// A smaller array (a power of two of at least 64 KiB) to keep simulations small; the protection table scales with it.
    pub fn with_size(size: usize) -> Flash {
        assert!(size.is_power_of_two() && size >= 64 * 1024);
        Flash {
            mem: vec![0xFF; size],
            timing: FlashTiming::typ(),
            sr: [0; 3],
            wel: false,
            vol_we: false,
            busy_until: 0,
            power_down: false,
            reset_enabled: false,
            cmd: 0,
            nargs: 0,
            args: Vec::new(),
            ignore: false,
            got_cmd: false,
            addr: 0,
            out: Out::None,
            out_idx: 0,
            page_start: 0,
            page_buf: Vec::new(),
            now: 0,
            programs: 0,
            erases: 0,
            ignored: 0,
        }
    }

    pub fn busy(&self, t: Ps) -> bool {
        t < self.busy_until
    }

    pub fn qe(&self) -> bool {
        self.sr[1] & SR2_QE != 0
    }

    /// The protected address range [lo, hi) from SEC, TB, BP2..BP0 and CMP (7.1.8, 7.1.9), empty when nothing is protected.
    pub fn protected(&self) -> (usize, usize) {
        let size = self.mem.len();
        let (sec, tb, bp) = (self.sr[0] & 0x40 != 0, self.sr[0] & 0x20 != 0, (self.sr[0] >> 2) & 7);
        let cmp = self.sr[1] & 0x40 != 0;
        let (lo, hi) = if bp == 0 {
            (0, 0)
        } else if bp == 7 {
            (0, size)
        } else {
            let len = if sec { (4096usize << (bp.min(4) - 1)).min(size) } else { size >> (7 - bp) };
            if tb { (0, len) } else { (size - len, size) }
        };
        if cmp {
            // the complement: an empty protected range becomes everything
            return match (lo, hi) {
                (0, 0) => (0, size),
                (0, h) if h == size => (0, 0),
                (0, h) => (h, size),
                (l, _) => (0, l),
            };
        }
        (lo, hi)
    }

    fn overlaps_protected(&self, a: usize, b: usize) -> bool {
        let (lo, hi) = self.protected();
        a < hi && b > lo
    }

    fn status(&self, t: Ps, n: u8) -> u8 {
        match n {
            0 => (self.sr[0] & !(SR1_BUSY | SR1_WEL)) | u8::from(self.busy(t)) | (u8::from(self.wel) << 1),
            1 => self.sr[1],
            _ => self.sr[2],
        }
    }

    fn addr_of(&self) -> usize {
        (((self.args[0] as usize) << 16) | ((self.args[1] as usize) << 8) | self.args[2] as usize) & (self.mem.len() - 1)
    }

    /// The command byte has arrived: how many argument bytes follow, and the phase for them.
    fn start_cmd(&mut self, t: Ps, b: u8) -> SlavePhase {
        self.cmd = b;
        self.nargs = 0;
        self.args.clear();
        self.out = Out::None;
        let single = SlavePhase::In(Width::Single);
        if self.power_down && b != 0xAB {
            self.ignore = true;
            return single;
        }
        let busy_ok = matches!(b, 0x05 | 0x35 | 0x15);
        if self.busy(t) && !busy_ok {
            self.ignore = true;
            self.ignored += 1;
            return single;
        }
        match b {
            0x06 | 0x04 | 0x50 | 0x66 | 0x99 | 0xB9 | 0xC7 | 0x60 => single,
            0x05 | 0x35 | 0x15 => {
                self.out = Out::Status(match b {
                    0x05 => 0,
                    0x35 => 1,
                    _ => 2,
                });
                SlavePhase::Out(Width::Single)
            }
            0x9F => {
                self.out = Out::Id;
                self.out_idx = 0;
                SlavePhase::Out(Width::Single)
            }
            0x90 => {
                self.nargs = 3;
                single
            }
            0xAB => {
                self.nargs = 3;
                single
            }
            0x4B => {
                self.nargs = 4;
                single
            }
            0x03 | 0x0B | 0x3B | 0x6B | 0x02 | 0x32 | 0x20 | 0x52 | 0xD8 => {
                self.nargs = 3;
                single
            }
            0x5A => {
                self.nargs = 3;
                single
            }
            0xBB => {
                self.nargs = 4;
                SlavePhase::In(Width::Dual)
            }
            0xEB => {
                if !self.qe() {
                    self.ignore = true;
                    return single;
                }
                self.nargs = 4;
                SlavePhase::In(Width::Quad)
            }
            0x01 | 0x31 | 0x11 => {
                self.nargs = if b == 0x01 { 2 } else { 1 };
                single
            }
            _ => {
                self.ignore = true;
                single
            }
        }
    }

    /// An argument byte arrived; the phase after it.
    fn arg(&mut self, b: u8) -> SlavePhase {
        self.args.push(b);
        let single = SlavePhase::In(Width::Single);
        if self.args.len() < self.nargs {
            return match self.cmd {
                0xBB => SlavePhase::In(Width::Dual),
                0xEB => SlavePhase::In(Width::Quad),
                _ => single,
            };
        }
        match self.cmd {
            0x03 => {
                self.addr = self.addr_of();
                self.out = Out::Mem;
                SlavePhase::Out(Width::Single)
            }
            0x0B | 0x3B | 0x6B => {
                self.addr = self.addr_of();
                self.out = Out::Mem;
                if self.cmd == 0x6B && !self.qe() {
                    self.ignore = true;
                    return single;
                }
                SlavePhase::Dummy(8)
            }
            0xBB => {
                self.addr = self.addr_of();
                self.out = Out::Mem;
                SlavePhase::Out(Width::Dual)
            }
            0xEB => {
                self.addr = self.addr_of();
                self.out = Out::Mem;
                SlavePhase::Dummy(4)
            }
            0x5A => {
                self.addr = self.args[2] as usize;
                self.out = Out::Sfdp;
                SlavePhase::Dummy(8)
            }
            0x02 => {
                self.page_start = self.addr_of();
                self.page_buf.clear();
                single
            }
            0x32 => {
                if !self.qe() {
                    self.ignore = true;
                    return single;
                }
                self.page_start = self.addr_of();
                self.page_buf.clear();
                SlavePhase::In(Width::Quad)
            }
            0x90 => {
                self.out = Out::DevId;
                self.out_idx = 0;
                SlavePhase::Out(Width::Single)
            }
            0xAB => {
                self.out = Out::DevId;
                self.out_idx = 1;
                SlavePhase::Out(Width::Single)
            }
            0x4B => {
                self.out = Out::Unique;
                self.out_idx = 0;
                SlavePhase::Out(Width::Single)
            }
            0x20 | 0x52 | 0xD8 => {
                self.addr = self.addr_of();
                single
            }
            _ => single,
        }
    }

    /// Data bytes of a program or status-register write.
    fn data(&mut self, b: u8) -> SlavePhase {
        match self.cmd {
            0x02 | 0x32 => {
                self.page_buf.push(b);
                SlavePhase::In(if self.cmd == 0x32 { Width::Quad } else { Width::Single })
            }
            _ => {
                self.args.push(b);
                SlavePhase::In(Width::Single)
            }
        }
    }

    fn begin(&mut self, t: Ps, dur: Ps) {
        self.busy_until = t + dur;
        self.wel = false;
    }

    fn reset(&mut self) {
        self.wel = false;
        self.vol_we = false;
        self.busy_until = 0;
        self.power_down = false;
        self.reset_enabled = false;
    }
}

impl Default for Flash {
    fn default() -> Flash {
        Flash::new()
    }
}

/// The JEDEC ID of the W25Q128JV-IQ/JQ (8.1.1): manufacturer EFh, memory type 40h, capacity 18h.
pub const JEDEC_ID: [u8; 3] = [0xEF, 0x40, 0x18];
pub const DEVICE_ID: u8 = 0x17;

impl Slave for Flash {
    fn select(&mut self, t: Ps) {
        self.now = t;
        self.cmd = 0;
        self.nargs = 0;
        self.args.clear();
        self.ignore = false;
        self.got_cmd = false;
        self.out = Out::None;
        self.page_buf.clear();
    }

    fn initial(&self) -> SlavePhase {
        SlavePhase::In(Width::Single)
    }

    fn byte_in(&mut self, t: Ps, b: u8) -> SlavePhase {
        self.now = t;
        if self.ignore {
            return SlavePhase::In(Width::Single);
        }
        if !self.got_cmd {
            self.got_cmd = true;
            return self.start_cmd(t, b);
        }
        if self.args.len() < self.nargs {
            return self.arg(b);
        }
        self.data(b)
    }

    fn dummy_done(&mut self, _t: Ps) -> SlavePhase {
        match self.cmd {
            0x3B => SlavePhase::Out(Width::Dual),
            0x6B | 0xEB => SlavePhase::Out(Width::Quad),
            _ => SlavePhase::Out(Width::Single),
        }
    }

    fn byte_out(&mut self, t: Ps) -> u8 {
        match self.out {
            Out::Status(n) => self.status(t, n),
            Out::Mem => {
                let v = self.mem[self.addr];
                self.addr = (self.addr + 1) & (self.mem.len() - 1);
                v
            }
            Out::Id => {
                let v = JEDEC_ID[self.out_idx % 3];
                self.out_idx += 1;
                v
            }
            Out::DevId => {
                // 90h: MF then ID, repeating; ABh: the ID repeating (out_idx starts at 1)
                let v = if self.cmd == 0x90 { [JEDEC_ID[0], DEVICE_ID][self.out_idx % 2] } else { DEVICE_ID };
                self.out_idx += 1;
                v
            }
            Out::Unique => {
                let v = (0x5EED_C0DE_0000_0001u64 >> (8 * (7 - (self.out_idx % 8)))) as u8;
                self.out_idx += 1;
                v
            }
            Out::Sfdp => {
                let v = sfdp_byte(self.addr);
                self.addr = (self.addr + 1) & 0xFF;
                v
            }
            Out::None => 0,
        }
    }

    fn deselect(&mut self, t: Ps, bits: u64) {
        self.now = t;
        let whole_bytes = bits.is_multiple_of(8) && bits > 0;
        let cmd = self.cmd;
        if self.ignore || !std::mem::replace(&mut self.got_cmd, false) {
            return;
        }
        let reject = |f: &mut Flash| f.ignored += 1;
        match cmd {
            0x06 | 0x04 | 0x50 | 0xB9 | 0xC7 | 0x60 | 0x66 | 0x99 if !whole_bytes => reject(self),
            0x06 => self.wel = true,
            0x04 => self.wel = false,
            0x50 => self.vol_we = true,
            0xB9 => self.power_down = true,
            0xAB => {
                if self.power_down {
                    self.power_down = false;
                }
            }
            0x66 => self.reset_enabled = true,
            0x99 => {
                if self.reset_enabled {
                    self.reset();
                }
            }
            0xC7 | 0x60 => {
                if self.wel && self.protected() == (0, 0) {
                    self.mem.fill(0xFF);
                    self.erases += 1;
                    let d = self.timing.tce;
                    self.begin(t, d);
                } else {
                    reject(self);
                }
            }
            0x20 | 0x52 | 0xD8 => {
                let (size, d) = match cmd {
                    0x20 => (4 * 1024, self.timing.tse),
                    0x52 => (32 * 1024, self.timing.tbe32),
                    _ => (64 * 1024, self.timing.tbe64),
                };
                let a = self.addr & !(size - 1);
                if whole_bytes && self.args.len() == 3 && self.wel && !self.overlaps_protected(a, a + size) {
                    self.mem[a..a + size].fill(0xFF);
                    self.erases += 1;
                    self.begin(t, d);
                } else {
                    reject(self);
                }
            }
            0x02 | 0x32 => {
                if whole_bytes && !self.page_buf.is_empty() && self.wel {
                    let page = self.page_start & !0xFF;
                    if self.overlaps_protected(page, page + 256) {
                        reject(self);
                    } else {
                        // a page holds 256 bytes: the address wraps inside it (8.2.13)
                        let buf = std::mem::take(&mut self.page_buf);
                        let off = self.page_start & 0xFF;
                        let skip = buf.len().saturating_sub(256);
                        for (i, v) in buf.iter().enumerate().skip(skip) {
                            let a = page + ((off + i) & 0xFF);
                            self.mem[a] &= *v;
                        }
                        self.programs += 1;
                        let d = self.timing.tpp;
                        self.begin(t, d);
                    }
                } else if !self.page_buf.is_empty() || self.args.len() == 3 {
                    reject(self);
                }
            }
            0x01 | 0x31 | 0x11 => {
                let data = std::mem::take(&mut self.args);
                // the argument list of a status write: `nargs` filled by byte_in; the first byte is always SR1 / SR2 / SR3
                if whole_bytes && (self.wel || self.vol_we) && !data.is_empty() {
                    match cmd {
                        0x01 => {
                            self.sr[0] = data[0] & 0xFC;
                            if let Some(b) = data.get(1) {
                                self.sr[1] = *b & 0x7F;
                            }
                        }
                        0x31 => self.sr[1] = data[0] & 0x7F,
                        _ => self.sr[2] = data[0],
                    }
                    self.vol_we = false;
                    let d = self.timing.tw;
                    self.begin(t, d);
                } else {
                    reject(self);
                }
            }
            _ => {}
        }
    }
}

/// SFDP register bytes (defined here: a JESD216 header and one basic parameter table, density only; the W25Q128JV datasheet
/// refers to a separate application note for the values).
pub fn sfdp_byte(a: usize) -> u8 {
    const T: &[u8] = &[
        // SFDP header: signature "SFDP", minor 6, major 1, 1 parameter header, access protocol FFh
        0x53, 0x46, 0x44, 0x50, 0x06, 0x01, 0x00, 0xFF,
        // parameter header 0: id 00h, minor 6, major 1, 16 DWORDs, pointer 000030h, id msb FFh
        0x00, 0x06, 0x01, 0x10, 0x30, 0x00, 0x00, 0xFF, //
        0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, //
        0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, //
        // basic table: DWORD1 (erase 4 KB = 20h, 3-byte addressing, fast read 1-1-2 / 1-1-4 supported), DWORD2 = density - 1 in bits
        0xE5, 0x20, 0xF9, 0xFF, 0xFF, 0xFF, 0xFF, 0x07,
    ];
    T.get(a).copied().unwrap_or(0xFF)
}
