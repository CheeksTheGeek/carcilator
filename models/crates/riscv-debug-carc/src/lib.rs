// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `riscv-debug` models as Carcilator foreign modules.
//!
//! * [`RvDbgHost`] (combinational, `wake` input): the JTAG debugger side. The host debugger of `riscv_debug::debugger` runs on its own
//!   thread in lockstep with the simulation: every blocking `Jtag` call of the debugger becomes a scan queued on the `periph` JTAG
//!   [`periph::jtag::Driver`], and the evaluation that sees the driver idle hands the captured bits back and waits for the debugger's next
//!   call, so a simulation is deterministic. Ports: inputs `wake`, `tdo`; outputs `tck` `tms` `tdi` `trst_n` `done` `fail`.
//!   Parameters: `HALF_PS`, `START_PS`, `AUTH_KEY` (0: none), `SCRIPT` (default full). Plusarg `+RV_SCRIPT=<name>` selects a script.
//! * [`RvDbgMonitor`] (clocked, the DM clock): the rule checker. It decodes the JTAG pins ([`riscv_debug::scan::ScanMonitor`]) and the DM's
//!   DMI port, probe and event pins into `riscv_debug::dm::Event`s for [`riscv_debug::checker::Checker`], and prints
//!   `RVDBG VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>` per violation.
//!
//! Facts inherited from `periph-carc` (docs/ref/carcilator-findings.md): every output is set on every evaluation; a monitor skips the
//! evaluations while a clock-like input is X.

use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use periph::jtag::Pins;
use periph::jtag::driver::{Driver, DriverCfg};
use periph_carc::common::{Reporter, TimeBase, bit, idx_in, idx_out, param};
use riscv_debug::bench::Jtag;
use riscv_debug::checker::{Checker, CheckerCfg};
use riscv_debug::debugger::{DbgError, Debugger};
use riscv_debug::dm::{DmiEv, Event, Probe, Reason};
use riscv_debug::regs::{addr, cmd, ir, DmControl, Dtmcs, Sbcs, REGNO_GPR0};
use riscv_debug::scan::{ScanEv, ScanMonitor};
use riscv_debug::scenario::{self, Opts, RAM};
use std::sync::mpsc::{Receiver, Sender, channel};

// ------------------------------------------------------------------------------------------------------------- host

enum Req {
    Reset,
    Ir(u32, usize),
    Dr(u64, usize),
    Idle(usize),
}

enum Msg {
    Req(Req),
    Done(Result<(), DbgError>),
}

/// The debugger's view of the simulated JTAG: a blocking call = one request to the simulation thread and its answer.
pub struct SimJtag {
    tx: Sender<Msg>,
    rx: Receiver<u64>,
}

impl SimJtag {
    fn call(&mut self, r: Req) -> u64 {
        if self.tx.send(Msg::Req(r)).is_err() {
            return 0;
        }
        self.rx.recv().unwrap_or(0)
    }
}

impl Jtag for SimJtag {
    fn reset(&mut self) {
        self.call(Req::Reset);
    }
    fn ir_scan(&mut self, v: u32, len: usize) -> u64 {
        self.call(Req::Ir(v, len))
    }
    fn dr_scan(&mut self, v: u64, len: usize) -> u64 {
        self.call(Req::Dr(v, len))
    }
    fn idle(&mut self, n: usize) {
        self.call(Req::Idle(n));
    }
}

type D = Debugger<SimJtag>;

fn dmc(h: bool, r: bool, a: bool, hartsel: u32, hartreset: bool) -> u32 {
    DmControl { haltreq: h, resumereq: r, ackhavereset: a, hartsel, hartreset, dmactive: true, ..DmControl::default() }.pack()
}

/// A raw DMI scan with the dmi instruction already selected (no idle clocks).
fn raw(d: &mut D, op: u64, a: u32, v: u32) {
    d.j.dr_scan(u64::from(a) << 34 | u64::from(v) << 2 | op, 41);
}

