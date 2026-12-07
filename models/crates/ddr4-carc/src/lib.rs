// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD79-4C DDR4 SDRAM device model (crate `ddr4`) as a Carcilator foreign module (docs/design/ddr4.md DD1-DD3).
//!
//! `tools/ddr4/gen_shell.py` generates, per (width, density, speed grade), a component module with exactly the JEDEC pins
//! whose body instantiates `(* carc_foreign = "ddr4_carc::Ddr4Device" *) module ddr4_core` (no `carc_clock`: the model is
//! COMBINATIONAL, evaluated on every input change; `io.time()` is the simulation time). The inout pins are split by the shell
//! (DD3): the core reads the resolved net and drives `*_o` + `*_oe`.
//!
//! * Parameters: `WIDTH` (4/8/16), `DENSITY_GB`, `GRADE` (speed bin as printed in section 10, e.g. `DDR4-2400R`), `TCK_PS`,
//!   `TIME_UNIT_FS` (the design's time precision in fs: 1000 for a `1ps/1ps` design; checked against the clock),
//!   `FAST_RESET_PS` / `FAST_CKE_PS` (shortened power-up waits for simulation, 0 = the JESD79-4C 200 us / 500 us), `HOT`,
//!   `OPTIONAL_BIN`, `DBI_ADDS_TDBI`, `TRFC_OPTION` (16 Gb: 0/1/2).
//! * Plusargs: `+DDR4_STRICT` (the first violation is fatal), `+DDR4_FAST_INIT=<reset_ps>,<cke_ps>` (overrides the
//!   parameters), `+DDR4_UNINIT=x|zero|<hex pattern>` (value of never-written cells), `+DDR4_LOAD=<file>` / `+DDR4_DUMP=<file>`
//!   (memory image at time 0 / at the end of the run; the instance name is appended as `<file>.<instance>`, or substituted
//!   for `%m` when the argument contains it), `+DDR4_STATS` (evaluation counters at the end), `+DDR4_QUIET` (do not print each
//!   violation, only count them).
//! * Every violation is printed through the simulator output as `DDR4 VIOLATION [<instance>] <rule text>`; the last instance
//!   to finish prints `DDR4 VIOLATIONS: <total>`.

pub mod image;

use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr4::{
    Bits, CheckMode, Config, Density, Device, Options, PinsIn, PinsOut, Rule, Uninit, Width, rules::Violation,
};
use ddr4::spec::RfcOption;
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_WL_SWEEP: AtomicU64 = AtomicU64::new(0);
static TOTAL_EYE_SWEEP: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET_CRC: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET_PAR: AtomicU64 = AtomicU64::new(0);
static TOTAL_EVALS: AtomicU64 = AtomicU64::new(0);
static TOTAL_DEV_EVALS: AtomicU64 = AtomicU64::new(0);

/// Most violations printed per instance (all are counted), and per rule (a flood of one rule must not hide the others; a per-rule
/// count table is printed at the end).
const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct InPorts {
    ck_t: usize,
    ck_c: usize,
    cke: usize,
    cs_n: usize,
    act_n: usize,
    a: usize,
    bg: usize,
    ba: usize,
    c: usize,
    par: usize,
    odt: usize,
    reset_n: usize,
    ten: usize,
    dq: usize,
    dqs_t: usize,
    dqs_c: usize,
    dm_n: usize,
    alert_n: usize,
    temp_c: usize,
    /// `calib_done`: absent in the declarations of older shells (always done).
    calib_done: Option<usize>,
}

/// The outputs are packed into two two-state ports (every output of a foreign module costs a BitVec allocation and clone
/// per evaluation in the generated model, so ten output ports were the largest cost of this crate):
/// `po` = { dm_oe[1:0], dm_unk[1:0], dm_val[1:0], dqs_oe[1:0], dqs_c_unk[1:0], dqs_c_val[1:0], dqs_t_unk[1:0], dqs_t_val[1:0],
///          dq_oe[15:0], dq_unk[15:0], dq_val[15:0] } (64 bits, dq_val in bits 15:0),
/// `po1` = { rtt_tdqs[15:0], tdqs_oe, alert_oe, alert_unk, alert_val } (20 bits),
/// `po2` = { rtt_dqs[1], rtt_dqs[0], rtt_dq[1], rtt_dq[0] } (16 bits each, ohms per byte lane, 0 = Hi-Z).
struct OutPorts {
    po: usize,
    po1: usize,
    po2: usize,
}

