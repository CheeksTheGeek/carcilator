// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD Host Controller **Version 4 mode and ADMA3** (SD Host Controller Simplified Specification 4.20; child module of [`super`]): the controller versions, the
//! descriptor formats (ADMA2 64-bit / 128-bit lines with 16-bit / 26-bit lengths, Command Descriptors, Integrated Descriptors), the ADMA3 state machine
//! (Figure 1-14 / Table 1-15: ST3_FDS, ST3_SREG, ST3_ADMA2, ST3_STOP) and the driver program [`Driver::run_v4`].
//!
//! **Defined here** (the text leaves it open): a Command Descriptor is exactly four 64-bit lines for the registers 003h-000h, 007h-004h, 00Bh-008h, 00Fh-00Ch
//! (Figure 1-15) and its fourth line carries CDEnd; an Act field that is not 111b in an Integrated Descriptor line, or not 001b in a Command Descriptor line
//! (UHS-II Command Descriptors, Act = 011b, are not modelled: the model has no UHS-II link), stops ADMA3 with an ADMA Error in ST_FDS; ADMA2 lines with Act0 = 1 are
//! skipped like Nop; the data command of a Command Descriptor is the one with Data Present Select = 1; a no-data command (CDEnd) waits for its response (and the busy
//! of an R1b) before ADMA3 goes on; single block commands in a Command Descriptor use Auto Command Disabled (2.2.5: the field is 00b for them; 1.13.4.2 (4) names the
//! memory data transfer commands, meant as the multiple block ones that need a stop); ADMA Error interrupts of ADMA3 report ADMA Error State 01b (ST_FDS) and the
//! ADMA System Address register points at the error line.

use super::*;
use crate::mutation::lim;

/// The Host Controller Specification Version the model implements (Host Controller Version register, Table 2-63: 02h = 3.00, 03h = 4.00, 04h = 4.10, 05h = 4.20).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HcVer {
    V300,
    V400,
    V410,
    V420,
}

impl HcVer {
    pub const ALL: [HcVer; 4] = [HcVer::V300, HcVer::V400, HcVer::V410, HcVer::V420];

    /// The Specification Version Number field of the Host Controller Version register.
    pub fn code(self) -> u16 {
        match self {
            HcVer::V300 => 2,
            HcVer::V400 => 3,
            HcVer::V410 => 4,
            HcVer::V420 => 5,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            HcVer::V300 => "3.00",
            HcVer::V400 => "4.00",
            HcVer::V410 => "4.10",
            HcVer::V420 => "4.20",
        }
    }

    pub fn parse(s: &str) -> Option<HcVer> {
        HcVer::ALL.into_iter().find(|v| v.name() == s)
    }
}

/// The host controller revision that introduced a rule (`SDX-H*`): the version history of `docs/ref/sdx/README.md`.
pub fn rule_since(id: &str) -> HcVer {
    match id {
        "SDX-H19" | "SDX-H20" | "SDX-H29" | "SDX-H31" | "SDX-H41" | "SDX-H42" => HcVer::V400,
        "SDX-H21" | "SDX-H22" | "SDX-H23" | "SDX-H24" | "SDX-H25" | "SDX-H26" | "SDX-H27" | "SDX-H28" | "SDX-H30" | "SDX-H32" | "SDX-H33" | "SDX-H34" | "SDX-H35"
        | "SDX-H36" | "SDX-H37" | "SDX-H38" | "SDX-H39" | "SDX-H43" | "SDX-H44" => HcVer::V410,
        "SDX-H40" => HcVer::V420,
        _ => HcVer::V300,
    }
}

/// One descriptor line of Version 4 mode: attributes (Valid, End, Int, Act2 / Act1 / Act0 as the 3-bit `act`), the length (ADMA2) and the address / register data /
/// pointer field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line4 {
    pub valid: bool,
    pub end: bool,
    pub int: bool,
    /// Act2 Act1 Act0: 000 Nop, 010 reserved (= Nop), 100 Tran, 110 Link, 001 Command Descriptor (SD), 011 Command Descriptor (UHS-II), 111 Integrated Descriptor.
    pub act: u8,
    pub len: u32,
    pub addr: u64,
}

pub const ACT_NOP: u8 = 0;
pub const ACT_TRAN: u8 = 4;
pub const ACT_LINK: u8 = 6;
pub const ACT_CMD_SD: u8 = 1;
pub const ACT_INTEG: u8 = 7;

/// A line in memory format: 8 bytes (64-bit descriptor, 32-bit addressing) or 16 bytes (128-bit descriptor, 64-bit addressing, address in bits 95:32);
/// `len26` selects the 26-bit length (bits 15:6 are the upper 10 bits) instead of the 16-bit one. A length of 0 is stored for 64 KB (16-bit mode) / 64 MB.
pub fn line4_bytes(l: &Line4, a64: bool, len26: bool) -> Vec<u8> {
    let attr = u32::from(l.valid) | u32::from(l.end) << 1 | u32::from(l.int) << 2 | u32::from(l.act & 7) << 3;
    let raw = if len26 { l.len & 0x3ff_ffff } else { l.len & 0xffff };
    let w0 = attr | (raw >> 16) << 6 | (raw & 0xffff) << 16;
    let mut b = w0.to_le_bytes().to_vec();
    if a64 {
        b.extend_from_slice(&l.addr.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
    } else {
        b.extend_from_slice(&(l.addr as u32).to_le_bytes());
    }
    b
}

fn fetch4(mem: &Mem, a: u64, a64: bool, len26: bool) -> Line4 {
    let b = mem.rd(a, if a64 { lim("v4_desc128", 16) as usize } else { lim("v4_desc64", 8) as usize });
    let w0 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let raw = if len26 { (w0 >> 6 & lim("v4_len26_hi", 0x3ff) as u32) << 16 | w0 >> 16 } else { w0 >> 16 };
    let addr = if a64 { u64::from_le_bytes([b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11]]) } else { u64::from(u32::from_le_bytes([b[4], b[5], b[6], b[7]])) };
    Line4 { valid: w0 & 1 != 0, end: w0 & 2 != 0, int: w0 & 4 != 0, act: (w0 >> 3 & 7) as u8, len: if raw == 0 { if len26 { lim("v4_len26_zero", 1 << 26) as u32 } else { lim("v4_len16_zero", 1 << 16) as u32 } } else { raw }, addr }
}

