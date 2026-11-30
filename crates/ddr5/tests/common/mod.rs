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
    let mut b = Bench::with_options(cfg, Options { init_div: 1000, ..Options::default() });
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
