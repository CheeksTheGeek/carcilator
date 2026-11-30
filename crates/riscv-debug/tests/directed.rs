// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed twin tests of the rule checker: synthetic scans, DMI accesses (with their white-box probes), bus accesses and hart events are fed
//! straight into `Checker`, so that every compound condition has a test that drives each operand alone (the rule must fire) and the clean twin
//! (the rule must not fire), and every boundary is hit on both sides. These close the gaps the mutation run (`tools/riscv-debug/mutate.py`)
//! reported: a run with the reference DM exercises only the combinations the DM can produce.

use riscv_debug::checker::{Checker, CheckerCfg, Rule};
use riscv_debug::dm::{DmiEv, Event, Probe, Reason};
use riscv_debug::regs::{DmControl, addr, cause, ir};
use riscv_debug::scan::ScanEv;

const LIM: u64 = 1000;
const T: u64 = 100;

fn chk() -> Checker {
    Checker::new(CheckerCfg { resp_limit: LIM, cmd_limit: LIM })
}

/// Run `f` on a fresh checker and return the sorted set of violated rules (the violations are printed on a mismatch by the caller).
fn run(f: impl FnOnce(&mut Checker)) -> Vec<Rule> {
    let mut c = chk();
    f(&mut c);
    c.rules()
}

fn count(f: impl FnOnce(&mut Checker)) -> usize {
    let mut c = chk();
    f(&mut c);
    c.violations.len()
}

fn pr() -> Probe {
    Probe { dmactive: true, authenticated: true, ..Probe::default() }
}

fn ev(c: &mut Checker, write: bool, a: u32, wdata: u32, rdata: u32, pre: Probe, post: Probe) {
    c.event(&Event::Dmi(DmiEv { t: T, write, addr: a, wdata, rdata, pre, post }));
}

/// A write with an unchanged probe.
fn w(c: &mut Checker, a: u32, v: u32) {
    ev(c, true, a, v, 0, pr(), pr());
}

/// A read with an unchanged probe.
fn r(c: &mut Checker, a: u32, v: u32) {
    ev(c, false, a, 0, v, pr(), pr());
}

fn ctl(f: impl FnOnce(&mut DmControl)) -> u32 {
    let mut x = DmControl { dmactive: true, ..DmControl::default() };
    f(&mut x);
    x.pack()
}

fn dr(c: &mut Checker, code: u32, len: usize, dr_in: u64, dr_out: u64, rti: u32) {
    c.scan(&ScanEv::Dr { t: 0, ir: Some(code), len, dr_in, dr_out, rti_before: rti });
}

fn tap_reset(c: &mut Checker) {
    c.scan(&ScanEv::TapReset { t: 0 });
}

// ------------------------------------------------------------------------------------------------------------------- DTM

#[test]
fn after_reset_flag_has_exactly_its_lifetime() {
    // dr_in 5, dr_out 0xa = a one-bit register's answer; bit 0 of the "IDCODE" is 0
    let bypass_like = |c: &mut Checker| dr(c, ir::IDCODE, 32, 5, 0xa, 0);
    // no TAP reset seen: not "first scan after reset"
    assert_eq!(run(bypass_like), [Rule::IdcodeStable]);
    // right after the reset it is
    assert_eq!(run(|c| {
        tap_reset(c);
        bypass_like(c)
    }), [Rule::IdcodeAfterReset]);
    // an instruction register scan ends "after reset"
    assert_eq!(run(|c| {
        tap_reset(c);
        c.scan(&ScanEv::Ir { t: 0, len: 5, shifted: 1, captured: 1 });
        bypass_like(c)
    }), [Rule::IdcodeStable]);
    // so does the first IDCODE scan
    assert_eq!(run(|c| {
        tap_reset(c);
        dr(c, ir::IDCODE, 32, 0, 0x1000_0001, 0);
        bypass_like(c)
    }), [Rule::IdcodeStable]);
    // a 64-bit scan: the mask of the full width
    assert_eq!(run(|c| {
        tap_reset(c);
        dr(c, ir::IDCODE, 64, 5, 0xa, 0)
    }), [Rule::IdcodeAfterReset]);
    assert_eq!(run(|c| {
        tap_reset(c);
        dr(c, ir::IDCODE, 64, 5, 0x1000_0001, 0)
    }), []);
}

#[test]
fn reserved_instruction_is_bypass_at_every_length() {
    assert_eq!(run(|c| dr(c, 0x12, 2, 1, 0, 0)), [Rule::ReservedIrBypass]);
    assert_eq!(run(|c| dr(c, 0x12, 2, 1, 2, 0)), []);
    assert_eq!(run(|c| dr(c, 0x17, 64, 5, 0xb, 0)), [Rule::ReservedIrBypass]);
    assert_eq!(run(|c| dr(c, 0x17, 64, 5, 0xa, 0)), []);
    // a one-bit scan is not judged
    assert_eq!(run(|c| dr(c, 0x12, 1, 1, 0, 0)), []);
}

#[test]
fn dtmcs_fields_each_operand_alone() {
    let base = 0x71u64; // abits 7, version 1
    let bad = |d: u64| run(move |c| dr(c, ir::DTMCS, 32, 0, d, 0));
    assert_eq!(bad(base), []);
    assert_eq!(bad(0x70), []); // version 0
    assert_eq!(bad(0x7f), []); // version 15
    assert_eq!(bad(0x72), [Rule::DtmcsFields]); // version 2 alone
    assert_eq!(bad(base | 1 << 18), [Rule::DtmcsFields]);
    assert_eq!(bad(base | 1 << 31), [Rule::DtmcsFields]);
    assert_eq!(bad(base | 1 << 15), [Rule::DtmcsFields]);
    assert_eq!(bad(base | 1 << 16), [Rule::DtmcsFields]);
    assert_eq!(bad(base | 1 << 17), [Rule::DtmcsFields]);
}

#[test]
fn dmistat_reset_flag_lifetime() {
    let base = 0x71u64;
    // a fresh checker has not seen a reset write: the status must equal the last dmi op (0)
    assert_eq!(run(|c| dr(c, ir::DTMCS, 32, 0, base | 2 << 10, 0)), [Rule::DmistatMatches]);
    // dmireset written, then two reads: the first reads 0 (ok), the later one judged against the sticky op again
    assert_eq!(run(|c| {
        dr(c, ir::DTMCS, 32, 1 << 16, base, 0);
        dr(c, ir::DTMCS, 32, 0, base, 0);
        dr(c, ir::DTMCS, 32, 0, base | 2 << 10, 0);
    }), [Rule::DmistatMatches]);
    // right after the reset write a non-zero status is DmiResetClears
    assert_eq!(run(|c| {
        dr(c, ir::DTMCS, 32, 1 << 17, base, 0);
        dr(c, ir::DTMCS, 32, 0, base | 2 << 10, 0);
    }), [Rule::DmiResetClears]);
}

