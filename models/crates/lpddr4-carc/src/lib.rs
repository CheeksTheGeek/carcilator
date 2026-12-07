// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD209-4E LPDDR4 / LPDDR4X SDRAM die model (crate `lpddr4`) as a Carcilator foreign module (docs/design/lpddr4.md LP1-LP2).
//!
//! `tools/lpddr4/gen_shell.py` generates, per (density, data rate, channels), a die module with the JEDEC pins whose body instantiates
//! `(* carc_foreign = "lpddr4_carc::Lpddr4Device" *) module lpddr4_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every
//! input change; `io.time()` is the simulation time). The inout pins are split by the shell: the core reads the resolved net and drives
//! `po_*` (value, unknown, output enable).
//!
//! * Parameters: `DENSITY_GB` (per channel), `RATE` (MT/s class), `TCK_PS`, `CHANNELS` (1/2), `BYTE_MODE`, `VARIANT` (0 LPDDR4, 1 LPDDR4X),
//!   `TIME_UNIT_FS` (the design's time precision in fs), `T_INIT1_PS` / `T_INIT3_PS` (shortened power-up waits for simulation, 0 = the
//!   JESD209-4E 200 us / 2 ms).
//! * Plusargs: `+LPDDR4_STRICT` (the first violation is fatal), `+LPDDR4_UNINIT=x|zero|<hex pattern>`, `+LPDDR4_QUIET`, `+LPDDR4_STATS`.
//! * Every violation is printed as `LPDDR4 VIOLATION [<instance>] <rule text>`; at the end each rule's count is printed as
//!   `LPDDR4 RULE-COUNT [<instance>] <rule>: <n>` and the last instance prints `LPDDR4 VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use lpddr4::{Bits, CheckMode, ChanIn, Config, Device, PinsIn, PinsOut, Rule, Uninit, Variant, rules::Violation};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_WL_SWEEP: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct ChanPorts {
    ck_t: usize,
    cke: usize,
    cs: usize,
    ca: usize,
    odt_ca: usize,
    dq: usize,
    dqs_t: usize,
    dqs_c: usize,
    dmi: usize,
    po: usize,
    po2: usize,
}

