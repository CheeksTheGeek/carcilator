// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scripted debugger scenarios that run unchanged against the Rust reference target (over [`crate::bench::Bench`]) and against the
//! SV reference DTM / DM under Carcilator (through the foreign module, same [`Jtag`] trait). Every step is a scoreboard check of the
//! value the debugger reads back; what the DM does not offer (found by `examine`) is skipped, so the same script serves DMs of
//! different size. The RAM at [`RAM`] and the reset vector [`RESET_PC`] are the common contract of both references.

use crate::bench::Jtag;
use crate::debugger::{DbgError, Debugger, MemVia, Res};
use crate::regs::*;

/// Base of the RAM both reference targets provide (16 KiB) and the hart reset vector.
pub const RAM: u32 = 0x8000_0000;
pub const RESET_PC: u32 = 0x8000_0000;

/// What the scenario may exercise.
#[derive(Clone, Debug, Default)]
pub struct Opts {
    /// Authentication key (the DM is locked until it is written to authdata).
    pub auth_key: Option<u32>,
    /// Provoke "busy" conditions (needs a DM whose commands / bus accesses take longer than one DMI scan).
    pub busy: bool,
}

pub fn check(c: bool, msg: impl Into<String>) -> Res<()> {
    if c { Ok(()) } else { Err(DbgError::Check(msg.into())) }
}

fn eq(what: &str, got: u32, want: u32) -> Res<()> {
    check(got == want, format!("{what}: got {got:#x}, expected {want:#x}"))
}

/// A nop sled with a self loop at its end, written to RAM through the system bus (or the abstract access memory command).
pub fn load_sled<J: Jtag>(d: &mut Debugger<J>, words: usize) -> Res<()> {
    let mut v = vec![0x0000_0013u32; words];
    v.push(0x0000_006f);
    let via = if d.info.sbasize != 0 { MemVia::SystemBus } else { MemVia::Abstract };
    d.write_mem(RAM, 2, &v, via)
}

/// Examine, halt hart 0 and exercise registers, CSRs and memory.
pub fn basic<J: Jtag>(d: &mut Debugger<J>, o: &Opts) -> Res<()> {
    let i = d.examine()?;
    if !i.authenticated {
        let key = o.auth_key.ok_or(DbgError::AuthRequired)?;
        d.authenticate(key)?;
        d.examine_dm()?;
    }
    check(i.dm_version == 2 && i.dtm_version == 1, "versions")?;
    d.select_hart(0)?;
    d.halt()?;
    let dcsr = Dcsr(d.read_csr(csr::DCSR)?);
    eq("xdebugver", dcsr.xdebugver(), 4)?;
    eq("cause after haltreq", dcsr.cause(), cause::HALTREQ)?;
    // the code: a sled of nops ending in a self loop; the hart resumes at dpc
    load_sled(d, 32)?;
    d.write_csr(csr::DPC, RESET_PC)?;
    eq("dpc written", d.read_csr(csr::DPC)?, RESET_PC)?;
    d.probe_xlen()?;
    // GPRs: a pattern per register, read back in reverse order
    for r in 1..32u32 {
        d.write_gpr(r, 0x0101_0101u32.wrapping_mul(r) ^ 0xa5a5_5a5a)?;
    }
    for r in (1..32u32).rev() {
        eq(&format!("x{r}"), d.read_gpr(r)?, 0x0101_0101u32.wrapping_mul(r) ^ 0xa5a5_5a5a)?;
    }
    eq("x0", d.read_gpr(0)?, 0)?;
    d.write_gpr(0, 0xffff_ffff)?;
    eq("x0 after write", d.read_gpr(0)?, 0)?;
    d.write_csr(csr::MSCRATCH, 0x600d_f00d)?;
    eq("mscratch", d.read_csr(csr::MSCRATCH)?, 0x600d_f00d)?;
    // memory, three sizes, abstract and system bus
    let a = RAM + 0x1000;
    let words: Vec<u32> = (0..8).map(|k| 0x0f1e_2d3cu32.rotate_left(k * 5) ^ k).collect();
    d.write_mem(a, 2, &words, MemVia::Abstract)?;
    check(d.read_mem(a, 2, 8, MemVia::Abstract)? == words, "abstract write / read")?;
    if d.info.sbasize != 0 {
        check(d.read_mem(a, 2, 8, MemVia::SystemBus)? == words, "abstract write, system bus read")?;
        d.write_mem(a + 0x100, 2, &words, MemVia::SystemBus)?;
        check(d.read_mem(a + 0x100, 2, 8, MemVia::Abstract)? == words, "system bus write, abstract read")?;
        check(d.read_mem(a + 0x100, 2, 8, MemVia::SystemBus)? == words, "system bus write / read")?;
        if d.info.sb_access_mask & 3 == 3 {
            d.write_mem(a + 0x200, 2, &[0x4433_2211], MemVia::SystemBus)?;
            check(d.read_mem(a + 0x200, 0, 4, MemVia::SystemBus)? == vec![0x11, 0x22, 0x33, 0x44], "sb bytes")?;
            check(d.read_mem(a + 0x202, 1, 1, MemVia::SystemBus)? == vec![0x4433], "sb half")?;
        }
    }
    d.write_mem(a + 0x300, 0, &[0xab], MemVia::Abstract)?;
    check(d.read_mem(a + 0x300, 0, 1, MemVia::Abstract)? == vec![0xab], "abstract byte")?;
    if d.info.progbufsize >= 3 {
        d.write_mem(a + 0x400, 2, &words, MemVia::ProgBuf)?;
        check(d.read_mem(a + 0x400, 2, 8, MemVia::ProgBuf)? == words, "program buffer memory")?;
    }
    eq("haltsum0", d.haltsum0()? & 1, 1)?;
    Ok(())
}

