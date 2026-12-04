// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Physical Layer 9.10 memory card (command level, behind [`crate::eng::CardEng`]): initialisation with HCS / HO2T, SDHC and SDUC
//! addressing (CMD22 address extension, 38-bit block addresses, ACMD22 with a 64-bit count), single and multiple block read / write, erase,
//! the extension register commands (CMD48 / CMD49) with the Performance Enhancement function (cache, command queue) and the command queue
//! (CMD43 .. CMD47, Task Status). Everything the specification leaves open is "defined here" (`docs/ref/sdx/README.md`).

use crate::eng::*;
use crate::fault::PFault;
use crate::wire::Ps;
use std::collections::HashMap;

/// Card status bits (Physical Layer 9.10 Table 4-42).
pub mod stat {
    pub const OUT_OF_RANGE: u32 = 1 << 31;
    pub const ADDRESS_ERROR: u32 = 1 << 30;
    pub const BLOCK_LEN_ERROR: u32 = 1 << 29;
    pub const ERASE_SEQ_ERROR: u32 = 1 << 28;
    pub const ERASE_PARAM: u32 = 1 << 27;
    pub const COM_CRC_ERROR: u32 = 1 << 23;
    pub const ILLEGAL_COMMAND: u32 = 1 << 22;
    pub const ERROR: u32 = 1 << 19;
    pub const READY_FOR_DATA: u32 = 1 << 8;
    pub const APP_CMD: u32 = 1 << 5;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum St {
    Idle,
    Ready,
    Ident,
    Stby,
    Tran,
    Data,
    Rcv,
    Prg,
    CqTran,
    Rdt,
    Wdt,
    Bsy,
}

impl St {
    pub fn code(self) -> u32 {
        match self {
            St::Idle => 0,
            St::Ready => 1,
            St::Ident => 2,
            St::Stby => 3,
            St::Tran | St::CqTran => 4,
            St::Data | St::Rdt => 5,
            St::Rcv | St::Wdt => 6,
            St::Prg | St::Bsy => 7,
        }
    }
}

/// Function number of the Performance Enhancement function in the extension register space (defined here: the General Information of
/// function 0 lists it).
pub const PEF_FNO: u8 = 1;

#[derive(Clone, Debug)]
pub struct PhysCfg {
    pub sduc: bool,
    pub hc: bool,
    /// Capacity in 512-byte blocks.
    pub blocks: u64,
    /// Command queue depth (0: not supported), at most 32.
    pub cq_depth: u8,
    pub cache: bool,
    /// ACMD41 polls answered busy before the card completes.
    pub init_polls: u32,
    pub rca: u16,
    /// SDUC: answer ACMD23 with an R1 without executing it (option 2 of 4.20.4.2) instead of staying silent (option 1).
    pub acmd23_respond: bool,
    pub wr_busy_ps: Ps,
    pub ext_rd_ps: Ps,
    pub ext_wr_busy_ps: Ps,
    pub flush_ps: Ps,
    pub task_ready_ps: Ps,
    pub cq_rd_ps: Ps,
    pub fault: PFault,
}

impl PhysCfg {
    /// A 128 GiB SDXC style card.
    pub fn sdhc() -> PhysCfg {
        PhysCfg {
            sduc: false,
            hc: true,
            blocks: 1 << 28,
            cq_depth: 8,
            cache: true,
            init_polls: 2,
            rca: 0x1234,
            acmd23_respond: false,
            wr_busy_ps: 20_000_000,
            ext_rd_ps: 2_000_000,
            ext_wr_busy_ps: 4_000_000,
            flush_ps: 8_000_000,
            task_ready_ps: 50_000_000,
            cq_rd_ps: 3_000_000,
            fault: PFault::None,
        }
    }
    /// A 3 TiB SDUC card (6 Gi blocks: more than 2^32).
    pub fn sduc() -> PhysCfg {
        PhysCfg { sduc: true, blocks: 3 << 31, ..PhysCfg::sdhc() }
    }
}

#[derive(Clone, Copy, Debug)]
struct Task {
    read: bool,
    blocks: u32,
    addr: u64,
    ready_at: Ps,
}

struct Rd {
    addr: u64,
    left: Option<u32>,
    /// A fixed byte block (SD status, SCR, extension register page).
    fixed: Option<Vec<u8>>,
}

struct Wr {
    addr: u64,
    left: Option<u32>,
    /// Extension register write (command argument) instead of memory.
    ext: Option<u32>,
    /// A CMD47 task write.
    task: Option<u8>,
}

pub struct PhysDev {
    pub cfg: PhysCfg,
    pub st: St,
    pub now: Ps,
    rca: u16,
    app: bool,
    status: u32,
    polls: u32,
    ocr_ready: bool,
    bus4: bool,
    /// CMD22 value waiting for the memory command it extends.
    ext_addr: Option<u8>,
    /// Another command than the allowed ones came after CMD22 (the card keeps ADDRESS_ERROR for it).
    blkcnt: Option<u32>,
    rd: Option<Rd>,
    wr: Option<Wr>,
    erase: (Option<u64>, Option<u64>),
    mem: HashMap<u64, Vec<u8>>,
    ext_pages: HashMap<(bool, u8, u8), Vec<u8>>,
    written: u64,
    // ---- command queue
    cq_en: bool,
    pend44: Option<(u8, bool, u32, u8)>,
    tasks: [Option<Task>; 32],
    seq_next: u8,
    flush_done: Option<Ps>,
    pub log: Vec<String>,
    fired: bool,
    last_wr_busy_task: bool,
}

fn pattern(blk: u64) -> Vec<u8> {
    (0..512u64).map(|i| ((blk.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 20) as u8) ^ (i as u8).wrapping_mul(7) ^ ((blk >> 32) as u8)).collect()
}

impl PhysDev {
    pub fn new(cfg: PhysCfg) -> PhysDev {
        let mut d = PhysDev {
            cfg,
            st: St::Idle,
            now: 0,
            rca: 0,
            app: false,
            status: 0,
            polls: 0,
            ocr_ready: false,
            bus4: false,
            ext_addr: None,
            blkcnt: None,
            rd: None,
            wr: None,
            erase: (None, None),
            mem: HashMap::new(),
            ext_pages: HashMap::new(),
            written: 0,
            cq_en: false,
            pend44: None,
            tasks: [None; 32],
            seq_next: 0,
            flush_done: None,
            log: Vec::new(),
            fired: false,
            last_wr_busy_task: false,
        };
        d.reset_regs();
        d
    }

