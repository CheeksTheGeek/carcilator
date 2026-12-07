// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host debugger against the reference DM + DTM over the pin-level JTAG bench: examine, halt, registers, memory (abstract,
//! system bus, program buffer), resume, single step, breakpoints, resets, hart arrays, authentication, DMI busy and error handling.

use riscv_debug::bench::Bench;
use riscv_debug::debugger::{DbgError, Debugger, MemVia};
use riscv_debug::dm::{DmCfg, Fault};
use riscv_debug::dtm::DtmCfg;
use riscv_debug::hart::MEM_BASE;
use riscv_debug::regs::*;

const ADDI_X5_7: u32 = 0x0070_0293;
const ADDI_X6_9: u32 = 0x0090_0313;
const ADD_X7: u32 = 0x0062_83b3;
const LOOP: u32 = 0x0000_006f;
const EBREAK: u32 = 0x0010_0073;
/// addi x5, x5, 1
const INC_X5: u32 = 0x0012_8293;

fn dbg(cfg: DmCfg, dtm: DtmCfg, prog: &[u32]) -> Debugger<Bench> {
    let b = Bench::new(cfg, dtm);
    b.dm.lock().unwrap().mem.load_words(MEM_BASE, prog);
    Debugger::new(b)
}

fn reference(prog: &[u32]) -> Debugger<Bench> {
    dbg(DmCfg::reference(), DtmCfg::reference(), prog)
}

/// The rule checker must have seen nothing wrong (the defects some tests provoke on purpose are asserted by `negatives.rs`).
fn clean(d: &Debugger<Bench>) {
    let v: Vec<String> = d.j.chk.violations.iter().take(5).map(|v| v.to_string()).collect();
    assert!(v.is_empty(), "rule violations:\n{}", v.join("\n"));
    assert_eq!(d.j.pin_violations(), 0);
}

/// A hart that is halted at its reset vector before executing anything (hart reset with halt-on-reset).
fn halted_at_reset(prog: &[u32]) -> Debugger<Bench> {
    let mut d = reference(prog);
    d.examine().unwrap();
    d.hart_reset(true).unwrap();
    d
}

#[test]
fn examine_reports_the_reference_configuration() {
    let mut d = reference(&[LOOP]);
    let i = d.examine().unwrap();
    assert_eq!(i.idcode & 1, 1);
    assert_eq!(i.idcode, DtmCfg::reference().idcode);
    assert_eq!((i.dtm_version, i.abits, i.idle), (1, 7, 4));
    assert_eq!(i.dm_version, 2);
    assert_eq!((i.hartsellen, i.harts), (4, 2), "hartsel written with all ones reads back 0xf: HARTSELLEN = 4");
    assert_eq!((i.datacount, i.progbufsize, i.impebreak), (2, 4, false));
    assert_eq!((i.sbasize, i.sb_access_mask), (32, 0b111));
    assert!(i.hasel && i.hasresethaltreq && i.hartreset && i.abstractauto && i.authenticated);
    clean(&d);
}

#[test]
fn halt_read_registers_resume() {
    let mut d = reference(&[ADDI_X5_7, ADDI_X6_9, ADD_X7, LOOP]);
    d.examine().unwrap();
    d.halt().unwrap();
    assert!(d.halted().unwrap());
    assert_eq!(d.read_gpr(7).unwrap(), 16);
    assert_eq!(d.read_gpr(0).unwrap(), 0);
    let dcsr = Dcsr(d.read_csr(csr::DCSR).unwrap());
    assert_eq!((dcsr.xdebugver(), dcsr.cause(), dcsr.prv()), (4, cause::HALTREQ, 3));
    assert_eq!(d.read_pc().unwrap(), MEM_BASE + 12, "halted in the self loop");
    assert_eq!(d.read_csr(csr::MISA).unwrap() >> 30, 1);
    d.write_gpr(10, 0xdead_beef).unwrap();
    assert_eq!(d.read_gpr(10).unwrap(), 0xdead_beef);
    d.write_gpr(0, 5).unwrap();
    assert_eq!(d.read_gpr(0).unwrap(), 0, "x0 stays zero");
    d.write_csr(csr::MSCRATCH, 0x1234_5678).unwrap();
    assert_eq!(d.read_csr(csr::MSCRATCH).unwrap(), 0x1234_5678);
    assert_eq!(d.probe_xlen().unwrap(), 32);
    d.resume().unwrap();
    assert!(!d.halted().unwrap());
    d.halt().unwrap();
    assert_eq!(d.read_gpr(10).unwrap(), 0xdead_beef, "registers survive a resume");
    clean(&d);
}

