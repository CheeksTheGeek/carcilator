// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD209-2F LPDDR2 device model (crate `lpddr2`: S2, S4 and LPDDR2-N / NVM) as a Carcilator foreign module
//! (docs/design/lpddr2.md LP1-LP7).
//!
//! `tools/lpddr2/gen_shell.py` generates, per (kind, width, density, bin), a component module with exactly the JEDEC pins whose
//! body instantiates `(* carc_foreign = "lpddr2_carc::Lpddr2Device" *) module lpddr2_core` (no `carc_clock`: the model is
//! COMBINATIONAL, evaluated on every input change; `io.time()` is the simulation time). The inout pins are split by the shell:
//! the core reads the resolved net and drives value / unknown / output-enable planes.
//!
//! * Parameters: `KIND` (2 = LPDDR2-S2, 4 = LPDDR2-S4, 0 = LPDDR2-N / NVM), `WIDTH` 8/16/32, `DENSITY_MB` (64 .. 32768; 6144 = 6 Gb),
//!   `BIN` (the printed speed bin of Table 103: 1066 .. 200), `TCK_PS` (the operating tCK(avg)), `SPEED` (0 Fast, 1 Typ, 2 Slow:
//!   the tRCD / tRP column of Table 103), `TIME_UNIT_FS` (the design's time precision in fs: 1000 for a `1ps/1ps` design),
//!   `TEMP_INIT_C`, `DAI_PS` (0 = the model's default Device Auto-Initialization duration), `ZQ` (0 resistor, 1 VDDCA, 2 GND),
//!   `MR5` / `MR6` / `MR7` (vendor ids) and the NVM options (`NVM_RDB_BYTES`, `NVM_RB8`, `NVM_TRCD_PS`, `NVM_DERATING`,
//!   `NVM_TDNV_US`, `NVM_BLOCK_BYTES`, `NVM_DNV`, `NVM_T_PROG_WORD_PS`, `NVM_T_PROG_BUF_PS`, `NVM_T_ERASE_PS`, `NVM_T_LOCK_PS`).
//! * Plusargs: `+LPDDR2_STRICT` (the first violation is fatal), `+LPDDR2_UNINIT=x|zero|<hex byte>` (value of never-written
//!   cells; re-applied after every Device Auto-Initialization because the model makes a reset SDRAM array undefined),
//!   `+LPDDR2_LOAD=<file>` / `+LPDDR2_DUMP=<file>` (memory image: loaded when the device becomes ready (NVM: at time 0), dumped at
//!   the end of the run; the instance name is appended as `<file>.<instance>`, or substituted for `%m` when the argument
//!   contains it), `+LPDDR2_STATS` (evaluation counters at the end), `+LPDDR2_QUIET` (count violations, do not print each),
//!   `+LPDDR2_PRINT_PER_RULE=<n>` (default 3), `+LPDDR2_TRACE=<from_ps>,<to_ps>` (the device's debug trace inside the window).
//! * Every violation is printed through the simulator output as `LPDDR2 VIOLATION [<instance>] LPDDR2 <rule> violated at ...`
//!   (grep `LPDDR2 [A-Za-z_()0-9]* violated`); per-rule counts (`LPDDR2 RULE-COUNT`); the last instance to finish prints
//!   `LPDDR2 VIOLATIONS: <total>`.
//! * Input `temp_c`: the case temperature in degrees C (0 .. 254, 255 = not controlled), applied through `set_temperature_c`.

pub mod image;

use carcilator_rt::foreign::{Foreign, Init, Io};
use lpddr2::{Bits, CheckMode, Config, Density, Device, Kind, Options, PinsIn, PinsOut, SpeedGrade, Uninit, Width, ZqConn, rules::Violation};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_EVALS: AtomicU64 = AtomicU64::new(0);
static TOTAL_DEV_EVALS: AtomicU64 = AtomicU64::new(0);