/// One DDR4 component.
pub struct Ddr4Device {
    dev: Device,
    name: String,
    i: InPorts,
    o: OutPorts,
    /// ps per simulation time unit x 1000 (TIME_UNIT_FS).
    unit_fs: u64,
    tck_ps: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    /// `+DDR4_TRACE=<from_ps>,<to_ps>`: print the device's debug trace inside this window.
    trace: Option<(u64, u64)>,
    print_per_rule: u64,
    dump: Option<String>,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    /// Time (design units) of the previous CK_t rising edge, for the time-unit check.
    last_rise: Option<u64>,
    clock_checked: bool,
    prev_ck: Option<bool>,
    violations: u64,
    /// tWLS / tWLH reports: a write-leveling DQS sweep crosses the CK edge by design (JESD79-4C 4.7); counted apart.
    wl_sweep: u64,
    /// Rx mask hits (TdIVW / TdIPW) before `calib_done`: the probes of the PHY's delay and VrefDQ sweeps, counted apart.
    eye_sweep: u64,
    calib_done: bool,
    det_crc: u64,
    det_par: u64,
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
    init.input_index(n)
        .unwrap_or_else(|| panic!("ddr4: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n)
        .unwrap_or_else(|| panic!("ddr4: instance {} has no output port `{n}`", init.instance))
}

fn image_path(arg: &str, inst: &str) -> String {
    if arg.contains("%m") {
        arg.replace("%m", inst)
    } else {
        format!("{arg}.{inst}")
    }
}

impl Foreign for Ddr4Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let width = match init.param_int("WIDTH").unwrap_or(8) {
            4 => Width::X4,
            8 => Width::X8,
            16 => Width::X16,
            w => panic!("ddr4: {inst}: WIDTH {w} (want 4, 8 or 16)"),
        };
        let density = match init.param_int("DENSITY_GB").unwrap_or(8) {
            2 => Density::Gb2,
            4 => Density::Gb4,
            8 => Density::Gb8,
            16 => Density::Gb16,
            d => panic!("ddr4: {inst}: DENSITY_GB {d} (want 2, 4, 8 or 16)"),
        };
        let grade = init.param_str("GRADE").unwrap_or("DDR4-2400R").to_string();
        let tck_ps = init.param_int("TCK_PS").unwrap_or(833) as u32;
        let mut o = Options::default();
        if init.test_plusarg("DDR4_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.hot = init.param_int("HOT").unwrap_or(0) != 0;
        o.optional_bin_values = init.param_int("OPTIONAL_BIN").unwrap_or(0) != 0;
        if init.param_int("DBI_ADDS_TDBI").unwrap_or(0) != 0 {
            o.read_dbi_cl = ddr4::ReadDbiCl::DeviceAddsTdbi;
        }
        o.trfc_option = match init.param_int("TRFC_OPTION").unwrap_or(0) {
            1 => RfcOption::Optional1,
            2 => RfcOption::Optional2,
            _ => RfcOption::Default,
        };
        let mut fast = (
            init.param_int("FAST_RESET_PS").unwrap_or(0).max(0) as u64,
            init.param_int("FAST_CKE_PS").unwrap_or(0).max(0) as u64,
        );
        if let Some(s) = init.plusarg("DDR4_FAST_INIT=") {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(r)), Some(Ok(c))) => fast = (r, c),
                _ => panic!("ddr4: {inst}: +DDR4_FAST_INIT=<reset_ps>,<cke_ps>, got `{s}`"),
            }
        }
        if fast.0 != 0 && fast.1 != 0 {
            let f = Options::fast_init(fast.0, fast.1);
            o.reset_power_up_ps = f.reset_power_up_ps;
            o.reset_pulse_ps = f.reset_pulse_ps;
            o.reset_to_cke_ps = f.reset_to_cke_ps;
        }
        if let Some(u) = init.plusarg("DDR4_UNINIT=") {
            o.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(
                    u16::from_str_radix(h.trim_start_matches("0x"), 16)
                        .unwrap_or_else(|_| panic!("ddr4: {inst}: +DDR4_UNINIT=x|zero|<hex>, got `{u}`")),
                ),
            };
        }
        let cfg = Config::with_options(width, density, &grade, tck_ps, o)
            .unwrap_or_else(|e| panic!("ddr4: {inst}: {e}"));
        let mut dev = Device::new(cfg);
        // the whole feature set (re-timers first: CAL, gear-down; then CRC/parity/MPR/WL/VrefDQ/PDA/ODT; then MPSM, CT, PPR,
        // DLL off, frequency change, temperature, read preamble training, equalization, TDQS)
        ddr4::features::install(&mut dev);
        // the DQ data eye (crates/ddr4/src/eye.rs): per bit receiver offsets (tDQS2DQ), the board's Vcent_DQ and the read skews of the
        // pattern the testbench's board uses (bit b of lane `EYE_LANE`: offset ((7b + 3 lane) mod 5 - 2) x EYE_OFF_STEP ps, read data final
        // b x EYE_LATE_STEP ps after the strobe edge, valid until EYE_HOLD ps after it)
        if init.param_int("EYE").unwrap_or(0) != 0 {
            let lane = init.param_int("EYE_LANE").unwrap_or(0).max(0) as usize;
            let step = init.param_int("EYE_OFF_STEP").unwrap_or(0) as i32;
            let late = init.param_int("EYE_LATE_STEP").unwrap_or(0).max(0) as u32;
            let hold = init.param_int("EYE_HOLD").unwrap_or(0).max(0) as u32;
            let mut e = ddr4::EyeCfg::default();
            for b in 0..width.dq_bits().min(16) as usize {
                e.rx_offset_ps[b] = (((7 * b + 3 * lane) % 5) as i32 - 2) * step;
                e.rd_late_ps[b] = late * b as u32;
                e.rd_hold_ps[b] = hold;
            }
            if width == Width::X8 {
                e.rx_offset_ps[16] = step;
            }
            let v = init.param_int("EYE_VCENT").unwrap_or(0);
            if v > 0 {
                e.vcent_pct_x100 = v as u32;
            }
            e.slew_mv_per_ns = init.param_int("EYE_SLEW").unwrap_or(0).max(0) as u32;
            dev.set_eye(e).unwrap_or_else(|m| panic!("ddr4: {inst}: eye configuration: {m}"));
        }
        if let Some(a) = init.plusarg("DDR4_LOAD=") {
            let p = image_path(a, &inst);
            image::load(dev.memory_mut(), &p, width.dq_bits())
                .unwrap_or_else(|e| panic!("ddr4: {inst}: +DDR4_LOAD {p}: {e}"));
        }
        let trace_window = init.plusarg("DDR4_TRACE=").map(|s| {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(a)), Some(Ok(b))) => (a, b),
                _ => panic!("ddr4: {inst}: +DDR4_TRACE=<from_ps>,<to_ps>, got `{s}`"),
            }
        });
        if trace_window.is_some() {
            dev.enable_trace();
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Ddr4Device {
            dev,
            i: InPorts {
                ck_t: idx_in(init, "ck_t"),
                ck_c: idx_in(init, "ck_c"),
                cke: idx_in(init, "cke"),
                cs_n: idx_in(init, "cs_n"),
                act_n: idx_in(init, "act_n"),
                a: idx_in(init, "a"),
                bg: idx_in(init, "bg"),
                ba: idx_in(init, "ba"),
                c: idx_in(init, "c"),
                par: idx_in(init, "par"),
                odt: idx_in(init, "odt"),
                reset_n: idx_in(init, "reset_n"),
                ten: idx_in(init, "ten"),
                dq: idx_in(init, "dq"),
                dqs_t: idx_in(init, "dqs_t"),
                dqs_c: idx_in(init, "dqs_c"),
                dm_n: idx_in(init, "dm_n"),
                alert_n: idx_in(init, "alert_n"),
                temp_c: idx_in(init, "temp_c"),
                calib_done: init.input_index("calib_done"),
            },
            o: OutPorts {
                po: idx_out(init, "po"),
                po1: idx_out(init, "po1"),
                po2: idx_out(init, "po2"),
            },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            tck_ps: tck_ps as u64,
            strict: init.test_plusarg("DDR4_STRICT"),
            quiet: init.test_plusarg("DDR4_QUIET"),
            stats: init.test_plusarg("DDR4_STATS"),
            trace: trace_window,
            print_per_rule: init
                .plusarg("DDR4_PRINT_PER_RULE=")
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(PRINT_PER_RULE),
            dump: init.plusarg("DDR4_DUMP=").map(|a| image_path(a, &inst)),
            name: inst,
            last_in: None,
            last_out: None,
            last_rise: None,
            clock_checked: false,
            prev_ck: None,
            violations: 0,
            wl_sweep: 0,
            eye_sweep: 0,
            calib_done: true,
            det_crc: 0,
            det_par: 0,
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
            act_n: plane0(io, i.act_n),
            a: plane0(io, i.a),
            bg: plane0(io, i.bg),
            ba: plane0(io, i.ba),
            c: plane0(io, i.c),
            par: plane0(io, i.par),
            odt: plane0(io, i.odt),
            reset_n: plane0(io, i.reset_n),
            ten: plane0(io, i.ten),
            dq: plane0(io, i.dq),
            dqs_t: plane0(io, i.dqs_t),
            dqs_c: plane0(io, i.dqs_c),
            dm_n: plane0(io, i.dm_n),
            // the ALERT_n net is pulled up: undriven (Z) reads 1
            alert_n: {
                let b = plane0(io, i.alert_n);
                if b.unk & 1 == 1 { Bits::known(1) } else { b }
            },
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
            // identical inputs (e.g. the shell's own output reflected on the net): the outputs are the same, but the
            // generated model needs every output set on every evaluation (an output left unset reads X)
            self.drive(io, &out);
            return;
        }
        self.last_in = Some(pins);
        {
            // an undriven / unknown calib_done (a testbench that does not connect it) counts as done
            self.calib_done = match self.i.calib_done {
                Some(ix) => {
                    let c = io.input(ix);
                    let (v, u) = (c.val_plane().first().copied().unwrap_or(1), c.unk_plane().first().copied().unwrap_or(0));
                    u & 1 == 1 || v & 1 == 1
                }
                None => true,
            };
        }
        // Simulation time in ps: the design's time unit is TIME_UNIT_FS (the global precision), checked against the clock.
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
                    // generous: the clock is checked for the time unit, not for the speed grade (the device does that)
                    if period_ps * 4 < want * 3 || period_ps * 3 > want * 4 {
                        self.clock_checked = true;
                        io.fatal(&format!(
                            "DDR4 [{}] the first CK period is {} ps but TCK_PS = {} ps: TIME_UNIT_FS = {} is not the design's time precision",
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
                    io.print(&format!("DDR4 TRACE [{}] {}\n", self.name, l));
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

impl Ddr4Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            if matches!(v.rule, Rule::tWLS | Rule::tWLH) {
                self.wl_sweep += 1;
                continue;
            }
            // the probes of the PHY's delay / VrefDQ sweeps (a delay beyond the window of a bit is inside the Rx mask by design)
            if matches!(v.rule, Rule::TdIVW | Rule::TdIPW) && !self.calib_done {
                self.eye_sweep += 1;
                continue;
            }
            // errors the DRAM is SUPPOSED to detect when a test injects them (a CRC mismatch on a write, a CA parity error): counted
            // apart and compared by the gate with the number of errors the directed tests injected
            if matches!(v.rule, Rule::crc_error | Rule::ca_parity_error) {
                if v.rule == Rule::crc_error {
                    self.det_crc += 1;
                } else {
                    self.det_par += 1;
                }
                continue;
            }
            self.violations += 1;
            let e = self.by_rule.entry(format!("{:?}", v.rule)).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("DDR4 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
            && !matches!(v.rule, Rule::tWLS | Rule::tWLH | Rule::crc_error | Rule::ca_parity_error)
            && !(matches!(v.rule, Rule::TdIVW | Rule::TdIPW) && !self.calib_done)
        {
            io.fatal(&format!("DDR4 FATAL [{}] (+DDR4_STRICT) {}", self.name, v));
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
        let po1 = av | au << 1 | (out.alert_oe as u64) << 2 | (out.tdqs_oe as u64) << 3 | (out.rtt_tdqs as u64) << 4;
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

impl Drop for Ddr4Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(p) = &self.dump
            && let Err(e) = image::dump(self.dev.memory(), p, self.dev.config().width.dq_bits())
        {
            eprintln!("DDR4 [{}] +DDR4_DUMP {p}: {e}", self.name);
        }
        for (rule, (n, _)) in &self.by_rule {
            println!("DDR4 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_WL_SWEEP.fetch_add(self.wl_sweep, Ordering::SeqCst);
        TOTAL_EYE_SWEEP.fetch_add(self.eye_sweep, Ordering::SeqCst);
        TOTAL_DET_CRC.fetch_add(self.det_crc, Ordering::SeqCst);
        TOTAL_DET_PAR.fetch_add(self.det_par, Ordering::SeqCst);
        TOTAL_EVALS.fetch_add(self.evals, Ordering::SeqCst);
        TOTAL_DEV_EVALS.fetch_add(self.dev_evals, Ordering::SeqCst);
        if self.stats {
            println!(
                "DDR4 STATS [{}] foreign evals {} device evals {} violations {}",
                self.name, self.evals, self.dev_evals, self.violations
            );
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            if self.stats {
                println!(
                    "DDR4 STATS total foreign evals {} device evals {}",
                    TOTAL_EVALS.load(Ordering::SeqCst),
                    TOTAL_DEV_EVALS.load(Ordering::SeqCst)
                );
            }
            println!("DDR4 DEVICE-DETECTED: CRC(error) {} PARITY(error) {}", TOTAL_DET_CRC.load(Ordering::SeqCst), TOTAL_DET_PAR.load(Ordering::SeqCst));
            println!("DDR4 WL-SWEEP-EDGES: {} (tWLS/tWLH inside the DQS delay sweeps of write leveling, not violations)", TOTAL_WL_SWEEP.load(Ordering::SeqCst));
            println!("DDR4 EYE-SWEEP-HITS: {} (Rx mask hits of the PHY's delay and VrefDQ sweeps before init_calib_complete, not violations)", TOTAL_EYE_SWEEP.load(Ordering::SeqCst));
            println!("DDR4 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
