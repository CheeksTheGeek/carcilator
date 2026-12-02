// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JESD239F GDDR7 channel model (crate `gddr7`) as Carcilator foreign modules (docs/design/gddr7.md).
//!
//! `tools/gddr7/gen_shell.py` generates the channel module (the JEDEC pin names of one channel, PAM3 pins as a 2-bit level per pin) around
//!
//! * `Gddr7Channel` (`(* carc_foreign = "gddr7_carc::Gddr7Channel" *) module gddr7_core`): combinational (no `carc_clock`), evaluated on every
//!   input change, `io.time()` is the simulation time in ps (`timescale 1ps/1ps`). Inputs `reset_n`, `wck_t`, `wck_c`, `ca[4:0]` and the
//!   resolved `dq[21:0]` net (pin p = bits [2p+1:2p], p = 0..9 DQ, 10 DQE). Output `po[39:0]`: bits [21:0] the driven level code per pin,
//!   [32:22] output enable per pin, [34:33] ERR level code, [35] ERR enable, [36] RCK_t, [37] RCK_c, [38] RCK_t enable, [39] RCK_c enable (single-ended RCK: High-Z). The level code is the
//!   defined-here PAM3 pin encoding of docs/ref/gddr7/pinout.md: 11 = +1, 01 = 0, 00 = -1, 10 = unknown (X); an undriven net bit (z / x) is
//!   read as unknown. NRZ pins use 11 / 00.
//! * `Gddr7Codec`: a combinational helper for testbenches: the PAM3 burst encoder / decoder (crate `gddr7::pam3`) and the command frame
//!   composer (crate `gddr7::ca`), so that an SV controller does not re-implement the 2048-entry 11b7S table, CRC-9 and Table 75.
//!
//! Parameters of the channel: `TWCK_PS` (the operating WCK period), `DENSITY_GB` (4, 6, 8, 12, 16, 24, 32), `FAST_INIT_PS` (shortened tINIT1 /
//! tINIT2, 0 = the specification's 200 us / 4 ms),  Plusargs: `+GDDR7_STRICT` (the first violation is fatal), `+GDDR7_QUIET`,
//! `+GDDR7_UNINIT=x|zero|<hex>`, `+GDDR7_RCK_DEFECT=<n>` (test hook: a device whose RCK waveform is one step beyond the limit n of `gddr7::rck::RckDefect`, 1-based), `+GDDR7_PRINT_PER_RULE=<n>`. Every violation is printed as `GDDR7 VIOLATION [<instance>] GDDR7 <rule> violated
//! at ...`; the last instance prints `GDDR7 DEVICE-DETECTED: CRC(error) <a> PARITY(error) <b>` and `GDDR7 VIOLATIONS: <total>`.

#![allow(clippy::needless_range_loop)]

use carcilator_rt::foreign::{Foreign, Init, Io};
use gddr7::ca::*;
use gddr7::pam3::*;
use gddr7::{CheckMode, Config, Density, Device, Event, Level, PinsIn, Rule, Uninit};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET_CRC: AtomicU64 = AtomicU64::new(0);
static TOTAL_DET_PAR: AtomicU64 = AtomicU64::new(0);
static TOTAL_ECC_CORR: AtomicU64 = AtomicU64::new(0);
static TOTAL_ECC_UE: AtomicU64 = AtomicU64::new(0);

const PRINT_LIMIT: u64 = 400;
const PRINT_PER_RULE: u64 = 3;

fn plane(io: &Io<'_>, i: usize) -> (u64, u64) {
    let b = io.input(i);
    (b.val_plane().first().copied().unwrap_or(0), b.unk_plane().first().copied().unwrap_or(0))
}

fn bit_in(io: &Io<'_>, i: usize) -> Option<bool> {
    let (v, u) = plane(io, i);
    if u & 1 != 0 { None } else { Some(v & 1 != 0) }
}

