// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host-side debugger (OpenOCD-like operations) over a [`Jtag`] transport: examine, halt, resume, single step, GPR and CSR
//! access, memory access through abstract commands, the system bus or the Program Buffer, hart arrays, resets, authentication.
//! The scripts follow the spec's debugger appendix B (B.1 DMI access, B.3 halting, B.4 running, B.5 single step, B.6 registers, B.7 /
//! B.8 memory) and obey the debugger-side rules of spec 3.6 and 3.12.2; the checker's `H` rules watch exactly those.

use crate::bench::{IR_LEN, Jtag};
use crate::regs::*;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DbgError {
    /// The DMI scan failed with this `op` status (2 = DM error).
    Dmi(u32),
    /// The abstract command ended with this cmderr.
    Cmd(u32),
    /// The system bus access ended with this sberror (0 = sbbusyerror only).
    Sb(u32),
    Timeout(&'static str),
    Unsupported(&'static str),
    /// A scoreboard check of a scenario failed.
    Check(String),
    AuthRequired,
}

impl fmt::Display for DbgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

pub type Res<T> = Result<T, DbgError>;

/// How memory is accessed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemVia {
    /// Abstract Access Memory command (spec B.7.3).
    Abstract,
    /// System bus access (B.7.1).
    SystemBus,
    /// Program Buffer (B.7.2), words only.
    ProgBuf,
}

/// What `examine` found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TargetInfo {
    pub idcode: u32,
    pub dtm_version: u32,
    pub abits: u32,
    pub idle: u32,
    pub dm_version: u32,
    pub hartsellen: u32,
    pub harts: u32,
    pub datacount: u32,
    pub progbufsize: u32,
    pub impebreak: bool,
    pub sbasize: u32,
    pub sb_access_mask: u32,
    pub hasel: bool,
    pub hasresethaltreq: bool,
    pub hartreset: bool,
    pub abstractauto: bool,
    pub authenticated: bool,
}

pub struct Debugger<J: Jtag> {
    pub j: J,
    pub info: TargetInfo,
    pub xlen: u32,
    /// Idle clocks after every DMI scan (starts at dtmcs.idle, grows when the DTM answers busy).
    pub idle: usize,
    /// Polls before an operation times out.
    pub max_polls: usize,
    cur_ir: Option<u32>,
    abits: u32,
    hart: u32,
    hasel: bool,
}

impl<J: Jtag> Debugger<J> {
    pub fn new(j: J) -> Debugger<J> {
        Debugger { j, info: TargetInfo::default(), xlen: 32, idle: 1, max_polls: 200, cur_ir: None, abits: 7, hart: 0, hasel: false }
    }

    // ---------------------------------------------------------------------------------------------------------- DTM level

    fn select(&mut self, code: u32) {
        if self.cur_ir != Some(code) {
            self.j.ir_scan(code, IR_LEN);
            self.cur_ir = Some(code);
        }
    }

    /// Read IDCODE (the instruction after a TAP reset) and `dtmcs`.
    pub fn dtm_reset(&mut self) {
        self.j.reset();
        self.cur_ir = Some(ir::IDCODE);
    }

    pub fn idcode(&mut self) -> u32 {
        self.select(ir::IDCODE);
        self.j.dr_scan(0, 32) as u32
    }

    pub fn dtmcs(&mut self) -> Dtmcs {
        self.select(ir::DTMCS);
        Dtmcs(self.j.dr_scan(0, 32) as u32)
    }

    /// Write `dtmcs` (dmireset / dmihardreset) and return the value it captured.
    pub fn dtmcs_write(&mut self, v: u32) -> Dtmcs {
        self.select(ir::DTMCS);
        Dtmcs(self.j.dr_scan(u64::from(v), 32) as u32)
    }

