// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD79-5 DDR5 SDRAM device model (crate `ddr5`) as a Carcilator foreign module (docs/design/ddr5.md, D5-1).
//!
//! `tools/ddr5/gen_shell.py` generates, per (width, grade), a component module with the JEDEC pins whose body instantiates
//! `(* carc_foreign = "ddr5_carc::Ddr5Device" *) module ddr5_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every input
//! change; `io.time()` is the simulation time). The inout pins are split by the shell: the core reads the resolved net and drives
//! `po` (values, unknown bits and output enables).
//!
//! * Parameters: `WIDTH` (4/8/16), `DENSITY_GB`, `GRADE` (3200..6400), `BIN` (`A`/`B`/`C` as the character code), `TCK_PS`,
//!   `TIME_UNIT_FS` (the design's time precision in fs, 1000 for `1ps/1ps`), `INIT_DIV` (divides the long initialization waits).
//! * Plusargs: `+DDR5_STRICT` (the first violation is fatal), `+DDR5_QUIET` (count, do not print), `+DDR5_STATS`,
//!   `+DDR5_LOAD=<file>` / `+DDR5_DUMP=<file>` (memory image at time 0 / at the end; `<file>.<instance>` or `%m`),
//!   `+DDR5_ECC_FLIP=<bank>:<row>:<code word>:<count>` (error injection; several specs separated by commas), `+DDR5_ECS_INTERVAL_PS=<ps>` (automatic ECS pace),
//!   `+DDR5_NT_ODT` (decode non-target ODT commands). Parameters `PPR_DIV` (hPPR programming time divisor) and `ECS_CW` (code words per ECS pass).
//! * Every violation is printed as `DDR5 VIOLATION [<instance>] <rule text>`; per-rule counts as `DDR5 RULE-COUNT [<inst>] <rule>: <n>`;
//!   the last instance to finish prints `DDR5 DEVICE-DETECTED: CRC(error) <n>` and `DDR5 VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr5::{Bits, CheckMode, Config, Device, Options, PinsIn, PinsOut, Rule, Violation, Width};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET_CRC: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct InPorts {
    ck_t: usize,
    ck_c: usize,
    cs_n: usize,
    ca: usize,
    reset_n: usize,
    ten: usize,
    dq: usize,
    dqs_t: usize,
    dqs_c: usize,
    dm_n: usize,
    alert_n: usize,
}

/// `po` = { dm_oe[1:0], dm_unk[1:0], dm_val[1:0], dqs_oe[1:0], dqs_c_unk[1:0], dqs_c_val[1:0], dqs_t_unk[1:0], dqs_t_val[1:0],
///          dq_oe[15:0], dq_unk[15:0], dq_val[15:0] }, `po1` = { alert_oe, alert_unk, alert_val }.
struct OutPorts {
    po: usize,
    po1: usize,
}

pub struct Ddr5Device {
    dev: Device,
    /// `+DDR5_DUMP=<file>`: the memory image written when the simulation ends.
    dump: Option<String>,
    name: String,
    i: InPorts,
    o: OutPorts,
    unit_fs: u64,
    tck_ps: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    violations: u64,
    det_crc: u64,
    printed: u64,
    by_rule: std::collections::BTreeMap<String, (u64, u64)>,
    evals: u64,
    finished: bool,
}

fn plane0(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let v = b.val_plane().first().copied().unwrap_or(0) as u32;
    let u = b.unk_plane().first().copied().unwrap_or(0) as u32;
    Bits::new(v, u)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("ddr5: instance {} has no input port `{n}`", init.instance))
}

/// `+DDR5_LOAD=` / `+DDR5_DUMP=` file name: `%m` is replaced by the instance name, otherwise the instance is appended (`<file>.<instance>`).
fn image_path(arg: &str, inst: &str) -> String {
    if arg.contains("%m") { arg.replace("%m", inst) } else { format!("{arg}.{inst}") }
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("ddr5: instance {} has no output port `{n}`", init.instance))
}