#[test]
fn read_data_is_judged_only_against_a_dm_read() {
    let go = |dm_read: Option<u32>| {
        run(move |c| {
            dr(c, ir::DMI, 41, u64::from(addr::HARTINFO) << 34 | 1, 0, 0);
            if let Some(v) = dm_read {
                r(c, addr::HARTINFO, v);
            }
            dr(c, ir::DMI, 41, 0, 0x55 << 2, 0);
        })
    };
    assert_eq!(go(None), []);
    assert_eq!(go(Some(0x55)), []);
    assert_eq!(go(Some(0x56)), [Rule::ReadDataMatchesDm]);
}

#[test]
fn busy_honours_idle_boundary() {
    let busy_after = |idle: u64, rti: u32| {
        run(move |c| {
            dr(c, ir::DTMCS, 32, 0, 0x71 | idle << 12, 0);
            dr(c, ir::DMI, 41, 0, 3, rti);
        })
    };
    assert_eq!(busy_after(3, 3), [Rule::BusyHonoursIdle]);
    assert_eq!(busy_after(3, 4), [Rule::BusyHonoursIdle]);
    assert_eq!(busy_after(3, 2), []);
    // no idle hint seen: nothing to hold the DTM to
    assert_eq!(run(|c| dr(c, ir::DMI, 41, 0, 3, 100)), []);
}

// ------------------------------------------------------------------------------------------------------- initial state

#[test]
fn system_bus_state_starts_and_resets_to_the_reset_values() {
    // fresh: sbreadonaddr / sbreadondata / sbautoincrement are 0
    assert_eq!(run(|c| w(c, addr::SBADDRESS0, 0x100)), []);
    assert_eq!(run(|c| r(c, addr::SBDATA0, 0)), []);
    let bus = |c: &mut Checker, a: u64| {
        c.event(&Event::SbBus { t: T, write: true, addr: a, size: 4, data: 0, ok: true });
        ev(c, false, addr::HARTINFO, 0, 0, Probe { sbaddr: a, ..pr() }, pr());
    };
    assert_eq!(run(|c| bus(c, 0x100)), []);
    // sbaddress incremented by the size when sbautoincrement is set
    assert_eq!(run(|c| {
        w(c, addr::SBCS, 1 << 16);
        c.event(&Event::SbBus { t: T, write: true, addr: 0x100, size: 4, data: 0, ok: true });
        ev(c, false, addr::HARTINFO, 0, 0, Probe { sbaddr: 0x100, ..pr() }, pr());
    }), [Rule::SbAutoincrement]);
    assert_eq!(run(|c| {
        w(c, addr::SBCS, 1 << 16);
        c.event(&Event::SbBus { t: T, write: true, addr: 0x100, size: 4, data: 0, ok: true });
        ev(c, false, addr::HARTINFO, 0, 0, Probe { sbaddr: 0x104, ..pr() }, pr());
    }), []);
    // dmactive = 0 resets them (spec 3.12.2): with the bits set before, the reset values are expected again
    let all = 1u32 << 20 | 1 << 16 | 1 << 15;
    let reset = |c: &mut Checker| {
        w(c, addr::SBCS, all);
        w(c, addr::DMCONTROL, 0);
        w(c, addr::DMCONTROL, 1);
    };
    assert_eq!(run(|c| {
        reset(c);
        w(c, addr::SBADDRESS0, 0x100)
    }), []);
    assert_eq!(run(|c| {
        reset(c);
        r(c, addr::SBDATA0, 0)
    }), []);
    assert_eq!(run(|c| {
        reset(c);
        bus(c, 0x100)
    }), []);
    // and without the reset they are in force
    assert_eq!(run(|c| {
        w(c, addr::SBCS, all);
        w(c, addr::SBADDRESS0, 0x100)
    }), [Rule::SbReadOnAddr]);
    assert_eq!(run(|c| {
        w(c, addr::SBCS, all);
        r(c, addr::SBDATA0, 0)
    }), [Rule::SbReadOnData]);
}

// ----------------------------------------------------------------------------------------------------------- system bus

fn started() -> Probe {
    Probe { sb_accesses: 1, ..pr() }
}

fn sbw(c: &mut Checker, a: u32, v: u32, pre: Probe, post: Probe) {
    ev(c, true, a, v, 0, pre, post);
}

/// The expectation of a bus write after an sbdata0 write of `data` at sbaddress 0x100.
fn write_expectation(c: &mut Checker, sbcs: u32, data: u32) {
    w(c, addr::SBCS, sbcs);
    sbw(c, addr::SBDATA0, data, Probe { sbaddr: 0x100, ..pr() }, Probe { sbaddr: 0x100, sb_accesses: 1, ..pr() });
}

fn bus_write(c: &mut Checker, a: u64, size: u32, data: u64) {
    c.event(&Event::SbBus { t: T, write: true, addr: a, size, data, ok: true });
}

#[test]
fn bus_write_compares_address_data_and_size_each_alone() {
    let case = |a: u64, size: u32, data: u64| {
        run(move |c| {
            write_expectation(c, 2 << 17, 0xaabb_ccdd);
            bus_write(c, a, size, data)
        })
    };
    assert_eq!(case(0x100, 4, 0xaabb_ccdd), []);
    assert_eq!(case(0x104, 4, 0xaabb_ccdd), [Rule::SbWriteOnData]);
    assert_eq!(case(0x100, 4, 0xaabb_ccde), [Rule::SbWriteOnData]);
    assert_eq!(case(0x100, 2, 0xaabb_ccdd), [Rule::SbWriteOnData]); // the size alone differs (4 expected)
    // an 8-byte access compares all the data (the mask of the full width)
    let wide = |data: u64| {
        run(move |c| {
            write_expectation(c, 3 << 17, 0x1234_5678);
            bus_write(c, 0x100, 8, data)
        })
    };
    assert_eq!(wide(0x1234_5678), []);
    assert_eq!(wide(0x1234_5679), [Rule::SbWriteOnData]);
}

#[test]
fn bus_read_mismatch_names_the_rule_of_the_trigger() {
    let rd = |c: &mut Checker, a: u64| c.event(&Event::SbBus { t: T, write: false, addr: a, size: 4, data: 0, ok: true });
    // sbreadondata alone: the sbdata0 read triggers it
    assert_eq!(run(|c| {
        w(c, addr::SBCS, 1 << 15);
        ev(c, false, addr::SBDATA0, 0, 0, Probe { sbaddr: 0x200, ..pr() }, Probe { sbaddr: 0x200, sb_accesses: 1, ..pr() });
        rd(c, 0x204)
    }), [Rule::SbReadOnData]);
    // both bits set: the address write triggered it
    assert_eq!(run(|c| {
        w(c, addr::SBCS, 1 << 20 | 1 << 15);
        sbw(c, addr::SBADDRESS0, 0x300, pr(), started());
        rd(c, 0x304)
    }), [Rule::SbReadOnAddr]);
    // sbreadonaddr alone
    assert_eq!(run(|c| {
        w(c, addr::SBCS, 1 << 20);
        sbw(c, addr::SBADDRESS0, 0x300, pr(), started());
        rd(c, 0x304)
    }), [Rule::SbReadOnAddr]);
    // a matching address is clean
    assert_eq!(run(|c| {
        w(c, addr::SBCS, 1 << 20);
        sbw(c, addr::SBADDRESS0, 0x300, pr(), started());
        rd(c, 0x300)
    }), []);
}