/// A raw dtmcs scan writing `w`; leaves the instruction register on dtmcs.
fn rdtmcs(d: &mut D, w: u32) {
    d.j.ir_scan(ir::DTMCS, 5);
    d.j.dr_scan(u64::from(w), 32);
}

fn rdmi(d: &mut D) {
    d.j.ir_scan(ir::DMI, 5);
}

fn on(d: &mut D) -> Result<(), DbgError> {
    d.dmi_write(addr::DMCONTROL, 1)
}

/// Examine, select hart 0 and halt it.
fn pre(d: &mut D) -> Result<(), DbgError> {
    d.examine()?;
    d.select_hart(0)?;
    d.halt()
}

/// System bus: dmactive, one sbcs read (the checker learns the supported sizes), then an sbcs write.
fn sb_pre(d: &mut D, sbcs: u32) -> Result<(), DbgError> {
    on(d)?;
    d.dmi_read(addr::SBCS)?;
    d.dmi_write(addr::SBCS, sbcs)
}

fn same(what: &str, got: u32, want: u32) -> Result<(), DbgError> {
    if got == want { Ok(()) } else { Err(DbgError::Check(format!("{what}: read {got:#x}, expected {want:#x}"))) }
}

/// The scripts a testbench can select (`+RV_SCRIPT=`): the scenarios of `riscv_debug::scenario` and defective-debugger stimulus.
fn run_script(name: &str, d: &mut D, o: &Opts) -> Result<(), DbgError> {
    match name {
        "full" => scenario::full(d, o),
        "basic" => scenario::basic(d, o),
        "errors" => scenario::errors(d, o),
        "run" => scenario::run_control(d, o),
        "harts" => scenario::harts(d, o),
        "registers" => scenario::registers(d, o),
        "busy" => scenario::busy(d, o),
        // RVD-H1: two one-shot bits in one dmcontrol write
        "h1" => {
            d.examine()?;
            d.select_hart(0)?;
            d.halt()?;
            d.dmi_write(addr::DMCONTROL, DmControl { resumereq: true, ackhavereset: true, dmactive: true, ..DmControl::default() }.pack())
        }
        // RVD-H2: a command while haltreq is set
        "h2" => {
            d.examine()?;
            d.select_hart(0)?;
            d.halt()?;
            d.dmi_write(addr::DMCONTROL, dmc(true, false, false, 0, false))?;
            d.run_command(cmd::access_register(2, false, false, true, false, REGNO_GPR0 + 5))
        }
        // RVD-H3: hartsel changed while a command executes (needs a slow command: -G CMD_LAT=3000)
        "h3" => {
            d.examine()?;
            d.select_hart(0)?;
            d.halt()?;
            d.dmi_write(addr::DATA0, 5)?;
            d.dmi_write(addr::COMMAND, cmd::access_register(2, false, false, true, true, REGNO_GPR0 + 9))?;
            d.dmi_write(addr::DMCONTROL, dmc(false, false, false, 1, false))
        }
        // RVD-H4: hart selection changed while hartreset is 1
        "h4" => {
            d.examine()?;
            d.select_hart(0)?;
            d.halt()?;
            d.dmi_write(addr::DMCONTROL, dmc(false, false, false, 0, true))?;
            d.dmi_write(addr::DMCONTROL, dmc(false, false, false, 1, true))
        }
        // RVD-R3: resumereq together with haltreq (the hart must stay halted)
        "r3" => {
            d.examine()?;
            d.select_hart(0)?;
            d.halt()?;
            d.dmi_write(addr::DMCONTROL, dmc(true, true, false, 0, false))
        }
        // one-step negatives mirroring crates/riscv-debug/tests/negatives.rs (clean on a correct DM; the fault of the same rule trips only it)
        // RVD-A1: a command is written while cmderr is set
        "a1" => {
            d.examine()?;
            d.select_hart(0)?;
            d.halt()?;
            d.raw_command(7 << 24)?;
            d.dmi_write(addr::DATA0, 5)?;
            d.dmi_write(addr::COMMAND, cmd::access_register(2, false, false, true, true, REGNO_GPR0 + 7))
        }
        // RVD-A7: data0 written and read back
        "a7" => {
            d.dmi_write(addr::DMCONTROL, 1)?;
            d.dmi_write(addr::DATA0, 5)?;
            d.dmi_read(addr::DATA0).map(|_| ())
        }
        // RVD-R6: a running hart is reset with halt-on-reset requested
        "r6" => {
            d.examine()?;
            d.select_hart(0)?;
            d.halt()?;
            d.resume()?;
            d.hart_reset(true)
        }
        // dtm-only: reset, IDCODE, dtmcs
        "dtm" => {
            d.dtm_reset();
            d.idcode();
            d.dtmcs();
            Ok(())
        }
        // a reserved instruction code selects BYPASS (RVD-D11 clean twin) and an IR scan
        "bypass" => {
            d.dtm_reset();
            d.j.ir_scan(0x12, 5);
            d.j.dr_scan(0xa5, 8);
            d.j.ir_scan(ir::DMI, 5);
            Ok(())
        }
        // locked DM: the SV DM with AUTH_KEY set stays locked until the key is written to authdata
        "locked" => scenario::locked(d, o.auth_key.unwrap_or(0)),
        // clean program buffer / abstractauto script (the program buffer words are registers: they read back, words beyond progbufsize read 0,
        // an abstractauto bit on a program buffer word re-executes the last command)
        "progbuf" => {
            let i = d.examine()?;
            d.select_hart(0)?;
            d.halt()?;
            for k in 0..i.progbufsize {
                d.dmi_write(addr::PROGBUF0 + k, 0x0010_0073 + k)?;
                same("progbuf", d.dmi_read(addr::PROGBUF0 + k)?, 0x0010_0073 + k)?;
            }
            same("beyond progbufsize", d.dmi_read(addr::PROGBUF0 + i.progbufsize)?, 0)?;
            d.run_command(cmd::access_register(2, false, false, true, false, REGNO_GPR0 + 5))?;
            d.dmi_write(addr::ABSTRACTAUTO, 1 << 16)?;
            same("abstractauto", d.dmi_read(addr::ABSTRACTAUTO)?, 1 << 16)?;
            d.dmi_read(addr::PROGBUF0)?; // re-executes the command
            d.wait_cmd()?;
            d.dmi_write(addr::ABSTRACTAUTO, 0)?;
            same("abstractauto off", d.dmi_read(addr::ABSTRACTAUTO)?, 0)
        }
        // ---- one-step negatives for the rules that had only Rust negatives (mirroring crates/riscv-debug/tests/negatives.rs)
        // RVD-D5: a busy answer is sticky (needs -G DMI_LAT=100 -G DTM_IDLE=7: the request is still outstanding at the next scan)
        "d5" => {
            d.dtm_reset();
            rdtmcs(d, 0);
            rdmi(d);
            raw(d, 1, addr::DMSTATUS, 0);
            for _ in 0..3 {
                raw(d, 0, 0, 0);
            }
            Ok(())
        }
        // RVD-D6: a nop scan after a completed nop scan does not answer busy
        "d6" => {
            d.dtm_reset();
            rdtmcs(d, 0);
            rdmi(d);
            raw(d, 1, addr::DMSTATUS, 0);
            d.j.idle(20);
            raw(d, 0, 0, 0);
            raw(d, 0, 0, 0);
            Ok(())
        }
        // RVD-D7: a dmi scan never returns op 1
        "d7" => {
            d.dtm_reset();
            rdtmcs(d, 0);
            rdmi(d);
            raw(d, 1, addr::DMSTATUS, 0);
            d.j.idle(20);
            raw(d, 0, 0, 0);
            Ok(())
        }
        // RVD-D8: a busy answer when the advertised idle cycles were spent (needs -G DMI_LAT=100 -G DTM_IDLE=7)
        "d8" => {
            d.dtm_reset();
            rdtmcs(d, 0);
            rdmi(d);
            raw(d, 1, addr::DMSTATUS, 0);
            raw(d, 0, 0, 0);
            Ok(())
        }
        // RVD-D9: dmireset clears dmistat
        "d9" => {
            d.dtm_reset();
            rdtmcs(d, 0);
            rdmi(d);
            raw(d, 1, addr::DMSTATUS, 0);
            raw(d, 0, 0, 0);
            rdtmcs(d, Dtmcs::DMIRESET);
            rdtmcs(d, 0);
            Ok(())
        }
        // RVD-D10: dtmcs.dmistat equals the sticky status of the last dmi scan
        "d10" => {
            d.dtm_reset();
            rdtmcs(d, 0);
            rdmi(d);
            raw(d, 1, addr::DMSTATUS, 0);
            raw(d, 0, 0, 0);
            rdtmcs(d, 0);
            Ok(())
        }
        // RVD-D12: a 4-bit instruction register scan
        "d12" => {
            d.dtm_reset();
            d.j.ir_scan(0x3, 4);
            Ok(())
        }
        // RVD-M2 / M6: dmstatus reserved bits, impebreak
        "m2" => {
            on(d)?;
            d.status().map(|_| ())
        }
        "m6" => {
            on(d)?;
            d.dmi_read(addr::ABSTRACTCS)?;
            d.status().map(|_| ())
        }
        // RVD-M3 / M5: dmstatus consistency and resumeack (the selected hart halts, then resumes)
        "pre" => pre(d),
        "m5" => {
            pre(d)?;
            d.resume()
        }
        // RVD-M7: a locked DM reads 0
        "m7" => {
            d.examine()?;
            d.dmi_read(addr::DATA0).map(|_| ())
        }
        // RVD-M9: hartsel reads back only bits that were written
        "m9" => {
            d.dmi_write(addr::DMCONTROL, DmControl { hartsel: 1, dmactive: true, ..DmControl::default() }.pack())?;
            d.dmi_read(addr::DMCONTROL).map(|_| ())
        }
        // RVD-M12: hawindow reads back only bits that were written
        "m12" => {
            on(d)?;
            d.dmi_write(addr::HAWINDOWSEL, 0)?;
            d.dmi_write(addr::HAWINDOW, 0b10)?;
            d.dmi_read(addr::HAWINDOW).map(|_| ())
        }
        // RVD-A2: a failing command does not overwrite cmderr
        "a2" => {
            pre(d)?;
            d.raw_command(7 << 24)?;
            d.raw_command(cmd::access_register(2, false, false, true, false, 0x1040)).map(|_| ())
        }
        // RVD-A3: a data0 write while a command executes sets cmderr 1 (needs -G CMD_LAT=3000)
        "a3" => {
            pre(d)?;
            d.dmi_write(addr::DATA0, 0x77)?;
            d.dmi_write(addr::COMMAND, cmd::access_register(2, false, false, true, true, REGNO_GPR0 + 9))?;
            d.dmi_write(addr::DATA0, 0x99)
        }
        // RVD-A5: a reserved aarsize
        "a5" => {
            pre(d)?;
            d.raw_command(cmd::access_register(5, false, false, true, false, REGNO_GPR0 + 5)).map(|_| ())
        }
        // RVD-A6: a register number that does not exist
        "a6" => {
            pre(d)?;
            d.raw_command(cmd::access_register(2, false, false, true, false, 0x1040)).map(|_| ())
        }
        // RVD-A8: a command that stays busy (the checker's limit is -G CMD_LIMIT_PS=50000000)
        "a8" => {
            pre(d)?;
            d.run_command(cmd::access_register(2, false, false, true, false, REGNO_GPR0 + 5))
        }
        // RVD-A9: an access to data0 with abstractauto bit 0 set executes the command again
        "a9" => {
            pre(d)?;
            d.dmi_read(addr::ABSTRACTCS)?;
            d.dmi_write(addr::ABSTRACTAUTO, 1)?;
            d.dmi_read(addr::ABSTRACTAUTO)?;
            d.run_command(cmd::access_register(2, false, false, true, false, REGNO_GPR0 + 5))?;
            d.dmi_read(addr::DATA0).map(|_| ())
        }
        // RVD-S1: sbcs fields
        "s1" => {
            on(d)?;
            d.dmi_read(addr::SBCS).map(|_| ())
        }
        // RVD-S2: a bus access request while the bus is busy sets sbbusyerror (needs -G SB_LAT=3000)
        "s2" => {
            sb_pre(d, Sbcs::write_value(false, 2, false, false, false))?;
            d.dmi_write(addr::SBADDRESS0, RAM + 0x1000)?;
            d.dmi_write(addr::SBDATA0, 0xb0b0)?;
            d.dmi_write(addr::SBADDRESS0, RAM + 0x1004)
        }
        // RVD-S4: no bus access starts while sberror is set
        "s4" => {
            sb_pre(d, Sbcs::write_value(false, 2, false, false, false))?;
            d.dmi_write(addr::SBADDRESS0, 0x1000_0000)?;
            d.dmi_write(addr::SBDATA0, 1)?;
            d.dmi_write(addr::SBDATA0, 2)
        }
        other => Err(DbgError::Check(format!("unknown script `{other}`"))),
    }
}

