// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JEDEC 3.11.5.8 R16.01 GDDR4 SGRAM device model (crate `gddr4`) as a Carcilator foreign module (docs/design/gddr4.md GD1-GD4).
//!
//! `tools/gddr4/gen_shell.py` generates, per (density, page, speed bin), a component module with exactly the JEDEC pins whose body
//! instantiates `(* carc_foreign = "gddr4_carc::Gddr4Device" *) module gddr4_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on
//! every input change; `io.time()` is the simulation time). The inout pins are split by the shell (GD4): the core reads the resolved net and
//! drives `*_o` + `*_oe`.
//!
//! * Parameters: `BIN` (speed bin, e.g. `GDDR4-3200`), `TCK_PS`, `DENSITY_MB` (256 / 512 / 1024), `PAGE_KB` (2 / 4), `TIME_UNIT_FS` (the design's
//!   time precision in fs: 1000 for a `1ps/1ps` design; checked against the clock), `FAST_RESET_PS` / `FAST_CKE_PS` (shortened power-up waits for
//!   simulation, 0 = the standard's 200 us), `VENDOR` / `REV` (vendor ID, Table 28), `TAC_OFF_PS`, `POWER_UP_DQTERM`, `TFAW` (0 / 1).
//! * Plusargs: `+GDDR4_STRICT` (the first violation is fatal), `+GDDR4_FAST_INIT=<reset_ps>,<cke_ps>`, `+GDDR4_UNINIT=x|zero|<hex pattern>`,
//!   `+GDDR4_LOAD=<file>` / `+GDDR4_DUMP=<file>` (memory image at time 0 / at the end; the instance name is appended as `<file>.<instance>`, or
//!   substituted for `%m`), `+GDDR4_STATS`, `+GDDR4_QUIET`, `+GDDR4_TRACE=<from_ps>,<to_ps>`, `+GDDR4_PRINT_PER_RULE=<n>`.
//! * Every violation is printed as `GDDR4 VIOLATION [<instance>] <RULE> violated at <t> ps: ...`; the last instance to finish prints
//!   `GDDR4 VIOLATIONS: <total>` (and `GDDR4 RULE-COUNT [<instance>] <RULE>: <n>` per rule and instance).

pub mod image;

use carcilator_rt::foreign::{Foreign, Init, Io};
use gddr4::{Bits, CheckMode, Config, Density, Device, Options, Page, PinsIn, PinsOut, Uninit, rules::Violation};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_EVALS: AtomicU64 = AtomicU64::new(0);
static TOTAL_DEV_EVALS: AtomicU64 = AtomicU64::new(0);

/// Most violations printed per instance (all are counted), and per rule.
const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct InPorts {
    ck: usize,
    ck_n: usize,
    cke_n: usize,
    cs_n: usize,
    ras_n: usize,
    cas_n: usize,
    we_n: usize,
    rfm: usize,
    a: usize,
    dq: usize,
    dm: usize,
    wdqs: usize,
    rdqs: usize,
    reset: usize,
    mf: usize,
    sen: usize,
}

/// The outputs are packed into three ports (every output of a foreign module costs an allocation per evaluation):
/// `po0` = { dq_unk[31:0], dq_val[31:0] },
/// `po1` = { sout_oe, sout_unk, sout_val, perr_oe, perr_unk, perr_val, rdqs_oe[3:0], rdqs_unk[3:0], rdqs_val[3:0], dm_oe[3:0], dm_unk[3:0],
///           dm_val[3:0], dq_oe[31:0] } (62 bits, dq_oe in bits 31:0),
/// `po2` = { rtt_wdqs[15:0], rtt_rdqs[15:0], rtt_dq[15:0], rtt_ca[15:0] } (ohms, 0 = off).
struct OutPorts {
    po0: usize,
    po1: usize,
    po2: usize,
}

