// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The RISC-V debug rule checker: named, cited rules over the JTAG DTM scans ([`ScanEv`]), the DMI bus and the Debug Module's
//! behaviour ([`Event`]: register accesses with a white-box [`Probe`] before and after, system bus accesses, hart halt / resume).
//!
//! Rule families: `RVD-D*` the JTAG DTM (spec 6.1), `RVD-M*` Debug Module registers (3.12), `RVD-A*` abstract commands and data /
//! program buffer registers (3.6, 3.7, 3.12.6-3.12.12), `RVD-S*` system bus access (3.9, 3.12.18-3.12.26), `RVD-R*` run control and
//! resets (3.2, 3.4, 3.5), `RVD-C*` hart behaviour in debug (4.1-4.8), `RVD-H*` obligations of the debugger (3.6, 3.12.2).
//! Spec = "RISC-V External Debug Support, version 0.13.2" (section numbers are its own). Where the spec leaves a number open
//! (response time limits) the limit is a parameter of [`CheckerCfg`] and is marked "defined here".
//!
//! Rules that need the Debug Module's internal state (cmderr, busy, which harts are halted, ...) read it from the [`Probe`]: the
//! reference DM and the SV reference DM both export it. The DTM rules need only the JTAG pins.

use crate::dm::{DmiEv, Event, Probe, Reason};
use crate::regs::{DmControl, addr, cause, ir};
use crate::scan::ScanEv;
use periph::{Ps, Violation, rule_enum};