pub struct RvDbgHost {
    drv: Driver,
    tb: TimeBase,
    rep: Reporter,
    rx: Receiver<Msg>,
    tx: Sender<u64>,
    waiting: bool,
    wait_scan: Option<(usize, usize)>,
    pins: Pins,
    finished: Option<Result<(), DbgError>>,
    reported: bool,
    start_ps: Ps,
    started: bool,
    script: String,
    scans: u64,
    wake: usize,
    tdo: usize,
    o_tck: usize,
    o_tms: usize,
    o_tdi: usize,
    o_trst: usize,
    o_done: usize,
    o_fail: usize,
}

impl Foreign for RvDbgHost {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (req_tx, req_rx) = channel::<Msg>();
        let (rsp_tx, rsp_rx) = channel::<u64>();
        let script = init.plusarg("RV_SCRIPT=").map(str::to_string).unwrap_or_else(|| "full".to_string());
        let key = param(init, "AUTH_KEY", 0) as u32;
        let opts = Opts { auth_key: (key != 0).then_some(key), busy: false };
        let s2 = script.clone();
        let done_tx = req_tx.clone();
        std::thread::spawn(move || {
            let mut d = Debugger::new(SimJtag { tx: req_tx, rx: rsp_rx });
            let r = run_script(&s2, &mut d, &opts);
            let _ = done_tx.send(Msg::Done(r));
        });
        RvDbgHost {
            drv: Driver::new(DriverCfg { half: param(init, "HALF_PS", 50_000) as Ps }),
            tb: TimeBase::new(init),
            rep: Reporter::new("RVDBG", init),
            rx: req_rx,
            tx: rsp_tx,
            waiting: false,
            wait_scan: None,
            pins: Pins::default(),
            finished: None,
            reported: false,
            start_ps: param(init, "START_PS", 2_000_000) as Ps,
            started: false,
            script,
            scans: 0,
            wake: idx_in(init, "wake"),
            tdo: idx_in(init, "tdo"),
            o_tck: idx_out(init, "tck"),
            o_tms: idx_out(init, "tms"),
            o_tdi: idx_out(init, "tdi"),
            o_trst: idx_out(init, "trst_n"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_tck, 0);
        io.set_output(self.o_tms, 1);
        io.set_output(self.o_tdi, 0);
        io.set_output(self.o_trst, 1);
        io.set_output(self.o_done, 0);
        io.set_output(self.o_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "RVDBG host", w);
        let t = self.tb.ps(io);
        let mut pins = self.pins;
        if t >= self.start_ps {
            self.started = true;
            let tdo = bit(io, self.tdo, false);
            pins = self.drv.eval(t, tdo);
            for _ in 0..16 {
                if self.waiting {
                    if !self.drv.idle() {
                        break;
                    }
                    let v = match self.wait_scan.take() {
                        Some((idx, len)) => {
                            let b = self.drv.scans[idx].value(0, 64);
                            if len >= 64 { b } else { b & ((1u64 << len) - 1) }
                        }
                        None => 0,
                    };
                    self.waiting = false;
                    let _ = self.tx.send(v);
                }
                if self.finished.is_some() {
                    break;
                }
                match self.rx.recv() {
                    Ok(Msg::Req(r)) => {
                        let n = self.drv.scans.len();
                        let scan = match r {
                            Req::Reset => {
                                self.drv.reset();
                                None
                            }
                            Req::Ir(v, len) => {
                                self.drv.ir_scan_value(u64::from(v), len);
                                self.scans += 1;
                                Some((n, len))
                            }
                            Req::Dr(v, len) => {
                                self.drv.dr_scan_value(v, len);
                                self.scans += 1;
                                Some((n, len))
                            }
                            Req::Idle(k) => {
                                self.drv.idle_clocks(k);
                                None
                            }
                        };
                        self.waiting = true;
                        self.wait_scan = scan;
                        pins = self.drv.eval(t, tdo);
                    }
                    Ok(Msg::Done(r)) => self.finished = Some(r),
                    Err(_) => self.finished = Some(Err(DbgError::Check("debugger thread ended".into()))),
                }
            }
        }
        self.pins = pins;
        let finished = self.started && self.finished.is_some() && !self.waiting && self.drv.idle();
        if finished && !self.reported {
            self.reported = true;
            match &self.finished {
                Some(Ok(())) => io.print(&format!("RVDBG E2E PASS [{}] script={} scans={} cycles={} t={} ps\n", self.rep.name, self.script, self.scans, self.drv.cycles, t)),
                Some(Err(e)) => io.print(&format!("RVDBG E2E FAIL [{}]: script {} stopped with {e}\n", self.rep.name, self.script)),
                None => {}
            }
        }
        io.set_output(self.o_tck, u64::from(pins.tck));
        io.set_output(self.o_tms, u64::from(pins.tms));
        io.set_output(self.o_tdi, u64::from(pins.tdi));
        io.set_output(self.o_trst, 1);
        io.set_output(self.o_done, u64::from(self.reported));
        io.set_output(self.o_fail, u64::from(self.reported && !matches!(self.finished, Some(Ok(())))));
    }
}