/// Commands and bus accesses that must fail, and the error handling around them.
pub fn errors<J: Jtag>(d: &mut Debugger<J>, o: &Opts) -> Res<()> {
    basic(d, o)?;
    let a = RAM + 0x1000;
    // a register that does not exist
    check(d.read_reg(0x1040) == Err(DbgError::Cmd(cmderr::EXCEPTION)), "no such register: cmderr 3")?;
    // 64-bit access on a 32-bit hart; a reserved aarsize
    check(d.run_command(cmd::access_register(3, false, false, true, false, REGNO_GPR0 + 5)) == Err(DbgError::Cmd(cmderr::NOT_SUPPORTED)), "aarsize 3")?;
    check(d.run_command(cmd::access_register(5, false, false, true, false, REGNO_GPR0 + 5)) == Err(DbgError::Cmd(cmderr::NOT_SUPPORTED)), "aarsize 5")?;
    // a reserved command type, then a command that is ignored while cmderr is set
    eq("cmdtype 7", d.raw_command(7 << 24)?, cmderr::NOT_SUPPORTED)?;
    d.dmi_write(addr::ABSTRACTCS, 0)?; // writing 0s does not clear cmderr (R/W1C)
    eq("cmderr after writing 0", d.dmi_read(addr::ABSTRACTCS)? >> 8 & 7, cmderr::NOT_SUPPORTED)?;
    d.write_gpr(7, 0x1234).err();
    d.clear_cmderr()?;
    d.write_gpr(7, 0x2222)?;
    eq("x7", d.read_gpr(7)?, 0x2222)?;
    // a second error does not overwrite the first
    eq("first error", d.raw_command(7 << 24)?, cmderr::NOT_SUPPORTED)?;
    eq("second error keeps the first", d.raw_command(cmd::access_register(2, false, false, true, false, 0x1040))?, cmderr::NOT_SUPPORTED)?;
    d.clear_cmderr()?;
    // abstract memory: misaligned
    check(d.read_mem(a + 2, 2, 1, MemVia::Abstract) == Err(DbgError::Cmd(cmderr::BUS)), "misaligned abstract access: cmderr 5")?;
    if d.info.sbasize != 0 {
        check(d.read_mem(a + 1, 2, 1, MemVia::SystemBus) == Err(DbgError::Sb(sberror::ALIGNMENT)), "misaligned bus access")?;
        check(d.read_mem(0x1000_0000, 2, 1, MemVia::SystemBus) == Err(DbgError::Sb(sberror::BAD_ADDRESS)), "bad bus address")?;
        // unsupported access size: not performed, sberror 4; and while sberror is set nothing starts
        d.dmi_write(addr::SBCS, Sbcs::write_value(false, 4, false, false, false))?;
        d.dmi_write(addr::SBADDRESS0, a)?;
        d.dmi_write(addr::SBDATA0, 0x1111_1111)?;
        eq("sberror", Sbcs(d.dmi_read(addr::SBCS)?).sberror(), sberror::SIZE)?;
        d.dmi_write(addr::SBCS, Sbcs::write_value(false, 2, false, false, false))?;
        d.dmi_write(addr::SBDATA0, 0x2222_2222)?; // inhibited by sberror
        d.dmi_write(addr::SBCS, 7 << 12)?;
        eq("sberror cleared", Sbcs(d.dmi_read(addr::SBCS)?).sberror(), 0)?;
        check(d.read_mem(a, 2, 1, MemVia::SystemBus)?[0] != 0x2222_2222, "the inhibited write did not happen")?;
        // sbreadonaddr without sbreadondata: one read per address write, no auto increment
        d.dmi_write(addr::SBCS, Sbcs::write_value(true, 2, false, false, true))?;
        d.dmi_write(addr::SBADDRESS0, a)?;
        let v0 = d.dmi_read(addr::SBDATA0)?;
        d.dmi_write(addr::SBADDRESS0, a + 4)?;
        let v1 = d.dmi_read(addr::SBDATA0)?;
        check(d.read_mem(a, 2, 2, MemVia::Abstract)? == vec![v0, v1], "sbreadonaddr")?;
        d.dmi_write(addr::SBCS, Sbcs::write_value(false, 2, false, false, false))?;
    }
    Ok(())
}

