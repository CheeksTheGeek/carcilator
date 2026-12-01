// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD209-5C LPDDR5 / LPDDR5X SDRAM device model (crate `lpddr5`) as a Carcilator foreign module (docs/design/lpddr5.md).
//!
//! `tools/lpddr5/gen_shell.py` generates, per (width, density, kind, grade), a component module with the JEDEC pins whose body instantiates
//! `(* carc_foreign = "lpddr5_carc::Lpddr5Device" *) module lpddr5_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every
//! input change; `io.time()` is the simulation time). The inout pins are split by the shell: the core reads the resolved net and drives
//! `po` (packed value / unknown / output enable planes).
//!
//! Parameters: `WIDTH` (8 / 16), `DENSITY_GB`, `KIND` (0 LPDDR5, 1 LPDDR5X), `GRADE_MBPS` (5500 / 6400 / 7500 / 8533), `TCK_PS` (the slowest clock
//! of the run), `TIME_UNIT_FS`, `INIT_DIV` (divides the long initialization waits tINIT1 / tINIT3 / tINIT5 / deep sleep: simulation only),
//! `RFM_IMT` / `RFM_MULT` (MR27: RAAIMT and RAAMULT code; 0 = no RFM required).
//! Plusargs: `+LPDDR5_STRICT`, `+LPDDR5_QUIET`, `+LPDDR5_UNINIT=x|zero|<hex>`, `+LPDDR5_STATS`, `+LPDDR5_TRACE=<from_ps>,<to_ps>`.
//! Every violation is printed as `LPDDR5 VIOLATION [<instance>] LPDDR5 <rule> violated at ...`; the last instance prints `LPDDR5 VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use lpddr5::{Bits, CheckMode, Config, Device, Kind, Options, PinsIn, PinsOut, Uninit, Violation, Width};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_SBE: AtomicU64 = AtomicU64::new(0);
static TOTAL_DBE: AtomicU64 = AtomicU64::new(0);
static TOTAL_EVALS: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct InPorts {
    ck_t: usize,
    ck_c: usize,
    cs: usize,
    ca: usize,
    reset_n: usize,
    wck_t: usize,
    wck_c: usize,
    dq: usize,
    rdqs_t: usize,
    rdqs_c: usize,
    dmi: usize,
}

/// `po` = { rdqs_c_oe[1:0], rdqs_t_oe[1:0], rdqs_c[1:0], rdqs_t[1:0], dmi_oe[1:0], dmi_unk[1:0], dmi_val[1:0], dq_oe[15:0], dq_unk[15:0], dq_val[15:0] }
/// with dq_val in bits 15:0 (62 bits).
struct OutPorts {
    po: usize,
    /// {odt_cs[1:0], odt_dq_nt, odt_dq[1:0]} (test side output).
    po2: usize,
}