/// sbcs read that tells the checker which access sizes are supported (`mask`: sbaccess8 .. sbaccess128 in bits 0..4).
fn learn_sbcs(c: &mut Checker, mask: u32) {
    r(c, addr::SBCS, 1 << 29 | mask);
}

#[test]
fn bus_access_is_inhibited_by_either_error_alone() {
    let err = |sberror: u32, busyerr: bool| Probe { sberror, sbbusyerror: busyerr, ..pr() };
    for (e, b) in [(1, false), (0, true), (1, true)] {
        let pre = err(e, b);
        // sbaddress0 write
        assert_eq!(run(|c| sbw(c, addr::SBADDRESS0, 0x10, pre, Probe { sb_accesses: 1, ..pre })), [Rule::SbNoAccessOnError], "{e} {b}");
        assert_eq!(run(|c| sbw(c, addr::SBADDRESS0, 0x10, pre, Probe { sb_busy: true, ..pre })), [Rule::SbNoAccessOnError], "{e} {b}");
        assert_eq!(run(|c| sbw(c, addr::SBADDRESS0, 0x10, pre, pre)), [], "{e} {b}");
        // sbdata0 write
        assert_eq!(run(|c| sbw(c, addr::SBDATA0, 0x10, pre, Probe { sb_accesses: 1, ..pre })), [Rule::SbNoAccessOnError], "{e} {b}");
        assert_eq!(run(|c| sbw(c, addr::SBDATA0, 0x10, pre, Probe { sb_busy: true, ..pre })), [Rule::SbNoAccessOnError], "{e} {b}");
        assert_eq!(run(|c| sbw(c, addr::SBDATA0, 0x10, pre, pre)), [], "{e} {b}");
        // sbdata0 read
        assert_eq!(run(|c| ev(c, false, addr::SBDATA0, 0, 0, pre, Probe { sb_accesses: 1, ..pre })), [Rule::SbNoAccessOnError], "{e} {b}");
        assert_eq!(run(|c| ev(c, false, addr::SBDATA0, 0, 0, pre, Probe { sb_busy: true, ..pre })), [Rule::SbNoAccessOnError], "{e} {b}");
        assert_eq!(run(|c| ev(c, false, addr::SBDATA0, 0, 0, pre, pre)), [], "{e} {b}");
    }
}

#[test]
fn unsupported_size_conditions() {
    // the size is supported: mask bit n set; sbaccess 4 (128 bit) is the last implemented value
    let addr_write = |mask: u32, access: u32, post: Probe| {
        run(move |c| {
            learn_sbcs(c, mask);
            w(c, addr::SBCS, 1 << 20 | access << 17);
            sbw(c, addr::SBADDRESS0, 0x100, pr(), post)
        })
    };
    let performed = started();
    assert_eq!(addr_write(0x10, 4, performed), []);
    assert_eq!(addr_write(0x04, 4, performed), [Rule::SbUnsupportedSize]);
    assert_eq!(addr_write(0x04, 1, performed), [Rule::SbUnsupportedSize]);
    assert_eq!(addr_write(0x04, 2, performed), []);
    assert_eq!(addr_write(0x1f, 5, performed), [Rule::SbUnsupportedSize]); // above the implemented codes
    // not performed but sberror stays 0: unsupported was not reported
    assert_eq!(addr_write(0x04, 1, Probe { sb_busy: true, sberror: 4, ..pr() }), [Rule::SbUnsupportedSize]); // performed (busy) alone
    assert_eq!(addr_write(0x04, 1, Probe { sb_accesses: 1, sberror: 4, ..pr() }), [Rule::SbUnsupportedSize]); // performed (count) alone
    assert_eq!(addr_write(0x04, 1, Probe { sberror: 0, ..pr() }), [Rule::SbReadOnAddr]); // started == false != sbreadonaddr: other rule
    assert_eq!(addr_write(0x04, 1, Probe { sberror: 3, ..pr() }), [Rule::SbUnsupportedSize]); // wrong sberror alone
    assert_eq!(addr_write(0x04, 1, Probe { sberror: 4, ..pr() }), []); // reported correctly
    // sbdata0 write: the same decisions
    let data_write = |mask: u32, access: u32, post: Probe| {
        run(move |c| {
            learn_sbcs(c, mask);
            w(c, addr::SBCS, access << 17);
            sbw(c, addr::SBDATA0, 0x55, pr(), post)
        })
    };
    assert_eq!(data_write(0x10, 4, performed), []);
    assert_eq!(data_write(0x04, 4, performed), [Rule::SbUnsupportedSize]);
    assert_eq!(data_write(0x04, 1, performed), [Rule::SbUnsupportedSize]);
    assert_eq!(data_write(0x04, 2, performed), []);
    assert_eq!(data_write(0x04, 1, Probe { sberror: 4, ..pr() }), []);
    // started is any of: a counted access, busy, a changed sberror; when none of them happened sbdata0 write must have started one
    assert_eq!(data_write(0x04, 2, pr()), [Rule::SbWriteOnData]);
    assert_eq!(data_write(0x04, 2, Probe { sb_busy: true, ..pr() }), []);
    assert_eq!(data_write(0x04, 2, Probe { sberror: 2, ..pr() }), []);
    assert_eq!(data_write(0x04, 2, performed), []);
    // a supported size sets the expectation of the bus write (8 bytes at most), an unsupported one does not
    let after_write = |mask: u32, access: u32, post: Probe, a: u64| {
        run(move |c| {
            learn_sbcs(c, mask);
            w(c, addr::SBCS, access << 17);
            sbw(c, addr::SBDATA0, 0x55, Probe { sbaddr: 0x100, ..pr() }, Probe { sbaddr: 0x100, ..post });
            bus_write(c, a, 8, 0x55)
        })
    };
    assert_eq!(after_write(0x10, 4, performed, 0x104), [Rule::SbWriteOnData]);
    assert_eq!(after_write(0x10, 4, performed, 0x100), []);
    assert_eq!(after_write(0x04, 1, Probe { sberror: 4, ..pr() }, 0x104), []);
    assert_eq!(after_write(0x04, 1, Probe { sberror: 4, ..pr() }, 0x100), []);
    // without the sbcs read nothing is known about the sizes
    assert_eq!(run(|c| sbw(c, addr::SBDATA0, 0x55, pr(), performed)), []);
}

#[test]
fn sbdata_reads_while_busy() {
    let busy = Probe { sb_busy: true, ..pr() };
    let busy_err = Probe { sb_busy: true, sbbusyerror: true, ..pr() };
    assert_eq!(run(|c| ev(c, false, addr::SBDATA0, 0, 0, busy, busy_err)), []);
    assert_eq!(run(|c| ev(c, false, addr::SBDATA0, 0, 0, busy, busy)), [Rule::SbBusyError]);
    for a in [addr::SBDATA1, addr::SBDATA2, addr::SBDATA3] {
        assert_eq!(run(|c| ev(c, false, a, 0, 0, busy, busy_err)), []);
        assert_eq!(run(|c| ev(c, false, a, 0, 0, busy, busy)), [Rule::SbBusyError]);
        assert_eq!(run(|c| ev(c, false, a, 0, 0, pr(), pr())), []);
        assert_eq!(run(|c| ev(c, false, a, 0, 0, pr(), busy_err)), []);
    }
}

