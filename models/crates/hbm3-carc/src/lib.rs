// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD238B.01 HBM3 channel model (crate `hbm3`) as a Carcilator foreign module (docs/design/hbm3.md HD1-HD2).
//!
//! `tools/hbm3/gen_shell.py` generates, per configuration, a channel module with the JEDEC pin names whose body instantiates
//! `(* carc_foreign = "hbm3_carc::Hbm3Channel" *) module hbm3_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every
//! input change; `io.time()` is the simulation time). The bidirectional pins (DQ, DBI, ECC, DPAR, SEV) are split by the shell: the core
//! reads the resolved net and drives value + unknown + output enable.
//!
//! * Parameters: `RATE_X10` (data rate x 10: 48 .. 80), `TCK_PS` (operating tCK, a multiple of 4 ps >= the bin's tCK(min)), `DIE_GB`,
//!   `STACK_HIGH`, `CHANNEL` (0 = a .. 15 = p), `TIME_UNIT_FS` (the design's time precision, checked against the clock),
//!   `FAST_RESET_PS` / `FAST_TINIT3_PS` (shortened power-up waits for simulation, DEFINED HERE; 0 = the Table 7 values),
//!   `RFM` / `ARFM` (DEVICE_ID RFM and ARFM bits), `ERR_TH` (ERRTH of the on-die ECC transparency).
//! * Plusargs: `+HBM3_STRICT` (the first violation is fatal), `+HBM3_QUIET` (count, do not print), `+HBM3_UNINIT=x|zero|<hex>`,
//!   `+HBM3_STATS`, `+HBM3_TRACE=<from_ps>,<to_ps>`, `+HBM3_FAST_INIT=<reset_ps>,<tinit3_ps>`, `+HBM3_PRINT_PER_RULE=<n>`.
//! * Every violation is printed as `HBM3 VIOLATION [<instance>] HBM3 <rule> violated at ...`; the last instance to finish prints
//!   `HBM3 DEVICE-DETECTED: CA_PARITY <a> DATA_PARITY <b>` (errors the DRAM is meant to detect) and `HBM3 VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use hbm3::{Bits, CheckMode, Channel, Config, Options, Owner, PinsIn, PinsOut, Uninit, Violation};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET_CA: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET_DATA: AtomicU64 = AtomicU64::new(0);
static TOTAL_EVALS: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

struct InPorts {
    ck_t: usize,
    ck_c: usize,
    reset_n: usize,
    r: usize,
    c: usize,
    apar: usize,
    arfu: usize,
    dq: usize,
    dbi: usize,
    ecc: usize,
    sev: usize,
    dpar: usize,
    wdqs_t: usize,
    wdqs_c: usize,
    temp_c: usize,
    ra: usize,
    rd: usize,
    wrck: usize,
    wrst_n: usize,
    wsi: usize,
    select_wir: usize,
    capture_wr: usize,
    shift_wr: usize,
    update_wr: usize,
}

/// Outputs: `dq_v`, `dq_x`, `dq_oe` (64 bits each) and `misc` (60 bits, see `drive`).
struct OutPorts {
    dq_v: usize,
    dq_x: usize,
    dq_oe: usize,
    misc: usize,
    misc2: usize,
}

pub struct Hbm3Channel {
    ch: Channel,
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
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    last_rise: Option<u64>,
    clock_checked: bool,
    prev_ck: Option<bool>,
    violations: u64,
    det_ca: u64,
    det_data: u64,
    temp_c: Option<i64>,
    printed: u64,
    by_rule: std::collections::BTreeMap<String, (u64, u64)>,
    evals: u64,
    finished: bool,
}

