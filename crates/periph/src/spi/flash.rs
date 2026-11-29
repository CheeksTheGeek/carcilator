// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A SPI NOR flash target following the Winbond W25Q128JV datasheet, revision F (2018-03-27), in `/mnt/ssd/carc-models-specs/periph/`.
//! Section numbers below are that datasheet's.
//!
//! Implemented: Write Enable 06h, Write Disable 04h, Volatile SR Write Enable 50h (8.2.1-8.2.3); Read Status Register 05h / 35h /
//! 15h, Write Status Register 01h / 31h / 11h (8.2.4-8.2.5, 7.1); Read Data 03h, Fast Read 0Bh, Fast Read Dual Output 3Bh, Quad
//! Output 6Bh, Dual I/O BBh, Quad I/O EBh (8.2.6-8.2.11; the continuous-read mode bits M7-M0 are accepted and ignored); Page
//! Program 02h and Quad Input Page Program 32h (8.2.13-8.2.14); Sector Erase 20h, Block Erase 52h / D8h, Chip Erase C7h / 60h
//! (8.2.15-8.2.18); Erase / Program Suspend 75h and Resume 7Ah (8.2.19-8.2.20, SUS, tSUS); Power-down B9h and Release Power-down /
//! Device ID ABh (8.2.21-8.2.22); Manufacturer / Device ID 90h; JEDEC ID 9Fh (8.1.1: EFh 40h 18h); Read Unique ID 4Bh; Read SFDP
//! 5Ah (the content is defined here: the datasheet defers to an application note and gives no table); Erase / Program / Read
//! Security Registers 44h / 42h / 48h (8.2.29-8.2.31, three 256-byte registers, lock bits LB1..LB3); Individual Block / Sector Lock
//! 36h, Unlock 39h, Read Lock 3Dh, Global Lock 7Eh and Unlock 98h (8.2.32-8.2.36, WPS = 1); Enable Reset 66h + Reset Device 99h
//! (8.2.37); block protection by SEC, TB, BP2..BP0 and CMP (7.1.8, 7.1.9) or by the individual locks (7.1.10); the status register
//! protection SRP / SRL with the /WP pin (7.1.1, 4.3); the non-volatile / volatile status bits (7.1, 8.2.2, 8.2.5) with a
//! persistence image ([`Flash::image`], [`Flash::from_image`], [`Flash::power_cycle`]); BUSY / WEL / QE status bits, the
//! write-must-end-on-a-byte-boundary rule (8: "all instructions that Write, Program or Erase must complete on a byte boundary
//! otherwise the instruction will be ignored"), BUSY ignoring everything but the status reads (and the suspend instruction).
//! The /HOLD pin is handled by the target engine (`target.rs`, [`Slave::hold_enabled`]).
//!
//! Array effects happen at the END of a cycle (an erase or program only changes `mem` when its time is up, which is what makes
//! suspend observable); BUSY is set when the instruction is accepted, WEL is cleared then (the datasheet clears it when the cycle
//! ends: defined here). Time moves only at the instruction boundaries the engine reports, so a cycle completes lazily at the next
//! select / byte / deselect after its end.
//!
//! Defined here (README): the SFDP content; every status bit written by an accepted instruction takes effect at the end of its cycle
//! (a volatile write at once); power loss during a cycle is not modelled (an image taken during a cycle completes it first); the
//! individual lock instructions 36h / 39h / 7Eh / 98h are ignored while WPS = 0, need WEL = 1 and leave it set; a suspended
//! erase / program region reads its old content; an erase or program that overlaps the suspended region, a Suspend within tSUS
//! after a Resume, and every instruction the datasheet forbids during a suspend are ignored; the security register address must have
//! A23..A16 = 0, A15..A12 = 1..3 and A11..A8 = 0 or the instruction is ignored; /WP LOW at any time while chip select is LOW
//! counts as LOW for the whole instruction (tWHSL / tSHWL are not checked);
//! Set Burst with Wrap 77h, the OTP variants of SRL / SRP, power-up timing and the reset timing are not implemented.