// ------------------------------------------------------------------------------------------------------------- hart events

fn dcsr(c: u32) -> u32 {
    4 << 28 | c << 6
}

fn halt(c: &mut Checker, hart: u32, reason: Reason, cause_v: u32) {
    c.event(&Event::Halt { t: T, hart, reason, cause: cause_v, dcsr: dcsr(cause_v), dpc: 0x100, pc: 0x100, instret: 11 });
}

#[test]
fn halt_cause_for_every_reason() {
    assert_eq!(run(|c| halt(c, 0, Reason::Ebreak, cause::EBREAK)), []);
    assert_eq!(run(|c| halt(c, 0, Reason::Ebreak, cause::HALTREQ)), [Rule::CauseMatchesReason]);
    assert_eq!(run(|c| halt(c, 0, Reason::HaltReq, cause::HALTREQ)), []);
    assert_eq!(run(|c| halt(c, 0, Reason::HaltReq, cause::EBREAK)), [Rule::CauseMatchesReason]);
    assert_eq!(run(|c| halt(c, 0, Reason::ResetHalt, cause::RESETHALTREQ)), []);
    assert_eq!(run(|c| halt(c, 0, Reason::ResetHalt, cause::HALTREQ)), []);
    assert_eq!(run(|c| halt(c, 0, Reason::ResetHalt, cause::EBREAK)), [Rule::CauseMatchesReason]);
    assert_eq!(run(|c| halt(c, 0, Reason::Step, cause::STEP)), [Rule::StepOneInstruction]); // no resume before
    assert_eq!(run(|c| {
        c.event(&Event::Resume { t: T, hart: 0, dpc: 0xf0, pc: 0xf0, step: true, instret: 10 });
        halt(c, 0, Reason::Step, cause::STEP)
    }), []);
}

#[test]
fn hart_numbers_beyond_the_tracked_64_are_ignored() {
    // 64 is the first hart number outside the per-hart tables
    assert_eq!(run(|c| halt(c, 64, Reason::Step, cause::STEP)), []);
    assert_eq!(run(|c| c.event(&Event::Resume { t: T, hart: 64, dpc: 0, pc: 0, step: true, instret: 1 })), []);
    assert_eq!(run(|c| c.event(&Event::Resume { t: T, hart: 70, dpc: 0, pc: 0, step: false, instret: 1 })), []);
    // a dmcontrol write selecting hart 64 builds no obligations, marks nothing, and a hart-0 state does not leak into it
    let sel64 = |f: &dyn Fn(&mut DmControl), pre: Probe, post: Probe| {
        let (a, b) = (Probe { hartsel: 64, ..pre }, Probe { hartsel: 64, ..post });
        let mut c = chk();
        ev(&mut c, true, addr::DMCONTROL, ctl(|x| f(x)), 0, a, b);
        c.tick(10 * LIM, &Probe::default());
        c.rules()
    };
    let one = Probe { available: 1, exists: 1, ..pr() };
    assert_eq!(sel64(&|x| x.haltreq = true, one, one), []);
    assert_eq!(sel64(&|x| x.resumereq = true, Probe { halted: 1, ..one }, Probe { halted: 1, ..one }), []);
    assert_eq!(sel64(&|x| x.ackhavereset = true, Probe { havereset: 1, ..one }, Probe { havereset: 1, ..one }), []);
    // resumereq + haltreq at hart 64 marks no hart: a later resume of hart 0 is not "resumed against haltreq"
    assert_eq!(run(|c| {
        ev(c, true, addr::DMCONTROL, ctl(|x| {
            x.haltreq = true;
            x.resumereq = true
        }), 0, Probe { hartsel: 64, ..one }, Probe { hartsel: 64, ..one });
        c.event(&Event::Resume { t: T, hart: 0, dpc: 0, pc: 0, step: false, instret: 1 })
    }), []);
    // haltsum0 of the window 64..95 reads 0 whatever hart 0 does
    assert_eq!(run(|c| ev(c, false, addr::HALTSUM0, 0, 0, Probe { halted: 1, hartsel: 64, ..pr() }, Probe { halted: 1, hartsel: 64, ..pr() })), []);
    // dmstatus of hart 64: nonexistent
    let v = 2 | 1 << 7 | 1 << 15 | 1 << 14;
    let p = Probe { exists: 1, available: 1, hartsel: 64, ..pr() };
    assert_eq!(run(|c| ev(c, false, addr::DMSTATUS, 0, v, p, p)), []);
}

// ------------------------------------------------------------------------------------------------- dmcontrol, resets, obligations

#[test]
fn no_change_while_busy_each_operand_alone() {
    let busy = Probe { cmd_busy: true, ..pr() };
    let one = |f: &dyn Fn(&mut DmControl), pre: Probe| run(|c| ev(c, true, addr::DMCONTROL, ctl(|x| f(x)), 0, pre, pre));
    assert_eq!(one(&|_| {}, busy), []);
    assert_eq!(one(&|x| x.hartsel = 1, busy), [Rule::NoChangeWhileBusy]);
    assert_eq!(one(&|x| x.haltreq = true, busy), [Rule::NoChangeWhileBusy]);
    assert_eq!(one(&|x| x.resumereq = true, busy), [Rule::NoChangeWhileBusy]);
    assert_eq!(one(&|x| x.ackhavereset = true, busy), [Rule::NoChangeWhileBusy]);
    assert_eq!(one(&|x| x.setresethaltreq = true, busy), [Rule::NoChangeWhileBusy]);
    assert_eq!(one(&|x| x.clrresethaltreq = true, busy), [Rule::NoChangeWhileBusy]);
    // the same writes with no command executing are fine
    assert_eq!(one(&|x| x.hartsel = 1, pr()), []);
    assert_eq!(one(&|x| x.haltreq = true, pr()), []);
}

#[test]
fn hartsel_stable_in_reset_each_operand_alone() {
    let two = |f: &dyn Fn(&mut DmControl)| {
        run(|c| {
            w(c, addr::DMCONTROL, ctl(|x| x.hartreset = true));
            w(c, addr::DMCONTROL, ctl(|x| {
                x.hartreset = true;
                f(x)
            }));
        })
    };
    assert_eq!(two(&|_| {}), []);
    assert_eq!(two(&|x| x.hartsel = 1), [Rule::HartselStableInReset]);
    assert_eq!(two(&|x| x.hasel = true), [Rule::HartselStableInReset]);
    // a hartsel change when hartreset was not on before is allowed
    assert_eq!(run(|c| {
        w(c, addr::DMCONTROL, ctl(|_| {}));
        w(c, addr::DMCONTROL, ctl(|x| {
            x.hartreset = true;
            x.hartsel = 1
        }));
    }), []);
}

fn exists1() -> Probe {
    Probe { exists: 1, available: 1, ..pr() }
}

/// A dmstatus read telling the checker that halt-on-reset is implemented (hart 0 running).
fn learn_rhr(c: &mut Checker) {
    let p = exists1();
    ev(c, false, addr::DMSTATUS, 0, 2 | 1 << 7 | 1 << 5 | 1 << 11 | 1 << 10, p, p);
}

