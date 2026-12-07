// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Writes the reset values and access masks of a Router's Configuration Spaces, its adapter kinds and its DROM as `$readmemh` files for the SV reference router
//! (`rtl/usb4_ref/usb4_router.sv`), so that the RTL and the Rust model start from the same registers. Usage: `mkcfg <host|dev1|dev2> <out dir>`.

use usb4::cfg::Kind;
use usb4::drom::Drom;
use usb4::router::{Router, RouterSpec};

/// Adapter words per Adapter Configuration Space in the files.
pub const ADP_DWS: usize = 48;

fn kind_code(k: Kind) -> u32 {
    match k {
        Kind::Control => 0,
        Kind::Lane { upstream: true, lane1: false } => 1,
        Kind::Lane { upstream: true, lane1: true } => 2,
        Kind::Lane { upstream: false, lane1: false } => 3,
        Kind::Lane { upstream: false, lane1: true } => 4,
        Kind::HostInterface => 5,
        Kind::PcieDown => 6,
        Kind::PcieUp => 7,
        Kind::DpIn => 8,
        Kind::DpOut => 9,
        Kind::DpOutAux => 10,
        Kind::Usb3GxDown => 11,
        Kind::Usb3GxUp => 12,
        _ => 15,
    }
}

fn spec_of(name: &str) -> RouterSpec {
    match name {
        "host" => {
            let mut s = RouterSpec::host(1);
            s.buffers = 24;
            s
        }
        // the four Router testbench (rtl/usb4_ref/tb_usb4_long.sv): a Host Router with two DP IN Adapters, Device 1 and 2 with a Downstream Facing Port (Device 2 with a DP OUT), Device 3
        "lhost" => {
            let mut s = RouterSpec::host(1);
            s.buffers = 24;
            s.dp_in = 2;
            s
        }
        "ldev1" | "ldev2" | "ldev3" => {
            let mut s = RouterSpec::device(if name == "ldev3" { 0 } else { 1 });
            s.buffers = 24;
            if name == "ldev1" {
                s.dp_out = 0;
            }
            s.drom = Drom::sample().encode();
            s.nvm_dws = 0;
            s
        }
        "dev1" => {
            let mut s = RouterSpec::device(1);
            s.buffers = 24;
            s.dp_out = 0;
            s.drom = Drom::sample().encode();
            s.nvm_dws = 0;
            s
        }
        _ => {
            let mut s = RouterSpec::device(0);
            s.buffers = 24;
            s.drom = Drom::sample().encode();
            s.nvm_dws = 0;
            s
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (name, dir) = (a.get(1).expect("name"), a.get(2).expect("dir"));
    let spec = spec_of(name);
    let r = Router::new(spec);
    let w = |file: &str, v: &[u32]| {
        let s: String = v.iter().map(|x| format!("{x:08x}\n")).collect();
        std::fs::write(format!("{dir}/{name}_{file}.hex"), s).unwrap();
    };
    w("kinds", &r.adapters.iter().map(|a| kind_code(a.kind)).collect::<Vec<_>>());
    w("rcs", &r.cs.regs);
    w("rrw", &r.cs.acc.iter().map(|a| a.rw).collect::<Vec<_>>());
    let (mut regs, mut rw, mut wclr, mut rclr) = (vec![], vec![], vec![], vec![]);
    for ad in &r.adapters {
        for i in 0..ADP_DWS {
            regs.push(ad.cs.regs.get(i).copied().unwrap_or(0));
            let ac = ad.cs.acc.get(i).copied().unwrap_or_default();
            rw.push(ac.rw);
            wclr.push(ac.wclr);
            rclr.push(ac.rclr);
        }
    }
    w("acs", &regs);
    w("arw", &rw);
    w("awclr", &wclr);
    w("arclr", &rclr);
    let mut d = r.drom.clone();
    d.resize(256, 0);
    w("drom", &d.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect::<Vec<_>>());
    println!("{name}: {} adapters, router CS {} DWs, DROM {} bytes", r.adapters.len(), r.cs.len(), r.drom.len());
}
