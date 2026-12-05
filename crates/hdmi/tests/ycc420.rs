// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! YCbCr 4:2:0 end to end at the character level: a 4:2:0 picture mapped onto 4:4:4 pixels (Tables 7-2 .. 7-5), carried by the existing source at 8 and 10 bits per component,
//! received by the existing sink and unmapped, with the AVI InfoFrame Y = 4:2:0 signalling checked by the 2.0 link checker.
mod common;
mod t20;
use hdmi::deepcolor::Depth;
use hdmi::infoframe::Avi;
use hdmi::link20::Link20;
use hdmi::sink::Sink;
use hdmi::source::{Raster, Source, SourceCfg};
use hdmi::ycc420::{self, mapped_pixel, unpack};
use t20::cfg;

fn px8(x: u32, y: u32, f: u32) -> [u16; 3] {
    mapped_pixel(x, y, f, 8)
}
fn px10(x: u32, y: u32, f: u32) -> [u16; 3] {
    mapped_pixel(x, y, f, 10)
}

fn roundtrip(depth: Depth, bpc: u32, pixel: fn(u32, u32, u32) -> [u16; 3]) {
    let mut sc = SourceCfg::new(Raster { hactive: 32, hfront: 16, hsync: 16, hback: 48, ..Raster::tiny() });
    sc.depth = depth;
    sc.gcp = true;
    sc.avi = Some(Avi { y: 3, vic: 97, ..Default::default() });
    sc.pixel = pixel;
    let mut s = Source::new(sc);
    let chars: Vec<_> = (0..5).flat_map(|_| s.next_frame()).collect();
    let mut sink = Sink::new();
    let mut l = Link20::new({
        let mut c = cfg();
        c.sends_420 = true;
        c.depth_bits = depth.bpc() * 3;
        c.pixel_clock_hz = Some(594_000_000);
        c.hf.as_mut().unwrap().dc_30_420 = true;
        c.hf.as_mut().unwrap().dc_36_420 = true;
        c.hf.as_mut().unwrap().dc_48_420 = true;
        c
    });
    for (i, t) in chars.iter().enumerate() {
        sink.step(*t);
        let _ = l.chars(i as u64 * 40_000, *t);
    }
    l.finish(chars.len() as u64 * 40_000);
    assert_eq!(l.ids(), Vec::<String>::new(), "{:?}", l.reports);
    assert_eq!(sink.avi.unwrap().y, 3, "AVI Y1 Y0 = 11 (with Y2 = 0): YCbCr 4:2:0");
    // frames from 1 on are in the announced depth
    let fr = &sink.frames[2];
    let mask = (1u32 << bpc) - 1;
    assert!(!fr.lines.is_empty());
    for (y, line) in fr.lines.iter().enumerate() {
        assert_eq!(line.len(), 32);
        for (x, p) in line.iter().enumerate() {
            let (c, ys) = unpack(*p);
            let f = 2u32;
            assert_eq!(c as u32, ycc420::chroma(x as u32, y as u32, f, bpc) as u32 & mask, "chroma {x},{y}");
            assert_eq!(ys[0] as u32, ycc420::luma(2 * x as u32, y as u32, f, bpc) as u32);
            assert_eq!(ys[1] as u32, ycc420::luma(2 * x as u32 + 1, y as u32, f, bpc) as u32);
        }
    }
}

#[test]
fn eight_bit_420_roundtrips_and_is_signalled() {
    roundtrip(Depth::D24, 8, px8);
}

#[test]
fn ten_bit_deep_color_420_roundtrips() {
    roundtrip(Depth::D30, 10, px10);
}

#[test]
fn chroma_alternates_cb_cr_by_line() {
    let a = mapped_pixel(3, 0, 0, 8);
    let b = mapped_pixel(3, 1, 0, 8);
    assert_eq!(a[1], b[1] ^ (ycc420::luma(6, 0, 0, 8) ^ ycc420::luma(6, 1, 0, 8)));
    assert_ne!(a[0], b[0], "CB on line 0, CR on line 1 differ in the test picture");
}
