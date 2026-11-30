// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD232A.01 GDDR5X SGRAM device model (crate `gddr5x`) as a Carcilator foreign module (docs/design/gddr5x.md GD1-GD8).
//!
//! `tools/gddr5x/gen_shell.py` generates the component module (`gddr5x_comp`) with the JEDEC pins; its body instantiates
//! `(* carc_foreign = "gddr5x_carc::Gddr5xDevice" *) module gddr5x_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every input change;
//! `io.time()` is the simulation time). The inout pins are split by the shell: the core reads the resolved nets and drives the output ports
//! `o_dq_val`, `o_dq_unk`, `o_dq_oe` (32 bits each), `o_dbi` and `o_edc` = `{ oe[3:0], unk[3:0], val[3:0] }` (val in bits 3:0).
//!
//! * Parameters: `WIDTH` (32 / 16), `MF` (0 / 1), `DENS_IDX` (0..4 = 4, 6, 8, 12, 16 Gb), `GRADE_IDX` (0..4 = Q10..Q14, defined here), `TCK_PS`,
//!   `TIME_UNIT_FS`, `FAST_INIT_PS` (shortened power-up waits for simulation, 0 = the JESD232A.01 200 us), `REQUIRE_TRAINING`.
//! * Plusargs: `+GDDR5X_STRICT` (the first violation is fatal), `+GDDR5X_QUIET`, `+GDDR5X_UNINIT=x|zero|<hex>`.
//! * Violations print as `GDDR5X VIOLATION [<instance>] <text>`; per rule counts as `GDDR5X RULE-COUNT [<instance>] <rule>: n`; the last instance
//!   prints `GDDR5X VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use gddr5x::{Bits, CheckMode, Config, Density, Device, PinsIn, PinsOut, Uninit, Width};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

/// Input port indices of the core, in the order of `PinsIn`.
struct InPorts {
    ck_t: usize,
    ck_c: usize,
    wck01_t: usize,
    wck01_c: usize,
    wck23_t: usize,
    wck23_c: usize,
    wck01_q: usize,
    wck23_q: usize,
    cke_n: usize,
    ras_n: usize,
    cas_n: usize,
    we_n: usize,
    ad: usize,
    abi_n: usize,
    reset_n: usize,
    mf: usize,
    edc_strap: usize,
    dq: usize,
    dbi_n: usize,
}

struct OutPorts {
    dq_val: usize,
    dq_unk: usize,
    dq_oe: usize,
    dbi: usize,
    edc: usize,
}

pub struct Gddr5xDevice {
    dev: Device,
    name: String,
    i: InPorts,
    o: OutPorts,
    unit_fs: u64,
    strict: bool,
    quiet: bool,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    violations: u64,
    printed: u64,
    by_rule: std::collections::BTreeMap<String, (u64, u64)>,
    finished: bool,
}

