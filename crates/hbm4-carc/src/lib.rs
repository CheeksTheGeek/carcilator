// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD270-4A HBM4 channel model (crate `hbm4`) as a Carcilator foreign module (docs/design/hbm4.md HD1-HD3).
//!
//! `tools/hbm4/gen_shell.py` generates, per (stack, data rate), a channel module with the JEDEC pin names whose body instantiates
//! `(* carc_foreign = "hbm4_carc::Hbm4Device" *) module hbm4_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on every
//! input change; `io.time()` is the simulation time, the design is `timescale 1fs/1fs`). The bidirectional pins are split by the shell
//! (HD3): the core reads the resolved net and drives `*_o` + `*_oe`.
//!
//! * Parameters: `DIE_GB` (24/32), `HEIGHT` (4/8/12/16), `RATE_MBPS`, `TCK_FS`, `TIME_UNIT_FS`, `FAST_RESET_FS` / `FAST_INIT3_FS`
//!   (shortened power-up waits for simulation, 0 = the 200 us / 4 ms of Table 7), `SPHBM4` (1: the HBI channel of JESD330-4),
//!   `WDQS2DQ_I_PS`, `ERRTH`.
//! * Plusargs: `+HBM4_STRICT` (the first violation is fatal), `+HBM4_FAST_INIT=<reset_fs>,<init3_fs>`, `+HBM4_UNINIT=x|zero|<hex16>`,
//!   `+HBM4_STATS`, `+HBM4_QUIET`, `+HBM4_PRINT_PER_RULE=<n>`.
//! * Every violation is printed `HBM4 VIOLATION [<instance>] <rule text>`; the last instance to finish prints `HBM4 VIOLATIONS: <total>`
//!   and `HBM4 DEVICE-DETECTED: CAPAR(error) <n> DQPAR(error) <n> ECC(CE) <n> ECC(UE) <n>` (errors the device is supposed to detect).

use carcilator_rt::foreign::{Foreign, Init, Io};
use hbm4::{Bits, CheckMode, Config, Device, Options, PinsIn, PinsOut, Rule, Stack, Uninit, Variant, rules::Violation};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET: [AtomicU64; 4] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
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
    /// The lane repair and IEEE 1500 ports exist in the channel shell of an HBM4 stack only (not in the SPHBM4 internal channel): optional.
    ra: Option<usize>,
    rd: Option<usize>,
    wrck: Option<usize>,
    wrst_n: Option<usize>,
    wsi: Option<usize>,
    select_wir: Option<usize>,
    capture_wr: Option<usize>,
    shift_wr: Option<usize>,
    update_wr: Option<usize>,
}

/// Outputs, packed (the generated model sets every output on every evaluation):
/// `po_dq_v`, `po_dq_u`, `po_dq_oe` = DQ[63:0] value / unknown / output enable;
/// `po_m` = { dbi_v[7:0] @0, dbi_u @8, dbi_oe @16, ecc_v[3:0] @24, ecc_u @28, ecc_oe @32, sev_v[3:0] @36, sev_u @40, sev_oe @44,
///            dpar_v[1:0] @48, dpar_u @50, dpar_oe @52, ctl_drv @54, aerr_v @55, aerr_u @56, cattrip_v @57, cattrip_u @58 };
/// `po_s` = { rdqs_t_v[1:0] @0, rdqs_t_u @2, rdqs_c_v @4, rdqs_c_u @6, derr_v[1:0] @8, derr_u @10 }.
struct OutPorts {
    dq_v: usize,
    dq_u: usize,
    dq_oe: usize,
    m: usize,
    s: usize,
    /// po_w = { rd_v[3:0] @0, rd_u @4, rd_oe @8, wso @12 } (optional, as the input ports)
    w: Option<usize>,
}