/// A Command Descriptor of SD mode (Figure 1-15 (1)): the four 32-bit register values for 003h-000h (32-bit Block Count), 007h-004h (16-bit Block Count << 16 |
/// Block Size), 00Bh-008h (Argument), 00Fh-00Ch (Command << 16 | Transfer Mode) as four 64-bit lines (the register value in bits 63:32, attribute 001001b,
/// 001001b, 001001b, 001011b).
pub fn cmd_desc(cnt32: u32, bsz_cnt16: u32, arg: u32, cmd_tm: u32) -> Vec<u8> {
    let mut v = Vec::new();
    for (k, r) in [cnt32, bsz_cnt16, arg, cmd_tm].into_iter().enumerate() {
        let attr: u32 = 1 | (u32::from(k == 3) << 1) | u32::from(ACT_CMD_SD) << 3;
        v.extend_from_slice(&attr.to_le_bytes());
        v.extend_from_slice(&r.to_le_bytes());
    }
    v
}

/// A Command Descriptor line with explicit attributes (for the negative tests): (register value, valid, end, act).
pub struct A3Line {
    pub reg: u32,
    pub valid: bool,
    pub end: bool,
    pub act: u8,
}

/// An Integrated Descriptor list: one line per pointer (attribute 111001b, the last 111011b), 8 bytes (32-bit addressing) or 16 bytes (64-bit addressing).
pub fn integrated_desc(ptrs: &[u64], a64: bool) -> Vec<u8> {
    let mut v = Vec::new();
    for (i, &p) in ptrs.iter().enumerate() {
        v.extend(line4_bytes(&Line4 { valid: true, end: i + 1 == ptrs.len(), int: false, act: ACT_INTEG, len: 0, addr: p }, a64, false).iter().enumerate().map(|(k, b)| {
            // the length field of an Integrated Descriptor line is reserved (zero)
            if k < 4 { *b & if k == 0 { 0x3f } else { 0 } } else { *b }
        }));
    }
    v
}

/// The ADMA3 state (Figure 1-14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum A3St {
    /// ST3_FDS: fetch the next pointer of the Integrated Descriptor.
    Fds,
    /// ST3_SREG / ST3_ADMA2: the command of the current descriptor pair was issued, its transfer is running.
    Running,
}

pub(super) struct A3 {
    pub st: A3St,
    /// ID_ADR: the next line of the Integrated Descriptor.
    pub id: u64,
    pub id_end: bool,
    /// The command of the descriptor pair in progress: (index, argument, data present, response check enabled).
    pub cur: Option<(u8, u32, bool)>,
    /// ST3_FDS is waiting for the command circuit to be free.
    pub deferred: bool,
}

const RESP_ERR_R1: u32 = 1 << 31 | 1 << 30 | 1 << 29 | 1 << 26 | 1 << 25 | 1 << 23 | 1 << 21 | 1 << 20 | 1 << 19;
/// The flags of an R5 the response check covers (the flag byte is bits 15:8 of the argument field): COM_CRC_ERROR (7), ERROR (3), FUNCTION_NUMBER (1), OUT_OF_RANGE (0).
const RESP_ERR_R5: u32 = (1 << 7 | 1 << 3 | 1 << 1 | 1) << 8;
pub const E_RESP: u16 = 1 << 11;

impl Sdhci {
    /// The Host Controller Specification Version of the model (default 3.00: the model of rounds 1 and 2).
    pub fn with_version(mut self, v: HcVer) -> Sdhci {
        self.ver = v;
        self.cap_a64 = v >= HcVer::V400;
        self.cap_adma3 = v >= HcVer::V410;
        self
    }

    /// Override the capability bits the Capabilities register shows (64-bit System Address Support for V4, ADMA3 Support).
    pub fn with_caps(mut self, a64: bool, adma3: bool) -> Sdhci {
        self.cap_a64 = a64;
        self.cap_adma3 = adma3;
        self
    }

    pub fn version(&self) -> HcVer {
        self.ver
    }

    /// The Capabilities bits of Version 4 (2.2.26 bits 28 / 27): 4.00 reports 64-bit System Address Support in bit 28 for V3 and V4 mode; 4.10 and later report bit 27
    /// (V4 mode, and the register decode) and keep bit 28 clear.
    pub(super) fn caps_v4(&self) -> u32 {
        match self.ver {
            HcVer::V300 => 0,
            HcVer::V400 => u32::from(self.cap_a64) << 28,
            _ => u32::from(self.cap_a64) << 27,
        }
    }

    /// The system address of an SDMA transfer: the ADMA System Address register in Version 4 mode (2.2.1 (2)), offset 000h otherwise.
    pub(super) fn sdma_base(&mut self) -> u64 {
        if self.v4_on() {
            if self.hit(HFault::V4SdmaOldReg) {
                self.viol(Rule::V4Sdma, "SDMA used the register at offset 000h as its address in Version 4 mode".into());
                return u64::from(self.sdma);
            }
            self.adma_addr
        } else {
            u64::from(self.sdma)
        }
    }

    /// DMA Select = 01b in Version 4 mode (SDX-H20).
    pub(super) fn check_dma_select(&mut self) {
        if self.v4_on() && self.dma_sel() == 1 {
            self.viol(Rule::DmaSel01, "DMA Select = 01b in Version 4 mode".into());
        }
    }

    /// The descriptor table walk of the mode in force: Version 3.00 lines (`walk`) converted to [`Line4`], or Version 4 mode (`walk4`).
    pub(super) fn walk_any(&mut self, check: bool) -> (Vec<Line4>, u64, bool, u64) {
        if self.v4_on() {
            return self.walk4(check);
        }
        let (lines, total, invalid) = self.walk(check);
        let conv = lines.iter().map(|l| Line4 { valid: l.valid, end: l.end, int: l.int, act: match l.act { 2 => ACT_TRAN, 3 => ACT_LINK, _ => ACT_NOP }, len: l.len, addr: u64::from(l.addr) }).collect();
        (conv, u64::from(total), invalid, 0)
    }

    pub(super) fn v4_on(&self) -> bool {
        self.ver >= HcVer::V400 && self.hc2 & (1 << 12) != 0
    }