/// Single step from the reset vector, breakpoints off, resume and halt again.
pub fn run_control<J: Jtag>(d: &mut Debugger<J>, o: &Opts) -> Res<()> {
    basic(d, o)?;
    // hart reset with halt-on-reset (or a system reset with haltreq): the hart halts at the reset vector before its first instruction
    if d.info.hartreset && d.info.hasresethaltreq {
        d.hart_reset(true)?;
        d.ack_havereset()?;
        let c = Dcsr(d.read_csr(csr::DCSR)?).cause();
        check(c == cause::RESETHALTREQ || c == cause::HALTREQ, format!("cause after halt-on-reset: {c}"))?;
    } else {
        d.ndmreset(true)?;
        d.ack_havereset()?;
    }
    eq("pc at the reset vector", d.read_pc()?, RESET_PC)?;
    for k in 1..=4u32 {
        eq("dpc after step", d.step()?, RESET_PC + 4 * k)?;
        eq("cause after step", Dcsr(d.read_csr(csr::DCSR)?).cause(), cause::STEP)?;
    }
    d.resume()?;
    check(!d.halted()?, "running after resume")?;
    d.halt()?;
    check(d.read_pc()? > RESET_PC + 16, "the hart ran")?;
    // dpc can be changed: the hart resumes there
    d.write_csr(csr::DPC, RESET_PC + 8)?;
    eq("dpc written", d.read_csr(csr::DPC)?, RESET_PC + 8)?;
    d.resume()?;
    d.halt()?;
    // a system reset
    d.ndmreset(true)?;
    d.ack_havereset()?;
    eq("pc after ndmreset", d.read_pc()?, RESET_PC)?;
    d.resume()?;
    Ok(())
}

