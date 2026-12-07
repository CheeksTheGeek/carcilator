// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative run per rule: a defect injected into the reference DM / DTM (or a defective debugger stimulus) must be caught by
//! exactly that rule and by no other. `every_rule_has_a_negative` iterates `Rule::ALL`, so a rule without a negative cannot exist.

use riscv_debug::bench::{Bench, Jtag, bench_checker_cfg};
use riscv_debug::checker::{CheckerCfg, Rule};
use riscv_debug::debugger::{Debugger, Res};
use riscv_debug::dm::{DmCfg, Fault};
use riscv_debug::dtm::{DtmCfg, DtmFault};
use riscv_debug::regs::*;
use riscv_debug::scenario::{RAM, RESET_PC, load_sled};

type D = Debugger<Bench>;

fn run(dm: impl FnOnce(&mut DmCfg), dtm: impl FnOnce(&mut DtmCfg), ccfg: CheckerCfg, f: impl FnOnce(&mut D) -> Res<()>) -> Vec<Rule> {
    let (mut dc, mut tc) = (DmCfg::reference(), DtmCfg::reference());
    dm(&mut dc);
    dtm(&mut tc);
    let mut d = Debugger::new(Bench::with_checker(dc, tc, ccfg));
    let _ = f(&mut d);
    d.j.pump();
    let r = d.j.chk.rules();
    if r.is_empty() {
        return r;
    }
    eprintln!("{}", d.j.chk.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
    r
}

fn dmf(f: Fault) -> impl FnOnce(&mut DmCfg) {
    move |c| c.fault = f
}

fn dtmf(f: DtmFault) -> impl FnOnce(&mut DtmCfg) {
    move |c| c.fault = f
}

fn nothing<T>(_: &mut T) {}

/// Examine, select hart 0 and halt it.
fn pre(d: &mut D) -> Res<()> {
    d.examine()?;
    d.select_hart(0)?;
    d.halt()
}

fn on(d: &mut D) -> Res<()> {
    d.dmi_write(addr::DMCONTROL, 1)
}

/// A raw DMI scan with the dmi instruction already selected (no idle clocks): (op returned, data returned).
fn raw(d: &mut D, op: u64, a: u32, v: u32) -> (u32, u32) {
    let r = d.j.dr_scan(u64::from(a) << 34 | u64::from(v) << 2 | op, 41);
    ((r & 3) as u32, (r >> 2) as u32)
}

/// A raw dtmcs scan writing `w`; leaves the instruction register on `dtmcs`.
fn rdtmcs(d: &mut D, w: u32) {
    d.j.ir_scan(ir::DTMCS, 5);
    d.j.dr_scan(u64::from(w), 32);
}

fn rdmi(d: &mut D) {
    d.j.ir_scan(ir::DMI, 5);
}

fn cases() -> Vec<(Rule, Vec<Rule>)> {
    let cc = bench_checker_cfg();
    let mut v: Vec<(Rule, Vec<Rule>)> = Vec::new();
    let mut add = |r: Rule, got: Vec<Rule>| v.push((r, got));

    // ------------------------------------------------------------------------------------------------------------- DTM
    add(Rule::IdcodeAfterReset, run(nothing, dtmf(DtmFault::NoIdcode), cc, |d| {
        d.dtm_reset();
        d.idcode();
        Ok(())
    }));
    add(Rule::IdcodeStable, run(nothing, dtmf(DtmFault::IdcodeBit0Zero), cc, |d| {
        d.dtm_reset();
        d.idcode();
        Ok(())
    }));
    add(Rule::DtmcsFields, run(nothing, dtmf(DtmFault::DtmcsReserved), cc, |d| {
        d.dtm_reset();
        d.dtmcs();
        Ok(())
    }));
    add(Rule::AbitsRange, run(nothing, dtmf(DtmFault::AbitsSmall), cc, |d| {
        d.dtm_reset();
        d.dtmcs();
        Ok(())
    }));
    // busy answers: latency 12 TCK edges, the hint says 7 idle cycles, the raw scans give none
    let busy = |f: DtmFault| move |c: &mut DtmCfg| {
        c.fault = f;
        c.latency = 12;
        c.idle = 7;
    };
    add(Rule::StickyStatus, run(nothing, busy(DtmFault::BusyNotSticky), cc, |d| {
        d.dtm_reset();
        rdtmcs(d, 0);
        rdmi(d);
        raw(d, 1, addr::DMSTATUS, 0);
        for _ in 0..3 {
            raw(d, 0, 0, 0);
        }
        Ok(())
    }));
    add(Rule::NopNeverFails, run(nothing, dtmf(DtmFault::NopBusy), cc, |d| {
        d.dtm_reset();
        rdtmcs(d, 0);
        rdmi(d);
        raw(d, 1, addr::DMSTATUS, 0);
        raw(d, 0, 0, 0);
        raw(d, 0, 0, 0);
        Ok(())
    }));
    add(Rule::OpNeverReserved, run(nothing, dtmf(DtmFault::OpReserved), cc, |d| {
        d.dtm_reset();
        rdtmcs(d, 0);
        rdmi(d);
        raw(d, 1, addr::DMSTATUS, 0);
        raw(d, 0, 0, 0);
        Ok(())
    }));
    add(Rule::BusyHonoursIdle, run(nothing, |c| {
        c.fault = DtmFault::IdleLie;
        c.latency = 12;
    }, cc, |d| {
        d.dtm_reset();
        rdtmcs(d, 0);
        rdmi(d);
        raw(d, 1, addr::DMSTATUS, 0);
        raw(d, 0, 0, 0);
        Ok(())
    }));
    add(Rule::DmiResetClears, run(nothing, busy(DtmFault::DmiResetNoClear), cc, |d| {
        d.dtm_reset();
        rdtmcs(d, 0);
        rdmi(d);
        raw(d, 1, addr::DMSTATUS, 0);
        raw(d, 0, 0, 0);
        rdtmcs(d, Dtmcs::DMIRESET);
        rdtmcs(d, 0);
        Ok(())
    }));
    add(Rule::DmistatMatches, run(nothing, busy(DtmFault::DmistatMismatch), cc, |d| {
        d.dtm_reset();
        rdtmcs(d, 0);
        rdmi(d);
        raw(d, 1, addr::DMSTATUS, 0);
        raw(d, 0, 0, 0);
        rdtmcs(d, 0);
        Ok(())
    }));
    add(Rule::ReservedIrBypass, run(nothing, dtmf(DtmFault::ReservedNotBypass), cc, |d| {
        d.dtm_reset();
        d.j.ir_scan(0x12, 5);
        d.j.dr_scan(0xa5, 8);
        Ok(())
    }));
    add(Rule::IrLength, run(nothing, nothing, cc, |d| {
        d.dtm_reset();
        d.j.ir_scan(0x3, 4);
        Ok(())
    }));
    add(Rule::ReadDataMatchesDm, run(nothing, dtmf(DtmFault::DataCorrupt), cc, |d| {
        d.dtm_reset();
        d.dtmcs();
        d.dmi_read(addr::DMSTATUS).map(|_| ())
    }));
    add(Rule::WriteReachesDm, run(nothing, dtmf(DtmFault::WriteLost), cc, |d| {
        d.dtm_reset();
        d.dtmcs();
        d.dmi_write(addr::DMCONTROL, 1)
    }));

    // --------------------------------------------------------------------------------------------------- DM registers
    add(Rule::DmstatusVersion, run(dmf(Fault::VersionZero), nothing, cc, |d| {
        on(d)?;
        d.status().map(|_| ())
    }));
    add(Rule::DmstatusReserved, run(dmf(Fault::ReservedBit), nothing, cc, |d| {
        on(d)?;
        d.status().map(|_| ())
    }));
    add(Rule::DmstatusConsistent, run(dmf(Fault::AllWithoutAny), nothing, cc, pre));
    add(Rule::DmstatusMatchesHarts, run(dmf(Fault::StatusWrong), nothing, cc, pre));
    add(Rule::ResumeackHavereset, run(dmf(Fault::NoResumeack), nothing, cc, |d| {
        pre(d)?;
        d.resume()
    }));
    add(Rule::ImpebreakProgbuf1, run(|c| {
        c.progbufsize = 1;
        c.impebreak = true;
        c.fault = Fault::ImpebreakWrong;
    }, nothing, cc, |d| {
        on(d)?;
        d.dmi_read(addr::ABSTRACTCS)?;
        d.status().map(|_| ())
    }));
    add(Rule::LockedReadsZero, run(|c| {
        c.auth_key = Some(0x1234_5678);
        c.fault = Fault::AuthLeak;
    }, nothing, cc, |d| {
        d.examine()?;
        d.dmi_read(addr::DATA0).map(|_| ())
    }));
    add(Rule::DmactiveReset, run(dmf(Fault::DmactiveNoReset), nothing, cc, |d| {
        on(d)?;
        d.dmi_write(addr::DATA0, 5)?;
        d.raw_command(7 << 24)?;
        d.dmi_write(addr::DMCONTROL, 0)?;
        d.dmi_read(addr::DMCONTROL)?;
        d.dmi_read(addr::DATA0)?;
        d.dmi_read(addr::ABSTRACTCS).map(|_| ())
    }));
    add(Rule::HartselMask, run(dmf(Fault::HartselNotMasked), nothing, cc, |d| {
        d.dmi_write(addr::DMCONTROL, DmControl { hartsel: 1, dmactive: true, ..DmControl::default() }.pack())?;
        d.dmi_read(addr::DMCONTROL).map(|_| ())
    }));
    add(Rule::WriteOnlyReadZero, run(dmf(Fault::WoReadback), nothing, cc, |d| {
        d.dmi_write(addr::DMCONTROL, DmControl { haltreq: true, dmactive: true, ..DmControl::default() }.pack())?;
        d.dmi_read(addr::DMCONTROL).map(|_| ())
    }));
    add(Rule::UnimplementedReadsZero, run(dmf(Fault::UnimplementedJunk), nothing, cc, |d| {
        on(d)?;
        d.dmi_read(0x7f).map(|_| ())
    }));
    add(Rule::HawindowReadback, run(dmf(Fault::HawindowJunk), nothing, cc, |d| {
        on(d)?;
        d.dmi_write(addr::HAWINDOWSEL, 0)?;
        d.dmi_write(addr::HAWINDOW, 0b10)?;
        d.dmi_read(addr::HAWINDOW).map(|_| ())
    }));
    add(Rule::HaltsumMatches, run(dmf(Fault::HaltsumWrong), nothing, cc, |d| {
        on(d)?;
        d.dmi_read(addr::HALTSUM0).map(|_| ())
    }));

    // ------------------------------------------------------------------------------------------------- abstract commands
    add(Rule::CmderrInhibit, run(dmf(Fault::CmdWhileCmderr), nothing, cc, |d| {
        pre(d)?;
        d.raw_command(7 << 24)?;
        d.dmi_write(addr::DATA0, 5)?;
        d.dmi_write(addr::COMMAND, cmd::access_register(2, false, false, true, true, REGNO_GPR0 + 7))
    }));
    add(Rule::CmderrSticky, run(dmf(Fault::CmderrOverwrite), nothing, cc, |d| {
        pre(d)?;
        d.raw_command(7 << 24)?;
        d.raw_command(cmd::access_register(2, false, false, true, false, 0x1040)).map(|_| ())
    }));
    add(Rule::BusyCmderr, run(|c| {
        c.fault = Fault::NoBusyError;
        c.cmd_latency = 3000;
    }, nothing, cc, |d| {
        pre(d)?;
        d.dmi_write(addr::DATA0, 0x77)?;
        d.dmi_write(addr::COMMAND, cmd::access_register(2, false, false, true, true, REGNO_GPR0 + 9))?;
        d.dmi_write(addr::DATA0, 0x99)
    }));
    add(Rule::UnsupportedCmdType, run(dmf(Fault::UnsupportedCmdOk), nothing, cc, |d| {
        pre(d)?;
        d.raw_command(7 << 24).map(|_| ())
    }));
    add(Rule::BadAarsize, run(dmf(Fault::BadAarsizeOk), nothing, cc, |d| {
        pre(d)?;
        d.raw_command(cmd::access_register(5, false, false, true, false, REGNO_GPR0 + 5)).map(|_| ())
    }));
    add(Rule::NoSuchRegister, run(dmf(Fault::BadRegnoOk), nothing, cc, |d| {
        pre(d)?;
        d.raw_command(cmd::access_register(2, false, false, true, false, 0x1040)).map(|_| ())
    }));
    add(Rule::DataRetained, run(dmf(Fault::DataLost), nothing, cc, |d| {
        on(d)?;
        d.dmi_write(addr::DATA0, 5)?;
        d.dmi_read(addr::DATA0).map(|_| ())
    }));
    add(Rule::CommandCompletes, run(dmf(Fault::StuckBusy), nothing, CheckerCfg { cmd_limit: 50_000_000, ..cc }, |d| {
        pre(d)?;
        d.run_command(cmd::access_register(2, false, false, true, false, REGNO_GPR0 + 5))
    }));
    add(Rule::AutoexecTriggers, run(dmf(Fault::AutoexecIgnored), nothing, cc, |d| {
        pre(d)?;
        d.dmi_read(addr::ABSTRACTCS)?;
        d.dmi_write(addr::ABSTRACTAUTO, 1)?;
        d.dmi_read(addr::ABSTRACTAUTO)?;
        d.run_command(cmd::access_register(2, true, false, true, false, REGNO_GPR0 + 5))?;
        d.dmi_read(addr::DATA0).map(|_| ())
    }));
    add(Rule::AbstractcsFields, run(dmf(Fault::DatacountBad), nothing, cc, |d| {
        on(d)?;
        d.dmi_read(addr::ABSTRACTCS).map(|_| ())
    }));

    // -------------------------------------------------------------------------------------------------------- system bus
    let sb_pre = |d: &mut D, sbcs: u32| -> Res<()> {
        on(d)?;
        d.dmi_read(addr::SBCS)?;
        d.dmi_write(addr::SBCS, sbcs)
    };
    let a = RAM + 0x1000;
    add(Rule::SbcsFields, run(dmf(Fault::SbVersionWrong), nothing, cc, |d| {
        on(d)?;
        d.dmi_read(addr::SBCS).map(|_| ())
    }));
    add(Rule::SbBusyError, run(|c| {
        c.fault = Fault::SbBusyNoError;
        c.sb.as_mut().unwrap().latency = 3000;
    }, nothing, cc, move |d| {
        sb_pre(d, Sbcs::write_value(false, 2, false, false, false))?;
        d.dmi_write(addr::SBADDRESS0, a)?;
        d.dmi_write(addr::SBDATA0, 0xb0b0)?;
        d.dmi_write(addr::SBADDRESS0, a + 4)
    }));
    add(Rule::SbErrorSticky, run(dmf(Fault::SbErrorNotSticky), nothing, cc, move |d| {
        sb_pre(d, Sbcs::write_value(false, 4, false, false, false))?;
        d.dmi_write(addr::SBADDRESS0, a)?;
        d.dmi_write(addr::SBDATA0, 1)?;
        d.dmi_read(addr::SBCS).map(|_| ())
    }));
    add(Rule::SbNoAccessOnError, run(dmf(Fault::SbIgnoresError), nothing, cc, move |d| {
        sb_pre(d, Sbcs::write_value(false, 2, false, false, false))?;
        d.dmi_write(addr::SBADDRESS0, 0x1000_0000)?;
        d.dmi_write(addr::SBDATA0, 1)?;
        d.dmi_write(addr::SBDATA0, 2)
    }));
    add(Rule::SbUnsupportedSize, run(dmf(Fault::SbUnsupportedPerformed), nothing, cc, move |d| {
        sb_pre(d, Sbcs::write_value(false, 4, false, false, false))?;
        d.dmi_write(addr::SBADDRESS0, a)?;
        d.dmi_write(addr::SBDATA0, 1)
    }));
    add(Rule::SbReadOnAddr, run(dmf(Fault::SbReadOnAddrOff), nothing, cc, move |d| {
        sb_pre(d, Sbcs::write_value(true, 2, false, false, false))?;
        d.dmi_write(addr::SBADDRESS0, a)
    }));
    add(Rule::SbWriteOnData, run(dmf(Fault::SbWriteWrongAddr), nothing, cc, move |d| {
        sb_pre(d, Sbcs::write_value(false, 2, false, false, false))?;
        d.dmi_write(addr::SBADDRESS0, a)?;
        d.dmi_write(addr::SBDATA0, 0x1234)
    }));
    add(Rule::SbReadOnData, run(dmf(Fault::SbReadOnDataOff), nothing, cc, move |d| {
        sb_pre(d, Sbcs::write_value(true, 2, true, true, false))?;
        d.dmi_write(addr::SBADDRESS0, a)?;
        d.dmi_read(addr::SBCS)?;
        d.dmi_read(addr::SBDATA0).map(|_| ())
    }));
    add(Rule::SbAutoincrement, run(dmf(Fault::SbNoAutoincrement), nothing, cc, move |d| {
        sb_pre(d, Sbcs::write_value(true, 2, true, false, false))?;
        d.dmi_write(addr::SBADDRESS0, a)?;
        d.dmi_read(addr::SBCS).map(|_| ())
    }));

    // ------------------------------------------------------------------------------------------------------ run control
    add(Rule::HaltResponse, run(dmf(Fault::NoHalt), nothing, cc, pre));
    add(Rule::ResumeResponse, run(dmf(Fault::ResumeIgnored), nothing, cc, |d| {
        pre(d)?;
        d.resume()
    }));
    add(Rule::ResumeIgnoredWithHaltreq, run(dmf(Fault::ResumeWithHaltreq), nothing, cc, |d| {
        pre(d)?;
        d.dmi_write(addr::DMCONTROL, DmControl { haltreq: true, resumereq: true, dmactive: true, ..DmControl::default() }.pack())
    }));
    add(Rule::ResetSetsHavereset, run(dmf(Fault::NoHavereset), nothing, cc, |d| {
        pre(d)?;
        d.ndmreset(false)
    }));
    add(Rule::AckHavereset, run(dmf(Fault::AckIgnored), nothing, cc, |d| {
        pre(d)?;
        d.hart_reset(false)?;
        d.ack_havereset()
    }));
    add(Rule::HaltOnReset, run(dmf(Fault::NoResetHalt), nothing, cc, |d| {
        pre(d)?;
        d.resume()?;
        d.hart_reset(true)
    }));

    // --------------------------------------------------------------------------------------------------------- hart
    add(Rule::DpcOnEntry, run(dmf(Fault::DpcWrong), nothing, cc, pre));
    add(Rule::CauseMatchesReason, run(dmf(Fault::WrongCause), nothing, cc, pre));
    add(Rule::StepOneInstruction, run(dmf(Fault::StepTwo), nothing, cc, |d| {
        pre(d)?;
        load_sled(d, 16)?;
        d.write_csr(csr::DPC, RESET_PC)?;
        d.step().map(|_| ())
    }));
    add(Rule::ResumeAtDpc, run(dmf(Fault::ResumePcWrong), nothing, cc, |d| {
        pre(d)?;
        d.resume()
    }));
    add(Rule::DcsrOnEntry, run(dmf(Fault::XdebugverWrong), nothing, cc, pre));

    // -------------------------------------------------------------------------------------------------------- debugger
    add(Rule::OneAction, run(nothing, nothing, cc, |d| {
        pre(d)?;
        d.dmi_write(addr::DMCONTROL, DmControl { resumereq: true, ackhavereset: true, dmactive: true, ..DmControl::default() }.pack())
    }));
    add(Rule::ControlClearAtCommand, run(nothing, nothing, cc, |d| {
        pre(d)?;
        d.dmi_write(addr::DMCONTROL, DmControl { haltreq: true, dmactive: true, ..DmControl::default() }.pack())?;
        d.run_command(cmd::access_register(2, false, false, true, false, REGNO_GPR0 + 5))
    }));
    add(Rule::NoChangeWhileBusy, run(|c| c.cmd_latency = 3000, nothing, cc, |d| {
        pre(d)?;
        d.dmi_write(addr::DATA0, 5)?;
        d.dmi_write(addr::COMMAND, cmd::access_register(2, false, false, true, true, REGNO_GPR0 + 9))?;
        d.dmi_write(addr::DMCONTROL, DmControl { hartsel: 1, dmactive: true, ..DmControl::default() }.pack())
    }));
    add(Rule::HartselStableInReset, run(nothing, nothing, cc, |d| {
        pre(d)?;
        d.dmi_write(addr::DMCONTROL, DmControl { hartreset: true, dmactive: true, ..DmControl::default() }.pack())?;
        d.dmi_write(addr::DMCONTROL, DmControl { hartreset: true, hartsel: 1, dmactive: true, ..DmControl::default() }.pack())
    }));
    v
}

#[test]
fn every_rule_has_a_negative_caught_by_exactly_that_rule() {
    let cases = cases();
    let mut bad = Vec::new();
    for rule in Rule::ALL {
        match cases.iter().find(|(r, _)| r == rule) {
            None => bad.push(format!("{} has no negative", rule.id())),
            Some((_, got)) if got != &[*rule] => bad.push(format!("{}: caught by {:?}", rule.id(), got.iter().map(|r| r.id()).collect::<Vec<_>>())),
            _ => {}
        }
    }
    assert_eq!(cases.len(), Rule::ALL.len(), "one negative per rule");
    assert!(bad.is_empty(), "{bad:#?}");
}
