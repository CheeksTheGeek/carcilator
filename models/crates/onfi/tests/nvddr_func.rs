// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR functional tests: interface selection, status / ID / parameter page with the doubled bytes, Set / Get Features, program and
//! read round trip, in every timing mode, with the host at the nominal period and slightly slower; the checker must stay clean.

use onfi::cfg::Cfg;
use onfi::checker::{ChkCfg, Rule};
use onfi::host::{Host, Knobs};
use onfi::nand::crc16;
use onfi::spec::{Iface, NVDDR_TCK_PS};

pub fn host(mode: u32, extra_ps: u64) -> Host {
    let mut chk = ChkCfg::default();
    let per = NVDDR_TCK_PS[mode as usize] + extra_ps;
    if extra_ps != 0 {
        chk.host_period = Some(per);
    }
    let mut h = Host::new(Cfg::new(), chk, Knobs::default());
    if extra_ps != 0 {
        h.nv_per = Some(per);
    }
    h.ce_low_now();
    h.reset(0xFF);
    h.select_mode(Iface::NvDdr, mode);
    h
}

fn clean(h: &mut Host, what: &str) {
    h.settle();
    assert_eq!(h.violations(), vec![] as Vec<Rule>, "{what}: {:#?}", h.sim.chk.violations());
}

#[test]
fn nvddr_status_id_param() {
    for mode in 0..6u32 {
        for extra in [0u64, 2] {
            let mut h = host(mode, extra);
            let tag = format!("mode {mode} +{extra} ps");
            h.cmd(0x70);
            let s = h.dout(1)[0];
            assert_eq!(s & 0x60, 0x60, "{tag}");
            h.cmd(0x90);
            h.addr(0x20);
            assert_eq!(h.dout(4), b"ONFI", "{tag}");
            h.cmd(0xEC);
            h.addr(0);
            h.wait_ready();
            let p = h.dout(256);
            assert_eq!(&p[0..4], b"ONFI", "{tag}");
            assert_eq!(u16::from_le_bytes([p[254], p[255]]), crc16(&p[..254]), "{tag}");
            clean(&mut h, &tag);
        }
    }
}

#[test]
fn nvddr_program_read_roundtrip() {
    for mode in 0..6u32 {
        let mut h = host(mode, 2);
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
        clean(&mut h, &format!("mode {mode}"));
    }
}

#[test]
fn nvddr_set_features_doubled_bytes() {
    for mode in [0u32, 2, 5] {
        let mut h = host(mode, 0);
        h.set_features(0x80, [9, 8, 7, 6]);
        assert_eq!(h.get_features(0x80), vec![9, 8, 7, 6], "mode {mode}");
        clean(&mut h, &format!("mode {mode}"));
    }
}

#[test]
fn nvddr_mode_change_between_modes() {
    let mut h = host(0, 0);
    h.select_mode(Iface::NvDdr, 3);
    h.cmd(0x70);
    assert_eq!(h.dout(1)[0] & 0x60, 0x60);
    clean(&mut h, "0 -> 3");
}