impl Foreign for Ddr5Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let width = match init.param_int("WIDTH").unwrap_or(8) {
            4 => Width::X4,
            8 => Width::X8,
            16 => Width::X16,
            w => panic!("ddr5: {inst}: WIDTH {w} (want 4, 8 or 16)"),
        };
        let density = init.param_int("DENSITY_GB").unwrap_or(16) as u32;
        let grade = init.param_int("GRADE").unwrap_or(4800) as u32;
        let bin = init.param_int("BIN").unwrap_or('B' as i64) as u8 as char;
        let mut cfg = Config::new(width, density, grade, bin).unwrap_or_else(|e| panic!("ddr5: {inst}: {e:?}"));
        let tck = init.param_int("TCK_PS").unwrap_or(0);
        if tck != 0 {
            cfg = cfg.with_tck(tck).unwrap_or_else(|e| panic!("ddr5: {inst}: {e:?}"));
        }
        if init.test_plusarg("DDR5_STRICT") {
            cfg.check = CheckMode::Fatal;
        }
        let opt = Options {
            init_div: init.param_int("INIT_DIV").unwrap_or(1).max(1),
            ppr_div: init.param_int("PPR_DIV").unwrap_or(1).max(1),
            ecs_total_cw: init.param_int("ECS_CW").unwrap_or(0).max(0) as u64,
            ecs_interval_ps: init.plusarg("DDR5_ECS_INTERVAL_PS=").and_then(|s| s.parse().ok()).unwrap_or(0),
            nt_odt: init.test_plusarg("DDR5_NT_ODT"),
            ..Options::default()
        };
        let tck_ps = cfg.tck_ps as u64;
        LIVE.fetch_add(1, Ordering::SeqCst);
        let mut dev = Device::with_options(cfg, opt);
        if let Some(a) = init.plusarg("DDR5_LOAD=") {
            let p = image_path(a, &inst);
            ddr5::image::load(&mut dev.mem, &p, width.bits()).unwrap_or_else(|e| panic!("ddr5: {inst}: +DDR5_LOAD {p}: {e}"));
        }
        // +DDR5_ECC_FLIP=<flat bank>:<row>:<code word>:<count>: after the write that completes each of `count` consecutive code words from
        // `code word` of that row, one data bit (the first of the code word's lane) flips in the array: an injected single-bit error (4.35)
        for spec in init.plusarg("DDR5_ECC_FLIP=").unwrap_or("").split(',').filter(|s| !s.is_empty()) {
            let f: Vec<u32> = spec.split(':').map(|x| x.parse().unwrap_or_else(|_| panic!("ddr5: {inst}: +DDR5_ECC_FLIP={spec}"))).collect();
            if f.len() != 4 {
                panic!("ddr5: {inst}: +DDR5_ECC_FLIP=<bank>:<row>:<code word>:<count>, got `{spec}`");
            }
            let (lanes, bpc) = (dev.mem.lanes() as u32, dev.mem.beats_per_cw() as u32);
            let lane_bits = width.bits() / lanes;
            for cw in f[2]..f[2] + f[3] {
                dev.arm_fault(ddr5::Fault { bank: f[0], row: f[1], col: cw / lanes * bpc, bit: cw % lanes * lane_bits });
            }
        }
        let dump = init.plusarg("DDR5_DUMP=").map(|a| image_path(a, &inst));
        Ddr5Device {
            dev,
            dump,
            i: InPorts {
                ck_t: idx_in(init, "ck_t"),
                ck_c: idx_in(init, "ck_c"),
                cs_n: idx_in(init, "cs_n"),
                ca: idx_in(init, "ca"),
                reset_n: idx_in(init, "reset_n"),
                ten: idx_in(init, "ten"),
                dq: idx_in(init, "dq"),
                dqs_t: idx_in(init, "dqs_t"),
                dqs_c: idx_in(init, "dqs_c"),
                dm_n: idx_in(init, "dm_n"),
                alert_n: idx_in(init, "alert_n"),
            },
            o: OutPorts { po: idx_out(init, "po"), po1: idx_out(init, "po1") },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            tck_ps,
            strict: init.test_plusarg("DDR5_STRICT"),
            quiet: init.test_plusarg("DDR5_QUIET"),
            stats: init.test_plusarg("DDR5_STATS"),
            name: inst,
            last_in: None,
            last_out: None,
            violations: 0,
            det_crc: 0,
            printed: 0,
            by_rule: std::collections::BTreeMap::new(),
            evals: 0,
            finished: false,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.evals += 1;
        let i = &self.i;
        let pins = PinsIn {
            ck_t: plane0(io, i.ck_t),
            ck_c: plane0(io, i.ck_c),
            cs_n: plane0(io, i.cs_n),
            ca: plane0(io, i.ca),
            reset_n: plane0(io, i.reset_n),
            ten: plane0(io, i.ten),
            dq: plane0(io, i.dq),
            dqs_t: plane0(io, i.dqs_t),
            dqs_c: plane0(io, i.dqs_c),
            dm_n: plane0(io, i.dm_n),
            alert_n: {
                let b = plane0(io, i.alert_n);
                if b.unk & 1 == 1 { Bits::known(1) } else { b }
            },
        };
        if self.last_in.as_ref() == Some(&pins)
            && let Some(out) = self.last_out
        {
            self.drive(io, &out);
            return;
        }
        self.last_in = Some(pins);
        let t_units = io.time();
        let t_ps = if self.unit_fs == 1000 { t_units } else { (t_units as u128 * self.unit_fs as u128 / 1000) as u64 } as i64;
        let out = self.dev.eval(t_ps, &pins);
        let vs = self.dev.take_violations();
        if !vs.is_empty() {
            self.report(io, &vs);
        }
        self.drive(io, &out);
    }
}