    fn reset_regs(&mut self) {
        self.polls = self.cfg.init_polls;
        // General Information of function 0 (defined here): revision 1, one extension function: standard function code 0002h (Performance
        // Enhancement), function number PEF_FNO, page 0.
        let mut gi = vec![0u8; 512];
        gi[0] = 1;
        gi[1] = 1;
        gi[2] = 0;
        gi[3] = 2;
        gi[4] = PEF_FNO;
        self.ext_pages.insert((false, 0, 0), gi);
        let mut pe = vec![0u8; 512];
        pe[4] = u8::from(self.cfg.cache);
        pe[6] = if self.cfg.cq_depth == 0 { 0 } else { self.cfg.cq_depth - 1 };
        self.ext_pages.insert((false, PEF_FNO, 0), pe);
        self.cq_en = false;
        self.tasks = [None; 32];
        self.pend44 = None;
        self.seq_next = 0;
        self.flush_done = None;
    }

    pub fn block(&self, b: u64) -> Vec<u8> {
        self.mem.get(&b).cloned().unwrap_or_else(|| pattern(b))
    }

    fn hit(&mut self, f: PFault) -> bool {
        self.cfg.fault == f && !self.fired && {
            self.fired = true;
            true
        }
    }

    fn r1(&mut self, idx: u8, before: St) -> Rsp {
        let mut s = self.status | (before.code() << 9) | stat::READY_FOR_DATA;
        if self.app || idx == 55 {
            s |= stat::APP_CMD;
        }
        if self.cfg.fault == PFault::QStateWrong && self.cq_en && !self.fired && before == St::CqTran && idx == 13 {
            self.fired = true;
            s = (s & !(0xf << 9)) | (3 << 9);
        }
        self.status &= !(stat::OUT_OF_RANGE | stat::ADDRESS_ERROR | stat::BLOCK_LEN_ERROR | stat::ERASE_SEQ_ERROR | stat::ERASE_PARAM | stat::COM_CRC_ERROR | stat::ILLEGAL_COMMAND | stat::ERROR);
        Rsp::F48 { idx, arg: s, fixed: false }
    }

    fn illegal(&mut self) -> Reply {
        self.status |= stat::ILLEGAL_COMMAND;
        Reply::none()
    }