/// Several harts through the hart array mask and per-hart access.
pub fn harts<J: Jtag>(d: &mut Debugger<J>, o: &Opts) -> Res<()> {
    basic(d, o)?;
    d.resume()?;
    if d.info.hasel && d.info.harts > 1 {
        let n = d.info.harts.min(4);
        let all: Vec<u32> = (1..n).collect();
        d.select_hart(0)?;
        d.select_mask(&all)?;
        d.halt()?;
        eq("haltsum0", d.haltsum0()?, (1 << n) - 1)?;
        check(d.status()?.allhalted(), "all selected harts halted")?;
        d.select_mask(&[])?;
        for h in 0..n {
            d.select_hart(h)?;
            d.write_gpr(5, 0x100 + h)?;
        }
        for h in 0..n {
            d.select_hart(h)?;
            eq("per-hart x5", d.read_gpr(5)?, 0x100 + h)?;
        }
        d.select_hart(0)?;
        d.select_mask(&all)?;
        d.resume()?;
        check(d.status()?.allrunning(), "all selected harts running")?;
        d.select_mask(&[])?;
        d.select_hart(0)?;
    }
    // a hart beyond the existing ones
    let h = d.info.harts;
    if h < (1 << d.info.hartsellen) {
        d.select_hart(h)?;
        check(d.status()?.anynonexistent(), "nonexistent hart")?;
        d.select_hart(0)?;
    }
    Ok(())
}

/// The register-level behaviours of the Debug Module: unimplemented registers, data retention, abstractauto, dmactive.
pub fn registers<J: Jtag>(d: &mut Debugger<J>, o: &Opts) -> Res<()> {
    basic(d, o)?;
    for a in [0x00, 0x03, 0x1e, 0x1f, 0x31, 0x36, 0x41, 0x7f] {
        eq(&format!("unimplemented register {a:#x}"), d.dmi_read(a)?, 0)?;
    }
    let _ = d.dmi_read(addr::HARTINFO)?;
    // hartsel read back
    d.dmi_write(addr::DMCONTROL, DmControl { hartsel: 1, dmactive: true, ..DmControl::default() }.pack())?;
    let r = DmControl::unpack(d.dmi_read(addr::DMCONTROL)?);
    check(r.hartsel & !1 == 0, "hartsel readback")?;
    d.select_hart(0)?;
    // write-only dmcontrol fields read 0
    d.dmi_write(addr::DMCONTROL, DmControl { haltreq: true, dmactive: true, ..DmControl::default() }.pack())?;
    eq("write-only bits", d.dmi_read(addr::DMCONTROL)? >> 28, 0)?;
    d.dmi_write(addr::DMCONTROL, 1)?;
    // data registers keep their values
    let dc = d.info.datacount;
    for k in 0..dc {
        d.dmi_write(addr::DATA0 + k, 0xd0d0_0000 + k)?;
    }
    for k in 0..dc {
        eq("data", d.dmi_read(addr::DATA0 + k)?, 0xd0d0_0000 + k)?;
    }
    if dc < 12 {
        eq("beyond datacount", d.dmi_read(addr::DATA0 + dc)?, 0)?;
    }
    for k in 0..d.info.progbufsize.min(4) {
        d.dmi_write(addr::PROGBUF0 + k, 0x0010_0073 + k)?;
        eq("progbuf", d.dmi_read(addr::PROGBUF0 + k)?, 0x0010_0073 + k)?;
    }
    eq("beyond progbufsize", d.dmi_read(addr::PROGBUF0 + d.info.progbufsize)?, 0)?;
    // hartinfo, hawindow
    if d.info.hasel {
        d.dmi_write(addr::HAWINDOWSEL, 0)?;
        d.dmi_write(addr::HAWINDOW, 0b10)?;
        check(d.dmi_read(addr::HAWINDOW)? & !0b10 == 0, "hawindow readback")?;
        d.dmi_write(addr::HAWINDOW, 0)?;
    }
    // abstractauto: read x5..x7 with one command
    if d.info.abstractauto {
        for r in 5..8 {
            d.write_gpr(r, 0x500 + r)?;
        }
        d.dmi_write(addr::ABSTRACTAUTO, 1)?;
        d.run_command(cmd::access_register(2, true, false, true, false, REGNO_GPR0 + 5))?;
        let mut got = Vec::new();
        for _ in 0..3 {
            got.push(d.dmi_read(addr::DATA0)?);
            d.wait_cmd()?;
        }
        d.dmi_write(addr::ABSTRACTAUTO, 0)?;
        check(got == vec![0x505, 0x506, 0x507], format!("abstractauto burst {got:x?}"))?;
        // with the bit clear, a data access starts nothing
        let _ = d.dmi_read(addr::DATA0)?;
        d.wait_cmd()?;
    }
    // dmactive 0 resets the DM state: data and cmderr
    d.dmi_write(addr::DATA0, 0x5555)?;
    let _ = d.raw_command(7 << 24)?;
    d.dmi_write(addr::DMCONTROL, 0)?;
    eq("dmcontrol while inactive", d.dmi_read(addr::DMCONTROL)?, 0)?;
    eq("data0 while inactive", d.dmi_read(addr::DATA0)?, 0)?;
    eq("cmderr while inactive", d.dmi_read(addr::ABSTRACTCS)? >> 8 & 7, 0)?;
    d.dmi_write(addr::DMCONTROL, 1)?;
    eq("cmderr after reactivation", d.dmi_read(addr::ABSTRACTCS)? >> 8 & 7, 0)?;
    Ok(())
}

