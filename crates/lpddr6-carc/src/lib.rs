// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD209-6 LPDDR6 SDRAM device model (crate `lpddr6`) as a Carcilator foreign module (docs/design/lpddr6.md).
//!
//! `rtl/lpddr6_ref_ctrl/lpddr6_comp.sv` is the component module with the JEDEC pins (two sub-channels, `[1:0]` per pin of a
//! sub-channel, `DQ[23:0]` = {SC1 DQ[11:0], SC0 DQ[11:0]}, `CA[7:0]` = {SC1 CA[3:0], SC0 CA[3:0]}); it instantiates
//! `(* carc_foreign = "lpddr6_carc::Lpddr6Device" *) module lpddr6_core` (COMBINATIONAL: evaluated on every input change, `io.time()` is the
//! simulation time). The inout pins are split by the shell: the core reads the resolved net and drives `*_o` / `*_oe`.
//!
//! * Parameters: `DENSITY_GB`, `TCK_PS`, `TIME_UNIT_FS` (the design's time precision in fs, 1000 for `1ps/1ps`), `FAST_RESET_PS` /
//!   `FAST_CS_PS` (shortened power-up waits, 0 = the 200 us / 4 ms of Table 18), `STATIC_EFF`.
//! * Plusargs: `+LPDDR6_STRICT` (first violation fatal), `+LPDDR6_FAST_INIT=<reset_ps>,<cs_ps>`, `+LPDDR6_UNINIT=x|zero|<hex byte>`,
//!   `+LPDDR6_QUIET` (count, do not print each), `+LPDDR6_PRINT_PER_RULE=<n>` (default 3), `+LPDDR6_TRACE=<from_ps>,<to_ps>`.
//! * Output lines: `LPDDR6 VIOLATION [<inst>] <rule text>`, `LPDDR6 RULE-COUNT [<inst>] <rule>: <n>`, and at the end
//!   `LPDDR6 DEVICE-DETECTED: LINK <a> PARITY <b>` and `LPDDR6 VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use lpddr6::{Bits, CheckMode, Config, Device, Options, PinsIn, PinsOut, Rule, Uninit};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_LINK: AtomicU64 = AtomicU64::new(0);
static TOTAL_PARITY: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;

struct Ports {
    ck_t: usize,
    ck_c: usize,
    cs: usize,
    ca: usize,
    wck_t: usize,
    wck_c: usize,
    dq: usize,
    reset_n: usize,
    po_d: usize,
    po_e: usize,
}

pub struct Lpddr6Device {
    dev: Device,
    name: String,
    p: Ports,
    unit_fs: u64,
    strict: bool,
    quiet: bool,
    trace: Option<(u64, u64)>,
    print_per_rule: u64,
    violations: u64,
    printed: u64,
    by_rule: std::collections::BTreeMap<String, (u64, u64)>,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    finished: bool,
}

fn plane(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let v = b.val_plane().first().copied().unwrap_or(0) as u32;
    let u = b.unk_plane().first().copied().unwrap_or(0) as u32;
    Bits::new(v, u)
}
fn sub(b: Bits, lo: u32, n: u32) -> Bits {
    let m = (1u32 << n) - 1;
    Bits::new((b.val >> lo) & m, (b.unk >> lo) & m)
}
fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("lpddr6: instance {} has no input port `{n}`", init.instance))
}
fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("lpddr6: instance {} has no output port `{n}`", init.instance))
}
fn pair(s: &str, inst: &str, what: &str) -> (u64, u64) {
    let mut it = s.split(',').map(|x| x.trim().parse::<u64>());
    match (it.next(), it.next()) {
        (Some(Ok(a)), Some(Ok(b))) => (a, b),
        _ => panic!("lpddr6: {inst}: {what}=<a>,<b>, got `{s}`"),
    }
}

