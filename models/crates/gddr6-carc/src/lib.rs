// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD250D GDDR6 SGRAM device model (crate `gddr6`) as a Carcilator foreign module (docs/design/gddr6.md G1-G3).
//!
//! `tools/gddr6/gen_shell.py` generates the component module (`gddr6_comp`) with the JEDEC pins; its body instantiates
//! `(* carc_foreign = "gddr6_carc::Gddr6Device" *) module gddr6_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every input change;
//! `io.time()` is the simulation time). The inout pins are split by the shell: the core reads the resolved net and drives the packed output ports
//! `a_po` / `b_po` = { edc_oe[1:0], edc_unk[1:0], edc_val[1:0], dbi_oe[1:0], dbi_unk[1:0], dbi_val[1:0], dq_oe[15:0], dq_unk[15:0], dq_val[15:0] }
//! (dq_val in bits 15:0).
//!
//! * Parameters: `DENSITY_GB` (8/12/16/24/32), `GRADE` (G12..G20, defined here), `TCK_PS`, `TIME_UNIT_FS`, `FAST_INIT1_PS` / `FAST_INIT2_PS`
//!   (shortened power-up waits for simulation, 0 = the JESD250D 200 us / 1 ms), `WCK2DQI_PS` (WCK crossing to DQ sample point), `WCK2CKPIN_PS`.
//! * Plusargs: `+GDDR6_STRICT` (the first violation is fatal), `+GDDR6_QUIET`, `+GDDR6_UNINIT=x|zero|<hex>`.
//! * Violations print as `GDDR6 VIOLATION [<instance>] <text>`; per rule counts as `GDDR6 RULE-COUNT [<instance>] <rule>: n`; the last instance
//!   prints `GDDR6 VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use gddr6::{Bits, CheckMode, Config, Density, Device, Options, PinsIn, PinsOut, Uninit};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct ChPorts {
    cke_n: usize,
    cabi_n: usize,
    ca: usize,
    wck_t: usize,
    wck_c: usize,
    wck90_t: usize,
    wck90_c: usize,
    dq: usize,
    dbi_n: usize,
    edc: usize,
    po: usize,
}

pub struct Gddr6Device {
    dev: Device,
    name: String,
    ck_t: usize,
    ck_c: usize,
    reset_n: usize,
    ch: [ChPorts; 2],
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
    init.input_index(n).unwrap_or_else(|| panic!("gddr6: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("gddr6: instance {} has no output port `{n}`", init.instance))
}

fn ch_ports(init: &Init<'_>, p: &str) -> ChPorts {
    ChPorts {
        cke_n: idx_in(init, &format!("{p}_cke_n")),
        cabi_n: idx_in(init, &format!("{p}_cabi_n")),
        ca: idx_in(init, &format!("{p}_ca")),
        wck_t: idx_in(init, &format!("{p}_wck_t")),
        wck_c: idx_in(init, &format!("{p}_wck_c")),
        wck90_t: idx_in(init, &format!("{p}_wck90_t")),
        wck90_c: idx_in(init, &format!("{p}_wck90_c")),
        dq: idx_in(init, &format!("{p}_dq")),
        dbi_n: idx_in(init, &format!("{p}_dbi_n")),
        edc: idx_in(init, &format!("{p}_edc")),
        po: idx_out(init, &format!("{p}_po")),
    }
}

impl Foreign for Gddr6Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let density = match init.param_int("DENSITY_GB").unwrap_or(16) {
            8 => Density::Gb8,
            12 => Density::Gb12,
            16 => Density::Gb16,
            24 => Density::Gb24,
            32 => Density::Gb32,
            d => panic!("gddr6: {inst}: DENSITY_GB {d} (want 8, 12, 16, 24 or 32)"),
        };
        let grade = init.param_str("GRADE").unwrap_or("G16").to_string();
        let tck_ps = init.param_int("TCK_PS").unwrap_or(496) as u32;
        let mut o = Options::default();
        if init.test_plusarg("GDDR6_STRICT") {
            o.check = CheckMode::Strict;
        }
        let (i1, i2) = (init.param_int("FAST_INIT1_PS").unwrap_or(0).max(0) as u64, init.param_int("FAST_INIT2_PS").unwrap_or(0).max(0) as u64);
        if i1 != 0 && i2 != 0 {
            o = o.fast_init(i1, i2);
        }
        o.wck2dqi_ps = init.param_int("WCK2DQI_PS").unwrap_or(0) as i32;
        o.wck2ckpin_ps = init.param_int("WCK2CKPIN_PS").unwrap_or(0) as i32;
        if let Some(u) = init.plusarg("GDDR6_UNINIT=") {
            o.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(
                    u16::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("gddr6: {inst}: +GDDR6_UNINIT=x|zero|<hex>, got `{u}`")),
                ),
            };
        }
        let cfg = Config::with_options(density, &grade, Some(tck_ps), o).unwrap_or_else(|e| panic!("gddr6: {inst}: {e}"));
        LIVE.fetch_add(1, Ordering::SeqCst);
        Gddr6Device {
            dev: Device::new(cfg),
            ck_t: idx_in(init, "ck_t"),
            ck_c: idx_in(init, "ck_c"),
            reset_n: idx_in(init, "reset_n"),
            ch: [ch_ports(init, "a"), ch_ports(init, "b")],
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            strict: init.test_plusarg("GDDR6_STRICT"),
            quiet: init.test_plusarg("GDDR6_QUIET"),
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
        let mut pins = PinsIn { ck_t: plane0(io, self.ck_t), ck_c: plane0(io, self.ck_c), reset_n: plane0(io, self.reset_n), ..PinsIn::default() };
        for c in 0..2 {
            let p = &self.ch[c];
            pins.ch[c] = gddr6::ChIn {
                cke_n: plane0(io, p.cke_n),
                cabi_n: plane0(io, p.cabi_n),
                ca: plane0(io, p.ca),
                wck_t: plane0(io, p.wck_t),
                wck_c: plane0(io, p.wck_c),
                wck90_t: plane0(io, p.wck90_t),
                wck90_c: plane0(io, p.wck90_c),
                dq: plane0(io, p.dq),
                dbi_n: plane0(io, p.dbi_n),
                edc: plane0(io, p.edc),
            };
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

impl Gddr6Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[gddr6::Violation]) {
        for v in vs {
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < PRINT_PER_RULE {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("GDDR6 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
        {
            io.fatal(&format!("GDDR6 FATAL [{}] (+GDDR6_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        for c in 0..2 {
            let o = &out.ch[c];
            let w = |b: Bits, n: u32| (b.val as u64 & ((1 << n) - 1), b.unk as u64 & ((1 << n) - 1));
            let (dqv, dqu) = w(o.dq, 16);
            let (dbv, dbu) = w(o.dbi_n, 2);
            let (edv, edu) = w(o.edc, 2);
            let po = dqv
                | dqu << 16
                | (o.dq_oe as u64 & 0xffff) << 32
                | dbv << 48
                | dbu << 50
                | (o.dbi_oe as u64 & 3) << 52
                | edv << 54
                | edu << 56
                | (o.edc_oe as u64 & 3) << 58;
            io.set_output(self.ch[c].po, po);
        }
        self.last_out = Some(*out);
    }
}

impl Drop for Gddr6Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("GDDR6 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("GDDR6 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
