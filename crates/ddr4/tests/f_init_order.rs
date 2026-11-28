// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Checks that must be judged where they take effect, not in the middle of the §3.3.1 initialization order
//! (MR3, MR6, MR5, MR4, MR2, MR1, MR0): MR(WR) with write CRC + DM, MR(combination) RTT_WR with the DLL off, and
//! tWR_CRC_DM as a time (WR to PRE, WRA to the next ACT) rather than as an MR0 code. Each has a positive test (the legal
//! sequence is clean) and a negative one (the genuine violation still fires). See docs/ref/ddr4/README.md (Resolved).

mod common;
use common::feat::*;
use common::*;
use ddr4::features::crc::write_frame;
use ddr4::{Density, Rule, Width};

const GRADES: [&str; 4] = ["DDR4-1600K", "DDR4-2400R", "DDR4-2933W", "DDR4-3200AA"];

/// A BL8 write with write CRC and DM both enabled (data + CRC frame); `ap` makes it a WRA. Returns the command cycle.
fn dm_write(h: &mut Harness, ap: bool) -> u64 {
    let dq = data8(Width::X8, 1);
    let f = write_frame(Width::X8, false, true, &dq, &[0xff; 8]);
    let beats: Vec<u32> = f.iter().map(|x| x.0).collect();
    let opts = WriteOpts {
        dm_n: Some(f.iter().map(|x| x.1).collect()),
        ..WriteOpts::default()
    };
    h.write(
        Cmd::Wr {
            bg: 0,
            ba: 0,
            col: 0,
            ap,
            bc4: Some(false),
        },
        &beats,
        &opts,
    )
}

// ---------------------------------------------------------------------------------------------------- MR(WR) / CRC + DM

#[test]
fn standard_init_with_crc_and_dm_is_clean_at_every_grade() {
    for bin in GRADES {
        // crc_h initialises in the mandated order with CRC (MR2), DM (MR5) and the Table 24 latency (MR3): MR0 WR is last.
        let h = crc_h(Width::X8, true, false, bin);
        h.assert_clean();
        let tm = h.dev.timings();
        let twr = tm.t("tWR").nck;
        let twr_crc_dm = tm.t("tWR_CRC_DM").nck;
        assert!(h.dev.latency().wr as i64 >= twr, "{bin}: WR code covers tWR");
        if tm.column.rate() >= 2933 {
            // The case the old MR(WR) check could never satisfy: no WR code of Table 14 (max 26) reaches tWR_CRC_DM.
            assert!(twr_crc_dm > 26, "{bin}: tWR_CRC_DM {twr_crc_dm}");
            assert!((h.dev.latency().wr as i64) < twr_crc_dm, "{bin}");
        }
    }
}

#[test]
fn mr0_wr_below_wrmin_still_fires_with_crc_and_dm() {
    for bin in GRADES {
        let mut h = crc_h(Width::X8, true, false, bin);
        let twr = h.dev.timings().t("tWR").nck;
        // The largest WR code below tWR.
        let code = (0..9u32)
            .filter_map(|c| {
                let m = ddr4::mr::meaning(
                    ddr4::mr::field(0, "WR and RTP"),
                    set(0, 0, "WR and RTP", c),
                )
                .unwrap();
                let wr: i64 = m[3..].split(',').next().unwrap().parse().unwrap();
                (wr < twr).then_some((wr, c))
            })
            .max()
            .unwrap()
            .1;
        h.mrs_set(0, |op| set(op, 0, "WR and RTP", code));
        assert!(h.rules().contains(&Rule::mr_wr), "{bin}: {}", h.fmt_viol());
    }
}

#[test]
fn twr_crc_dm_is_a_time_wr_to_pre() {
    for bin in GRADES {
        for bad in [false, true] {
            let mut h = crc_h(Width::X8, true, false, bin);
            h.open(0, 0, 1);
            let c = dm_write(&mut h, false);
            let end = c + h.dev.latency().wl() as u64 + 4;
            let need = h.dev.timings().t("tWR_CRC_DM").nck as u64;
            h.at_cycle(end + need - bad as u64, Cmd::Pre { bg: 0, ba: 0 });
            h.des(40);
            if bad {
                assert_eq!(h.rules(), [Rule::tWR_CRC_DM].into(), "{bin}: {}", h.fmt_viol());
            } else {
                h.assert_clean();
            }
        }
    }
}