#[test]
fn reset_sequences() {
    let p = |havereset: u64| Probe { havereset, ..exists1() };
    // ndmreset 1 -> 0 judges havereset
    let ndm = |h: u64| {
        run(move |c| {
            w(c, addr::DMCONTROL, ctl(|_| {}));
            ev(c, true, addr::DMCONTROL, ctl(|x| x.ndmreset = true), 0, p(0), p(0));
            ev(c, true, addr::DMCONTROL, ctl(|_| {}), 0, p(0), p(h));
        })
    };
    assert_eq!(ndm(0), [Rule::ResetSetsHavereset]);
    assert_eq!(ndm(1), []);
    // hartreset alone, rising marks the selected hart, the falling edge judges it
    let hr = |h: u64| {
        run(move |c| {
            ev(c, true, addr::DMCONTROL, ctl(|x| x.hartreset = true), 0, p(0), p(0));
            ev(c, true, addr::DMCONTROL, ctl(|_| {}), 0, p(0), p(h));
        })
    };
    assert_eq!(hr(0), [Rule::ResetSetsHavereset]);
    assert_eq!(hr(1), []);
    // no edge, no judgement: a reset that is held for several writes is judged at its end only
    assert_eq!(run(|c| {
        ev(c, true, addr::DMCONTROL, ctl(|x| x.ndmreset = true), 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, ctl(|x| x.ndmreset = true), 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, ctl(|x| x.ndmreset = true), 0, p(0), p(0));
    }), []);
    // ndmreset ends while hartreset is still on (and the other way round): not the end of the reset sequence
    assert_eq!(run(|c| {
        ev(c, true, addr::DMCONTROL, ctl(|x| x.hartreset = true), 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, ctl(|x| {
            x.hartreset = true;
            x.ndmreset = true
        }), 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, ctl(|x| x.ndmreset = true), 0, p(0), p(0)); // hartreset falls, ndmreset still on
    }), []);
    assert_eq!(run(|c| {
        ev(c, true, addr::DMCONTROL, ctl(|x| x.ndmreset = true), 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, ctl(|x| {
            x.hartreset = true;
            x.ndmreset = true
        }), 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, ctl(|x| x.hartreset = true), 0, p(0), p(0)); // ndmreset falls, hartreset still on
    }), []);
    // a Debug Module reset (dmactive = 0) in the middle is not an end of the sequence: nothing is judged when it is reactivated
    assert_eq!(run(|c| {
        ev(c, true, addr::DMCONTROL, ctl(|x| x.ndmreset = true), 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, 0, 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, ctl(|_| {}), 0, p(0), p(0));
    }), []);
    assert_eq!(run(|c| {
        ev(c, true, addr::DMCONTROL, ctl(|x| x.hartreset = true), 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, 0, 0, p(0), p(0));
        ev(c, true, addr::DMCONTROL, ctl(|_| {}), 0, p(0), p(0));
    }), []);
    // a write that selects a hart (no reset bit anywhere) marks nothing: hart 1 does not exist when written, exists at the end
    assert_eq!(run(|c| {
        let before = Probe { exists: 1, hartsel: 1, ..pr() };
        let after = Probe { exists: 3, havereset: 1, hartsel: 1, ..pr() };
        ev(c, true, addr::DMCONTROL, ctl(|x| x.hartsel = 1), 0, before, before);
        ev(c, true, addr::DMCONTROL, ctl(|x| {
            x.hartsel = 1;
            x.ndmreset = true
        }), 0, before, before);
        ev(c, true, addr::DMCONTROL, ctl(|x| x.hartsel = 1), 0, before, after);
    }), []);
}

#[test]
fn halt_on_reset_requests() {
    let p = Probe { havereset: 1, ..exists1() };
    let seq = |learn: bool, first: &dyn Fn(&mut DmControl), second: Option<&dyn Fn(&mut DmControl)>| {
        run(|c| {
            if learn {
                learn_rhr(c);
            }
            ev(c, true, addr::DMCONTROL, ctl(|x| first(x)), 0, p, p);
            if let Some(s) = second {
                ev(c, true, addr::DMCONTROL, ctl(|x| s(x)), 0, p, p);
            }
            ev(c, true, addr::DMCONTROL, ctl(|x| x.ndmreset = true), 0, p, p);
            ev(c, true, addr::DMCONTROL, ctl(|_| {}), 0, p, p);
            c.tick(10 * LIM, &Probe::default());
        })
    };
    // the request is only recorded when the DM says halt-on-reset is implemented
    assert_eq!(seq(true, &|x| x.setresethaltreq = true, None), [Rule::HaltOnReset]);
    assert_eq!(seq(false, &|x| x.setresethaltreq = true, None), []);
    // cleared again before the reset
    assert_eq!(seq(true, &|x| x.setresethaltreq = true, Some(&|x| x.clrresethaltreq = true)), []);
    // set and clear in one write: clear wins (and the write is a H1 violation)
    assert_eq!(seq(true, &|x| {
        x.setresethaltreq = true;
        x.clrresethaltreq = true
    }, None), [Rule::OneAction]);
    // only a clear: still nothing
    assert_eq!(seq(true, &|x| x.clrresethaltreq = true, None), []);
}