fn lvl_code(l: Level) -> u64 {
    l.code2().map(|c| c as u64).unwrap_or(0b10)
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("gddr7: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("gddr7: instance {} has no output port `{n}`", init.instance))
}

/// One GDDR7 channel.
pub struct Gddr7Channel {
    dev: Device,
    name: String,
    reset_n: usize,
    wck_t: usize,
    wck_c: usize,
    ca: usize,
    dq: usize,
    po: usize,
    strict: bool,
    quiet: bool,
    print_per_rule: u64,
    violations: u64,
    det_crc: u64,
    det_par: u64,
    ecc_corr: u64,
    ecc_ue: u64,
    printed: u64,
    by_rule: std::collections::BTreeMap<String, (u64, u64)>,
    last_in: Option<PinsIn>,
    last_po: u64,
    finished: bool,
}

pub fn density_of(gb: i64) -> Density {
    match gb {
        4 => Density::Gb4,
        6 => Density::Gb6,
        8 => Density::Gb8,
        12 => Density::Gb12,
        16 => Density::Gb16,
        24 => Density::Gb24,
        32 => Density::Gb32,
        d => panic!("gddr7: DENSITY_GB {d} (want 4, 6, 8, 12, 16, 24 or 32)"),
    }
}

impl Foreign for Gddr7Channel {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let twck = init.param_int("TWCK_PS").unwrap_or(143) as u32;
        let density = density_of(init.param_int("DENSITY_GB").unwrap_or(16));
        let mut cfg = Config::new(twck, density).unwrap_or_else(|e| panic!("gddr7: {inst}: {e}"));
        if init.test_plusarg("GDDR7_STRICT") {
            cfg.options.check = CheckMode::Strict;
        }
        let fast = init.param_int("FAST_INIT_PS").unwrap_or(0).max(0) as u64;
        cfg.options.init.tinit1_ps = fast;
        cfg.options.init.tinit2_ps = fast;
        if let Some(u) = init.plusarg("GDDR7_UNINIT=") {
            cfg.options.uninit = match u {
                "x" | "X" => Uninit::X,
                "zero" | "0" => Uninit::Zero,
                h => Uninit::Pattern(u32::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or_else(|_| panic!("gddr7: {inst}: +GDDR7_UNINIT=x|zero|<hex>, got `{u}`"))),
            };
        }
        if let Some(s) = init.plusarg("GDDR7_FEAT=") {
            cfg.options.feat = gddr7::mgmt::Feat::parse(s).unwrap_or_else(|e| panic!("gddr7: {inst}: +GDDR7_FEAT: {e}"));
        }
        if let Some(d) = init.plusarg("GDDR7_RCK_DEFECT=").and_then(|v| v.trim().parse::<u32>().ok()).and_then(gddr7::rck::RckDefect::from_index) {
            // under Carcilator the pins are evaluated at input events, so "one step" is one nCK4 (4 WCK edges / tCK4 picoseconds): visible on the pins
            let scale = if d.in_ps() { 4 * cfg.twck_ps as i64 } else { 4 };
            cfg.options.rck_defect = Some((d, d.violating_delta() * scale));
        }
        LIVE.fetch_add(1, Ordering::SeqCst);
        Gddr7Channel {
            dev: Device::new(cfg),
            reset_n: idx_in(init, "reset_n"),
            wck_t: idx_in(init, "wck_t"),
            wck_c: idx_in(init, "wck_c"),
            ca: idx_in(init, "ca"),
            dq: idx_in(init, "dq"),
            po: idx_out(init, "po"),
            strict: init.test_plusarg("GDDR7_STRICT"),
            quiet: init.test_plusarg("GDDR7_QUIET"),
            print_per_rule: init.plusarg("GDDR7_PRINT_PER_RULE=").and_then(|s| s.trim().parse().ok()).unwrap_or(PRINT_PER_RULE),
            name: inst,
            violations: 0,
            det_crc: 0,
            det_par: 0,
            ecc_corr: 0,
            ecc_ue: 0,
            printed: 0,
            by_rule: std::collections::BTreeMap::new(),
            last_in: None,
            last_po: 0,
            finished: false,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let (cv, cu) = plane(io, self.ca);
        let (dv, du) = plane(io, self.dq);
        let mut p = PinsIn { reset_n: bit_in(io, self.reset_n), wck_t: bit_in(io, self.wck_t), wck_c: bit_in(io, self.wck_c), ..Default::default() };
        for i in 0..5 {
            p.ca[i] = if cu >> i & 1 != 0 { Level::X } else { Level::from_bit(cv >> i & 1 != 0) };
        }
        for i in 0..11 {
            let (v, u) = ((dv >> (2 * i)) as u8 & 3, (du >> (2 * i)) as u8 & 3);
            p.dq[i] = Level::from_planes(v, u);
        }
        if self.last_in == Some(p) {
            io.set_output(self.po, self.last_po);
            return;
        }
        self.last_in = Some(p);
        let out = self.dev.eval(io.time(), &p);
        let vs = self.dev.take_violations();
        for e in self.dev.take_events() {
            match e {
                Event::WriteCrc | Event::DppParity => self.det_crc += 1,
                Event::CaParity => self.det_par += 1,
                Event::EccCorrected => self.ecc_corr += 1,
                Event::EccUncorrectable => self.ecc_ue += 1,
            }
        }
        for v in &vs {
            // errors the device is meant to detect when a test injects them are counted apart
            if matches!(v.rule, Rule::crc_error | Rule::capar_error | Rule::dpp_error) {
                continue;
            }
            self.violations += 1;
            let e = self.by_rule.entry(v.rule.name().to_string()).or_insert((0, 0));
            e.0 += 1;
            if !self.quiet && self.printed < PRINT_LIMIT && e.1 < self.print_per_rule {
                e.1 += 1;
                self.printed += 1;
                io.print(&format!("GDDR7 VIOLATION [{}] {}\n", self.name, v));
            }
        }
        if self.strict
            && let Some(v) = self.dev.fatal()
            && !matches!(v.rule, Rule::crc_error | Rule::capar_error | Rule::dpp_error)
        {
            io.fatal(&format!("GDDR7 FATAL [{}] (+GDDR7_STRICT) {}", self.name, v));
        }
        let mut po = 0u64;
        for i in 0..11 {
            po |= lvl_code(out.dq[i]) << (2 * i);
            po |= ((out.dq_oe >> i & 1) as u64) << (22 + i);
        }
        po |= lvl_code(out.err) << 33;
        po |= (out.err_oe as u64) << 35;
        po |= ((out.rck_t == Level::P1) as u64) << 36;
        po |= ((out.rck_c == Level::P1) as u64) << 37;
        po |= (out.rck_oe as u64) << 38;
        po |= (out.rck_c_oe as u64) << 39;
        self.last_po = po;
        io.set_output(self.po, po);
    }
}

impl Drop for Gddr7Channel {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, (n, _)) in &self.by_rule {
            println!("GDDR7 RULE-COUNT [{}] {}: {}", self.name, rule, n);
        }
        TOTAL_VIOLATIONS.fetch_add(self.violations, Ordering::SeqCst);
        TOTAL_DET_CRC.fetch_add(self.det_crc, Ordering::SeqCst);
        TOTAL_DET_PAR.fetch_add(self.det_par, Ordering::SeqCst);
        TOTAL_ECC_CORR.fetch_add(self.ecc_corr, Ordering::SeqCst);
        TOTAL_ECC_UE.fetch_add(self.ecc_ue, Ordering::SeqCst);
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("GDDR7 DEVICE-DETECTED: CRC(error) {} PARITY(error) {}", TOTAL_DET_CRC.load(Ordering::SeqCst), TOTAL_DET_PAR.load(Ordering::SeqCst));
            println!("GDDR7 ECC: corrected {} uncorrectable {}", TOTAL_ECC_CORR.load(Ordering::SeqCst), TOTAL_ECC_UE.load(Ordering::SeqCst));
            println!("GDDR7 VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------- codec

/// The testbench helper: PAM3 burst encode / decode and command frame composition.
///
/// Inputs: `enc_d[255:0]` (8 lanes x 32 bits, lane l = bits [32l+31:32l]), `enc_md[1:0]` ({psn, sev}), `enc_crc`; output `enc_w[351:0]`
/// (pin p UI u = bits [2(16p+u)+1:2(16p+u)], the level code of the channel's `dq` pins). Input `dec_w[351:0]`; outputs `dec_d[255:0]`, `dec_f[7:0]`
/// = {md_ok, psn, sev, crc_present, crc_ok, data_ok} in bits [5:0] ([2:0] ...: bit0 data_ok, bit1 crc_ok, bit2 crc_present, bit3 sev, bit4 psn, bit5 md_ok).
/// Frames: `fr_row_kind`, `fr_row_a0/a1`, `fr_col_kind`, `fr_col_a0/a1`, `fr_cabi`, `fr_par` -> `fr_out[39:0]` (frame f cycle c pin p = bit
/// [20f + 5c + p]) and `fr_n` (1 or 2 frames).
pub struct Gddr7Codec {
    p: CodecPorts,
}

struct CodecPorts {
    enc_d: usize,
    enc_md: usize,
    enc_crc: usize,
    enc_dpp: usize,
    enc_w: usize,
    dec_w: usize,
    dec_d: usize,
    dec_f: usize,
    enc_nw: usize,
    dec_nw: usize,
    dec_nd: usize,
    dec_nf: usize,
    row_kind: usize,
    row_a0: usize,
    row_a1: usize,
    col_kind: usize,
    col_a0: usize,
    col_a1: usize,
    cabi: usize,
    par: usize,
    fr_out: usize,
    fr_n: usize,
}

fn words(io: &Io<'_>, i: usize, n: usize) -> Vec<u64> {
    let b = io.input(i);
    let v = b.val_plane();
    (0..n).map(|k| v.get(k).copied().unwrap_or(0)).collect()
}

fn row_of(kind: u64, a0: u64, a1: u64) -> RowCmd {
    match kind {
        1 => RowCmd::Act { bank: a0 as u8 & 15, row: a1 as u32 },
        2 => RowCmd::Mrs { mr: a0 as u8 & 63, op: a1 as u16 & 0xfff },
        3 => RowCmd::Ldff { b: a0 as u8 & 31, d: a1 as u16 & 0x7ff },
        4 => RowCmd::Prepb { bank: a0 as u8 & 15, drfm: a1 & 1 != 0 },
        5 => RowCmd::Preab,
        6 => RowCmd::Refpb { bank: a0 as u8 & 15 },
        7 => RowCmd::Refab { tr: a0 & 1 != 0 },
        8 => RowCmd::Rfmpb { bank: a0 as u8 & 15, drfm: a1 & 1 != 0 },
        9 => RowCmd::Rfmab,
        10 => RowCmd::Pde,
        11 => RowCmd::Sle,
        12 => RowCmd::Sre { tr: a0 & 1 != 0 },
        13 => RowCmd::Srse,
        14 => RowCmd::PdxSrx,
        15 => RowCmd::Cate,
        _ => RowCmd::Nop,
    }
}

fn col_of(kind: u64, a0: u64, a1: u64) -> ColCmd {
    match kind {
        1 => ColCmd::Ird { ira: a0 as u8 },
        2 => ColCmd::Rdtr,
        3 => ColCmd::Rdwtec,
        4 => ColCmd::Wrtr,
        5 => ColCmd::Rckstrt,
        6 => ColCmd::Rckstop,
        7 | 8 => ColCmd::Rd { bank: a0 as u8 & 15, col: a1 as u8 & 63, ap: kind == 8 },
        9 | 10 => ColCmd::Wr { bank: a0 as u8 & 15, col: a1 as u8 & 63, ap: kind == 10 },
        _ => ColCmd::Cnop { two: true },
    }
}

impl Foreign for Gddr7Codec {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        Gddr7Codec {
            p: CodecPorts {
                enc_d: idx_in(init, "enc_d"),
                enc_md: idx_in(init, "enc_md"),
                enc_crc: idx_in(init, "enc_crc"),
                enc_dpp: idx_in(init, "enc_dpp"),
                enc_w: idx_out(init, "enc_w"),
                dec_w: idx_in(init, "dec_w"),
                dec_d: idx_out(init, "dec_d"),
                dec_f: idx_out(init, "dec_f"),
                enc_nw: idx_out(init, "enc_nw"),
                dec_nw: idx_in(init, "dec_nw"),
                dec_nd: idx_out(init, "dec_nd"),
                dec_nf: idx_out(init, "dec_nf"),
                row_kind: idx_in(init, "fr_row_kind"),
                row_a0: idx_in(init, "fr_row_a0"),
                row_a1: idx_in(init, "fr_row_a1"),
                col_kind: idx_in(init, "fr_col_kind"),
                col_a0: idx_in(init, "fr_col_a0"),
                col_a1: idx_in(init, "fr_col_a1"),
                cabi: idx_in(init, "fr_cabi"),
                par: idx_in(init, "fr_par"),
                fr_out: idx_out(init, "fr_out"),
                fr_n: idx_out(init, "fr_n"),
            },
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        // encoder
        let dw = words(io, p.enc_d, 4);
        let mut d = [0u32; 8];
        for l in 0..8 {
            d[l] = (dw[l / 2] >> (32 * (l % 2))) as u32;
        }
        let md = plane(io, p.enc_md).0;
        // enc_dpp[0]: Data Path Protection coding (§7.8), enc_dpp[1]: invert the DPP parity bit (error injection)
        let dpp = plane(io, p.enc_dpp).0;
        let (dpp_on, dpp_bad) = (dpp & 1 != 0, dpp & 2 != 0);
        let w = if dpp_on {
            let par = dpp_parity(&d, md & 2 != 0, true) ^ dpp_bad;
            encode_pam3_dpp(&d, md & 1 != 0, md & 2 != 0, Some(par), plane(io, p.enc_crc).0 & 1 != 0)
        } else {
            encode_pam3(&d, Md { sev: md & 1 != 0, psn: md & 2 != 0 }, plane(io, p.enc_crc).0 & 1 != 0)
        };
        let mut out = [0u64; 6];
        for pin in 0..11 {
            for u in 0..16 {
                let bit = 2 * (16 * pin + u);
                let c = lvl_code(w[pin][u]);
                out[bit / 64] |= c << (bit % 64);
            }
        }
        io.set_output_planes(p.enc_w, &out, &[0; 6]);
        // decoder
        let ww = words(io, p.dec_w, 6);
        let un = io.input(p.dec_w).unk_plane().to_vec();
        let mut wire: Pam3Wire = [[Level::X; PAM3_UI]; 11];
        for pin in 0..11 {
            for u in 0..16 {
                let bit = 2 * (16 * pin + u);
                let v = (ww[bit / 64] >> (bit % 64)) as u8 & 3;
                let uk = (un.get(bit / 64).copied().unwrap_or(0) >> (bit % 64)) as u8 & 3;
                wire[pin][u] = Level::from_planes(v, uk);
            }
        }
        // dec_f bit 6 / 7 in DPP mode: the received parity bit / it matches the parity of the decoded data
        let (rx, mut dpp_f) = if dpp_on {
            let r = decode_pam3_dpp(&wire);
            let calc = dpp_parity(&r.rx.data, r.psn, true);
            let f = (r.parity.unwrap_or(false) as u64) << 6 | ((r.parity == Some(calc)) as u64) << 7;
            let mut rx = r.rx.clone();
            rx.md = r.sev.map(|s| Md { sev: s, psn: r.psn });
            (rx, f)
        } else {
            (decode_pam3(&wire), 0)
        };
        let mut dd = [0u64; 4];
        for l in 0..8 {
            dd[l / 2] |= (rx.data[l] as u64) << (32 * (l % 2));
        }
        io.set_output_planes(p.dec_d, &dd, &[0; 4]);
        let md = rx.md;
        let f = rx.data_ok as u64
            | (rx.crc_ok() as u64) << 1
            | (rx.crc_rx.is_some() as u64) << 2
            | (md.map(|m| m.sev).unwrap_or(false) as u64) << 3
            | (md.map(|m| m.psn).unwrap_or(false) as u64) << 4
            | (md.is_some() as u64) << 5
            | dpp_f;
        dpp_f = 0;
        let _ = dpp_f;
        io.set_output(p.dec_f, f);
        // NRZ burst encoder / decoder (DQ0..DQ7 = pins 0..7, DQE = pin 8; pin p beat u = bits [2(32p+u)+1:2(32p+u)], H = 11, L = 00)
        let emd = plane(io, p.enc_md).0;
        let nw = if dpp_on {
            let par = dpp_parity(&d, emd & 2 != 0, false) ^ dpp_bad;
            encode_nrz_dpp(&d, emd & 1 != 0, emd & 2 != 0, Some(par), plane(io, p.enc_crc).0 & 1 != 0)
        } else {
            encode_nrz(&d, Md { sev: emd & 1 != 0, psn: emd & 2 != 0 }, plane(io, p.enc_crc).0 & 1 != 0)
        };
        let mut nout = [0u64; 9];
        for pin in 0..9 {
            for u in 0..32 {
                let bit = 2 * (32 * pin + u);
                let l = if pin < 8 { nw.dq[pin][u] } else { nw.dqe[u] };
                nout[bit / 64] |= lvl_code(l) << (bit % 64);
            }
        }
        io.set_output_planes(p.enc_nw, &nout, &[0; 9]);
        let nww = words(io, p.dec_nw, 9);
        let nun = io.input(p.dec_nw).unk_plane().to_vec();
        let mut nwire = NrzWire { dq: [[Level::X; NRZ_BEATS]; 8], dqe: [Level::X; NRZ_BEATS] };
        for pin in 0..9 {
            for u in 0..32 {
                let bit = 2 * (32 * pin + u);
                let v = (nww[bit / 64] >> (bit % 64)) as u8 & 3;
                let uk = (nun.get(bit / 64).copied().unwrap_or(0) >> (bit % 64)) as u8 & 3;
                let l = Level::from_planes(v, uk);
                if pin < 8 {
                    nwire.dq[pin][u] = l;
                } else {
                    nwire.dqe[u] = l;
                }
            }
        }
        let (nrx, ndpp_f) = if dpp_on {
            let r = decode_nrz_dpp(&nwire);
            let calc = dpp_parity(&r.rx.data, r.psn == Some(true), false);
            let f = ((r.parity == Some(true)) as u64) << 6 | ((r.parity.is_some() && r.parity == Some(calc)) as u64) << 7;
            let mut rx = r.rx.clone();
            rx.md = r.sev.map(|s| Md { sev: s, psn: r.psn == Some(true) });
            (rx, f)
        } else {
            (decode_nrz(&nwire), 0)
        };
        let mut ndd = [0u64; 4];
        for l in 0..8 {
            ndd[l / 2] |= (nrx.data[l] as u64) << (32 * (l % 2));
        }
        io.set_output_planes(p.dec_nd, &ndd, &[0; 4]);
        let nmd = nrx.md;
        let nf = nrx.data_ok as u64
            | (nrx.crc_ok() as u64) << 1
            | (nrx.crc_rx.is_some() as u64) << 2
            | (nmd.map(|m| m.sev).unwrap_or(false) as u64) << 3
            | (nmd.map(|m| m.psn).unwrap_or(false) as u64) << 4
            | (nmd.is_some() as u64) << 5
            | ndpp_f;
        io.set_output(p.dec_nf, nf);
        // frames
        let row = row_of(plane(io, p.row_kind).0, plane(io, p.row_a0).0, plane(io, p.row_a1).0);
        let col = col_of(plane(io, p.col_kind).0, plane(io, p.col_a0).0, plane(io, p.col_a1).0);
        let fr = compose_pair(&row, &col, plane(io, p.cabi).0 & 1 != 0, plane(io, p.par).0 & 1 != 0);
        let mut bits = 0u64;
        for (f, frame) in fr.iter().enumerate().take(2) {
            for c in 0..4 {
                for pin in 0..5 {
                    if frame[c][pin] == Level::P1 {
                        bits |= 1 << (20 * f + 5 * c + pin);
                    }
                }
            }
        }
        io.set_output(p.fr_out, bits);
        io.set_output(p.fr_n, fr.len() as u64);
    }
}
