// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
use ddr5::bench::Bench;
use ddr5::command::{mpc, BankAddr};
use ddr5::{Config, Options, Rule, Violation, Width};

pub fn cfg(w: Width, grade: u32, bin: char) -> Config {
    Config::new(w, 16, grade, bin).unwrap()
}

pub fn bank(bg: u8, ba: u8) -> BankAddr {
    BankAddr { bg, ba }
}

/// Power up with the long waits divided by 1000 (defined here: simulation speed), run the mandatory init (DLL reset, ZQ calibration,
/// CL/WR/tRTP programming) and switch to 1N command timing when `one_n`. Returns an idle device with no violations pending.
pub fn ready_with(cfg: Config, one_n: bool, crc: bool) -> Bench {
    ready_full(cfg, one_n, crc, Options { init_div: 1000, ..Options::default() })
}

/// [`ready`] with explicit device options (`opt.init_div` should stay 1000).
pub fn ready_opt(cfg: Config, opt: Options) -> Bench {
    ready_full(cfg, true, false, Options { init_div: 1000, ..opt })
}

pub fn ready_full(cfg: Config, one_n: bool, crc: bool, opt: Options) -> Bench {
    let mut b = Bench::with_options(cfg, opt);
    b.power_up();
    b.mpc(mpc::DLL_RESET);
    b.idle(50);
    b.mpc(mpc::ZQ_START);
    let n = b.dev.nck("tZQCAL") + 4;
    b.idle(n);
    b.mpc(mpc::ZQ_LATCH);
    let n = b.dev.nck("tZQLAT") + 4;
    b.idle(n);
    // CL: the bin's CL; WR / tRTP codes covering tWR / tRTP
    let cl = cfg.bin_cl() as u8;
    let code = (cl - 22) / 2;
    b.mrw(0, code << 2);
    b.idle(50);
    let wr = b.dev.nck("tWR");
    let rtp = b.dev.nck("tRTP");
    let wrc = ddr5::mr::WR_CODES.iter().position(|&c| c >= wr).unwrap() as u8;
    let rtc = ddr5::mr::RTP_CODES.iter().position(|&c| c >= rtp).unwrap() as u8;
    b.mrw(6, wrc | (rtc << 4));
    b.idle(50);
    let c13 = ddr5::mr::MR13_TABLE.iter().position(|&(l, _, _)| l >= b.dev.nck("tCCD_L")).unwrap() as u8;
    b.mrw(13, c13);
    b.idle(50);
    if crc {
        b.mrw(50, 7);
        b.idle(50);
    }
    // single-cycle CS assertion for MPC, then 1N
    b.mrw(2, 0x10);
    b.idle(50);
    if one_n {
        b.mpc(mpc::SET_1N);
        b.idle(50);
    }
    let pending = b.dev.take_violations();
    assert!(pending.is_empty(), "init violations: {:?}", pending.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    b
}

pub fn ready(cfg: Config) -> Bench {
    ready_with(cfg, true, false)
}

pub fn has(v: &[Violation], r: Rule) -> bool {
    v.iter().any(|x| x.rule == r)
}

pub fn dump(v: &[Violation]) -> String {
    v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n")
}

/// A boundary case: `f(bad)` runs the scenario with `bad` = 0 (every limit exactly met) or 1 (the case's limit missed by one nCK)
/// and returns the violations the device reported.
pub struct Case {
    pub label: &'static str,
    /// The rules the negative must report (exactly this set).
    pub rules: Vec<Rule>,
    /// The negative cannot be expressed at the pins (see the case comment): only the positive is run.
    pub pos_only: bool,
    pub f: Box<dyn Fn(i64) -> Vec<Violation>>,
}

pub fn finish(mut b: Bench) -> Vec<Violation> {
    b.idle(120);
    b.run_until(b.rise(b.cyc));
    b.dev.take_violations()
}

pub fn x8() -> Config {
    cfg(Width::X8, 4800, 'B')
}

pub fn d16() -> Vec<u16> {
    (0..16).map(|i| (i * 7 + 3) as u16 & 0xff).collect()
}

/// The next command's cycle is `n` clocks after `c0` (the cycle of the earlier command, i.e. `b.cyc` taken just before it).
pub fn gap(b: &mut Bench, c0: i64, n: i64) {
    b.idle_to(c0 + n);
}

/// The hPPR programming time divisor of the PPR tests (defined here): tPGMa = 1 s / 1e6 = 1 us, tPGMb = 2 us.
pub const PPR_DIV: i64 = 1_000_000;

pub fn ppr_opts() -> Options {
    Options { ppr_div: PPR_DIV, ..Options::default() }
}

/// clocks covering `ps`
pub fn ck_ps(b: &Bench, ps: i64) -> i64 {
    (ps + b.tck - 1) / b.tck
}

/// MRW MR23 = `mr23` and the four guard keys, each MRW tMRD after the previous.
pub fn ppr_enter(b: &mut Bench, mr23: u8) {
    let k = b.dev.nck("tMRD");
    let c0 = b.cyc;
    b.mrw(23, mr23);
    gap(b, c0, k);
    for key in ddr5::ppr::GUARD_KEYS {
        let c0 = b.cyc;
        b.mrw(24, key);
        gap(b, c0, k);
    }
}

/// ACT to the fail row, the PPR write (`ap` = WRA) with all DQ low (select) or high, returns the cycle of the write.
pub fn ppr_write(b: &mut Bench, bk: BankAddr, row: u32, ap: bool, select: bool) -> i64 {
    let c0 = b.cyc;
    b.act(bk, row);
    let k = b.dev.nck("tRCD");
    gap(b, c0, k);
    let w = b.cyc;
    let m = ((1u32 << b.dev.config().width.bits()) - 1) as u16;
    let data = vec![if select { 0 } else { m }; 16];
    b.wr(bk, 0, ap, false, false, &data, None);
    w
}

/// MRR of register `ma`: the register byte from UI 8..15 of DQ0.
pub fn mr_read(b: &mut Bench, ma: u8) -> u8 {
    let t = b.mrr(ma);
    b.idle(100);
    let u = uis_at(b, t, 16);
    (8..16).fold(0u8, |a, k| a | (((u[k].0 & 1) as u8) << (k - 8)))
}

/// `n` ACT / PRE cycles to one bank at the minimum spacing (tRAS, tRC).
pub fn hammer(b: &mut Bench, bk: BankAddr, n: i64) {
    let (ras, rc) = (b.dev.nck("tRAS"), b.dev.nck("tRC"));
    for _ in 0..n {
        let c0 = b.cyc;
        b.act(bk, 5);
        gap(b, c0, ras);
        b.pre(bk);
        gap(b, c0, rc);
    }
}

/// Issue a read and return the DQ word of every UI (value, unknown mask, output-enable) after RL.
pub fn read_uis(b: &mut Bench, bk: ddr5::BankAddr, col: u32, alt: bool, n: usize) -> Vec<(u32, u32, u32)> {
    let t = b.rd(bk, col, false, alt);
    b.idle(100);
    uis_at(b, t, n)
}

pub fn uis_at(b: &Bench, tcmd: i64, n: usize) -> Vec<(u32, u32, u32)> {
    let start = tcmd + b.dev.rl() * b.tck;
    let ui = b.tck / 2;
    (0..n as i64)
        .map(|k| {
            let t = start + (k / 2) * b.tck + (k % 2) * ui;
            let (_, o) = b.log.iter().find(|(tt, _)| (*tt - t).abs() <= 1).expect("no eval at the UI time");
            (o.dq.val, o.dq.unk, o.dq_oe)
        })
        .collect()
}
