// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The logical SD card: state machine (SD-PM 4.9, Table 4-11), registers, storage, erase, write protect, and the data
//! transactions. It knows nothing about pins and clocks: [`Core::command`] takes one decoded command and returns the response and
//! the kind of data phase that follows; the pin engine (`card.rs`) moves the bits. Busy periods are counted in clock edges by the
//! engine, which calls [`Core::prog_done`] when one is over.

use super::cmds::{CmdDef, State, lookup, next_state, status};
use super::regs::{ACMD41_HCS, Cid, Csd, OCR_CCS, OCR_READY, OCR_WINDOW, Scr, SdStatus, crc_ok, seal};
use std::collections::{BTreeSet, HashMap};

/// Bus mode of the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Sd,
    Spi,
}

/// Card configuration.
#[derive(Clone, Debug)]
pub struct CardCfg {
    /// A layer 2.00 card (CMD8, HCS, CMD6, CMD23): defined here, see `docs/ref/sd/README.md`.
    pub v2: bool,
    /// High-capacity addressing (block addresses, CCS); needs `v2`.
    pub high_capacity: bool,
    /// Capacity in 512-byte blocks.
    pub blocks: u32,
    /// Erase sector size and write-protect group size (in sectors) coded in the CSD; `wp_sectors = 0` and `wp_groups = false`: no group protection.
    pub sector_blocks: u32,
    pub wp_sectors: u32,
    pub wp_groups: bool,
    pub cid: Cid,
    /// ACMD41 / CMD1 polls answered busy before the card is ready.
    pub init_polls: u32,
    /// Clock edges of busy: one block program, one erased block, a write-protect command.
    pub prog_clks: u32,
    pub erase_clks_per_block: u32,
    pub wp_clks: u32,
    /// First RCA published by CMD3 (each CMD3 publishes the next one).
    pub rca_first: u16,
}

impl CardCfg {
    /// A layer 1.01 card of 4 MiB (8192 blocks) as described by the manual.
    pub fn sdsc() -> CardCfg {
        CardCfg {
            v2: false,
            high_capacity: false,
            blocks: 8192,
            sector_blocks: 32,
            wp_sectors: 16,
            wp_groups: true,
            cid: Cid::default(),
            init_polls: 2,
            prog_clks: 64,
            erase_clks_per_block: 2,
            wp_clks: 16,
            rca_first: 0x4567,
        }
    }
    /// A layer 2.00 high-capacity card of `blocks` blocks.
    pub fn sdhc(blocks: u32) -> CardCfg {
        CardCfg { v2: true, high_capacity: true, blocks, sector_blocks: 128, wp_sectors: 0, wp_groups: false, ..CardCfg::sdsc() }
    }
}

/// A response as the pin engine must send it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rsp {
    None,
    /// SD bus: R1 with the command index and the card status.
    R1 { idx: u8, status: u32 },
    /// R1b: R1, then the busy signal on DAT0 for `busy` clock edges.
    R1b { idx: u8, status: u32, busy: u32 },
    R2(u128),
    R3(u32),
    R6 { rca: u16, bits: u16 },
    R7(u32),
    /// SPI mode: R1 byte; R1b (busy edges); R2 (two bytes); R3 / R7 (R1 and 32 bits).
    S1(u8),
    S1b(u8, u32),
    S2(u8, u8),
    S3(u8, u32),
    S7(u8, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Data {
    None,
    /// The card sends data blocks (`Core::read_next`).
    Read,
    /// The host sends data blocks (`Core::write_block`, of `Core::write_len` bytes).
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
    pub rsp: Rsp,
    pub data: Data,
    /// CMD2 and ACMD41: the response comes NID clocks after the command.
    pub ident: bool,
}

impl Reply {
    fn new(rsp: Rsp) -> Reply {
        Reply { rsp, data: Data::None, ident: false }
    }
    fn with(rsp: Rsp, data: Data) -> Reply {
        Reply { rsp, data, ident: false }
    }
}

/// What the next read block is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RdBlk {
    /// Block payload; `last`: no further block follows (single block read, a fixed register block, or the CMD23 count reached).
    Block { data: Vec<u8>, last: bool },
    /// The read failed: the status bits that explain it (an SPI card sends a data error token, an SD bus card stops sending).
    Err(u32),
}

/// What happened to a written block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrAck {
    /// Accepted; the card is busy for `busy` clock edges (0: not busy).
    Accepted { busy: u32 },
    /// Rejected because of a CRC error (status token 101).
    CrcError,
    /// Not programmed (write error, status token 110 in SPI mode).
    WriteError,
    /// Ignored (a failed or aborted transfer: no CRC status is sent).
    Ignored,
}