    fn dmi_scan(&mut self, op: u32, a: u32, d: u32) -> (u32, u32) {
        self.select(ir::DMI);
        let n = self.abits as usize + 34;
        let r = self.j.dr_scan(u64::from(a) << 34 | u64::from(d) << 2 | u64::from(op), n);
        self.j.idle(self.idle);
        ((r & 3) as u32, (r >> 2) as u32)
    }

    /// One DMI operation with the busy handling of spec 6.1.5 / B.1: the operation is issued, its result collected with a nop scan; a
    /// busy answer clears the sticky status (`dmireset`), adds idle clocks and collects the result again.
    pub fn dmi_op(&mut self, op: u32, a: u32, d: u32) -> Res<u32> {
        let mut issued = false;
        for _ in 0..16 {
            if !issued {
                let (st, _) = self.dmi_scan(op, a, d);
                match st {
                    0 => issued = true,
                    3 => {
                        self.dtmcs_write(Dtmcs::DMIRESET);
                        self.idle += 2;
                        continue;
                    }
                    s => {
                        self.dtmcs_write(Dtmcs::DMIRESET);
                        return Err(DbgError::Dmi(s));
                    }
                }
            }
            let (st, data) = self.dmi_scan(0, 0, 0);
            match st {
                0 => return Ok(data),
                3 => {
                    self.dtmcs_write(Dtmcs::DMIRESET);
                    self.idle += 2;
                }
                s => {
                    self.dtmcs_write(Dtmcs::DMIRESET);
                    return Err(DbgError::Dmi(s));
                }
            }
        }
        Err(DbgError::Timeout("dmi busy"))
    }

    pub fn dmi_read(&mut self, a: u32) -> Res<u32> {
        self.dmi_op(1, a, 0)
    }

    pub fn dmi_write(&mut self, a: u32, v: u32) -> Res<()> {
        self.dmi_op(2, a, v).map(|_| ())
    }

    // ----------------------------------------------------------------------------------------------------------- examine

    /// Reset the TAP, read IDCODE and `dtmcs`, activate the DM and discover its features (spec 3.3, 3.12). Authentication, if
    /// required, must follow ([`Debugger::authenticate`]) before the hart-related fields are valid.
    pub fn examine(&mut self) -> Res<TargetInfo> {
        self.dtm_reset();
        let mut i = TargetInfo { idcode: self.idcode(), ..TargetInfo::default() };
        let d = self.dtmcs();
        self.dtmcs_write(Dtmcs::DMIHARDRESET);
        i.dtm_version = d.version();
        i.abits = d.abits();
        i.idle = d.idle();
        self.abits = d.abits();
        self.idle = d.idle() as usize + 1;
        // dmactive: pulse low then high (a debugger "may pulse this bit low to get the Debug Module into a known state", 3.12.2)
        self.dmi_write(addr::DMCONTROL, 0)?;
        self.dmi_write(addr::DMCONTROL, 1)?;
        let st = DmStatus(self.dmi_read(addr::DMSTATUS)?);
        i.dm_version = st.version();
        i.authenticated = st.authenticated();
        self.info = i.clone();
        if !st.authenticated() {
            return Ok(i);
        }
        self.examine_dm()
    }

