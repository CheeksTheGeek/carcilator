// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD326-4A LPDDR4X-NVM device model (crate `lpddr4x-nvm`) as a Carcilator foreign module (docs/design/lpddr4x-nvm.md LD1-LD2).
//!
//! `tools/lpddr4x-nvm/gen_shell.py` generates the die module with the JESD326-4A pins whose body instantiates
//! `(* carc_foreign = "lpddr4x_nvm_carc::NvmDevice" *) module lpddr4x_nvm_core` (no `carc_clock`: the model is COMBINATIONAL, evaluated on
//! every input change; `io.time()` is the simulation time). The inout pins are split by the shell: the core reads the resolved net and
//! drives `po0` / `po1` (value, unknown and output enable).
//!
//! * Parameters: `PROTO` (0 Legacy, 1 Modified, 2 Modified + PRE-ACTIVATE, 3 NVR), `BL` (0 BL16, 1 BL32, 2 both), `DENSITY_MB`, `RATE`,
//!   `TCK_PS`, `MSV_TRCD_NS`, `MSV_TRC_NS`, `MSV_TSPR_US`, `TIME_UNIT_FS` (the design's time precision in fs).
//! * Plusargs: `+NVM_STRICT` (the first violation is fatal), `+NVM_UNINIT=x|zero|ones|<hex byte>`, `+NVM_QUIET`, `+NVM_STATS`.
//! * Every violation is printed as `LPDDR4X-NVM VIOLATION [<instance>] <rule text>`; at the end each rule's count is printed as
//!   `LPDDR4X-NVM RULE-COUNT [<instance>] <rule id>: <n>` and the last instance prints `LPDDR4X-NVM VIOLATIONS: <total>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use lpddr4x_nvm::{BlSupport, Bits, CheckMode, Config, Device, PinsIn, PinsOut, ReadProto, Uninit, rules::Violation};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

/// The foreign device: one LPDDR4X-NVM die.
pub struct NvmDevice {
    dev: Device,
    name: String,
    ports: Ports,
    unit_fs: u64,
    strict: bool,
    quiet: bool,
    stats: bool,
    last_in: Option<PinsIn>,
    last_out: Option<PinsOut>,
    temp: Option<i64>,
    violations: u64,
    printed: u64,
    by_rule: std::collections::BTreeMap<String, (u64, u64)>,
    evals: u64,
    finished: bool,
}

struct Ports {
    devrst_n: usize,
    lp4rst_n: usize,
    temp_c: usize,
    ck_t: usize,
    cke: usize,
    cs: usize,
    ca: usize,
    dq: usize,
    dqs_t: usize,
    dqs_c: usize,
    spi_cs_n: usize,
    spi_ck: usize,
    spi_dq: usize,
    po0: usize,
    po1: usize,
}