rule_enum! {
    /// A RISC-V debug rule.
    pub enum Rule {
        IdcodeAfterReset => ("RVD-D1", "spec 6.1.2, 6.1.3", "after a TAP reset the instruction register selects IDCODE: the first data scan returns an identification register whose bit 0 is 1"),
        IdcodeStable => ("RVD-D2", "spec 6.1.3", "every IDCODE scan returns the same value and bit 0 is 1"),
        DtmcsFields => ("RVD-D3", "spec 6.1.4", "dtmcs reserved bits (31:18, 15) and the write-1-only dmireset / dmihardreset bits read 0 and version is 0, 1 or 15"),
        AbitsRange => ("RVD-D4", "spec 3.1, 6.1.4", "dtmcs.abits is between 7 and 32 (the DMI uses 7 to 32 address bits)"),
        StickyStatus => ("RVD-D5", "spec 6.1.5 (op 2 and 3 are sticky)", "once a dmi scan returned op 2 or 3 every later dmi scan returns the same op until dmireset or dmihardreset is written"),
        NopNeverFails => ("RVD-D6", "spec 6.1.5 (op 0 nop)", "the scan after a nop never reports busy or error unless the status was already sticky"),
        OpNeverReserved => ("RVD-D7", "spec 6.1.5 (op 1, 3 on write)", "a dmi scan never returns the reserved op value 1"),
        BusyHonoursIdle => ("RVD-D8", "spec 6.1.4 (idle)", "a dmi scan is not answered busy when at least dtmcs.idle Run-Test/Idle cycles separated it from the previous scan"),
        DmiResetClears => ("RVD-D9", "spec 6.1.4 (dmireset, dmihardreset)", "after dmireset or dmihardreset is written dtmcs.dmistat reads 0"),
        DmistatMatches => ("RVD-D10", "spec 6.1.4 (dmistat)", "dtmcs.dmistat equals the sticky op of the last dmi scan (0 when none)"),
        ReservedIrBypass => ("RVD-D11", "spec 6.1.2 (Table 6.1)", "the reserved instruction codes 0x12 - 0x17 select the one-bit BYPASS register"),
        IrLength => ("RVD-D12", "spec 6.1.2", "the instruction register of a DTM TAP has at least 5 bits"),
        ReadDataMatchesDm => ("RVD-D13", "spec 6.1.5 (data)", "the data a dmi scan returns for a read is the value the Debug Module read"),
        WriteReachesDm => ("RVD-D14", "spec 6.1.5 (Update-DR starts the operation)", "a dmi write that completes without error reaches the Debug Module with its address and data"),

        DmstatusVersion => ("RVD-M1", "spec 3.12.1 (version)", "dmstatus.version is 1, 2 or 15 when the Debug Module is present (0 means none)"),
        DmstatusReserved => ("RVD-M2", "spec 3.12.1", "the reserved bits of dmstatus (31:23, 21:20) read 0"),
        DmstatusConsistent => ("RVD-M3", "spec 3.4, 3.12.1", "every all* bit of dmstatus implies its any* bit, and a hart is in exactly one state: at most one of allhalted, allrunning, allunavail, allnonexistent is set"),
        DmstatusMatchesHarts => ("RVD-M4", "spec 3.4, 3.12.1", "dmstatus.{all,any}{halted,running,unavail,nonexistent} describe the currently selected harts"),
        ResumeackHavereset => ("RVD-M5", "spec 3.2, 3.5, 3.12.1", "dmstatus.{all,any}{resumeack,havereset} describe the currently selected harts"),
        ImpebreakProgbuf1 => ("RVD-M6", "spec 3.12.1 (impebreak)", "impebreak is 1 when progbufsize is 1"),
        LockedReadsZero => ("RVD-M7", "spec 3.11", "while authenticated is 0 every register except dmstatus (authenticated, authbusy, version), dmcontrol.dmactive and authdata reads 0"),
        DmactiveReset => ("RVD-M8", "spec 3.12.2 (dmactive)", "while dmactive is 0 the Debug Module state has its reset values: dmcontrol reads 0, cmderr is 0 and data0 reads 0"),
        HartselMask => ("RVD-M9", "spec 3.12.2 (HARTSELLEN)", "hartsel reads back only bits that were written, and the number of implemented bits does not change"),
        WriteOnlyReadZero => ("RVD-M10", "spec 1.2.2 Table 1.2, 3.12.2", "the write-only dmcontrol fields (haltreq, resumereq, ackhavereset, setresethaltreq, clrresethaltreq) read 0"),
        UnimplementedReadsZero => ("RVD-M11", "spec 3.12 (unimplemented registers)", "an unimplemented Debug Module register (including data / progbuf beyond datacount / progbufsize) reads 0"),
        HawindowReadback => ("RVD-M12", "spec 3.12.4, 3.12.5", "hawindow reads back only bits that were written to the selected window"),
        HaltsumMatches => ("RVD-M13", "spec 3.12.14", "haltsum0 bit n reflects whether hart {hartsel[19:5], 5'hn} is halted"),

        CmderrInhibit => ("RVD-A1", "spec 3.12.6, 3.12.7 (cmderr)", "while cmderr is non-zero a write to command starts no command"),
        CmderrSticky => ("RVD-A2", "spec 3.12.6 (cmderr is R/W1C)", "cmderr only changes by being set from 0 or by writing 1s to its bits in abstractcs"),
        BusyCmderr => ("RVD-A3", "spec 3.12.6, 3.12.7, 3.12.11", "writing command, abstractauto, a data or a progbuf register while a command is executing sets cmderr to 1 (busy) and changes nothing"),
        UnsupportedCmdType => ("RVD-A4", "spec 3.6.1 (Table 3.2), 3.6", "a command with a reserved cmdtype is not started and sets cmderr to 2 (not supported)"),
        BadAarsize => ("RVD-A5", "spec 3.6.1.1 (aarsize), 3.6", "an Access Register transfer with a reserved aarsize (not 2, 3 or 4) is not started and sets cmderr"),
        NoSuchRegister => ("RVD-A6", "spec 3.6.1.1, Table 3.3", "an Access Register transfer to a register number that does not exist (0x1040 - 0xbfff) sets cmderr to 3 (exception)"),
        DataRetained => ("RVD-A7", "spec 3.12.11, 3.12.12", "data and progbuf registers read back the last value written, until a command may have changed them"),
        CommandCompletes => ("RVD-A8", "spec 3.6 (busy), limit defined here", "a command that has started is not busy for longer than the command limit"),
        AutoexecTriggers => ("RVD-A9", "spec 3.12.8", "an access to a data / progbuf word whose abstractauto bit is 1 executes command again, and one whose bit is 0 does not"),
        AbstractcsFields => ("RVD-A10", "spec 3.12.6", "abstractcs: datacount is 1 to 12, progbufsize at most 16, both constant, cmderr is not 6 and the reserved bits read 0"),

        SbcsFields => ("RVD-S1", "spec 3.12.18", "sbcs: sbversion is 0 or 1 and the reserved bits 28:23 read 0"),
        SbBusyError => ("RVD-S2", "spec 3.12.18 (sbbusyerror), 3.12.19, 3.12.23", "a bus access initiated or an sbdata read while sbbusy is 1 sets sbbusyerror and does nothing else"),
        SbErrorSticky => ("RVD-S3", "spec 3.12.18 (sberror, sbbusyerror are R/W1C)", "sberror and sbbusyerror stay set until cleared by writing 1 to them in sbcs"),
        SbNoAccessOnError => ("RVD-S4", "spec 3.12.18, 3.12.23", "no system bus access starts while sberror or sbbusyerror is set"),
        SbUnsupportedSize => ("RVD-S5", "spec 3.12.18 (sbaccess)", "an access with an unsupported sbaccess is not performed and sets sberror to 4"),
        SbReadOnAddr => ("RVD-S6", "spec 3.12.18 (sbreadonaddr), 3.12.19", "a write to sbaddress0 starts a bus read at the new address iff sbreadonaddr is set"),
        SbWriteOnData => ("RVD-S7", "spec 3.12.23", "a write to sbdata0 performs a bus write of the new data to sbaddress"),
        SbReadOnData => ("RVD-S8", "spec 3.12.18 (sbreadondata), 3.12.23", "a read of sbdata0 starts a bus read at sbaddress iff sbreadondata is set"),
        SbAutoincrement => ("RVD-S9", "spec 3.12.18 (sbautoincrement)", "after a successful bus access sbaddress is incremented by the access size iff sbautoincrement is set"),

        HaltResponse => ("RVD-R1", "spec 3.5 (response in less than one second; limit defined here)", "a running, available selected hart halts within the response limit after haltreq is written 1"),
        ResumeResponse => ("RVD-R2", "spec 3.5, C.1.1 (limit defined here)", "a halted selected hart resumes and sets its resume ack within the response limit after resumereq is written 1"),
        ResumeIgnoredWithHaltreq => ("RVD-R3", "spec 3.12.2 (resumereq)", "resumereq is ignored when haltreq is written 1 in the same write"),
        ResetSetsHavereset => ("RVD-R4", "spec 3.2 (havereset)", "after ndmreset or hartreset has been asserted and deasserted every reset hart has its havereset bit set"),
        AckHavereset => ("RVD-R5", "spec 3.2, 3.12.2 (ackhavereset)", "writing ackhavereset clears havereset for the selected harts"),
        HaltOnReset => ("RVD-R6", "spec 3.5, 4.5 (resethaltreq; limit defined here)", "a hart whose halt-on-reset request is set halts when it comes out of reset"),

        DpcOnEntry => ("RVD-C1", "spec 4.8.2 (Table 4.3)", "on entry to Debug Mode dpc is the address of the ebreak (ebreak) or of the next instruction (halt request, step, halt out of reset)"),
        CauseMatchesReason => ("RVD-C2", "spec 4.8.1 (cause)", "dcsr.cause reports why Debug Mode was entered (ebreak 1, haltreq 3, step 4, resethaltreq 5 or 3)"),
        StepOneInstruction => ("RVD-C3", "spec 4.4", "with dcsr.step set a resumed hart executes exactly one instruction and re-enters Debug Mode with cause 4"),
        ResumeAtDpc => ("RVD-C4", "spec 4.8.2", "when resuming the program counter is the value of dpc"),
        DcsrOnEntry => ("RVD-C5", "spec 4.8.1 (xdebugver, cause)", "in Debug Mode dcsr.xdebugver is 4 and dcsr.cause is 1 to 5"),

        OneAction => ("RVD-H1", "spec 3.12.2", "a write to dmcontrol writes 1 to at most one of resumereq, hartreset, ackhavereset, setresethaltreq, clrresethaltreq"),
        ControlClearAtCommand => ("RVD-H2", "spec 3.6", "haltreq, resumereq and ackhavereset are 0 when an abstract command is started"),
        NoChangeWhileBusy => ("RVD-H3", "spec 3.6, 3.12.2", "while a command is executing hartsel is not changed and haltreq, resumereq, ackhavereset, setresethaltreq, clrresethaltreq are not written 1"),
        HartselStableInReset => ("RVD-H4", "spec 3.12.2 (hartreset)", "while hartreset is 1 the selected harts are not changed"),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CheckerCfg {
    /// Limit for a hart to halt / resume / halt out of reset after the request. Spec 3.5: "less than one second" (1_000_000_000_000 ps);
    /// simulations pass a smaller limit, "defined here".
    pub resp_limit: Ps,
    /// Limit for `busy` of an abstract command (defined here; the spec only says commands may hang).
    pub cmd_limit: Ps,
}

impl Default for CheckerCfg {
    fn default() -> CheckerCfg {
        CheckerCfg { resp_limit: 1_000_000_000_000, cmd_limit: 1_000_000_000_000 }
    }
}

#[derive(Debug)]
struct Obl {
    hart: usize,
    deadline: Ps,
    rule: Rule,
}

#[derive(Debug)]
pub struct Checker {
    pub cfg: CheckerCfg,
    pub violations: Vec<Violation<Rule>>,
    // DTM
    after_reset: bool,
    idcode: Option<u64>,
    idle_hint: Option<u32>,
    sticky: u32,
    prev_req: Option<(u32, u32, u32)>,
    prev_op_was_nop: bool,
    dm_read_since: Option<u32>,
    dm_writes_since: Vec<(u32, u32)>,
    reset_written: bool,
    // DM
    datacount: Option<u32>,
    progbufsize: Option<u32>,
    data: [Option<u32>; 12],
    progbuf: [Option<u32>; 16],
    aa: Option<u32>,
    aa_support: Option<u32>,
    has_rhr: bool,
    hartsel_mask: Option<u32>,
    hartsel_written: u32,
    hawin: [Option<u32>; 8],
    hawindowsel: u32,
    sb_access: u32,
    sb_readonaddr: bool,
    sb_readondata: bool,
    sb_autoinc: bool,
    sb_mask: Option<u32>,
    sb_expect_write: Option<(u64, u64, u32)>,
    sb_expect_read: Option<u64>,
    sb_inc_expect: Option<u64>,
    last_ctl: DmControl,
    no_resume: u64,
    resethalt: u64,
    resetting: u64,
    obls: Vec<Obl>,
    cmd_start: Option<Ps>,
    cmd_reported: bool,
    resume_instret: [Option<(u64, bool)>; 64],
    halted_prev: u64,
    pub t: Ps,
}

impl Checker {
    pub fn new(cfg: CheckerCfg) -> Checker {
        Checker {
            cfg,
            violations: Vec::new(),
            after_reset: false,
            idcode: None,
            idle_hint: None,
            sticky: 0,
            prev_req: None,
            prev_op_was_nop: false,
            dm_read_since: None,
            dm_writes_since: Vec::new(),
            reset_written: false,
            datacount: None,
            progbufsize: None,
            data: [None; 12],
            progbuf: [None; 16],
            aa: None,
            aa_support: None,
            has_rhr: false,
            hartsel_mask: None,
            hartsel_written: 0,
            hawin: [None; 8],
            hawindowsel: 0,
            sb_access: 2,
            sb_readonaddr: false,
            sb_readondata: false,
            sb_autoinc: false,
            sb_mask: None,
            sb_expect_write: None,
            sb_expect_read: None,
            sb_inc_expect: None,
            last_ctl: DmControl::default(),
            no_resume: 0,
            resethalt: 0,
            resetting: 0,
            obls: Vec::new(),
            cmd_start: None,
            cmd_reported: false,
            resume_instret: [None; 64],
            halted_prev: 0,
            t: 0,
        }
    }

    fn v(&mut self, rule: Rule, t: Ps, msg: String) {
        self.violations.push(Violation { rule, t, msg });
    }

    pub fn take_violations(&mut self) -> Vec<Violation<Rule>> {
        std::mem::take(&mut self.violations)
    }

    /// The set of rules that have been violated, sorted.
    pub fn rules(&self) -> Vec<Rule> {
        let mut r: Vec<Rule> = self.violations.iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    // ------------------------------------------------------------------------------------------------------------- DTM scans

    pub fn scan(&mut self, s: &ScanEv) {
        match s {
            ScanEv::TapReset { .. } => self.after_reset = true,
            ScanEv::Ir { t, len, .. } => {
                self.after_reset = false;
                if *len < 5 {
                    self.v(Rule::IrLength, *t, format!("instruction register scan of {len} bits"));
                }
            }
            ScanEv::Dr { t, ir: code, len, dr_in, dr_out, rti_before } => self.dr_scan(*t, *code, *len, *dr_in, *dr_out, *rti_before),
        }
    }

    fn dr_scan(&mut self, t: Ps, code: Option<u32>, len: usize, dr_in: u64, dr_out: u64, rti: u32) {
        let Some(code) = code else { return };
        match code {
            ir::IDCODE if len >= 32 => {
                let id = dr_out & 0xffff_ffff;
                if self.after_reset && dr_out == (dr_in << 1) & mask(len) {
                    self.v(Rule::IdcodeAfterReset, t, format!("first scan after the TAP reset returned {dr_out:#x} for {dr_in:#x}: a one-bit BYPASS register, not IDCODE"));
                } else if id & 1 != 1 {
                    self.v(Rule::IdcodeStable, t, format!("IDCODE {id:#010x} has bit 0 clear"));
                } else if let Some(prev) = self.idcode
                    && prev != id
                {
                    self.v(Rule::IdcodeStable, t, format!("IDCODE changed from {prev:#010x} to {id:#010x}"));
                } else {
                    self.idcode = Some(id);
                }
                self.after_reset = false;
            }
            ir::DTMCS if len == 32 => {
                let d = dr_out as u32;
                let (idle, dmistat, abits, version) = (d >> 12 & 7, d >> 10 & 3, d >> 4 & 0x3f, d & 0xf);
                if d >> 18 != 0 || d >> 15 & 1 != 0 || d >> 16 & 3 != 0 || !matches!(version, 0 | 1 | 15) {
                    self.v(Rule::DtmcsFields, t, format!("dtmcs = {d:#010x}"));
                }
                if !(7..=32).contains(&abits) {
                    self.v(Rule::AbitsRange, t, format!("abits = {abits}"));
                }
                self.idle_hint = Some(idle);
                if self.reset_written {
                    if dmistat != 0 {
                        self.v(Rule::DmiResetClears, t, format!("dmistat = {dmistat} after a dmireset / dmihardreset"));
                    }
                } else if dmistat != self.sticky {
                    self.v(Rule::DmistatMatches, t, format!("dmistat = {dmistat}, the last dmi scan returned op {}", self.sticky));
                }
                self.reset_written = false;
                if dr_in & 3 << 16 != 0 {
                    // dmireset (16) / dmihardreset (17) written: the sticky status is cleared
                    self.sticky = 0;
                    self.reset_written = true;
                    self.dm_read_since = None;
                    self.prev_req = None;
                }
            }
            ir::DMI if len >= 41 => self.dmi_scan(t, len, dr_in, dr_out, rti),
            0x12..=0x17 if len >= 2 => {
                // BYPASS: TDO shows 0 first, then TDI delayed by one clock
                let want = (dr_in << 1) & mask(len);
                if dr_out != want {
                    self.v(Rule::ReservedIrBypass, t, format!("instruction {code:#x}: scanned {dr_in:#x} got {dr_out:#x}, a one-bit register gives {want:#x}"));
                }
            }
            _ => {}
        }
    }

    fn dmi_scan(&mut self, t: Ps, len: usize, dr_in: u64, dr_out: u64, rti: u32) {
        let (op_out, data_out) = ((dr_out & 3) as u32, (dr_out >> 2) as u32);
        let (op_in, data_in, addr_in) = ((dr_in & 3) as u32, (dr_in >> 2) as u32, (dr_in >> 34) as u32 & ((1u32 << (len - 34).min(31)) - 1));
        if op_out == 1 {
            self.v(Rule::OpNeverReserved, t, "dmi scan returned op 1".into());
        }
        let op_s = if op_out == 1 { 2 } else { op_out };
        self.reset_written = false;
        if self.sticky != 0 {
            if op_s != self.sticky {
                self.v(Rule::StickyStatus, t, format!("op {op_out} returned after the sticky status {}", self.sticky));
            }
        } else if op_s != 0 {
            if self.prev_op_was_nop {
                self.v(Rule::NopNeverFails, t, format!("op {op_out} returned after a nop"));
            } else if op_s == 3
                && let Some(h) = self.idle_hint
                && rti >= h
            {
                self.v(Rule::BusyHonoursIdle, t, format!("busy although {rti} Run-Test/Idle cycles >= idle hint {h} separated the scans"));
            }
            self.sticky = op_s;
        }
        // data of the previous request
        if self.sticky == 0 && op_out == 0 {
            if let Some((1, _, _)) = self.prev_req
                && let Some(d) = self.dm_read_since
                && d != data_out
            {
                self.v(Rule::ReadDataMatchesDm, t, format!("returned {data_out:#x}, the Debug Module read {d:#x}"));
            }
            if let Some((2, a, d)) = self.prev_req
                && !self.dm_writes_since.contains(&(a, d))
            {
                self.v(Rule::WriteReachesDm, t, format!("write {d:#x} to {a:#x} completed but the Debug Module saw {:x?}", self.dm_writes_since));
            }
        }
        // the new request (ignored while the status is sticky)
        if self.sticky == 0 {
            self.prev_op_was_nop = op_in == 0 || op_in == 3;
            self.prev_req = if op_in == 1 || op_in == 2 { Some((op_in, addr_in, data_in)) } else { None };
            self.dm_read_since = None;
            self.dm_writes_since.clear();
        } else {
            self.prev_req = None;
        }
        let _ = (len, op_in);
    }

    // --------------------------------------------------------------------------------------------------------------- DM events

    pub fn event(&mut self, e: &Event) {
        match e {
            Event::Dmi(d) => self.dmi(d),
            Event::SbBus { t, write, addr, size, data, ok } => self.sb_bus(*t, *write, *addr, *size, *data, *ok),
            Event::Halt { t, hart, reason, cause, dcsr, dpc, pc, instret } => self.halt(*t, *hart, *reason, *cause, *dcsr, *dpc, *pc, *instret),
            Event::Resume { t, hart, dpc, pc, step, instret } => self.resume(*t, *hart, *dpc, *pc, *step, *instret),
            Event::HartReset { .. } => {}
        }
    }

    fn selected(p: &Probe) -> Vec<usize> {
        let mut v = vec![p.hartsel as usize];
        if p.hasel {
            for h in 0..64 {
                if p.hamask >> h & 1 != 0 && !v.contains(&h) {
                    v.push(h);
                }
            }
        }
        v
    }

    fn sb_bus(&mut self, t: Ps, write: bool, a: u64, size: u32, data: u64, ok: bool) {
        // the address the access should have used (the S9 expectation is judged on that one, so a wrong access address is S6 / S7 / S8 only)
        let mut base = a;
        if write {
            if let Some((ea, ed, es)) = self.sb_expect_write.take() {
                base = ea;
                let m = if es >= 8 { u64::MAX } else { (1u64 << (8 * es)) - 1 };
                if ea != a || ed & m != data & m || es != size {
                    self.v(Rule::SbWriteOnData, t, format!("bus write {data:#x} to {a:#x} (size {size}), expected {ed:#x} to {ea:#x} (size {es})"));
                }
            }
        } else if let Some(ea) = self.sb_expect_read.take() {
            base = ea;
            if ea != a {
                self.v(if self.sb_readondata && !self.sb_readonaddr { Rule::SbReadOnData } else { Rule::SbReadOnAddr }, t, format!("bus read at {a:#x}, expected {ea:#x}"));
            }
        }
        self.sb_inc_expect = if ok { Some(if self.sb_autoinc { base + u64::from(size) } else { base }) } else { None };
    }

    #[allow(clippy::too_many_arguments)]
    fn halt(&mut self, t: Ps, hart: u32, reason: Reason, cause_v: u32, dcsr: u32, dpc: u32, pc: u32, instret: u64) {
        let h = hart as usize;
        if dpc != pc {
            self.v(Rule::DpcOnEntry, t, format!("hart {hart} entered Debug Mode ({reason:?}) with dpc {dpc:#x}, pc {pc:#x}"));
        }
        let ok = match reason {
            Reason::HaltReq => cause_v == cause::HALTREQ,
            Reason::Ebreak => cause_v == cause::EBREAK,
            Reason::Step => cause_v == cause::STEP,
            Reason::ResetHalt => cause_v == cause::RESETHALTREQ || cause_v == cause::HALTREQ,
        };
        if !ok {
            self.v(Rule::CauseMatchesReason, t, format!("hart {hart}: {reason:?} reported as cause {cause_v}"));
        }
        if dcsr >> 28 != 4 || !(1..=5).contains(&(dcsr >> 6 & 7)) {
            self.v(Rule::DcsrOnEntry, t, format!("hart {hart}: dcsr = {dcsr:#010x}"));
        }
        if h < 64 {
            if reason == Reason::Step {
                match self.resume_instret[h] {
                    Some((i0, true)) if instret == i0 + 1 => {}
                    Some((i0, step)) => self.v(Rule::StepOneInstruction, t, format!("hart {hart}: step {step}, {} instructions executed", instret - i0)),
                    None => self.v(Rule::StepOneInstruction, t, format!("hart {hart}: step halt without a resume")),
                }
            }
            self.resume_instret[h] = None;
        }
    }

    fn resume(&mut self, t: Ps, hart: u32, dpc: u32, pc: u32, step: bool, instret: u64) {
        let h = hart as usize;
        if pc != dpc {
            self.v(Rule::ResumeAtDpc, t, format!("hart {hart} resumed at {pc:#x}, dpc was {dpc:#x}"));
        }
        if h < 64 {
            if self.no_resume >> h & 1 != 0 {
                self.v(Rule::ResumeIgnoredWithHaltreq, t, format!("hart {hart} resumed although haltreq was written together with resumereq"));
            }
            self.resume_instret[h] = Some((instret, step));
        }
    }

    // --------------------------------------------------------------------------------------------------------------- DMI access

    fn dmi(&mut self, e: &DmiEv) {
        self.t = self.t.max(e.t);
        if e.write {
            self.dm_writes_since.push((e.addr, e.wdata));
        } else {
            self.dm_read_since = Some(e.rdata);
        }
        self.transitions(e);
        if let Some(exp) = self.sb_inc_expect.take()
            && !e.pre.sb_busy
            && e.pre.sbaddr != exp
        {
            self.v(Rule::SbAutoincrement, e.t, format!("sbaddress is {:#x} after the access, expected {exp:#x}", e.pre.sbaddr));
        }
        if e.write { self.write(e) } else { self.read(e) }
        self.halted_prev = e.post.halted;
    }

    /// Checks that hold for every access: cmderr / sberror stickiness.
    fn transitions(&mut self, e: &DmiEv) {
        let w_abstractcs = e.write && e.addr == addr::ABSTRACTCS;
        let w_sbcs = e.write && e.addr == addr::SBCS;
        let dm_reset = e.write && e.addr == addr::DMCONTROL && e.wdata & 1 == 0;
        if e.pre.cmderr != 0 && e.post.cmderr != e.pre.cmderr && !dm_reset {
            let cleared = w_abstractcs && !e.pre.cmd_busy && e.post.cmderr == e.pre.cmderr & !(e.wdata >> 8 & 7);
            if !cleared {
                self.v(Rule::CmderrSticky, e.t, format!("cmderr {} -> {}", e.pre.cmderr, e.post.cmderr));
            }
        }
        if e.pre.sberror != 0 && e.post.sberror != e.pre.sberror && !dm_reset {
            let cleared = w_sbcs && !e.pre.sb_busy && e.post.sberror == e.pre.sberror & !(e.wdata >> 12 & 7);
            if !cleared {
                self.v(Rule::SbErrorSticky, e.t, format!("sberror {} -> {}", e.pre.sberror, e.post.sberror));
            }
        }
        if e.pre.sbbusyerror && !e.post.sbbusyerror && !dm_reset && !(w_sbcs && e.wdata >> 22 & 1 != 0) {
            self.v(Rule::SbErrorSticky, e.t, "sbbusyerror cleared without a write of 1".into());
        }
        if e.post.cmd_starts > e.pre.cmd_starts {
            self.cmd_start = Some(e.t);
            self.cmd_reported = false;
            self.data = [None; 12];
        }
    }

    fn check_autoexec(&mut self, e: &DmiEv, bit: u32) {
        if e.pre.cmd_busy || e.pre.cmderr != 0 {
            return;
        }
        let Some(aa) = self.aa else { return };
        let triggered = e.post.cmd_starts > e.pre.cmd_starts || e.post.cmderr != e.pre.cmderr;
        let want = aa >> bit & 1 != 0;
        if triggered != want {
            self.v(Rule::AutoexecTriggers, e.t, format!("access with abstractauto = {aa:#x} (bit {bit}) {} a command", if triggered { "started" } else { "did not start" }));
        }
    }

    fn write(&mut self, e: &DmiEv) {
        let (a, v) = (e.addr, e.wdata);
        // a locked or inactive Debug Module ignores every write except dmcontrol / authdata (spec 3.11, 3.12.2)
        if (!e.pre.authenticated || !e.pre.dmactive) && !matches!(a, addr::DMCONTROL | addr::AUTHDATA) {
            return;
        }
        match a {
            addr::DMCONTROL => self.w_dmcontrol(e),
            addr::COMMAND => self.w_command(e),
            addr::ABSTRACTCS => {
                if e.pre.cmd_busy && e.pre.cmderr == 0 && e.post.cmderr != 1 {
                    self.v(Rule::BusyCmderr, e.t, format!("abstractcs written while busy: cmderr {}", e.post.cmderr));
                }
            }
            addr::ABSTRACTAUTO => {
                if e.pre.cmd_busy {
                    if e.pre.cmderr == 0 && e.post.cmderr != 1 {
                        self.v(Rule::BusyCmderr, e.t, format!("abstractauto written while busy: cmderr {}", e.post.cmderr));
                    }
                } else {
                    self.aa = self.aa_support.map(|m| v & m);
                }
            }
            addr::DATA0..=addr::DATA11 => {
                let i = (a - addr::DATA0) as usize;
                if e.pre.cmd_busy {
                    if e.pre.cmderr == 0 && e.post.cmderr != 1 {
                        self.v(Rule::BusyCmderr, e.t, format!("data{i} written while busy: cmderr {}", e.post.cmderr));
                    }
                } else if self.datacount.is_none_or(|n| (i as u32) < n) {
                    self.data[i] = Some(v);
                    self.check_autoexec(e, i as u32);
                    if e.post.cmd_starts > e.pre.cmd_starts {
                        self.data = [None; 12];
                    }
                }
            }
            addr::PROGBUF0..=addr::PROGBUF15 => {
                let i = (a - addr::PROGBUF0) as usize;
                if e.pre.cmd_busy {
                    if e.pre.cmderr == 0 && e.post.cmderr != 1 {
                        self.v(Rule::BusyCmderr, e.t, format!("progbuf{i} written while busy: cmderr {}", e.post.cmderr));
                    }
                } else if self.progbufsize.is_some_and(|n| (i as u32) < n) {
                    self.progbuf[i] = Some(v);
                    self.check_autoexec(e, 16 + i as u32);
                }
            }
            addr::HAWINDOWSEL => self.hawindowsel = v & 0x7fff,
            addr::HAWINDOW => {
                if let Some(s) = self.hawin.get_mut(self.hawindowsel as usize) {
                    *s = Some(v);
                }
            }
            addr::SBCS => {
                if !e.pre.sb_busy {
                    self.sb_readonaddr = v >> 20 & 1 != 0;
                    self.sb_access = v >> 17 & 7;
                    self.sb_autoinc = v >> 16 & 1 != 0;
                    self.sb_readondata = v >> 15 & 1 != 0;
                }
            }
            addr::SBADDRESS0 => self.w_sbaddress0(e),
            addr::SBADDRESS1 | addr::SBADDRESS2 | addr::SBADDRESS3 => self.sb_busy_write(e),
            addr::SBDATA0 => self.w_sbdata0(e),
            addr::SBDATA1..=addr::SBDATA3 => self.sb_busy_write(e),
            addr::AUTHDATA => {}
            _ => {}
        }
    }

    fn sb_busy_write(&mut self, e: &DmiEv) {
        if e.pre.sb_busy && (!e.post.sbbusyerror || e.post.sb_accesses != e.pre.sb_accesses) {
            self.v(Rule::SbBusyError, e.t, format!("write to {:#x} while sbbusy: sbbusyerror {}", e.addr, e.post.sbbusyerror));
        }
    }

    fn w_dmcontrol(&mut self, e: &DmiEv) {
        let w = DmControl::unpack(e.wdata);
        let t = e.t;
        let one = u8::from(w.resumereq) + u8::from(w.hartreset) + u8::from(w.ackhavereset) + u8::from(w.setresethaltreq) + u8::from(w.clrresethaltreq);
        if one > 1 {
            self.v(Rule::OneAction, t, format!("dmcontrol = {:#010x} writes 1 to {one} of the one-shot bits", e.wdata));
        }
        let last = self.last_ctl;
        if e.pre.cmd_busy && (w.hartsel != last.hartsel || w.haltreq || w.resumereq || w.ackhavereset || w.setresethaltreq || w.clrresethaltreq) {
            self.v(Rule::NoChangeWhileBusy, t, format!("dmcontrol = {:#010x} while a command is executing", e.wdata));
        }
        if last.hartreset && w.hartreset && (w.hartsel != last.hartsel || w.hasel != last.hasel) {
            self.v(Rule::HartselStableInReset, t, "hart selection changed while hartreset is 1".into());
        }
        if w.hartsel == 0xfffff {
            self.hartsel_written = 0xfffff;
        } else {
            self.hartsel_written = w.hartsel;
        }
        self.last_ctl = DmControl { haltreq: w.haltreq, ..w };
        if !w.dmactive {
            self.data = [None; 12];
            self.progbuf = [None; 16];
            self.aa = None;
            self.obls.clear();
            self.no_resume = 0;
            self.resethalt = 0;
            self.sb_access = 2;
            self.sb_readonaddr = false;
            self.sb_readondata = false;
            self.sb_autoinc = false;
            self.sb_expect_read = None;
            self.sb_expect_write = None;
            self.sb_inc_expect = None;
            self.hawin = [None; 8];
            self.hawindowsel = 0;
            return;
        }
        let sel = Checker::selected(&e.post);
        let set = |m: &mut u64, hs: &[usize], on: bool| {
            for &h in hs {
                if h < 64 {
                    if on { *m |= 1 << h } else { *m &= !(1 << h) }
                }
            }
        };
        if w.haltreq {
            for &h in &sel {
                if h < 64 && e.post.available >> h & 1 != 0 && e.post.halted >> h & 1 == 0 {
                    self.obls.push(Obl { hart: h, deadline: t + self.cfg.resp_limit, rule: Rule::HaltResponse });
                }
            }
        } else {
            self.obls.retain(|o| !(o.rule == Rule::HaltResponse && sel.contains(&o.hart)));
        }
        self.no_resume = 0;
        if w.resumereq {
            if w.haltreq {
                set(&mut self.no_resume, &sel, true);
            } else {
                for &h in &sel {
                    if h < 64 && e.pre.halted >> h & 1 != 0 && e.post.available >> h & 1 != 0 {
                        self.obls.push(Obl { hart: h, deadline: t + self.cfg.resp_limit, rule: Rule::ResumeResponse });
                    }
                }
            }
        }
        if w.ackhavereset {
            for &h in &sel {
                if h < 64 && e.pre.havereset >> h & 1 != 0 && e.post.havereset >> h & 1 != 0 {
                    self.v(Rule::AckHavereset, t, format!("havereset of hart {h} still set after ackhavereset"));
                }
            }
        }
        if (w.setresethaltreq || w.clrresethaltreq) && self.has_rhr {
            set(&mut self.resethalt, &sel, w.setresethaltreq && !w.clrresethaltreq);
        }
        // reset sequences: ndmreset / hartreset rising marks the harts, the falling edge checks havereset and halt-on-reset
        let was_ndm = last.ndmreset;
        let was_hr = last.hartreset;
        if (w.ndmreset && !was_ndm) || (w.hartreset && !was_hr) {
            if w.ndmreset && !was_ndm {
                self.resetting |= e.post.exists;
            }
            if w.hartreset && !was_hr {
                set(&mut self.resetting, &sel, true);
            }
        }
        if ((!w.ndmreset && was_ndm) || (!w.hartreset && was_hr)) && !w.ndmreset && !w.hartreset {
            let m = self.resetting & e.post.exists;
            for h in 0..64 {
                if m >> h & 1 != 0 {
                    if e.post.havereset >> h & 1 == 0 {
                        self.v(Rule::ResetSetsHavereset, t, format!("hart {h} was reset but havereset is 0"));
                    }
                    if self.resethalt >> h & 1 != 0 && e.post.halted >> h & 1 == 0 {
                        self.obls.push(Obl { hart: h, deadline: t + self.cfg.resp_limit, rule: Rule::HaltOnReset });
                    }
                }
            }
            self.resetting = 0;
        }
    }

    fn w_command(&mut self, e: &DmiEv) {
        let c = e.wdata;
        let t = e.t;
        if self.last_ctl.haltreq || self.last_ctl.resumereq || self.last_ctl.ackhavereset {
            self.v(Rule::ControlClearAtCommand, t, format!("command written while the last dmcontrol write had haltreq {} resumereq {} ackhavereset {}", self.last_ctl.haltreq, self.last_ctl.resumereq, self.last_ctl.ackhavereset));
        }
        let started = e.post.cmd_starts > e.pre.cmd_starts;
        if e.pre.cmd_busy {
            if started || (e.pre.cmderr == 0 && e.post.cmderr != 1) {
                self.v(Rule::BusyCmderr, t, format!("command written while busy: started {started}, cmderr {}", e.post.cmderr));
            }
            return;
        }
        if e.pre.cmderr != 0 {
            if started {
                self.v(Rule::CmderrInhibit, t, format!("command {c:#010x} started while cmderr = {}", e.pre.cmderr));
            }
            return;
        }
        let cmdtype = c >> 24;
        if cmdtype >= 3 && (started || e.post.cmderr != 2) {
            self.v(Rule::UnsupportedCmdType, t, format!("cmdtype {cmdtype}: started {started}, cmderr {}", e.post.cmderr));
        }
        if cmdtype == 0 && c >> 17 & 1 != 0 {
            let size = c >> 20 & 7;
            let regno = c & 0xffff;
            if !(2..=4).contains(&size) && (started || e.post.cmderr == 0) {
                self.v(Rule::BadAarsize, t, format!("aarsize {size}: started {started}, cmderr {}", e.post.cmderr));
            }
            let sel_halted = e.post.halted >> (e.post.hartsel.min(63)) & 1 != 0;
            if (0x1040..=0xbfff).contains(&regno) && sel_halted && (2..=4).contains(&size) && e.post.cmderr != 3 {
                self.v(Rule::NoSuchRegister, t, format!("regno {regno:#x}: cmderr {}", e.post.cmderr));
            }
        }
    }

    fn w_sbaddress0(&mut self, e: &DmiEv) {
        if e.pre.sb_busy {
            self.sb_busy_write(e);
            return;
        }
        let inhibited = e.pre.sberror != 0 || e.pre.sbbusyerror;
        let started = e.post.sb_accesses > e.pre.sb_accesses || e.post.sb_busy || e.post.sberror != e.pre.sberror;
        if inhibited {
            if e.post.sb_accesses > e.pre.sb_accesses || e.post.sb_busy {
                self.v(Rule::SbNoAccessOnError, e.t, "sbaddress0 write started a bus access while an error is set".into());
            }
            return;
        }
        if started != self.sb_readonaddr {
            self.v(Rule::SbReadOnAddr, e.t, format!("sbaddress0 write with sbreadonaddr {} {} a bus read", self.sb_readonaddr, if started { "started" } else { "did not start" }));
        } else if started {
            self.sb_size_check(e);
            self.sb_expect_read = Some(e.wdata.into());
        }
    }

    /// An access of an unsupported size is not performed and sets sberror to 4.
    fn sb_size_check(&mut self, e: &DmiEv) {
        if let Some(m) = self.sb_mask {
            let unsupported = self.sb_access > 4 || m >> self.sb_access & 1 == 0;
            let performed = e.post.sb_accesses > e.pre.sb_accesses || e.post.sb_busy;
            if unsupported && (performed || e.post.sberror != 4) {
                self.v(Rule::SbUnsupportedSize, e.t, format!("sbaccess {} unsupported: performed {performed}, sberror {}", self.sb_access, e.post.sberror));
            }
            if unsupported {
                self.sb_expect_read = None;
            }
        }
    }

    fn w_sbdata0(&mut self, e: &DmiEv) {
        if e.pre.sb_busy {
            self.sb_busy_write(e);
            return;
        }
        if e.pre.sberror != 0 || e.pre.sbbusyerror {
            if e.post.sb_accesses > e.pre.sb_accesses || e.post.sb_busy {
                self.v(Rule::SbNoAccessOnError, e.t, "sbdata0 write started a bus access while an error is set".into());
            }
            return;
        }
        let started = e.post.sb_accesses > e.pre.sb_accesses || e.post.sb_busy || e.post.sberror != e.pre.sberror;
        self.sb_size_check(e);
        let unsupported = self.sb_mask.is_some_and(|m| self.sb_access > 4 || m >> self.sb_access & 1 == 0);
        if !unsupported {
            if started {
                self.sb_expect_write = Some((e.pre.sbaddr, u64::from(e.wdata), 1 << self.sb_access.min(3)));
            } else {
                self.v(Rule::SbWriteOnData, e.t, "sbdata0 write did not start a bus write".into());
            }
        }
    }

    fn read(&mut self, e: &DmiEv) {
        let (a, v) = (e.addr, e.rdata);
        let t = e.t;
        if !e.pre.authenticated && !matches!(a, addr::DMSTATUS | addr::AUTHDATA) && v & !(u32::from(a == addr::DMCONTROL)) != 0 {
            self.v(Rule::LockedReadsZero, t, format!("register {a:#x} read {v:#x} while unauthenticated"));
        }
        let inactive_bad = match a {
            addr::DMCONTROL | addr::DATA0 => v != 0,
            addr::ABSTRACTCS => v >> 8 & 7 != 0,
            _ => false,
        };
        if !e.pre.dmactive && inactive_bad {
            self.v(Rule::DmactiveReset, t, format!("register {a:#x} reads {v:#x} while dmactive is 0"));
        }
        match a {
            addr::DMSTATUS => self.r_dmstatus(e),
            addr::DMCONTROL => self.r_dmcontrol(e),
            addr::ABSTRACTCS => self.r_abstractcs(e),
            addr::ABSTRACTAUTO => {
                self.aa = Some(v);
                *self.aa_support.get_or_insert(0) |= v;
            }
            addr::DATA0..=addr::DATA11 => {
                let i = (a - addr::DATA0) as usize;
                if let Some(n) = self.datacount
                    && i as u32 >= n
                    && v != 0
                {
                    self.v(Rule::UnimplementedReadsZero, t, format!("data{i} reads {v:#x}, datacount is {n}"));
                    return;
                }
                if e.pre.cmd_busy {
                    if e.pre.cmderr == 0 && e.post.cmderr != 1 {
                        self.v(Rule::BusyCmderr, t, format!("data{i} read while busy: cmderr {}", e.post.cmderr));
                    }
                    return;
                }
                if let Some(x) = self.data[i]
                    && x != v
                {
                    self.v(Rule::DataRetained, t, format!("data{i} reads {v:#x}, last written {x:#x}"));
                }
                self.check_autoexec(e, i as u32);
                if e.post.cmd_starts > e.pre.cmd_starts {
                    self.data = [None; 12];
                }
            }
            addr::PROGBUF0..=addr::PROGBUF15 => {
                let i = (a - addr::PROGBUF0) as usize;
                if let Some(n) = self.progbufsize
                    && i as u32 >= n
                {
                    if v != 0 {
                        self.v(Rule::UnimplementedReadsZero, t, format!("progbuf{i} reads {v:#x}, progbufsize is {n}"));
                    }
                    return;
                }
                if e.pre.cmd_busy {
                    return;
                }
                if let Some(x) = self.progbuf[i]
                    && x != v
                {
                    self.v(Rule::DataRetained, t, format!("progbuf{i} reads {v:#x}, last written {x:#x}"));
                }
                self.check_autoexec(e, 16 + i as u32);
            }
            addr::HAWINDOW => {
                let w = self.hawin.get(self.hawindowsel as usize).copied().flatten().unwrap_or(0);
                if v & !w != 0 {
                    self.v(Rule::HawindowReadback, t, format!("hawindow reads {v:#x}, written {w:#x}"));
                }
            }
            addr::HALTSUM0 if e.post.authenticated => {
                let base = (e.post.hartsel >> 5) << 5;
                let mut want = 0u32;
                for j in 0..32u32 {
                    let h = base + j;
                    if h < 64 && e.post.halted >> h & 1 != 0 {
                        want |= 1 << j;
                    }
                }
                if v != want {
                    self.v(Rule::HaltsumMatches, t, format!("haltsum0 reads {v:#x}, the halted harts are {want:#x}"));
                }
            }
            addr::SBCS => {
                if v != 0 {
                    if v >> 29 > 1 || v >> 23 & 0x3f != 0 {
                        self.v(Rule::SbcsFields, t, format!("sbcs = {v:#010x}"));
                    }
                    self.sb_mask = Some(v & 0x1f);
                }
                if e.pre.sb_busy && !e.post.sbbusyerror {
                    // a read of sbcs itself while busy is fine
                }
            }
            addr::SBDATA0 => {
                if e.pre.sb_busy {
                    if !e.post.sbbusyerror {
                        self.v(Rule::SbBusyError, t, "sbdata0 read while sbbusy did not set sbbusyerror".into());
                    }
                    return;
                }
                if e.pre.sberror != 0 || e.pre.sbbusyerror {
                    if e.post.sb_accesses > e.pre.sb_accesses || e.post.sb_busy {
                        self.v(Rule::SbNoAccessOnError, t, "sbdata0 read started a bus access while an error is set".into());
                    }
                    return;
                }
                let started = e.post.sb_accesses > e.pre.sb_accesses || e.post.sb_busy || e.post.sberror != e.pre.sberror;
                if started != self.sb_readondata {
                    self.v(Rule::SbReadOnData, t, format!("sbdata0 read with sbreadondata {} {} a bus read", self.sb_readondata, if started { "started" } else { "did not start" }));
                } else if started {
                    self.sb_size_check(e);
                    self.sb_expect_read = Some(e.pre.sbaddr);
                }
            }
            addr::SBDATA1..=addr::SBDATA3 => {
                if e.pre.sb_busy && !e.post.sbbusyerror {
                    self.v(Rule::SbBusyError, t, format!("read of {a:#x} while sbbusy did not set sbbusyerror"));
                }
            }
            addr::HARTINFO | addr::HALTSUM1 | addr::HALTSUM2 | addr::HALTSUM3 | addr::CONFSTRPTR0..=addr::CONFSTRPTR3 | addr::NEXTDM | addr::SBADDRESS0 | addr::SBADDRESS1 | addr::SBADDRESS2 | addr::SBADDRESS3 | addr::AUTHDATA | addr::HAWINDOWSEL | addr::COMMAND => {}
            _ => {
                if v != 0 {
                    self.v(Rule::UnimplementedReadsZero, t, format!("register {a:#x} reads {v:#x}"));
                }
            }
        }
    }

    fn r_dmstatus(&mut self, e: &DmiEv) {
        let (v, t) = (e.rdata, e.t);
        if !matches!(v & 0xf, 1 | 2 | 15) {
            self.v(Rule::DmstatusVersion, t, format!("version {}", v & 0xf));
        }
        if v & 0xff80_0000 != 0 || v >> 20 & 3 != 0 {
            self.v(Rule::DmstatusReserved, t, format!("dmstatus = {v:#010x}"));
        }
        let b = |n: u32| v >> n & 1 != 0;
        self.has_rhr = b(5);
        let pairs = [(19, 18), (17, 16), (15, 14), (13, 12), (11, 10), (9, 8)];
        let all_states = [15u32, 13, 11, 9];
        if pairs.iter().any(|&(a, y)| b(a) && !b(y)) || all_states.iter().filter(|&&n| b(n)).count() > 1 {
            self.v(Rule::DmstatusConsistent, t, format!("dmstatus = {v:#010x}"));
            return;
        }
        if let Some(p) = self.progbufsize
            && p == 1
            && !b(22)
        {
            self.v(Rule::ImpebreakProgbuf1, t, "progbufsize is 1 but impebreak is 0".into());
        }
        if !e.post.authenticated {
            if v & !(0xf | 1 << 7 | 1 << 6) != 0 {
                self.v(Rule::LockedReadsZero, t, format!("dmstatus = {v:#010x} while unauthenticated"));
            }
            return;
        }
        // expected hart status from the probe
        let p = &e.post;
        let sel = Checker::selected(p);
        let st = |h: usize| -> u8 {
            if h >= 64 || p.exists >> h & 1 == 0 {
                0
            } else if p.available >> h & 1 == 0 {
                1
            } else if p.halted >> h & 1 != 0 {
                2
            } else {
                3
            }
        };
        let any = |s: u8| sel.iter().any(|&h| st(h) == s);
        let all = |s: u8| sel.iter().all(|&h| st(h) == s);
        let want = [(15, all(0)), (14, any(0)), (13, all(1)), (12, any(1)), (11, all(3)), (10, any(3)), (9, all(2)), (8, any(2))];
        if want.iter().any(|&(n, w)| b(n) != w) {
            self.v(Rule::DmstatusMatchesHarts, t, format!("dmstatus = {v:#010x}, selected harts {sel:?} are in states {:?}", sel.iter().map(|&h| st(h)).collect::<Vec<_>>()));
        }
        let ex: Vec<usize> = sel.iter().copied().filter(|&h| st(h) != 0).collect();
        let anyhr = ex.iter().any(|&h| p.havereset >> h & 1 != 0);
        let allhr = !ex.is_empty() && ex.iter().all(|&h| p.havereset >> h & 1 != 0);
        let anyra = ex.iter().any(|&h| p.resumeack >> h & 1 != 0);
        let allra = !ex.is_empty() && ex.iter().all(|&h| p.resumeack >> h & 1 != 0);
        if b(19) != allhr || b(18) != anyhr || b(17) != allra || b(16) != anyra {
            self.v(Rule::ResumeackHavereset, t, format!("dmstatus = {v:#010x}, expected havereset all/any {allhr}/{anyhr}, resumeack all/any {allra}/{anyra}"));
        }
    }

    fn r_dmcontrol(&mut self, e: &DmiEv) {
        let (v, t) = (e.rdata, e.t);
        if v >> 31 & 1 != 0 || v >> 30 & 1 != 0 || v >> 28 & 1 != 0 || v >> 3 & 1 != 0 || v >> 2 & 1 != 0 {
            self.v(Rule::WriteOnlyReadZero, t, format!("dmcontrol reads {v:#010x}"));
        }
        let r = DmControl::unpack(v);
        if e.post.dmactive {
            if r.hartsel & !self.hartsel_written != 0 {
                self.v(Rule::HartselMask, t, format!("hartsel reads {:#x}, written {:#x}", r.hartsel, self.hartsel_written));
            }
            if self.hartsel_written == 0xfffff {
                match self.hartsel_mask {
                    None => self.hartsel_mask = Some(r.hartsel),
                    Some(m) if m != r.hartsel => self.v(Rule::HartselMask, t, format!("HARTSELLEN changed: mask {m:#x} then {:#x}", r.hartsel)),
                    _ => {}
                }
            } else if let Some(m) = self.hartsel_mask
                && r.hartsel & !m != 0
            {
                self.v(Rule::HartselMask, t, format!("hartsel reads {:#x} beyond the implemented bits {m:#x}", r.hartsel));
            }
        }
    }

    fn r_abstractcs(&mut self, e: &DmiEv) {
        let (v, t) = (e.rdata, e.t);
        if !e.pre.authenticated || !e.pre.dmactive {
            return;
        }
        let (dc, pb, cmderr) = (v & 0xf, v >> 24 & 0x1f, v >> 8 & 7);
        let reserved = v >> 29 != 0 || v >> 13 & 0x7ff != 0 || v >> 11 & 1 != 0 || v >> 4 & 0xf != 0;
        let constant = self.datacount.is_none_or(|x| x == dc) && self.progbufsize.is_none_or(|x| x == pb);
        if !(1..=12).contains(&dc) || pb > 16 || cmderr == 6 || reserved || !constant {
            self.v(Rule::AbstractcsFields, t, format!("abstractcs = {v:#010x}"));
        }
        self.datacount.get_or_insert(dc);
        self.progbufsize.get_or_insert(pb);
    }

    // ------------------------------------------------------------------------------------------------------- time and limits

    /// Advance time with the current DM probe: expires the response obligations (halt, resume, halt out of reset) and the command
    /// limit.
    pub fn tick(&mut self, t: Ps, p: &Probe) {
        self.t = self.t.max(t);
        let mut keep = Vec::new();
        let obls = std::mem::take(&mut self.obls);
        for o in obls {
            let done = match o.rule {
                Rule::ResumeResponse => p.resumeack >> o.hart & 1 != 0,
                _ => p.halted >> o.hart & 1 != 0,
            };
            if done {
                continue;
            }
            if t > o.deadline {
                self.v(o.rule, t, format!("hart {} did not respond within the limit {} ps", o.hart, self.cfg.resp_limit));
            } else {
                keep.push(o);
            }
        }
        self.obls = keep;
        if p.cmd_busy {
            if let Some(s) = self.cmd_start
                && !self.cmd_reported
                && t.saturating_sub(s) > self.cfg.cmd_limit
            {
                self.cmd_reported = true;
                self.v(Rule::CommandCompletes, t, format!("command still busy {} ps after it started", t - s));
            }
        } else {
            self.cmd_start = None;
        }
    }
}

fn mask(len: usize) -> u64 {
    if len >= 64 { u64::MAX } else { (1u64 << len) - 1 }
}