// ---------------------------------------------------------------------------------------------------------- monitor

pub struct RvDbgMonitor {
    chk: Checker,
    scan: ScanMonitor,
    rep: Reporter,
    tb: TimeBase,
    nh: usize,
    prev_t: Ps,
    pending: Option<DmiEv>,
    seen_x: bool,
    // ports
    i: Vec<usize>,
    o_viol: usize,
}

const NAMES: [&str; 40] = [
    "rst_n", "tck", "tms", "tdi", "tdo", "dmi_valid", "dmi_write", "dmi_addr", "dmi_wdata", "dmi_rdata", "p_cmd_busy", "p_cmd_starts", "p_sb_busy",
    "p_sb_accesses", "p_cmderr", "p_sberror", "p_sbbusyerror", "p_sbaddr", "p_halted", "p_resumeack", "p_havereset", "p_available", "p_hartsel", "p_hasel",
    "p_hamask", "p_dmactive", "p_authenticated", "ev_halt", "ev_resume", "h_reason", "h_dcsr", "h_dpc", "h_pc", "h_instret", "sb_ev", "sb_ev_write", "sb_ev_ok", "sb_ev_addr",
    "sb_ev_data", "sb_ev_size",
];

mod p {
    pub const RST: usize = 0;
    pub const TCK: usize = 1;
    pub const TMS: usize = 2;
    pub const TDI: usize = 3;
    pub const TDO: usize = 4;
    pub const DMI_VALID: usize = 5;
    pub const DMI_WRITE: usize = 6;
    pub const DMI_ADDR: usize = 7;
    pub const DMI_WDATA: usize = 8;
    pub const DMI_RDATA: usize = 9;
    pub const CMD_BUSY: usize = 10;
    pub const CMD_STARTS: usize = 11;
    pub const SB_BUSY: usize = 12;
    pub const SB_ACC: usize = 13;
    pub const CMDERR: usize = 14;
    pub const SBERROR: usize = 15;
    pub const SBBUSYERR: usize = 16;
    pub const SBADDR: usize = 17;
    pub const HALTED: usize = 18;
    pub const RESUMEACK: usize = 19;
    pub const HAVERESET: usize = 20;
    pub const AVAIL: usize = 21;
    pub const HARTSEL: usize = 22;
    pub const HASEL: usize = 23;
    pub const HAMASK: usize = 24;
    pub const DMACTIVE: usize = 25;
    pub const AUTH: usize = 26;
    pub const EV_HALT: usize = 27;
    pub const EV_RESUME: usize = 28;
    pub const REASON: usize = 29;
    pub const DCSR: usize = 30;
    pub const DPC: usize = 31;
    pub const PC: usize = 32;
    pub const INSTRET: usize = 33;
    pub const SB_EV: usize = 34;
    pub const SB_EV_WRITE: usize = 35;
    pub const SB_EV_OK: usize = 36;
    pub const SB_EV_ADDR: usize = 37;
    pub const SB_EV_DATA: usize = 38;
    pub const SB_EV_SIZE: usize = 39;
}