/// Most violations printed per instance (all are counted), and per rule by default (a flood of one rule must not hide the
/// others; a per-rule count table is printed at the end).
const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct InPorts {
    ck_t: usize,
    ck_c: usize,
    cke: usize,
    cs_n: usize,
    ca: usize,
    dq: usize,
    dqs_t: usize,
    dqs_c: usize,
    dm: usize,
    temp_c: usize,
}

/// The outputs are packed into two two-state ports (every output of a foreign module costs a BitVec allocation and clone per
/// evaluation in the generated model):
/// `po0` = { dq_unk[31:0], dq_val[31:0] },
/// `po1` = { dm_oe[3:0], dm_unk[3:0], dm_val[3:0], dqs_oe[3:0], dqs_c_unk[3:0], dqs_c_val[3:0], dqs_t_unk[3:0], dqs_t_val[3:0],
///           dq_oe[31:0] } (dq_oe in bits 31:0).
struct OutPorts {
    po0: usize,
    po1: usize,
}

/// One LPDDR2 component.
pub struct Lpddr2Device {
    dev: Device,
    name: String,
    i: InPorts,
    o: OutPorts,
    /// ps per simulation time unit x 1000 (TIME_UNIT_FS).
    unit_fs: u64,
    tck_ps: u64,
    tckb_min_ps: u64,
    tckb_max_ps: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    /// `+LPDDR2_TRACE=<from_ps>,<to_ps>`: print the device's debug trace inside this window.
    trace: Option<(u64, u64)>,
    print_per_rule: u64,
    dump: Option<String>,
    load: Option<String>,
    uninit: Option<Uninit>,
    was_ready: bool,
    dq_bits: u32,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    /// Time (design units) of the previous CK_t rising edge, for the time-unit check.
    last_rise: Option<u64>,
    clock_checked: bool,
    prev_ck: Option<bool>,
    violations: u64,
    temp_c: Option<i64>,
    printed: u64,
    by_rule: std::collections::BTreeMap<String, (u64, u64)>,
    evals: u64,
    dev_evals: u64,
    finished: bool,
}