    pub fn capacity_blocks(&self) -> u64 {
        self.cfg.blocks
    }

    /// The CSD (version 2.0 for SDHC / SDXC, 3.0 for SDUC).
    pub fn csd(&self) -> u128 {
        let c_size = self.cfg.blocks / 1024 - 1;
        let mut v: u128 = 0;
        let ver: u128 = if self.cfg.sduc { 2 } else { 1 };
        let ver = if self.cfg.fault == PFault::CsdV2ForSduc { 1 } else { ver };
        v |= ver << 126;
        v |= 0x0e << 112; // TAAC
        v |= 0x32 << 96; // TRAN_SPEED 25 MHz
        v |= 0x5b5 << 84; // CCC
        v |= 9 << 80; // READ_BL_LEN
        v |= u128::from(c_size & 0x0fff_ffff) << 48;
        v |= 1 << 46; // ERASE_BLK_EN
        v |= 0x7f << 39; // SECTOR_SIZE
        v |= 9 << 22; // WRITE_BL_LEN
        let body: Vec<u8> = (0..15).map(|i| (v >> (8 * (15 - i))) as u8).collect();
        v | u128::from(periph::sd::crc::crc7(&body)) << 1 | 1
    }

    pub fn cid(&self) -> u128 {
        let mut v: u128 = 0x03u128 << 120 | 0x5344u128 << 104 | u128::from(u32::from_be_bytes(*b"SDX1")) << 72 | 0x10u128 << 64 | 0x0000_0001u128 << 32 | 0x0124u128 << 8;
        let body: Vec<u8> = (0..15).map(|i| (v >> (8 * (15 - i))) as u8).collect();
        v |= u128::from(periph::sd::crc::crc7(&body)) << 1 | 1;
        v
    }

    fn addr_of(&self, arg: u32) -> u64 {
        let ext = u64::from(self.ext_addr.unwrap_or(0));
        if self.cfg.sduc { ext << 32 | u64::from(arg) } else { u64::from(arg) }
    }

    fn in_range(&self, addr: u64, count: u64) -> bool {
        addr.checked_add(count.max(1)).is_some_and(|e| e <= self.cfg.blocks)
    }

    fn take_ext(&mut self) {
        self.ext_addr = None;
    }

    fn task_status(&self) -> u32 {
        let mut s = 0u32;
        for (i, t) in self.tasks.iter().enumerate() {
            if let Some(t) = t
                && self.now >= t.ready_at {
                    s |= 1 << i;
                }
        }
        s
    }

    fn pe_byte(&self, off: usize) -> u8 {
        let mut b = self.ext_pages.get(&(false, PEF_FNO, 0)).map_or(0, |p| p[off]);
        if off == 261 && self.flush_done.is_some_and(|f| self.now < f) {
            b |= 1;
        }
        b
    }

    fn command_cq(&mut self, idx: u8, arg: u32, before: St) -> Option<Reply> {
        // Table 4-74: the legal list of command queue mode
        let legal = matches!(idx, 0 | 6 | 12 | 13 | 19 | 22 | 23 | 32 | 33 | 38 | 39 | 43..=49 | 58 | 59) || (self.app && matches!(idx, 53 | 54));
        if !legal {
            if self.hit(PFault::QEnabledRespond) {
                return Some(Reply::new(self.r1(idx, before)));
            }
            return Some(self.illegal());
        }
        let _ = (arg, before);
        None
    }

    fn pe_write(&mut self, off: usize, data: &[u8], mask: Option<u8>) {
        let page = self.ext_pages.get_mut(&(false, PEF_FNO, 0)).expect("pef");
        for (i, &b) in data.iter().enumerate() {
            let o = off + i;
            if o >= 512 {
                break;
            }
            let b = match mask {
                Some(m) => (page[o] & !m) | (b & m),
                None => b,
            };
            // only the R/W bytes of Table 5-30 take a write
            match o {
                260 => page[o] = if self.cfg.cache { b & 1 } else { 0 },
                262 => page[o] = if self.cfg.cq_depth > 0 { b & 3 } else { 0 },
                261 => {
                    if b & 1 != 0 && page[260] & 1 != 0 {
                        self.flush_done = Some(self.now + self.cfg.flush_ps * if self.cfg.fault == PFault::FlushSlow { 200_000 } else { 1 });
                    }
                }
                257..=259 => page[o] = b & 3,
                _ => {}
            }
        }
        let en = page[262] & 1 != 0;
        if self.cfg.fault == PFault::CacheReadback && !self.fired && page[260] & 1 != 0 {
            page[260] = 0;
            self.fired = true;
        }
        if en != self.cq_en {
            self.cq_en = en;
            self.tasks = [None; 32];
            self.pend44 = None;
            self.seq_next = 0;
            self.st = if en { St::CqTran } else { St::Tran };
        }
    }
}

impl Dev for PhysDev {
    fn tick(&mut self, t: Ps) {
        self.now = t;
    }

