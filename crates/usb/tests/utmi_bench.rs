// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UTMI PHY + host bench against the Rust reference link (the packet-level device behind UTMI), FS and HS, 8- and 16-bit.

use periph::Rng;
use usb::checker::CheckerCfg;
use usb::device::Device;
use usb::host::{Host, HostCfg};
use usb::line::Speed;
use usb::utmi::{HostProgram, PhyBus, PhyCfg, RustLink, UtmiBench, UtmiIn, UtmiOut};

fn program(hs: bool) -> impl FnOnce(PhyBus) -> HostProgram {
    move |bus| {
        Box::pin(async move {
            let cfg = HostCfg { hs_capable: hs, ..Default::default() };
            let mut host = Host::new(bus, cfg);
            let sp = host.enumerate(5).await.map_err(|e| format!("enumeration: {e:?}"))?;
            let mps = if sp == Speed::Hs { 512 } else { 64 };
            let mut rng = Rng::new(21);
            for n in [1usize, 9, mps, mps + 3, 700] {
                let d: Vec<u8> = (0..n).map(|_| rng.byte()).collect();
                host.bulk_out(1, &d).await.map_err(|e| format!("bulk out {n}: {e:?}"))?;
                let b = host.bulk_in(1, n).await.map_err(|e| format!("bulk in {n}: {e:?}"))?;
                if b != d {
                    return Err(format!("loopback mismatch at {n} bytes"));
                }
            }
            host.run(1_000_000_000).await;
            Ok(format!("speed={sp:?} sof={} txn={} nak={} ping={} retry={}", host.stat_sof, host.stat_txn, host.stat_nak, host.stat_ping, host.stat_retry))
        })
    }
}

fn run(hs: bool, width16: bool) -> (UtmiBench, RustLink, u64) {
    let dev = Device::bulk_loopback(hs);
    let mut link = RustLink::new(dev, width16);
    let mut bench = UtmiBench::new(PhyCfg { width16, ..Default::default() }, CheckerCfg::new(Speed::Fs), program(hs));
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
    assert!(matches!(&r, Some(Ok(_))), "host program: {r:?} after {n} cycles; protocol: {:?}; utmi: {:?}", b.protocol_violations().iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>(), b.utmi_violations().iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(b.protocol_violations().is_empty(), "{:?}", b.protocol_violations().iter().take(8).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(b.utmi_violations().is_empty(), "{:?}", b.utmi_violations().iter().take(8).map(|v| v.to_string()).collect::<Vec<_>>());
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
    eprintln!("rx {} replies {} hist {:02x?} hs {}", l.rx_count, l.reply_count, l.rx_hist, l.is_hs());
    assert!(l.is_hs());
    check(&b, n);
}

#[test]
fn high_speed_16bit_with_chirp() {
    let (b, l, n) = run(true, true);
    assert!(l.is_hs());
    check(&b, n);
}