use super::target::{Slave, SlavePhase};
use super::Width;
use crate::{MS, Ps, US};

/// Program and erase times (9.6: tW, tPP, tSE, tBE1, tBE2, tCE) and the suspend time tSUS.
#[derive(Clone, Copy, Debug)]
pub struct FlashTiming {
    pub tw: Ps,
    pub tpp: Ps,
    pub tse: Ps,
    pub tbe32: Ps,
    pub tbe64: Ps,
    pub tce: Ps,
    /// tSUS (9.6: 20 us max): BUSY clears this long after a Suspend instruction.
    pub tsus: Ps,
}

impl FlashTiming {
    /// The typical column of 9.6.
    pub fn typ() -> FlashTiming {
        FlashTiming { tw: 10 * MS, tpp: 400 * US, tse: 45 * MS, tbe32: 120 * MS, tbe64: 150 * MS, tce: 40_000 * MS, tsus: 20 * US }
    }
    /// The maximum column of 9.6.
    pub fn max() -> FlashTiming {
        FlashTiming { tw: 15 * MS, tpp: 3 * MS, tse: 400 * MS, tbe32: 1_600 * MS, tbe64: 2_000 * MS, tce: 200_000 * MS, tsus: 20 * US }
    }
    /// The typical column divided by `div` (defined here: shortened for simulation, the status polling logic is the same; tSUS is
    /// a controller-visible latency and is not scaled).
    pub fn scaled(div: u64) -> FlashTiming {
        let t = FlashTiming::typ();
        FlashTiming { tw: t.tw / div, tpp: t.tpp / div, tse: t.tse / div, tbe32: t.tbe32 / div, tbe64: t.tbe64 / div, tce: t.tce / div, tsus: t.tsus }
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
    Sec,
    Lock,
}

/// What a running cycle does when it ends.
#[derive(Clone, Debug)]
enum OpKind {
    Erase { a: usize, len: usize },
    Chip,
    Program { page: usize, start: usize, data: Vec<u8> },
    /// A non-volatile status register write: the new values of the registers written (index, value).
    StatusWrite(Vec<(usize, u8)>),
    SecErase(usize),
    SecProgram { reg: usize, start: usize, data: Vec<u8> },
}

#[derive(Clone, Debug)]
struct Op {
    kind: OpKind,
    /// End of the cycle (while suspended: unused, see `remaining`).
    end: Ps,
    remaining: Ps,
}

impl Op {
    /// Erase / program of the array, the cycles Suspend applies to (8.2.19).
    fn suspendable(&self) -> bool {
        matches!(self.kind, OpKind::Erase { .. } | OpKind::Program { .. })
    }
    fn is_erase(&self) -> bool {
        matches!(self.kind, OpKind::Erase { .. })
    }
    /// The array region the cycle changes.
    fn region(&self) -> (usize, usize) {
        match &self.kind {
            OpKind::Erase { a, len } => (*a, a + len),
            OpKind::Program { page, .. } => (*page, page + 256),
            _ => (0, 0),
        }
    }
}

#[derive(Debug)]
pub struct Flash {
    pub mem: Vec<u8>,
    pub timing: FlashTiming,
    /// Status registers 1, 2 and 3 (S7-S0, S15-S8, S23-S16): the working (volatile) values.
    pub sr: [u8; 3],
    /// The non-volatile copy of the status registers, restored by a reset and a power cycle.
    pub sr_nv: [u8; 3],
    /// The three 256-byte security registers (erased state FFh).
    pub sec: [[u8; 256]; 3],
    pub wel: bool,
    vol_we: bool,
    op: Option<Op>,
    susp: Option<Op>,
    /// BUSY stays set until here after a Suspend (tSUS).
    sus_until: Ps,
    resumed_at: Option<Ps>,
    /// Individual block / sector lock bits (7.1.10): 32 sectors of the first and last 64 KB block, then the other 64 KB blocks.
    locks: Vec<bool>,
    power_down: bool,
    reset_enabled: bool,
    /// /WP was LOW at some point while chip select was LOW (the engine reports the pins only during a transfer).
    wp_low: bool,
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
    /// Suspend / resume instructions accepted.
    pub suspends: u64,
    pub resumes: u64,
    /// Instructions ignored because the device was busy, protected, not write enabled, or ended off a byte boundary.
    pub ignored: u64,
}

pub const SR1_BUSY: u8 = 0x01;
pub const SR1_WEL: u8 = 0x02;
pub const SR1_SRP: u8 = 0x80;
pub const SR2_SRL: u8 = 0x01;
pub const SR2_QE: u8 = 0x02;
pub const SR2_CMP: u8 = 0x40;
pub const SR2_SUS: u8 = 0x80;
pub const SR3_WPS: u8 = 0x04;
/// Security register lock bit LB`n` (n = 1..3) in status register 2.
pub fn sr2_lb(n: usize) -> u8 {
    0x04 << n
}
/// The writable bits of the three status registers (8.2.5) and, among them, the ones that can only be set (SRL, LB3..LB1).
const SR_WRITABLE: [u8; 3] = [0xFC, 0x7B, 0x64];
const SR_OTP: [u8; 3] = [0, 0x39, 0];

fn merge_sr(old: u8, new: u8, i: usize) -> u8 {
    let w = SR_WRITABLE[i];
    (old & !w) | (new & w & !SR_OTP[i]) | ((old | new) & SR_OTP[i] & w) | (old & SR_OTP[i] & !w)
}

impl Flash {
    /// A W25Q128JV (16 MiB) with an erased array.
    pub fn new() -> Flash {
        Flash::with_size(16 << 20)
    }