#[test]
fn twr_crc_dm_bounds_the_internal_precharge_of_wra() {
    for bin in GRADES {
        for bad in [false, true] {
            let mut h = crc_h(Width::X8, true, false, bin);
            h.open(0, 0, 1);
            let c = dm_write(&mut h, true);
            let lat = *h.dev.latency();
            let tm = h.dev.timings().clone();
            let end = c + lat.wl() as u64 + 4;
            // The device's own precharge starts after the later of the programmed WR and tWR_CRC_DM; the ACT follows tRP.
            let rec = (lat.wr).max(tm.t("tWR_CRC_DM").nck) as u64;
            let act = end + rec + tm.core.trp.nck as u64;
            h.at_cycle(
                act - bad as u64,
                Cmd::Act {
                    bg: 0,
                    ba: 0,
                    row: 3,
                },
            );
            h.des(8);
            if bad {
                assert_eq!(h.rules(), [Rule::tDAL].into(), "{bin}: {}", h.fmt_viol());
            } else {
                h.assert_clean();
            }
        }
    }
}

#[test]
fn wra_without_dm_keeps_the_plain_programmed_wr() {
    // CRC alone: tWR_CRC_DM does not replace tWR, the internal precharge keeps the programmed WR (no over-application).
    for bin in GRADES {
        let mut h = crc_h(Width::X8, false, false, bin);
        h.open(0, 0, 1);
        let dq = data8(Width::X8, 1);
        let f = write_frame(Width::X8, false, false, &dq, &[]);
        let beats: Vec<u32> = f.iter().map(|x| x.0).collect();
        let c = h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: true,
                bc4: Some(false),
            },
            &beats,
            &WriteOpts::default(),
        );
        let lat = *h.dev.latency();
        let end = c + lat.wl() as u64 + 4;
        let act = end + lat.wr as u64 + h.dev.timings().core.trp.nck as u64;
        h.at_cycle(
            act,
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 3,
            },
        );
        h.des(8);
        h.assert_clean();
    }
}

// ---------------------------------------------------------------------------------------------------- MR(combination) RTT_WR / DLL

/// §3.3.1 order with RTT_WR set in MR2 and the DLL enabled by MR1 afterwards: the combination never takes effect.
#[test]
fn rtt_wr_before_dll_enable_in_the_standard_order_is_clean() {
    for bin in ["DDR4-1600K", "DDR4-2400R", "DDR4-3200AA"] {
        let mut h = Harness::with_features(Width::X8, Density::Gb8, bin);
        h.init(&MrSetup {
            rtt_wr: 1,
            ..MrSetup::default()
        });
        h.assert_clean();
        assert_eq!(h.dev.mode_registers().rtt_wr(), 1);
        // And a write with dynamic ODT is clean as well.
        h.open(0, 0, 1);
        let c = h.write(wr(false), &data8(Width::X8, 2), &WriteOpts::default());
        let end = c + h.dev.latency().wl() as u64 + 4;
        h.until(end + 60);
        h.assert_clean();
    }
}

#[test]
fn a_write_with_rtt_wr_while_the_dll_is_off_fires() {
    let dll_off_write = |rtt_wr_after: u32| {
        let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-1600K");
        h.init(&MrSetup {
            rtt_wr: 1,
            ..MrSetup::default()
        });
        h.assert_clean();
        h.mrs_set(2, |op| set(op, 2, "RTT_WR", rtt_wr_after));
        h.mrs_set(1, |op| op & !1); // DLL off
        // No MR(combination) at either MRS, whatever the order; the MRS pair may raise unrelated DLL-off rules.
        assert!(!h.rules().contains(&Rule::mr_combination), "{}", h.fmt_viol());
        h.open(0, 0, 1);
        h.write(wr(false), &data8(Width::X8, 2), &WriteOpts::default());
        h.des(40);
        h
    };
    // RTT_WR still selected when the write is registered with the DLL off (§5.3.1): the violation.
    let h = dll_off_write(1);
    assert!(h.rules().contains(&Rule::mr_combination), "{}", h.fmt_viol());
    // RTT_WR = 000 (the legal DLL-off setting): the write is not a dynamic ODT write.
    let h = dll_off_write(0);
    assert!(!h.rules().contains(&Rule::mr_combination), "{}", h.fmt_viol());
}
