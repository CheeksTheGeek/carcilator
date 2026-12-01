// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD235D HBM2 / HBM2E (and JESD235 HBM1) channel model (crate `hbm2`) as a Carcilator foreign module (docs/design/hbm2.md H1-H3).
//!
//! `tools/hbm2/gen_shell.py` generates, per configuration, a channel module with the JEDEC pin names whose body instantiates
//! `(* carc_foreign = "hbm2_carc::Hbm2Channel" *) module hbm2_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every input
//! change; `io.time()` is the simulation time). The bidirectional pins (DQ, DM, DBI, PAR, RD) are split by the shell: the core reads the
//! resolved net and drives value + unknown + output enable.
//!
//! * Parameters: `VARIANT` (2 = HBM2/HBM2E, 1 = HBM1), `PCMODE` (1 = pseudo channel mode), `ORG_IDX` (index into `hbm2::ORGS`), `GRADE_X10`
//!   (bin data rate x 10: 10 16 20 24 28 32 36), `TCK_PS` (operating tCK, a multiple of 4 ps >= the bin's tCK(min)), `CHANNEL` (0 = a .. 7 = h),
//!   `TIME_UNIT_FS`, `FAST_RESET_PS` / `FAST_TINIT3_PS` (shortened power-up waits, DEFINED HERE; 0 = the Table 7 values), `OVERRIDES` (a string
//!   `name=value;name=value` of defined-here timing overrides, ps or nCK as printed).
//! * Plusargs: `+HBM2_STRICT`, `+HBM2_QUIET`, `+HBM2_UNINIT=x|zero|<hex>`, `+HBM2_STATS`, `+HBM2_TRACE=<from_ps>,<to_ps>`,
//!   `+HBM2_FAST_INIT=<reset_ps>,<tinit3_ps>`, `+HBM2_PRINT_PER_RULE=<n>`.
//! * Every violation is printed as `HBM2 VIOLATION [<instance>] HBM2 <rule> violated at ...`; the last instance to finish prints
//!   `HBM2 DEVICE-DETECTED: CA_PARITY <a> DATA_PARITY <b>` and `HBM2 VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use hbm2::{Bits, Channel, CheckMode, Config, Mode, Options, Owner, PinsIn, PinsOut, Uninit, Variant, Violation};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET_CA: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET_DATA: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

/// Input port indices.
struct InPorts {
    ck_t: usize,
    ck_c: usize,
    cke: usize,
    reset_n: usize,
    r: usize,
    c: usize,
    rr: usize,
    rc: usize,
    dq: usize,
    dm: usize,
    dbi: usize,
    par: usize,
    rd: usize,
    wdqs_t: usize,
    wdqs_c: usize,
    wrck: usize,
    wrst_n: usize,
    wsi: usize,
    select_wir: usize,
    capture_wr: usize,
    shift_wr: usize,
    update_wr: usize,
    temp_c: usize,
}

/// Output port indices: `dq_v/dq_x/dq_oe` (128 bits each) and the packed words `byt` (dm, dbi: v/x/oe 16 bits each), `misc0` (par, rd) and
/// `misc1` (strobes, errors, TEMP, CATTRIP, WSO).
struct OutPorts {
    dq_v: usize,
    dq_x: usize,
    dq_oe: usize,
    dm: usize,
    dbi: usize,
    misc0: usize,
    misc1: usize,
}