#[test]
fn unsupported_and_failing_commands_set_cmderr() {
    let mut d = reference(&[LOOP]);
    d.examine().unwrap();
    d.halt().unwrap();
    assert_eq!(d.read_reg(0x1040), Err(DbgError::Cmd(cmderr::EXCEPTION)), "no such register");
    assert_eq!(d.read_csr(0xbad), Err(DbgError::Cmd(cmderr::EXCEPTION)));
    assert_eq!(d.run_command(cmd::access_register(3, false, false, true, false, 0x1005)), Err(DbgError::Cmd(cmderr::NOT_SUPPORTED)));
    assert_eq!(d.raw_command(7 << 24).unwrap(), cmderr::NOT_SUPPORTED);
    d.clear_cmderr().unwrap();
    // cmderr is sticky and inhibits the next command until cleared
    assert_eq!(d.raw_command(7 << 24).unwrap(), cmderr::NOT_SUPPORTED);
    assert_eq!(d.dmi_read(addr::ABSTRACTCS).unwrap() >> 8 & 7, cmderr::NOT_SUPPORTED);
    assert_eq!(d.write_gpr(5, 1), Err(DbgError::Cmd(cmderr::NOT_SUPPORTED)), "the write command was ignored; wait_cmd reports and clears the old error");
    assert_eq!(d.read_gpr(5).unwrap(), 0, "x5 was not written");
    d.write_gpr(5, 0x55).unwrap();
    assert_eq!(d.read_gpr(5).unwrap(), 0x55);
    // a running hart cannot be accessed
    d.resume().unwrap();
    assert_eq!(d.read_gpr(5), Err(DbgError::Cmd(cmderr::HALT_RESUME)));
    clean(&d);
}

#[test]
fn memory_through_the_three_mechanisms() {
    let mut d = reference(&[LOOP]);
    d.examine().unwrap();
    d.halt().unwrap();
    let base = MEM_BASE + 0x1000;
    let words: Vec<u32> = (0..9).map(|i| 0x1111_1111u32.wrapping_mul(i + 1) ^ 0xa5a5).collect();
    for (w, via) in [(0usize, MemVia::Abstract), (1, MemVia::SystemBus), (2, MemVia::ProgBuf)] {
        let a = base + 0x100 * w as u32;
        d.write_mem(a, 2, &words, via).unwrap();
        for rv in [MemVia::Abstract, MemVia::SystemBus, MemVia::ProgBuf] {
            assert_eq!(d.read_mem(a, 2, words.len(), rv).unwrap(), words, "write {via:?} read {rv:?}");
        }
    }
    // narrower accesses (abstract and system bus)
    for via in [MemVia::Abstract, MemVia::SystemBus] {
        d.write_mem(base + 0x400, 2, &[0x4433_2211], via).unwrap();
        assert_eq!(d.read_mem(base + 0x400, 0, 4, via).unwrap(), vec![0x11, 0x22, 0x33, 0x44]);
        assert_eq!(d.read_mem(base + 0x402, 1, 1, via).unwrap(), vec![0x4433]);
        d.write_mem(base + 0x401, 0, &[0xaa], via).unwrap();
        assert_eq!(d.read_mem(base + 0x400, 2, 1, via).unwrap(), vec![0x4433_aa11]);
    }
    // errors: misaligned and unmapped
    assert_eq!(d.read_mem(base + 1, 2, 1, MemVia::Abstract), Err(DbgError::Cmd(cmderr::BUS)));
    assert_eq!(d.read_mem(base + 1, 2, 1, MemVia::SystemBus), Err(DbgError::Sb(sberror::ALIGNMENT)));
    assert_eq!(d.read_mem(0x1000_0000, 2, 1, MemVia::SystemBus), Err(DbgError::Sb(sberror::BAD_ADDRESS)));
    // an unsupported size is not performed
    d.dmi_write(addr::SBCS, Sbcs::write_value(false, 4, false, false, false)).unwrap();
    d.dmi_write(addr::SBADDRESS0, base).unwrap();
    d.dmi_write(addr::SBDATA0, 1).unwrap();
    let s = Sbcs(d.dmi_read(addr::SBCS).unwrap());
    assert_eq!(s.sberror(), sberror::SIZE);
    // while sberror is set nothing is started; clearing it re-enables the bus
    d.dmi_write(addr::SBCS, 7 << 12).unwrap();
    assert_eq!(d.read_mem(base, 2, 1, MemVia::SystemBus).unwrap(), vec![words[0]]);
    clean(&d);
}