/// One HBM4 channel.
pub struct Hbm4Device {
    dev: Device,
    name: String,
    i: InPorts,
    o: OutPorts,
    unit_fs: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    trace: Option<(u64, u64)>,
    print_per_rule: u64,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    violations: u64,
    det: [u64; 4],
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

fn opt(io: &Io<'_>, i: Option<usize>, d: Bits) -> Bits {
    i.map_or(d, |i| plane0(io, i))
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("hbm4: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("hbm4: instance {} has no output port `{n}`", init.instance))
}

/// Resolve the stack of the parameters.
pub fn stack_of(die_gb: i64, height: i64) -> Option<Stack> {
    Stack::ALL.iter().copied().find(|s| s.die_gb() as i64 == die_gb && s.height() as i64 == height)
}

impl Foreign for Hbm4Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let die = init.param_int("DIE_GB").unwrap_or(24);
        let height = init.param_int("HEIGHT").unwrap_or(8);
        let stack = stack_of(die, height).unwrap_or_else(|| panic!("hbm4: {inst}: DIE_GB {die} / HEIGHT {height} is not a stack of JESD270-4A Table 4"));
        let rate = init.param_int("RATE_MBPS").unwrap_or(6400) as u32;
        let tck_fs = init.param_int("TCK_FS").unwrap_or(Config::tck_of_rate(rate) as i64) as u64;
        let mut o = Options::default();
        if init.test_plusarg("HBM4_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.wdqs2dq_i_ps = init.param_int("WDQS2DQ_I_PS").unwrap_or(375) as u32;
        o.errth = init.param_int("ERRTH").unwrap_or(0).max(0) as u32;
        let mut fast = (init.param_int("FAST_RESET_FS").unwrap_or(0).max(0) as u64, init.param_int("FAST_INIT3_FS").unwrap_or(0).max(0) as u64);
        if let Some(s) = init.plusarg("HBM4_FAST_INIT=") {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(r)), Some(Ok(c))) => fast = (r, c),
                _ => panic!("hbm4: {inst}: +HBM4_FAST_INIT=<reset_fs>,<init3_fs>, got `{s}`"),
            }
        }
        if fast.0 != 0 && fast.1 != 0 {
            o.fast_init = Some(fast);
        }
        if let Some(u) = init.plusarg("HBM4_UNINIT=") {
            o.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(
                    u16::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("hbm4: {inst}: +HBM4_UNINIT=x|zero|<hex>, got `{u}`")),
                ),
            };
        }
        let variant = if init.param_int("SPHBM4").unwrap_or(0) != 0 { Variant::Sphbm4Hbi } else { Variant::Hbm4 };
        let cfg = Config::with_options(stack, rate, tck_fs, variant, o).unwrap_or_else(|e| panic!("hbm4: {inst}: {e}"));
        let mut dev = Device::new(cfg);
        let trace = init.plusarg("HBM4_TRACE=").map(|s| {
            let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
            match (it.next(), it.next()) {
                (Some(Ok(a)), Some(Ok(b))) => (a, b),
                _ => panic!("hbm4: {inst}: +HBM4_TRACE=<from_ps>,<to_ps>, got `{s}`"),
            }
        });
        if trace.is_some() {
            dev.enable_trace();
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Hbm4Device {
            dev,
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
                ra: init.input_index("ra"),
                rd: init.input_index("rd"),
                wrck: init.input_index("wrck"),
                wrst_n: init.input_index("wrst_n"),
                wsi: init.input_index("wsi"),
                select_wir: init.input_index("select_wir"),
                capture_wr: init.input_index("capture_wr"),
                shift_wr: init.input_index("shift_wr"),
                update_wr: init.input_index("update_wr"),
            },
            o: OutPorts {
                dq_v: idx_out(init, "po_dq_v"),
                dq_u: idx_out(init, "po_dq_u"),
                dq_oe: idx_out(init, "po_dq_oe"),
                m: idx_out(init, "po_m"),
                s: idx_out(init, "po_s"),
                w: init.output_index("po_w"),
            },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1).max(1) as u64,
            strict: init.test_plusarg("HBM4_STRICT"),
            quiet: init.test_plusarg("HBM4_QUIET"),
            stats: init.test_plusarg("HBM4_STATS"),
            trace,
            print_per_rule: init.plusarg("HBM4_PRINT_PER_RULE=").and_then(|s| s.trim().parse().ok()).unwrap_or(PRINT_PER_RULE),
            name: inst,
            last_in: None,
            last_out: None,
            violations: 0,
            det: [0; 4],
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
            ck_t: plane0(io, i.ck_t),
            ck_c: plane0(io, i.ck_c),
            reset_n: plane0(io, i.reset_n),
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
            ra: opt(io, i.ra, Bits::x(1)),
            rd: opt(io, i.rd, Bits::x(4)),
            wrck: opt(io, i.wrck, Bits::known(0)),
            wrst_n: opt(io, i.wrst_n, Bits::known(0)),
            wsi: opt(io, i.wsi, Bits::known(0)),
            select_wir: opt(io, i.select_wir, Bits::known(0)),
            capture_wr: opt(io, i.capture_wr, Bits::known(0)),
            shift_wr: opt(io, i.shift_wr, Bits::known(0)),
            update_wr: opt(io, i.update_wr, Bits::known(0)),
        };
        let tin = io.input(self.i.temp_c);
        let tv = tin.val_plane().first().copied().unwrap_or(25) as i64;
        let tunk = tin.unk_plane().first().copied().unwrap_or(0);
        if tunk == 0 && tv != 255 && self.temp_c != Some(tv) {
            self.temp_c = Some(tv);
            self.dev.set_temperature_c(tv as i32 - 40);
        }
        if self.last_in.as_ref() == Some(&pins)
            && let Some(out) = self.last_out
        {
            self.drive(io, &out);
            return;
        }
        self.last_in = Some(pins);
        let t_fs = io.time() * self.unit_fs;
        let out = self.dev.eval(t_fs, &pins);
        if let Some((from, to)) = self.trace {
            for l in self.dev.take_trace() {
                if t_fs / 1000 >= from && t_fs / 1000 <= to {
                    io.print(&format!("HBM4 TRACE [{}] {}\n", self.name, l));
                }
            }
        }
        let vs = self.dev.take_violations();
        if !vs.is_empty() {
            self.report(io, &vs);
        }
        for d in self.dev.take_detections() {
            match d.rule {
                Rule::ca_parity => self.det[0] += 1,
                Rule::data_parity => self.det[1] += 1,
                Rule::ecc_correctable => self.det[2] += 1,
                Rule::ecc_uncorrectable => self.det[3] += 1,
                _ => {}
            }
        }
        self.drive(io, &out);
    }
}