pub struct Hbm2Channel {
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

/// An input port as a four-state group (up to 128 bits).
fn bits_in(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let w = |p: &[u64], k: usize| p.get(k).copied().unwrap_or(0) as u128;
    Bits::new(w(v, 0) | w(v, 1) << 64, w(u, 0) | w(u, 1) << 64)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("hbm2: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("hbm2: instance {} has no output port `{n}`", init.instance))
}

fn pair(s: &str, what: &str, inst: &str) -> (u64, u64) {
    let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
    match (it.next(), it.next()) {
        (Some(Ok(a)), Some(Ok(b))) => (a, b),
        _ => panic!("hbm2: {inst}: {what}=<a>,<b>, got `{s}`"),
    }
}

/// `name=value;name=value` -> overrides.
pub fn parse_overrides(s: &str) -> Vec<(String, i64)> {
    s.split(';')
        .filter(|x| !x.trim().is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or_else(|| panic!("hbm2: override `{kv}` is not name=value"));
            (k.trim().to_string(), v.trim().parse::<i64>().unwrap_or_else(|_| panic!("hbm2: override `{kv}`: value is not an integer")))
        })
        .collect()
}

/// The channel configuration of the generated shell's parameters (also used by `hbm2_params`).
pub fn config_of(variant: u32, pcmode: u32, org_idx: usize, grade_x10: u32, tck_ps: i64, mut o: Options) -> Result<Config, String> {
    let org = hbm2::ORGS.get(org_idx).ok_or_else(|| format!("ORG_IDX {org_idx} out of range"))?;
    let grade = format!("{}.{}G", grade_x10 / 10, grade_x10 % 10);
    let v = if variant == 1 { Variant::Hbm1 } else { Variant::Hbm2 };
    let m = if pcmode != 0 { Mode::PseudoChannel } else { Mode::Legacy };
    o.channel = o.channel.min(7);
    Config::new(v, m, org.name, &grade, tck_ps, o).map_err(|e| e.to_string())
}

impl Foreign for Hbm2Channel {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let tck_ps = init.param_int("TCK_PS").unwrap_or(1000);
        let mut o = Options::default();
        if init.test_plusarg("HBM2_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.channel = init.param_int("CHANNEL").unwrap_or(0) as u8;
        let mut fast = (init.param_int("FAST_RESET_PS").unwrap_or(0).max(0) as u64, init.param_int("FAST_TINIT3_PS").unwrap_or(0).max(0) as u64);
        if let Some(s) = init.plusarg("HBM2_FAST_INIT=") {
            fast = pair(s, "+HBM2_FAST_INIT", &inst);
        }
        if fast.0 != 0 && fast.1 != 0 {
            o.fast_init = fast;
        }
        if let Some(s) = init.param_str("OVERRIDES") {
            o.overrides = parse_overrides(s);
        }
        if let Some(u) = init.plusarg("HBM2_UNINIT=") {
            o.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(u8::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("hbm2: {inst}: +HBM2_UNINIT=x|zero|<hex byte>, got `{u}`"))),
            };
        }
        let cfg = config_of(
            init.param_int("VARIANT").unwrap_or(2) as u32,
            init.param_int("PCMODE").unwrap_or(1) as u32,
            init.param_int("ORG_IDX").unwrap_or(2) as usize,
            init.param_int("GRADE_X10").unwrap_or(20) as u32,
            tck_ps,
            o,
        )
        .unwrap_or_else(|e| panic!("hbm2: {inst}: {e}"));
        let mut ch = Channel::new(cfg);
        let trace = init.plusarg("HBM2_TRACE=").map(|s| pair(s, "+HBM2_TRACE", &inst));
        if trace.is_some() {
            ch.enable_trace();
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Hbm2Channel {
            ch,
            i: InPorts {
                ck_t: idx_in(init, "ck_t"),
                ck_c: idx_in(init, "ck_c"),
                cke: idx_in(init, "cke"),
                reset_n: idx_in(init, "reset_n"),
                r: idx_in(init, "r"),
                c: idx_in(init, "c"),
                rr: idx_in(init, "rr"),
                rc: idx_in(init, "rc"),
                dq: idx_in(init, "dq"),
                dm: idx_in(init, "dm"),
                dbi: idx_in(init, "dbi"),
                par: idx_in(init, "par"),
                rd: idx_in(init, "rd"),
                wdqs_t: idx_in(init, "wdqs_t"),
                wdqs_c: idx_in(init, "wdqs_c"),
                wrck: idx_in(init, "wrck"),
                wrst_n: idx_in(init, "wrst_n"),
                wsi: idx_in(init, "wsi"),
                select_wir: idx_in(init, "select_wir"),
                capture_wr: idx_in(init, "capture_wr"),
                shift_wr: idx_in(init, "shift_wr"),
                update_wr: idx_in(init, "update_wr"),
                temp_c: idx_in(init, "temp_c"),
            },
            o: OutPorts {
                dq_v: idx_out(init, "dq_v"),
                dq_x: idx_out(init, "dq_x"),
                dq_oe: idx_out(init, "dq_oe"),
                dm: idx_out(init, "dm_w"),
                dbi: idx_out(init, "dbi_w"),
                misc0: idx_out(init, "misc0"),
                misc1: idx_out(init, "misc1"),
            },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            tck_ps: tck_ps as u64,
            strict: init.test_plusarg("HBM2_STRICT"),
            quiet: init.test_plusarg("HBM2_QUIET"),
            stats: init.test_plusarg("HBM2_STATS"),
            trace,
            print_per_rule: init.plusarg("HBM2_PRINT_PER_RULE=").and_then(|s| s.trim().parse().ok()).unwrap_or(PRINT_PER_RULE),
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
            ck_t: bits_in(io, i.ck_t),
            ck_c: bits_in(io, i.ck_c),
            cke: bits_in(io, i.cke),
            reset_n: bits_in(io, i.reset_n),
            r: bits_in(io, i.r),
            c: bits_in(io, i.c),
            rr: bits_in(io, i.rr),
            rc: bits_in(io, i.rc),
            dq: bits_in(io, i.dq),
            dm: bits_in(io, i.dm),
            dbi: bits_in(io, i.dbi),
            par: bits_in(io, i.par),
            rd: bits_in(io, i.rd),
            wdqs_t: bits_in(io, i.wdqs_t),
            wdqs_c: bits_in(io, i.wdqs_c),
            wrck: bits_in(io, i.wrck),
            wrst_n: bits_in(io, i.wrst_n),
            wsi: bits_in(io, i.wsi),
            select_wir: bits_in(io, i.select_wir),
            capture_wr: bits_in(io, i.capture_wr),
            shift_wr: bits_in(io, i.shift_wr),
            update_wr: bits_in(io, i.update_wr),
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
                        io.fatal(&format!("HBM2 [{}] the first CK period is {} ps but TCK_PS = {} ps: TIME_UNIT_FS = {} is not the design's time precision", self.name, period_ps, want, self.unit_fs));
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
                    io.print(&format!("HBM2 TRACE [{}] {}\n", self.name, l));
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

impl Hbm2Channel {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            if v.rule.owner() == Owner::Detect {
                if v.rule == hbm2::Rule::ca_parity_error {
                    self.det_ca += 1;
                } else {
                    self.det_data += 1;
                }
                continue;
            }
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.id().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("HBM2 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.ch.fatal()
            && v.rule.owner() == Owner::Check
        {
            io.fatal(&format!("HBM2 FATAL [{}] (+HBM2_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let w = |b: u128| [b as u64, (b >> 64) as u64];
        let unk = out.dq.unk;
        io.set_output_planes(self.o.dq_v, &w(out.dq.val & !unk), &[0, 0]);
        io.set_output_planes(self.o.dq_x, &w(unk), &[0, 0]);
        io.set_output_planes(self.o.dq_oe, &w(out.dq_oe), &[0, 0]);
        let m = |b: Bits, n: u32| (b.val & ((1u128 << n) - 1), b.unk & ((1u128 << n) - 1));
        let pack3 = |b: Bits, oe: u128, n: u32| -> u64 {
            let (v, u) = m(b, n);
            (v as u64 & ((1 << n) - 1)) | (u as u64) << 16 | ((oe & ((1u128 << n) - 1)) as u64) << 32
        };
        io.set_output(self.o.dm, pack3(out.dm, out.dm_oe, 16));
        io.set_output(self.o.dbi, pack3(out.dbi, out.dbi_oe, 16));
        let (pv, pu) = m(out.par, 4);
        let (rv, ru) = m(out.rd, 8);
        let misc0 = pv as u64 | (pu as u64) << 4 | ((out.par_oe & 15) as u64) << 8 | (rv as u64) << 12 | (ru as u64) << 20 | ((out.rd_oe & 0xff) as u64) << 28;
        io.set_output(self.o.misc0, misc0);
        let (rt, _) = m(out.rdqs_t, 4);
        let (rc, _) = m(out.rdqs_c, 4);
        let (de, _) = m(out.derr, 4);
        let (ae, _) = m(out.aerr, 1);
        let (tp, _) = m(out.temp, 3);
        let (ct, _) = m(out.cattrip, 1);
        let wso = out.wso.level().unwrap_or(false) as u64;
        let misc1 = rt as u64 | (rc as u64) << 4 | (de as u64) << 8 | (ae as u64) << 12 | (tp as u64) << 13 | (ct as u64) << 16 | wso << 17 | (out.rdqs_oe as u64) << 18 | (out.hiz as u64) << 19;
        io.set_output(self.o.misc1, misc1);
        self.last_out = Some(*out);
    }
}

impl Drop for Hbm2Channel {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("HBM2 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_DET_CA.fetch_add(self.det_ca, Ordering::SeqCst);
        TOTAL_DET_DATA.fetch_add(self.det_data, Ordering::SeqCst);
        if self.stats {
            println!("HBM2 STATS [{}] foreign evals {} violations {}", self.name, self.evals, self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("HBM2 DEVICE-DETECTED: CA_PARITY {} DATA_PARITY {}", TOTAL_DET_CA.load(Ordering::SeqCst), TOTAL_DET_DATA.load(Ordering::SeqCst));
            println!("HBM2 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