#[test]
fn memory_is_reachable_while_the_hart_runs_through_the_system_bus() {
    let mut d = reference(&[LOOP]);
    d.examine().unwrap();
    let a = MEM_BASE + 0x2000;
    d.write_mem(a, 2, &[1, 2, 3], MemVia::SystemBus).unwrap();
    assert_eq!(d.read_mem(a, 2, 3, MemVia::SystemBus).unwrap(), vec![1, 2, 3]);
    assert_eq!(d.read_gpr(5), Err(DbgError::Cmd(cmderr::HALT_RESUME)));
    clean(&d);
}

#[test]
fn single_step_executes_exactly_one_instruction() {
    let mut d = halted_at_reset(&[ADDI_X5_7, INC_X5, INC_X5, LOOP]);
    assert_eq!(Dcsr(d.read_csr(csr::DCSR).unwrap()).cause(), cause::RESETHALTREQ);
    assert_eq!(d.read_pc().unwrap(), MEM_BASE);
    assert_eq!(d.read_gpr(5).unwrap(), 0);
    for (i, want) in [7u32, 8, 9].into_iter().enumerate() {
        let dpc = d.step().unwrap();
        assert_eq!(dpc, MEM_BASE + 4 * (i as u32 + 1));
        assert_eq!(d.read_gpr(5).unwrap(), want);
        assert_eq!(Dcsr(d.read_csr(csr::DCSR).unwrap()).cause(), cause::STEP);
    }
    // stepping the self loop stays on it
    assert_eq!(d.step().unwrap(), MEM_BASE + 12);
    // step cleared: a resume now runs freely
    d.resume().unwrap();
    assert!(!d.halted().unwrap());
    clean(&d);
}

#[test]
fn ebreak_enters_debug_mode_when_dcsr_ebreakm_is_set() {
    let mut d = halted_at_reset(&[ADDI_X5_7, EBREAK, LOOP]);
    let dcsr = d.read_csr(csr::DCSR).unwrap();
    d.write_csr(csr::DCSR, dcsr | Dcsr::EBREAKM).unwrap();
    d.run_until_halt().unwrap();
    let c = Dcsr(d.read_csr(csr::DCSR).unwrap());
    assert_eq!(c.cause(), cause::EBREAK);
    assert_eq!(d.read_pc().unwrap(), MEM_BASE + 4, "dpc is the address of the ebreak");
    assert_eq!(d.read_gpr(5).unwrap(), 7);
    // without ebreakm the ebreak is a breakpoint exception: mepc/mcause, pc = mtvec
    let mut d = halted_at_reset(&[ADDI_X5_7, EBREAK, LOOP]);
    d.write_csr(csr::MTVEC, MEM_BASE + 8).unwrap();
    d.resume().unwrap();
    d.halt().unwrap();
    assert_eq!(d.read_csr(csr::MCAUSE).unwrap(), 3);
    assert_eq!(d.read_csr(csr::MEPC).unwrap(), MEM_BASE + 4);
    clean(&d);
}

#[test]
fn csr_access_falls_back_to_the_program_buffer() {
    let mut cfg = DmCfg::reference();
    cfg.abstract_csr = false;
    let mut d = dbg(cfg, DtmCfg::reference(), &[LOOP]);
    d.examine().unwrap();
    d.halt().unwrap();
    d.write_gpr(8, 0xcafe).unwrap();
    d.write_csr(csr::MSCRATCH, 0x1357_9bdf).unwrap();
    assert_eq!(d.read_csr(csr::MSCRATCH).unwrap(), 0x1357_9bdf);
    assert_eq!(d.read_gpr(8).unwrap(), 0xcafe, "s0 is restored");
    assert_eq!(d.read_csr(csr::MISA).unwrap() >> 30, 1);
    clean(&d);
}

#[test]
fn program_buffer_of_one_word_with_implicit_ebreak() {
    let mut cfg = DmCfg::reference();
    cfg.abstract_csr = false;
    cfg.progbufsize = 2;
    cfg.impebreak = true;
    let mut d = dbg(cfg, DtmCfg::reference(), &[LOOP]);
    let i = d.examine().unwrap();
    assert!(i.impebreak);
    d.halt().unwrap();
    d.write_csr(csr::MSCRATCH, 77).unwrap();
    assert_eq!(d.read_csr(csr::MSCRATCH).unwrap(), 77);
    clean(&d);
}

