// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD209B LPDDR1 (mobile DDR) SDRAM component model (crate `lpddr1`) as a Carcilator foreign module (docs/design/lpddr1.md LP1-LP3, LP8).
//!
//! `tools/lpddr1/gen_shell.py` generates, per (width, density, grade, bin), a component module with the JEDEC pins whose body instantiates
//! `(* carc_foreign = "lpddr1_carc::Lpddr1Device" *) module lpddr1_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every
//! input change; `io.time()` is the simulation time). The inout pins are split by the shell: the core reads the resolved net and drives
//! `po_dq` / `po_oe` (value, unknown, output enable).
//!
//! * Parameters: `WIDTH` (16/32), `DENSITY_MB`, `GRADE` (0..4 = LPDDR200..LPDDR400), `BIN` (0 = 3-3-3, 1 = 3-4-4), `ORG_B`, `TCK_PS`, `TIME_UNIT_FS`
//!   (the design's time precision in fs), `INIT_WAIT_PS` (the 200 us power-up wait; 0 = the JESD209B value), `OUT_DELAY_PS` (the shell's read output skew),
//!   `SLOW_SLEW`, `IO_1V2`, `FEATURES` (bit mask of the optional features the part implements, default all: see `FEATURE_BITS`), `SRR_MFR`, `SRR_REV`.
//! * Plusargs: `+LPDDR1_STRICT` (the first violation is fatal), `+LPDDR1_UNINIT=x|zero|<hex pattern>`, `+LPDDR1_QUIET`, `+LPDDR1_STATS`.
//! * Every violation is printed as `LPDDR1 VIOLATION [<instance>] <rule text>`; at the end each rule's count is printed as
//!   `LPDDR1 RULE-COUNT [<instance>] <rule>: <n>` and the last instance prints `LPDDR1 VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use lpddr1::{Bin, Bits, CheckMode, Config, Density, Device, Grade, Options, PinsIn, PinsOut, Uninit, Width, rules::Violation};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

/// Bit i of the `FEATURES` parameter: 0 CL 2, 1 CL 4, 2 BL 16, 3 PASR half/quarter, 4 PASR 1/8-1/16, 5 TCSR, 6 internal TCSR (ignores A4:A3), 7 SRR,
/// 8 TQ, 9 quarter/octant drive strength, 10 three-quarters drive strength, 11 AP(access) check. Default: every bit but 6.
pub const FEATURE_BITS: [&str; 12] = ["cl2", "cl4", "bl16", "pasr", "pasr_fine", "tcsr", "internal_tcsr", "srr", "tq", "ds_small", "ds_34", "ap_access"];
pub const FEATURES_DEFAULT: i64 = 0xfbf;

/// One LPDDR1 component.
pub struct Lpddr1Device {
    dev: Device,
    name: String,
    ports: Ports,
    unit_fs: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    temp: Option<i64>,
    violations: u64,
    printed: u64,
    by_rule: std::collections::BTreeMap<String, (u64, u64)>,
    evals: u64,
    finished: bool,
}

struct Ports {
    ck: usize,
    ck_n: usize,
    cke: usize,
    cs_n: usize,
    ras_n: usize,
    cas_n: usize,
    we_n: usize,
    ba: usize,
    a: usize,
    dq: usize,
    dqs: usize,
    dm: usize,
    temp_c: usize,
    po_dq: usize,
    po_oe: usize,
}