impl RvDbgMonitor {
    fn rd(&self, io: &Io<'_>, k: usize) -> u64 {
        io.input_u64(self.i[k])
    }

    fn probe(&self, io: &Io<'_>) -> Probe {
        let b = |k| self.rd(io, k) & 1 != 0;
        Probe {
            cmd_busy: b(p::CMD_BUSY),
            cmd_starts: self.rd(io, p::CMD_STARTS),
            sb_busy: b(p::SB_BUSY),
            sb_accesses: self.rd(io, p::SB_ACC),
            cmderr: self.rd(io, p::CMDERR) as u32,
            sberror: self.rd(io, p::SBERROR) as u32,
            sbbusyerror: b(p::SBBUSYERR),
            sbaddr: self.rd(io, p::SBADDR),
            halted: self.rd(io, p::HALTED),
            resumeack: self.rd(io, p::RESUMEACK),
            havereset: self.rd(io, p::HAVERESET),
            available: self.rd(io, p::AVAIL),
            exists: (1u64 << self.nh) - 1,
            hartsel: self.rd(io, p::HARTSEL) as u32,
            hasel: b(p::HASEL),
            hamask: self.rd(io, p::HAMASK),
            dmactive: b(p::DMACTIVE),
            authenticated: b(p::AUTH),
        }
    }