#[test]
fn halt_and_resume_obligations() {
    let at = |hartsel: u32, avail: u64| Probe { exists: 3, available: avail, hartsel, ..pr() };
    // a haltreq of an available running hart, withdrawn by a write with haltreq 0 (same selection): no obligation left
    assert_eq!(run(|c| {
        w(c, addr::DMCONTROL, ctl(|_| {}));
        ev(c, true, addr::DMCONTROL, ctl(|x| x.haltreq = true), 0, at(0, 1), at(0, 1));
        ev(c, true, addr::DMCONTROL, ctl(|_| {}), 0, at(0, 1), at(0, 1));
        c.tick(10 * LIM, &Probe::default());
    }), []);
    // the haltreq of hart 1 stays when the selection moves to hart 0 and haltreq is cleared there
    assert_eq!(run(|c| {
        ev(c, true, addr::DMCONTROL, ctl(|x| {
            x.haltreq = true;
            x.hartsel = 1
        }), 0, at(1, 2), at(1, 2));
        ev(c, true, addr::DMCONTROL, ctl(|_| {}), 0, at(0, 3), at(0, 3));
        c.tick(10 * LIM, &Probe::default());
    }), [Rule::HaltResponse]);
    // the same write removes only halt obligations: a resume obligation of the selected hart stays
    assert_eq!(run(|c| {
        let halted = Probe { halted: 1, ..at(0, 1) };
        ev(c, true, addr::DMCONTROL, ctl(|x| x.resumereq = true), 0, halted, halted);
        ev(c, true, addr::DMCONTROL, ctl(|_| {}), 0, halted, halted);
        c.tick(10 * LIM, &Probe::default());
    }), [Rule::ResumeResponse]);
    // the obligation exists only for an available running hart (halt) / a halted available hart (resume)
    let halt_req = |avail: u64, halted: u64| {
        run(move |c| {
            let p = Probe { halted, ..at(0, avail) };
            ev(c, true, addr::DMCONTROL, ctl(|x| x.haltreq = true), 0, p, p);
            c.tick(10 * LIM, &Probe { halted, ..Probe::default() });
        })
    };
    assert_eq!(halt_req(1, 0), [Rule::HaltResponse]);
    assert_eq!(halt_req(0, 0), []);
    assert_eq!(halt_req(1, 1), []);
    let resume_req = |pre_halted: u64, avail: u64| {
        run(move |c| {
            let pre = Probe { halted: pre_halted, ..at(0, avail) };
            ev(c, true, addr::DMCONTROL, ctl(|x| x.resumereq = true), 0, pre, Probe { halted: 0, ..pre });
            c.tick(10 * LIM, &Probe::default());
        })
    };
    assert_eq!(resume_req(1, 1), [Rule::ResumeResponse]);
    assert_eq!(resume_req(1, 0), []);
    assert_eq!(resume_req(0, 1), []);
    // resumereq together with haltreq: no resume obligation and a resume is a violation
    assert_eq!(run(|c| {
        let p = Probe { halted: 1, ..at(0, 1) };
        ev(c, true, addr::DMCONTROL, ctl(|x| {
            x.haltreq = true;
            x.resumereq = true
        }), 0, p, p);
        c.event(&Event::Resume { t: T, hart: 0, dpc: 0, pc: 0, step: false, instret: 1 });
        c.tick(10 * LIM, &Probe { halted: 1, ..Probe::default() });
    }), [Rule::ResumeIgnoredWithHaltreq]);
    // ackhavereset: havereset must clear (both before and after set -> violation), not when it was clear or is cleared
    let ack = |pre_h: u64, post_h: u64| {
        run(move |c| {
            let (a, b) = (Probe { havereset: pre_h, ..at(0, 1) }, Probe { havereset: post_h, ..at(0, 1) });
            ev(c, true, addr::DMCONTROL, ctl(|x| x.ackhavereset = true), 0, a, b);
        })
    };
    assert_eq!(ack(1, 1), [Rule::AckHavereset]);
    assert_eq!(ack(1, 0), []);
    assert_eq!(ack(0, 1), []);
}

#[test]
fn deadlines_are_inclusive() {
    let p = Probe { exists: 1, available: 1, ..pr() };
    let at_t = |t: u64| {
        run(move |c| {
            ev(c, true, addr::DMCONTROL, ctl(|x| x.haltreq = true), 0, p, p);
            c.tick(t, &Probe::default());
        })
    };
    assert_eq!(at_t(T + LIM), []);
    assert_eq!(at_t(T + LIM + 1), [Rule::HaltResponse]);
}

#[test]
fn command_limit_boundary_and_single_report() {
    let start = |c: &mut Checker| {
        ev(c, false, addr::HARTINFO, 0, 0, pr(), Probe { cmd_starts: 1, cmd_busy: true, ..pr() });
    };
    let busy = Probe { cmd_starts: 1, cmd_busy: true, ..pr() };
    assert_eq!(run(|c| {
        start(c);
        c.tick(T + LIM, &busy)
    }), []);
    assert_eq!(run(|c| {
        start(c);
        c.tick(T + LIM + 1, &busy)
    }), [Rule::CommandCompletes]);
    assert_eq!(count(|c| {
        start(c);
        c.tick(T + LIM + 1, &busy);
        c.tick(T + LIM + 2, &busy);
        c.tick(T + LIM + 3, &busy);
    }), 1);
    // a command that finished is not judged later, and a new command restarts the clock and the report
    assert_eq!(count(|c| {
        start(c);
        c.tick(T + LIM + 1, &busy);
        c.tick(T + LIM + 2, &Probe { cmd_starts: 1, ..pr() });
        ev(c, false, addr::HARTINFO, 0, 0, Probe { cmd_starts: 1, ..pr() }, Probe { cmd_starts: 2, cmd_busy: true, ..pr() });
        c.tick(T + 2 * LIM + 3, &Probe { cmd_starts: 2, cmd_busy: true, ..pr() });
    }), 2);
}

// ----------------------------------------------------------------------------------------------- stickiness of the status fields

#[test]
fn cmderr_clear_requires_a_write_of_one_to_abstractcs_while_idle() {
    let had = Probe { cmderr: 1, ..pr() };
    let none = Probe { cmderr: 0, ..pr() };
    // a legitimate clear
    assert_eq!(run(|c| ev(c, true, addr::ABSTRACTCS, 1 << 8, 0, had, none)), []);
    // the same bits written to another register do not clear it
    assert_eq!(run(|c| ev(c, true, addr::HAWINDOWSEL, 1 << 8, 0, had, none)), [Rule::CmderrSticky]);
    // a read does not either
    assert_eq!(run(|c| ev(c, false, addr::ABSTRACTCS, 1 << 8, 1 | 2 << 24, had, none)), [Rule::CmderrSticky]);
    // nor does a write while the command is executing
    let busy_had = Probe { cmd_busy: true, ..had };
    assert_eq!(run(|c| ev(c, true, addr::ABSTRACTCS, 1 << 8, 0, busy_had, Probe { cmd_busy: true, ..none })), [Rule::CmderrSticky]);
    // a write of the wrong bits does not
    assert_eq!(run(|c| ev(c, true, addr::ABSTRACTCS, 2 << 8, 0, had, none)), [Rule::CmderrSticky]);
}

#[test]
fn sberror_and_sbbusyerror_clears() {
    let had = Probe { sberror: 1, ..pr() };
    let none = Probe { sberror: 0, ..pr() };
    assert_eq!(run(|c| ev(c, true, addr::SBCS, 1 << 12, 0, had, none)), []);
    assert_eq!(run(|c| ev(c, true, addr::HAWINDOWSEL, 1 << 12, 0, had, none)), [Rule::SbErrorSticky]);
    assert_eq!(run(|c| ev(c, true, addr::SBCS, 1 << 12, 0, Probe { sb_busy: true, ..had }, Probe { sb_busy: true, ..none })), [Rule::SbErrorSticky]);
    assert_eq!(run(|c| ev(c, true, addr::SBCS, 2 << 12, 0, had, none)), [Rule::SbErrorSticky]);
    // sbbusyerror: cleared by writing 1 to bit 22 of sbcs only
    let be = Probe { sbbusyerror: true, ..pr() };
    assert_eq!(run(|c| ev(c, true, addr::SBCS, 1 << 22, 0, be, pr())), []);
    assert_eq!(run(|c| ev(c, true, addr::SBCS, 0, 0, be, pr())), [Rule::SbErrorSticky]);
    assert_eq!(run(|c| ev(c, true, addr::HAWINDOWSEL, 1 << 22, 0, be, pr())), [Rule::SbErrorSticky]);
    assert_eq!(run(|c| ev(c, true, addr::SBCS, 1 << 22, 0, be, be)), []);
    // a Debug Module reset clears everything
    assert_eq!(run(|c| ev(c, true, addr::DMCONTROL, 0, 0, Probe { cmderr: 1, sberror: 1, sbbusyerror: true, ..pr() }, Probe::default())), []);
}