/// Busy handling: a command written while another executes, bus accesses while the bus master is busy (needs slow commands / bus).
pub fn busy<J: Jtag>(d: &mut Debugger<J>, o: &Opts) -> Res<()> {
    basic(d, o)?;
    d.dmi_write(addr::DATA0, 0x77)?;
    d.dmi_write(addr::COMMAND, cmd::access_register(2, false, false, true, true, REGNO_GPR0 + 9))?;
    d.dmi_write(addr::DATA0, 0x99)?;
    d.dmi_write(addr::COMMAND, cmd::access_register(2, false, false, true, true, REGNO_GPR0 + 10))?;
    d.dmi_write(addr::ABSTRACTAUTO, 0)?;
    check(d.wait_cmd() == Err(DbgError::Cmd(cmderr::BUSY)), "cmderr 1 after accesses while busy")?;
    eq("x9", d.read_gpr(9)?, 0x77)?;
    if d.info.sbasize != 0 {
        d.dmi_write(addr::SBCS, Sbcs::write_value(false, 2, false, false, false))?;
        d.dmi_write(addr::SBADDRESS0, RAM + 0x1000)?;
        d.dmi_write(addr::SBDATA0, 0xb0b0)?;
        d.dmi_write(addr::SBADDRESS0, RAM + 0x1004)?; // busy: sbbusyerror, no effect
        d.dmi_write(addr::SBDATA0, 0xc0c0)?;
        let mut s = Sbcs(d.dmi_read(addr::SBCS)?);
        check(s.sbbusyerror(), "sbbusyerror")?;
        for _ in 0..d.max_polls {
            if !s.sbbusy() {
                break;
            }
            s = Sbcs(d.dmi_read(addr::SBCS)?);
        }
        d.dmi_write(addr::SBCS, 1 << 22)?;
        eq("sbbusyerror cleared", u32::from(Sbcs(d.dmi_read(addr::SBCS)?).sbbusyerror()), 0)?;
        check(d.read_mem(RAM + 0x1000, 2, 1, MemVia::SystemBus)? == vec![0xb0b0], "first bus write landed")?;
    }
    Ok(())
}

/// Locked DM: reads return 0 until authenticated.
pub fn locked<J: Jtag>(d: &mut Debugger<J>, key: u32) -> Res<()> {
    let i = d.examine()?;
    check(!i.authenticated, "the DM is locked")?;
    for a in [addr::ABSTRACTCS, addr::DATA0, addr::HARTINFO, addr::HALTSUM0, addr::SBCS] {
        eq(&format!("locked register {a:#x}"), d.dmi_read(a)?, 0)?;
    }
    d.dmi_write(addr::DATA0, 0x1234)?;
    eq("locked write ignored", d.dmi_read(addr::DATA0)?, 0)?;
    d.authenticate(key)?;
    d.examine_dm()?;
    d.dmi_write(addr::DATA0, 0x1234)?;
    eq("unlocked write", d.dmi_read(addr::DATA0)?, 0x1234)?;
    Ok(())
}

/// The whole script of the Carcilator end-to-end run and of the clean-run test.
pub fn full<J: Jtag>(d: &mut Debugger<J>, o: &Opts) -> Res<()> {
    errors(d, o)?;
    run_control(d, o)?;
    harts(d, o)?;
    registers(d, o)?;
    Ok(())
}