fn plane0(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let v = b.val_plane().first().copied().unwrap_or(0);
    let u = b.unk_plane().first().copied().unwrap_or(0);
    Bits::new(v, u)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("hbm3: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("hbm3: instance {} has no output port `{n}`", init.instance))
}

fn pair(s: &str, what: &str, inst: &str) -> (u64, u64) {
    let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
    match (it.next(), it.next()) {
        (Some(Ok(a)), Some(Ok(b))) => (a, b),
        _ => panic!("hbm3: {inst}: {what}=<a>,<b>, got `{s}`"),
    }
}

impl Foreign for Hbm3Channel {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let rate = init.param_int("RATE_X10").unwrap_or(64) as u32;
        let tck_ps = init.param_int("TCK_PS").unwrap_or(628) as u32;
        let die = init.param_int("DIE_GB").unwrap_or(16) as u32;
        let high = init.param_int("STACK_HIGH").unwrap_or(8) as u32;
        let mut o = Options::default();
        if init.test_plusarg("HBM3_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.channel = init.param_int("CHANNEL").unwrap_or(0) as u8;
        o.rfm_required = init.param_int("RFM").unwrap_or(0) != 0;
        o.arfm = init.param_int("ARFM").unwrap_or(0) != 0;
        o.err_th = init.param_int("ERR_TH").unwrap_or(0).max(0) as u32;
        let mut fast = (init.param_int("FAST_RESET_PS").unwrap_or(0).max(0) as u64, init.param_int("FAST_TINIT3_PS").unwrap_or(0).max(0) as u64);
        if let Some(s) = init.plusarg("HBM3_FAST_INIT=") {
            fast = pair(s, "+HBM3_FAST_INIT", &inst);
        }
        if fast.0 != 0 && fast.1 != 0 {
            o.fast_init = Some(fast);
        }
        if let Some(u) = init.plusarg("HBM3_UNINIT=") {
            o.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(u64::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("hbm3: {inst}: +HBM3_UNINIT=x|zero|<hex>, got `{u}`"))),
            };
        }
        let cfg = Config::with_options(rate, tck_ps, die, high, o).unwrap_or_else(|e| panic!("hbm3: {inst}: {e}"));
        let mut ch = Channel::new(cfg);
        let trace = init.plusarg("HBM3_TRACE=").map(|s| pair(s, "+HBM3_TRACE", &inst));
        if trace.is_some() {
            ch.enable_trace();
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Hbm3Channel {
            ch,
            i: InPorts {
                ck_t: idx_in(init, "ck_t"),
                ck_c: idx_in(init, "ck_c"),
                reset_n: idx_in(init, "reset_n"),
                r: idx_in(init, "r"),
                c: idx_in(init, "c"),
                apar: idx_in(init, "apar"),
                arfu: idx_in(init, "arfu"),
                dq: idx_in(init, "dq"),
                dbi: idx_in(init, "dbi"),
                ecc: idx_in(init, "ecc"),
                sev: idx_in(init, "sev"),
                dpar: idx_in(init, "dpar"),
                wdqs_t: idx_in(init, "wdqs_t"),
                wdqs_c: idx_in(init, "wdqs_c"),
                temp_c: idx_in(init, "temp_c"),
                ra: idx_in(init, "ra"),
                rd: idx_in(init, "rd"),
                wrck: idx_in(init, "wrck"),
                wrst_n: idx_in(init, "wrst_n"),
                wsi: idx_in(init, "wsi"),
                select_wir: idx_in(init, "select_wir"),
                capture_wr: idx_in(init, "capture_wr"),
                shift_wr: idx_in(init, "shift_wr"),
                update_wr: idx_in(init, "update_wr"),
            },
            o: OutPorts { dq_v: idx_out(init, "dq_v"), dq_x: idx_out(init, "dq_x"), dq_oe: idx_out(init, "dq_oe"), misc: idx_out(init, "misc"), misc2: idx_out(init, "misc2") },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            tck_ps: tck_ps as u64,
            strict: init.test_plusarg("HBM3_STRICT"),
            quiet: init.test_plusarg("HBM3_QUIET"),
            stats: init.test_plusarg("HBM3_STATS"),
            trace,
            print_per_rule: init.plusarg("HBM3_PRINT_PER_RULE=").and_then(|s| s.trim().parse().ok()).unwrap_or(PRINT_PER_RULE),
            name: inst,
            last_in: None,
            last_out: None,
            last_rise: None,
            clock_checked: false,
            prev_ck: None,
            violations: 0,
            det_ca: 0,
            det_data: 0,
            temp_c: None,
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
            reset_n: plane0(io, i.reset_n),
            ck_t: plane0(io, i.ck_t),
            ck_c: plane0(io, i.ck_c),
            r: plane0(io, i.r),
            c: plane0(io, i.c),
            apar: plane0(io, i.apar),
            arfu: plane0(io, i.arfu),
            dq: plane0(io, i.dq),
            dbi: plane0(io, i.dbi),
            ecc: plane0(io, i.ecc),
            sev: plane0(io, i.sev),
            dpar: plane0(io, i.dpar),
            wdqs_t: plane0(io, i.wdqs_t),
            wdqs_c: plane0(io, i.wdqs_c),
            ra: plane0(io, i.ra),
            rd: plane0(io, i.rd),
            wrck: plane0(io, i.wrck),
            wrst_n: plane0(io, i.wrst_n),
            wsi: plane0(io, i.wsi),
            select_wir: plane0(io, i.select_wir),
            capture_wr: plane0(io, i.capture_wr),
            shift_wr: plane0(io, i.shift_wr),
            update_wr: plane0(io, i.update_wr),
        };
        let tin = io.input(self.i.temp_c);
        let tv = tin.val_plane().first().copied().unwrap_or(25) as i64;
        let tunk = tin.unk_plane().first().copied().unwrap_or(0);
        if tunk == 0 && tv != 255 && self.temp_c != Some(tv) {
            self.temp_c = Some(tv);
            self.ch.set_temperature_c(tv as i32);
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
        if !self.clock_checked {
            let ck = (pins.ck_t.level(), pins.ck_c.level());
            let high = ck.0 == Some(true) && ck.1 == Some(false);
            if high && self.prev_ck == Some(false) {
                if let Some(prev) = self.last_rise {
                    let period_ps = (t_units - prev) as u128 * self.unit_fs as u128 / 1000;
                    let want = self.tck_ps as u128;
                    if period_ps * 4 < want * 3 || period_ps * 3 > want * 4 {
                        self.clock_checked = true;
                        io.fatal(&format!("HBM3 [{}] the first CK period is {} ps but TCK_PS = {} ps: TIME_UNIT_FS = {} is not the design's time precision", self.name, period_ps, want, self.unit_fs));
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
        let out = self.ch.eval(t_ps, &pins);
        if let Some((from, to)) = self.trace {
            for l in self.ch.take_trace() {
                if t_ps >= from && t_ps <= to {
                    io.print(&format!("HBM3 TRACE [{}] {}\n", self.name, l));
                }
            }
        }
        let vs = self.ch.take_violations();
        if !vs.is_empty() {
            self.report(io, &vs);
        }
        self.drive(io, &out);
    }
}

impl Hbm3Channel {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            if v.rule.owner() == Owner::Detect {
                if v.rule == hbm3::Rule::ca_parity_error {
                    self.det_ca += 1;
                } else {
                    self.det_data += 1;
                }
                continue;
            }
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("HBM3 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.ch.fatal()
            && v.rule.owner() == Owner::Core
        {
            io.fatal(&format!("HBM3 FATAL [{}] (+HBM3_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        io.set_output_planes(self.o.dq_v, &[out.dq.val & !out.dq.unk], &[0]);
        io.set_output_planes(self.o.dq_x, &[out.dq.unk], &[0]);
        io.set_output_planes(self.o.dq_oe, &[out.dq_oe], &[0]);
        let m = |b: Bits, n: u32| (b.val & ((1 << n) - 1), b.unk & ((1 << n) - 1));
        let (dbv, dbu) = m(out.dbi, 8);
        let (ecv, ecu) = m(out.ecc, 4);
        let (sev, _) = m(out.sev, 4);
        let (dpv, dpu) = m(out.dpar, 2);
        let (rt, _) = m(out.rdqs_t, 2);
        let (rc, _) = m(out.rdqs_c, 2);
        let (ae, _) = m(out.aerr, 1);
        let (de, _) = m(out.derr, 2);
        let (tp, _) = m(out.temp, 2);
        let (ct, _) = m(out.cattrip, 1);
        let misc = dbv
            | dbu << 8
            | (out.dbi_oe & 0xff) << 16
            | ecv << 24
            | ecu << 28
            | (out.ecc_oe & 0xf) << 32
            | sev << 36
            | (out.sev_oe & 0xf) << 40
            | dpv << 44
            | dpu << 46
            | (out.dpar_oe & 3) << 48
            | rt << 50
            | rc << 52
            | ae << 54
            | de << 55
            | tp << 57
            | ct << 59;
        io.set_output(self.o.misc, misc);
        let (rdv, rdu) = m(out.rd, 4);
        io.set_output(self.o.misc2, rdv | rdu << 4 | (out.rd_oe & 0xf) << 8 | (out.wso.val & 1) << 12 | (out.misc_hiz as u64) << 13);
        self.last_out = Some(*out);
    }
}

impl Drop for Hbm3Channel {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("HBM3 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_DET_CA.fetch_add(self.det_ca, Ordering::SeqCst);
        TOTAL_DET_DATA.fetch_add(self.det_data, Ordering::SeqCst);
        TOTAL_EVALS.fetch_add(self.evals, Ordering::SeqCst);
        if self.stats {
            println!("HBM3 STATS [{}] foreign evals {} violations {}", self.name, self.evals, self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("HBM3 DEVICE-DETECTED: CA_PARITY {} DATA_PARITY {}", TOTAL_DET_CA.load(Ordering::SeqCst), TOTAL_DET_DATA.load(Ordering::SeqCst));
            println!("HBM3 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