    /// A smaller array (a power of two of at least 64 KiB) to keep simulations small; the protection table scales with it.
    pub fn with_size(size: usize) -> Flash {
        assert!(size.is_power_of_two() && size >= 64 * 1024);
        let nb = (size >> 16).max(2);
        Flash {
            mem: vec![0xFF; size],
            timing: FlashTiming::typ(),
            sr: [0; 3],
            sr_nv: [0; 3],
            sec: [[0xFF; 256]; 3],
            wel: false,
            vol_we: false,
            op: None,
            susp: None,
            sus_until: 0,
            resumed_at: None,
            locks: vec![true; 32 + nb - 2],
            power_down: false,
            reset_enabled: false,
            wp_low: false,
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
            suspends: 0,
            resumes: 0,
            ignored: 0,
        }
    }

    pub fn busy(&self, t: Ps) -> bool {
        self.op.as_ref().is_some_and(|o| t < o.end) || t < self.sus_until
    }

    /// SUS (status register 2, S15): an erase or program cycle is suspended.
    pub fn suspended(&self) -> bool {
        self.susp.is_some()
    }

    pub fn qe(&self) -> bool {
        self.sr[1] & SR2_QE != 0
    }

    pub fn wps(&self) -> bool {
        self.sr[2] & SR3_WPS != 0
    }