    /// The discovery that needs an authenticated DM.
    pub fn examine_dm(&mut self) -> Res<TargetInfo> {
        let mut i = self.info.clone();
        let st = DmStatus(self.dmi_read(addr::DMSTATUS)?);
        i.authenticated = st.authenticated();
        i.impebreak = st.impebreak();
        i.hasresethaltreq = st.hasresethaltreq();
        // HARTSELLEN: write all ones to hartsel, read back (3.3)
        let all = DmControl { hartsel: 0xfffff, dmactive: true, ..DmControl::default() };
        self.dmi_write(addr::DMCONTROL, all.pack())?;
        let hs = DmControl::unpack(self.dmi_read(addr::DMCONTROL)?).hartsel;
        i.hartsellen = 32 - hs.leading_zeros();
        // enumerate the harts: select each until anynonexistent
        let mut n = 0;
        while n <= hs {
            self.select_hart(n)?;
            if DmStatus(self.dmi_read(addr::DMSTATUS)?).anynonexistent() {
                break;
            }
            n += 1;
        }
        i.harts = n;
        self.select_hart(0)?;
        // hart array mask: set hasel and read back
        let c = DmControl { hasel: true, dmactive: true, ..DmControl::default() };
        self.dmi_write(addr::DMCONTROL, c.pack())?;
        i.hasel = DmControl::unpack(self.dmi_read(addr::DMCONTROL)?).hasel;
        self.dmi_write(addr::DMCONTROL, DmControl { dmactive: true, ..DmControl::default() }.pack())?;
        // hartreset: write 1, read back, then 0
        self.dmi_write(addr::DMCONTROL, DmControl { hartreset: true, dmactive: true, ..DmControl::default() }.pack())?;
        i.hartreset = DmControl::unpack(self.dmi_read(addr::DMCONTROL)?).hartreset;
        self.dmi_write(addr::DMCONTROL, DmControl { dmactive: true, ..DmControl::default() }.pack())?;
        let cs = AbstractCs(self.dmi_read(addr::ABSTRACTCS)?);
        i.datacount = cs.datacount();
        i.progbufsize = cs.progbufsize();
        // abstractauto: set a bit, read back
        self.dmi_write(addr::ABSTRACTAUTO, 1)?;
        i.abstractauto = self.dmi_read(addr::ABSTRACTAUTO)? & 1 != 0;
        self.dmi_write(addr::ABSTRACTAUTO, 0)?;
        let sb = Sbcs(self.dmi_read(addr::SBCS)?);
        i.sbasize = sb.sbasize();
        i.sb_access_mask = sb.0 & 0x1f;
        self.info = i.clone();
        Ok(i)
    }

    /// Authenticate with `key` (the scheme is defined by the DM; the reference DM unlocks on a write of its key to `authdata`).
    pub fn authenticate(&mut self, key: u32) -> Res<()> {
        self.dmi_write(addr::AUTHDATA, key)?;
        for _ in 0..self.max_polls {
            let st = DmStatus(self.dmi_read(addr::DMSTATUS)?);
            if st.authenticated() {
                self.info.authenticated = true;
                return Ok(());
            }
            if !st.authbusy() {
                return Err(DbgError::AuthRequired);
            }
        }
        Err(DbgError::Timeout("authentication"))
    }

    // ----------------------------------------------------------------------------------------------------------- run control

    fn ctl(&self) -> DmControl {
        DmControl { hartsel: self.hart, hasel: self.hasel, dmactive: true, ..DmControl::default() }
    }

    pub fn select_hart(&mut self, h: u32) -> Res<()> {
        self.hart = h;
        self.dmi_write(addr::DMCONTROL, self.ctl().pack())
    }

    pub fn status(&mut self) -> Res<DmStatus> {
        Ok(DmStatus(self.dmi_read(addr::DMSTATUS)?))
    }

    fn poll_status(&mut self, what: &'static str, f: impl Fn(DmStatus) -> bool) -> Res<()> {
        for _ in 0..self.max_polls {
            if f(self.status()?) {
                return Ok(());
            }
        }
        Err(DbgError::Timeout(what))
    }

    /// Halt the selected hart(s): set haltreq, wait for allhalted, clear haltreq (B.3).
    pub fn halt(&mut self) -> Res<()> {
        self.dmi_write(addr::DMCONTROL, DmControl { haltreq: true, ..self.ctl() }.pack())?;
        let r = self.poll_status("halt", |s| s.allhalted());
        self.dmi_write(addr::DMCONTROL, self.ctl().pack())?;
        r
    }

    /// Resume the selected hart(s): resumereq, wait for allresumeack, clear resumereq (B.4).
    pub fn resume(&mut self) -> Res<()> {
        self.dmi_write(addr::DMCONTROL, DmControl { resumereq: true, ..self.ctl() }.pack())?;
        let r = self.poll_status("resume", |s| s.allresumeack());
        self.dmi_write(addr::DMCONTROL, self.ctl().pack())?;
        r
    }

