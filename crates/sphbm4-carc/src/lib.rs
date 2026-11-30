// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD330-4 SPHBM4 quad-channel model (crate `sphbm4`) as a Carcilator foreign module (docs/design/sphbm4.md SD1-SD10).
//!
//! `tools/sphbm4/gen_shell.py` generates a quad-channel module with the JEDEC pin names whose body instantiates
//! `(* carc_foreign = "sphbm4_carc::Sphbm4Quad" *) module sphbm4_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every
//! input change; `io.time()` is the simulation time, the design is `timescale 1fs/1fs`). The bidirectional DQ pins are split by the
//! shell: the core reads the resolved net and drives packed value / unknown / enable outputs.
//!
//! * Parameters: `BIN` (0..4 = Table 89 example bins), `WCK_PERIOD_FS`, `HEIGHT` (4/8/12/16), `DIE_GB` (24/32), `AW_L` (1/2), `QUAD` (0..7),
//!   `INIT_SCALE_PPM` (power-up waits tINIT1 / tINIT3 / tPW_RESET as parts per million of the standard's values, defined here: 1000000 = Table 7),
//!   `RFM` (1: the DEVICE_ID RFM bit, refresh management required), `RAAIMT_CODE` (4 = RAAIMT 64) and `RAAMMT_CODE` (0 = 3 x RAAIMT = 192), `TIME_UNIT_FS` (1: the design is `timescale 1fs/1fs`).
//! * Plusargs: `+SPHBM4_STRICT` (the first violation is fatal), `+SPHBM4_QUIET`, `+SPHBM4_PRINT_PER_RULE=<n>`, `+SPHBM4_STATS`.
//! * Outputs, packed: `po_dq<k>` = DQ lane value `[17:0]`, unknown `[35:18]`, output enable `[53:36]` of local channel k;
//!   `po_m` = { rck_t @0, rck_c @1, rck_oe @2, er[2:0] @3, cattrip @6, wso[3:0] @7 }.
//! * Every violation is printed `SPHBM4 VIOLATION [<instance>] <rule text>`; the last instance to finish prints `SPHBM4 RULE-COUNT` lines,
//!   `SPHBM4 FEC: CE <n> UE <n>` and `SPHBM4 VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use sphbm4::{Bits, CheckMode, Config, Die, Height, Options, PinsIn, PinsOut, Quad, Violation};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_CE: AtomicU64 = AtomicU64::new(0);
static TOTAL_UE: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct InPorts {
    wck_t: usize,
    wck_c: usize,
    reset_n: usize,
    ca: usize,
    dq: [usize; 4],
    wrck: usize,
    wrst_n: usize,
    wsi: usize,
    select_wir: usize,
    capture_wr: usize,
    shift_wr: usize,
    update_wr: usize,
}

struct OutPorts {
    dq: [usize; 4],
    m: usize,
}

/// One quad channel.
pub struct Sphbm4Quad {
    dev: Quad,
    name: String,
    i: InPorts,
    o: OutPorts,
    unit_fs: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    print_per_rule: u64,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    violations: u64,
    printed: u64,
    by_rule: std::collections::BTreeMap<String, (u64, u64)>,
    evals: u64,
    finished: bool,
}