fn plane0(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let v = b.val_plane().first().copied().unwrap_or(0) as u32;
    let u = b.unk_plane().first().copied().unwrap_or(0) as u32;
    Bits::new(v, u)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("lpddr2: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("lpddr2: instance {} has no output port `{n}`", init.instance))
}

fn image_path(arg: &str, inst: &str) -> String {
    if arg.contains("%m") { arg.replace("%m", inst) } else { format!("{arg}.{inst}") }
}

fn density_of(mb: i64) -> Option<Density> {
    Some(match mb {
        64 => Density::Mb64,
        128 => Density::Mb128,
        256 => Density::Mb256,
        512 => Density::Mb512,
        1024 => Density::Gb1,
        2048 => Density::Gb2,
        4096 => Density::Gb4,
        6144 => Density::Gb6,
        8192 => Density::Gb8,
        16384 => Density::Gb16,
        32768 => Density::Gb32,
        _ => return None,
    })
}

impl Foreign for Lpddr2Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let kind = match init.param_int("KIND").unwrap_or(4) {
            2 => Kind::S2,
            4 => Kind::S4,
            0 => Kind::Nvm,
            k => panic!("lpddr2: {inst}: KIND {k} (want 2 = S2, 4 = S4, 0 = NVM)"),
        };
        let width = match init.param_int("WIDTH").unwrap_or(16) {
            8 => Width::X8,
            16 => Width::X16,
            32 => Width::X32,
            w => panic!("lpddr2: {inst}: WIDTH {w} (want 8, 16 or 32)"),
        };
        let mb = init.param_int("DENSITY_MB").unwrap_or(4096);
        let density = density_of(mb).unwrap_or_else(|| panic!("lpddr2: {inst}: DENSITY_MB {mb} (want 64 .. 32768)"));
        let bin = init.param_int("BIN").unwrap_or(800) as u32;
        let tck_ps = init.param_int("TCK_PS").unwrap_or(2500) as u32;
        let grade = match init.param_int("SPEED").unwrap_or(1) {
            0 => SpeedGrade::Fast,
            2 => SpeedGrade::Slow,
            _ => SpeedGrade::Typ,
        };
        let mut o = Options::default();
        if init.test_plusarg("LPDDR2_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.temp_c = init.param_int("TEMP_INIT_C").unwrap_or(25) as i32;
        let dai = init.param_int("DAI_PS").unwrap_or(0);
        if dai > 0 {
            o.dai_ps = Some(dai as u64);
        }
        o.zq = match init.param_int("ZQ").unwrap_or(0) {
            1 => ZqConn::Vddca,
            2 => ZqConn::Gnd,
            _ => ZqConn::Resistor,
        };
        o.mr5 = init.param_int("MR5").unwrap_or(0xFF) as u8;
        o.mr6 = init.param_int("MR6").unwrap_or(0) as u8;
        o.mr7 = init.param_int("MR7").unwrap_or(0) as u8;
        let n = &mut o.nvm;
        let d = lpddr2::NvmOptions::default();
        n.rdb_bytes = init.param_int("NVM_RDB_BYTES").unwrap_or(d.rdb_bytes as i64) as u32;
        n.rb8 = init.param_int("NVM_RB8").unwrap_or(d.rb8 as i64) != 0;
        n.trcd_ps = init.param_int("NVM_TRCD_PS").unwrap_or(d.trcd_ps as i64) as u32;
        n.derating = init.param_int("NVM_DERATING").unwrap_or(d.derating as i64) as u8;
        n.tdnv_us = init.param_int("NVM_TDNV_US").unwrap_or(d.tdnv_us as i64) as u32;
        n.block_bytes = init.param_int("NVM_BLOCK_BYTES").unwrap_or(d.block_bytes as i64) as u32;
        n.dnv = init.param_int("NVM_DNV").unwrap_or(d.dnv as i64) != 0;
        n.t_prog_word_ps = init.param_int("NVM_T_PROG_WORD_PS").unwrap_or(d.t_prog_word_ps as i64) as u64;
        n.t_prog_buf_ps = init.param_int("NVM_T_PROG_BUF_PS").unwrap_or(d.t_prog_buf_ps as i64) as u64;
        n.t_erase_ps = init.param_int("NVM_T_ERASE_PS").unwrap_or(d.t_erase_ps as i64) as u64;
        n.t_lock_ps = init.param_int("NVM_T_LOCK_PS").unwrap_or(d.t_lock_ps as i64) as u64;
        let uninit = init.plusarg("LPDDR2_UNINIT=").map(|u| match u {
            "x" | "X" => Uninit::X,
            "zero" | "0" => Uninit::Zero,
            h => Uninit::Pattern(
                u8::from_str_radix(h.trim_start_matches("0x"), 16)
                    .unwrap_or_else(|_| panic!("lpddr2: {inst}: +LPDDR2_UNINIT=x|zero|<hex byte>, got `{u}`")),
            ),
        });
        if let Some(u) = uninit {
            o.uninit = u;
            o.nvm.virgin = u;
        }
        let cfg = Config::with_options(kind, width, density, bin, tck_ps, grade, o).unwrap_or_else(|e| panic!("lpddr2: {inst}: {e}"));
        let mut dev = Device::new(cfg);
        let load = init.plusarg("LPDDR2_LOAD=").map(|a| image_path(a, &inst));
        if kind == Kind::Nvm
            && let Some(p) = &load
        {
            image::load(dev.memory_mut(), p, width.bits()).unwrap_or_else(|e| panic!("lpddr2: {inst}: +LPDDR2_LOAD {p}: {e}"));
        }
        let trace_window = init.plusarg("LPDDR2_TRACE=").map(|s| {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(a)), Some(Ok(b))) => (a, b),
                _ => panic!("lpddr2: {inst}: +LPDDR2_TRACE=<from_ps>,<to_ps>, got `{s}`"),
            }
        });
        if trace_window.is_some() {
            dev.enable_trace();
        }
        let (tckb_min_ps, tckb_max_ps) = (dev.timings().tckb_min_ps, dev.timings().tckb_max_ps);
        LIVE.fetch_add(1, Ordering::SeqCst);
        Lpddr2Device {
            dev,
            i: InPorts {
                ck_t: idx_in(init, "ck_t"),
                ck_c: idx_in(init, "ck_c"),
                cke: idx_in(init, "cke"),
                cs_n: idx_in(init, "cs_n"),
                ca: idx_in(init, "ca"),
                dq: idx_in(init, "dq"),
                dqs_t: idx_in(init, "dqs_t"),
                dqs_c: idx_in(init, "dqs_c"),
                dm: idx_in(init, "dm"),
                temp_c: idx_in(init, "temp_c"),
            },
            o: OutPorts { po0: idx_out(init, "po0"), po1: idx_out(init, "po1") },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            tck_ps: tck_ps as u64,
            tckb_min_ps,
            tckb_max_ps,
            strict: init.test_plusarg("LPDDR2_STRICT"),
            quiet: init.test_plusarg("LPDDR2_QUIET"),
            stats: init.test_plusarg("LPDDR2_STATS"),
            trace: trace_window,
            print_per_rule: init.plusarg("LPDDR2_PRINT_PER_RULE=").and_then(|s| s.trim().parse().ok()).unwrap_or(PRINT_PER_RULE),
            dump: init.plusarg("LPDDR2_DUMP=").map(|a| image_path(a, &inst)),
            load: if kind == Kind::Nvm { None } else { load },
            uninit,
            was_ready: false,
            dq_bits: width.bits(),
            name: inst,
            last_in: None,
            last_out: None,
            last_rise: None,
            clock_checked: false,
            prev_ck: None,
            violations: 0,
            temp_c: None,
            printed: 0,
            by_rule: std::collections::BTreeMap::new(),
            evals: 0,
            dev_evals: 0,
            finished: false,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.evals += 1;
        let i = &self.i;
        let pins = PinsIn {
            ck_t: plane0(io, i.ck_t),
            ck_c: plane0(io, i.ck_c),
            cke: plane0(io, i.cke),
            cs_n: plane0(io, i.cs_n),
            ca: plane0(io, i.ca),
            dq: plane0(io, i.dq),
            dqs_t: plane0(io, i.dqs_t),
            dqs_c: plane0(io, i.dqs_c),
            dm: plane0(io, i.dm),
        };
        // simulation-control input: the case temperature in degrees C (changes are applied at once)
        let tin = io.input(self.i.temp_c);
        let tv = tin.val_plane().first().copied().unwrap_or(25) as i64;
        let tunk = tin.unk_plane().first().copied().unwrap_or(0);
        if tunk == 0 && tv != 255 && self.temp_c != Some(tv) {
            self.temp_c = Some(tv);
            self.dev.set_temperature_c(tv as i32);
        }
        if self.last_in.as_ref() == Some(&pins)
            && let Some(out) = self.last_out
        {
            // identical inputs (e.g. the shell's own output reflected on the net): the outputs are the same, but the generated
            // model needs every output set on every evaluation (an output left unset reads X)
            self.drive(io, &out);
            return;
        }
        self.last_in = Some(pins);
        // Simulation time in ps: the design's time unit is TIME_UNIT_FS (the global precision), checked against the clock.
        let t_units = io.time();
        let t_ps = if self.unit_fs == 1000 { t_units } else { (t_units as u128 * self.unit_fs as u128 / 1000) as u64 };
        if !self.clock_checked {
            let ck = (pins.ck_t.level(), pins.ck_c.level());
            let high = ck.0 == Some(true) && ck.1 == Some(false);
            if high && self.prev_ck == Some(false) {
                if let Some(prev) = self.last_rise {
                    let period_ps = (t_units - prev) as u128 * self.unit_fs as u128 / 1000;
                    let want = self.tck_ps as u128;
                    // generous: the clock is checked for the time unit, not for the speed bin (the device does that). The boot
                    // clock of the initialization (tCKb) is a legal period too.
                    let near = period_ps * 4 >= want * 3 && period_ps * 3 <= want * 4;
                    let boot = period_ps >= self.tckb_min_ps as u128 && period_ps <= self.tckb_max_ps as u128;
                    self.clock_checked = true;
                    if !near && !boot {
                        io.fatal(&format!(
                            "LPDDR2 [{}] the first CK period is {} ps but TCK_PS = {} ps: TIME_UNIT_FS = {} is not the design's time precision",
                            self.name, period_ps, want, self.unit_fs
                        ));
                        return;
                    }
                }
                self.last_rise = Some(t_units);
            }
            if ck.0.is_some() && ck.1.is_some() && ck.0 != ck.1 {
                self.prev_ck = Some(ck.0 == Some(true));
            }
        }
        self.dev_evals += 1;
        let out = self.dev.eval(t_ps, &pins);
        // a Device Auto-Initialization makes the SDRAM array undefined (model decision): apply the run-time memory options after it
        let ready = self.dev.ready();
        if ready && !self.was_ready {
            if let Some(u) = self.uninit {
                self.dev.memory_mut().uninit = u;
            }
            if let Some(p) = self.load.take() {
                image::load(self.dev.memory_mut(), &p, self.dq_bits)
                    .unwrap_or_else(|e| panic!("lpddr2: {}: +LPDDR2_LOAD {p}: {e}", self.name));
            }
        }
        self.was_ready = ready;
        if let Some((from, to)) = self.trace {
            for l in self.dev.take_trace() {
                if t_ps >= from && t_ps <= to {
                    io.print(&format!("LPDDR2 TRACE [{}] {}\n", self.name, l));
                }
            }
        }
        let vs = self.dev.take_violations();
        if !vs.is_empty() {
            self.report(io, &vs);
        }
        self.drive(io, &out);
    }
}