fn plane0(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let v = b.val_plane().first().copied().unwrap_or(0) as u32;
    let u = b.unk_plane().first().copied().unwrap_or(0) as u32;
    Bits::new(v, u)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("lpddr4x-nvm: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("lpddr4x-nvm: instance {} has no output port `{n}`", init.instance))
}

impl Foreign for NvmDevice {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let rate = init.param_int("RATE").unwrap_or(3200) as u32;
        let tck_ps = init.param_int("TCK_PS").unwrap_or(625) as u32;
        let proto = match init.param_int("PROTO").unwrap_or(1) {
            0 => ReadProto::Legacy,
            1 => ReadProto::Modified,
            2 => ReadProto::ModifiedPre,
            _ => ReadProto::Nvr,
        };
        let bl = match init.param_int("BL").unwrap_or(0) {
            0 => BlSupport::Bl16,
            1 => BlSupport::Bl32,
            _ => BlSupport::Both,
        };
        let mbit = init.param_int("DENSITY_MB").unwrap_or(256) as u64;
        let mut cfg = Config::new(proto, bl, mbit, rate, tck_ps).unwrap_or_else(|e| panic!("lpddr4x-nvm: {inst}: {e}"));
        cfg.msv.trcd_ns = init.param_int("MSV_TRCD_NS").unwrap_or(30) as u32;
        cfg.msv.trc_ns = init.param_int("MSV_TRC_NS").unwrap_or(40) as u32;
        cfg.msv.tspr_us = init.param_int("MSV_TSPR_US").unwrap_or(100) as u32;
        if init.test_plusarg("NVM_STRICT") {
            cfg.opt.check = CheckMode::Strict;
        }
        if let Some(u) = init.plusarg("NVM_UNINIT=") {
            cfg.opt.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                "ones" => Uninit::Ones,
                h => Uninit::Pattern(u8::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("lpddr4x-nvm: {inst}: +NVM_UNINIT=x|zero|ones|<hex byte>, got `{u}`"))),
            };
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        NvmDevice {
            dev: Device::new(cfg),
            ports: Ports {
                devrst_n: idx_in(init, "devrst_n"),
                lp4rst_n: idx_in(init, "lp4rst_n"),
                temp_c: idx_in(init, "temp_c"),
                ck_t: idx_in(init, "ck_t"),
                cke: idx_in(init, "cke"),
                cs: idx_in(init, "cs"),
                ca: idx_in(init, "ca"),
                dq: idx_in(init, "dq"),
                dqs_t: idx_in(init, "dqs_t"),
                dqs_c: idx_in(init, "dqs_c"),
                spi_cs_n: idx_in(init, "spi_cs_n"),
                spi_ck: idx_in(init, "spi_ck"),
                spi_dq: idx_in(init, "spi_dq"),
                po0: idx_out(init, "po0"),
                po1: idx_out(init, "po1"),
            },
            unit_fs: init.param_int("TIME_UNIT_FS").unwrap_or(1000).max(1) as u64,
            strict: init.test_plusarg("NVM_STRICT"),
            quiet: init.test_plusarg("NVM_QUIET"),
            stats: init.test_plusarg("NVM_STATS"),
            name: inst,
            last_in: None,
            last_out: None,
            temp: None,
            violations: 0,
            printed: 0,
            by_rule: std::collections::BTreeMap::new(),
            evals: 0,
            finished: false,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.evals += 1;
        let p = &self.ports;
        let ck_t = plane0(io, p.ck_t);
        let pins = PinsIn {
            ck_t,
            ck_c: Bits::new(!ck_t.val & 1, ck_t.unk),
            cke: plane0(io, p.cke),
            cs: plane0(io, p.cs),
            ca: plane0(io, p.ca),
            dq: plane0(io, p.dq),
            dqs_t: plane0(io, p.dqs_t),
            dqs_c: plane0(io, p.dqs_c),
            lp4rst_n: plane0(io, p.lp4rst_n),
            devrst_n: plane0(io, p.devrst_n),
            spi_cs_n: plane0(io, p.spi_cs_n),
            spi_ck: plane0(io, p.spi_ck),
            spi_dq: plane0(io, p.spi_dq),
        };
        // simulation-control input: the die temperature in degrees C (255 = not controlled)
        let tin = io.input(p.temp_c);
        let tv = tin.val_plane().first().copied().unwrap_or(255) as i64;
        let tunk = tin.unk_plane().first().copied().unwrap_or(0);
        if tunk == 0 && tv != 255 && self.temp != Some(tv) {
            self.temp = Some(tv);
            self.dev.set_temperature_c(tv as i32);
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

impl NvmDevice {
    fn report(&mut self, io: &mut Io<'_>, vs: &[Violation]) {
        for v in vs {
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.id().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < PRINT_PER_RULE {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("LPDDR4X-NVM VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
        {
            io.fatal(&format!("LPDDR4X-NVM FATAL [{}] (+NVM_STRICT) {}", self.name, v));
        }
    }

    /// po0 = {ecco_oe[1:0], ecco_unk, ecco_val, dqs_oe[1:0], dqs_c_unk, dqs_c_val, dqs_t_unk, dqs_t_val (2 bits each), dq_oe, dq_unk, dq_val (16 bits)}
    /// po1 = {odt cs[15:0], odt ck[15:0], odt ca[15:0], int_oe, spi_dq_oe[3:0], spi_dq_unk[3:0], spi_dq_val[3:0]}
    fn drive(&mut self, io: &mut Io<'_>, out: &PinsOut) {
        let w = |b: Bits, n: u32| (b.val as u64 & ((1 << n) - 1), b.unk as u64 & ((1 << n) - 1));
        let (dqv, dqu) = w(out.dq, 16);
        let (dtv, dtu) = w(out.dqs_t, 2);
        let (dcv, dcu) = w(out.dqs_c, 2);
        let (ev, eu) = w(out.ecco, 2);
        let po0 = dqv
            | dqu << 16
            | (out.dq_oe as u64 & 0xffff) << 32
            | dtv << 48
            | dtu << 50
            | dcv << 52
            | dcu << 54
            | (out.dqs_oe as u64 & 3) << 56
            | ev << 58
            | eu << 60
            | (out.ecco_oe as u64 & 3) << 62;
        let (sv, su) = w(out.spi_dq, 4);
        let po1 = sv | su << 4 | (out.spi_dq_oe as u64 & 0xf) << 8 | (out.int_oe as u64) << 12 | (out.odt.ca as u64) << 16 | (out.odt.ck as u64) << 32 | (out.odt.cs as u64) << 48;
        io.set_output(self.ports.po0, po0);
        io.set_output(self.ports.po1, po1);
        self.last_out = Some(*out);
    }
}

impl Drop for NvmDevice {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("LPDDR4X-NVM RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        if self.stats {
            println!("LPDDR4X-NVM STATS [{}] foreign evals {} violations {}", self.name, self.evals, self.violations);
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("LPDDR4X-NVM VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
