// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UTMI PHY + host bench against the Rust reference link (the packet-level device behind UTMI), FS and HS, 8- and 16-bit.

use usb::checker::CheckerCfg;
use usb::device::Device;
use usb::e2e::{E2eOpts, e2e_program};
use usb::line::Speed;
use usb::utmi::{PhyCfg, RustLink, UtmiBench, UtmiIn, UtmiOut};

fn run(hs: bool, width16: bool) -> (UtmiBench, RustLink, u64) {
    let dev = Device::bulk_loopback(hs);
    let mut link = RustLink::new(dev, width16);
    let prog = e2e_program(E2eOpts { hs, seed: 21, ..Default::default() });
    let mut bench = UtmiBench::new(PhyCfg { width16, ..Default::default() }, CheckerCfg::new(Speed::Fs), prog);
    let mut o = UtmiOut { tx_ready: true, line_state: 1, ..Default::default() };
    let mut i = UtmiIn { xcvr: 1, term: true, suspend_m: true, width16, ..Default::default() };
    let mut n = 0u64;
    while bench.result.is_none() && n < 12_000_000 {
        let i_next = link.clock(&o);
        let o_next = bench.clock(&i);
        i = i_next;
        o = o_next;
        n += 1;
    }
    bench.finish();
    (bench, link, n)
}

fn check(b: &UtmiBench, n: u64) {
    let r = b.result.clone();
    if !matches!(&r, Some(Ok(_))) {
        for l in b.phy.log.iter().rev().take(10) {
            eprintln!("{l}");
        }
    }
    let pv: Vec<String> = b.protocol_violations().iter().take(8).map(|v| v.to_string()).collect();
    let uv: Vec<String> = b.utmi_violations().iter().take(8).map(|v| v.to_string()).collect();
    assert!(matches!(&r, Some(Ok(_))), "host program: {r:?} after {n} cycles; protocol: {pv:?}; utmi: {uv:?}");
    assert!(pv.is_empty(), "{pv:?}");
    assert!(uv.is_empty(), "{uv:?}");
    eprintln!("{} cycles: {}", n, r.unwrap().unwrap());
}

#[test]
fn full_speed_8bit() {
    let (b, _l, n) = run(false, false);
    check(&b, n);
}

#[test]
fn full_speed_16bit() {
    let (b, _l, n) = run(false, true);
    check(&b, n);
}

#[test]
fn high_speed_8bit_with_chirp() {
    let (b, l, n) = run(true, false);
    assert!(l.is_hs());
    check(&b, n);
}

#[test]
fn high_speed_16bit_with_chirp() {
    let (b, l, n) = run(true, true);
    assert!(l.is_hs());
    check(&b, n);
}
