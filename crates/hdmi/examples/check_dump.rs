// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Development tool: run the link checker and the sink over a character dump (`$display("%h %h %h", ch0, ch1, ch2)` per TMDS clock, hex, as the RTL
//! source prints it under a quick simulator), and with `ref` compare the dump against the character stream of `hdmi::source::Source` (tiny raster, no audio)
//! to find the first divergence.
//!
//! `cargo run --release --example check_dump -- <dump> <tmds_hz> <mode 0|1|2> <fs> <nominal_n> [ref]`

use hdmi::checker::{CheckCfg, Checker, LinkMode};
use hdmi::sink::Sink;
use hdmi::source::{Raster, Source, SourceCfg};
use std::collections::BTreeMap;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(&a[1]).expect("dump");
    let hz: u64 = a[2].parse().unwrap();
    let mut cc = CheckCfg::new(hz);
    cc.mode = match a[3].as_str() {
        "1" => LinkMode::Hdmi,
        "2" => LinkMode::Dvi,
        _ => LinkMode::Unknown,
    };
    let fs: u32 = a[4].parse().unwrap();
    if fs != 0 {
        cc.fs_hz = Some(fs);
        cc.nominal_n = Some(a[5].parse().unwrap());
    }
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
    let mut chk = Checker::new(cc);
    let mut sink = Sink::new();
    let period = 1_000_000_000_000 / hz;
    for (i, c) in chars.iter().enumerate() {
        chk.step(i as u64 * period, *c);
        sink.step(*c);
    }
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for v in &chk.violations {
        *by.entry(v.rule.id().to_string()).or_default() += 1;
    }
    for v in chk.violations.iter().take(8) {
        println!("{v}");
    }
    println!("rules: {by:?}");
    println!(
        "frames {} islands {} packets {} acr {} audio_pk {} audio {} bch_err {} faults {} hdmi {} avi {:?}",
        sink.frames_done(),
        sink.counts.islands,
        sink.counts.packets,
        sink.counts.acr,
        sink.counts.audio,
        sink.audio.len(),
        sink.counts.bch_errors,
        sink.counts.faults,
        sink.hdmi_mode,
        sink.avi.map(|v| v.vic)
    );
    if a.get(6).map(String::as_str) == Some("ref") {
        let mut s = Source::new(SourceCfg::new(Raster::tiny()));
        for (i, c) in chars.iter().enumerate() {
            let r = s.next_chars();
            if r != *c {
                println!("first divergence at {i}: dump {c:03x?} ref {r:03x?}");
                return;
            }
        }
        println!("dump equals the reference source for all {} characters", chars.len());
    }
}
