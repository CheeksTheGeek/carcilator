// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ONFI 5.2 6.31.4 training commands: Read DQ Training (62h), Write DQ Training Tx side (63h / 64h), DCC training by command (18h).
//! The expected data are typed here from Figure 6-51 (the example pattern 35h / 5Ah / 82h), not computed by the model's code.

use onfi::cfg::Cfg;
use onfi::checker::{ChkCfg, Rule};
use onfi::host::{Host, Knobs};
use onfi::spec::Iface;

fn sdr() -> Host {
    let mut h = Host::new(Cfg::new(), ChkCfg::default(), Knobs::default());
    h.ce_low();
    h.reset(0xFF);
    h.idle(1_000_000);
    h
}

/// Figure 6-51: with the mask 35h the pins DQ0, DQ2, DQ4 and DQ5 are inverted. DQ0 (inverted) shows 5Ah then 82h as
/// 1010 0101 1011 1110, DQ1 (not inverted) as 0101 1010 0100 0001: sixteen bits per pin, one per output byte.
const ROW_INV: &str = "1010010110111110";
const ROW_NON: &str = "0101101001000001";

fn figure_bytes() -> Vec<u8> {
    let inv = [0, 2, 4, 5];
    (0..16)
        .map(|k| {
            (0..8).fold(0u8, |a, x| {
                let row = if inv.contains(&x) { ROW_INV } else { ROW_NON };
                a | ((row.as_bytes()[k] - b'0') << x)
            })
        })
        .collect()
}

#[test]
fn read_dq_training_matches_figure_6_51() {
    let want = figure_bytes();
    let mut h = sdr();
    h.cmd(0x62);
    for b in [0x00u8, 0x35, 0x5A, 0x82] {
        h.addr(b);
    }
    // 20 bytes: the 16-byte pattern wraps
    let got = h.dout(20);
    assert_eq!(&got[..16], &want[..], "pattern");
    assert_eq!(&got[16..], &want[..4], "wrap");
    h.settle();
    assert!(h.rules_seen().is_empty(), "{:?}", h.rules_seen());
}

/// A different pattern, checked pin by pin against the rule of 6.31.4.2 (LSB first, inverted where the mask bit is 1).
#[test]
fn read_dq_training_every_mask_bit() {
    for pin in 0..8u32 {
        let mut h = sdr();
        h.cmd(0x62);
        for b in [0x00u8, 1 << pin, 0x0F, 0xC3] {
            h.addr(b);
        }
        let got = h.dout(16);
        for (k, g) in got.iter().enumerate() {
            let src = if k < 8 { 0x0F >> k & 1 } else { 0xC3 >> (k - 8) & 1 } as u8;
            for x in 0..8u32 {
                let want = if x == pin { src ^ 1 } else { src };
                assert_eq!((g >> x) & 1, want, "mask pin {pin} byte {k} DQ{x}");
            }
        }
    }
}

#[test]
fn write_dq_training_tx_roundtrip() {
    let mut h = sdr();
    assert_eq!(h.get_features(0x20)[2], 0x01, "FA 20h B2: 16-byte Write Training Tx data, 16-byte read pattern");
    let data: Vec<u8> = (0..16).map(|i| (i * 37 + 11) as u8).collect();
    h.cmd(0x63);
    h.addr(0x00);
    for &b in &data {
        h.din(b);
    }
    h.idle(100_000);
    h.cmd(0x64);
    h.addr(0x00);
    assert_eq!(h.dout(16), data);
    // the data size / pattern length fields are read only: Set Features keeps B2
    h.set_features(0x20, [0x01, 0x00, 0x1F, 0x00]);
    assert_eq!(h.get_features(0x20), vec![0x01, 0x00, 0x01, 0x00]);
    h.settle();
    assert!(h.rules_seen().is_empty(), "{:?}", h.rules_seen());
}

#[test]
fn dcc_training_by_command_18h() {
    let mut h = sdr();
    h.cmd(0x18);
    h.addr(0x00);
    let got = h.dout(64);
    assert_eq!(got.len(), 64);
    h.cmd(0x70);
    let sr = h.dout(1)[0];
    assert_eq!(sr & 0x01, 0, "DCC passes (SR[0] = 0)");
    h.settle();
    assert!(h.rules_seen().is_empty(), "{:?}", h.rules_seen());
}

/// The same commands in the NV-DDR2 interface (the data of 63h goes in as a DQS burst).
#[test]
fn training_in_nvddr2() {
    let mut cfg = Cfg::new();
    cfg.power_up = Iface::Sdr;
    let mut h = Host::new(cfg, ChkCfg::default(), Knobs::default());
    h.ce_low_now();
    h.reset(0xFF);
    h.select_mode(Iface::NvDdr2, 3);
    h.idle(1_000_000);
    let data: Vec<u8> = (0..16).map(|i| (i * 17 + 3) as u8).collect();
    h.cmd(0x63);
    h.addr(0x00);
    h.din_burst(&data);
    h.cmd(0x64);
    h.addr(0x00);
    assert_eq!(h.dout(16), data);
    h.cmd(0x62);
    for b in [0x00u8, 0x35, 0x5A, 0x82] {
        h.addr(b);
    }
    assert_eq!(h.dout(16), figure_bytes());
    h.settle();
    assert!(h.rules_seen().iter().all(|r| *r != Rule::BusyCmd), "{:?}", h.rules_seen());
    assert!(h.rules_seen().is_empty(), "{:?}", h.rules_seen());
}