pub struct Lpddr5Device {
    dev: Device,
    name: String,
    i: InPorts,
    o: OutPorts,
    unit_fs: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    trace: Option<(u64, u64)>,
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
    let v = b.val_plane().first().copied().unwrap_or(0) as u32;
    let u = b.unk_plane().first().copied().unwrap_or(0) as u32;
    Bits::new(v, u)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("lpddr5: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("lpddr5: instance {} has no output port `{n}`", init.instance))
}

impl Foreign for Lpddr5Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let width = match init.param_int("WIDTH").unwrap_or(16) {
            8 => Width::X8,
            16 => Width::X16,
            w => panic!("lpddr5: {inst}: WIDTH {w} (want 8 or 16)"),
        };
        let kind = if init.param_int("KIND").unwrap_or(0) == 1 { Kind::L5X } else { Kind::L5 };
        let density = init.param_int("DENSITY_GB").unwrap_or(16) as u32;
        let grade = init.param_int("GRADE_MBPS").unwrap_or(6400) as u32;
        let tck_ps = init.param_int("TCK_PS").unwrap_or(1250) as u64;
        let mut o = Options::default();
        if init.test_plusarg("LPDDR5_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.init_div = init.param_int("INIT_DIV").unwrap_or(1).max(1) as u64;
        o.optional_functions = init.param_int("OPT_FUNCS").unwrap_or(0) as u8 & 0x8f;
        o.wck_always_on_support = init.param_int("WCK_AON").unwrap_or(0) != 0;
        // the E2E clock is a real clock: a gap between CK edges is a clock stop, checked against tSRECK / tCSLCK / tCKCSH / tCKSSR
        o.clock_stop = !init.test_plusarg("LPDDR5_NO_CLOCK_STOP");
        let imt = init.param_int("RFM_IMT").unwrap_or(0);
        if imt > 0 {
            o.rfm = Some((imt as u32, init.param_int("RFM_MULT").unwrap_or(0) as u32));
        }
        if let Some(u) = init.plusarg("LPDDR5_UNINIT=") {
            o.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(u16::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("lpddr5: {inst}: +LPDDR5_UNINIT=x|zero|<hex>, got `{u}`"))),
            };
        }
        let cfg = Config::new(kind, width, density, tck_ps, grade).unwrap_or_else(|e| panic!("lpddr5: {inst}: {e:?}")).with_options(o);
        let mut dev = Device::new(cfg);
        let trace = init.plusarg("LPDDR5_TRACE=").map(|s| {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(a)), Some(Ok(b))) => (a, b),
                _ => panic!("lpddr5: {inst}: +LPDDR5_TRACE=<from_ps>,<to_ps>, got `{s}`"),
            }
        });
        if trace.is_some() {
            dev.enable_trace();
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Lpddr5Device {
            dev,
            i: InPorts {
                ck_t: idx_in(init, "ck_t"),
                ck_c: idx_in(init, "ck_c"),
                cs: idx_in(init, "cs"),
                ca: idx_in(init, "ca"),
                reset_n: idx_in(init, "reset_n"),
                wck_t: idx_in(init, "wck_t"),
                wck_c: idx_in(init, "wck_c"),
                dq: idx_in(init, "dq"),
                rdqs_t: idx_in(init, "rdqs_t"),
                rdqs_c: idx_in(init, "rdqs_c"),
                dmi: idx_in(init, "dmi"),
            },
            o: OutPorts { po: idx_out(init, "po"), po2: idx_out(init, "po2") },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            strict: init.test_plusarg("LPDDR5_STRICT"),
            quiet: init.test_plusarg("LPDDR5_QUIET"),
            stats: init.test_plusarg("LPDDR5_STATS"),
            trace,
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
            ck_t: plane0(io, i.ck_t),
            ck_c: plane0(io, i.ck_c),
            cs: plane0(io, i.cs),
            ca: plane0(io, i.ca),
            reset_n: plane0(io, i.reset_n),
            wck_t: plane0(io, i.wck_t),
            wck_c: plane0(io, i.wck_c),
            dq: plane0(io, i.dq),
            rdqs_t: plane0(io, i.rdqs_t),
            rdqs_c: plane0(io, i.rdqs_c),
            dmi: plane0(io, i.dmi),
        };
        if self.last_in.as_ref() == Some(&pins)
            && let Some(out) = self.last_out
        {
            // identical inputs (the shell's own output reflected on the net): same outputs; every output must be set on every evaluation
            self.drive(io, &out);
            return;
        }
        self.last_in = Some(pins);
        let t_units = io.time();
        let t_ps = if self.unit_fs == 1000 { t_units } else { (t_units as u128 * self.unit_fs as u128 / 1000) as u64 };
        let out = self.dev.eval(t_ps, &pins);
        if let Some((from, to)) = self.trace {
            for l in self.dev.take_trace() {
                if t_ps >= from && t_ps <= to {
                    io.print(&format!("LPDDR5 TRACE [{}] {}\n", self.name, l));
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

impl Lpddr5Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < PRINT_PER_RULE {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("LPDDR5 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
        {
            io.fatal(&format!("LPDDR5 FATAL [{}] (+LPDDR5_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let w = |b: Bits, n: u32| (b.val as u64 & ((1 << n) - 1), b.unk as u64 & ((1 << n) - 1));
        let (dqv, dqu) = w(out.dq, 16);
        let (dmv, dmu) = w(out.dmi, 2);
        let (rtv, _) = w(out.rdqs_t, 2);
        let (rcv, _) = w(out.rdqs_c, 2);
        let po = dqv
            | dqu << 16
            | (out.dq_oe as u64 & 0xffff) << 32
            | dmv << 48
            | dmu << 50
            | (out.dmi_oe as u64 & 3) << 52
            | rtv << 54
            | rcv << 56
            | (out.rdqs_t_oe as u64 & 3) << 58
            | (out.rdqs_c_oe as u64 & 3) << 60;
        io.set_output(self.o.po, po);
        let st = |s: lpddr5::OdtState| match s {
            lpddr5::OdtState::HiZ => 0u64,
            lpddr5::OdtState::TurningOn => 1,
            lpddr5::OdtState::On => 2,
            lpddr5::OdtState::TurningOff => 3,
        };
        io.set_output(self.o.po2, st(out.odt_dq) | (out.odt_dq_nt as u64) << 2 | st(out.odt_cs) << 3);
        self.last_out = Some(*out);
    }
}

impl Drop for Lpddr5Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("LPDDR5 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        let (sbe, dbe) = self.dev.ecc_errors();
        TOTAL_SBE.fetch_add(sbe as u64, Ordering::SeqCst);
        TOTAL_DBE.fetch_add(dbe as u64, Ordering::SeqCst);
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_EVALS.fetch_add(self.evals, Ordering::SeqCst);
        if self.stats {
            println!("LPDDR5 STATS [{}] foreign evals {} violations {}", self.name, self.evals, self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("LPDDR5 DEVICE-DETECTED: ECC-SBE {} ECC-DBE {}", TOTAL_SBE.load(Ordering::SeqCst), TOTAL_DBE.load(Ordering::SeqCst));
            println!("LPDDR5 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