enum Rd {
    Fixed(Vec<u8>),
    Blocks { addr: u64, len: u32, multi: bool, left: Option<u32> },
}

struct Wr {
    /// Byte address (SDSC) or 512-byte block number << 9 (high capacity), always a byte address of the block.
    addr: u64,
    multi: bool,
    csd: bool,
    abort: bool,
    left: Option<u32>,
}

pub struct Core {
    pub cfg: CardCfg,
    pub mode: Mode,
    pub st: State,
    store: HashMap<u32, Box<[u8; 512]>>,
    pub rca: u16,
    rca_next: u16,
    pub status: u32,
    app: bool,
    pub blocklen: u32,
    pub csd: Csd,
    wp: BTreeSet<u32>,
    polls: u32,
    erase_start: Option<u32>,
    erase_end: Option<u32>,
    pre_erase: u32,
    rd: Option<Rd>,
    wr: Option<Wr>,
    pub bus4: bool,
    pub high_speed: bool,
    pub crc_on: bool,
    pub busy: bool,
    blocks_ok: u32,
    block_count: Option<u32>,
    pub card_detect: bool,
    ready: bool,
    /// CMD8 was accepted since the last reset (the ACMD41 HCS bit is honoured only after it, defined here).
    if_cond: bool,
    pub ccs: bool,
    /// Count of commands executed, for tests.
    pub commands: u64,
}

fn block_of(blocks: u32) -> u32 {
    blocks
}

impl Core {
    pub fn new(cfg: CardCfg) -> Core {
        assert!(!cfg.high_capacity || cfg.v2, "high-capacity addressing needs a layer 2.00 card");
        let csd = if cfg.high_capacity { Csd::high_capacity(cfg.blocks) } else { Csd::sandisk(block_of(cfg.blocks), cfg.sector_blocks, if cfg.wp_groups { cfg.wp_sectors } else { 0 }) };
        let rca_next = cfg.rca_first;
        Core {
            cfg,
            mode: Mode::Sd,
            st: State::Idle,
            store: HashMap::new(),
            rca: 0,
            rca_next,
            status: 0,
            app: false,
            blocklen: 512,
            csd,
            wp: BTreeSet::new(),
            polls: 0,
            erase_start: None,
            erase_end: None,
            pre_erase: 1,
            rd: None,
            wr: None,
            bus4: false,
            high_speed: false,
            crc_on: false,
            busy: false,
            blocks_ok: 0,
            block_count: None,
            card_detect: true,
            ready: false,
            if_cond: false,
            ccs: false,
            commands: 0,
        }
    }

    /// Power cycle: everything returns to its power-up value, the stored data stays (flash).
    pub fn power_cycle(&mut self) {
        let store = std::mem::take(&mut self.store);
        let wp = std::mem::take(&mut self.wp);
        let csd = self.csd;
        let cfg = self.cfg.clone();
        *self = Core::new(cfg);
        self.store = store;
        self.wp = wp;
        self.csd = csd;
    }

    // ------------------------------------------------------------------------------------------------------------- storage

    pub fn block(&self, b: u32) -> [u8; 512] {
        self.store.get(&b).map_or([0u8; 512], |x| **x)
    }

    pub fn set_block(&mut self, b: u32, data: &[u8; 512]) {
        self.store.insert(b, Box::new(*data));
    }

    /// Load an image at block 0.
    pub fn load_image(&mut self, img: &[u8]) {
        for (i, ch) in img.chunks(512).enumerate() {
            let mut b = [0u8; 512];
            b[..ch.len()].copy_from_slice(ch);
            self.set_block(i as u32, &b);
        }
    }

    fn capacity_bytes(&self) -> u64 {
        u64::from(self.cfg.blocks) * 512
    }

    /// Byte address of a command argument: byte units (SDSC) or block units (high capacity).
    fn byte_addr(&self, arg: u32) -> u64 {
        if self.cfg.high_capacity { u64::from(arg) * 512 } else { u64::from(arg) }
    }

    fn group_of(&self, block: u32) -> u32 {
        block / self.csd.wp_group_blocks()
    }

    fn is_protected(&self, block: u32) -> bool {
        self.csd.perm_write_protect || self.csd.tmp_write_protect || (self.cfg.wp_groups && self.wp.contains(&self.group_of(block)))
    }

