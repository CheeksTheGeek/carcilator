// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD79-3F DDR3 SDRAM device model (crate `ddr3`) as a Carcilator foreign module (docs/design/ddr3.md DD1-DD3).
//!
//! `tools/ddr3/gen_shell.py` generates, per (width, density, speed bin), a component module with exactly the JEDEC pins whose body
//! instantiates `(* carc_foreign = "ddr3_carc::Ddr3Device" *) module ddr3_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on
//! every input change; `io.time()` is the simulation time). The inout pins are split by the shell (DD3): the core reads the resolved net and
//! drives `*_o` + `*_oe`.
//!
//! * Parameters: `WIDTH` (4/8/16), `DENSITY_MB` (512 .. 8192), `GRADE` (speed bin as printed in section 12.3, e.g. `DDR3-1600K`), `TCK_PS`,
//!   `TIME_UNIT_FS` (the design's time precision in fs: 1000 for a `1ps/1ps` design; checked against the clock), `FAST_RESET_PS` /
//!   `FAST_CKE_PS` (shortened power-up waits for simulation, 0 = the JESD79-3F 200 us / 500 us), `HOT`, `OPTIONAL_BIN`, `DLL_OFF_CLOCK`
//!   (the clock is a DLL-off clock: not bounded by the bin), `EYE_DQ_SLEW` / `EYE_DQS_SLEW` (V/ns x 1000; both non-zero installs the DQ data
//!   eye, crates/ddr3/src/eye.rs).
//! * Plusargs: `+DDR3_STRICT` (the first violation is fatal), `+DDR3_FAST_INIT=<reset_ps>,<cke_ps>` (overrides the parameters),
//!   `+DDR3_UNINIT=x|zero|<hex pattern>` (value of never-written cells), `+DDR3_LOAD=<file>` / `+DDR3_DUMP=<file>` (memory image at time 0 / at
//!   the end of the run; the instance name is appended as `<file>.<instance>`, or substituted for `%m`), `+DDR3_STATS`, `+DDR3_QUIET`,
//!   `+DDR3_TRACE=<from_ps>,<to_ps>`, `+DDR3_PRINT_PER_RULE=<n>`.
//! * Every violation is printed as `DDR3 VIOLATION [<instance>] <rule text>` (the rule name is the text before ` violated`); the last instance to
//!   finish prints `DDR3 VIOLATIONS: <total>`. tWLS / tWLH hits are counted apart (`DDR3 WL-SWEEP-EDGES`): the DQS delay sweep of write
//!   leveling crosses the CK edge by design (JESD79-3F 4.8).

pub mod image;

use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr3::{
    Bits, CheckMode, Config, Density, Device, Options, PinsIn, PinsOut, Rule, Uninit, Width,
    rules::Violation,
};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_WL_SWEEP: AtomicU64 = AtomicU64::new(0);
static TOTAL_EVALS: AtomicU64 = AtomicU64::new(0);
static TOTAL_DEV_EVALS: AtomicU64 = AtomicU64::new(0);

/// Most violations printed per instance (all are counted) and per rule.
const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct InPorts {
    ck: usize,
    ck_n: usize,
    cke: usize,
    cs_n: usize,
    ras_n: usize,
    cas_n: usize,
    we_n: usize,
    a: usize,
    ba: usize,
    odt: usize,
    reset_n: usize,
    dq: usize,
    dqs: usize,
    dqs_n: usize,
    dm: usize,
}

/// Outputs packed into three two-state ports:
/// `po` = { dqs_oe[1:0], dqs_n_unk[1:0], dqs_n_val[1:0], dqs_unk[1:0], dqs_val[1:0], dq_oe[15:0], dq_unk[15:0], dq_val[15:0] } (58 bits),
/// `po1` = { tdqs_on } (1 bit),
/// `po2` = { rtt_dqs[1], rtt_dqs[0], rtt_dq[1], rtt_dq[0] } (16 bits each, ohms per byte lane, 0 = Hi-Z).
struct OutPorts {
    po: usize,
    po1: usize,
    po2: usize,
}