    /// Single step (B.5): dcsr.step, resume, wait until the hart is halted again, clear dcsr.step. Returns the new dpc.
    pub fn step(&mut self) -> Res<u32> {
        let dcsr = self.read_csr(csr::DCSR)?;
        self.write_csr(csr::DCSR, dcsr | Dcsr::STEP)?;
        self.resume()?;
        let r = self.poll_status("step", |s| s.allhalted());
        self.write_csr(csr::DCSR, dcsr & !Dcsr::STEP)?;
        r?;
        self.read_csr(csr::DPC)
    }

    /// Continue until the next halt (ebreak, breakpoint): resume and wait for allhalted.
    pub fn run_until_halt(&mut self) -> Res<()> {
        self.resume()?;
        self.poll_status("run", |s| s.allhalted())
    }

    pub fn halted(&mut self) -> Res<bool> {
        Ok(self.status()?.allhalted())
    }

    // ------------------------------------------------------------------------------------------------------ abstract commands

    pub fn wait_cmd(&mut self) -> Res<()> {
        for _ in 0..self.max_polls {
            let cs = AbstractCs(self.dmi_read(addr::ABSTRACTCS)?);
            if !cs.busy() {
                if cs.cmderr() != 0 {
                    self.dmi_write(addr::ABSTRACTCS, 7 << 8)?;
                    return Err(DbgError::Cmd(cs.cmderr()));
                }
                return Ok(());
            }
        }
        Err(DbgError::Timeout("abstract command"))
    }

    pub fn run_command(&mut self, c: u32) -> Res<()> {
        self.dmi_write(addr::COMMAND, c)?;
        self.wait_cmd()
    }

    /// Read abstract register `regno` (32-bit, spec 3.6.1.1).
    pub fn read_reg(&mut self, regno: u32) -> Res<u32> {
        self.run_command(cmd::access_register(2, false, false, true, false, regno))?;
        self.dmi_read(addr::DATA0)
    }

    pub fn write_reg(&mut self, regno: u32, v: u32) -> Res<()> {
        self.dmi_write(addr::DATA0, v)?;
        self.run_command(cmd::access_register(2, false, false, true, true, regno))
    }

    pub fn read_gpr(&mut self, n: u32) -> Res<u32> {
        self.read_reg(REGNO_GPR0 + n)
    }

    pub fn write_gpr(&mut self, n: u32, v: u32) -> Res<()> {
        self.write_reg(REGNO_GPR0 + n, v)
    }

    fn progbuf_words(&mut self, words: &[u32]) -> Res<()> {
        for (i, w) in words.iter().enumerate() {
            self.dmi_write(addr::PROGBUF0 + i as u32, *w)?;
        }
        // the program must end with ebreak, explicit or implied (3.7)
        let (n, size) = (words.len() as u32, self.info.progbufsize);
        if n > size || (n == size && !self.info.impebreak) {
            return Err(DbgError::Unsupported("program buffer too small"));
        }
        // an implied ebreak only follows the LAST word of the buffer: a shorter program needs its own
        if n < size {
            self.dmi_write(addr::PROGBUF0 + n, 0x0010_0073)?;
        }
        Ok(())
    }

    /// Read a CSR: abstract command, or through the Program Buffer when the DM does not support CSR access (cmderr 2; B.6.2).
    pub fn read_csr(&mut self, c: u16) -> Res<u32> {
        match self.read_reg(u32::from(c)) {
            Err(DbgError::Cmd(cmderr::NOT_SUPPORTED)) if self.info.progbufsize > 0 => {
                let s0 = self.read_gpr(8)?;
                self.progbuf_words(&[u32::from(c) << 20 | 2 << 12 | 8 << 7 | 0x73])?; // csrrs s0, csr, x0
                self.run_command(cmd::access_register(2, false, true, false, false, 0))?;
                let v = self.read_gpr(8)?;
                self.write_gpr(8, s0)?;
                Ok(v)
            }
            r => r,
        }
    }