    pub(super) fn a64_on(&self) -> bool {
        self.v4_on() && self.hc2 & (1 << 13) != 0
    }

    pub(super) fn len26_on(&self) -> bool {
        self.ver >= HcVer::V410 && self.hc2 & (1 << 10) != 0
    }

    /// DMA Select (Host Control 1 bits 4-3).
    pub(super) fn dma_sel(&self) -> u8 {
        (self.hc1 >> 3) & 3
    }

    /// Host Control 2 written: the bits a controller of this version implements (4.00: Host Version 4 Enable, 64-bit Addressing; 4.10: CMD23 Enable, ADMA2 Length Mode).
    pub(super) fn write_hc2(&mut self, v: u16) {
        let mask: u16 = match self.ver {
            HcVer::V300 => 0,
            HcVer::V400 => 3 << 12,
            _ => 0xf << 10,
        };
        let new = v & mask;
        if v & !mask & (0xf << 10) != 0 && self.ver >= HcVer::V400 && self.ver < HcVer::V410 {
            self.viol(Rule::Ver410Feat, format!("Host Control 2 bits {:#x} are defined from Version 4.10, the controller is a {}", v & !mask & (0xf << 10), self.ver.name()));
        }
        self.hc2 = new;
        if self.hc2 & (1 << 13) != 0 && !self.cap_a64 {
            self.viol(Rule::A64Cap, "64-bit Addressing set while 64-bit System Address Support for V4 is 0".into());
        }
        self.check_dma_select();
    }

    /// The block count of a data command (Table 2-9, 1.15.1): the 16-bit register unless Host Version 4 Enable = 1 and it is 0000h.
    pub(super) fn block_count(&mut self) -> u32 {
        let v4 = self.v4_on();
        let exp = if v4 && self.bcnt == 0 { self.sdma } else { u32::from(self.bcnt) };
        self.bc_exp = exp;
        if self.hit(HFault::V4BlkCntSel) && v4 {
            // the fault: the 16-bit register is always used
            let got = u32::from(self.bcnt);
            if got != exp {
                self.viol(Rule::V4BlkCnt, format!("block count {got} used, the selection rule of 1.15.1 gives {exp}"));
            }
            return got;
        }
        exp
    }