    fn hart_field(&self, io: &Io<'_>, k: usize, h: usize, bits: usize) -> u32 {
        (self.rd(io, k) >> (h * bits)) as u32 & if bits >= 32 { u32::MAX } else { (1u32 << bits) - 1 }
    }
}

impl Foreign for RvDbgMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let nh = param(init, "NH", 2) as usize;
        let cfg = CheckerCfg { resp_limit: param(init, "RESP_LIMIT_PS", 100_000_000) as Ps, cmd_limit: param(init, "CMD_LIMIT_PS", 5_000_000_000) as Ps };
        let i: Vec<usize> = NAMES.iter().map(|n| idx_in(init, n)).collect();
        RvDbgMonitor {
            chk: Checker::new(cfg),
            scan: ScanMonitor::new(),
            rep: Reporter::new("RVDBG", init),
            tb: TimeBase::new(init),
            nh,
            prev_t: 0,
            pending: None,
            seen_x: false,
            i,
            o_viol: idx_out(init, "viol"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = self.tb.ps(io);
        // a clocked foreign module sees X on the first evaluations (inputs not yet driven): skip them
        let unknown = [p::TCK, p::TMS, p::DMI_VALID, p::HALTED, p::CMDERR].iter().any(|&k| io.input_has_x(self.i[k]));
        if unknown || self.rd(io, p::RST) & 1 == 0 {
            self.seen_x = true;
            self.prev_t = t;
            io.set_output(self.o_viol, self.rep.total);
            return;
        }
        let probe = self.probe(io);
        let mut evs: Vec<(Ps, u8, usize)> = Vec::new();
        let mut dm_events: Vec<Event> = Vec::new();
        // the DMI access of the previous clock completes now: the probe is its post state
        if let Some(mut e) = self.pending.take() {
            e.post = probe;
            dm_events.push(Event::Dmi(e));
        }
        let tp = self.prev_t;
        for h in 0..self.nh {
            if self.rd(io, p::EV_HALT) >> h & 1 != 0 {
                let dcsr = self.hart_field(io, p::DCSR, h, 32);
                let reason = match self.hart_field(io, p::REASON, h, 3) {
                    2 => Reason::Ebreak,
                    3 => Reason::Step,
                    4 => Reason::ResetHalt,
                    _ => Reason::HaltReq,
                };
                dm_events.push(Event::Halt {
                    t: tp,
                    hart: h as u32,
                    reason,
                    cause: dcsr >> 6 & 7,
                    dcsr,
                    dpc: self.hart_field(io, p::DPC, h, 32),
                    pc: self.hart_field(io, p::PC, h, 32),
                    instret: u64::from(self.hart_field(io, p::INSTRET, h, 32)),
                });
            }
            if self.rd(io, p::EV_RESUME) >> h & 1 != 0 {
                let dcsr = self.hart_field(io, p::DCSR, h, 32);
                dm_events.push(Event::Resume {
                    t: tp,
                    hart: h as u32,
                    dpc: self.hart_field(io, p::DPC, h, 32),
                    pc: self.hart_field(io, p::PC, h, 32),
                    step: dcsr & 4 != 0,
                    instret: u64::from(self.hart_field(io, p::INSTRET, h, 32)),
                });
            }
        }
        if self.rd(io, p::SB_EV) & 1 != 0 {
            dm_events.push(Event::SbBus {
                t: tp,
                write: self.rd(io, p::SB_EV_WRITE) & 1 != 0,
                addr: self.rd(io, p::SB_EV_ADDR),
                size: self.rd(io, p::SB_EV_SIZE) as u32,
                data: self.rd(io, p::SB_EV_DATA),
                ok: self.rd(io, p::SB_EV_OK) & 1 != 0,
            });
        }
        // a DMI access starts at this clock: its pre state is the probe now
        if self.rd(io, p::DMI_VALID) & 1 != 0 {
            self.pending = Some(DmiEv {
                t,
                write: self.rd(io, p::DMI_WRITE) & 1 != 0,
                addr: self.rd(io, p::DMI_ADDR) as u32,
                wdata: self.rd(io, p::DMI_WDATA) as u32,
                rdata: self.rd(io, p::DMI_RDATA) as u32,
                pre: probe,
                post: probe,
            });
        }
        // the JTAG pins
        self.scan.eval(t, self.rd(io, p::TCK) & 1 != 0, self.rd(io, p::TMS) & 1 != 0, self.rd(io, p::TDI) & 1 != 0, self.rd(io, p::TDO) & 1 != 0);
        let scans: Vec<ScanEv> = self.scan.take();
        let stime = |s: &ScanEv| match s {
            ScanEv::TapReset { t } | ScanEv::Ir { t, .. } | ScanEv::Dr { t, .. } => *t,
        };
        for (k, e) in dm_events.iter().enumerate() {
            let te = match e {
                Event::Dmi(d) => d.t,
                Event::SbBus { t, .. } | Event::Halt { t, .. } | Event::Resume { t, .. } | Event::HartReset { t, .. } => *t,
            };
            evs.push((te, 0, k));
        }
        evs.extend(scans.iter().enumerate().map(|(k, s)| (stime(s), 1, k)));
        evs.sort();
        for (_, kind, k) in evs {
            if kind == 0 {
                self.chk.event(&dm_events[k]);
            } else {
                self.chk.scan(&scans[k]);
            }
        }
        self.chk.tick(t, &probe);
        for v in self.chk.take_violations() {
            self.rep.violation(io, &v);
        }
        self.prev_t = t;
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for RvDbgMonitor {
    fn drop(&mut self) {
        println!("RVDBG VIOLATIONS: {}", self.rep.total);
    }
}