    pub fn write_csr(&mut self, c: u16, v: u32) -> Res<()> {
        match self.write_reg(u32::from(c), v) {
            Err(DbgError::Cmd(cmderr::NOT_SUPPORTED)) if self.info.progbufsize > 0 => {
                let s0 = self.read_gpr(8)?;
                self.write_gpr(8, v)?;
                self.progbuf_words(&[u32::from(c) << 20 | 8 << 15 | 1 << 12 | 0x73])?; // csrrw x0, csr, s0
                self.run_command(cmd::access_register(2, false, true, false, false, 0))?;
                self.write_gpr(8, s0)
            }
            r => r,
        }
    }

    pub fn read_pc(&mut self) -> Res<u32> {
        self.read_csr(csr::DPC)
    }

    /// All 32 GPRs.
    pub fn read_gprs(&mut self) -> Res<[u32; 32]> {
        let mut r = [0; 32];
        for (i, x) in r.iter_mut().enumerate() {
            *x = self.read_gpr(i as u32)?;
        }
        Ok(r)
    }

    /// Probe XLEN: a 64-bit access of s0 fails with "not supported" on a 32-bit hart (halted hart required).
    pub fn probe_xlen(&mut self) -> Res<u32> {
        self.xlen = match self.run_command(cmd::access_register(3, false, false, true, false, REGNO_GPR0 + 8)) {
            Ok(()) => 64,
            Err(DbgError::Cmd(cmderr::NOT_SUPPORTED)) => 32,
            Err(e) => return Err(e),
        };
        Ok(self.xlen)
    }

    /// Quick Access (spec 3.6.1.2): halt, run the Program Buffer, resume.
    pub fn quick_access(&mut self) -> Res<()> {
        self.run_command(cmd::quick_access())
    }

    /// The cmderr after an arbitrary raw command, for the negative tests: returns (cmderr) without clearing it.
    pub fn raw_command(&mut self, c: u32) -> Res<u32> {
        self.dmi_write(addr::COMMAND, c)?;
        for _ in 0..self.max_polls {
            let cs = AbstractCs(self.dmi_read(addr::ABSTRACTCS)?);
            if !cs.busy() {
                return Ok(cs.cmderr());
            }
        }
        Err(DbgError::Timeout("abstract command"))
    }

    pub fn clear_cmderr(&mut self) -> Res<()> {
        self.dmi_write(addr::ABSTRACTCS, 7 << 8)
    }

    // ------------------------------------------------------------------------------------------------------------- memory

    /// Read `count` elements of `1 << size` bytes starting at `a` (size 0, 1, 2; the values are zero-extended).
    pub fn read_mem(&mut self, a: u32, size: u32, count: usize, via: MemVia) -> Res<Vec<u32>> {
        match via {
            MemVia::Abstract => self.read_mem_abstract(a, size, count),
            MemVia::SystemBus => self.read_mem_sb(a, size, count),
            MemVia::ProgBuf => self.read_mem_progbuf(a, size, count),
        }
    }

    pub fn write_mem(&mut self, a: u32, size: u32, data: &[u32], via: MemVia) -> Res<()> {
        match via {
            MemVia::Abstract => self.write_mem_abstract(a, size, data),
            MemVia::SystemBus => self.write_mem_sb(a, size, data),
            MemVia::ProgBuf => self.write_mem_progbuf(a, size, data),
        }
    }