    /// The protected address range [lo, hi) from SEC, TB, BP2..BP0 and CMP (7.1.8, 7.1.9), empty when nothing is protected.
    pub fn protected(&self) -> (usize, usize) {
        let size = self.mem.len();
        let (sec, tb, bp) = (self.sr[0] & 0x40 != 0, self.sr[0] & 0x20 != 0, (self.sr[0] >> 2) & 7);
        let cmp = self.sr[1] & SR2_CMP != 0;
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

    /// The individual lock bit index of the 4 KB sector / 64 KB block holding address `a` (7.1.10).
    fn lock_index(&self, a: usize) -> usize {
        let nb = (self.mem.len() >> 16).max(2);
        let blk = a >> 16;
        let sect = (a >> 12) & 0xF;
        if blk == 0 {
            sect
        } else if blk == nb - 1 {
            16 + sect
        } else {
            32 + blk - 1
        }
    }

    /// Is the individual lock bit of the unit holding `a` set?
    pub fn block_locked(&self, a: usize) -> bool {
        self.locks[self.lock_index(a % self.mem.len())]
    }

    /// Is any byte of [a, b) protected, by SEC / TB / BP / CMP (WPS = 0) or by an individual lock (WPS = 1)?
    pub fn protected_range(&self, a: usize, b: usize) -> bool {
        if self.wps() {
            (a..b).step_by(4096).any(|x| self.block_locked(x)) || self.block_locked(b - 1)
        } else {
            let (lo, hi) = self.protected();
            a < hi && b > lo
        }
    }

    fn status(&self, t: Ps, n: u8) -> u8 {
        match n {
            0 => (self.sr[0] & !(SR1_BUSY | SR1_WEL)) | u8::from(self.busy(t)) | (u8::from(self.wel) << 1),
            1 => (self.sr[1] & !SR2_SUS) | if self.susp.is_some() { SR2_SUS } else { 0 },
            _ => self.sr[2],
        }
    }

    fn addr_of(&self) -> usize {
        (((self.args[0] as usize) << 16) | ((self.args[1] as usize) << 8) | self.args[2] as usize) & (self.mem.len() - 1)
    }

    /// The security register addressed by the 24-bit address in `args` (A23..A16 = 0, A15..A12 = 1..3, A11..A8 = 0), 0-based.
    fn sec_reg(&self) -> Option<usize> {
        let a = (((self.args[0] as usize) << 16) | ((self.args[1] as usize) << 8) | self.args[2] as usize) & 0xFF_FFFF;
        let r = (a >> 12) & 0xF;
        ((a >> 16) == 0 && (a >> 8) & 0xF == 0 && (1..=3).contains(&r)).then(|| r - 1)
    }

    fn sec_locked(&self, reg: usize) -> bool {
        self.sr[1] & sr2_lb(reg + 1) != 0
    }

    /// A cycle that ended at or before `t` takes effect now.
    fn settle(&mut self, t: Ps) {
        self.now = t;
        if self.op.as_ref().is_some_and(|o| t >= o.end) {
            let o = self.op.take().expect("op");
            self.apply(o.kind);
        }
    }

    fn apply(&mut self, k: OpKind) {
        match k {
            OpKind::Erase { a, len } => self.mem[a..a + len].fill(0xFF),
            OpKind::Chip => self.mem.fill(0xFF),
            OpKind::Program { page, start, data } => {
                for (i, v) in data.iter().enumerate() {
                    self.mem[page + ((start + i) & 0xFF)] &= *v;
                }
            }
            OpKind::StatusWrite(w) => {
                for (i, v) in w {
                    self.sr[i] = merge_sr(self.sr[i], v, i);
                    self.sr_nv[i] = merge_sr(self.sr_nv[i], v, i);
                }
            }
            OpKind::SecErase(r) => self.sec[r] = [0xFF; 256],
            OpKind::SecProgram { reg, start, data } => {
                for (i, v) in data.iter().enumerate() {
                    self.sec[reg][(start + i) & 0xFF] &= *v;
                }
            }
        }
    }

    /// Complete the cycle in progress now (a power cycle or an image does not model power loss in the middle of a cycle).
    fn finish_all(&mut self) {
        if let Some(o) = self.op.take() {
            self.apply(o.kind);
        }
        if let Some(o) = self.susp.take() {
            self.apply(o.kind);
        }
        self.sus_until = 0;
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
        if self.busy(t) && !busy_ok && !(b == 0x75 && self.op.is_some() && t >= self.sus_until) {
            self.ignore = true;
            self.ignored += 1;
            return single;
        }
        if let Some(s) = &self.susp
            && !self.suspend_allows(b, s.is_erase())
        {
            self.ignore = true;
            self.ignored += 1;
            return single;
        }
        match b {
            0x06 | 0x04 | 0x50 | 0x66 | 0x99 | 0xB9 | 0xC7 | 0x60 | 0x75 | 0x7A | 0x7E | 0x98 => single,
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
            0x03 | 0x0B | 0x3B | 0x6B | 0x02 | 0x32 | 0x20 | 0x52 | 0xD8 | 0x42 | 0x44 | 0x48 | 0x36 | 0x39 | 0x3D => {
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

    /// What 8.2.19 allows while a cycle is suspended: reads, the status registers, IDs, Write Enable / Disable, Resume, and the
    /// program (during an erase suspend) or erase (during a program suspend) of other regions; not Write Status Register, Chip Erase,
    /// a second Suspend, nor the erase / program kind that was suspended.
    fn suspend_allows(&self, b: u8, erase_suspended: bool) -> bool {
        match b {
            0x02 | 0x32 | 0x42 => erase_suspended,
            0x20 | 0x52 | 0xD8 | 0x44 => !erase_suspended,
            0xC7 | 0x60 | 0x01 | 0x31 | 0x11 | 0x75 => false,
            _ => true,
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
            0x48 => match self.sec_reg() {
                Some(r) => {
                    self.out = Out::Sec;
                    self.out_idx = r;
                    self.addr = self.args[2] as usize;
                    SlavePhase::Dummy(8)
                }
                None => {
                    self.ignore = true;
                    single
                }
            },
            0x3D => {
                if self.wps() {
                    self.addr = self.addr_of();
                    self.out = Out::Lock;
                    SlavePhase::Out(Width::Single)
                } else {
                    self.ignore = true;
                    single
                }
            }
            0x02 => {
                self.page_start = self.addr_of();
                self.page_buf.clear();
                single
            }
            0x42 => {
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
            0x20 | 0x52 | 0xD8 | 0x36 | 0x39 => {
                self.addr = self.addr_of();
                single
            }
            _ => single,
        }
    }

    /// Data bytes of a program or status-register write.
    fn data(&mut self, b: u8) -> SlavePhase {
        match self.cmd {
            0x02 | 0x32 | 0x42 => {
                self.page_buf.push(b);
                SlavePhase::In(if self.cmd == 0x32 { Width::Quad } else { Width::Single })
            }
            _ => {
                self.args.push(b);
                SlavePhase::In(Width::Single)
            }
        }
    }

    /// Start a cycle of `dur` for `kind` (BUSY set, WEL cleared).
    fn begin(&mut self, t: Ps, kind: OpKind, dur: Ps) {
        self.op = Some(Op { kind, end: t + dur, remaining: dur });
        self.wel = false;
    }

    /// The array region of a new erase / program overlaps the suspended cycle (ignored, defined here).
    fn hits_suspended(&self, a: usize, b: usize) -> bool {
        self.susp.as_ref().is_some_and(|s| {
            let (lo, hi) = s.region();
            a < hi && b > lo
        })
    }

    /// Reset to the power-on state of the volatile part: the status registers return to their non-volatile values, the individual
    /// locks are all set, WEL, the write-enable-for-volatile latch, power-down and a suspended cycle (abandoned: its region keeps
    /// its old content) are cleared.
    fn reset(&mut self) {
        self.sr = self.sr_nv;
        self.wel = false;
        self.vol_we = false;
        self.op = None;
        self.susp = None;
        self.sus_until = 0;
        self.resumed_at = None;
        self.locks.fill(true);
        self.power_down = false;
        self.reset_enabled = false;
    }

    /// A power cycle: the cycle in progress completes (power loss is not modelled), then everything volatile is lost and the
    /// non-volatile content stays; SRL (power supply lock-down, 7.1.1) is cleared.
    pub fn power_cycle(&mut self) {
        self.finish_all();
        self.sr_nv[1] &= !SR2_SRL;
        self.reset();
        self.sr[1] &= !SR2_SRL;
    }

    /// The persistence image: the array, the non-volatile status bits and the three security registers, as a power-off would
    /// leave them (the cycle in progress completes first).
    pub fn image(&mut self) -> Vec<u8> {
        self.finish_all();
        let mut v = b"W25QIMG1".to_vec();
        v.extend((self.mem.len() as u64).to_le_bytes());
        v.extend(self.sr_nv);
        for s in &self.sec {
            v.extend(s);
        }
        v.extend(&self.mem);
        v
    }

    /// A device powered up from an image made by [`Flash::image`].
    pub fn from_image(img: &[u8]) -> Result<Flash, String> {
        if img.len() < 8 + 8 + 3 + 768 || &img[..8] != b"W25QIMG1" {
            return Err("not a W25Q image".to_string());
        }
        let size = u64::from_le_bytes(img[8..16].try_into().expect("8 bytes")) as usize;
        if !size.is_power_of_two() || size < 64 * 1024 || img.len() != 16 + 3 + 768 + size {
            return Err(format!("bad image size {size} / length {}", img.len()));
        }
        let mut f = Flash::with_size(size);
        f.sr_nv.copy_from_slice(&img[16..19]);
        for (i, s) in f.sec.iter_mut().enumerate() {
            s.copy_from_slice(&img[19 + 256 * i..19 + 256 * (i + 1)]);
        }
        f.mem.copy_from_slice(&img[19 + 768..]);
        f.sr_nv[1] &= !SR2_SRL;
        f.sr = f.sr_nv;
        Ok(f)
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
    fn pins(&mut self, _t: Ps, io: u8) {
        if io & 4 == 0 {
            self.wp_low = true;
        }
    }

    fn hold_enabled(&self) -> bool {
        // 4.4: with QE = 1 the /HOLD pin is IO3
        !self.qe()
    }

    fn select(&mut self, t: Ps) {
        self.settle(t);
        self.wp_low = false;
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
        self.settle(t);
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
        self.settle(t);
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
            Out::Sec => {
                // 8.2.31: the byte address wraps at the end of the 256-byte register
                let v = self.sec[self.out_idx][self.addr];
                self.addr = (self.addr + 1) & 0xFF;
                v
            }
            Out::Lock => u8::from(self.block_locked(self.addr)),
            Out::None => 0,
        }
    }

    fn deselect(&mut self, t: Ps, bits: u64) {
        self.settle(t);
        let whole_bytes = bits.is_multiple_of(8) && bits > 0;
        let cmd = self.cmd;
        if self.ignore || !std::mem::replace(&mut self.got_cmd, false) {
            return;
        }
        let reject = |f: &mut Flash| f.ignored += 1;
        let size = self.mem.len();
        match cmd {
            0x06 | 0x04 | 0x50 | 0xB9 | 0xC7 | 0x60 | 0x66 | 0x99 | 0x75 | 0x7A | 0x7E | 0x98 if !whole_bytes => reject(self),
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
            0x75 => {
                // 8.2.19: accepted only while SUS = 0 and an erase or page program is running; not within tSUS after a Resume
                let again = self.resumed_at.is_some_and(|r| t < r + self.timing.tsus);
                match self.op.take() {
                    Some(mut o) if o.suspendable() && self.susp.is_none() && !again && t < o.end => {
                        o.remaining = o.end - t;
                        self.susp = Some(o);
                        self.sus_until = t + self.timing.tsus;
                        self.suspends += 1;
                    }
                    other => {
                        self.op = other;
                        reject(self);
                    }
                }
            }
            0x7A => {
                // 8.2.20: accepted only while SUS = 1 and BUSY = 0
                match self.susp.take() {
                    Some(mut o) if !self.busy(t) => {
                        o.end = t + o.remaining;
                        self.op = Some(o);
                        self.resumed_at = Some(t);
                        self.resumes += 1;
                    }
                    other => {
                        self.susp = other;
                        reject(self);
                    }
                }
            }
            0x7E | 0x98 => {
                if self.wel && self.wps() {
                    self.locks.fill(cmd == 0x7E);
                } else {
                    reject(self);
                }
            }
            0x36 | 0x39 => {
                if whole_bytes && self.args.len() == 3 && self.wel && self.wps() {
                    let i = self.lock_index(self.addr);
                    self.locks[i] = cmd == 0x36;
                } else {
                    reject(self);
                }
            }
            0xC7 | 0x60 => {
                if self.wel && !self.protected_range(0, size) {
                    let d = self.timing.tce;
                    self.begin(t, OpKind::Chip, d);
                    self.erases += 1;
                } else {
                    reject(self);
                }
            }
            0x20 | 0x52 | 0xD8 => {
                let (len, d) = match cmd {
                    0x20 => (4 * 1024, self.timing.tse),
                    0x52 => (32 * 1024, self.timing.tbe32),
                    _ => (64 * 1024, self.timing.tbe64),
                };
                let a = self.addr & !(len - 1);
                if whole_bytes && self.args.len() == 3 && self.wel && !self.protected_range(a, a + len) && !self.hits_suspended(a, a + len) {
                    self.begin(t, OpKind::Erase { a, len }, d);
                    self.erases += 1;
                } else {
                    reject(self);
                }
            }
            0x02 | 0x32 => {
                if whole_bytes && !self.page_buf.is_empty() && self.wel {
                    let page = self.page_start & !0xFF;
                    if self.protected_range(page, page + 256) || self.hits_suspended(page, page + 256) {
                        reject(self);
                    } else {
                        // a page holds 256 bytes: the address wraps inside it (8.2.13); more than 256 bytes overwrite the first
                        let buf = std::mem::take(&mut self.page_buf);
                        let skip = buf.len().saturating_sub(256);
                        let start = (self.page_start & 0xFF) + skip;
                        let data = buf[skip..].to_vec();
                        let d = self.timing.tpp;
                        self.begin(t, OpKind::Program { page, start, data }, d);
                        self.programs += 1;
                    }
                } else if !self.page_buf.is_empty() || self.args.len() == 3 {
                    reject(self);
                }
            }
            0x44 => match self.sec_reg() {
                Some(r) if whole_bytes && self.args.len() == 3 && self.wel && !self.sec_locked(r) => {
                    let d = self.timing.tse;
                    self.begin(t, OpKind::SecErase(r), d);
                }
                _ => reject(self),
            },
            0x42 => match self.sec_reg() {
                Some(r) if whole_bytes && !self.page_buf.is_empty() && self.wel && !self.sec_locked(r) => {
                    let buf = std::mem::take(&mut self.page_buf);
                    let skip = buf.len().saturating_sub(256);
                    let start = self.args[2] as usize + skip;
                    let data = buf[skip..].to_vec();
                    let d = self.timing.tpp;
                    self.begin(t, OpKind::SecProgram { reg: r, start, data }, d);
                }
                _ => reject(self),
            },
            0x01 | 0x31 | 0x11 => {
                let data = std::mem::take(&mut self.args);
                // the argument list of a status write: the first byte is always SR1 / SR2 / SR3, 01h may carry SR2 as a second one
                let vol = self.vol_we && !self.wel;
                let locked = self.sr[1] & SR2_SRL != 0 || (self.sr[0] & SR1_SRP != 0 && !self.qe() && self.wp_low);
                if whole_bytes && (self.wel || vol) && !data.is_empty() && !locked && self.susp.is_none() {
                    let first = match cmd {
                        0x01 => 0,
                        0x31 => 1,
                        _ => 2,
                    };
                    let mut w = vec![(first, data[0])];
                    if cmd == 0x01
                        && let Some(b) = data.get(1)
                    {
                        w.push((1, *b));
                    }
                    self.vol_we = false;
                    if vol {
                        // the volatile bits are refreshed within tSHSL2: no BUSY, WEL stays 0 (8.2.5)
                        for (i, v) in w {
                            self.sr[i] = merge_sr(self.sr[i], v, i);
                        }
                    } else {
                        let d = self.timing.tw;
                        self.begin(t, OpKind::StatusWrite(w), d);
                    }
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