    fn wide(&self) -> bool {
        self.bus4
    }

    #[allow(clippy::too_many_lines)]
    fn command(&mut self, idx: u8, arg: u32, crc_ok: bool) -> Reply {
        if !crc_ok {
            self.status |= stat::COM_CRC_ERROR;
            return Reply::none();
        }
        let app = std::mem::take(&mut self.app);
        let before = self.st;
        // the 6-bit address extension of CMD22 is consumed by the next memory command; any command that is not on the list of 4.20.3
        // takes ADDRESS_ERROR into its own R1
        let ext_pending = self.ext_addr.is_some();
        if ext_pending && !app && !matches!(idx, 12 | 13 | 17 | 18 | 20 | 23 | 24 | 25 | 32 | 33) {
            if !self.hit(PFault::NoAddrErrAfter22) {
                self.status |= stat::ADDRESS_ERROR;
            }
            self.ext_addr = None;
        }
        if self.cq_en && !app
            && let Some(r) = self.command_cq(idx, arg, before) {
                return r;
            }
        if !self.cq_en && !app && matches!(idx, 43..=47) {
            if self.hit(PFault::QDisabledRespond) {
                return Reply::new(self.r1(idx, before));
            }
            return self.illegal();
        }
        // any command other than CMD44 / CMD45 invalidates a pending CMD44 (CMD13 included, 4.19.5)
        if !app && idx != 45 && idx != 44 {
            self.pend44 = None;
        }
        let mut reply = match (idx, app) {
            (0, false) => {
                self.st = St::Idle;
                self.ocr_ready = false;
                self.polls = self.cfg.init_polls;
                self.bus4 = false;
                self.reset_regs();
                self.rd = None;
                self.wr = None;
                self.ext_addr = None;
                Reply::none()
            }
            (8, false) => {
                let echo = if self.cfg.fault == PFault::Cmd8NoEcho { (arg & 0xfff) ^ 0x0ff } else { arg & 0xfff };
                Reply::new(Rsp::F48 { idx: 8, arg: echo, fixed: false })
            }
            (55, false) => {
                self.app = true;
                let r = self.r1(55, before);
                Reply::new(r)
            }
            (41, true) => {
                if self.st == St::Idle || self.st == St::Ready {
                    let host_hcs = arg & (1 << 30) != 0;
                    let host_ho2t = arg & (1 << 27) != 0;
                    let can = !self.cfg.sduc || (host_hcs && host_ho2t) || self.cfg.fault == PFault::SducReadyNoHost;
                    if self.polls > 0 {
                        self.polls -= 1;
                    } else if can {
                        self.ocr_ready = true;
                    }
                    let mut ocr: u32 = 0x00ff_8000;
                    if self.ocr_ready {
                        ocr |= 1 << 31;
                        if self.cfg.hc {
                            ocr |= 1 << 30;
                        }
                        if self.cfg.sduc {
                            ocr |= 1 << 27;
                            if self.cfg.fault == PFault::Co2tNoCcs {
                                ocr &= !(1 << 30);
                            }
                        }
                        self.st = St::Ready;
                    }
                    let mut r = Reply::new(Rsp::F48 { idx: 41, arg: ocr, fixed: true });
                    r.ncr = 5;
                    r
                } else {
                    self.illegal()
                }
            }
            (2, false) if self.st == St::Ready => {
                self.st = St::Ident;
                let mut r = Reply::new(Rsp::R2(self.cid()));
                r.ncr = 5;
                r
            }
            (3, false) if matches!(self.st, St::Ident | St::Stby) => {
                self.rca = self.cfg.rca;
                self.st = St::Stby;
                let s = self.status;
                let bits = ((s >> 8) & 0xc000) | ((s >> 6) & 0x2000) | ((s >> 3) & 0x1000) | ((St::Stby.code() & 0xf) << 9) | stat::READY_FOR_DATA;
                Reply::new(Rsp::F48 { idx: 3, arg: u32::from(self.rca) << 16 | (bits & 0xffff), fixed: false })
            }
            (9, false) if self.st == St::Stby && (arg >> 16) as u16 == self.rca => Reply::new(Rsp::R2(self.csd())),
            (10, false) if self.st == St::Stby && (arg >> 16) as u16 == self.rca => Reply::new(Rsp::R2(self.cid())),
            (7, false) if matches!(self.st, St::Stby | St::Tran) => {
                if (arg >> 16) as u16 == self.rca {
                    self.st = St::Tran;
                    let r = self.r1(7, before);
                    if let Rsp::F48 { idx, arg, .. } = r { Reply::new(Rsp::R1b { idx, arg, busy: 0 }) } else { Reply::none() }
                } else {
                    self.st = St::Stby;
                    Reply::none()
                }
            }
            (6, true) if self.is_tran() => {
                self.bus4 = arg & 3 == 2;
                Reply::new(self.r1(6, before))
            }
            (13, false) if self.is_tran() || self.st == St::Stby => {
                if self.cq_en && arg & (1 << 15) != 0 {
                    let ts = if self.cfg.fault == PFault::QNeverReady { 0 } else { self.task_status() };
                    Reply::new(Rsp::F48 { idx: 13, arg: ts, fixed: false })
                } else {
                    Reply::new(self.r1(13, before))
                }
            }
            (13, true) if self.is_tran() => {
                // SD Status (Table 4.10.2-1): DAT_BUS_WIDTH [511:510], SPEED_CLASS [447:440] = Class 10
                let mut b = vec![0u8; 64];
                b[0] = if self.bus4 && self.cfg.fault != PFault::SdStatusWidth { 0x80 } else { 0 };
                b[8] = 4;
                self.rd = Some(Rd { addr: 0, left: Some(1), fixed: Some(b) });
                let r = self.r1(13, before);
                Reply::with(r, Data::Read)
            }
            (51, true) if self.is_tran() => {
                let mut scr = vec![0u8; 8];
                scr[0] = 0x02; // SCR_STRUCTURE 0, SD_SPEC 2
                scr[1] = 0x85; // DATA_STAT_AFTER_ERASE, SD_SECURITY 0, bus widths 1 and 4
                scr[2] = 0x80 | if self.cfg.sduc { 0x01 } else { 0 }; // SD_SPEC3 / CMD support
                scr[3] = 0x02; // CMD_SUPPORT: CMD23
                self.rd = Some(Rd { addr: 0, left: Some(1), fixed: Some(scr) });
                let r = self.r1(51, before);
                Reply::with(r, Data::Read)
            }
            (22, true) if self.is_tran() => {
                let n = self.written;
                let mut b = if self.cfg.sduc { n.to_be_bytes().to_vec() } else { (n as u32).to_be_bytes().to_vec() };
                if self.cfg.sduc && self.cfg.fault == PFault::Acmd22Short {
                    b.truncate(4);
                }
                self.rd = Some(Rd { addr: 0, left: Some(1), fixed: Some(b) });
                let r = self.r1(22, before);
                Reply::with(r, Data::Read)
            }
            (23, true) if self.is_tran() => {
                if self.cfg.sduc {
                    if self.cfg.acmd23_respond {
                        let mut r = Reply::new(self.r1(23, before));
                        if self.cfg.fault == PFault::Acmd23Error
                            && let Rsp::F48 { idx, arg, fixed } = r.rsp {
                                r.rsp = Rsp::F48 { idx, arg: arg | stat::ILLEGAL_COMMAND, fixed };
                            }
                        r
                    } else if self.cfg.fault == PFault::Acmd23Error {
                        Reply::new(Rsp::F48 { idx: 23, arg: stat::ERROR | (4 << 9) | stat::READY_FOR_DATA, fixed: false })
                    } else {
                        self.illegal()
                    }
                } else {
                    Reply::new(self.r1(23, before))
                }
            }
            (22, false) if self.is_tran() && self.cfg.sduc => {
                self.ext_addr = Some((arg & 0x3f) as u8);
                let r = self.r1(22, before);
                if self.cfg.fault == PFault::Cmd22Busy
                    && let Rsp::F48 { idx, arg, .. } = r {
                        return Reply::new(Rsp::R1b { idx, arg, busy: 20_000_000 });
                    }
                Reply::new(r)
            }
            (12, false) if self.is_tran() || self.st == St::Rcv || self.st == St::Data => {
                let was = self.st;
                if was == St::Tran && !self.cfg.sduc || (was == St::Tran && self.hit(PFault::Cmd12TranIgnored)) {
                    self.illegal()
                } else {
                    self.rd = None;
                    self.wr = None;
                    self.blkcnt = None;
                    self.st = if self.cq_en { St::CqTran } else { St::Tran };
                    self.ext_addr = None;
                    let r = self.r1(12, was);
                    if let Rsp::F48 { idx, arg, .. } = r {
                        let mut x = Reply::new(Rsp::R1b { idx, arg, busy: if was == St::Rcv { self.cfg.wr_busy_ps } else { 0 } });
                        x.stop = true;
                        x
                    } else {
                        Reply::none()
                    }
                }
            }
            (16, false) if self.is_tran() => Reply::new(self.r1(16, before)),
            (17 | 18 | 24 | 25, false) if self.st == St::Tran => {
                let addr = self.addr_of(arg);
                let multi = idx == 18 || idx == 25;
                let cnt = if multi { self.blkcnt.take() } else { Some(1) };
                self.take_ext();
                let n = u64::from(cnt.unwrap_or(1));
                if !self.in_range(addr, n) && !self.hit(PFault::NoOutOfRange) {
                    self.status |= stat::OUT_OF_RANGE;
                    Reply::new(self.r1(idx, before))
                } else if idx <= 18 {
                    self.rd = Some(Rd { addr, left: cnt, fixed: None });
                    self.st = St::Data;
                    let r = self.r1(idx, before);
                    Reply::with(r, Data::Read)
                } else {
                    self.wr = Some(Wr { addr, left: cnt, ext: None, task: None });
                    self.written = 0;
                    self.st = St::Rcv;
                    let r = self.r1(idx, before);
                    Reply::with(r, Data::Write)
                }
            }
            (20, false) if self.is_tran() => {
                // Video Speed Class control: SCC [31:28], VSC [27]; the busy time is the card's choice within the limits of 4.13.4.7
                let scc = arg >> 28;
                let lim_ps: Ps = match scc {
                    0 => 1_000_000_000_000,
                    7 => 250_000_000_000,
                    8 => 50_000_000_000,
                    _ => 10_000_000_000,
                };
                let mut busy = 30_000_000;
                if scc == 7 && self.hit(PFault::Cmd20BusyLong) {
                    busy = lim_ps + 1_000_000_000;
                }
                self.take_ext();
                let r = self.r1(20, before);
                if let Rsp::F48 { idx, arg, .. } = r { Reply::new(Rsp::R1b { idx, arg, busy }) } else { Reply::none() }
            }
            (23, false) if self.is_tran() => {
                self.blkcnt = Some(arg & 0xffff);
                Reply::new(self.r1(23, before))
            }
            (32 | 33, false) if self.is_tran() => {
                let a = self.addr_of(arg);
                self.take_ext();
                if idx == 32 {
                    self.erase.0 = Some(a);
                } else {
                    self.erase.1 = Some(a);
                }
                Reply::new(self.r1(idx, before))
            }
            (38, false) if self.is_tran() => {
                let (s, e) = (self.erase.0.take(), self.erase.1.take());
                let r = match (s, e) {
                    (Some(s), Some(e)) if e >= s && e < self.cfg.blocks => Some(()),
                    _ => None,
                };
                if r.is_none() {
                    self.status |= stat::ERASE_PARAM;
                    if self.cfg.fault == PFault::NoOutOfRange {
                        self.status &= !stat::ERASE_PARAM;
                    }
                }
                let rr = self.r1(38, before);
                if let Rsp::F48 { idx, arg, .. } = rr { Reply::new(Rsp::R1b { idx, arg, busy: if r.is_some() { 1_000_000 } else { 0 } }) } else { Reply::none() }
            }
            (48, false) if self.is_tran() || self.st == St::CqTran => {
                let (mio, fno, off, len) = (arg >> 31 != 0, ((arg >> 27) & 0xf) as u8, (arg >> 9) & 0x1ff, (arg & 0x1ff) as usize);
                let page = ((arg >> 18) & 0xff) as u8;
                let mut blk = vec![0u8; 512];
                let src = self.ext_pages.get(&(mio, fno, page)).cloned().unwrap_or_else(|| vec![0u8; 512]);
                for (i, slot) in blk.iter_mut().enumerate().take(len + 1) {
                    let o = off as usize + i;
                    if o >= 512 {
                        break;
                    }
                    *slot = if !mio && fno == PEF_FNO && page == 0 { self.pe_byte(o) } else { src[o] };
                }
                self.rd = Some(Rd { addr: 0, left: Some(1), fixed: Some(blk) });
                let r = self.r1(48, before);
                let mut x = Reply::with(r, Data::Read);
                x.rd_delay_ps = self.cfg.ext_rd_ps;
                if self.hit(PFault::ExtReadSlow) {
                    x.rd_delay_ps = 1_000_000_000_000 + 1_000_000_000;
                }
                x
            }
            (49, false) if self.is_tran() || self.st == St::CqTran => {
                self.wr = Some(Wr { addr: 0, left: Some(1), ext: Some(arg), task: None });
                self.st = if self.cq_en { St::Wdt } else { St::Rcv };
                let r = self.r1(49, before);
                Reply::with(r, Data::Write)
            }
            (43, false) if self.cq_en => {
                let op = arg & 0xf;
                let id = ((arg >> 16) & 0x1f) as usize;
                match op {
                    1 => {
                        self.tasks = [None; 32];
                        self.seq_next = 0;
                    }
                    2 => {
                        self.tasks[id] = None;
                    }
                    _ => {
                        if !self.hit(PFault::QAbortNoError) {
                            self.status |= stat::ERROR;
                        }
                    }
                }
                let rr = self.r1(43, before);
                if let Rsp::F48 { idx, arg, .. } = rr { Reply::new(Rsp::R1b { idx, arg, busy: 1_000_000 }) } else { Reply::none() }
            }
            (44, false) if self.cq_en => {
                let id = ((arg >> 16) & 0x1f) as u8;
                let blocks = arg & 0xffff;
                let bad = self.tasks[id as usize].is_some() || id >= self.cfg.cq_depth || blocks == 0;
                if bad && !self.hit(PFault::Q44Respond) {
                    self.pend44 = None;
                    self.illegal()
                } else {
                    self.pend44 = Some((id, arg & (1 << 30) != 0, blocks, ((arg >> 24) & 0x3f) as u8));
                    Reply::new(self.r1(44, before))
                }
            }
            (45, false) if self.cq_en => match self.pend44.take() {
                Some((id, read, blocks, ext)) => {
                    let addr = if self.cfg.sduc { u64::from(ext) << 32 | u64::from(arg) } else { u64::from(arg) };
                    self.tasks[id as usize] = Some(Task { read, blocks, addr, ready_at: self.now + self.cfg.task_ready_ps });
                    Reply::new(self.r1(45, before))
                }
                None => {
                    if self.hit(PFault::Q45Respond) {
                        Reply::new(self.r1(45, before))
                    } else {
                        self.illegal()
                    }
                }
            },
            (46 | 47, false) if self.cq_en && self.st == St::CqTran => {
                let id = ((arg >> 16) & 0x1f) as usize;
                let rd = idx == 46;
                let seq = self.ext_pages.get(&(false, PEF_FNO, 0)).is_some_and(|p| p[262] & 2 != 0);
                let ok = self.cfg.fault != PFault::QNeverReady
                    && self.tasks[id].is_some_and(|t| t.read == rd && (seq || self.now >= t.ready_at) && (!seq || id as u8 == self.seq_next));
                if !ok {
                    if self.tasks[id].is_none() && self.hit(PFault::Q46Respond) {
                        return Reply::new(self.r1(idx, before));
                    }
                    self.illegal()
                } else {
                    let t = self.tasks[id].unwrap_or(Task { read: rd, blocks: 1, addr: 0, ready_at: 0 });
                    if !self.in_range(t.addr, u64::from(t.blocks)) {
                        self.status |= stat::OUT_OF_RANGE;
                        self.tasks[id] = None;
                        return Reply::new(self.r1(idx, before));
                    }
                    self.seq_next = self.seq_next.wrapping_add(1);
                    if rd {
                        self.rd = Some(Rd { addr: t.addr, left: Some(t.blocks), fixed: None });
                        self.st = St::Rdt;
                        self.tasks[id] = None;
                        let r = self.r1(idx, before);
                        let mut x = Reply::with(r, Data::Read);
                        x.rd_delay_ps = self.cfg.cq_rd_ps;
                        if self.hit(PFault::QReadSlow) {
                            x.rd_delay_ps = 100_000_000_000 + 1_000_000_000;
                        }
                        x
                    } else {
                        self.wr = Some(Wr { addr: t.addr, left: Some(t.blocks), ext: None, task: Some(id as u8) });
                        self.written = 0;
                        self.st = St::Wdt;
                        let r = self.r1(idx, before);
                        Reply::with(r, Data::Write)
                    }
                }
            }
            _ => self.illegal(),
        };
        if reply.rsp != Rsp::None && reply.ncr < 2 {
            reply.ncr = 2;
        }
        reply
    }