impl Ddr5Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            // the errors the DRAM is SUPPOSED to detect when a test injects them (a write CRC mismatch): counted apart and compared
            // by the gate with the number the testbench injected
            if v.rule == Rule::crc_write {
                self.det_crc += 1;
                continue;
            }
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < PRINT_PER_RULE {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("DDR5 VIOLATION [{}] {}\n", self.name, v));
            }
            if self.strict {
                io.fatal(&format!("DDR5 FATAL [{}] (+DDR5_STRICT) {}", self.name, v));
            }
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let w = |b: Bits, n: u32| (b.val as u64 & ((1 << n) - 1), b.unk as u64 & ((1 << n) - 1));
        let (dqv, dqu) = w(out.dq, 16);
        let (dtv, dtu) = w(out.dqs_t, 2);
        let (dcv, dcu) = w(out.dqs_c, 2);
        let (dmv, dmu) = w(out.dm_n, 2);
        let po = dqv
            | dqu << 16
            | (out.dq_oe as u64 & 0xffff) << 32
            | dtv << 48
            | dtu << 50
            | dcv << 52
            | dcu << 54
            | (out.dqs_oe as u64 & 3) << 56
            | dmv << 58
            | dmu << 60
            | (out.dm_oe as u64 & 3) << 62;
        let (av, au) = w(out.alert_n, 1);
        let po1 = av | au << 1 | (out.alert_oe as u64) << 2 | (out.odt_dq as u64 & 7) << 3 | (out.odt_dqs as u64 & 7) << 6;
        io.set_output(self.o.po, po);
        io.set_output(self.o.po1, po1);
        self.last_out = Some(*out);
    }
}

impl Drop for Ddr5Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(p) = &self.dump
            && let Err(e) = ddr5::image::dump(&self.dev.mem, p, self.dev.config().width.bits())
        {
            eprintln!("DDR5 [{}] +DDR5_DUMP {p}: {e}", self.name);
        }
        for (rule, (n, _)) in &self.by_rule {
            println!("DDR5 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_DET_CRC.fetch_add(self.det_crc, Ordering::SeqCst);
        if self.stats {
            println!("DDR5 STATS [{}] foreign evals {} violations {} (tck {} ps)", self.name, self.evals, self.violations, self.tck_ps);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("DDR5 DEVICE-DETECTED: CRC(error) {}", TOTAL_DET_CRC.load(Ordering::SeqCst));
            println!("DDR5 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
