// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An SD Host Controller (SDHCI) behavioural model and its driver program. The controller has the standard register interface of the SD Host
//! Controller Simplified Specification **3.00** (register map Table 2-1; Host Controller Version 3.00 = 0002h): command flow (Argument 1, Transfer
//! Mode, Command), response registers (including the Auto CMD12 / Auto CMD23 response in REP[127:96]), PIO reads and **PIO writes** through the Buffer
//! Data Port (Buffer Write Enable, Buffer Write Ready), SDMA, **ADMA2** (32-bit descriptor lines, Nop / Tran / Link, Valid / End / Int, ADMA Error),
//! **Auto CMD12 and Auto CMD23** with the Auto CMD Error Status register, interrupt status / enable / signal, software reset, clock control and the
//! Present State inhibits. It drives the SD bus through `crate::eng::HostEng` against any card model.
//!
//! **Round 3: Version 4 mode and ADMA3** (SD Host Controller Simplified Specification **4.20**, the PDF in `/root/hw-specs/sd-card`; the model is configured
//! as a 3.00, 4.00, 4.10 or 4.20 controller with [`Sdhci::with_version`], the default stays 3.00 and its behaviour is unchanged): Host Control 2 (Host
//! Version 4 Enable, 64-bit Addressing, CMD23 Enable, ADMA2 Length Mode), the 32-bit Block Count at offset 000h, SDMA through the 64-bit ADMA System
//! Address register, 128-bit ADMA2 descriptors with 26-bit lengths, Auto CMD Auto Select, ADMA3 (Command / Integrated Descriptors, the ST3 state
//! machine of Figure 1-14, the 4.20 CDEnd rule), the response error check and Sub Command Status. The V4 parts live in `sdhci4.rs`; the rules `SDX-H19 ..
//! SDX-H44` and their version history are in `docs/ref/sdx/README.md` and `rules.md`.
//!
//! The rules `SDX-H*` are checked inside the model (the register interface and the descriptor tables are visible to it): host rules on what the
//! driver wrote, controller rules on what the model itself did.

use crate::eng::*;
use crate::fault::HFault;
use crate::rules::Rule;
use crate::wire::*;
use periph::Violation;
use std::collections::{HashMap, VecDeque};

#[path = "sdhci4.rs"]
pub mod v4;
pub use v4::{A3Line, HOST_CTRL2, HcVer, ID_ADDR, Line4, cmd_desc, integrated_desc, line4_bytes};

pub const SDMA_ADDR: u32 = 0x00;
pub const BLK_SIZE: u32 = 0x04;
pub const BLK_COUNT: u32 = 0x06;
pub const ARG1: u32 = 0x08;
pub const XFER_MODE: u32 = 0x0C;
pub const COMMAND: u32 = 0x0E;
pub const RESPONSE: u32 = 0x10;
pub const BUF_PORT: u32 = 0x20;
pub const PRESENT: u32 = 0x24;
pub const HOST_CTRL1: u32 = 0x28;
pub const POWER: u32 = 0x29;
pub const CLOCK: u32 = 0x2C;
pub const TIMEOUT: u32 = 0x2E;
pub const SW_RESET: u32 = 0x2F;
pub const NINT: u32 = 0x30;
pub const EINT: u32 = 0x32;
pub const NINT_EN: u32 = 0x34;
pub const EINT_EN: u32 = 0x36;
pub const NINT_SIG: u32 = 0x38;
pub const EINT_SIG: u32 = 0x3A;
pub const CAPS: u32 = 0x40;
pub const AUTO_ERR: u32 = 0x3C;
pub const ADMA_ERR: u32 = 0x54;
pub const ADMA_ADDR: u32 = 0x58;
pub const VERSION: u32 = 0xFE;

pub const N_CMD_DONE: u16 = 1;
pub const N_XFER_DONE: u16 = 1 << 1;
pub const N_DMA: u16 = 1 << 3;
pub const N_BUF_WR: u16 = 1 << 4;
pub const N_BUF_RD: u16 = 1 << 5;
pub const N_ERR: u16 = 1 << 15;
pub const E_CMD_TIMEOUT: u16 = 1;
pub const E_DATA_CRC: u16 = 1 << 5;
pub const E_AUTO_CMD: u16 = 1 << 8;
pub const E_ADMA: u16 = 1 << 9;
/// Transfer Mode, Auto CMD Enable field (bits 3:2).
pub const AUTO_CMD12: u16 = 1 << 2;
pub const AUTO_CMD23: u16 = 2 << 2;

const PS_CMD_INH: u32 = 1;
const PS_DAT_INH: u32 = 2;
const PS_WR_ACT: u32 = 1 << 8;
const PS_BUF_WR: u32 = 1 << 10;
const PS_BUF_RD: u32 = 1 << 11;

/// Host memory of the model: sparse 4 KiB pages over a 64-bit address space (the Version 4 mode addresses 64 bits); unwritten bytes read 0.
#[derive(Default)]
pub struct Mem {
    pages: HashMap<u64, Vec<u8>>,
}

impl Mem {
    pub fn rd(&self, a: u64, n: usize) -> Vec<u8> {
        (0..n as u64).map(|i| self.pages.get(&((a.wrapping_add(i)) >> 12)).map_or(0, |p| p[(a.wrapping_add(i) & 0xfff) as usize])).collect()
    }
    pub fn wr(&mut self, a: u64, b: &[u8]) {
        for (i, &x) in b.iter().enumerate() {
            let ad = a.wrapping_add(i as u64);
            self.pages.entry(ad >> 12).or_insert_with(|| vec![0; 4096])[(ad & 0xfff) as usize] = x;
        }
    }
}

/// One ADMA2 descriptor line (8 bytes: attribute, length, address).
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub valid: bool,
    pub end: bool,
    pub int: bool,
    pub act: u8,
    pub len: u32,
    pub addr: u32,
}

pub fn line_bytes(l: &Line) -> [u8; 8] {
    let attr: u16 = u16::from(l.valid) | u16::from(l.end) << 1 | u16::from(l.int) << 2 | u16::from(l.act & 3) << 4;
    let len = if l.len >= 65536 { 0 } else { l.len as u16 };
    let mut b = [0u8; 8];
    b[0..2].copy_from_slice(&attr.to_le_bytes());
    b[2..4].copy_from_slice(&len.to_le_bytes());
    b[4..8].copy_from_slice(&l.addr.to_le_bytes());
    b
}

pub struct Sdhci {
    pub fault: HFault,
    pub mem: Mem,
    eng: Option<HostEng>,
    t: Ps,
    sdma: u32,
    bsz: u16,
    bcnt: u16,
    arg1: u32,
    tmode: u16,
    cmd: u16,
    resp: [u32; 4],
    ps: u32,
    hc1: u8,
    pwr: u8,
    clk: u16,
    tout: u8,
    nint: u16,
    eint: u16,
    nint_en: u16,
    eint_en: u16,
    nint_sig: u16,
    eint_sig: u16,
    adma_err: u8,
    adma_addr: u64,
    /// The ADMA System Address register when the last command started its ADMA2 transfer.
    adma_start: u64,
    /// The block count the selection rule of 1.15.1 gives for the command in progress.
    bc_exp: u32,
    /// Command Complete was already set when the command in progress was issued (a status bit the driver has not cleared).
    cc_at_issue: bool,
    ver: HcVer,
    hc2: u16,
    cap_a64: bool,
    cap_adma3: bool,
    id_addr: u64,
    a3: Option<v4::A3>,
    a3_pending_check: Option<(usize, u8, u32, u64)>,
    /// 4.10: Command Inhibit (CMD) is held by a response error status or a command not issued by an error (1.17.1).
    resp_hold: bool,
    not_issued: bool,
    reset_at: Option<Ps>,
    clk_ready_at: Option<Ps>,
    inflight: Option<(u16, bool)>,
    pio: VecDeque<Vec<u8>>,
    auto12_pending: bool,
    auto12_inflight: bool,
    /// Auto CMD23: the main command waits for the response of the CMD23 (the argument the register interface held, for the checks).
    auto23: Option<(Txn, u32)>,
    auto23_resp: Option<u32>,
    auto23_failed_at: Option<usize>,
    auto_err: u16,
    /// A PIO write in progress: block size, blocks still to be fed, bytes of the block in the buffer.
    pio_wr: Option<(usize, u32, Vec<u8>)>,
    wr_done_seen: u64,
    pio_wr_resp: bool,
    a23_main: Option<(usize, u8, u32)>,
    rng: Option<crate::seed::Rng>,
    pub v: Vec<Violation<Rule>>,
    fired: bool,
}