    fn read_block(&mut self) -> Option<Vec<u8>> {
        let (data, done) = {
            let rd = self.rd.as_mut()?;
            if let Some(f) = rd.fixed.take() {
                (f, true)
            } else {
                let b = rd.addr;
                rd.addr += 1;
                let done = match &mut rd.left {
                    Some(n) => {
                        *n -= 1;
                        *n == 0
                    }
                    None => false,
                };
                (self.mem.get(&b).cloned().unwrap_or_else(|| pattern(b)), done)
            }
        };
        if done {
            self.rd = None;
            // the data phase is over once the last block went out; the card returns to its transfer state
            self.st = if self.cq_en { St::CqTran } else { St::Tran };
        }
        Some(data)
    }

    fn write_len(&self) -> usize {
        512
    }

    fn write_block(&mut self, data: &[u8], crc_ok: bool) -> WrAck {
        if !crc_ok {
            return WrAck::CrcError;
        }
        let Some(w) = self.wr.as_mut() else { return WrAck::Ignored };
        let mut busy = self.cfg.wr_busy_ps;
        if let Some(arg) = w.ext {
            let (mio, fno, page) = (arg >> 31 != 0, ((arg >> 27) & 0xf) as u8, ((arg >> 18) & 0xff) as u8);
            let off = ((arg >> 9) & 0x1ff) as usize;
            let mw = arg & (1 << 26) != 0;
            let len = (arg & 0x1ff) as usize;
            self.wr = None;
            self.st = if self.cq_en { St::CqTran } else { St::Tran };
            if !mio && fno == PEF_FNO && page == 0 {
                if mw {
                    self.pe_write(off, &data[..1], Some((arg >> 8) as u8));
                } else {
                    self.pe_write(off, &data[..=len.min(511)], None);
                }
            } else {
                let p = self.ext_pages.entry((mio, fno, page)).or_insert_with(|| vec![0u8; 512]);
                for (i, &b) in data.iter().take(len + 1).enumerate() {
                    if off + i < 512 {
                        p[off + i] = b;
                    }
                }
            }
            busy = self.cfg.ext_wr_busy_ps;
            if self.hit(PFault::ExtBusyLong) {
                busy = 1_000_000_000_000 + 1_000_000_000;
            }
            self.last_wr_busy_task = false;
            return WrAck::Accepted { busy };
        }
        let addr = w.addr;
        w.addr += 1;
        let task = w.task;
        let last = match &mut w.left {
            Some(n) => {
                *n -= 1;
                *n == 0
            }
            None => false,
        };
        self.mem.insert(addr, data.to_vec());
        self.written += 1;
        if last {
            self.wr = None;
            self.st = if self.cq_en { St::Bsy } else { St::Prg };
        }
        if let Some(id) = task {
            busy = if self.cfg.sduc || self.cfg.blocks > (64 << 21) { 500_000_000_000 } else { 250_000_000_000 };
            busy = busy.min(self.cfg.wr_busy_ps);
            if self.hit(PFault::QWriteBusyLong) {
                busy = 250_000_000_000 + 1_000_000_000;
                if self.cfg.sduc || self.cfg.blocks > (64 << 21) {
                    busy = 500_000_000_000 + 1_000_000_000;
                }
            }
            if last {
                self.tasks[id as usize] = None;
            }
            self.last_wr_busy_task = true;
        }
        WrAck::Accepted { busy }
    }

    fn busy_done(&mut self) {
        if matches!(self.st, St::Prg | St::Bsy) {
            self.st = if self.cq_en { St::CqTran } else { St::Tran };
        }
    }

    fn write_active(&self) -> bool {
        self.wr.is_some()
    }
}

impl PhysDev {
    fn is_tran(&self) -> bool {
        matches!(self.st, St::Tran | St::CqTran)
    }
}
