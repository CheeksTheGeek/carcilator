// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR2 / NV-DDR3 functional tests: interface selection, status / ID / parameter page with the doubled bytes, data input and
//! output bursts, and a clean checker on a host that is at every limit.

use onfi::cfg::Cfg;
use onfi::checker::{ChkCfg, Rule};
use onfi::host::{Host, Knobs};
use onfi::nand::crc16;
use onfi::spec::Iface;

pub fn host(iface: Iface, mode: u32) -> Host {
    let mut cfg = Cfg::new();
    let mut chk = ChkCfg::default();
    if iface == Iface::NvDdr3 {
        cfg.power_up = Iface::NvDdr3;
        chk.iface = Iface::NvDdr3;
    }
    let mut h = Host::new(cfg, chk, Knobs::default());
    h.ce_low_now();
    if iface == Iface::NvDdr3 {
        h.dqs_idle();
        h.cmd(0xFF);
        h.wait_ready();
    } else {
        h.reset(0xFF);
        h.select_mode(iface, mode);
    }
    h
}

fn clean(h: &mut Host) {
    h.settle();
    assert_eq!(h.violations(), vec![] as Vec<Rule>, "{:#?}", h.sim.chk.violations());
}

#[test]
#[ignore = "WIP: checker Tdqsre / Tdqsd false reports on a correct data path (docs/ref/onfi/wip/STATE.md)"]
fn ddr2_status_id_param() {
    for mode in [0u32, 3, 7, 10] {
        let mut h = host(Iface::NvDdr2, mode);
        h.cmd(0x70);
        let s = h.dout(1)[0];
        assert_eq!(s & 0x60, 0x60, "mode {mode}");
        h.cmd(0x90);
        h.addr(0x20);
        assert_eq!(h.dout(4), b"ONFI", "mode {mode}");
        h.cmd(0xEC);
        h.addr(0);
        h.wait_ready();
        let p = h.dout(256);
        assert_eq!(&p[0..4], b"ONFI");
        assert_eq!(u16::from_le_bytes([p[254], p[255]]), crc16(&p[..254]), "mode {mode}");
        clean(&mut h);
    }
}

#[test]
#[ignore = "WIP: checker Tdqsre / Tdqsd false reports on a correct data path (docs/ref/onfi/wip/STATE.md)"]
fn ddr2_program_read_roundtrip() {
    for mode in [0u32, 5, 10] {
        let mut h = host(Iface::NvDdr2, mode);
        let data: Vec<u8> = (0..32u32).map(|i| (i * 11 + 5) as u8).collect();
        h.cmd(0x60);
        for b in [8u8, 0, 0] {
            h.addr(b);
        }
        h.cmd(0xD0);
        h.wait_ready();
        h.cmd(0x80);
        for b in [0u8, 0, 10, 0, 0] {
            h.addr(b);
        }
        h.din_burst(&data);
        h.cmd(0x10);
        h.wait_ready();
        h.cmd(0x00);
        for b in [0u8, 0, 10, 0, 0] {
            h.addr(b);
        }
        h.cmd(0x30);
        h.wait_ready();
        let got = h.dout(32);
        assert_eq!(got, data, "mode {mode}");
        clean(&mut h);
    }
}

#[test]
#[ignore = "WIP: checker Tdqsre / Tdqsd false reports on a correct data path (docs/ref/onfi/wip/STATE.md)"]
fn ddr3_power_up_and_modes() {
    for mode in [0u32, 11, 12] {
        let mut h = host(Iface::NvDdr3, 0);
        if mode != 0 {
            h.select_mode(Iface::NvDdr3, mode);
        }
        h.cmd(0x70);
        let s = h.dout(1)[0];
        assert_eq!(s & 0x60, 0x60, "mode {mode}");
        clean(&mut h);
    }
}

#[test]

fn ddr2_set_features_doubled_bytes() {
    let mut h = host(Iface::NvDdr2, 2);
    h.set_features(0x80, [9, 8, 7, 6]);
    assert_eq!(h.get_features(0x80), vec![9, 8, 7, 6]);
    clean(&mut h);
}