impl Sdhci {
    pub fn new(fault: HFault) -> Sdhci {
        Sdhci {
            fault,
            mem: Mem::default(),
            eng: None,
            t: 0,
            sdma: 0,
            bsz: 0,
            bcnt: 0,
            arg1: 0,
            tmode: 0,
            cmd: 0,
            resp: [0; 4],
            ps: 1 << 16,
            hc1: 0,
            pwr: 0,
            clk: 0,
            tout: 0,
            nint: 0,
            eint: 0,
            nint_en: 0,
            eint_en: 0,
            nint_sig: 0,
            eint_sig: 0,
            adma_err: 0,
            adma_addr: 0,
            adma_start: 0,
            bc_exp: 0,
            cc_at_issue: false,
            ver: HcVer::V300,
            hc2: 0,
            cap_a64: false,
            cap_adma3: false,
            id_addr: 0,
            a3: None,
            a3_pending_check: None,
            resp_hold: false,
            not_issued: false,
            reset_at: None,
            clk_ready_at: None,
            inflight: None,
            pio: VecDeque::new(),
            auto12_pending: false,
            auto12_inflight: false,
            auto23: None,
            auto23_resp: None,
            auto23_failed_at: None,
            auto_err: 0,
            pio_wr: None,
            wr_done_seen: 0,
            pio_wr_resp: false,
            a23_main: None,
            rng: None,
            v: Vec::new(),
            fired: false,
        }
    }

    fn viol(&mut self, rule: Rule, msg: String) {
        if !crate::mutation::rule_off(rule.id()) {
            self.v.push(Violation { rule, t: self.t, msg });
        }
    }

    fn hit(&mut self, f: HFault) -> bool {
        self.fault == f && !std::mem::replace(&mut self.fired, true)
    }

    /// Vary the idle edges before a command (NCC >= 8) and before write data (NWR >= 2) from `seed` (0: the fixed defaults).
    pub fn with_seed(mut self, seed: u64) -> Sdhci {
        self.rng = (seed != 0).then(|| crate::seed::Rng::new(seed));
        self
    }

    fn jit(&mut self, mut t: Txn) -> Txn {
        if let Some(g) = self.rng.as_mut() {
            t.gap = Some(g.range(8, 16) as u32);
            t.nwr = Some(g.range(2, 8) as u32);
        }
        t
    }