    /// Walk an ADMA2 table of Version 4 mode: the lines (up to the first invalid line), the total Tran length, whether a line was invalid and the address after the last
    /// line fetched. Checks SDX-H4 (address unit) when `check` is set.
    pub(super) fn walk4(&mut self, check: bool) -> (Vec<Line4>, u64, bool, u64) {
        let mut a64 = self.a64_on();
        let len26 = self.len26_on();
        let mut lens26 = len26;
        if self.fault == HFault::V4Desc96 && a64 {
            // the fault: 64-bit descriptors although 64-bit Addressing = 1 (a 96-bit table layout misread)
            if self.hit(HFault::V4Desc96) {
                self.viol(Rule::V4Desc128, "descriptor lines fetched as 64 bits with 64-bit Addressing = 1".into());
            }
            a64 = false;
        }
        if self.fault == HFault::V4Len16Only && len26 {
            if self.hit(HFault::V4Len16Only) {
                self.viol(Rule::V4Len26, "26-bit Data Length mode decoded as a 16-bit length".into());
            }
            lens26 = false;
        }
        let step: u64 = if a64 { lim("v4_desc128", 16) } else { lim("v4_desc64", 8) };
        let mut a = self.adma_addr & !(step - 1).min(7);
        let mut lines = Vec::new();
        let mut total = 0u64;
        let mut invalid = false;
        for _ in 0..4096 {
            let l = fetch4(&self.mem, a, a64, lens26);
            lines.push(l);
            a += step;
            if !l.valid {
                invalid = true;
                break;
            }
            match l.act {
                ACT_TRAN => {
                    total += u64::from(l.len);
                    if check && l.addr & 3 != 0 {
                        self.viol(Rule::AdmaAlign, format!("Tran line address {:#x} is not 32-bit aligned", l.addr));
                    }
                }
                ACT_LINK => {
                    if check && l.addr & 3 != 0 {
                        self.viol(Rule::AdmaAlign, format!("Link line address {:#x} is not 32-bit aligned", l.addr));
                    }
                    a = l.addr & !(step - 1).min(7);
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
        }
        (lines, total, invalid, a)
    }

    /// Software Reset For CMD Line / DAT Line (2.2.17 bits 1 / 2) and the held error statuses of 4.10.
    pub(super) fn reset_cmd_state(&mut self) {
        self.resp_hold = false;
        self.not_issued = false;
        self.eint &= !(E_RESP | 0xf);
        if self.eint == 0 {
            self.nint &= !N_ERR;
        }
        self.nint &= !N_CMD_DONE;
        self.auto_err &= !0x80;
    }

    /// Present State as read: the Sub Command Status and the Command Not Issued By Error bits of 4.10 (D28, D27).
    pub(super) fn present_state(&mut self) -> u32 {
        let mut v = self.ps;
        if self.ver >= HcVer::V410 {
            let sub = self.cmd >> 2 & 1;
            let shown = if sub == 1 && self.hit(HFault::SubCmdStatusStuck) { 0 } else { sub };
            if shown != sub {
                self.viol(Rule::SubCmd, format!("Sub Command Status reads {shown}, the Sub Command Flag of the last Command write was {sub}"));
            }
            v |= u32::from(shown) << 28 | u32::from(self.not_issued) << 27;
        }
        if self.resp_hold {
            v |= PS_CMD_INH;
        }
        v
    }

    // ------------------------------------------------------------------------------------------------------------------ response check (V4.00)

    /// The response error check of the Transfer Mode register (bits 7 / 6): the error bits of an R1 / R5 of the command in progress. Returns whether it flagged an error.
    pub(super) fn resp_check(&mut self, arg: u32) -> bool {
        if self.ver < HcVer::V400 || self.tmode & 0x80 == 0 {
            return false;
        }
        let r5 = self.tmode & 0x40 != 0;
        let bad = arg & if r5 { RESP_ERR_R5 } else { RESP_ERR_R1 };
        if bad == 0 {
            return false;
        }
        if self.hit(HFault::RespErrMissed) {
            self.viol(Rule::RespErr, format!("response {arg:#010x} has error bits {bad:#010x} but Response Error was not set"));
            return false;
        }
        self.set_eint(E_RESP);
        if self.ver >= HcVer::V410 {
            if self.fault == HFault::InhibitReleasedEarly && self.hit(HFault::InhibitReleasedEarly) {
                self.viol(Rule::InhibitHold, "Command Inhibit (CMD) reads 0 while Response Error is set".into());
            } else {
                self.resp_hold = true;
            }
        }
        self.a3 = None;
        true
    }

    // ------------------------------------------------------------------------------------------------------------------ ADMA3

    /// A write to the ADMA3 Integrated Descriptor Address register (078h .. 07Fh): the register is updated; the write that covers the trigger byte starts ADMA3.
    pub(super) fn write_id_addr(&mut self, off: u32, size: u8, v: u32) {
        let sh = (off - 0x78) * 8;
        for i in 0..u32::from(size) {
            let bits = sh + 8 * i;
            if bits < 64 {
                self.id_addr = self.id_addr & !(0xffu64 << bits) | u64::from((v >> (8 * i)) & 0xff) << bits;
            }
        }
        let trig = if self.a64_on() { lim("a3_trigger64", 0x7f) as u32 } else { lim("a3_trigger32", 0x7b) as u32 };
        let first = off;
        let last = off + u32::from(size) - 1;
        let early = self.fault == HFault::A3TriggerEarly && first == 0x78 && !self.fired;
        if early {
            self.fired = true;
            // the fault: ADMA3 starts at the first byte written, before the register is complete
            self.viol(Rule::A3Trigger, format!("ADMA3 started by a write to offset {first:#x}, the trigger byte is {trig:#x}"));
        }
        // (the early start is only reported: the controller then follows the normal trigger)
        if first <= trig && last >= trig {
            self.a3_start();
        }
    }

    pub(super) fn a3_start(&mut self) {
        let ok = self.v4_on() && self.dma_sel() == 3 && self.cap_adma3 && self.ver >= HcVer::V410;
        if !ok {
            self.viol(Rule::A3Select, format!("ADMA3 started with Host Version 4 Enable = {}, DMA Select = {}, ADMA3 Support = {}", u8::from(self.v4_on()), self.dma_sel(), u8::from(self.cap_adma3)));
            return;
        }
        let step = if self.a64_on() { 16 } else { 8 };
        self.a3 = Some(A3 { st: A3St::Fds, id: self.id_addr & !(step - 1).min(7), id_end: false, cur: None, deferred: false });
        self.a3_advance();
    }

    fn a3_error(&mut self, state: u8, at: u64) {
        self.adma_err = state;
        self.adma_addr = at;
        self.a3 = None;
        self.set_eint(E_ADMA);
    }

    /// ST3_FDS and ST3_SREG: fetch the next pointer and its Command Descriptor, issue the command.
    pub(super) fn a3_advance(&mut self) {
        let Some(a3) = self.a3.as_mut() else { return };
        if a3.st != A3St::Fds {
            return;
        }
        if self.ps & PS_CMD_INH != 0 || self.inflight.is_some() || self.resp_hold {
            // the next command waits for the command circuit (Command Inhibit (CMD) / the transfer in progress)
            a3.deferred = true;
            return;
        }
        a3.deferred = false;
        let id = a3.id;
        let a64 = self.a64_on();
        let step: u64 = if a64 { 16 } else { 8 };
        // ST3_FDS: the Integrated Descriptor line
        let il = fetch4(&self.mem, id, a64, false);
        let ignore = self.fault == HFault::A3IgnoresValid;
        if (!il.valid && !ignore) || (il.valid && il.act != ACT_INTEG) {
            self.a3_error(1, id);
            return;
        }
        if !il.valid {
            self.viol(Rule::A3Valid, "an Integrated Descriptor line with Valid = 0 did not stop ADMA3 with an ADMA Error".into());
            self.a3 = None;
            return;
        }
        let (pnt, id_end) = (il.addr, il.end);
        if let Some(a) = self.a3.as_mut() {
            a.id = id + step;
            a.id_end = id_end;
        }
        // ST3_SREG: the four lines of the Command Descriptor at PNT
        let mut regs = [0u32; 4];
        for (k, r) in regs.iter_mut().enumerate().take(lim("a3_cd_lines", 4) as usize) {
            let at = pnt + 8 * k as u64;
            let b = self.mem.rd(at, 8);
            let attr = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let valid = attr & 1 != 0;
            let end = attr & 2 != 0;
            let act = (attr >> 3 & 7) as u8;
            if (!valid && !ignore) || (valid && act != ACT_CMD_SD) || (end != (k as u64 == lim("a3_cd_end", 3))) {
                self.a3_error(1, at);
                return;
            }
            if !valid {
                self.viol(Rule::A3Valid, "a Command Descriptor line with Valid = 0 did not stop ADMA3 with an ADMA Error".into());
                self.a3 = None;
                return;
            }
            *r = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        }
        let (cnt32, bsz_cnt, arg, cmd_tm) = (regs[0], regs[1], regs[2], regs[3]);
        let (tmode, cmd) = (cmd_tm as u16, (cmd_tm >> 16) as u16);
        self.a3_host_checks(cnt32, bsz_cnt, tmode, cmd, id_end);
        let data = cmd & 0x20 != 0;
        // ST3_ADMA2: PNT after the Command Descriptor is the ADMA System Address of the data transfer
        let mut next = pnt + 32;
        if self.hit(HFault::A3Adma2AddrOff) {
            next += 16;
        }
        self.adma_addr = next;
        // the registers 000h .. 00Fh, the write of 00Fh issues the command
        let stale = self.hit(HFault::A3CmdStaleArg);
        let arg_w = if stale { arg ^ 0x100 } else { arg };
        self.reg_write(SDMA_ADDR, 4, cnt32);
        self.reg_write(BLK_SIZE, 4, bsz_cnt);
        self.reg_write(ARG1, 4, arg_w);
        let before = self.eng.as_ref().map_or(0, |e| e.sent.len());
        if let Some(a) = self.a3.as_mut() {
            a.st = A3St::Running;
            a.cur = Some(((cmd >> 8 & 0x3f) as u8, arg, data));
        }
        self.reg_write(XFER_MODE, 4, cmd_tm);
        if self.inflight.is_none() {
            // the command was not accepted (Command Inhibit) or failed at once: ADMA3 is over
            self.a3 = None;
            return;
        }
        // SDX-H36 / SDX-H37: what the controller did with the descriptor (checked as the command goes out)
        self.a3_pending_check = Some((before, (cmd >> 8 & 0x3f) as u8, arg, pnt + 32));
    }

    /// The host rules of the Command Descriptor (1.13.4.2, 1.13.4.4, Table 1-15).
    fn a3_host_checks(&mut self, cnt32: u32, bsz_cnt: u32, tmode: u16, cmd: u16, id_end: bool) {
        let data = cmd & 0x20 != 0;
        let multi = tmode & 0x20 != 0;
        let idx = (cmd >> 8 & 0x3f) as u8;
        let (bsz, cnt16) = (bsz_cnt & 0xfff, bsz_cnt >> 16);
        if data && multi && tmode & 2 == 0 {
            self.viol(Rule::A3Infinite, format!("CMD{idx}: multiple block transfer with Block Count Enable = 0"));
        }
        if data && ((multi && cnt32 == 0) || cnt16 != 0) {
            self.viol(Rule::A3Count, format!("CMD{idx}: 16-bit Block Count {cnt16:#x}, 32-bit Block Count {cnt32:#x}"));
        }
        if data && bsz == 0 {
            self.viol(Rule::A3NoData, format!("CMD{idx}: Data Present Select = 1 with Block Size 0"));
        }
        let auto = tmode >> 2 & 3;
        let want = if data && multi && matches!(idx, 18 | 25) { 3 } else { 0 };
        if auto != want {
            self.viol(Rule::A3AutoSel, format!("CMD{idx}: Auto CMD Enable {auto:02b}, the descriptor needs {want:02b}"));
        }
        let sdio = matches!(idx, 52 | 53);
        if tmode & 0x100 == 0 || tmode & 0x80 == 0 || (tmode & 0x40 != 0) != sdio {
            self.viol(Rule::A3RespChk, format!("CMD{idx}: Response Interrupt Disable / Error Check / R1R5 = {}{}{}", tmode >> 8 & 1, tmode >> 7 & 1, tmode >> 6 & 1));
        }
        if id_end && !data && self.ver < HcVer::V420 {
            self.viol(Rule::A3Last, format!("CMD{idx}: the last Command Descriptor has no data transfer on a {} controller", self.ver.name()));
        }
    }

    /// The command of the current descriptor pair is over (its response and data / busy are done): ST3_FDS for the next pair, ST3_STOP after the last.
    pub(super) fn a3_pair_done(&mut self) {
        let Some(a3) = self.a3.as_mut() else { return };
        let (id_end, cur) = (a3.id_end, a3.cur.take());
        a3.st = A3St::Fds;
        let nodata = cur.is_some_and(|c| !c.2);
        if id_end && nodata && self.ver < HcVer::V420 {
            // before 4.20 the last Command Descriptor is a data command: the controller has nothing defined for this; ADMA3 stops (defined here)
            self.a3 = None;
            self.set_nint(N_XFER_DONE);
            return;
        }
        if id_end && nodata && self.hit(HFault::A3CdendContinues) {
            self.viol(Rule::A3Cdend, "the last Command Descriptor without data did not end ADMA3 on a 4.20 controller".into());
            self.a3 = None;
            self.set_nint(N_XFER_DONE);
            return;
        }
        if id_end {
            self.a3 = None;
            if self.nint & N_XFER_DONE != 0 {
                self.viol(Rule::A3Complete, "Transfer Complete was already set before the last descriptor pair of ADMA3 ended".into());
            }
            self.set_nint(N_XFER_DONE);
            return;
        }
        if self.hit(HFault::A3XferEach) {
            self.set_nint(N_XFER_DONE);
        }
        self.a3_advance();
        if self.nint & N_XFER_DONE != 0 && self.a3.is_some() {
            self.viol(Rule::A3Complete, "Transfer Complete was set between two descriptor pairs of ADMA3".into());
            self.nint &= !N_XFER_DONE;
        }
    }

    /// Checks of what the controller put on the bus for the Command Descriptor just issued (SDX-H36) and the ADMA System Address (SDX-H37).
    pub(super) fn a3_check_issue(&mut self) {
        let Some((before, idx, arg, expect_addr)) = self.a3_pending_check else { return };
        let Some(e) = self.eng.as_ref() else { return };
        if e.sent.len() <= before {
            return;
        }
        // an Auto CMD23 goes out first: wait for the command of the descriptor itself
        let Some(got) = e.sent[before..].iter().find(|c| c.0 == idx).copied() else { return };
        self.a3_pending_check = None;
        if got != (idx, arg) {
            self.viol(Rule::A3CmdWrite, format!("the Command Descriptor holds CMD{idx} {arg:#x}, the bus carries {got:x?}"));
        }
        if self.adma_start != expect_addr {
            self.viol(Rule::A3Adma2Addr, format!("ADMA System Address {:#x} at the start of the ADMA2 transfer, the descriptor follows at {expect_addr:#x}", self.adma_start));
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------- driver program

/// Host memory map of the Version 4 program: everything above 4 GiB (a 64-bit address).
const HI: u64 = 0x1_2340_0000;

impl<'a> Driver<'a> {
    fn d4(&mut self, ver: HcVer) -> bool {
        // the Host Controller Version register (Table 2-63)
        let v = self.r.rd(VERSION, 2) as u16 & 0xff;
        self.check(v == ver.code(), &format!("Host Controller Version register {v:#x}, expected {:#x} ({})", ver.code(), ver.name()));
        v >= 3
    }

    /// The Version 4 program for a controller of `ver` (4.00 / 4.10 / 4.20); `adma3` is whether the Capabilities register says ADMA3 is supported (read by the program):
    /// Host Control 2 (V4 Enable, 64-bit Addressing, CMD23 Enable, ADMA2 Length Mode), 128-bit ADMA2 descriptors at addresses above 4 GiB, 26-bit lengths, the 32-bit
    /// Block Count, SDMA through the ADMA System Address register, Auto CMD Auto Select with both settings of CMD23 Enable, then (4.10 / 4.20) ADMA3.
    pub fn run_v4(&mut self, ver: HcVer) -> Vec<String> {
        self.init();
        self.ver_hint = ver;
        self.d4(ver);
        let caps_lo = self.r.rd(CAPS, 4);
        let caps_hi = self.r.rd(CAPS + 4, 4);
        let cap_a64 = caps_lo & (1 << if ver >= HcVer::V410 { 27 } else { 28 }) != 0;
        let cap_a3 = caps_hi & (1 << 27) != 0;
        self.check(cap_a64, "64-bit System Address Support for V4 not set");
        self.acmd(6, 2, 2, 0);
        // Host Control 1: 4-bit bus, DMA Select 10b (ADMA2) for the first part
        let mut hc2: u16 = 1 << 12 | 1 << 13;
        if ver >= HcVer::V410 {
            hc2 |= 1 << 11 | 1 << 10;
        }
        // (SDX-H19: the fault run pairs this driver, which always sets 64-bit Addressing, with a controller without the capability)
        if self.f == HFault::V410OnV400 && ver < HcVer::V410 {
            hc2 |= 1 << 10;
        }
        self.r.wr(HOST_CTRL2, 2, u32::from(hc2));
        let rb = self.r.rd(HOST_CTRL2, 2) as u16;
        self.check(rb == hc2 & !(if self.f == HFault::V410OnV400 && ver < HcVer::V410 { 1 << 10 } else { 0 }), &format!("Host Control 2 reads {rb:#06x}, wrote {hc2:#06x}"));
        let dsel = if self.f == HFault::DmaSel01 { 1 } else { 2 };
        self.r.wr(HOST_CTRL1, 1, 0x02 | dsel << 3);
        let len26 = ver >= HcVer::V410;
        let pat = |k: u32, n: usize| -> Vec<u8> { (0..n as u32).map(|i| i.wrapping_mul(k).wrapping_add(i >> 4 ^ k) as u8).collect() };
        // ---- 1. ADMA2, 128-bit descriptors above 4 GiB, 26-bit lengths: CMD25 with 3 blocks (a 1-block line, a 2-block line through a Link), Auto CMD Auto Select
        let d3 = pat(31, 3 * 512);
        let (src, tbl, tbl2) = (HI + 0x1_0000, HI + 0x4000, HI + 0x4800);
        self.r.mem_wr(src, &d3);
        let t1 = [
            Line4 { valid: true, end: false, int: false, act: ACT_TRAN, len: 512, addr: src },
            Line4 { valid: true, end: false, int: false, act: ACT_LINK, len: 0, addr: tbl2 },
        ];
        let t2 = [Line4 { valid: true, end: true, int: false, act: ACT_TRAN, len: 1024, addr: src + 512 }];
        self.adma2_write(tbl, &t1, true, len26);
        self.adma2_write(tbl2, &t2, true, len26);
        self.r.wr(ADMA_ADDR, 4, tbl as u32);
        self.r.wr(ADMA_ADDR + 4, 4, (tbl >> 32) as u32);
        // 32-bit Block Count (offset 000h) with the 16-bit register at 0000h; Auto CMD Auto Select (CMD23 Enable = 1 from 4.10: Auto CMD23, 4.00: Auto CMD12 only)
        let auto_sel: u16 = if ver >= HcVer::V410 { 3 << 2 } else { 1 << 2 };
        self.r.wr(SDMA_ADDR, 4, 3);
        self.r.wr(BLK_SIZE, 4, 512);
        self.r.wr(XFER_MODE, 2, u32::from(0x0023 | auto_sel));
        self.cmd(25, 0x60, 2, 0x20);
        let ok = self.wait_nint(N_XFER_DONE, 8000) & N_XFER_DONE != 0;
        self.check(ok, "V4 ADMA2 write never completed");
        self.eint_clear("V4 ADMA2 write");
        // ---- 2. SDMA through the 64-bit ADMA System Address register: CMD18 with 3 blocks, 32-bit Block Count, Auto CMD12 (CMD23 Enable = 0) / Auto CMD23
        let dst = HI + 0x8_0000;
        self.r.wr(HOST_CTRL1, 1, 0x02);
        self.r.wr(ADMA_ADDR, 4, dst as u32);
        self.r.wr(ADMA_ADDR + 4, 4, (dst >> 32) as u32);
        self.r.wr(SDMA_ADDR, 4, 3);
        self.r.wr(BLK_SIZE, 4, 512);
        self.r.wr(XFER_MODE, 2, u32::from(0x0033 | auto_sel));
        self.cmd(18, 0x60, 2, 0x20);
        let ok = self.wait_nint(N_XFER_DONE, 8000) & N_XFER_DONE != 0;
        self.check(ok, "V4 SDMA read never completed");
        self.eint_clear("V4 SDMA read");
        let got = self.r.mem_rd(dst, 3 * 512);
        self.check(got == d3, "V4 SDMA read-back");
        if ver >= HcVer::V410 {
            // CMD23 Enable = 0: Auto CMD Auto Select issues Auto CMD12
            self.r.wr(HOST_CTRL2, 2, u32::from(hc2 & !(1 << 11)));
            self.r.wr(SDMA_ADDR, 4, 2);
            self.r.wr(ADMA_ADDR, 4, dst as u32);
            self.r.wr(ADMA_ADDR + 4, 4, (dst >> 32) as u32);
            self.r.wr(BLK_SIZE, 4, 512);
            self.r.wr(XFER_MODE, 2, u32::from(0x0033 | auto_sel));
            self.cmd(18, 0x60, 2, 0x20);
            let ok = self.wait_nint(N_XFER_DONE, 8000) & N_XFER_DONE != 0;
            self.check(ok, "V4 SDMA read with Auto CMD12 never completed");
            self.eint_clear("V4 SDMA read with Auto CMD12");
            let g2 = self.r.mem_rd(dst, 1024);
            self.check(g2 == d3[..1024], "V4 SDMA read-back (Auto CMD12)");
            self.r.wr(HOST_CTRL2, 2, u32::from(hc2));
        }
        // ---- 3. Sub Command Flag / Sub Command Status (4.10: 2.2.6 bit 2, 2.2.9 bit 28)
        if ver >= HcVer::V410 {
            self.cmd(13, self.rca << 16, 2, 0x04);
            let ps = self.r.rd(PRESENT, 4);
            self.check(ps >> 28 & 1 == 1, &format!("Present State {ps:#x}: Sub Command Status is 0 after a Sub Command"));
            self.cmd(13, self.rca << 16, 2, 0);
            let ps = self.r.rd(PRESENT, 4);
            self.check(ps >> 28 & 1 == 0, &format!("Present State {ps:#x}: Sub Command Status is 1 after a Main Command"));
        }
        // ---- 4. ADMA3
        if ver >= HcVer::V410 && (cap_a3 || self.f == HFault::A3Unselected) {
            self.a3_program(ver, hc2);
        }
        std::mem::take(&mut self.errs)
    }

    fn eint_clear(&mut self, what: &str) {
        let e = self.r.rd(EINT, 2);
        self.check(e == 0, &format!("{what}: Error Interrupt Status {e:#06x}"));
        self.r.wr(EINT, 2, e);
    }

    fn adma2_write(&mut self, base: u64, lines: &[Line4], a64: bool, len26: bool) {
        let mut v = Vec::new();
        for l in lines {
            v.extend(line4_bytes(l, a64, len26));
        }
        self.r.mem_wr(base, &v);
    }

    /// ADMA3: three descriptor pairs (CMD25 of two blocks, CMD24 of one block, CMD18 of two blocks read back) and, from 4.20, a last pair without data (CMD13): one
    /// Transfer Complete at the end; then a response error (an out of range read) that stops ADMA3 with Response Error.
    fn a3_program(&mut self, ver: HcVer, hc2: u16) {
        let a64 = hc2 & (1 << 13) != 0;
        let len26 = hc2 & (1 << 10) != 0;
        let pat = |k: u32, n: usize| -> Vec<u8> { (0..n as u32).map(|i| i.wrapping_mul(k).wrapping_add(i >> 4 ^ k) as u8).collect() };
        let (da, db) = (pat(41, 1024), pat(43, 512));
        let (sa, sb, dc) = (HI + 0x20_0000, HI + 0x20_1000, HI + 0x20_4000);
        self.r.mem_wr(sa, &da);
        self.r.mem_wr(sb, &db);
        self.r.wr(HOST_CTRL1, 1, 0x02 | 3 << 3);
        let (list, p1, p2, p3, p4) = (HI + 0x30_0000, HI + 0x30_1000, HI + 0x30_2000, HI + 0x30_3000, HI + 0x30_4000);
        // Transfer Mode of a descriptor: Response Interrupt Disable, Response Error Check Enable, R1 (memory), Auto CMD, direction, multi, block count enable, DMA enable
        let tm = |multi: bool, read: bool, auto: u16, bce: bool, dma: bool| -> u32 {
            let mut v: u16 = 0x100 | 0x80 | auto << 2;
            v |= u16::from(multi) << 5 | u16::from(read) << 4 | u16::from(bce) << 1 | u16::from(dma);
            u32::from(v)
        };
        let cmdreg = |idx: u32, rt: u32, data: bool| -> u32 { idx << 8 | rt | u32::from(data) << 5 | if rt == 2 { 0x18 } else { 0 } };
        let mut desc: Vec<(u64, Vec<u8>)> = Vec::new();
        let mut cnt16_a = 0u32;
        let mut multi_a = true;
        let mut bce_a = true;
        let mut auto_a = 3u16;
        let mut cnt32_a = 2u32;
        match self.f {
            HFault::A3Infinite => bce_a = false,
            HFault::A3Count16 => cnt16_a = 2,
            HFault::A3Auto12 => auto_a = 1,
            _ => {}
        }
        if self.f == HFault::A3Count16 {
            cnt32_a = 0;
        }
        let bsz_a = if self.f == HFault::A3Bsize0 { 0 } else { 512 };
        let _ = &mut multi_a;
        let mut tm_a = tm(multi_a, false, auto_a, bce_a, true);
        if self.f == HFault::A3RespCheckOff {
            tm_a &= !0x180;
        }
        // pair A: CMD25, two blocks, one ADMA2 line of 1024 bytes
        let mut cd = cmd_desc(cnt32_a, bsz_a | cnt16_a << 16, 0x70, cmdreg(25, 2, true) << 16 | tm_a);
        if self.f == HFault::A3IgnoresValid {
            cd[0] &= !1;
        }
        desc.push((p1, cd));
        desc.push((p1 + 32, line4_bytes(&Line4 { valid: true, end: true, int: false, act: ACT_TRAN, len: 1024, addr: sa }, a64, len26)));
        // pair B: CMD24, one block
        desc.push((p2, cmd_desc(1, 512, 0x72, cmdreg(24, 2, true) << 16 | tm(false, false, 0, false, true))));
        desc.push((p2 + 32, line4_bytes(&Line4 { valid: true, end: true, int: false, act: ACT_TRAN, len: 512, addr: sb }, a64, len26)));
        // pair C: CMD18, two blocks read back into one buffer
        desc.push((p3, cmd_desc(2, 512, 0x70, cmdreg(18, 2, true) << 16 | tm(true, true, 3, true, true))));
        desc.push((p3 + 32, line4_bytes(&Line4 { valid: true, end: true, int: false, act: ACT_TRAN, len: 1024, addr: dc }, a64, len26)));
        let mut ptrs = vec![p1, p2, p3];
        // pair D (4.20 only; on 4.10 the no-data command may not be last: the fault run of SDX-H28 does it anyway): CMD13, a Command Descriptor with CDEnd, no data
        if ver >= HcVer::V420 || self.f == HFault::A3NoDataLast {
            desc.push((p4, cmd_desc(0, 0, self.rca << 16, cmdreg(13, 2, false) << 16 | tm(false, false, 0, false, false))));
            ptrs.push(p4);
        }
        for (a, b) in &desc {
            self.r.mem_wr(*a, b);
        }
        let lst = integrated_desc(&ptrs, a64);
        self.r.mem_wr(list, &lst);
        // CMD13 reads Response Error Check: a response error is not expected; Command Complete is disabled (Response Interrupt Disable = 1)
        self.r.wr(NINT, 2, 0xffff);
        if self.f == HFault::A3Unselected {
            self.r.wr(HOST_CTRL1, 1, 0x02);
        }
        self.r.wr(ID_ADDR, 4, list as u32);
        if a64 {
            self.r.wr(ID_ADDR + 4, 4, (list >> 32) as u32);
        } else {
            self.r.wr(ID_ADDR + 4, 4, 0);
        }
        if self.f == HFault::A3Unselected {
            return;
        }
        let ok = self.wait_nint(N_XFER_DONE, 3000) & N_XFER_DONE != 0;
        self.check(ok, "ADMA3 Transfer Complete never set");
        self.eint_clear("ADMA3");
        let cc = self.r.rd(NINT, 2) as u16 & N_CMD_DONE;
        self.check(cc == 0, "Command Complete was set during ADMA3 although Response Interrupt Disable = 1");
        // the data: pair A wrote da at 0x70.., pair B wrote db at 0x72, pair C read 0x70.. back
        let g3 = self.r.mem_rd(dc, 1024);
        self.check(g3 == da, "ADMA3 read-back of pair A / C");
        if ver >= HcVer::V420 {
            let st = self.r.rd(RESPONSE, 4);
            self.check(st >> 9 & 0xf == 4, &format!("ADMA3 CMD13: card status {st:#x} is not the transfer state"));
        }
        self.a3_resp_error(a64, len26);
    }

    /// The response error check during ADMA3 (1.13.4.4, 1.17): a list whose first pair is a CMD13 the test card answers with OUT_OF_RANGE in the R1: Response Error
    /// (Error Interrupt Status D11), ADMA3 stops without Transfer Complete, Command Inhibit (CMD) is held (4.10), Software Reset For CMD Line recovers.
    fn a3_resp_error(&mut self, a64: bool, len26: bool) {
        let (list, pe, pf) = (HI + 0x40_0000, HI + 0x40_1000, HI + 0x40_2000);
        let tm = |multi: bool, read: bool, bce: bool, dma: bool| -> u32 { u32::from(0x180u16 | u16::from(multi) << 5 | u16::from(read) << 4 | u16::from(bce) << 1 | u16::from(dma)) };
        self.r.mem_wr(pe, &cmd_desc(0, 0, self.rca << 16 | 0xe5, (13 << 8 | 2 | 0x18) << 16 | tm(false, false, false, false)));
        self.r.mem_wr(pf, &cmd_desc(1, 512, 0x70, (17 << 8 | 2 | 0x20 | 0x18) << 16 | tm(false, true, false, true)));
        self.r.mem_wr(pf + 32, &line4_bytes(&Line4 { valid: true, end: true, int: false, act: ACT_TRAN, len: 512, addr: HI + 0x41_0000 }, a64, len26));
        self.r.mem_wr(list, &integrated_desc(&[pe, pf], a64));
        self.r.wr(NINT, 2, 0xffff);
        self.r.wr(EINT, 2, 0xffff);
        self.r.wr(ID_ADDR, 4, list as u32);
        self.r.wr(ID_ADDR + 4, 4, if a64 { (list >> 32) as u32 } else { 0 });
        let s = self.wait_nint(N_XFER_DONE, 1000);
        self.check(s & N_ERR != 0 && s & N_XFER_DONE == 0, &format!("ADMA3 response error: Normal Interrupt Status {s:#06x} (Error Interrupt, no Transfer Complete expected)"));
        let e = self.r.rd(EINT, 2) as u16;
        self.check(e & E_RESP != 0, &format!("ADMA3 response error: Error Interrupt Status {e:#06x} has no Response Error (D11)"));
        let st = self.r.rd(RESPONSE, 4);
        self.check(st >> 31 == 1, &format!("ADMA3 response error: the Response register {st:#x} does not hold the error response"));
        let ps = self.r.rd(PRESENT, 4);
        if self.ver_hint >= HcVer::V410 {
            self.check(ps & 1 == 1, &format!("ADMA3 response error: Command Inhibit (CMD) is 0 ({ps:#x}) with a response error status set"));
        }
        // Software Reset For CMD Line clears the response error statuses and Command Inhibit (CMD)
        self.r.wr(SW_RESET, 1, 2);
        let ok = self.poll(SW_RESET, 1, 2, 0, 100);
        self.check(ok, "Software Reset For CMD Line never completed");
        let e = self.r.rd(EINT, 2) as u16;
        self.check(e & E_RESP == 0, &format!("Software Reset For CMD Line left Error Interrupt Status {e:#06x}"));
        let ps = self.r.rd(PRESENT, 4);
        self.check(ps & 1 == 0, &format!("Software Reset For CMD Line left Command Inhibit (CMD) set ({ps:#x})"));
        self.r.wr(EINT, 2, 0xffff);
    }
}

/// Offsets used by the Version 4 program.
pub const ID_ADDR: u32 = 0x78;
pub const HOST_CTRL2: u32 = 0x3E;

/// The card of the Version 4 scenario: a [`PhysDev`](crate::phys::PhysDev) SDHC card that answers a CMD13 whose argument ends in E5h (the stuff bits of CMD13, ignored by a
/// card) with OUT_OF_RANGE (bit 31) in the R1: a deterministic response error for the response error check (defined here).
pub struct ErrDev<D: Dev> {
    pub inner: D,
}

impl<D: Dev> Dev for ErrDev<D> {
    fn command(&mut self, idx: u8, arg: u32, crc_ok: bool) -> Reply {
        let mut r = self.inner.command(idx, arg, crc_ok);
        if idx == 13
            && arg & 0xff == 0xe5
            && let Rsp::F48 { arg: a, .. } = &mut r.rsp
        {
            *a |= 1 << 31;
        }
        r
    }
    fn read_block(&mut self) -> Option<Vec<u8>> {
        self.inner.read_block()
    }
    fn write_len(&self) -> usize {
        self.inner.write_len()
    }
    fn write_block(&mut self, data: &[u8], crc_ok: bool) -> WrAck {
        self.inner.write_block(data, crc_ok)
    }
    fn busy_done(&mut self) {
        self.inner.busy_done();
    }
    fn write_active(&self) -> bool {
        self.inner.write_active()
    }
    fn wide(&self) -> bool {
        self.inner.wide()
    }
    fn dat1(&mut self, in_data: bool) -> Option<bool> {
        self.inner.dat1(in_data)
    }
    fn corrupt_read(&mut self) -> bool {
        self.inner.corrupt_read()
    }
    fn tick(&mut self, t: Ps) {
        self.inner.tick(t);
    }
}