#[test]
fn quick_access_halts_runs_the_program_and_resumes() {
    let mut d = reference(&[ADDI_X5_7, LOOP]);
    d.examine().unwrap();
    // a quick access on a halted hart fails with halt/resume
    d.halt().unwrap();
    assert_eq!(d.quick_access(), Err(DbgError::Cmd(cmderr::HALT_RESUME)));
    d.resume().unwrap();
    // program: csrw mscratch, s0 style: sw x5 to data window? use: addi x6, x0, 99 ; ebreak
    d.dmi_write(addr::PROGBUF0, 0x0630_0313).unwrap();
    d.dmi_write(addr::PROGBUF0 + 1, EBREAK).unwrap();
    d.quick_access().unwrap();
    assert!(!d.halted().unwrap(), "the hart is running again");
    d.halt().unwrap();
    assert_eq!(d.read_gpr(6).unwrap(), 99);
    clean(&d);
}

#[test]
fn abstractauto_streams_registers_and_memory() {
    let mut d = reference(&[LOOP]);
    d.examine().unwrap();
    d.halt().unwrap();
    // aarpostincrement: read x5, x6, x7 with one command and abstractauto
    for r in 5..8 {
        d.write_gpr(r, 100 + r).unwrap();
    }
    d.dmi_write(addr::ABSTRACTAUTO, 1).unwrap();
    d.run_command(cmd::access_register(2, true, false, true, false, REGNO_GPR0 + 5)).unwrap();
    let mut got = Vec::new();
    for _ in 0..3 {
        got.push(d.dmi_read(addr::DATA0).unwrap());
        d.wait_cmd().unwrap();
    }
    d.dmi_write(addr::ABSTRACTAUTO, 0).unwrap();
    assert_eq!(got, vec![105, 106, 107]);
    // a long abstract read uses abstractauto internally
    let a = MEM_BASE + 0x800;
    let v: Vec<u32> = (0..12).collect();
    d.write_mem(a, 2, &v, MemVia::SystemBus).unwrap();
    assert_eq!(d.read_mem(a, 2, 12, MemVia::Abstract).unwrap(), v);
    clean(&d);
}

#[test]
fn writes_while_busy_set_cmderr_busy_and_do_not_change_data() {
    let mut cfg = DmCfg::reference();
    cfg.cmd_latency = 3000;
    let mut d = dbg(cfg, DtmCfg::reference(), &[LOOP]);
    d.examine().unwrap();
    d.halt().unwrap();
    d.dmi_write(addr::DATA0, 0x77).unwrap();
    d.dmi_write(addr::COMMAND, cmd::access_register(2, false, false, true, true, REGNO_GPR0 + 9)).unwrap();
    d.dmi_write(addr::DATA0, 0x99).unwrap(); // busy
    let cs = AbstractCs(d.dmi_read(addr::ABSTRACTCS).unwrap());
    let _ = cs;
    assert_eq!(d.wait_cmd(), Err(DbgError::Cmd(cmderr::BUSY)));
    assert_eq!(d.read_gpr(9).unwrap(), 0x77);
    clean(&d);
}

#[test]
fn system_reset_and_hart_reset_with_halt() {
    let mut d = reference(&[ADDI_X5_7, LOOP]);
    d.examine().unwrap();
    d.halt().unwrap();
    d.write_gpr(10, 5).unwrap();
    d.ndmreset(true).unwrap();
    d.ack_havereset().unwrap();
    assert_eq!(d.read_gpr(10).unwrap(), 0, "a reset hart has reset registers");
    assert_eq!(d.read_pc().unwrap(), MEM_BASE);
    d.resume().unwrap();
    // hart reset with halt-on-reset
    d.halt().unwrap();
    d.hart_reset(true).unwrap();
    d.ack_havereset().unwrap();
    assert_eq!(Dcsr(d.read_csr(csr::DCSR).unwrap()).cause(), cause::RESETHALTREQ);
    assert_eq!(d.read_pc().unwrap(), MEM_BASE);
    clean(&d);
}

#[test]
fn hart_arrays_halt_and_resume_several_harts() {
    let mut cfg = DmCfg::reference();
    cfg.nharts = 4;
    let mut d = dbg(cfg, DtmCfg::reference(), &[LOOP]);
    let i = d.examine().unwrap();
    assert_eq!(i.harts, 4);
    d.select_hart(0).unwrap();
    d.select_mask(&[1, 2, 3]).unwrap();
    d.halt().unwrap();
    assert_eq!(d.haltsum0().unwrap(), 0b1111);
    assert!(d.status().unwrap().allhalted());
    d.select_mask(&[]).unwrap();
    d.select_hart(2).unwrap();
    d.write_gpr(5, 22).unwrap();
    d.select_hart(3).unwrap();
    d.write_gpr(5, 33).unwrap();
    d.select_hart(2).unwrap();
    assert_eq!(d.read_gpr(5).unwrap(), 22);
    d.select_hart(0).unwrap();
    d.select_mask(&[1, 3]).unwrap();
    d.resume().unwrap();
    d.select_mask(&[]).unwrap();
    assert!(!d.halted().unwrap());
    d.select_hart(2).unwrap();
    assert!(d.halted().unwrap(), "hart 2 was not selected");
    // a hart beyond the existing ones is nonexistent
    d.select_hart(9).unwrap();
    assert!(d.status().unwrap().anynonexistent());
    assert_eq!(d.halt(), Err(DbgError::Timeout("halt")));
    clean(&d);
}