    /// The commands the controller put on the SD bus so far: (index, argument).
    pub fn sent(&self) -> Vec<(u8, u32)> {
        self.eng.as_ref().map(|e| e.sent.clone()).unwrap_or_default()
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The interrupt line: status & signal enable.
    pub fn irq(&self) -> bool {
        self.nint & self.nint_sig != 0 || self.eint & self.eint_sig != 0
    }

    fn set_nint(&mut self, b: u16) {
        if self.nint_en & b != 0 || b == N_ERR {
            self.nint |= b;
        }
    }

    fn set_eint(&mut self, b: u16) {
        // any error status ends ADMA3 (Figure 1-14: Power On or Reset or Error)
        self.a3 = None;
        if self.eint_en & b != 0 {
            self.eint |= b;
            self.nint |= N_ERR;
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ registers

    pub fn reg_read(&mut self, off: u32, size: u8) -> u32 {
        let word = |s: &Sdhci, o: u32| -> u32 {
            match o {
                SDMA_ADDR => s.sdma,
                BLK_SIZE => u32::from(s.bsz) | u32::from(s.bcnt) << 16,
                ARG1 => s.arg1,
                XFER_MODE => u32::from(s.tmode) | u32::from(s.cmd) << 16,
                0x10 => s.resp[0],
                0x14 => s.resp[1],
                0x18 => s.resp[2],
                0x1C => s.resp[3],
                PRESENT => s.ps,
                HOST_CTRL1 => u32::from(s.hc1) | u32::from(s.pwr) << 8,
                CLOCK => u32::from(s.clk) | u32::from(s.tout) << 16 | u32::from(s.reset_at.is_some()) << 24,
                NINT => u32::from(s.nint) | u32::from(s.eint) << 16,
                NINT_EN => u32::from(s.nint_en) | u32::from(s.eint_en) << 16,
                NINT_SIG => u32::from(s.nint_sig) | u32::from(s.eint_sig) << 16,
                AUTO_ERR => u32::from(s.auto_err) | u32::from(s.hc2) << 16,
                CAPS => 1 << 19 | 1 << 22 | 1 << 24 | 50 << 8 | s.caps_v4(),
                0x44 => u32::from(s.cap_adma3 && s.ver >= HcVer::V410) << 27,
                ADMA_ERR => u32::from(s.adma_err),
                ADMA_ADDR => s.adma_addr as u32,
                0x5C => (s.adma_addr >> 32) as u32,
                ID_ADDR => s.id_addr as u32,
                0x7C => (s.id_addr >> 32) as u32,
                0xFC => u32::from(s.ver.code()) << 16,
                _ => 0,
            }
        };
        if off == BUF_PORT {
            return self.buf_port_read();
        }
        let w = if off & !3 == PRESENT { self.present_state() } else { word(self, off & !3) };
        let sh = (off & 3) * 8;
        match size {
            1 => (w >> sh) & 0xff,
            2 => (w >> sh) & 0xffff,
            _ => w,
        }
    }

    fn buf_port_read(&mut self) -> u32 {
        let Some(b) = self.pio.front_mut() else { return 0 };
        let w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        b.drain(0..4);
        if b.is_empty() {
            self.pio.pop_front();
            if self.pio.is_empty() {
                self.ps &= !PS_BUF_RD;
                self.xfer_done();
            } else {
                self.set_nint(N_BUF_RD);
            }
        }
        w
    }

    /// A write to the Buffer Data Port (SDHC 3.00 1.7.1): the bytes accumulate up to the block size; the excess of the last write is ignored.
    fn buf_port_write(&mut self, v: u32, size: u8) {
        if self.ps & PS_BUF_WR == 0 || self.pio_wr.is_none() {
            self.viol(Rule::BufWrEnable, "Buffer Data Port written while Buffer Write Enable is 0".into());
            return;
        }
        let Some((bs, _, buf)) = self.pio_wr.as_mut() else { return };
        for b in v.to_le_bytes().iter().take(usize::from(size.clamp(1, 4))) {
            if buf.len() < *bs {
                buf.push(*b);
            }
        }
        if buf.len() < *bs {
            return;
        }
        let blk = std::mem::take(buf);
        if let Some(x) = self.pio_wr.as_mut() {
            x.1 -= 1;
        }
        // the buffer is full: Buffer Write Enable falls (the block goes to the card)
        if !self.hit(HFault::BufWrStays) {
            self.ps &= !PS_BUF_WR;
        }
        if self.ps & PS_BUF_WR != 0 {
            self.viol(Rule::BufWrFull, "Buffer Write Enable still 1 after a full block was written".into());
            self.ps &= !PS_BUF_WR;
        }
        if let Some(e) = self.eng.as_mut() {
            e.feed_block(blk);
        }
    }

    pub fn reg_write(&mut self, off: u32, size: u8, v: u32) {
        match (off, size) {
            (BUF_PORT, _) => self.buf_port_write(v, size),
            (SDMA_ADDR, _) => self.sdma = v,
            (BLK_SIZE, 2) => self.bsz = v as u16,
            (BLK_COUNT, 2) => self.bcnt = v as u16,
            (BLK_SIZE, _) => {
                self.bsz = v as u16;
                self.bcnt = (v >> 16) as u16;
            }
            (ARG1, _) => self.arg1 = v,
            (XFER_MODE, 2) => self.tmode = v as u16,
            (XFER_MODE, _) => {
                self.tmode = v as u16;
                self.command(((v >> 16) & 0xffff) as u16);
            }
            (COMMAND, 2) => self.command(v as u16),
            (HOST_CTRL1, 1) => {
                self.hc1 = v as u8;
                self.check_dma_select();
            }
            (HOST_CTRL2, 2) => self.write_hc2(v as u16),
            (AUTO_ERR, 4) => self.write_hc2((v >> 16) as u16),
            (POWER, 1) => self.pwr = v as u8,
            (CLOCK, 2) => self.set_clock(v as u16),
            (TIMEOUT, 1) => self.tout = v as u8,
            (SW_RESET, 1) => {
                if v & 1 != 0 {
                    *self = Sdhci { mem: std::mem::take(&mut self.mem), v: std::mem::take(&mut self.v), reset_at: Some(self.t), fault: self.fault, fired: self.fired, rng: self.rng.take(), ver: self.ver, cap_a64: self.cap_a64, cap_adma3: self.cap_adma3, ..Sdhci::new(self.fault) };
                } else if v & 6 != 0 {
                    self.reset_at = Some(self.t);
                    self.a3 = None;
                    if v & 2 != 0 {
                        self.reset_cmd_state();
                    }
                    self.pio.clear();
                    self.pio_wr = None;
                    self.auto23 = None;
                    self.ps &= !(PS_CMD_INH | PS_DAT_INH | PS_BUF_RD | PS_BUF_WR | PS_WR_ACT);
                    self.inflight = None;
                } 
            }
            (NINT, 2) => {
                // RW1C
                let before = self.nint;
                let clr = if self.fault == HFault::IntClearsOnZero && v == 0xffff && self.hit(HFault::IntClearsOnZero) { !v as u16 } else { v as u16 };
                self.nint &= !clr;
                if self.eint != 0 {
                    self.nint |= N_ERR;
                }
                let expect = (before & !(v as u16) & !N_ERR) | if self.eint != 0 { N_ERR } else { 0 };
                if self.nint != expect {
                    self.viol(Rule::HcIntClear, format!("Normal Interrupt Status {before:#06x} written {:#06x} reads {:#06x}", v as u16, self.nint));
                }
            }
            (EINT, 2) => {
                self.eint &= !(v as u16);
                if self.eint == 0 {
                    self.nint &= !N_ERR;
                }
            }
            (NINT_EN, 2) => self.nint_en = v as u16,
            (EINT_EN, 2) => self.eint_en = v as u16,
            (NINT_SIG, 2) => self.nint_sig = v as u16,
            (EINT_SIG, 2) => self.eint_sig = v as u16,
            (o, sz) if (ADMA_ADDR..ADMA_ADDR + 8).contains(&o) => {
                let sh = (o - ADMA_ADDR) * 8;
                for i in 0..u32::from(sz) {
                    if sh + 8 * i < 64 {
                        self.adma_addr = self.adma_addr & !(0xffu64 << (sh + 8 * i)) | u64::from((v >> (8 * i)) & 0xff) << (sh + 8 * i);
                    }
                }
            }
            (o, sz) if (ID_ADDR..ID_ADDR + 8).contains(&o) => self.write_id_addr(o, sz, v),
            (NINT, _) => {
                self.reg_write(NINT, 2, v & 0xffff);
                self.reg_write(EINT, 2, v >> 16);
            }
            (NINT_EN, _) => {
                self.nint_en = v as u16;
                self.eint_en = (v >> 16) as u16;
            }
            (NINT_SIG, _) => {
                self.nint_sig = v as u16;
                self.eint_sig = (v >> 16) as u16;
            }
            _ => {}
        }
    }

    fn set_clock(&mut self, v: u16) {
        let was_int = self.clk & 1 != 0;
        // Internal Clock Stable follows Internal Clock Enable after 20 us (defined here)
        if v & 1 != 0 && !was_int {
            self.clk_ready_at = Some(self.t + 20_000_000);
        }
        if v & 1 == 0 {
            self.clk_ready_at = None;
        }
        let stable = self.clk & 2;
        if v & 4 != 0 && self.clk & 4 == 0 && stable == 0 {
            self.viol(Rule::ClockStable, "SD Clock Enable set while Internal Clock Stable is 0".into());
        }
        self.clk = (v & !2) | stable;
        if v & 4 != 0 && self.eng.is_none() {
            let mut e = HostEng::new(HostCfg::new(20_000));
            e.cfg.ncc = 8;
            self.eng = Some(e);
        }
        if v & 4 == 0 {
            self.eng = None;
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ commands

    /// Walk a descriptor table; returns the lines (bounded) and the total Tran length. Checks SDX-H3 / SDX-H4 when `check` is set.
    fn walk(&mut self, check: bool) -> (Vec<Line>, u32, bool) {
        let mut a = self.adma_addr as u32;
        let mut lines = Vec::new();
        let mut total = 0u32;
        let mut invalid = false;
        for _ in 0..256 {
            let b = self.mem.rd(u64::from(a), 8);
            let attr = u16::from_le_bytes([b[0], b[1]]);
            let len = u32::from(u16::from_le_bytes([b[2], b[3]]));
            let l = Line { valid: attr & 1 != 0, end: attr & 2 != 0, int: attr & 4 != 0, act: ((attr >> 4) & 3) as u8, len: if len == 0 { 65536 } else { len }, addr: u32::from_le_bytes([b[4], b[5], b[6], b[7]]) };
            lines.push(l);
            if !l.valid {
                invalid = true;
                break;
            }
            match l.act {
                2 => {
                    total += l.len;
                    if check && l.addr & 3 != 0 {
                        self.viol(Rule::AdmaAlign, format!("Tran line address {:#x} is not 32-bit aligned", l.addr));
                    }
                }
                3 => {
                    if check && l.addr & 3 != 0 {
                        self.viol(Rule::AdmaAlign, format!("Link line address {:#x} is not 32-bit aligned", l.addr));
                    }
                    a = l.addr;
                    if l.end {
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            if l.end {
                break;
            }
            a += 8;
        }
        (lines, total, invalid)
    }

    fn command(&mut self, cmd: u16) {
        if self.ps & PS_CMD_INH != 0 || self.resp_hold {
            self.viol(Rule::CmdInhibit, "Command register written while Command Inhibit (CMD) is set".into());
            return;
        }
        if self.ver >= HcVer::V410 && self.eint & (E_ADMA | E_DATA_CRC | 0x10 | 0x40) != 0 {
            // 4.10 (1.17.1, 1.17.2): the command is not issued while a data transfer error is pending; Command Inhibit (CMD) is held until Software Reset For CMD Line
            self.not_issued = true;
            self.resp_hold = true;
            self.cmd = cmd;
            return;
        }
        self.cmd = cmd;
        self.auto23_failed_at = None;
        let (idx, rtype, data) = (((cmd >> 8) & 0x3f) as u8, cmd & 3, cmd & 0x20 != 0);
        let kind = match rtype {
            0 => RespKind::None,
            1 => RespKind::R2,
            3 => RespKind::R1b,
            _ => {
                if idx == 41 { RespKind::R3 } else if idx == 8 { RespKind::R7 } else if idx == 3 { RespKind::R6 } else { RespKind::R1 }
            }
        };
        let t0 = Txn::new(idx, self.arg1, kind);
        let mut t = self.jit(t0);
        let bs = usize::from(self.bsz & 0xfff);
        // Block Size 0 is "no data transfer" (2.2.2 Table 2-5)
        let data = data && bs > 0;
        let bce = self.tmode & 2 != 0;
        let read = self.tmode & 0x10 != 0;
        let dma = self.tmode & 1 != 0;
        let adma = dma && self.dma_sel() >= 2;
        let mut auto = (self.tmode >> 2) & 3;
        if auto != 0 {
            self.auto_err = 0;
        }
        if auto == 3 {
            if self.ver >= HcVer::V410 {
                // Auto CMD Auto Select (2.2.5 Auto CMD Enable (3)): CMD23 Enable = 1 selects Auto CMD23, 0 Auto CMD12
                let want = if self.hc2 & (1 << 11) != 0 { 2 } else { 1 };
                auto = if self.hit(HFault::AutoSelectInverted) { 3 - want } else { want };
                if auto != want {
                    self.viol(Rule::AutoSelect, format!("Auto CMD Auto Select with CMD23 Enable = {} issued Auto CMD{}", self.hc2 >> 11 & 1, if auto == 2 { 23 } else { 12 }));
                }
            } else {
                if self.ver >= HcVer::V400 {
                    // 4.00 defines no Auto CMD Auto Select: the field is reserved there as in 3.00
                }
                self.viol(Rule::AutoCmdRsvd, "Auto CMD Enable = 11b (reserved before Version 4.10)".into());
            }
        }
        if auto == 2 && (!matches!(idx, 18 | 25) || (dma && !adma && !self.v4_on())) {
            self.viol(Rule::Auto23Use, format!("Auto CMD23 Enable with CMD{idx}{}", if dma && !adma { " and SDMA" } else { "" }));
        }
        if self.ver >= HcVer::V400 && self.ver < HcVer::V410 && ((self.tmode >> 2) & 3 == 3 || (self.hc2 & (1 << 10)) != 0 && false) {
            // a 4.10 field on a 4.00 controller is SDX-H21 (checked at the Host Control 2 write for the register bits)
        }
        self.adma_start = self.adma_addr;
        self.cc_at_issue = self.nint & N_CMD_DONE != 0;
        let mut bc: u32 = if bce { self.block_count() } else { 1 };
        self.ps |= PS_CMD_INH;
        if data || kind == RespKind::R1b {
            self.ps |= PS_DAT_INH;
        }
        self.pio_wr = None;
        self.pio_wr_resp = false;
        if data {
            if adma {
                let (_, total, invalid, _) = self.walk_any(true);
                // the count the host programmed (the register the selection rule of 1.15.1 names), not the one a faulty controller used
                let want = u64::from(if bce { self.bc_exp } else { bc });
                if !invalid && bce && total != bs as u64 * want {
                    self.viol(Rule::AdmaLen, format!("descriptor table moves {total} bytes, block size x count is {}", bs as u64 * want));
                }
                // Table 1-14: without Block Count Enable the descriptor table gives the length
                if !bce && !invalid && bs > 0 {
                    bc = ((total / bs as u64) as u32).max(1);
                }
            } else if !bce && auto == 2 {
                // Auto CMD23 without ADMA: the block count is limited by the 16-bit Block Count register (SDHC 3.00 2.2.1 (2))
                bc = self.sdma.clamp(1, 0xffff);
            }
            bc = bc.max(1);
            if read {
                t.data = Dd::Rd { len: bs, blocks: bc };
            } else if !dma {
                // PIO write: the blocks arrive through the Buffer Data Port after Command Complete
                t.data = Dd::WrPio { blocks: bc };
                self.pio_wr = Some((bs, bc, Vec::new()));
            } else {
                // gather the write data: SDMA from the system address, ADMA2 through the table
                let mut buf: Vec<u8> = Vec::new();
                if adma {
                    let (lines, _, _, next) = self.walk_any(false);
                    for l in lines.iter().filter(|l| l.valid && l.act == v4::ACT_TRAN) {
                        buf.extend(self.mem.rd(l.addr, l.len as usize));
                    }
                    if self.v4_on() {
                        self.adma_addr = next;
                    }
                } else {
                    let sb = self.sdma_base();
                    buf = self.mem.rd(sb, bs * bc as usize);
                }
                buf.resize(bs * bc as usize, 0);
                t.data = Dd::Wr { blocks: buf.chunks(bs).map(<[u8]>::to_vec).collect(), bad_crc: vec![] };
            }
        }
        self.inflight = Some((cmd, data));
        self.auto12_pending = data && auto == 1 && bc > 1;
        // SDX-H34: with Host Version 4 Enable = 1 Auto CMD12 follows the 16-bit or the 32-bit Block Count (the fault: the 16-bit register only)
        if self.v4_on() && self.auto12_pending && u32::from(self.bcnt) <= 1 && self.hit(HFault::V4Auto12Count16) {
            self.viol(Rule::V4Auto12, format!("Auto CMD12 not issued for a transfer of {bc} blocks (the 32-bit Block Count)"));
            self.auto12_pending = false;
        }
        self.auto23_resp = None;
        self.a23_main = None;
        let a23_arg = if auto == 2 && self.hit(HFault::Auto23ArgBit) { self.sdma | 0x8000_0000 } else { self.sdma };
        let t23 = self.jit(Txn::new(23, a23_arg, RespKind::R1));
        if let Some(e) = self.eng.as_mut() {
            e.cfg.wide = self.hc1 & 2 != 0;
            if auto == 2 {
                self.auto23 = Some((t, self.sdma));
                e.submit(t23);
            } else {
                e.submit(t);
            }
        } else {
            // no SD clock: the command times out
            self.finish_cmd(None);
        }
    }

    /// The data of a DMA transfer is moved: Transfer Complete now, or after the Auto CMD12 (Present State keeps the inhibits until then).
    fn xfer_done(&mut self) {
        if self.auto12_pending {
            self.auto12_pending = false;
            self.auto12_inflight = true;
            self.ps |= PS_CMD_INH | PS_DAT_INH;
            let t12 = self.jit(Txn::new(12, 0, RespKind::R1b));
            if let Some(e) = self.eng.as_mut() {
                e.submit(t12);
            }
            return;
        }
        self.ps &= !PS_DAT_INH;
        self.inflight = None;
        if self.a3.is_some() {
            // ADMA3: one descriptor pair is done (Table 1-15: Transfer Complete only at ST3_STOP)
            self.a3_pair_done();
        } else {
            self.set_nint(N_XFER_DONE);
        }
    }

    /// Auto CMD Error Status bits (SDHC 3.00 2.2.23) of the response of an automatic command: timeout (D01), CRC (D02), index (D04).
    fn auto_err_bits(d: &Done, idx: u8) -> u16 {
        if d.timeout.is_some() {
            2
        } else if !d.crc_ok {
            4
        } else if d.resp_idx != idx {
            0x10
        } else {
            0
        }
    }

    /// The response of the CMD23 of an Auto CMD23 (SDHC 3.00 2.2.5 Auto CMD Enable (2), 2.2.7 Table 2-12, 2.2.9 Command Inhibit (CMD), 2.2.23).
    fn auto23_done(&mut self, d: Done) {
        let Some((main, arg2)) = self.auto23.take() else { return };
        let sent_len = self.eng.as_ref().map_or(0, |e| e.sent.len());
        let last = self.eng.as_ref().and_then(|e| e.sent.last().copied());
        if last != Some((23, arg2)) {
            self.viol(Rule::Auto23Arg, format!("CMD23 sent as {last:x?}, Argument 2 holds {arg2:#x}"));
        }
        let bits = Self::auto_err_bits(&d, 23);
        if bits != 0 {
            if !self.hit(HFault::Auto23ErrUnflagged) {
                self.auto_err = bits;
                self.set_eint(E_AUTO_CMD);
            }
            if self.auto_err != bits || self.eint & E_AUTO_CMD == 0 {
                self.viol(Rule::Auto23Err, format!("CMD23 response error {bits:#x}: Auto CMD Error Status {:#x}, Error Interrupt Status {:#x}", self.auto_err, self.eint));
            }
            self.ps &= !(PS_CMD_INH | PS_DAT_INH);
            self.inflight = None;
            self.pio_wr = None;
            self.auto23_failed_at = Some(sent_len);
            if self.fault == HFault::Auto23ErrIssues
                && self.hit(HFault::Auto23ErrIssues)
                && let Some(e) = self.eng.as_mut()
            {
                e.submit(main);
            }
            return;
        }
        if !self.hit(HFault::Auto23RespLost) {
            self.resp[3] = d.arg;
        }
        self.auto23_resp = Some(d.arg);
        if self.hit(HFault::Auto23InhibitEarly) {
            self.ps &= !PS_CMD_INH;
        }
        if self.ps & PS_CMD_INH == 0 || (self.nint & N_CMD_DONE != 0 && !self.cc_at_issue) {
            self.viol(Rule::Auto23Inhibit, "the response of CMD23 cleared Command Inhibit (CMD) or set Command Complete".into());
            self.ps |= PS_CMD_INH;
        }
        self.a23_main = Some((sent_len, main.idx, main.arg));
        if let Some(e) = self.eng.as_mut() {
            e.submit(main);
        }
    }

    /// The response part of a command: errors, the response register, Command Inhibit (CMD) and Command Complete. `None`: the command failed.
    fn cmd_complete(&mut self, d: Option<Done>) -> Option<Done> {
        let (cmd, _) = self.inflight?;
        if let Some(dd) = d.as_ref()
            && dd.got_resp
            && dd.timeout.is_some()
            && cmd & 3 != 1
            && self.ver >= HcVer::V400
            && self.tmode & 0x80 != 0
        {
            // the response arrived and the data phase failed after it (a command refused by the card): the response error check sees the response first
            self.resp[0] = dd.arg;
            let arg = dd.arg;
            if self.resp_check(arg) {
                self.ps &= !(PS_CMD_INH | PS_DAT_INH);
                self.inflight = None;
                self.pio_wr = None;
                return None;
            }
        }
        let Some(d) = d.filter(|d| d.timeout.is_none()) else {
            self.set_eint(E_CMD_TIMEOUT);
            self.ps &= !(PS_CMD_INH | PS_DAT_INH);
            self.inflight = None;
            self.pio_wr = None;
            return None;
        };
        if cmd & 3 == 1 {
            // R2: the response register holds bits 127:8 of the register in REP[119:0]; REP[127:120] is preserved
            let r = d.r2 >> 8;
            self.resp = [r as u32, (r >> 32) as u32, (r >> 64) as u32, (self.resp[3] & 0xff00_0000) | ((r >> 96) as u32 & 0x00ff_ffff)];
        } else {
            // the other responses leave the rest of the register alone (SDHC 3.00 2.2.7)
            self.resp[0] = d.arg;
        }
        if self.fault != HFault::InhibitStuck {
            self.ps &= !PS_CMD_INH;
        }
        if cmd & 3 != 1 && self.resp_check(d.arg) {
            self.ps &= !PS_DAT_INH;
            self.inflight = None;
            self.pio_wr = None;
            return None;
        }
        // 2.2.5 bit 8: Response Interrupt Disable = 1 disables Command Complete (a field of Version 4.00 and later)
        let dis = self.ver >= HcVer::V400 && self.tmode & 0x100 != 0;
        let was_set = self.nint & N_CMD_DONE != 0;
        if !dis || self.hit(HFault::RespIntNotDisabled) {
            self.set_nint(N_CMD_DONE);
        }
        if dis && !was_set && self.nint & N_CMD_DONE != 0 {
            self.viol(Rule::RespIntDis, "Command Complete set although Response Interrupt Disable = 1".into());
            self.nint &= !N_CMD_DONE;
        }
        if self.ps & PS_CMD_INH != 0 {
            self.viol(Rule::InhibitClear, "Command Inhibit (CMD) still 1 at Command Complete".into());
            self.ps &= !PS_CMD_INH;
        }
        Some(d)
    }

    fn finish_cmd(&mut self, d: Option<Done>) {
        let Some((cmd, data)) = self.inflight else { return };
        let Some(d) = self.cmd_complete(d) else { return };
        if let Some(a) = self.auto23_resp.take() {
            if self.resp[3] != a || self.resp[0] != d.arg {
                self.viol(Rule::AutoRespReg, format!("REP[127:96] = {:#x} (CMD23 response {a:#x}), REP[31:0] = {:#x} (response {:#x})", self.resp[3], self.resp[0], d.arg));
            }
            let sent = self.eng.as_ref().map(|e| e.sent.clone()).unwrap_or_default();
            if let Some((n, i, ar)) = self.a23_main.take()
                && sent.get(n) != Some(&(i, ar))
            {
                self.viol(Rule::Auto23Arg, format!("the command after CMD23 was {:x?}, the Command register held CMD{i} {ar:#x}", sent.get(n)));
            }
        }
        if !data {
            self.ps &= !PS_DAT_INH;
            self.inflight = None;
            if self.a3.is_some() {
                self.a3_pair_done();
            } else if cmd & 3 == 3 {
                self.set_nint(N_XFER_DONE);
            }
            return;
        }
        let read = self.tmode & 0x10 != 0;
        let adma = self.tmode & 1 != 0 && self.dma_sel() >= 2;
        if !read {
            if d.crc_status.iter().any(|&s| s != 2) {
                // the CRC status token of a block was not "accepted" (010b)
                self.set_eint(E_DATA_CRC);
                self.ps &= !PS_DAT_INH;
                self.inflight = None;
                return;
            }
            if self.tmode & 1 != 0 {
                self.xfer_done();
            }
            return;
        }
        if d.blocks.is_empty() || !d.blocks_crc_ok {
            self.set_eint(E_DATA_CRC);
            self.ps &= !PS_DAT_INH;
            self.inflight = None;
            return;
        }
        if self.tmode & 1 == 0 {
            // PIO: a block at a time through the Buffer Data Port
            self.pio = d.blocks.into_iter().collect();
            self.ps |= PS_BUF_RD;
            self.set_nint(N_BUF_RD);
        } else if adma {
            let (lines, _, invalid, next) = self.walk_any(false);
            let mut data: VecDeque<u8> = d.blocks.concat().into();
            let ignore = self.fault == HFault::AdmaIgnoresValid;
            if self.v4_on() {
                self.adma_addr = next;
            }
            for l in &lines {
                if !l.valid && !ignore {
                    break;
                }
                if l.act == v4::ACT_TRAN {
                    let n = (l.len as usize).min(data.len());
                    let chunk: Vec<u8> = data.drain(..n).collect();
                    self.mem.wr(l.addr, &chunk);
                }
            }
            if invalid && !ignore {
                self.adma_err = 1;
                self.set_eint(E_ADMA);
                self.auto12_pending = false;
                self.ps &= !PS_DAT_INH;
                self.inflight = None;
            } else {
                if invalid {
                    self.viol(Rule::AdmaValid, "a descriptor line with Valid = 0 did not raise the ADMA Error interrupt".into());
                }
                self.xfer_done();
            }
        } else {
            let all = d.blocks.concat();
            let a = self.sdma_base();
            self.mem.wr(a, &all);
            if self.v4_on() {
                self.adma_addr = a + all.len() as u64;
            } else {
                self.sdma = (a + all.len() as u64) as u32;
            }
            self.xfer_done();
        }
    }

    /// The last block of a PIO write is through its busy period: Transfer Complete (SDHC 3.00 2.2.9 Buffer Write Enable: neither Buffer Write
    /// Enable nor Buffer Write Ready after the last block).
    fn pio_write_done(&mut self, d: &Done) {
        self.pio_wr = None;
        self.pio_wr_resp = false;
        if self.hit(HFault::BwrAfterLast) {
            self.set_nint(N_BUF_WR);
            self.ps |= PS_BUF_WR;
        }
        if self.nint & N_BUF_WR != 0 || self.ps & PS_BUF_WR != 0 {
            self.viol(Rule::BufWrReady, "Buffer Write Enable / Buffer Write Ready set after the last block was written".into());
            self.nint &= !N_BUF_WR;
            self.ps &= !PS_BUF_WR;
        }
        self.ps &= !PS_WR_ACT;
        if d.crc_status.iter().any(|&s| s != 2) {
            self.set_eint(E_DATA_CRC);
            self.ps &= !PS_DAT_INH;
            self.inflight = None;
            self.auto12_pending = false;
            return;
        }
        self.xfer_done();
    }

    /// Time driven evaluation: the SD bus engine, the reset and clock timers.
    pub fn eval(&mut self, t: Ps, bus: &Bus) -> (bool, Drive) {
        self.t = t;
        if let Some(r) = self.reset_at {
            let dt = t.saturating_sub(r);
            if self.fault != HFault::ResetStuck && dt >= 2_000_000 {
                self.reset_at = None;
            } else if dt > crate::mutation::lim("reset_ps", 10_000_000) {
                self.viol(Rule::ResetSelf, "Software Reset bit still set 10 us after the write".into());
                self.reset_at = None;
            }
        }
        if self.clk_ready_at.is_some_and(|c| t >= c) {
            self.clk |= 2;
            self.clk_ready_at = None;
        }
        let Some(e) = self.eng.as_mut() else { return (false, Drive { cmd: true, cmd_oe: false, dat: 0xf, dat_oe: 0 }) };
        e.cfg.resp_timeout = crate::mutation::lim("hc_auto_to", 64) as u32;
        let r = e.eval(t, bus);
        let evt = e.resp_evt.pop_front();
        let done = e.done.pop_front();
        let wr_done = e.wr_blocks_done;
        let sent_len = e.sent.len();
        self.a3_check_issue();
        if self.a3.as_ref().is_some_and(|a| a.deferred) {
            self.a3_advance();
        }
        if let Some(n) = self.auto23_failed_at
            && sent_len > n
        {
            self.viol(Rule::Auto23Issue, "a command was issued after the response error of CMD23".into());
            self.auto23_failed_at = None;
        }
        if let Some(d) = evt
            && self.cmd_complete(Some(d)).is_some()
        {
            // a PIO write: the response is in, the first block can be written
            self.pio_wr_resp = true;
            self.ps |= PS_BUF_WR | PS_WR_ACT;
            self.set_nint(N_BUF_WR);
        }
        if wr_done > self.wr_done_seen {
            self.wr_done_seen = wr_done;
            if self.pio_wr.as_ref().is_some_and(|p| p.1 > 0) {
                self.ps |= PS_BUF_WR;
                self.set_nint(N_BUF_WR);
            }
        }
        if let Some(d) = done {
            if self.auto12_inflight && d.idx == 12 {
                self.auto12_inflight = false;
                self.ps &= !(PS_CMD_INH | PS_DAT_INH);
                let bits = Self::auto_err_bits(&d, 12);
                if bits != 0 {
                    self.auto_err = bits;
                    self.set_eint(E_AUTO_CMD);
                } else {
                    self.resp[3] = d.arg;
                    if self.a3.is_some() {
                        self.inflight = None;
                        self.a3_pair_done();
                    } else {
                        self.set_nint(N_XFER_DONE);
                    }
                }
                self.inflight = None;
            } else if self.auto23.is_some() && d.idx == 23 {
                self.auto23_done(d);
            } else if self.pio_wr_resp {
                self.pio_write_done(&d);
            } else {
                self.finish_cmd(Some(d));
            }
        }
        r
    }
}

// ------------------------------------------------------------------------------------------------------------------ driver

/// What the driver program can do.
pub trait RegIf {
    fn wr(&mut self, off: u32, size: u8, v: u32);
    fn rd(&mut self, off: u32, size: u8) -> u32;
    fn mem_wr(&mut self, a: u64, b: &[u8]);
    fn mem_rd(&mut self, a: u64, n: usize) -> Vec<u8>;
    /// Wait (the SD clock keeps running) for `ps`.
    fn wait(&mut self, ps: Ps);
}

pub struct Driver<'a> {
    pub r: &'a mut dyn RegIf,
    pub errs: Vec<String>,
    f: HFault,
    fired: bool,
    pub rca: u32,
    rng: Option<crate::seed::Rng>,
    /// SDCLK Frequency Select of the identification phase (1: the same rate throughout; 32 gives 390 kHz from a 25 MHz base clock, below the 400 kHz limit).
    id_n: u32,
    /// Microseconds the driver waits between Buffer Write Ready and the first word of every block of a PIO write (a slow driver: the RTL bench shows what that does).
    wr_pause_us: u64,
    /// The controller version the Version 4 program runs for.
    ver_hint: HcVer,
}

const US: Ps = 1_000_000;

impl<'a> Driver<'a> {
    pub fn new(r: &'a mut dyn RegIf, f: HFault) -> Driver<'a> {
        Driver { r, errs: Vec::new(), f, fired: false, rca: 0, rng: None, id_n: 1, wr_pause_us: 0, ver_hint: HcVer::V300 }
    }

    /// Identify the card at SDCLK Frequency Select `n` (a real controller: the SD clock stays at or below 400 kHz until the card is identified, PD 4.2.1), then switch to the transfer rate.
    pub fn with_id_clock(mut self, n: u32) -> Driver<'a> {
        self.id_n = n.max(1);
        self
    }

    /// Wait `us` microseconds after Buffer Write Ready before the first word of a block of a PIO write.
    pub fn with_write_pause(mut self, us: u64) -> Driver<'a> {
        self.wr_pause_us = us;
        self
    }

    /// Pace the driver from `seed` (0: the fixed polling).
    pub fn with_seed(mut self, seed: u64) -> Driver<'a> {
        self.rng = (seed != 0).then(|| crate::seed::Rng::new(seed ^ 0x5eed));
        self
    }

    /// A random pause between driver steps (a seeded driver only).
    fn pace(&mut self) {
        if let Some(g) = self.rng.as_mut() {
            let us = g.below(30);
            self.r.wait(us * US);
        }
    }

    fn fault(&mut self, f: HFault) -> bool {
        self.f == f && !std::mem::replace(&mut self.fired, true)
    }

    fn check(&mut self, ok: bool, m: &str) {
        if !ok {
            self.errs.push(m.to_string());
        }
    }

    fn poll(&mut self, off: u32, size: u8, mask: u32, want: u32, max_us: u64) -> bool {
        for _ in 0..max_us {
            if self.r.rd(off, size) & mask == want {
                return true;
            }
            self.r.wait(US);
        }
        false
    }

    /// Wait for a normal interrupt status bit (or an error), clear it; returns the bits seen.
    pub fn wait_nint(&mut self, bit: u16, max_us: u64) -> u16 {
        for _ in 0..max_us {
            let s = self.r.rd(NINT, 2) as u16;
            if s & (bit | N_ERR) != 0 {
                self.r.wr(NINT, 2, u32::from(s & bit));
                return s;
            }
            self.r.wait(US);
        }
        0
    }

    pub fn cmd(&mut self, idx: u8, arg: u32, rtype: u16, extra: u16) -> u32 {
        self.pace();
        self.poll(PRESENT, 4, PS_CMD_INH, 0, 2000);
        if extra & 0x20 == 0 {
            // the Auto CMD Enable field is 00b for a command without data (SDHC 3.00 2.2.5)
            self.r.wr(XFER_MODE, 2, 0);
        }
        self.r.wr(ARG1, 4, arg);
        let c = u16::from(idx) << 8 | rtype | extra;
        self.r.wr(COMMAND, 2, u32::from(c));
        if self.fault(HFault::CmdWhileInhibit) {
            // a second command written at once, while the first one is in progress
            self.r.wr(COMMAND, 2, u32::from(c));
        }
        let s = self.wait_nint(N_CMD_DONE, 2000);
        self.check(s & N_CMD_DONE != 0, &format!("CMD{idx} never completed"));
        self.r.rd(RESPONSE, 4)
    }

    fn acmd(&mut self, idx: u8, arg: u32, rtype: u16, extra: u16) -> u32 {
        self.cmd(55, self.rca << 16, 2, 0);
        self.cmd(idx, arg, rtype, extra)
    }

    fn adma_table(&mut self, base: u32, lines: &[Line]) {
        let mut v = Vec::new();
        for l in lines {
            v.extend_from_slice(&line_bytes(l));
        }
        self.r.mem_wr(u64::from(base), &v);
    }

    /// Reset, power, clock, and the card initialisation through the command path (CMD0, CMD8, ACMD41, CMD2, CMD3, CMD7, CMD16); returns the RCA.
    pub fn init(&mut self) -> u32 {
        // reset, power, clock
        self.r.wr(SW_RESET, 1, 1);
        {
            let ok = self.poll(SW_RESET, 1, 1, 0, 100);
            self.check(ok, "software reset never completed");
        }
        self.r.wr(POWER, 1, 0x0f);
        self.r.wr(CLOCK, 2, self.id_n << 8 | 0x01);
        if self.fault(HFault::ClockEarly) {
            self.r.wr(CLOCK, 2, self.id_n << 8 | 0x05);
        } else {
            {
            let ok = self.poll(CLOCK, 2, 2, 2, 1000);
            self.check(ok, "internal clock never stable");
        }
            self.r.wr(CLOCK, 2, self.id_n << 8 | 0x05);
        }
        // at least 74 clocks before the first command (PD 4.2.1): 250 us is 97 clocks at 390 kHz
        self.r.wait(if self.id_n > 1 { 250 * US } else { 5 * US });
        self.r.wr(NINT_EN, 4, 0xffff_ffff);
        self.r.wr(NINT_SIG, 4, 0);
        // initialisation of the card through the command path
        self.cmd(0, 0, 0, 0);
        let r = self.cmd(8, 0x1aa, 2, 0);
        self.check(r & 0xfff == 0x1aa, "CMD8 echo");
        let mut ready = false;
        for _ in 0..16 {
            let o = self.acmd(41, 0x40ff_8000, 2, 0);
            if o >> 31 != 0 {
                ready = true;
                break;
            }
        }
        self.check(ready, "ACMD41 never completed");
        self.cmd(2, 0, 1, 0);
        let r = self.cmd(3, 0, 2, 0);
        self.rca = r >> 16;
        if self.id_n > 1 {
            // the host reads the CSD (card identification ends there: the base protocol checker holds the clock to 400 kHz until then, SD-T6)
            let c = self.cmd(9, self.rca << 16, 1, 0);
            let _ = c;
        }
        self.cmd(7, self.rca << 16, 3, 0);
        self.wait_nint(N_XFER_DONE, 2000);
        if self.id_n > 1 {
            // the card is selected (transfer state): change the divider to the transfer rate (SDHC 3.00 3.2.1: SD Clock Enable off, SDCLK Frequency Select, on)
            self.r.wr(CLOCK, 2, 0x0001 | self.id_n << 8);
            self.r.wait(10 * US);
            self.r.wr(CLOCK, 2, 0x0101);
            self.r.wr(CLOCK, 2, 0x0105);
            self.r.wait(10 * US);
        }
        self.cmd(16, 512, 2, 0);
        self.rca
    }

    /// Wait for room for the next block: the Buffer Write Ready interrupt, or Buffer Write Enable in Present State (SDHC 3.00 2.2.9 bit 10, 1.7.1 (3)). A controller
    /// with more than one block of buffer keeps Buffer Write Enable set between blocks and raises Buffer Write Ready once (nbdd0121/sdhci, docs/ref/oss-sdhci-nbdd.md).
    fn wait_buf_wr(&mut self, max_us: u64) -> bool {
        for _ in 0..max_us {
            let s = self.r.rd(NINT, 2) as u16;
            if s & N_BUF_WR != 0 {
                self.r.wr(NINT, 2, u32::from(N_BUF_WR));
                return true;
            }
            if s & N_ERR != 0 {
                return false;
            }
            if self.r.rd(PRESENT, 4) & PS_BUF_WR != 0 {
                return true;
            }
            self.r.wait(US);
        }
        false
    }

    /// One PIO write of `data` (a whole number of 512-byte blocks): `idx` (CMD24 / CMD25) at block `blk`, Transfer Mode `mode` (no DMA).
    fn pio_write(&mut self, idx: u8, blk: u32, mode: u16, data: &[u8]) {
        let n = data.len() / 512;
        self.r.wr(BLK_SIZE, 4, 512 | (n as u32) << 16);
        self.r.wr(XFER_MODE, 2, u32::from(mode));
        self.cmd(idx, blk, 2, 0x20);
        for b in 0..n {
            let ok = self.wait_buf_wr(8000);
            self.check(ok, &format!("CMD{idx} block {b}: Buffer Write Ready never set"));
            self.pace();
            if self.wr_pause_us > 0 {
                self.r.wait(self.wr_pause_us * US);
            }
            for w in 0..128usize {
                let o = b * 512 + w * 4;
                self.r.wr(BUF_PORT, 4, u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]));
            }
        }
        let ok = self.wait_nint(N_XFER_DONE, 20000) & N_XFER_DONE != 0;
        self.check(ok, &format!("CMD{idx}: Transfer Complete never set after the PIO write"));
        let e = self.r.rd(EINT, 2);
        self.check(e == 0, &format!("CMD{idx}: Error Interrupt Status {e:#06x} after the PIO write"));
        self.r.wr(EINT, 2, e);
    }

    /// One PIO read of `n` blocks: `idx` (CMD17 / CMD18) at block `blk`, Transfer Mode `mode`.
    fn pio_read(&mut self, idx: u8, blk: u32, mode: u16, n: usize) -> Vec<u8> {
        self.r.wr(BLK_SIZE, 4, 512 | (n as u32) << 16);
        self.r.wr(XFER_MODE, 2, u32::from(mode));
        self.cmd(idx, blk, 2, 0x20);
        let mut out = Vec::new();
        for b in 0..n {
            let s = self.wait_nint(N_BUF_RD, 8000);
            self.check(s & N_BUF_RD != 0, &format!("CMD{idx} block {b}: Buffer Read Ready never set"));
            self.pace();
            for _ in 0..128 {
                out.extend_from_slice(&self.r.rd(BUF_PORT, 4).to_le_bytes());
            }
        }
        let ok = self.wait_nint(N_XFER_DONE, 20000) & N_XFER_DONE != 0;
        self.check(ok, &format!("CMD{idx}: Transfer Complete never set after the PIO read"));
        let e = self.r.rd(EINT, 2);
        self.check(e == 0, &format!("CMD{idx}: Error Interrupt Status {e:#06x} after the PIO read"));
        self.r.wr(EINT, 2, e);
        out
    }

    /// A short PIO program (one block written by CMD24 and read back by CMD17): a debugging aid of the RTL bench.
    pub fn run_pio_single(&mut self) -> Vec<String> {
        self.init();
        self.acmd(6, 2, 2, 0);
        self.r.wr(HOST_CTRL1, 1, 0x02);
        let d1: Vec<u8> = (0..512u32).map(|i| (i * 13 + 5) as u8).collect();
        self.pio_write(24, 0x30, 0x0000, &d1);
        let r1 = self.pio_read(17, 0x30, 0x0010, 1);
        self.check(r1 == d1, "CMD24 / CMD17 read-back");
        std::mem::take(&mut self.errs)
    }

    /// The PIO-only program of a controller without DMA (the open RTL of `tools/oss/sdhci_nbdd.sh`, and the model as its reference): card
    /// initialisation, 4-bit bus, PIO writes of one block (CMD24), three blocks with Auto CMD12 (CMD25), two blocks with a CMD23 before (CMD25), each
    /// read back by PIO (CMD17, CMD18 with Auto CMD12, CMD23 + CMD18) and compared.
    pub fn run_pio(&mut self) -> Vec<String> {
        self.init();
        self.acmd(6, 2, 2, 0);
        self.r.wr(HOST_CTRL1, 1, 0x02);
        let pat = |k: u32, n: usize| -> Vec<u8> { (0..n as u32).map(|i| i.wrapping_mul(k).wrapping_add(i >> 3 ^ k) as u8).collect() };
        let d1 = pat(13, 512);
        let d3 = pat(29, 3 * 512);
        let d2 = pat(53, 2 * 512);
        self.pio_write(24, 0x30, 0x0000, &d1);
        self.pio_write(25, 0x38, AUTO_CMD12 | 0x22, &d3);
        self.cmd(23, 2, 2, 0);
        self.pio_write(25, 0x48, 0x22, &d2);
        let r1 = self.pio_read(17, 0x30, 0x0010, 1);
        self.check(r1 == d1, "CMD24 / CMD17 read-back");
        let r3 = self.pio_read(18, 0x38, AUTO_CMD12 | 0x32, 3);
        self.check(r3 == d3, "CMD25 + Auto CMD12 / CMD18 + Auto CMD12 read-back");
        self.cmd(23, 2, 2, 0);
        let r2 = self.pio_read(18, 0x48, 0x32, 2);
        self.check(r2 == d2, "CMD23 + CMD25 / CMD23 + CMD18 read-back");
        // the status of the card after the transfers: CMD13 reports ready for data in the transfer state
        let st = self.cmd(13, self.rca << 16, 2, 0);
        self.check(st >> 9 & 0xf == 4, &format!("CMD13 card status {st:#x} is not the transfer state"));
        std::mem::take(&mut self.errs)
    }

    pub fn run(&mut self) -> Vec<String> {
        self.init();
        self.r.wr(HOST_CTRL1, 1, 0x10); // ADMA2, 32-bit
        // write 2 blocks by ADMA2 (a table of two Tran lines and a Link): CMD25 at block 0x20
        let src = 0x1000u32;
        let data: Vec<u8> = (0..1024u32).map(|i| (i * 13 + 7) as u8).collect();
        self.r.mem_wr(u64::from(src), &data);
        let mut a1 = src;
        if self.fault(HFault::AdmaMisaligned) {
            a1 += 2;
        }
        let mut l2 = 512u32;
        if self.f == HFault::AdmaTotalMismatch {
            l2 = 256;
        }
        let tbl = 0x4000u32;
        self.adma_table(tbl, &[Line { valid: true, end: false, int: false, act: 2, len: 512, addr: a1 }, Line { valid: true, end: true, int: false, act: 2, len: l2, addr: src + 512 }]);
        self.r.wr(ADMA_ADDR, 4, tbl);
        self.r.wr(BLK_SIZE, 4, 512 | 2 << 16);
        // transfer mode: DMA, block count enable, multi block, write; Auto CMD12 off; Auto CMD23 not used
        self.r.wr(XFER_MODE, 2, 0x0023);
        self.cmd(25, 0x20, 2, 0x20);
        {
            let ok = self.wait_nint(N_XFER_DONE, 5000) & N_XFER_DONE != 0;
            self.check(ok, "write transfer never completed");
        }
        self.cmd(12, 0, 3, 0);
        self.wait_nint(N_XFER_DONE, 2000);
        // read them back by SDMA: CMD18 at 0x20 into 0x8000, Auto CMD12
        self.r.wr(SDMA_ADDR, 4, 0x8000);
        self.r.wr(HOST_CTRL1, 1, 0x00);
        self.r.wr(BLK_SIZE, 4, 512 | 2 << 16);
        self.r.wr(XFER_MODE, 2, 0x0037);
        self.cmd(18, 0x20, 2, 0x20);
        {
            let ok = self.wait_nint(N_XFER_DONE, 5000) & N_XFER_DONE != 0;
            self.check(ok, "SDMA read never completed");
        }
        let got = self.r.mem_rd(0x8000, 1024);
        if self.f == HFault::None || self.f == HFault::IntClearsOnZero || self.f == HFault::InhibitStuck {
            self.check(got == data, "SDMA read-back");
        }
        // PIO: read block 0x20 through the Buffer Data Port
        self.r.wr(BLK_SIZE, 4, 512 | 1 << 16);
        self.r.wr(XFER_MODE, 2, 0x0010);
        self.cmd(17, 0x20, 2, 0x20);
        let s = self.wait_nint(N_BUF_RD, 5000);
        self.check(s & N_BUF_RD != 0, "Buffer Read Ready never set");
        let mut pio = Vec::new();
        for _ in 0..128 {
            pio.extend_from_slice(&self.r.rd(BUF_PORT, 4).to_le_bytes());
        }
        self.check(pio == data[..512], "PIO read-back");
        {
            let ok = self.wait_nint(N_XFER_DONE, 2000) & N_XFER_DONE != 0;
            self.check(ok, "PIO transfer never completed");
        }
        // PIO write of two blocks through the Buffer Data Port (SDHC 3.00 3.7.2.1): CMD25 with Auto CMD12, then read them back by PIO
        {
            let wd: Vec<u8> = (0..1024u32).map(|i| (i * 29 + 3) as u8).collect();
            self.r.wr(HOST_CTRL1, 1, 0x00);
            self.r.wr(BLK_SIZE, 4, 512 | 2 << 16);
            self.r.wr(XFER_MODE, 2, 0x0026);
            if self.fault(HFault::PioWriteEarly) {
                // a data word before Command Complete / Buffer Write Ready: Buffer Write Enable is still 0
                self.r.wr(BUF_PORT, 4, 0xdead_beef);
            }
            self.cmd(25, 0x40, 2, 0x20);
            for blk in 0..2usize {
                let s = self.wait_nint(N_BUF_WR, 5000);
                self.check(s & N_BUF_WR != 0, "Buffer Write Ready never set");
                self.pace();
                for w in 0..128usize {
                    let o = blk * 512 + w * 4;
                    self.r.wr(BUF_PORT, 4, u32::from_le_bytes([wd[o], wd[o + 1], wd[o + 2], wd[o + 3]]));
                }
            }
            {
                let ok = self.wait_nint(N_XFER_DONE, 8000) & N_XFER_DONE != 0;
                self.check(ok, "PIO write never completed");
            }
            self.r.wr(BLK_SIZE, 4, 512 | 2 << 16);
            self.r.wr(XFER_MODE, 2, 0x0036);
            self.cmd(18, 0x40, 2, 0x20);
            let mut back = Vec::new();
            for _ in 0..2 {
                let s = self.wait_nint(N_BUF_RD, 5000);
                self.check(s & N_BUF_RD != 0, "Buffer Read Ready never set (PIO write read-back)");
                for _ in 0..128 {
                    back.extend_from_slice(&self.r.rd(BUF_PORT, 4).to_le_bytes());
                }
            }
            {
                let ok = self.wait_nint(N_XFER_DONE, 8000) & N_XFER_DONE != 0;
                self.check(ok, "PIO read-back never completed");
            }
            if self.f == HFault::None {
                self.check(back == wd, "PIO write read-back");
            }
            let rsp = self.r.rd(RESPONSE + 12, 4);
            self.check(rsp & 0xffff_e000 == 0 || self.f != HFault::None, "Auto CMD12 response in REP[127:96] shows an error");
        }
        // Auto CMD23: a two-block write by ADMA2 (Argument 2 = 2), read back by ADMA2 without Block Count Enable (Table 1-14: the table decides)
        {
            let ad: Vec<u8> = (0..1024u32).map(|i| (i * 7 + 11) as u8).collect();
            self.r.mem_wr(0x2000, &ad);
            self.adma_table(0x4000, &[Line { valid: true, end: false, int: false, act: 2, len: 512, addr: 0x2000 }, Line { valid: true, end: true, int: false, act: 2, len: 512, addr: 0x2200 }]);
            self.r.wr(HOST_CTRL1, 1, 0x10);
            self.r.wr(ADMA_ADDR, 4, 0x4000);
            self.r.wr(SDMA_ADDR, 4, 2); // Argument 2: the block count of CMD23
            self.r.wr(BLK_SIZE, 4, 512 | 2 << 16);
            self.r.wr(XFER_MODE, 2, 0x002B);
            self.cmd(25, 0x50, 2, 0x20);
            {
                let ok = self.wait_nint(N_XFER_DONE, 8000) & N_XFER_DONE != 0;
                self.check(ok, "Auto CMD23 write never completed");
            }
            let r1 = self.r.rd(RESPONSE + 12, 4);
            self.check(r1 & 0xffff_e008 == 0 || self.f != HFault::None, "CMD23 response in REP[127:96] shows an error");
            self.adma_table(0x4000, &[Line { valid: true, end: false, int: false, act: 2, len: 512, addr: 0x9000 }, Line { valid: true, end: true, int: false, act: 2, len: 512, addr: 0x9200 }]);
            self.r.wr(SDMA_ADDR, 4, 2);
            self.r.wr(BLK_SIZE, 4, 512 | 1 << 16);
            if self.fault(HFault::Auto23Sdma) {
                // Auto CMD23 with SDMA (not allowed): the host breaks SDHC 3.00 2.2.5
                self.r.wr(HOST_CTRL1, 1, 0x00);
                self.r.wr(SDMA_ADDR, 4, 2);
                self.r.wr(XFER_MODE, 2, 0x0039);
                self.r.wr(BLK_SIZE, 4, 512 | 2 << 16);
                self.cmd(18, 0x50, 2, 0x20);
                self.wait_nint(N_XFER_DONE, 8000);
            } else {
                self.r.wr(XFER_MODE, 2, 0x0039);
                self.cmd(18, 0x50, 2, 0x20);
                let ok = self.wait_nint(N_XFER_DONE, 8000) & N_XFER_DONE != 0;
                self.check(ok, "Auto CMD23 read never completed");
                let got = self.r.mem_rd(0x9000, 1024);
                if self.f == HFault::None {
                    self.check(got == ad, "Auto CMD23 read-back");
                }
            }
            if self.fault(HFault::AutoCmd11b) {
                // Auto CMD Enable = 11b on a single block read (reserved in Version 3.00)
                self.r.wr(HOST_CTRL1, 1, 0x00);
                self.r.wr(SDMA_ADDR, 4, 0xa000);
                self.r.wr(BLK_SIZE, 4, 512 | 1 << 16);
                self.r.wr(XFER_MODE, 2, 0x001D);
                self.cmd(17, 0x50, 2, 0x20);
                self.wait_nint(N_XFER_DONE, 8000);
            }
        }
        // Auto CMD23 whose CMD23 gets no response (the card is deselected): Auto CMD Error, the second command is not issued
        {
            self.cmd(7, 0, 0, 0);
            self.adma_table(0x4000, &[Line { valid: true, end: true, int: false, act: 2, len: 512, addr: 0x2000 }]);
            self.r.wr(HOST_CTRL1, 1, 0x10);
            self.r.wr(ADMA_ADDR, 4, 0x4000);
            self.r.wr(SDMA_ADDR, 4, 1);
            self.r.wr(BLK_SIZE, 4, 512 | 1 << 16);
            self.r.wr(XFER_MODE, 2, 0x002B);
            self.r.wr(ARG1, 4, 0x60);
            self.r.wr(COMMAND, 2, u32::from(25u16 << 8 | 2 | 0x20));
            let mut seen = 0u32;
            for _ in 0..2000 {
                seen = self.r.rd(NINT, 4);
                if seen >> 16 & u32::from(E_AUTO_CMD) != 0 {
                    break;
                }
                self.r.wait(US);
            }
            self.check(seen >> 16 & u32::from(E_AUTO_CMD) != 0, "Auto CMD Error never set for the unanswered CMD23");
            let ae = self.r.rd(AUTO_ERR, 2);
            self.check(ae == 2, "Auto CMD Error Status is not Auto CMD Timeout Error");
            let ps = self.r.rd(PRESENT, 4);
            self.check(ps & 3 == 0, "the inhibits stay set after the CMD23 timeout");
            self.r.wr(EINT, 2, 0xffff);
            self.r.wait(30 * US);
            self.cmd(7, self.rca << 16, 3, 0);
            self.wait_nint(N_XFER_DONE, 2000);
        }
        // ADMA2 with an invalid line (Valid = 0): the controller raises the ADMA Error interrupt
        self.r.wr(HOST_CTRL1, 1, 0x10);
        self.adma_table(tbl, &[Line { valid: false, end: true, int: false, act: 2, len: 512, addr: 0x9000 }]);
        self.r.wr(ADMA_ADDR, 4, tbl);
        self.r.wr(BLK_SIZE, 4, 512 | 1 << 16);
        self.r.wr(XFER_MODE, 2, 0x0013);
        self.cmd(17, 0x20, 2, 0x20);
        for _ in 0..4000 {
            let s = self.r.rd(NINT, 4);
            if s & 0x8002 != 0 {
                break;
            }
            self.r.wait(US);
        }
        let e = self.r.rd(EINT, 2) as u16;
        self.r.wr(EINT, 2, u32::from(e));
        if self.f == HFault::IntClearsOnZero {
            // leave Command Complete pending, then clear every bit with one write of ones: a controller that clears on zero keeps it
            self.r.wr(XFER_MODE, 2, 0);
            self.r.wr(ARG1, 4, self.rca << 16);
            self.r.wr(COMMAND, 2, 13 << 8 | 2);
            self.r.wait(100 * US);
        }
        self.r.wr(NINT, 2, 0xffff);
        std::mem::take(&mut self.errs)
    }
}

/// The synchronous bench: the controller, a card model and the driver program run against each other.
pub struct SyncRegIf<D: Dev> {
    pub hc: Sdhci,
    pub card: CardEng<D>,
    pub t: Ps,
    bus: Bus,
    hd: Drive,
    cd: Drive,
}

impl<D: Dev> SyncRegIf<D> {
    pub fn new(hc: Sdhci, dev: D) -> SyncRegIf<D> {
        SyncRegIf {
            hc,
            card: CardEng::new(dev),
            t: 1000 * NS,
            bus: Bus::default(),
            hd: Drive { cmd: true, cmd_oe: false, dat: 0xf, dat_oe: 0 },
            cd: Drive { cmd: true, cmd_oe: false, dat: 0xf, dat_oe: 0 },
        }
    }

    pub fn step(&mut self) {
        let (clk, hd) = self.hc.eval(self.t, &self.bus);
        self.hd = hd;
        let (cmd, dat) = periph::sd::resolve(&self.hd, &self.cd);
        let cd = self.card.eval(self.t, &Bus { clk, cmd, dat });
        self.cd = cd;
        let (cmd, dat) = periph::sd::resolve(&self.hd, &self.cd);
        self.bus = Bus { clk, cmd, dat };
        self.t += NS;
    }
}

impl<D: Dev> RegIf for SyncRegIf<D> {
    fn wr(&mut self, off: u32, size: u8, v: u32) {
        self.hc.reg_write(off, size, v);
    }
    fn rd(&mut self, off: u32, size: u8) -> u32 {
        self.hc.reg_read(off, size)
    }
    fn mem_wr(&mut self, a: u64, b: &[u8]) {
        self.hc.mem.wr(a, b);
    }
    fn mem_rd(&mut self, a: u64, n: usize) -> Vec<u8> {
        self.hc.mem.rd(a, n)
    }
    fn wait(&mut self, ps: Ps) {
        let end = self.t + ps;
        while self.t < end {
            self.step();
        }
    }
}