/// One DDR3 component.
pub struct Ddr3Device {
    dev: Device,
    name: String,
    i: InPorts,
    o: OutPorts,
    unit_fs: u64,
    tck_ps: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    trace: Option<(u64, u64)>,
    print_per_rule: u64,
    dump: Option<String>,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    last_rise: Option<u64>,
    clock_checked: bool,
    prev_ck: Option<bool>,
    violations: u64,
    wl_sweep: u64,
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
    init.input_index(n)
        .unwrap_or_else(|| panic!("ddr3: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n)
        .unwrap_or_else(|| panic!("ddr3: instance {} has no output port `{n}`", init.instance))
}

fn image_path(arg: &str, inst: &str) -> String {
    if arg.contains("%m") {
        arg.replace("%m", inst)
    } else {
        format!("{arg}.{inst}")
    }
}

impl Foreign for Ddr3Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let width = match init.param_int("WIDTH").unwrap_or(8) {
            4 => Width::X4,
            8 => Width::X8,
            16 => Width::X16,
            w => panic!("ddr3: {inst}: WIDTH {w} (want 4, 8 or 16)"),
        };
        let density = match init.param_int("DENSITY_MB").unwrap_or(2048) {
            512 => Density::Mb512,
            1024 => Density::Gb1,
            2048 => Density::Gb2,
            4096 => Density::Gb4,
            8192 => Density::Gb8,
            d => panic!("ddr3: {inst}: DENSITY_MB {d} (want 512, 1024, 2048, 4096 or 8192)"),
        };
        let grade = init.param_str("GRADE").unwrap_or("DDR3-1600K").to_string();
        let tck_ps = init.param_int("TCK_PS").unwrap_or(1250) as u32;
        let mut o = Options::default();
        if init.test_plusarg("DDR3_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.hot = init.param_int("HOT").unwrap_or(0) != 0;
        o.optional_bin_values = init.param_int("OPTIONAL_BIN").unwrap_or(0) != 0;
        let mut fast = (
            init.param_int("FAST_RESET_PS").unwrap_or(0).max(0) as u64,
            init.param_int("FAST_CKE_PS").unwrap_or(0).max(0) as u64,
        );
        if let Some(s) = init.plusarg("DDR3_FAST_INIT=") {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(r)), Some(Ok(c))) => fast = (r, c),
                _ => panic!("ddr3: {inst}: +DDR3_FAST_INIT=<reset_ps>,<cke_ps>, got `{s}`"),
            }
        }
        if fast.0 != 0 && fast.1 != 0 {
            o.reset_power_up_ps = fast.0;
            o.reset_pulse_ps = fast.0.min(o.reset_pulse_ps);
            o.reset_to_cke_ps = fast.1;
        }
        if let Some(u) = init.plusarg("DDR3_UNINIT=") {
            o.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(
                    u16::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| {
                        panic!("ddr3: {inst}: +DDR3_UNINIT=x|zero|<hex>, got `{u}`")
                    }),
                ),
            };
        }
        // Addenda (add-only; the default is JESD79-3F): +DDR3_STANDARD=3F|3L|3U selects JESD79-3F / JESD79-3-1A.01 (DDR3L) / JESD79-3-2 (DDR3U).
        if let Some(s) = init.plusarg("DDR3_STANDARD=") {
            o.standard = match s {
                "3F" => ddr3::Standard::Jesd79_3F,
                "3L" => ddr3::Standard::Ddr3L,
                "3U" => ddr3::Standard::Ddr3U,
                _ => panic!("ddr3: {inst}: +DDR3_STANDARD=3F|3L|3U, got `{s}`"),
            };
        }
        let dll_off_clock = init.param_int("DLL_OFF_CLOCK").unwrap_or(0) != 0;
        let cfg = if dll_off_clock {
            Config::new_dll_off(width, density, &grade, tck_ps)
        } else {
            Config::new(width, density, &grade, tck_ps)
        }
        .unwrap_or_else(|e| panic!("ddr3: {inst}: {e}"))
        .with_options(o);
        let mut dev = Device::new(cfg);
        let (dq_slew, dqs_slew) = (
            init.param_int("EYE_DQ_SLEW").unwrap_or(0),
            init.param_int("EYE_DQS_SLEW").unwrap_or(0),
        );
        if dq_slew > 0 && dqs_slew > 0 {
            dev.set_eye(ddr3::EyeCfg {
                dq_slew_milli: dq_slew,
                dqs_slew_milli: dqs_slew,
                level: None,
            })
            .unwrap_or_else(|m| panic!("ddr3: {inst}: eye configuration: {m}"));
        }
        if let Some(a) = init.plusarg("DDR3_LOAD=") {
            let p = image_path(a, &inst);
            image::load(dev.memory_mut(), &p, width.dq_bits())
                .unwrap_or_else(|e| panic!("ddr3: {inst}: +DDR3_LOAD {p}: {e}"));
        }
        let trace_window = init.plusarg("DDR3_TRACE=").map(|s| {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(a)), Some(Ok(b))) => (a, b),
                _ => panic!("ddr3: {inst}: +DDR3_TRACE=<from_ps>,<to_ps>, got `{s}`"),
            }
        });
        if trace_window.is_some() {
            dev.enable_trace();
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Ddr3Device {
            dev,
            i: InPorts {
                ck: idx_in(init, "ck"),
                ck_n: idx_in(init, "ck_n"),
                cke: idx_in(init, "cke"),
                cs_n: idx_in(init, "cs_n"),
                ras_n: idx_in(init, "ras_n"),
                cas_n: idx_in(init, "cas_n"),
                we_n: idx_in(init, "we_n"),
                a: idx_in(init, "a"),
                ba: idx_in(init, "ba"),
                odt: idx_in(init, "odt"),
                reset_n: idx_in(init, "reset_n"),
                dq: idx_in(init, "dq"),
                dqs: idx_in(init, "dqs"),
                dqs_n: idx_in(init, "dqs_n"),
                dm: idx_in(init, "dm"),
            },
            o: OutPorts {
                po: idx_out(init, "po"),
                po1: idx_out(init, "po1"),
                po2: idx_out(init, "po2"),
            },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            tck_ps: tck_ps as u64,
            strict: init.test_plusarg("DDR3_STRICT"),
            quiet: init.test_plusarg("DDR3_QUIET"),
            stats: init.test_plusarg("DDR3_STATS"),
            trace: trace_window,
            print_per_rule: init
                .plusarg("DDR3_PRINT_PER_RULE=")
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(PRINT_PER_RULE),
            dump: init.plusarg("DDR3_DUMP=").map(|a| image_path(a, &inst)),
            name: inst,
            last_in: None,
            last_out: None,
            last_rise: None,
            clock_checked: false,
            prev_ck: None,
            violations: 0,
            wl_sweep: 0,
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
            ck_t: plane0(io, i.ck),
            ck_c: plane0(io, i.ck_n),
            cke: plane0(io, i.cke),
            cs_n: plane0(io, i.cs_n),
            ras_n: plane0(io, i.ras_n),
            cas_n: plane0(io, i.cas_n),
            we_n: plane0(io, i.we_n),
            a: plane0(io, i.a),
            ba: plane0(io, i.ba),
            odt: plane0(io, i.odt),
            reset_n: plane0(io, i.reset_n),
            dq: plane0(io, i.dq),
            dqs_t: plane0(io, i.dqs),
            dqs_c: plane0(io, i.dqs_n),
            dm: plane0(io, i.dm),
        };
        if self.last_in.as_ref() == Some(&pins)
            && let Some(out) = self.last_out
        {
            // identical inputs (the shell's own output reflected on the net): the same outputs, but every output must be set on every evaluation
            self.drive(io, &out);
            return;
        }
        self.last_in = Some(pins);
        let t_units = io.time();
        let t_ps = if self.unit_fs == 1000 {
            t_units
        } else {
            (t_units as u128 * self.unit_fs as u128 / 1000) as u64
        };
        if !self.clock_checked {
            let ck = (pins.ck_t.level(), pins.ck_c.level());
            let high = ck.0 == Some(true) && ck.1 == Some(false);
            if high && self.prev_ck == Some(false) {
                if let Some(prev) = self.last_rise {
                    let period_ps = (t_units - prev) as u128 * self.unit_fs as u128 / 1000;
                    let want = self.tck_ps as u128;
                    if period_ps * 4 < want * 3 || period_ps * 3 > want * 4 {
                        self.clock_checked = true;
                        io.fatal(&format!(
                            "DDR3 [{}] the first CK period is {} ps but TCK_PS = {} ps: TIME_UNIT_FS = {} is not the design's time precision",
                            self.name, period_ps, want, self.unit_fs
                        ));
                        return;
                    }
                    self.clock_checked = true;
                }
                self.last_rise = Some(t_units);
            }
            if ck.0.is_some() && ck.1.is_some() && ck.0 != ck.1 {
                self.prev_ck = Some(ck.0 == Some(true));
            }
        }
        self.dev_evals += 1;
        let out = self.dev.eval(t_ps, &pins);
        if let Some((from, to)) = self.trace {
            for l in self.dev.take_trace() {
                if t_ps >= from && t_ps <= to {
                    io.print(&format!("DDR3 TRACE [{}] {}\n", self.name, l));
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

impl Ddr3Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            if matches!(v.rule, Rule::tWLS | Rule::tWLH) {
                self.wl_sweep += 1;
                continue;
            }
            self.violations += 1;
            let e = self
                .by_rule
                .entry(format!("{:?}", v.rule))
                .or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("DDR3 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
            && !matches!(v.rule, Rule::tWLS | Rule::tWLH)
        {
            io.fatal(&format!("DDR3 FATAL [{}] (+DDR3_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let w = |b: Bits, n: u32| (b.val as u64 & ((1 << n) - 1), b.unk as u64 & ((1 << n) - 1));
        let (dqv, dqu) = w(out.dq, 16);
        let (dtv, dtu) = w(out.dqs_t, 2);
        let (dcv, dcu) = w(out.dqs_c, 2);
        let po = dqv
            | dqu << 16
            | (out.dq_oe as u64 & 0xffff) << 32
            | dtv << 48
            | dtu << 50
            | dcv << 52
            | dcu << 54
            | (out.dqs_oe as u64 & 3) << 56;
        let po1 = out.tdqs_on as u64;
        let po2 = out.rtt_dq[0] as u64
            | (out.rtt_dq[1] as u64) << 16
            | (out.rtt_dqs[0] as u64) << 32
            | (out.rtt_dqs[1] as u64) << 48;
        io.set_output(self.o.po, po);
        io.set_output(self.o.po1, po1);
        io.set_output(self.o.po2, po2);
        self.last_out = Some(*out);
    }
}

impl Drop for Ddr3Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(p) = &self.dump
            && let Err(e) = image::dump(self.dev.memory(), p, self.dev.config().width.dq_bits())
        {
            eprintln!("DDR3 [{}] +DDR3_DUMP {p}: {e}", self.name);
        }
        for (rule, (n, _)) in &self.by_rule {
            println!("DDR3 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_WL_SWEEP.fetch_add(self.wl_sweep, Ordering::SeqCst);
        TOTAL_EVALS.fetch_add(self.evals, Ordering::SeqCst);
        TOTAL_DEV_EVALS.fetch_add(self.dev_evals, Ordering::SeqCst);
        if self.stats {
            println!(
                "DDR3 STATS [{}] foreign evals {} device evals {} violations {}",
                self.name, self.evals, self.dev_evals, self.violations
            );
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            if self.stats {
                println!(
                    "DDR3 STATS total foreign evals {} device evals {}",
                    TOTAL_EVALS.load(Ordering::SeqCst),
                    TOTAL_DEV_EVALS.load(Ordering::SeqCst)
                );
            }
            println!(
                "DDR3 WL-SWEEP-EDGES: {} (tWLS/tWLH inside the DQS delay sweeps of write leveling, not violations)",
                TOTAL_WL_SWEEP.load(Ordering::SeqCst)
            );
            println!(
                "DDR3 VIOLATIONS: {}",
                TOTAL_VIOLATIONS.load(Ordering::SeqCst)
            );
        }
    }
}