/// One LPDDR4 die (one or two channels).
pub struct Lpddr4Device {
    dev: Device,
    name: String,
    ports: [Option<ChanPorts>; 2],
    reset_n: usize,
    temp_c: usize,
    unit_fs: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    temp: Option<i64>,
    violations: u64,
    /// tWLS / tWLH reports: a write leveling DQS sweep crosses the CK edge by design (JESD209-4E 4.30); counted apart.
    wl_sweep: u64,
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
    init.input_index(n).unwrap_or_else(|| panic!("lpddr4: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("lpddr4: instance {} has no output port `{n}`", init.instance))
}

fn chan_ports(init: &Init<'_>, x: &str) -> ChanPorts {
    let i = |n: &str| idx_in(init, &format!("{n}_{x}"));
    ChanPorts {
        ck_t: i("ck_t"),
        cke: i("cke"),
        cs: i("cs"),
        ca: i("ca"),
        odt_ca: i("odt_ca"),
        dq: i("dq"),
        dqs_t: i("dqs_t"),
        dqs_c: i("dqs_c"),
        dmi: i("dmi"),
        po: idx_out(init, &format!("po_{x}")),
        po2: idx_out(init, &format!("po2_{x}")),
    }
}

impl Foreign for Lpddr4Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let rate = init.param_int("RATE").unwrap_or(3200) as u32;
        let density = init.param_int("DENSITY_GB").unwrap_or(8) as u32;
        let channels = init.param_int("CHANNELS").unwrap_or(2) as usize;
        let tck_ps = init.param_int("TCK_PS").unwrap_or(625);
        let mut cfg = Config::new(rate, density, channels, tck_ps).unwrap_or_else(|e| panic!("lpddr4: {inst}: {e}"));
        cfg.byte_mode = init.param_int("BYTE_MODE").unwrap_or(0) != 0;
        cfg.variant = if init.param_int("VARIANT").unwrap_or(0) != 0 { Variant::Lpddr4x } else { Variant::Lpddr4 };
        if init.test_plusarg("LPDDR4_STRICT") {
            cfg.opts.check = CheckMode::Strict;
        }
        let t1 = init.param_int("T_INIT1_PS").unwrap_or(0).max(0) as u64;
        let t3 = init.param_int("T_INIT3_PS").unwrap_or(0).max(0) as u64;
        if t1 != 0 {
            cfg.opts.t_init1_ps = t1;
        }
        if t3 != 0 {
            cfg.opts.t_init3_ps = t3;
        }
        // Refresh management (§4.47): RFM_RAAIMT > 0 makes the die require RFM (MR24 OP[0] = 1) with RAAMMT = RAAIMT x [2, 4, 6, 8][RFM_MULT] and
        // the RAA decrement per RFM RAAIMT x [1, 1.5, 2][RFM_DEC]
        let raaimt = init.param_int("RFM_RAAIMT").unwrap_or(0);
        if raaimt > 0 {
            cfg.opts.rfm = Some((raaimt as u32, init.param_int("RFM_MULT").unwrap_or(0) as u8, init.param_int("RFM_DEC").unwrap_or(1) as u8));
        }
        if let Some(u) = init.plusarg("LPDDR4_UNINIT=") {
            cfg.opts.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(
                    u16::from_str_radix(h.trim_start_matches("0x"), 16)
                        .unwrap_or_else(|_| panic!("lpddr4: {inst}: +LPDDR4_UNINIT=x|zero|<hex>, got `{u}`")),
                ),
            };
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Lpddr4Device {
            dev: Device::new(cfg),
            ports: [Some(chan_ports(init, "a")), if channels == 2 { Some(chan_ports(init, "b")) } else { None }],
            reset_n: idx_in(init, "reset_n"),
            temp_c: idx_in(init, "temp_c"),
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            strict: init.test_plusarg("LPDDR4_STRICT"),
            quiet: init.test_plusarg("LPDDR4_QUIET"),
            stats: init.test_plusarg("LPDDR4_STATS"),
            name: inst,
            last_in: None,
            last_out: None,
            temp: None,
            violations: 0,
            wl_sweep: 0,
            printed: 0,
            by_rule: std::collections::BTreeMap::new(),
            evals: 0,
            finished: false,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.evals += 1;
        let mut pins = PinsIn { reset_n: plane0(io, self.reset_n), ..PinsIn::default() };
        for (c, p) in self.ports.iter().enumerate() {
            if let Some(p) = p {
                pins.ch[c] = ChanIn {
                    ck_t: plane0(io, p.ck_t),
                    ck_c: Bits::known(0),
                    cke: plane0(io, p.cke),
                    cs: plane0(io, p.cs),
                    ca: plane0(io, p.ca),
                    odt_ca: plane0(io, p.odt_ca),
                    dq: plane0(io, p.dq),
                    dqs_t: plane0(io, p.dqs_t),
                    dqs_c: plane0(io, p.dqs_c),
                    dmi: plane0(io, p.dmi),
                };
                pins.ch[c].ck_c = Bits::new(!pins.ch[c].ck_t.val & 1, pins.ch[c].ck_t.unk);
            }
        }
        // simulation-control input: the die temperature in degrees C (255 = not controlled)
        let tin = io.input(self.temp_c);
        let tv = tin.val_plane().first().copied().unwrap_or(255) as i64;
        let tunk = tin.unk_plane().first().copied().unwrap_or(0);
        if tunk == 0 && tv != 255 && self.temp != Some(tv) {
            self.temp = Some(tv);
            self.dev.set_temperature(tv as i32);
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

impl Lpddr4Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            if matches!(v.rule, Rule::tWLS | Rule::tWLH) {
                self.wl_sweep += 1;
                continue;
            }
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < PRINT_PER_RULE {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("LPDDR4 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
        {
            io.fatal(&format!("LPDDR4 FATAL [{}] (+LPDDR4_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let w = |b: Bits, n: u32| (b.val as u64 & ((1 << n) - 1), b.unk as u64 & ((1 << n) - 1));
        for (c, p) in self.ports.iter().enumerate() {
            let Some(p) = p else { continue };
            let o = &out.ch[c];
            let (dqv, dqu) = w(o.dq, 16);
            let (dtv, dtu) = w(o.dqs_t, 2);
            let (dcv, dcu) = w(o.dqs_c, 2);
            let (dmv, dmu) = w(o.dmi, 2);
            let po = dqv
                | dqu << 16
                | (o.dq_oe as u64 & 0xffff) << 32
                | dtv << 48
                | dtu << 50
                | dcv << 52
                | dcu << 54
                | (o.dqs_oe as u64 & 3) << 56
                | dmv << 58
                | dmu << 60
                | (o.dmi_oe as u64 & 3) << 62;
            let st = |s: lpddr4::OdtState| match s {
                lpddr4::OdtState::HiZ => 0u64,
                lpddr4::OdtState::TurningOn => 1,
                lpddr4::OdtState::On => 2,
                lpddr4::OdtState::TurningOff => 3,
            };
            let po2 = o.rtt_dq[0] as u64 | (o.rtt_dq[1] as u64) << 16 | (o.rtt_ca as u64) << 32 | st(o.odt_dq) << 48 | st(o.odt_dqs) << 50;
            io.set_output(p.po, po);
            io.set_output(p.po2, po2);
        }
        self.last_out = Some(*out);
    }
}

impl Drop for Lpddr4Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("LPDDR4 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_WL_SWEEP.fetch_add(self.wl_sweep, Ordering::SeqCst);
        if self.stats {
            println!("LPDDR4 STATS [{}] foreign evals {} violations {}", self.name, self.evals, self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("LPDDR4 WL-SWEEP-EDGES: {} (tWLS/tWLH inside the DQS sweeps of write leveling, not violations)", TOTAL_WL_SWEEP.load(Ordering::SeqCst));
            println!("LPDDR4 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