/// One GDDR4 component.
pub struct Gddr4Device {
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
    init.input_index(n).unwrap_or_else(|| panic!("gddr4: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("gddr4: instance {} has no output port `{n}`", init.instance))
}

fn image_path(arg: &str, inst: &str) -> String {
    if arg.contains("%m") { arg.replace("%m", inst) } else { format!("{arg}.{inst}") }
}

impl Foreign for Gddr4Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let density = match init.param_int("DENSITY_MB").unwrap_or(1024) {
            256 => Density::Mb256,
            512 => Density::Mb512,
            1024 => Density::Gb1,
            d => panic!("gddr4: {inst}: DENSITY_MB {d} (want 256, 512 or 1024)"),
        };
        let page = match init.param_int("PAGE_KB").unwrap_or(2) {
            2 => Page::Kb2,
            4 => Page::Kb4,
            p => panic!("gddr4: {inst}: PAGE_KB {p} (want 2 or 4)"),
        };
        let bin = init.param_str("BIN").unwrap_or("GDDR4-3200").to_string();
        let tck_ps = init.param_int("TCK_PS").unwrap_or(625) as u32;
        let mut o = Options::default();
        if init.test_plusarg("GDDR4_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.vendor_id = init.param_int("VENDOR").unwrap_or(15) as u8;
        o.revision = init.param_int("REV").unwrap_or(1) as u8;
        o.tac_off_ps = init.param_int("TAC_OFF_PS").unwrap_or(5000).max(0) as u64;
        o.power_up_dqterm = init.param_int("POWER_UP_DQTERM").unwrap_or(1) as u8;
        o.tfaw = init.param_int("TFAW").unwrap_or(1) != 0;
        let mut fast = (
            init.param_int("FAST_RESET_PS").unwrap_or(0).max(0) as u64,
            init.param_int("FAST_CKE_PS").unwrap_or(0).max(0) as u64,
        );
        if let Some(s) = init.plusarg("GDDR4_FAST_INIT=") {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(r)), Some(Ok(c))) => fast = (r, c),
                _ => panic!("gddr4: {inst}: +GDDR4_FAST_INIT=<reset_ps>,<cke_ps>, got `{s}`"),
            }
        }
        if fast.0 != 0 && fast.1 != 0 {
            o.reset_low_ps = fast.0;
            o.cke_wait_ps = fast.1;
        }
        if let Some(u) = init.plusarg("GDDR4_UNINIT=") {
            o.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(
                    u32::from_str_radix(h.trim_start_matches("0x"), 16)
                        .unwrap_or_else(|_| panic!("gddr4: {inst}: +GDDR4_UNINIT=x|zero|<hex>, got `{u}`")),
                ),
            };
        }
        let cfg = Config::with_options(density, page, &bin, tck_ps, o).unwrap_or_else(|e| panic!("gddr4: {inst}: {e}"));
        let mut dev = Device::new(cfg);
        if let Some(a) = init.plusarg("GDDR4_LOAD=") {
            let p = image_path(a, &inst);
            image::load(dev.memory_mut(), &p).unwrap_or_else(|e| panic!("gddr4: {inst}: +GDDR4_LOAD {p}: {e}"));
        }
        let trace_window = init.plusarg("GDDR4_TRACE=").map(|s| {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(a)), Some(Ok(b))) => (a, b),
                _ => panic!("gddr4: {inst}: +GDDR4_TRACE=<from_ps>,<to_ps>, got `{s}`"),
            }
        });
        if trace_window.is_some() {
            dev.enable_trace();
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Gddr4Device {
            dev,
            i: InPorts {
                ck: idx_in(init, "ck"),
                ck_n: idx_in(init, "ck_n"),
                cke_n: idx_in(init, "cke_n"),
                cs_n: idx_in(init, "cs_n"),
                ras_n: idx_in(init, "ras_n"),
                cas_n: idx_in(init, "cas_n"),
                we_n: idx_in(init, "we_n"),
                rfm: idx_in(init, "rfm"),
                a: idx_in(init, "a"),
                dq: idx_in(init, "dq"),
                dm: idx_in(init, "dm"),
                wdqs: idx_in(init, "wdqs"),
                rdqs: idx_in(init, "rdqs"),
                reset: idx_in(init, "reset"),
                mf: idx_in(init, "mf"),
                sen: idx_in(init, "sen"),
            },
            o: OutPorts { po0: idx_out(init, "po0"), po1: idx_out(init, "po1"), po2: idx_out(init, "po2") },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            tck_ps: tck_ps as u64,
            strict: init.test_plusarg("GDDR4_STRICT"),
            quiet: init.test_plusarg("GDDR4_QUIET"),
            stats: init.test_plusarg("GDDR4_STATS"),
            trace: trace_window,
            print_per_rule: init.plusarg("GDDR4_PRINT_PER_RULE=").and_then(|s| s.trim().parse().ok()).unwrap_or(PRINT_PER_RULE),
            dump: init.plusarg("GDDR4_DUMP=").map(|a| image_path(a, &inst)),
            name: inst,
            last_in: None,
            last_out: None,
            last_rise: None,
            clock_checked: false,
            prev_ck: None,
            violations: 0,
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
            ck: plane0(io, i.ck),
            ck_n: plane0(io, i.ck_n),
            cke_n: plane0(io, i.cke_n),
            cs_n: plane0(io, i.cs_n),
            ras_n: plane0(io, i.ras_n),
            cas_n: plane0(io, i.cas_n),
            we_n: plane0(io, i.we_n),
            rfm: plane0(io, i.rfm),
            a: plane0(io, i.a),
            dq: plane0(io, i.dq),
            dm: plane0(io, i.dm),
            wdqs: plane0(io, i.wdqs),
            rdqs: plane0(io, i.rdqs),
            reset: plane0(io, i.reset),
            mf: plane0(io, i.mf),
            sen: plane0(io, i.sen),
        };
        if self.last_in.as_ref() == Some(&pins)
            && let Some(out) = self.last_out
        {
            // identical inputs (e.g. the shell's own output reflected on the net): the outputs are the same, but the generated model needs
            // every output set on every evaluation (an output left unset reads X)
            self.drive(io, &out);
            return;
        }
        self.last_in = Some(pins);
        let t_units = io.time();
        let t_ps = if self.unit_fs == 1000 { t_units } else { (t_units as u128 * self.unit_fs as u128 / 1000) as u64 };
        if !self.clock_checked {
            let ck = (pins.ck.level(), pins.ck_n.level());
            let high = ck.0 == Some(true) && ck.1 == Some(false);
            if high && self.prev_ck == Some(false) {
                if let Some(prev) = self.last_rise {
                    let period_ps = (t_units - prev) as u128 * self.unit_fs as u128 / 1000;
                    let want = self.tck_ps as u128;
                    // generous: the clock is checked for the time unit, not for the speed bin (the device does that)
                    if period_ps * 4 < want * 3 || period_ps * 3 > want * 4 {
                        self.clock_checked = true;
                        io.fatal(&format!(
                            "GDDR4 [{}] the first CK period is {} ps but TCK_PS = {} ps: TIME_UNIT_FS = {} is not the design's time precision",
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
                    io.print(&format!("GDDR4 TRACE [{}] {}\n", self.name, l));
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

impl Gddr4Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            self.violations += 1;
            let e = self.by_rule.entry(format!("{:?}", v.rule)).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("GDDR4 VIOLATION [{}] {:?} violated at {} ps: {} [{}]\n", self.name, v.rule, v.t_ps, v.msg, v.rule.src()));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
        {
            io.fatal(&format!("GDDR4 FATAL [{}] (+GDDR4_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let w = |b: Bits, n: u32| (b.val as u64 & ((1u64 << n) - 1), b.unk as u64 & ((1u64 << n) - 1));
        let (dqv, dqu) = w(out.dq, 32);
        let po0 = dqv | dqu << 32;
        let (dmv, dmu) = w(out.dm, 4);
        let (rdv, rdu) = w(out.rdqs, 4);
        let (pv, pu) = w(out.perr_n, 1);
        let (sv, su) = w(out.sout, 1);
        let po1 = (out.dq_oe as u64)
            | dmv << 32
            | dmu << 36
            | (out.dm_oe as u64 & 0xf) << 40
            | rdv << 44
            | rdu << 48
            | (out.rdqs_oe as u64 & 0xf) << 52
            | pv << 56
            | pu << 57
            | (out.perr_oe as u64) << 58
            | sv << 59
            | su << 60
            | (out.sout_oe as u64) << 61;
        let po2 = out.rtt_ca as u64 | (out.rtt_dq as u64) << 16 | (out.rtt_rdqs as u64) << 32 | (out.rtt_wdqs as u64) << 48;
        io.set_output(self.o.po0, po0);
        io.set_output(self.o.po1, po1);
        io.set_output(self.o.po2, po2);
        self.last_out = Some(*out);
    }
}

impl Drop for Gddr4Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(p) = &self.dump
            && let Err(e) = image::dump(self.dev.memory(), p)
        {
            eprintln!("GDDR4 [{}] +GDDR4_DUMP {p}: {e}", self.name);
        }
        for (rule, (n, _)) in &self.by_rule {
            println!("GDDR4 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_EVALS.fetch_add(self.evals, Ordering::SeqCst);
        TOTAL_DEV_EVALS.fetch_add(self.dev_evals, Ordering::SeqCst);
        if self.stats {
            println!("GDDR4 STATS [{}] foreign evals {} device evals {} violations {}", self.name, self.evals, self.dev_evals, self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            if self.stats {
                println!(
                    "GDDR4 STATS total foreign evals {} device evals {}",
                    TOTAL_EVALS.load(Ordering::SeqCst),
                    TOTAL_DEV_EVALS.load(Ordering::SeqCst)
                );
            }
            println!("GDDR4 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