impl Foreign for Lpddr6Device {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let density = init.param_int("DENSITY_GB").unwrap_or(16) as u16;
        let tck_ps = init.param_int("TCK_PS").unwrap_or(2500) as u32;
        let mut o = Options::default();
        if init.test_plusarg("LPDDR6_STRICT") {
            o.check = CheckMode::Strict;
        }
        o.static_eff = init.param_int("STATIC_EFF").unwrap_or(0) != 0;
        o.clock_stop = init.param_int("CLOCK_STOP").unwrap_or(0) != 0;
        let mut fast = (init.param_int("FAST_RESET_PS").unwrap_or(0).max(0) as u64, init.param_int("FAST_CS_PS").unwrap_or(0).max(0) as u64);
        if let Some(s) = init.plusarg("LPDDR6_FAST_INIT=") {
            fast = pair(s, &inst, "+LPDDR6_FAST_INIT");
        }
        if fast.0 != 0 && fast.1 != 0 {
            o.fast_init = Some(fast);
        }
        if let Some(u) = init.plusarg("LPDDR6_UNINIT=") {
            o.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(u8::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("lpddr6: {inst}: bad +LPDDR6_UNINIT `{u}`"))),
            };
        }
        let cfg = Config::new(tck_ps, density, o).unwrap_or_else(|e| panic!("lpddr6: {inst}: {e}"));
        let mut dev = Device::new(cfg);
        let trace = init.plusarg("LPDDR6_TRACE=").map(|s| pair(s, &inst, "+LPDDR6_TRACE"));
        if trace.is_some() {
            dev.enable_trace();
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Lpddr6Device {
            dev,
            p: Ports {
                ck_t: idx_in(init, "ck_t"),
                ck_c: idx_in(init, "ck_c"),
                cs: idx_in(init, "cs"),
                ca: idx_in(init, "ca"),
                wck_t: idx_in(init, "wck_t"),
                wck_c: idx_in(init, "wck_c"),
                dq: idx_in(init, "dq"),
                reset_n: idx_in(init, "reset_n"),
                po_d: idx_out(init, "po_d"),
                po_e: idx_out(init, "po_e"),
            },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            strict: init.test_plusarg("LPDDR6_STRICT"),
            quiet: init.test_plusarg("LPDDR6_QUIET"),
            trace,
            print_per_rule: init.plusarg("LPDDR6_PRINT_PER_RULE=").and_then(|s| s.trim().parse().ok()).unwrap_or(3),
            name: inst,
            violations: 0,
            printed: 0,
            by_rule: std::collections::BTreeMap::new(),
            last_in: None,
            last_out: None,
            finished: false,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        let (ckt, ckc, cs, ca, wt, wc, dq) = (plane(io, p.ck_t), plane(io, p.ck_c), plane(io, p.cs), plane(io, p.ca), plane(io, p.wck_t), plane(io, p.wck_c), plane(io, p.dq));
        let mut pins = PinsIn::default();
        for s in 0..2u32 {
            let sc = &mut pins.sc[s as usize];
            sc.ck_t = sub(ckt, s, 1);
            sc.ck_c = sub(ckc, s, 1);
            sc.cs = sub(cs, s, 1);
            sc.ca = sub(ca, 4 * s, 4);
            sc.wck_t = sub(wt, s, 1);
            sc.wck_c = sub(wc, s, 1);
            sc.dq = sub(dq, 12 * s, 12);
        }
        pins.reset_n = plane(io, p.reset_n);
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
        if let Some((from, to)) = self.trace {
            for l in self.dev.take_trace() {
                if t_ps >= from && t_ps <= to {
                    io.print(&format!("LPDDR6 TRACE [{}] {}\n", self.name, l));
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

impl Lpddr6Device {
    fn report(&mut self, io: &mut Io<'_>, vs: &[lpddr6::Violation]) {
        for v in vs {
            // a CA parity error is detected by the DRAM (7.8.26) and counted apart from the controller-protocol violations when the
            // controller injects it on purpose (+LPDDR6_PARITY_OK); the default build of the reference controller never sends one.
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("LPDDR6 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
        {
            io.fatal(&format!("LPDDR6 FATAL [{}] (+LPDDR6_STRICT) {}", self.name, v));
        }
    }

    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let (mut dv, mut du, mut oe) = (0u64, 0u64, 0u64);
        let (mut rtv, mut rto, mut rcv, mut rco) = (0u64, 0u64, 0u64, 0u64);
        for s in 0..2 {
            let o = &out.sc[s];
            dv |= (o.dq.val as u64 & 0xfff) << (12 * s);
            du |= (o.dq.unk as u64 & 0xfff) << (12 * s);
            oe |= (o.dq_oe as u64 & 0xfff) << (12 * s);
            rtv |= (o.rdqs_t.val as u64 & 1) << s;
            rto |= (o.rdqs_t_oe as u64) << s;
            rcv |= (o.rdqs_c.val as u64 & 1) << s;
            rco |= (o.rdqs_c_oe as u64) << s;
        }
        io.set_output(self.p.po_d, dv | du << 24);
        io.set_output(self.p.po_e, oe | rtv << 24 | rto << 26 | rcv << 28 | rco << 30 | (out.alert as u64) << 32);
        self.last_out = Some(*out);
    }
}

impl Drop for Lpddr6Device {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("LPDDR6 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        let (l, p) = self.dev.detected();
        TOTAL_LINK.fetch_add(l, Ordering::SeqCst);
        TOTAL_PARITY.fetch_add(p, Ordering::SeqCst);
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("LPDDR6 DEVICE-DETECTED: LINK {} PARITY {}", TOTAL_LINK.load(Ordering::SeqCst), TOTAL_PARITY.load(Ordering::SeqCst));
            println!("LPDDR6 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}

#[allow(dead_code)]
fn _uses(_: Rule) {}