    fn read_mem_abstract(&mut self, a: u32, size: u32, count: usize) -> Res<Vec<u32>> {
        let mut out = Vec::with_capacity(count);
        self.dmi_write(addr::DATA0 + 1, a)?;
        let c = cmd::access_memory(false, size, true, false);
        if self.info.abstractauto && count > 2 {
            // B.7.3: a read of data0 re-executes the command; the last element is read after switching abstractauto off
            self.run_command(c)?;
            self.dmi_write(addr::ABSTRACTAUTO, 1)?;
            for _ in 0..count - 1 {
                out.push(self.dmi_read(addr::DATA0)?);
                self.wait_cmd()?;
            }
            self.dmi_write(addr::ABSTRACTAUTO, 0)?;
            out.push(self.dmi_read(addr::DATA0)?);
        } else {
            for _ in 0..count {
                self.run_command(c)?;
                out.push(self.dmi_read(addr::DATA0)?);
            }
        }
        Ok(out)
    }

    fn write_mem_abstract(&mut self, a: u32, size: u32, data: &[u32]) -> Res<()> {
        self.dmi_write(addr::DATA0 + 1, a)?;
        let c = cmd::access_memory(false, size, true, true);
        for &v in data {
            self.dmi_write(addr::DATA0, v)?;
            self.run_command(c)?;
        }
        Ok(())
    }

    fn sb_wait(&mut self) -> Res<Sbcs> {
        for _ in 0..self.max_polls {
            let s = Sbcs(self.dmi_read(addr::SBCS)?);
            if !s.sbbusy() {
                return Ok(s);
            }
        }
        Err(DbgError::Timeout("system bus"))
    }

    fn sb_check(&mut self) -> Res<()> {
        let s = self.sb_wait()?;
        if s.sberror() != 0 || s.sbbusyerror() {
            self.dmi_write(addr::SBCS, 7 << 12 | 1 << 22)?;
            return Err(DbgError::Sb(s.sberror()));
        }
        Ok(())
    }

    fn read_mem_sb(&mut self, a: u32, size: u32, count: usize) -> Res<Vec<u32>> {
        let mut out = Vec::with_capacity(count);
        // B.7.1: readonaddr + readondata + autoincrement; the last element is read with them switched off
        self.dmi_write(addr::SBCS, Sbcs::write_value(true, size, true, true, false))?;
        self.dmi_write(addr::SBADDRESS0, a)?;
        for i in 0..count {
            self.sb_wait()?;
            if i + 1 == count {
                self.dmi_write(addr::SBCS, Sbcs::write_value(false, size, false, false, false))?;
            }
            out.push(self.dmi_read(addr::SBDATA0)?);
        }
        self.sb_check()?;
        let mask = if size >= 2 { u32::MAX } else { (1u32 << (8 << size)) - 1 };
        Ok(out.into_iter().map(|v| v & mask).collect())
    }

    fn write_mem_sb(&mut self, a: u32, size: u32, data: &[u32]) -> Res<()> {
        self.dmi_write(addr::SBCS, Sbcs::write_value(false, size, true, false, false))?;
        self.dmi_write(addr::SBADDRESS0, a)?;
        for &v in data {
            self.sb_wait()?;
            self.dmi_write(addr::SBDATA0, v)?;
        }
        self.sb_check()
    }

    fn read_mem_progbuf(&mut self, a: u32, size: u32, count: usize) -> Res<Vec<u32>> {
        if size != 2 {
            return Err(DbgError::Unsupported("program buffer memory access: words only"));
        }
        // B.7.2: s0 = address; lw s1, 0(s0); addi s0, s0, 4; ebreak
        let (s0, s1) = (self.read_gpr(8)?, self.read_gpr(9)?);
        self.progbuf_words(&[0x0004_2483, 0x0044_0413])?;
        self.write_gpr(8, a)?;
        let mut out = Vec::new();
        for i in 0..count {
            self.run_command(cmd::access_register(2, false, true, false, false, 0))?;
            let _ = i;
            out.push(self.read_gpr(9)?);
        }
        self.write_gpr(8, s0)?;
        self.write_gpr(9, s1)?;
        Ok(out)
    }

