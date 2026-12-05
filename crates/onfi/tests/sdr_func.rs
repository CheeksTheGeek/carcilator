// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SDR functional tests: the target answers the command set and the checker stays silent on a clean host (every gap at its limit).

use onfi::cfg::Cfg;
use onfi::checker::{ChkCfg, Rule};
use onfi::host::{Host, Knobs};
use onfi::nand::crc16;
use onfi::spec::Iface;

fn host(mode: u32) -> Host {
    let mut h = Host::new(Cfg::new(), ChkCfg::default(), Knobs::default());
    h.ce_low();
    h.reset(0xFF);
    if mode != 0 {
        h.select_mode(Iface::Sdr, mode);
    }
    h
}

fn clean(h: &mut Host) {
    h.settle();
    assert_eq!(h.violations(), vec![] as Vec<Rule>, "{:#?}", h.sim.chk.violations());
}

#[test]
fn reset_and_status() {
    for mode in 0..6 {
        let mut h = host(mode);
        h.reset(0xFF);
        let s = h.status();
        assert_eq!(s & 0x60, 0x60, "mode {mode} status {s:#x}");
        clean(&mut h);
    }
}

#[test]
fn read_id_and_param_page() {
    let mut h = host(0);
    h.reset(0xFF);
    assert_eq!(h.read_id(0x20, 4), b"ONFI");
    h.cmd(0xEC);
    h.addr(0x00);
    h.wait_ready();
    let p = h.dout(256);
    assert_eq!(&p[0..4], b"ONFI");
    assert_eq!(u16::from_le_bytes([p[254], p[255]]), crc16(&p[..254]));
    clean(&mut h);
}

#[test]
fn program_read_erase_roundtrip() {
    for mode in [0, 3, 5] {
        let mut h = host(mode);
        h.reset(0xFF);
        let data: Vec<u8> = (0..32u32).map(|i| (i * 7 + 3) as u8).collect();
        // erase block 1 (row = block * pages_per_block)
        h.cmd(0x60);
        for b in [8u8, 0, 0] {
            h.addr(b);
        }
        h.cmd(0xD0);
        h.wait_ready();
        assert_eq!(h.status() & 1, 0);
        // program page 8 + 2
        h.cmd(0x80);
        for b in [0u8, 0, 10, 0, 0] {
            h.addr(b);
        }
        for &d in &data {
            h.din(d);
        }
        h.cmd(0x10);
        h.wait_ready();
        // read it back
        h.cmd(0x00);
        for b in [0u8, 0, 10, 0, 0] {
            h.addr(b);
        }
        h.cmd(0x30);
        h.wait_ready();
        let got = h.dout(32);
        assert_eq!(got, data, "mode {mode}");
        // change read column
        h.cmd(0x05);
        h.addr(4);
        h.addr(0);
        h.cmd(0xE0);
        let got = h.dout(8);
        assert_eq!(got, data[4..12].to_vec());
        clean(&mut h);
    }
}

#[test]
fn features_roundtrip() {
    let mut h = host(0);
    h.reset(0xFF);
    h.set_features(0x80, [1, 2, 3, 4]);
    assert_eq!(h.get_features(0x80), vec![1, 2, 3, 4]);
    clean(&mut h);
}
