// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The device behind a P-tile Root Port (`ptile_carc::rp`): its BAR0 window, its DMA engine and the Root Port's own configuration space.

use ptile_axis::Tlp;
use ptile_carc::rp::{RpCfg, RpDevice, R_CTRL, R_DST, R_IRQ_DATA, R_IRQ_LO, R_LEN, R_SRC_LO, R_STATUS, R_TEST_DONE};

fn dw0(fmt: u32, ty: u32, len: usize) -> u32 {
    fmt << 29 | ty << 24 | (len as u32 & 0x3ff)
}

fn mwr(addr: u32, data: Vec<u32>) -> Tlp {
    let n = data.len();
    Tlp { hdr: vec![dw0(2, 0, n), 0xf | if n > 1 { 0xf0 } else { 0 }, addr], data, bar: 0, ..Default::default() }
}

fn mrd(addr: u32, n: usize, tag: u8) -> Tlp {
    Tlp { hdr: vec![dw0(0, 0, n), u32::from(tag) << 8 | 0xf | if n > 1 { 0xf0 } else { 0 }, addr], bar: 0, ..Default::default() }
}

const REG: u32 = 0xf000;

fn reg(r: usize) -> u32 {
    REG + 4 * r as u32
}

#[test]
fn pio_writes_and_reads_come_back_split_at_64_bytes() {
    let mut d = RpDevice::new(0);
    let mut out = Vec::new();
    let data: Vec<u32> = (0..24).map(|i| 0xa5a5_0000 + i).collect();
    d.on_tlp(&mwr(0x120, data.clone()), &mut out);
    assert!(out.is_empty());
    d.on_tlp(&mrd(0x120, 24, 7), &mut out);
    assert_eq!(out.len(), 2, "0x120..0x180 crosses the 64-byte boundary at 0x140");
    let got: Vec<u32> = out.iter().flat_map(|c| c.data.clone()).collect();
    assert_eq!(got, data);
    assert_eq!(out[0].hdr[1] & 0xfff, 96, "Byte Count of the first completion = what is left");
    assert_eq!(out[1].hdr[1] & 0xfff, 64);
    assert_eq!(out[1].hdr[2] >> 8 & 0xff, 7, "the tag");
}

#[test]
fn dma_reads_system_memory_writes_it_back_and_interrupts() {
    let mut d = RpDevice::new(2);
    let mut out = Vec::new();
    for (r, v) in [(R_SRC_LO, 0x1000_0000u32), (R_LEN, 256), (R_DST, 0x400), (R_IRQ_LO, 0xfee0_0000), (R_IRQ_DATA, 0x4002)] {
        d.on_tlp(&mwr(reg(r), vec![v]), &mut out);
    }
    d.on_tlp(&mwr(reg(R_CTRL), vec![1]), &mut out);
    // the read: MRRS 128 -> two requests, each answered by one completion
    let mut seen = 0;
    for step in 0..200 {
        d.step(256, 128, true, true);
        while let Some(t) = d.out.pop_front() {
            let is_read = t.data.is_empty();
            if is_read {
                assert_eq!(t.hdr[2], 0x1000_0000 + 128 * seen as u32);
                let n = (t.hdr[0] & 0x3ff) as usize;
                let tag = t.hdr[1] >> 8 & 0xff;
                let cpl = Tlp { hdr: vec![dw0(2, 0b01010, n), 4 * n as u32, tag << 8], data: (0..n as u32).map(|i| 0x1000 * (seen as u32 + 1) + i).collect(), ..Default::default() };
                d.on_tlp(&cpl, &mut out);
                seen += 1;
            } else if t.hdr[2] == 0xfee0_0000 {
                assert_eq!(t.data, vec![0x4002]);
                assert_eq!(d.irqs, 1);
                assert_eq!(seen, 2);
                assert_eq!(d.dma_writes, 1, "256 bytes in one write of at most MPS 256");
                let mut cpl = Vec::new();
                d.on_tlp(&mrd(reg(R_STATUS), 1, 1), &mut cpl);
                assert_eq!(cpl[0].data[0] & 7, 1, "STATUS: done, no error, not busy (step {step})");
                return;
            } else {
                assert_eq!(t.hdr[2], 0x1000_0000 + 256, "the write-back goes behind the source");
                assert_eq!(t.data.len(), 64);
                assert_eq!(t.data[0], 0x1000);
                assert_eq!(t.data[32], 0x2000);
            }
        }
    }
    panic!("the interrupt never came");
}

#[test]
fn a_dma_without_bus_master_is_an_error_and_test_done_is_the_verdict() {
    let mut d = RpDevice::new(0);
    let mut out = Vec::new();
    for (r, v) in [(R_SRC_LO, 0x1000_0000u32), (R_LEN, 64), (R_DST, 0)] {
        d.on_tlp(&mwr(reg(r), vec![v]), &mut out);
    }
    d.on_tlp(&mwr(reg(R_CTRL), vec![1]), &mut out);
    d.step(256, 128, false, true);
    let mut cpl = Vec::new();
    d.on_tlp(&mrd(reg(R_STATUS), 1, 1), &mut cpl);
    assert_eq!(cpl[0].data[0] & 2, 2, "ERROR without bus master");
    assert!(d.done.is_none());
    d.on_tlp(&mwr(reg(R_TEST_DONE), vec![33 << 16 | 2]), &mut out);
    assert_eq!(d.done, Some((2, 33)));
}

#[test]
fn the_root_ports_configuration_space_is_a_type_1_header() {
    let mut c = RpCfg::new(1);
    assert_eq!(c.read(0x0e), 1, "header type 1");
    assert_eq!(c.read(0x0b), 6, "class: bridge");
    for (a, v) in [(0x18, 0u8), (0x19, 1), (0x1a, 1), (0x20, 0x00), (0x21, 0x80), (0x22, 0x00), (0x23, 0x80), (0x04, 0x07)] {
        c.write(a, v);
    }
    assert_eq!(c.sec_bus(), 1);
    assert_eq!(c.mem_window(), (0x8000, 0x8000));
    assert_eq!(c.read(0x04), 0x07);
    c.write(0x0e, 0xff); // read-only
    assert_eq!(c.read(0x0e), 1);
    c.write(0x68, 0x20);
    assert_eq!(c.word(0x68) >> 5 & 7, 1, "Max Payload Size code");
    c.set_link(4, 4);
    assert_eq!(c.word(0x70) >> 16 & 0xf, 4);
    assert_eq!(c.word(0x70) >> 20 & 0x3f, 4);
}