    fn write_mem_progbuf(&mut self, a: u32, size: u32, data: &[u32]) -> Res<()> {
        if size != 2 {
            return Err(DbgError::Unsupported("program buffer memory access: words only"));
        }
        // s0 = address, s1 = data; sw s1, 0(s0); addi s0, s0, 4; ebreak
        let (s0, s1) = (self.read_gpr(8)?, self.read_gpr(9)?);
        self.progbuf_words(&[0x0094_2023, 0x0044_0413])?;
        self.write_gpr(8, a)?;
        for &v in data {
            self.write_gpr(9, v)?;
            self.run_command(cmd::access_register(2, false, true, false, false, 0))?;
        }
        self.write_gpr(8, s0)?;
        self.write_gpr(9, s1)?;
        Ok(())
    }

    // -------------------------------------------------------------------------------------------------- hart arrays, resets

    /// Select the harts in `mask_harts` through the hart array mask (spec 3.3.2) on top of hartsel; empty clears hasel.
    pub fn select_mask(&mut self, harts: &[u32]) -> Res<()> {
        if harts.is_empty() {
            self.hasel = false;
            return self.dmi_write(addr::DMCONTROL, self.ctl().pack());
        }
        let words = harts.iter().map(|h| h / 32).max().unwrap_or(0) + 1;
        for w in 0..words {
            let mut m = 0u32;
            for h in harts.iter().filter(|h| *h / 32 == w) {
                m |= 1 << (h % 32);
            }
            self.dmi_write(addr::HAWINDOWSEL, w)?;
            self.dmi_write(addr::HAWINDOW, m)?;
        }
        self.hasel = true;
        self.dmi_write(addr::DMCONTROL, self.ctl().pack())
    }

    /// System reset through ndmreset (spec 3.2), optionally halting the harts out of reset through haltreq.
    pub fn ndmreset(&mut self, halt_after: bool) -> Res<()> {
        if halt_after {
            self.dmi_write(addr::DMCONTROL, DmControl { haltreq: true, ..self.ctl() }.pack())?;
        }
        self.dmi_write(addr::DMCONTROL, DmControl { haltreq: halt_after, ndmreset: true, ..self.ctl() }.pack())?;
        self.dmi_write(addr::DMCONTROL, DmControl { haltreq: halt_after, ..self.ctl() }.pack())?;
        if halt_after {
            self.poll_status("halt after reset", |s| s.allhalted())?;
            self.dmi_write(addr::DMCONTROL, self.ctl().pack())?;
        }
        Ok(())
    }

    /// Hart reset (hartreset 1 then 0); `resethalt` also sets the halt-on-reset request first (and clears it afterwards).
    pub fn hart_reset(&mut self, resethalt: bool) -> Res<()> {
        if resethalt {
            self.dmi_write(addr::DMCONTROL, DmControl { setresethaltreq: true, ..self.ctl() }.pack())?;
        }
        self.dmi_write(addr::DMCONTROL, DmControl { hartreset: true, ..self.ctl() }.pack())?;
        self.dmi_write(addr::DMCONTROL, self.ctl().pack())?;
        if resethalt {
            self.poll_status("halt after hart reset", |s| s.allhalted())?;
            self.dmi_write(addr::DMCONTROL, DmControl { clrresethaltreq: true, ..self.ctl() }.pack())?;
        }
        Ok(())
    }

    /// Wait for the selected harts to report havereset, then acknowledge it.
    pub fn ack_havereset(&mut self) -> Res<()> {
        self.poll_status("havereset", |s| s.anyhavereset())?;
        self.dmi_write(addr::DMCONTROL, DmControl { ackhavereset: true, ..self.ctl() }.pack())?;
        let r = self.poll_status("havereset cleared", |s| !s.anyhavereset());
        self.dmi_write(addr::DMCONTROL, self.ctl().pack())?;
        r
    }

    pub fn haltsum0(&mut self) -> Res<u32> {
        self.dmi_read(addr::HALTSUM0)
    }
}