fn plane0(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let v = b.val_plane().first().copied().unwrap_or(0) as u32;
    let u = b.unk_plane().first().copied().unwrap_or(0) as u32;
    Bits::new(v, u)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("lpddr1: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("lpddr1: instance {} has no output port `{n}`", init.instance))
}

/// The configuration of one component from the foreign parameters (shared with `lpddr1_params`).
pub fn config_from(get: &dyn Fn(&str) -> Option<i64>, inst: &str) -> Config {
    let p = |n: &str, d: i64| get(n).unwrap_or(d);
    let width = match p("WIDTH", 32) {
        16 => Width::X16,
        32 => Width::X32,
        w => panic!("lpddr1: {inst}: WIDTH must be 16 or 32, got {w}"),
    };
    let dens = Density::from_mbit(p("DENSITY_MB", 512) as u32).unwrap_or_else(|| panic!("lpddr1: {inst}: bad DENSITY_MB"));
    let grade = *Grade::ALL.get(p("GRADE", 4) as usize).unwrap_or_else(|| panic!("lpddr1: {inst}: GRADE is 0..4"));
    let f = p("FEATURES", FEATURES_DEFAULT);
    let on = |b: u32| f >> b & 1 == 1;
    let o = Options {
        bin: if p("BIN", 0) != 0 { Bin::B344 } else { Bin::B333 },
        org_b: p("ORG_B", 0) != 0,
        slow_slew: p("SLOW_SLEW", 0) != 0,
        io_1v2: p("IO_1V2", 0) != 0,
        init_wait_ps: match p("INIT_WAIT_PS", 0) {
            0 => 200_000_000,
            n => n as u64,
        },
        opt_cl2: on(0),
        opt_cl4: on(1),
        opt_bl16: on(2),
        opt_pasr: on(3),
        opt_pasr_fine: on(4),
        opt_tcsr: on(5),
        internal_tcsr: on(6),
        opt_srr: on(7),
        opt_tq: on(8),
        opt_ds_small: on(9),
        opt_ds_34: on(10),
        ap_access_check: on(11),
        srr_manufacturer: p("SRR_MFR", 0) as u8,
        srr_revision: p("SRR_REV", 0) as u8,
        out_delay_ps: p("OUT_DELAY_PS", 0) as u32,
        ..Options::default()
    };
    Config::with_options(width, dens, grade.name(), p("TCK_PS", grade.nominal_tck_ps()) as u32, o).unwrap_or_else(|e| panic!("lpddr1: {inst}: {e}"))
}

impl Foreign for Lpddr1Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let mut cfg = config_from(&|n| init.param_int(n), &inst);
        if init.test_plusarg("LPDDR1_STRICT") {
            cfg.options.check = CheckMode::Strict;
        }
        if let Some(u) = init.plusarg("LPDDR1_UNINIT=") {
            cfg.options.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(
                    u32::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("lpddr1: {inst}: +LPDDR1_UNINIT=x|zero|<hex>, got `{u}`")),
                ),
            };
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        let ports = Ports {
            ck: idx_in(init, "ck"),
            ck_n: idx_in(init, "ck_n"),
            cke: idx_in(init, "cke"),
            cs_n: idx_in(init, "cs_n"),
            ras_n: idx_in(init, "ras_n"),
            cas_n: idx_in(init, "cas_n"),
            we_n: idx_in(init, "we_n"),
            ba: idx_in(init, "ba"),
            a: idx_in(init, "a"),
            dq: idx_in(init, "dq"),
            dqs: idx_in(init, "dqs"),
            dm: idx_in(init, "dm"),
            temp_c: idx_in(init, "temp_c"),
            po_dq: idx_out(init, "po_dq"),
            po_oe: idx_out(init, "po_oe"),
        };
        Lpddr1Device {
            dev: Device::new(cfg),
            ports,
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            strict: init.test_plusarg("LPDDR1_STRICT"),
            quiet: init.test_plusarg("LPDDR1_QUIET"),
            stats: init.test_plusarg("LPDDR1_STATS"),
            name: inst,
            last_in: None,
            last_out: None,
            temp: None,
            violations: 0,
            printed: 0,
            by_rule: std::collections::BTreeMap::new(),
            evals: 0,
            finished: false,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.evals += 1;
        let p = &self.ports;
        let pins = PinsIn {
            ck: plane0(io, p.ck),
            ck_n: plane0(io, p.ck_n),
            cke: plane0(io, p.cke),
            cs_n: plane0(io, p.cs_n),
            ras_n: plane0(io, p.ras_n),
            cas_n: plane0(io, p.cas_n),
            we_n: plane0(io, p.we_n),
            ba: plane0(io, p.ba),
            a: plane0(io, p.a),
            dq: plane0(io, p.dq),
            dqs: plane0(io, p.dqs),
            dm: plane0(io, p.dm),
        };
        // simulation-control input: the case temperature in degrees C (255 = not controlled)
        let tin = io.input(p.temp_c);
        let tv = tin.val_plane().first().copied().unwrap_or(255) as i64;
        let tunk = tin.unk_plane().first().copied().unwrap_or(0);
        if tunk == 0 && tv != 255 && self.temp != Some(tv) {
            self.temp = Some(tv);
            self.dev.set_temperature_c(tv as i32);
        }
        if self.last_in.as_ref() == Some(&pins)
            && let Some(out) = self.last_out
        {
            self.drive(io, &out);
            return;
        }
        self.last_in = Some(pins);
        let t_units = io.time();
        let t_ps = if self.unit_fs == 1000 { t_units } else { (t_units as u128 * self.unit_fs as u128 / 1000) as u64 };
        let out = self.dev.eval(t_ps, &pins);
        let vs = self.dev.take_violations();
        if !vs.is_empty() {
            self.report(io, &vs);
        }
        self.drive(io, &out);
    }
}

impl Lpddr1Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < PRINT_PER_RULE {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("LPDDR1 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
        {
            io.fatal(&format!("LPDDR1 FATAL [{}] (+LPDDR1_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let po_dq = out.dq.val as u64 | (out.dq.unk as u64) << 32;
        let po_oe = out.dq_oe as u64
            | (out.dqs.val as u64 & 0xf) << 32
            | (out.dqs.unk as u64 & 0xf) << 36
            | (out.dqs_oe as u64 & 0xf) << 40
            | (out.tq.val as u64 & 1) << 44
            | (out.tq.unk as u64 & 1) << 45;
        io.set_output(self.ports.po_dq, po_dq);
        io.set_output(self.ports.po_oe, po_oe);
        self.last_out = Some(*out);
    }
}

impl Drop for Lpddr1Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("LPDDR1 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        if self.stats {
            println!("LPDDR1 STATS [{}] foreign evals {} violations {}", self.name, self.evals, self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("LPDDR1 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
