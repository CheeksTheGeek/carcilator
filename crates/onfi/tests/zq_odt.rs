// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ONFI 5.2 ZQ Calibration (6.27, 6.28), ODT Configure (6.25) and the power-on defaults / reset retention of the channel ODT (FA 22h)
//! and internal VrefQ (FA 23h) features (6.31.5, 6.31.6): the device behaviour, the value / level rules ONFI-O1 and ONFI-O2 (the gap
//! rules ONFI-O3 and ONFI-V14 are in `sdr_rules.rs`: limit - 1 ps / limit / limit + 1 ps in every SDR mode).

use onfi::cfg::Cfg;
use onfi::checker::{ChkCfg, Rule};
use onfi::host::{Host, Knobs};
use onfi::spec::{Iface, NVDDR_TCK_PS};

fn sdr() -> Host {
    let mut h = Host::new(Cfg::new(), ChkCfg::default(), Knobs::default());
    h.ce_low();
    h.reset(0xFF);
    h.idle(1_000_000);
    h
}

fn ddr(iface: Iface, mode: u32) -> Host {
    let mut cfg = Cfg::new();
    let mut chk = ChkCfg::default();
    if iface == Iface::NvDdr3 {
        cfg.power_up = Iface::NvDdr3;
        chk.iface = Iface::NvDdr3;
    }
    if iface == Iface::NvDdr {
        let per = NVDDR_TCK_PS[mode as usize] + 2;
        chk.host_period = Some(per);
    }
    let mut h = Host::new(cfg, chk, Knobs::default());
    if iface == Iface::NvDdr {
        h.nv_per = chk_period(mode);
        h.ce_low_now();
        h.reset(0xFF);
        h.select_mode(iface, mode);
    } else if iface == Iface::NvDdr3 {
        h.ce_low_now();
        h.dqs_idle();
        h.cmd(0xFF);
        h.wait_ready();
        if mode != 0 {
            h.select_mode(iface, mode);
        }
    } else {
        h.ce_low_now();
        h.reset(0xFF);
        h.select_mode(iface, mode);
    }
    h.idle(1_000_000);
    h.finish();
    assert!(h.violations().is_empty(), "setup violated: {:?}", h.sim.chk.violations());
    h
}

fn chk_period(mode: u32) -> Option<u64> {
    Some(NVDDR_TCK_PS[mode as usize] + 2)
}

/// ODT Configure Rtt values: 0h .. 5h are legal (0h disabled, 1h .. 5h 150 / 100 / 75 / 50 / 30 Ohm), 6h .. Fh reserved, Rtt2[7:4] reserved 0h.
#[test]
fn odt_rtt_values_o2() {
    let legal = |r1: u8, r2: u8| (r1 >> 4) <= 5 && (r1 & 0xF) <= 5 && (r2 & 0xF) <= 5 && (r2 >> 4) == 0;
    for (r1, r2) in (0u8..=0xFF).map(|v| (v, 0x01u8)).chain((0u8..=0xFF).map(|v| (0x24u8, v))) {
        let mut h = sdr();
        h.odt_configure(0x00, [0x03, 0x00, r1, r2]);
        h.idle(200_000);
        h.cmd(0x70);
        h.dout(1);
        h.settle();
        let want: Vec<Rule> = if legal(r1, r2) { vec![] } else { vec![Rule::OdtRtt] };
        assert_eq!(h.rules_seen(), want, "Rtt1 {r1:#04x} Rtt2 {r2:#04x}");
    }
}