// ---------------------------------------------------------------------------------------------------- command and busy guards

/// Writes and reads that must not be accepted while a command is executing: (name, address, is_write).
const GUARDED: [(&str, u32, bool); 6] = [
    ("abstractcs write", addr::ABSTRACTCS, true),
    ("abstractauto write", addr::ABSTRACTAUTO, true),
    ("data0 write", addr::DATA0, true),
    ("progbuf0 write", addr::PROGBUF0, true),
    ("data0 read", addr::DATA0, false),
    ("command write", addr::COMMAND, true),
];

#[test]
fn busy_error_guards_every_operand() {
    // (cmderr before, cmderr after) -> rules; the progbuf / abstractauto / data cases also hold for every guarded access
    for &(name, a, write) in &GUARDED {
        let go = |pre_err: u32, post_err: u32| {
            run(move |c| {
                let pre = Probe { cmd_busy: true, cmderr: pre_err, ..pr() };
                let post = Probe { cmd_busy: true, cmderr: post_err, ..pr() };
                ev(c, write, a, 0, 0, pre, post);
            })
        };
        assert_eq!(go(0, 1), [], "{name}: busy error raised");
        assert_eq!(go(0, 0), [Rule::BusyCmderr], "{name}: nothing raised");
        assert_eq!(go(0, 2), [Rule::BusyCmderr], "{name}: wrong error");
        assert_eq!(go(2, 2), [], "{name}: an earlier error stays");
        assert_eq!(go(1, 1), [], "{name}: busy again");
        // not busy: the guard does not apply
        let idle = run(|c| ev(c, write, a, 0, 0, Probe { cmderr: 0, ..pr() }, Probe { cmderr: 0, ..pr() }));
        assert!(!idle.contains(&Rule::BusyCmderr), "{name}: {idle:?}");
    }
    // a command that starts while busy is a violation even when cmderr is already set or is raised properly
    let cmd = |pre_err: u32, post_err: u32, started: bool| {
        run(move |c| {
            let pre = Probe { cmd_busy: true, cmderr: pre_err, ..pr() };
            let post = Probe { cmd_busy: true, cmderr: post_err, cmd_starts: u64::from(started), ..pr() };
            ev(c, true, addr::COMMAND, 0, 0, pre, post)
        })
    };
    assert_eq!(cmd(0, 1, true), [Rule::BusyCmderr]);
    assert_eq!(cmd(2, 2, true), [Rule::BusyCmderr]);
    assert_eq!(cmd(0, 0, false), [Rule::BusyCmderr]);
    assert_eq!(cmd(0, 1, false), []);
    assert_eq!(cmd(2, 2, false), []);
}

#[test]
fn command_rules() {
    let idle = pr();
    let cmd = |c: u32, pre_err: u32, post_err: u32, started: bool, halted: u64| {
        run(move |k| {
            let pre = Probe { cmderr: pre_err, ..idle };
            let post = Probe { cmderr: post_err, cmd_starts: u64::from(started), halted, ..idle };
            ev(k, true, addr::COMMAND, c, 0, pre, post)
        })
    };
    // while cmderr is set no command starts
    assert_eq!(cmd(0, 3, 3, true, 0), [Rule::CmderrInhibit]);
    assert_eq!(cmd(0, 3, 3, false, 0), []);
    // reserved command types
    assert_eq!(cmd(3 << 24, 0, 0, false, 0), [Rule::UnsupportedCmdType]);
    assert_eq!(cmd(3 << 24, 0, 2, false, 0), []);
    assert_eq!(cmd(3 << 24, 0, 2, true, 0), [Rule::UnsupportedCmdType]);
    assert_eq!(cmd(3 << 24, 0, 1, false, 0), [Rule::UnsupportedCmdType]);
    assert_eq!(cmd(0xff << 24, 0, 0, false, 0), [Rule::UnsupportedCmdType]);
    assert_eq!(cmd(2 << 24, 0, 0, false, 0), []);
    // the size of an Access Register transfer
    let xfer = 1u32 << 17;
    assert_eq!(cmd(xfer | 5 << 20, 0, 0, false, 0), [Rule::BadAarsize]);
    assert_eq!(cmd(xfer | 5 << 20, 0, 2, true, 0), [Rule::BadAarsize]);
    assert_eq!(cmd(xfer | 5 << 20, 0, 2, false, 0), []);
    assert_eq!(cmd(xfer | 1 << 20, 0, 0, true, 0), [Rule::BadAarsize]);
    assert_eq!(cmd(xfer | 2 << 20, 0, 0, true, 0), []);
    assert_eq!(cmd(xfer | 4 << 20, 0, 0, true, 0), []);
    // no transfer: the size is not looked at; another command type: neither
    assert_eq!(cmd(5 << 20, 0, 0, false, 0), []);
    assert_eq!(cmd(1 << 24 | xfer | 5 << 20, 0, 0, false, 0), []);
    // a register that does not exist
    assert_eq!(cmd(xfer | 3 << 20 | 0x1040, 0, 0, false, 1), [Rule::NoSuchRegister]);
    assert_eq!(cmd(xfer | 3 << 20 | 0x1040, 0, 3, false, 1), []);
}

#[test]
fn command_while_control_bits_are_set() {
    let after = |f: &dyn Fn(&mut DmControl)| {
        run(|c| {
            w(c, addr::DMCONTROL, ctl(|x| f(x)));
            w(c, addr::COMMAND, 0);
        })
    };
    assert_eq!(after(&|_| {}), []);
    assert_eq!(after(&|x| x.haltreq = true), [Rule::ControlClearAtCommand]);
    assert_eq!(after(&|x| x.resumereq = true), [Rule::ControlClearAtCommand]);
    assert_eq!(after(&|x| x.ackhavereset = true), [Rule::ControlClearAtCommand]);
    assert_eq!(after(&|x| x.setresethaltreq = true), []);
}

// ----------------------------------------------------------------------------------------------------------- data registers

fn learn_abstractcs(c: &mut Checker, dc: u32, pb: u32) {
    r(c, addr::ABSTRACTCS, dc | pb << 24);
}