impl Lpddr2Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("LPDDR2 VIOLATION [{}] LPDDR2 {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
        {
            io.fatal(&format!("LPDDR2 FATAL [{}] (+LPDDR2_STRICT) LPDDR2 {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let w = |b: Bits, n: u32| (b.val as u64 & ((1u64 << n) - 1), b.unk as u64 & ((1u64 << n) - 1));
        let (dqv, dqu) = w(out.dq, 32);
        let (dtv, dtu) = w(out.dqs_t, 4);
        let (dcv, dcu) = w(out.dqs_c, 4);
        let (dmv, dmu) = w(out.dm, 4);
        let po0 = (dqv & !dqu) | dqu << 32;
        let po1 = (out.dq_oe as u64 & 0xffff_ffff)
            | (dtv & !dtu) << 32
            | dtu << 36
            | (dcv & !dcu) << 40
            | dcu << 44
            | (out.dqs_oe as u64 & 0xf) << 48
            | (dmv & !dmu) << 52
            | dmu << 56
            | (out.dm_oe as u64 & 0xf) << 60;
        io.set_output(self.o.po0, po0);
        io.set_output(self.o.po1, po1);
        self.last_out = Some(*out);
    }
}

impl Drop for Lpddr2Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(p) = &self.dump
            && let Err(e) = image::dump(self.dev.memory(), p, self.dq_bits)
        {
            eprintln!("LPDDR2 [{}] +LPDDR2_DUMP {p}: {e}", self.name);
        }
        for (rule, (n, _)) in &self.by_rule {
            println!("LPDDR2 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_EVALS.fetch_add(self.evals, Ordering::SeqCst);
        TOTAL_DEV_EVALS.fetch_add(self.dev_evals, Ordering::SeqCst);
        if self.stats {
            println!("LPDDR2 STATS [{}] foreign evals {} device evals {} violations {}", self.name, self.evals, self.dev_evals, self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            if self.stats {
                println!(
                    "LPDDR2 STATS total foreign evals {} device evals {}",
                    TOTAL_EVALS.load(Ordering::SeqCst),
                    TOTAL_DEV_EVALS.load(Ordering::SeqCst)
                );
            }
            println!("LPDDR2 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