#[test]
fn unavailable_harts_are_reported() {
    let mut cfg = DmCfg::reference();
    cfg.unavailable = vec![1];
    let mut d = dbg(cfg, DtmCfg::reference(), &[LOOP]);
    d.examine().unwrap();
    d.select_hart(1).unwrap();
    let s = d.status().unwrap();
    assert!(s.allunavail() && !s.anyrunning() && !s.anynonexistent());
    assert_eq!(d.read_gpr(1), Err(DbgError::Cmd(cmderr::HALT_RESUME)));
    clean(&d);
}

#[test]
fn authentication_locks_the_dm() {
    let mut cfg = DmCfg::reference();
    cfg.auth_key = Some(0xc0de_cafe);
    let mut d = dbg(cfg, DtmCfg::reference(), &[LOOP]);
    let i = d.examine().unwrap();
    assert!(!i.authenticated);
    assert_eq!(d.dmi_read(addr::ABSTRACTCS).unwrap(), 0);
    d.dmi_write(addr::DATA0, 0x1234).unwrap();
    assert_eq!(d.dmi_read(addr::DATA0).unwrap(), 0, "writes are ignored while locked");
    assert_eq!(d.authenticate(0xbad), Err(DbgError::AuthRequired));
    d.authenticate(0xc0de_cafe).unwrap();
    let i = d.examine_dm().unwrap();
    assert!(i.authenticated && i.datacount == 2);
    d.halt().unwrap();
    // dmactive = 0 locks it again
    d.dmi_write(addr::DMCONTROL, 0).unwrap();
    assert!(!d.status().unwrap().authenticated());
    clean(&d);
}

#[test]
fn dmi_busy_is_retried_with_more_idle_cycles() {
    let mut dtm = DtmCfg::reference();
    dtm.latency = 12;
    dtm.idle = 0;
    let mut d = dbg(DmCfg::reference(), dtm, &[LOOP]);
    let before = d.idle;
    d.examine().unwrap();
    d.halt().unwrap();
    d.write_gpr(12, 0x1234).unwrap();
    assert_eq!(d.read_gpr(12).unwrap(), 0x1234);
    assert!(d.idle > before, "the debugger learned to idle longer ({} -> {})", before, d.idle);
}

#[test]
fn dmi_errors_are_sticky_until_dmireset() {
    let mut cfg = DmCfg::reference();
    cfg.error_range = Some((0x50, 0x60));
    let mut d = dbg(cfg, DtmCfg::reference(), &[LOOP]);
    d.examine().unwrap();
    assert_eq!(d.dmi_read(0x55), Err(DbgError::Dmi(2)));
    // dmi_op cleared the sticky status with dmireset: the next access works
    assert_eq!(d.dmi_read(addr::DMSTATUS).unwrap() & 0xf, 2);
    assert_eq!(d.dtmcs().dmistat(), 0);
    clean(&d);
}

#[test]
fn the_pin_level_jtag_checker_stays_clean_during_all_of_it() {
    let mut d = reference(&[ADDI_X5_7, LOOP]);
    d.examine().unwrap();
    d.halt().unwrap();
    d.write_mem(MEM_BASE + 0x100, 2, &[1, 2, 3, 4], MemVia::SystemBus).unwrap();
    d.read_gprs().unwrap();
    d.resume().unwrap();
    assert_eq!(d.j.pin_violations(), 0, "{:?}", d.j.rig.chk.violations);
}

#[test]
fn faults_change_behaviour_in_the_model() {
    // a smoke check that an injected fault is visible to the debugger (the checker tests assert the rule that catches each)
    let mut cfg = DmCfg::reference();
    cfg.fault = Fault::DataLost;
    let mut d = dbg(cfg, DtmCfg::reference(), &[LOOP]);
    d.examine().unwrap();
    d.halt().unwrap();
    d.write_gpr(5, 9).unwrap();
    assert_ne!(d.read_gpr(5).unwrap(), 9);
}