fn plane0(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let v = b.val_plane().first().copied().unwrap_or(0);
    let u = b.unk_plane().first().copied().unwrap_or(0);
    Bits::new(v as u32, u as u32)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("sphbm4: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("sphbm4: instance {} has no output port `{n}`", init.instance))
}

/// The configuration the parameters name.
pub fn config_of(bin: i64, wck_period_fs: i64, height: i64, die_gb: i64, aw_l: i64, quad: i64) -> Result<Config, String> {
    let h = match height {
        4 => Height::H4,
        8 => Height::H8,
        12 => Height::H12,
        16 => Height::H16,
        x => return Err(format!("HEIGHT {x} is not 4, 8, 12 or 16")),
    };
    let d = match die_gb {
        24 => Die::Gb24,
        32 => Die::Gb32,
        x => return Err(format!("DIE_GB {x} is not 24 or 32")),
    };
    if !(0..5).contains(&bin) {
        return Err(format!("BIN {bin} is not 0..4"));
    }
    if wck_period_fs <= 0 || wck_period_fs % 2 != 0 {
        return Err(format!("WCK_PERIOD_FS {wck_period_fs} must be positive and even"));
    }
    if !(1..=2).contains(&aw_l) {
        return Err(format!("AW_L {aw_l} is not 1 or 2"));
    }
    let mut c = Config::at_period(bin as usize, wck_period_fs as u64, h, d);
    c.aw_l = aw_l as u32;
    c.quad = quad as u8;
    Ok(c)
}

impl Foreign for Sphbm4Quad {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let cfg = config_of(
            init.param_int("BIN").unwrap_or(0),
            init.param_int("WCK_PERIOD_FS").unwrap_or(250_000),
            init.param_int("HEIGHT").unwrap_or(8),
            init.param_int("DIE_GB").unwrap_or(32),
            init.param_int("AW_L").unwrap_or(1),
            init.param_int("QUAD").unwrap_or(0),
        )
        .unwrap_or_else(|e| panic!("sphbm4: {inst}: {e}"));
        let mut o = Options::default();
        if init.test_plusarg("SPHBM4_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.rfm = init.param_int("RFM").unwrap_or(1) != 0;
        o.raaimt_code = init.param_int("RAAIMT_CODE").unwrap_or(4).clamp(0, 6) as u8;
        o.raammt_code = init.param_int("RAAMMT_CODE").unwrap_or(0).clamp(0, 7) as u8;
        o.init_scale = init.param_int("INIT_SCALE_PPM").unwrap_or(1_000_000).max(1) as f64 / 1.0e6;
        let dev = Quad::new(&cfg, &o);
        LIVE.fetch_add(1, Ordering::SeqCst);
        Sphbm4Quad {
            dev,
            i: InPorts {
                wck_t: idx_in(init, "wck_t"),
                wck_c: idx_in(init, "wck_c"),
                reset_n: idx_in(init, "reset_n"),
                ca: idx_in(init, "ca"),
                dq: [idx_in(init, "dq0"), idx_in(init, "dq1"), idx_in(init, "dq2"), idx_in(init, "dq3")],
                wrck: idx_in(init, "wrck"),
                wrst_n: idx_in(init, "wrst_n"),
                wsi: idx_in(init, "wsi"),
                select_wir: idx_in(init, "select_wir"),
                capture_wr: idx_in(init, "capture_wr"),
                shift_wr: idx_in(init, "shift_wr"),
                update_wr: idx_in(init, "update_wr"),
            },
            o: OutPorts { dq: [idx_out(init, "po_dq0"), idx_out(init, "po_dq1"), idx_out(init, "po_dq2"), idx_out(init, "po_dq3")], m: idx_out(init, "po_m") },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1).max(1) as u64,
            strict: init.test_plusarg("SPHBM4_STRICT"),
            quiet: init.test_plusarg("SPHBM4_QUIET"),
            stats: init.test_plusarg("SPHBM4_STATS"),
            print_per_rule: init.plusarg("SPHBM4_PRINT_PER_RULE=").and_then(|s| s.trim().parse().ok()).unwrap_or(PRINT_PER_RULE),
            name: inst,
            last_in: None,
            last_out: None,
            violations: 0,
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
            wck_t: plane0(io, i.wck_t),
            wck_c: plane0(io, i.wck_c),
            ca: plane0(io, i.ca),
            dq: [plane0(io, i.dq[0]), plane0(io, i.dq[1]), plane0(io, i.dq[2]), plane0(io, i.dq[3])],
            reset_n: plane0(io, i.reset_n),
            wrck: plane0(io, i.wrck),
            wrst_n: plane0(io, i.wrst_n),
            wsi: plane0(io, i.wsi),
            select_wir: plane0(io, i.select_wir),
            capture_wr: plane0(io, i.capture_wr),
            shift_wr: plane0(io, i.shift_wr),
            update_wr: plane0(io, i.update_wr),
        };
        if self.last_in.as_ref() == Some(&pins)
            && let Some(out) = self.last_out
        {
            self.drive(io, &out);
            return;
        }
        self.last_in = Some(pins);
        let t_fs = io.time() * self.unit_fs;
        let out = self.dev.eval(t_fs, &pins);
        let vs = self.dev.drain_violations();
        if !vs.is_empty() {
            self.report(io, &vs);
        }
        self.drive(io, &out);
    }
}

impl Sphbm4Quad {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("SPHBM4 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict {
            io.fatal(&format!("SPHBM4 FATAL [{}] (+SPHBM4_STRICT) {}", self.name, vs[0]));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let m18 = 0x3FFFFu64;
        for k in 0..4 {
            let v = out.dq[k] as u64 & m18;
            let u = out.dq_unk[k] as u64 & m18;
            let oe = out.dq_oe[k] as u64 & m18;
            io.set_output(self.o.dq[k], v | u << 18 | oe << 36);
        }
        let m = out.rck_t as u64
            | (out.rck_c as u64) << 1
            | (out.rck_oe as u64) << 2
            | ((out.er & 7) as u64) << 3
            | (out.cattrip as u64) << 6
            | ((out.wso & 15) as u64) << 7;
        io.set_output(self.o.m, m);
        self.last_out = Some(*out);
    }
}

impl Drop for Sphbm4Quad {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("SPHBM4 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        let (ce, ue) = self.dev.fec_counts();
        TOTAL_CE.fetch_add(ce, Ordering::SeqCst);
        TOTAL_UE.fetch_add(ue, Ordering::SeqCst);
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        if self.stats {
            println!("SPHBM4 STATS [{}] foreign evals {} model evals {} violations {}", self.name, self.evals, self.dev.evals(), self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("SPHBM4 FEC: CE {} UE {}", TOTAL_CE.load(Ordering::SeqCst), TOTAL_UE.load(Ordering::SeqCst));
            println!("SPHBM4 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