fn plane0(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let v = b.val_plane().first().copied().unwrap_or(0) as u32;
    let u = b.unk_plane().first().copied().unwrap_or(0) as u32;
    Bits::new(v, u)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("gddr5x: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("gddr5x: instance {} has no output port `{n}`", init.instance))
}

impl Foreign for Gddr5xDevice {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let width = match init.param_int("WIDTH").unwrap_or(32) {
            32 => Width::X32,
            16 => Width::X16,
            w => panic!("gddr5x: {inst}: WIDTH {w} (want 32 or 16)"),
        };
        let mf = init.param_int("MF").unwrap_or(0) != 0;
        let dens = init.param_int("DENS_IDX").unwrap_or(3);
        let density = *Density::ALL.get(dens as usize).unwrap_or_else(|| panic!("gddr5x: {inst}: DENS_IDX {dens} (want 0..4)"));
        let grade = init.param_int("GRADE_IDX").unwrap_or(2) as usize;
        assert!(grade < gddr5x::generated::GRADES.len(), "gddr5x: {inst}: GRADE_IDX {grade} (want 0..4)");
        let mut cfg = Config::new(width, mf, density, grade);
        cfg.tck_ps = init.param_int("TCK_PS").unwrap_or(cfg.tck_ps).max(1);
        if init.test_plusarg("GDDR5X_STRICT") {
            cfg.opts.check = CheckMode::Strict;
        }
        let fast = init.param_int("FAST_INIT_PS").unwrap_or(0).max(0) as u64;
        if fast != 0 {
            cfg.opts.fast_init_ps = Some(fast);
        }
        cfg.opts.require_training = init.param_int("REQUIRE_TRAINING").unwrap_or(1) != 0;
        if let Some(u) = init.plusarg("GDDR5X_UNINIT=") {
            cfg.opts.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(
                    u8::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("gddr5x: {inst}: +GDDR5X_UNINIT=x|zero|<hex>, got `{u}`")),
                ),
            };
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Gddr5xDevice {
            dev: Device::new(cfg),
            i: InPorts {
                ck_t: idx_in(init, "ck_t"),
                ck_c: idx_in(init, "ck_c"),
                wck01_t: idx_in(init, "wck01_t"),
                wck01_c: idx_in(init, "wck01_c"),
                wck23_t: idx_in(init, "wck23_t"),
                wck23_c: idx_in(init, "wck23_c"),
                wck01_q: idx_in(init, "wck01_q"),
                wck23_q: idx_in(init, "wck23_q"),
                cke_n: idx_in(init, "cke_n"),
                ras_n: idx_in(init, "ras_n"),
                cas_n: idx_in(init, "cas_n"),
                we_n: idx_in(init, "we_n"),
                ad: idx_in(init, "ad"),
                abi_n: idx_in(init, "abi_n"),
                reset_n: idx_in(init, "reset_n"),
                mf: idx_in(init, "mf"),
                edc_strap: idx_in(init, "edc_strap"),
                dq: idx_in(init, "dq"),
                dbi_n: idx_in(init, "dbi_n"),
            },
            o: OutPorts {
                dq_val: idx_out(init, "o_dq_val"),
                dq_unk: idx_out(init, "o_dq_unk"),
                dq_oe: idx_out(init, "o_dq_oe"),
                dbi: idx_out(init, "o_dbi"),
                edc: idx_out(init, "o_edc"),
            },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            strict: init.test_plusarg("GDDR5X_STRICT"),
            quiet: init.test_plusarg("GDDR5X_QUIET"),
            last_in: None,
            last_out: None,
            violations: 0,
            printed: 0,
            by_rule: std::collections::BTreeMap::new(),
            finished: false,
            name: inst,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let i = &self.i;
        let pins = PinsIn {
            ck_t: plane0(io, i.ck_t),
            ck_c: plane0(io, i.ck_c),
            wck01_t: plane0(io, i.wck01_t),
            wck01_c: plane0(io, i.wck01_c),
            wck23_t: plane0(io, i.wck23_t),
            wck23_c: plane0(io, i.wck23_c),
            wck01_q: plane0(io, i.wck01_q),
            wck23_q: plane0(io, i.wck23_q),
            cke_n: plane0(io, i.cke_n),
            ras_n: plane0(io, i.ras_n),
            cas_n: plane0(io, i.cas_n),
            we_n: plane0(io, i.we_n),
            ad: plane0(io, i.ad),
            abi_n: plane0(io, i.abi_n),
            reset_n: plane0(io, i.reset_n),
            mf: plane0(io, i.mf),
            edc_strap: plane0(io, i.edc_strap),
            dq: plane0(io, i.dq),
            dbi_n: plane0(io, i.dbi_n),
        };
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

impl Gddr5xDevice {
    fn report(&mut self, io: &mut Io<'_>, vs: &[gddr5x::Violation]) {
        for v in vs {
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < PRINT_PER_RULE {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("GDDR5X VIOLATION [{}] {}\n", self.name, v));
            }
            if self.strict {
                io.fatal(&format!("GDDR5X FATAL [{}] (+GDDR5X_STRICT) {}", self.name, v));
            }
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        io.set_output(self.o.dq_val, out.dq.val as u64);
        io.set_output(self.o.dq_unk, out.dq.unk as u64);
        io.set_output(self.o.dq_oe, out.dq_oe as u64);
        let pack = |b: Bits, oe: u32| (b.val as u64 & 0xF) | (b.unk as u64 & 0xF) << 4 | (oe as u64 & 0xF) << 8;
        io.set_output(self.o.dbi, pack(out.dbi_n, out.dbi_oe));
        io.set_output(self.o.edc, pack(out.edc, out.edc_oe));
        self.last_out = Some(*out);
    }
}

impl Drop for Gddr5xDevice {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("GDDR5X RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("GDDR5X VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
