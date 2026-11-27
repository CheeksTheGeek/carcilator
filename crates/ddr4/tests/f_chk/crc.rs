// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the write-CRC rules (JESD79-4C §4.16, Table 170 notes 9-11/28-30).

use crate::common::feat::*;
use crate::common::*;
use ddr4::features::crc::write_frame;
use ddr4::{Rule, Width};

fn dm_frame(h: &Harness, bg: u32, ba: u32) -> (Vec<u32>, WriteOpts) {
    let _ = (h, bg, ba);
    let dq = data8(Width::X8, 1);
    let f = write_frame(Width::X8, false, true, &dq, &[0xff; 8]);
    (
        f.iter().map(|x| x.0).collect(),
        WriteOpts {
            dm_n: Some(f.iter().map(|x| x.1).collect()),
            ..WriteOpts::default()
        },
    )
}

/// CRC and DM enabled; a row open in BG0 BA0 and (for the tWTR cases) BG1 BA0 / BG0 BA1.
fn ready(extra_bank: Option<(u32, u32)>) -> Harness {
    let mut h = crc_h(Width::X8, true, false, "DDR4-2400R");
    h.open(0, 0, 1);
    if let Some((bg, ba)) = extra_bank {
        h.open(bg, ba, 1);
    }
    h
}

fn twtr(rule: Rule, name: &'static str, rd_bank: (u32, u32), bad: bool) -> Harness {
    let mut h = ready(Some(rd_bank));
    let (beats, opts) = dm_frame(&h, 0, 0);
    let c = h.write(wr(false), &beats, &opts);
    let lat = *h.dev.latency();
    let need = lat.cwl as u64 + 4 + h.dev.timings().t(name).nck as u64;
    let _ = rule;
    h.at_cycle(
        c + need - bad as u64,
        Cmd::Rd {
            bg: rd_bank.0,
            ba: rd_bank.1,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
    );
    h.des(60);
    h
}

pub fn cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    case!(Rule::tWR_CRC_DM, &[], |bad| {
        let mut h = ready(None);
        let (beats, opts) = dm_frame(&h, 0, 0);
        let c = h.write(wr(false), &beats, &opts);
        let lat = *h.dev.latency();
        let end = c + lat.wl() as u64 + 4;
        let need = h.dev.timings().t("tWR_CRC_DM").nck as u64;
        h.at_cycle(end + need - bad as u64, Cmd::Pre { bg: 0, ba: 0 });
        h.des(40);
        h
    });
    // The CRC of the received data against the received CRC (UI8): one flipped bit is an error.
    case!(Rule::crc_error, &[], |bad| {
        let mut h = crc_h(Width::X8, false, false, "DDR4-2400R");
        h.open(0, 0, 1);
        let dq = data8(Width::X8, 1);
        crc_write(&mut h, false, false, &dq, &[], |f| f[8].0 ^= bad as u32);
        h.des_x(40);
        h
    });
    case!(Rule::tWTR_S_CRC_DM, &[], |bad| twtr(
        Rule::tWTR_S_CRC_DM,
        "tWTR_S_CRC_DM",
        (1, 0),
        bad
    ));
    case!(Rule::tWTR_L_CRC_DM, &[], |bad| twtr(
        Rule::tWTR_L_CRC_DM,
        "tWTR_L_CRC_DM",
        (0, 1),
        bad
    ));
    v
}
