// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Development tool: run the 2.0 link checker over a character dump of the SV scrambler (`rtl/hdmi2_ref/hdmi_scr.sv`: `$display("%h %h %h", o0, o1, o2)` per clock) with
//! Scrambling_Enable written at time 0, and compare the descrambled character stream with the stream of `hdmi::source::Source` (tiny raster, no audio) at a constant lag.
//!
//! `cargo run --release --example check_scr_dump -- <dump> <char_period_ps>`

use hdmi::link20::{Cfg20, Link20};
use hdmi::source::{Raster, Source, SourceCfg};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(&a[1]).expect("dump");
    let period: u64 = a[2].parse().unwrap();
    let chars: Vec<[u16; 3]> = text
        .lines()
        .filter_map(|l| {
            let v: Vec<&str> = l.split_whitespace().collect();
            if v.len() != 3 {
                return None;
            }
            let p = |s: &str| u16::from_str_radix(s, 16).ok();
            Some([p(v[0])?, p(v[1])?, p(v[2])?])
        })
        .collect();
    println!("{} characters", chars.len());
    let mut cfg = Cfg20::new(1_000_000_000_000 / period);
    cfg.inner.mode = hdmi::checker::LinkMode::Hdmi;
    cfg.inner.avi_required = true;
    let mut l = Link20::new(cfg);
    l.scdc_write(0, 0x02, 1);
    l.scdc_write(0, 0x20, 1);
    let mut canon = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        canon.extend(l.chars(1_000_000 + i as u64 * period, *c));
    }
    println!("SSCPs {} scrambled {} faults/ids {:?}", l.descr.sscps.len(), l.descr.scrambled, l.ids());
    for r in l.reports.iter().take(5) {
        println!("  {} t={} {}", r.id, r.t, r.msg);
    }
    // the reference: the canonical characters of the unscrambled source (`src_dump.txt` next to the dump) when given as a third argument, else hdmi::source::Source
    let reference: Vec<[u16; 3]> = if let Some(p) = a.get(3) {
        std::fs::read_to_string(p).unwrap().lines().filter_map(|l| {
            let v: Vec<u16> = l.split_whitespace().filter_map(|x| u16::from_str_radix(x, 16).ok()).collect();
            (v.len() == 3).then(|| [v[0], v[1], v[2]])
        }).collect()
    } else {
        let mut s = Source::new(SourceCfg::new(Raster::tiny()));
        (0..8).flat_map(|_| s.next_frame()).collect()
    };
    let mut best = (0usize, 0usize);
    for lag in 0..80usize {
        let n = canon.iter().skip(lag).zip(reference.iter()).take(4000).filter(|(x, y)| x == y).count();
        if n > best.1 {
            best = (lag, n);
        }
    }
    println!("canonical stream equals Source stream at lag {} for {} of 4000 characters", best.0, best.1);
}