#[test]
fn data_and_progbuf_bounds() {
    // data1 is the last implemented word of datacount 2; data2 is the first that is not
    let data = |wr: u32, rd: u32, rv: u32| {
        run(move |c| {
            learn_abstractcs(c, 2, 2);
            w(c, addr::DATA0 + wr, 0x55);
            r(c, addr::DATA0 + rd, rv)
        })
    };
    assert_eq!(data(1, 1, 0x55), []);
    assert_eq!(data(1, 1, 0x56), [Rule::DataRetained]);
    assert_eq!(data(2, 2, 0), []); // not implemented: the write is dropped, the read of 0 is fine
    assert_eq!(data(2, 2, 1), [Rule::UnimplementedReadsZero]);
    assert_eq!(data(3, 3, 1), [Rule::UnimplementedReadsZero]);
    let prog = |rv: u32| {
        run(move |c| {
            learn_abstractcs(c, 2, 2);
            r(c, addr::PROGBUF0 + 2, rv)
        })
    };
    assert_eq!(prog(0), []);
    assert_eq!(prog(1), [Rule::UnimplementedReadsZero]);
    // abstractauto of a word beyond the implemented ones is not consulted by a write there
    assert_eq!(run(|c| {
        learn_abstractcs(c, 2, 2);
        r(c, addr::ABSTRACTAUTO, 1 << 18);
        w(c, addr::PROGBUF0 + 2, 0x13)
    }), []);
    assert_eq!(run(|c| {
        learn_abstractcs(c, 2, 2);
        r(c, addr::ABSTRACTAUTO, 1 << 17);
        w(c, addr::PROGBUF0 + 1, 0x13)
    }), [Rule::AutoexecTriggers]);
    // the data words are forgotten when a command starts; a read of a word does not forget them
    let two_reads = |starts_on_first_read: bool, second: u32| {
        run(move |c| {
            w(c, addr::DATA0, 5);
            let post = Probe { cmd_starts: u64::from(starts_on_first_read), ..pr() };
            ev(c, false, addr::DATA0, 0, 5, pr(), post);
            ev(c, false, addr::DATA0, 0, second, post, post)
        })
    };
    assert_eq!(two_reads(false, 5), []);
    assert_eq!(two_reads(false, 7), [Rule::DataRetained]);
    assert_eq!(two_reads(true, 7), []);
}

#[test]
fn autoexec_is_not_judged_while_busy_or_with_an_error() {
    let aa1 = |c: &mut Checker| r(c, addr::ABSTRACTAUTO, 1);
    // cmderr set (no command can start): no AutoexecTriggers
    assert_eq!(run(|c| {
        aa1(c);
        ev(c, true, addr::DATA0, 1, 0, Probe { cmderr: 1, ..pr() }, Probe { cmderr: 1, ..pr() })
    }), []);
    // clean state: bit set but no command -> violation; command -> clean
    assert_eq!(run(|c| {
        aa1(c);
        w(c, addr::DATA0, 1)
    }), [Rule::AutoexecTriggers]);
    assert_eq!(run(|c| {
        aa1(c);
        ev(c, true, addr::DATA0, 1, 0, pr(), Probe { cmd_starts: 1, ..pr() })
    }), []);
}

// -------------------------------------------------------------------------------------------------------------- reads

#[test]
fn dmstatus_havereset_resumeack_each_operand_alone() {
    // two selected harts, both halted; hart 0 has havereset and resumeack, hart 1 has neither: all = 0, any = 1
    let p = Probe { exists: 3, available: 3, halted: 3, havereset: 1, resumeack: 1, hartsel: 0, hasel: true, hamask: 3, ..pr() };
    let base = 2u32 | 1 << 7 | 1 << 9 | 1 << 8 | 1 << 18 | 1 << 16;
    let go = |v: u32| run(move |c| ev(c, false, addr::DMSTATUS, 0, v, p, p));
    assert_eq!(go(base), []);
    assert_eq!(go(base | 1 << 19), [Rule::ResumeackHavereset]);
    assert_eq!(go(base & !(1 << 18)), [Rule::ResumeackHavereset]);
    assert_eq!(go(base | 1 << 17), [Rule::ResumeackHavereset]);
    assert_eq!(go(base & !(1 << 16)), [Rule::ResumeackHavereset]);
}

#[test]
fn dmcontrol_write_only_bits_each_alone() {
    let go = |v: u32| run(move |c| ev(c, false, addr::DMCONTROL, 0, v, pr(), pr()));
    assert_eq!(go(1), []);
    for b in [31, 30, 28, 3, 2] {
        assert_eq!(go(1 | 1 << b), [Rule::WriteOnlyReadZero], "bit {b}");
    }
    // hartreset (29) and ndmreset (1) read back
    assert_eq!(go(1 | 1 << 29), []);
    assert_eq!(go(1 | 1 << 1), []);
}

#[test]
fn abstractcs_fields_each_operand_alone() {
    let ok = 2u32 | 2 << 24;
    let go = |v: u32| run(move |c| r(c, addr::ABSTRACTCS, v));
    assert_eq!(go(ok), []);
    assert_eq!(go(1 | 2 << 24), []);
    assert_eq!(go(12 | 2 << 24), []);
    assert_eq!(go(2 | 16 << 24), []); // progbufsize 16 is the largest
    assert_eq!(go(2), []); // progbufsize 0
    assert_eq!(go(2 << 24), [Rule::AbstractcsFields]); // datacount 0
    assert_eq!(go(13 | 2 << 24), [Rule::AbstractcsFields]);
    assert_eq!(go(2 | 17 << 24), [Rule::AbstractcsFields]);
    assert_eq!(go(ok | 6 << 8), [Rule::AbstractcsFields]);
    assert_eq!(go(ok | 5 << 8), []);
    for b in [31, 30, 29, 23, 13, 11, 7, 4] {
        assert_eq!(go(ok | 1 << b), [Rule::AbstractcsFields], "reserved bit {b}");
    }
    // busy (12) is a field
    assert_eq!(go(ok | 1 << 12), []);
    // constant: a second read with another datacount or progbufsize
    assert_eq!(run(|c| {
        r(c, addr::ABSTRACTCS, ok);
        r(c, addr::ABSTRACTCS, ok)
    }), []);
    assert_eq!(run(|c| {
        r(c, addr::ABSTRACTCS, ok);
        r(c, addr::ABSTRACTCS, 3 | 2 << 24)
    }), [Rule::AbstractcsFields]);
    assert_eq!(run(|c| {
        r(c, addr::ABSTRACTCS, ok);
        r(c, addr::ABSTRACTCS, 2 | 3 << 24)
    }), [Rule::AbstractcsFields]);
}

#[test]
fn locked_reads() {
    let locked = Probe { authenticated: false, ..pr() };
    let go = |a: u32, v: u32| run(move |c| ev(c, false, a, 0, v, locked, locked));
    assert_eq!(go(addr::DMCONTROL, 1), []);
    assert_eq!(go(addr::DMCONTROL, 2), [Rule::LockedReadsZero]);
    assert_eq!(go(addr::HARTINFO, 1), [Rule::LockedReadsZero]);
    assert_eq!(go(addr::HARTINFO, 0), []);
    assert_eq!(go(addr::DATA0, 1), [Rule::LockedReadsZero]);
}

// ----------------------------------------------------------------------------------------------------------- hartinfo etc.

#[test]
fn haltsum_window() {
    let p = Probe { halted: 0b101, hartsel: 0, ..pr() };
    assert_eq!(run(|c| ev(c, false, addr::HALTSUM0, 0, 0b101, p, p)), []);
    assert_eq!(run(|c| ev(c, false, addr::HALTSUM0, 0, 0b100, p, p)), [Rule::HaltsumMatches]);
    // a hartsel inside the window selects the same window
    let q = Probe { halted: 0b101, hartsel: 31, ..pr() };
    assert_eq!(run(|c| ev(c, false, addr::HALTSUM0, 0, 0b101, q, q)), []);
    let hi = Probe { halted: 1 << 63, hartsel: 32, ..pr() };
    assert_eq!(run(|c| ev(c, false, addr::HALTSUM0, 0, 1 << 31, hi, hi)), []);
}