impl Hbm4Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("HBM4 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
        {
            io.fatal(&format!("HBM4 FATAL [{}] (+HBM4_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let w = |b: Bits, n: u32| (b.val & ((1u64 << n) - 1), b.unk & ((1u64 << n) - 1));
        let (dbv, dbu) = w(out.dbi, 8);
        let (ev, eu) = w(out.ecc, 4);
        let (sv, su) = w(out.sev, 4);
        let (pv, pu) = w(out.dpar, 2);
        let (av, au) = w(out.aerr, 1);
        let (cv, cu) = w(out.cattrip, 1);
        let po_m = dbv
            | dbu << 8
            | (out.dbi_oe & 0xff) << 16
            | ev << 24
            | eu << 28
            | (out.ecc_oe & 0xf) << 32
            | sv << 36
            | su << 40
            | (out.sev_oe & 0xf) << 44
            | pv << 48
            | pu << 50
            | (out.dpar_oe & 3) << 52
            | (out.ctl_drv as u64) << 54
            | av << 55
            | au << 56
            | cv << 57
            | cu << 58;
        let (tv, tu) = w(out.rdqs_t, 2);
        let (rv, ru) = w(out.rdqs_c, 2);
        let (dv, du) = w(out.derr, 2);
        let po_s = tv | tu << 2 | rv << 4 | ru << 6 | dv << 8 | du << 10;
        io.set_output(self.o.dq_v, out.dq.val);
        io.set_output(self.o.dq_u, out.dq.unk);
        io.set_output(self.o.dq_oe, out.dq_oe);
        io.set_output(self.o.m, po_m);
        io.set_output(self.o.s, po_s);
        if let Some(w) = self.o.w {
            let (rdv, rdu) = ((out.rd.val & !out.rd.unk) & 0xf, out.rd.unk & 0xf);
            io.set_output(w, rdv | rdu << 4 | (out.rd_oe & 0xf) << 8 | (out.wso.val & 1) << 12);
        }
        self.last_out = Some(*out);
    }
}

impl Drop for Hbm4Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("HBM4 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        for (total, n) in TOTAL_DET.iter().zip(self.det) {
            total.fetch_add(n, Ordering::SeqCst);
        }
        TOTAL_EVALS.fetch_add(self.evals, Ordering::SeqCst);
        if self.stats {
            println!("HBM4 STATS [{}] foreign evals {} violations {}", self.name, self.evals, self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!(
                "HBM4 DEVICE-DETECTED: CAPAR(error) {} DQPAR(error) {} ECC(CE) {} ECC(UE) {}",
                TOTAL_DET[0].load(Ordering::SeqCst),
                TOTAL_DET[1].load(Ordering::SeqCst),
                TOTAL_DET[2].load(Ordering::SeqCst),
                TOTAL_DET[3].load(Ordering::SeqCst)
            );
            println!("HBM4 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