/// ONFI-O1: ODT Configure is not allowed in the NV-DDR interface; the same command is clean in SDR, NV-DDR2 and NV-DDR3.
#[test]
fn odt_not_in_nvddr_o1() {
    for mode in 0..6u32 {
        let mut h = ddr(Iface::NvDdr, mode);
        h.ce_high();
        h.idle(100_000);
        h.ce_low_now();
        h.odt_configure(0x00, [0x01, 0x00, 0x24, 0x01]);
        h.ce_high();
        h.settle();
        assert!(h.rules_seen().contains(&Rule::OdtIface), "NV-DDR mode {mode}: {:?}", h.rules_seen());
        assert_eq!(h.rules_seen().into_iter().filter(|r| *r != Rule::OdtIface).collect::<Vec<_>>(), vec![], "NV-DDR mode {mode}");
    }
    let mut h = sdr();
    h.odt_configure(0x00, [0x01, 0x00, 0x24, 0x01]);
    h.idle(200_000);
    h.settle();
    assert!(h.rules_seen().is_empty());
    for (iface, mode) in [(Iface::NvDdr2, 3u32), (Iface::NvDdr3, 11), (Iface::NvDdr3, 20)] {
        let mut h = ddr(iface, mode);
        h.odt_configure(0x00, [0x01, 0x00, 0x24, 0x01]);
        h.cmd(0x70);
        h.dout(1);
        h.ce_high();
        h.settle();
        assert!(h.rules_seen().is_empty(), "{iface:?} mode {mode}: {:?}", h.rules_seen());
        assert_eq!(h.sim.dev.nand.odt_cfg(), [0x01, 0x00, 0x24, 0x01], "{iface:?} mode {mode}: the doubled bytes are latched once");
    }
}

/// The ODT matrix defaults to 0000h and is retained across every reset (FFh, FCh, FAh).
#[test]
fn odt_default_and_retained_across_reset() {
    let mut h = sdr();
    assert_eq!(h.sim.dev.nand.odt_cfg(), [0; 4]);
    h.odt_configure(0x00, [0x05, 0x80, 0x35, 0x02]);
    h.idle(200_000);
    assert_eq!(h.sim.dev.nand.odt_cfg(), [0x05, 0x80, 0x35, 0x02]);
    for op in [0xFFu8, 0xFC, 0xFA] {
        h.cmd(op);
        h.wait_ready();
        assert_eq!(h.sim.dev.nand.odt_cfg(), [0x05, 0x80, 0x35, 0x02], "after {op:#04x}");
    }
    h.settle();
    assert!(h.rules_seen().is_empty(), "{:?}", h.rules_seen());
}

/// ZQ Calibration: the command, one LUN address cycle, then R/B_n is low tZQCL = 1 us (F9h) / tZQCS = 0.4 us (D9h) after tWB.
#[test]
fn zq_busy_time() {
    for (long, us) in [(true, 1_000_000u64), (false, 400_000)] {
        let mut h = sdr();
        h.zq(long);
        let b = h.sim.dev.nand.busy.expect("ZQ busy");
        assert_eq!(b.rise - b.fall, us, "long {long}");
        h.settle();
        assert!(h.rules_seen().is_empty(), "{:?}", h.rules_seen());
    }
    // a command in the middle of the ZQ busy is ONFI-C1
    let mut h = sdr();
    h.cmd(0xF9);
    h.addr(0x00);
    h.cmd(0x00);
    h.wait_ready();
    h.settle();
    assert_eq!(h.rules_seen(), vec![Rule::BusyCmd]);
}

/// FA 22h (channel ODT, 50 Ohm = 0110b) and FA 23h (internal VrefQ, 35 % of VccQ = 46h) have power-on defaults, are readable with Get
/// Features, and are retained across Reset (FFh), Synchronous Reset (FCh) and Reset LUN (FAh).
#[test]
fn features_22_23_defaults_and_retention() {
    let mut h = sdr();
    assert_eq!(h.get_features(0x22), vec![0x06, 0, 0, 0]);
    assert_eq!(h.get_features(0x23), vec![0x46, 0, 0, 0]);
    h.set_features(0x23, [0x50, 0, 0, 0]);
    h.set_features(0x22, [0x08, 0, 0, 0]);
    for op in [0xFFu8, 0xFC, 0xFA] {
        h.cmd(op);
        h.wait_ready();
        assert_eq!(h.get_features(0x23), vec![0x50, 0, 0, 0], "after {op:#04x}");
        assert_eq!(h.get_features(0x22), vec![0x08, 0, 0, 0], "after {op:#04x}");
    }
    h.settle();
    assert!(h.rules_seen().is_empty(), "{:?}", h.rules_seen());
}