    /// The OCR register as ACMD41 / CMD58 return it.
    pub fn ocr(&self) -> u32 {
        let mut o = OCR_WINDOW;
        if self.ready {
            o |= OCR_READY;
            if self.ccs {
                o |= OCR_CCS;
            }
        }
        o
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn wp_groups_set(&self) -> Vec<u32> {
        self.wp.iter().copied().collect()
    }

    // ------------------------------------------------------------------------------------------------------------- status

    /// The R1 status word for a response (the state the card was in when the command arrived), then the error bits are cleared.
    fn take_status(&mut self, state_before: State, app_bit: bool) -> u32 {
        let mut s = self.status & !(status::APP_CMD | status::READY_FOR_DATA | (15 << 9));
        s |= u32::from(state_before.code()) << 9;
        if !self.busy {
            s |= status::READY_FOR_DATA;
        }
        if app_bit {
            s |= status::APP_CMD;
        }
        self.status &= !status::CLEARED_ON_READ;
        s
    }

    fn r1(&mut self, idx: u8, before: State, app_bit: bool) -> Rsp {
        Rsp::R1 { idx, status: self.take_status(before, app_bit) }
    }

    fn spi_r1(&mut self) -> u8 {
        let b = status::spi_r1(self.status, self.st == State::Idle);
        self.status &= !(status::OUT_OF_RANGE | status::ADDRESS_ERROR | status::ERASE_SEQ_ERROR | status::ERASE_RESET | status::ILLEGAL_COMMAND | status::COM_CRC_ERROR);
        b
    }

    fn spi_r2b(&mut self) -> u8 {
        let b = status::spi_r2_byte2(self.status);
        self.status &= !(status::CARD_IS_LOCKED
            | status::WP_ERASE_SKIP
            | status::LOCK_UNLOCK_FAIL
            | status::ERROR
            | status::CC_ERROR
            | status::CARD_ECC_FAILED
            | status::WP_VIOLATION
            | status::ERASE_PARAM
            | status::CSD_OVERWRITE);
        b
    }

    // ------------------------------------------------------------------------------------------------------------- commands

    /// Execute one command. `crc_ok`: the CRC7 of the frame was right. `cs_low`: DAT3 / CS was LOW at the end bit (selects SPI mode on CMD0).
    pub fn command(&mut self, idx: u8, arg: u32, crc_ok: bool, cs_low: bool) -> Reply {
        self.commands += 1;
        match self.mode {
            Mode::Sd => self.command_sd(idx, arg, crc_ok, cs_low),
            Mode::Spi => self.command_spi(idx, arg, crc_ok),
        }
    }

    fn def_for(&mut self, idx: u8) -> (Option<&'static CmdDef>, bool) {
        let app = std::mem::take(&mut self.app);
        if app && let Some(d) = lookup(idx, true, self.cfg.v2) {
            return (Some(d), true);
        }
        (lookup(idx, false, self.cfg.v2), false)
    }

    fn illegal(&mut self) -> Reply {
        self.status |= status::ILLEGAL_COMMAND;
        Reply::new(Rsp::None)
    }

    fn command_sd(&mut self, idx: u8, arg: u32, crc_ok: bool, cs_low: bool) -> Reply {
        if self.st == State::Ina {
            return Reply::new(Rsp::None);
        }
        if !crc_ok {
            self.status |= status::COM_CRC_ERROR;
            return Reply::new(Rsp::None);
        }
        let before = self.st;
        let (def, app) = self.def_for(idx);
        let Some(def) = def.filter(|d| d.supported) else {
            return self.illegal();
        };
        // an erase sequence is cancelled by any command that is not part of it (SD-PM 4.4.3), CMD13 excepted
        if (self.erase_start.is_some() || self.erase_end.is_some()) && !matches!((idx, app), (32 | 33 | 38 | 13, false)) {
            self.status |= status::ERASE_RESET;
            self.erase_start = None;
            self.erase_end = None;
        }
        let rca_hit = (arg >> 16) as u16 == self.rca;
        if matches!((idx, app), (9 | 10 | 13 | 15 | 55, false)) && !rca_hit {
            // addressed to another card (in the identification states every card has the RCA 0)
            return Reply::new(Rsp::None);
        }
        let addressed = rca_hit;
        let Some(next) = next_state(idx, app, before, addressed) else {
            return self.illegal();
        };
        self.exec(def, app, arg, before, next, cs_low)
    }

    #[allow(clippy::too_many_lines)]
    fn exec(&mut self, def: &'static CmdDef, app: bool, arg: u32, before: State, next: State, cs_low: bool) -> Reply {
        let idx = def.idx;
        let app_bit = app || idx == 55 && !app;
        if app {
            return self.exec_app(idx, arg, before, next);
        }
        match idx {
            0 => {
                self.reset_state();
                if cs_low {
                    self.mode = Mode::Spi;
                    self.crc_on = false;
                    return Reply::new(Rsp::S1(0x01));
                }
                Reply::new(Rsp::None)
            }
            2 => {
                self.st = next;
                Reply { rsp: Rsp::R2(self.cfg.cid.encode()), data: Data::None, ident: true }
            }
            3 => {
                let rca = self.rca_next.max(1);
                self.rca_next = self.rca_next.wrapping_add(1);
                if self.rca_next == 0 {
                    self.rca_next = 1;
                }
                self.rca = rca;
                self.st = next;
                let bits = status::r6_bits(self.take_status(before, false));
                Reply::new(Rsp::R6 { rca, bits })
            }
            4 => Reply::new(Rsp::None),
            7 => {
                let addressed = (arg >> 16) as u16 == self.rca;
                if !addressed && before == State::Data {
                    self.rd = None;
                }
                self.st = next;
                if addressed { Reply::new(self.r1(7, before, false)) } else { Reply::new(Rsp::None) }
            }
            9 | 10 => {
                let v = if idx == 9 { self.csd.encode() } else { self.cfg.cid.encode() };
                Reply::new(Rsp::R2(v))
            }
            12 => {
                let was_read = before == State::Data;
                self.rd = None;
                self.wr = None;
                self.block_count = None;
                self.st = next;
                if was_read {
                    Reply::new(Rsp::R1b { idx: 12, status: self.take_status(before, false), busy: 0 })
                } else {
                    self.busy = true;
                    Reply::new(Rsp::R1b { idx: 12, status: self.take_status(before, false), busy: self.cfg.prog_clks })
                }
            }
            13 => Reply::new(self.r1(13, before, false)),
            15 => {
                self.st = next;
                Reply::new(Rsp::None)
            }
            16 | 17 | 18 | 24 | 25 | 27 | 28 | 29 | 30 | 32 | 33 | 38 | 55 | 6 | 8 | 23 => {
                let r = self.exec_common(idx, arg, before, next);
                // CMD55 reports APP_CMD in its own response
                if idx == 55 {
                    self.app = true;
                    if let Rsp::R1 { idx, status } = r.rsp {
                        return Reply::new(Rsp::R1 { idx, status: status | status::APP_CMD });
                    }
                }
                let _ = app_bit;
                r
            }
            _ => self.illegal(),
        }
    }

    /// The commands that exist in both bus modes and differ only in the response format.
    fn exec_common(&mut self, idx: u8, arg: u32, before: State, next: State) -> Reply {
        let spi = self.mode == Mode::Spi;
        let resp = |c: &mut Core, busy: u32| -> Rsp {
            if spi {
                let r1 = c.spi_r1();
                if busy > 0 { Rsp::S1b(r1, busy) } else { Rsp::S1(r1) }
            } else if busy > 0 {
                Rsp::R1b { idx, status: c.take_status(before, false), busy }
            } else {
                c.r1(idx, before, false)
            }
        };
        match idx {
            55 => {
                self.st = next;
                let r = resp(self, 0);
                Reply::new(r)
            }
            16 => {
                if !self.cfg.high_capacity {
                    if arg == 0 || arg > 512 {
                        self.status |= status::BLOCK_LEN_ERROR;
                    } else {
                        self.blocklen = arg;
                    }
                }
                let r = resp(self, 0);
                Reply::new(r)
            }
            17 | 18 => {
                let addr = self.byte_addr(arg);
                let len = if self.cfg.high_capacity { 512 } else { self.blocklen };
                if addr + u64::from(len) > self.capacity_bytes() {
                    self.status |= status::OUT_OF_RANGE;
                    let r = resp(self, 0);
                    return Reply::new(r);
                }
                if (addr % 512) + u64::from(len) > 512 {
                    self.status |= status::ADDRESS_ERROR;
                    let r = resp(self, 0);
                    return Reply::new(r);
                }
                let multi = idx == 18;
                let left = if multi { self.block_count.take() } else { None };
                self.rd = Some(Rd::Blocks { addr, len, multi, left });
                if !spi {
                    self.st = next;
                } else {
                    self.st = State::Data;
                }
                let r = resp(self, 0);
                Reply::with(r, Data::Read)
            }
            24 | 25 => {
                let addr = self.byte_addr(arg);
                if self.blocklen != 512 && !self.cfg.high_capacity {
                    self.status |= status::BLOCK_LEN_ERROR;
                    let r = resp(self, 0);
                    return Reply::new(r);
                }
                if addr % 512 != 0 {
                    self.status |= status::ADDRESS_ERROR;
                    let r = resp(self, 0);
                    return Reply::new(r);
                }
                if addr + 512 > self.capacity_bytes() {
                    self.status |= status::OUT_OF_RANGE;
                    let r = resp(self, 0);
                    return Reply::new(r);
                }
                let multi = idx == 25;
                let left = if multi { self.block_count.take() } else { None };
                self.blocks_ok = 0;
                let protected = self.is_protected((addr / 512) as u32);
                if protected {
                    self.status |= status::WP_VIOLATION;
                }
                self.wr = Some(Wr { addr, multi, csd: false, abort: protected, left });
                self.st = if spi { State::Rcv } else { next };
                let r = resp(self, 0);
                Reply::with(r, Data::Write)
            }
            27 => {
                self.wr = Some(Wr { addr: 0, multi: false, csd: true, abort: false, left: None });
                self.st = if spi { State::Rcv } else { next };
                let r = resp(self, 0);
                Reply::with(r, Data::Write)
            }
            28 | 29 => {
                let addr = self.byte_addr(arg);
                if addr >= self.capacity_bytes() {
                    self.status |= status::OUT_OF_RANGE;
                    let r = resp(self, 0);
                    return Reply::new(r);
                }
                let g = self.group_of((addr / 512) as u32);
                if idx == 28 {
                    self.wp.insert(g);
                } else {
                    self.wp.remove(&g);
                }
                self.st = if spi { State::Prg } else { next };
                self.busy = true;
                let b = self.cfg.wp_clks.max(1);
                let r = resp(self, b);
                Reply::new(r)
            }
            30 => {
                let addr = self.byte_addr(arg);
                if addr >= self.capacity_bytes() {
                    self.status |= status::OUT_OF_RANGE;
                    let r = resp(self, 0);
                    return Reply::new(r);
                }
                let g0 = self.group_of((addr / 512) as u32);
                let mut v = 0u32;
                for i in 0..32u32 {
                    if self.wp.contains(&(g0 + i)) {
                        v |= 1 << i;
                    }
                }
                self.rd = Some(Rd::Fixed(v.to_be_bytes().to_vec()));
                self.st = if spi { State::Data } else { next };
                let r = resp(self, 0);
                Reply::with(r, Data::Read)
            }
            32 | 33 => {
                let addr = self.byte_addr(arg);
                if addr >= self.capacity_bytes() {
                    self.status |= status::OUT_OF_RANGE;
                    self.erase_start = None;
                    self.erase_end = None;
                    let r = resp(self, 0);
                    return Reply::new(r);
                }
                let blk = (addr / 512) as u32;
                if idx == 32 {
                    self.erase_start = Some(blk);
                    self.erase_end = None;
                } else if self.erase_start.is_none() {
                    self.status |= status::ERASE_SEQ_ERROR;
                    self.erase_end = None;
                } else {
                    self.erase_end = Some(blk);
                }
                let r = resp(self, 0);
                Reply::new(r)
            }
            38 => {
                let (Some(s), Some(e)) = (self.erase_start, self.erase_end) else {
                    self.status |= status::ERASE_SEQ_ERROR;
                    self.erase_start = None;
                    self.erase_end = None;
                    let r = resp(self, 0);
                    return Reply::new(r);
                };
                self.erase_start = None;
                self.erase_end = None;
                if e < s {
                    self.status |= status::ERASE_PARAM;
                    let r = resp(self, 0);
                    return Reply::new(r);
                }
                let mut skipped = false;
                let mut n = 0u32;
                for b in s..=e {
                    if self.is_protected(b) {
                        skipped = true;
                    } else {
                        self.store.remove(&b);
                        n += 1;
                    }
                }
                if skipped {
                    self.status |= status::WP_ERASE_SKIP;
                }
                self.st = if spi { State::Prg } else { next };
                self.busy = true;
                let busy = (n * self.cfg.erase_clks_per_block).max(1);
                let r = resp(self, busy);
                Reply::new(r)
            }
            // ---- layer 2.00 (defined here)
            8 => {
                let vhs = (arg >> 8) & 15;
                if vhs != 1 {
                    // no response when the voltage is not supported
                    return Reply::new(Rsp::None);
                }
                self.if_cond = true;
                let echo = arg & 0xfff;
                if spi {
                    let r1 = self.spi_r1();
                    Reply::new(Rsp::S7(r1, echo))
                } else {
                    Reply::new(Rsp::R7(echo))
                }
            }
            23 => {
                self.block_count = if arg & 0xffff == 0 { None } else { Some(arg & 0xffff) };
                let r = resp(self, 0);
                Reply::new(r)
            }
            6 => {
                let mode_switch = arg >> 31 != 0;
                let func = (arg & 15) as u8;
                let mut sel = 0u8;
                if func != 15 {
                    if func <= 1 {
                        sel = func;
                        if mode_switch {
                            self.high_speed = func == 1;
                        }
                    } else {
                        sel = 15;
                    }
                } else {
                    sel = u8::from(self.high_speed);
                }
                let mut b = vec![0u8; 64];
                b[13] = 0x03;
                b[16] = sel;
                b[17] = 0;
                self.rd = Some(Rd::Fixed(b));
                self.st = if spi { State::Data } else { next };
                let r = resp(self, 0);
                Reply::with(r, Data::Read)
            }
            _ => self.illegal(),
        }
    }

    fn exec_app(&mut self, idx: u8, arg: u32, before: State, next: State) -> Reply {
        let spi = self.mode == Mode::Spi;
        let r1 = |c: &mut Core| -> Rsp {
            if spi {
                let b = c.spi_r1();
                Rsp::S1(b)
            } else {
                c.r1(idx, before, true)
            }
        };
        match idx {
            6 => {
                match arg & 3 {
                    0 => self.bus4 = false,
                    2 => self.bus4 = true,
                    _ => self.status |= status::ERROR,
                }
                Reply::new(r1(self))
            }
            13 => {
                let ssr = SdStatus { bus_width: if self.bus4 { 2 } else { 0 }, ..SdStatus::default() };
                self.rd = Some(Rd::Fixed(ssr.encode().to_vec()));
                if spi {
                    let a = self.spi_r1();
                    let b = self.spi_r2b();
                    Reply::with(Rsp::S2(a, b), Data::Read)
                } else {
                    Reply::with(r1(self), Data::Read)
                }
            }
            22 => {
                self.rd = Some(Rd::Fixed(self.blocks_ok.to_be_bytes().to_vec()));
                Reply::with(r1(self), Data::Read)
            }
            23 => {
                self.pre_erase = (arg & 0x7f_ffff).max(1);
                Reply::new(r1(self))
            }
            41 => self.acmd41(arg, before),
            42 => {
                self.card_detect = arg & 1 != 0;
                Reply::new(r1(self))
            }
            51 => {
                let scr = if self.cfg.v2 { Scr::v2() } else { Scr::sandisk() };
                self.rd = Some(Rd::Fixed(scr.encode().to_vec()));
                self.st = if spi { State::Data } else { next };
                Reply::with(r1(self), Data::Read)
            }
            _ => self.illegal(),
        }
    }

    fn acmd41(&mut self, arg: u32, before: State) -> Reply {
        let spi = self.mode == Mode::Spi;
        let window = arg & 0x00ff_ffff;
        if !spi && window != 0 && window & OCR_WINDOW == 0 {
            // SD-PM 4.3.2: a card that cannot work in the host's voltage range discards itself
            self.st = State::Ina;
            return Reply::new(Rsp::None);
        }
        if !spi && window == 0 {
            // inquiry: the OCR as it is now, no state change, no poll
            return Reply { rsp: Rsp::R3(self.ocr()), data: Data::None, ident: true };
        }
        self.progress_init(arg);
        if spi {
            let r = self.spi_r1();
            return Reply::new(Rsp::S1(r));
        }
        // idle -> ready when the power-up routine is finished, otherwise the card stays idle and reports busy (OCR bit 31 = 0)
        if self.ready {
            self.st = State::Ready;
        }
        let _ = before;
        let ocr = self.ocr();
        Reply { rsp: Rsp::R3(ocr), data: Data::None, ident: true }
    }

    /// One poll of ACMD41 / CMD1: after `init_polls` the power-up routine is finished.
    fn progress_init(&mut self, arg: u32) {
        if self.ready {
            return;
        }
        self.polls += 1;
        if self.polls > self.cfg.init_polls {
            self.ready = true;
            self.ccs = self.cfg.high_capacity && (arg & ACMD41_HCS != 0) && (self.if_cond || self.mode == Mode::Spi);
            if self.mode == Mode::Spi {
                self.st = State::Tran;
            }
        }
    }

    fn reset_state(&mut self) {
        self.st = State::Idle;
        self.rca = 0;
        self.app = false;
        self.blocklen = 512;
        self.rd = None;
        self.wr = None;
        self.erase_start = None;
        self.erase_end = None;
        self.bus4 = false;
        self.high_speed = false;
        self.busy = false;
        self.polls = 0;
        self.ready = false;
        self.ccs = false;
        self.if_cond = false;
        self.block_count = None;
        self.pre_erase = 1;
        self.crc_on = false;
    }

    fn command_spi(&mut self, idx: u8, arg: u32, crc_ok: bool) -> Reply {
        if !crc_ok && (self.crc_on || idx == 0 || idx == 8) {
            self.status |= status::COM_CRC_ERROR;
            let r = self.spi_r1();
            return Reply::new(Rsp::S1(r));
        }
        let (def, app) = self.def_for(idx);
        let Some(def) = def.filter(|d| d.supported && d.spi.is_some()) else {
            self.status |= status::ILLEGAL_COMMAND;
            let r = self.spi_r1();
            return Reply::new(Rsp::S1(r));
        };
        let idle = self.st == State::Idle;
        // SD-PM 5.1.7: in the idle state the only legal commands are CMD1, ACMD41, CMD58 and CMD59 (and CMD0, CMD55 which they need)
        if idle && !matches!((idx, app), (0 | 1 | 8 | 55 | 58 | 59, false) | (41, true)) {
            self.status |= status::ILLEGAL_COMMAND;
            let r = self.spi_r1();
            return Reply::new(Rsp::S1(r));
        }
        // a command during a read operation is rejected, CMD12 excepted (5.1.9.1)
        if self.rd.is_some() && !matches!((idx, app), (12, false)) {
            self.status |= status::ILLEGAL_COMMAND;
            let r = self.spi_r1();
            return Reply::new(Rsp::S1(r));
        }
        if app {
            return self.exec_app(idx, arg, self.st, self.st);
        }
        match idx {
            0 => {
                self.reset_state();
                self.crc_on = false;
                Reply::new(Rsp::S1(0x01))
            }
            1 => {
                self.progress_init(0);
                if self.ready {
                    self.st = State::Tran;
                }
                let r = self.spi_r1();
                Reply::new(Rsp::S1(r))
            }
            9 | 10 => {
                let v = if idx == 9 { self.csd.encode() } else { self.cfg.cid.encode() };
                self.rd = Some(Rd::Fixed(v.to_be_bytes().to_vec()));
                self.st = State::Data;
                let r = self.spi_r1();
                Reply::with(Rsp::S1(r), Data::Read)
            }
            12 => {
                self.rd = None;
                self.block_count = None;
                self.st = State::Tran;
                let r = self.spi_r1();
                Reply::new(Rsp::S1b(r, 0))
            }
            13 => {
                let a = self.spi_r1();
                let b = self.spi_r2b();
                Reply::new(Rsp::S2(a, b))
            }
            55 => {
                self.app = true;
                let r = self.spi_r1();
                Reply::new(Rsp::S1(r))
            }
            58 => {
                let r = self.spi_r1();
                Reply::new(Rsp::S3(r, self.ocr()))
            }
            59 => {
                self.crc_on = arg & 1 != 0;
                let r = self.spi_r1();
                Reply::new(Rsp::S1(r))
            }
            _ => self.exec_common(idx, arg, self.st, self.st),
        }
    }

    // ------------------------------------------------------------------------------------------------------------- data phases

    /// Length of the block the host sends for the current write command.
    pub fn write_len(&self) -> usize {
        match &self.wr {
            Some(w) if w.csd => 16,
            _ => 512,
        }
    }

    /// Length of the block the card sends next (for the pin engine's preparation of the bit stream).
    pub fn read_pending(&self) -> bool {
        self.rd.is_some()
    }

    /// The next block of the read in progress.
    pub fn read_next(&mut self) -> RdBlk {
        let Some(rd) = self.rd.take() else {
            return RdBlk::Err(status::ERROR);
        };
        match rd {
            Rd::Fixed(v) => {
                self.finish_read();
                RdBlk::Block { data: v, last: true }
            }
            Rd::Blocks { addr, len, multi, left } => {
                if addr + u64::from(len) > self.capacity_bytes() {
                    self.status |= status::OUT_OF_RANGE;
                    self.read_failed();
                    return RdBlk::Err(status::OUT_OF_RANGE);
                }
                if (addr % 512) + u64::from(len) > 512 {
                    self.status |= status::ADDRESS_ERROR;
                    self.read_failed();
                    return RdBlk::Err(status::ADDRESS_ERROR);
                }
                let b = self.block((addr / 512) as u32);
                let off = (addr % 512) as usize;
                let data = b[off..off + len as usize].to_vec();
                let left = left.map(|n| n - 1);
                let last = !multi || left == Some(0);
                if last {
                    self.finish_read();
                } else {
                    self.rd = Some(Rd::Blocks { addr: addr + u64::from(len), len, multi, left });
                }
                RdBlk::Block { data, last }
            }
        }
    }

    fn finish_read(&mut self) {
        if matches!(self.st, State::Data) {
            self.st = State::Tran;
        }
    }

    fn read_failed(&mut self) {
        // SD bus: the card waits in the data state for CMD12; SPI mode has no states to wait in
        if self.mode == Mode::Spi {
            self.st = State::Tran;
        }
    }

    /// A block arrived from the host.
    pub fn write_block(&mut self, data: &[u8], crc_good: bool) -> WrAck {
        let Some(w) = self.wr.as_mut() else {
            return WrAck::Ignored;
        };
        if w.abort {
            return WrAck::Ignored;
        }
        if !crc_good {
            w.abort = true;
            self.status |= if w.csd { status::CSD_OVERWRITE } else { 0 };
            return WrAck::CrcError;
        }
        if w.csd {
            let ok = self.program_csd(data);
            self.wr = None;
            self.st = State::Prg;
            self.busy = true;
            if !ok {
                self.status |= status::CSD_OVERWRITE;
            }
            return WrAck::Accepted { busy: self.cfg.prog_clks };
        }
        let addr = w.addr;
        let blk = (addr / 512) as u32;
        let mut multi = w.multi;
        w.addr += 512;
        if let Some(n) = w.left.as_mut() {
            *n -= 1;
            if *n == 0 {
                multi = false;
            }
        }
        if addr + 512 > self.capacity_bytes() {
            self.status |= status::OUT_OF_RANGE;
            if let Some(w) = self.wr.as_mut() {
                w.abort = true;
            }
            return WrAck::WriteError;
        }
        if self.is_protected(blk) {
            self.status |= status::WP_VIOLATION;
            if let Some(w) = self.wr.as_mut() {
                w.abort = true;
            }
            return WrAck::WriteError;
        }
        let mut b = [0u8; 512];
        b.copy_from_slice(&data[..512]);
        self.set_block(blk, &b);
        self.blocks_ok += 1;
        self.busy = true;
        if !multi {
            self.wr = None;
            if self.mode == Mode::Sd {
                self.st = State::Prg;
            }
        }
        WrAck::Accepted { busy: self.cfg.prog_clks }
    }

    fn program_csd(&mut self, data: &[u8]) -> bool {
        let mut a = [0u8; 16];
        a.copy_from_slice(&data[..16]);
        let new = u128::from_be_bytes(a);
        let old = self.csd.encode();
        // the read-only part (bits 127:16) must match, the programmable bits are 15:8 (SD-PM 3.5.3 cell types)
        if (new >> 16) != (old >> 16) {
            return false;
        }
        let n = Csd::decode(new | 1);
        if (self.csd.copy && !n.copy) || (self.csd.perm_write_protect && !n.perm_write_protect) {
            return false;
        }
        let _ = crc_ok(seal(new));
        self.csd.file_format_grp = n.file_format_grp;
        self.csd.copy = n.copy;
        self.csd.perm_write_protect = n.perm_write_protect;
        self.csd.tmp_write_protect = n.tmp_write_protect;
        self.csd.file_format = n.file_format;
        true
    }

    /// The programming (or erase, or protect) busy period is over.
    pub fn prog_done(&mut self) {
        self.busy = false;
        match self.st {
            State::Prg => self.st = State::Tran,
            State::Dis => self.st = State::Stby,
            _ => {}
        }
    }

    /// The host sent the stop transmission token in an SPI multiple block write: the card finishes programming.
    pub fn spi_stop_tran(&mut self) -> u32 {
        self.wr = None;
        self.block_count = None;
        self.st = State::Prg;
        self.busy = true;
        self.cfg.prog_clks
    }

    pub fn write_multi(&self) -> bool {
        self.wr.as_ref().is_some_and(|w| w.multi)
    }

    pub fn write_active(&self) -> bool {
        self.wr.is_some()
    }

    /// Number of well written blocks (ACMD22) since the last write command.
    pub fn blocks_written(&self) -> u32 {
        self.blocks_ok
    }
}
