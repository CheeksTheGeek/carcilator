// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Link layer, transport and command protocols between the host and the device model (no Phy).

use sata::bench::LinkBench;
use sata::device::*;
use sata::host::*;
use sata::link::LinkCfg;

fn bench(stall: bool) -> LinkBench {
    let mut h = LinkCfg::new(true);
    let mut d = DevCfg::new();
    if stall {
        h.tx_stall = 40;
        h.rx_stall = 40;
        h.fifo_busy = 60;
        h.cont = true;
        d.link.tx_stall = 50;
        d.link.rx_stall = 50;
        d.link.fifo_busy = 60;
        d.link.cont = true;
    }
    d.link.host = false;
    let mut b = LinkBench::new(h, d, 2);
    b.record = true;
    b
}

#[test]
fn signature_after_link_up() {
    let mut b = bench(false);
    assert!(b.run_idle(2000));
    let (cnt, lba) = b.host.signature.expect("signature");
    assert_eq!((cnt, lba), (1, 1));
}

#[test]
fn identify_then_pio_and_dma_data_round_trips() {
    for stall in [false, true] {
        let mut b = bench(stall);
        assert!(b.run_idle(5000));
        b.host.issue(Cmd::Identify);
        assert!(b.run_idle(50_000));
        let d = b.host.done.pop_front().unwrap();
        assert_eq!(d.data.len(), 512);
        assert_eq!(u16::from_le_bytes([d.data[152], d.data[153]]) & 1, 0, "word 76 bit 0 is 0");
        // PIO write 3 sectors, read them back by PIO and by DMA
        let data: Vec<u8> = (0..3 * 512u32).map(|i| (i * 7 + 3) as u8).collect();
        b.host.issue(Cmd::WritePio { lba: 100, data: data.clone() });
        b.host.issue(Cmd::ReadPio { lba: 100, n: 3 });
        b.host.issue(Cmd::ReadDma { lba: 100, n: 3, addr: 0x1000 });
        assert!(b.run_idle(200_000), "stall {stall}");
        let w = b.host.done.pop_front().unwrap();
        assert_eq!(w.status & 0x81, 0, "{w:?}");
        let r = b.host.done.pop_front().unwrap();
        assert_eq!(r.data, data, "PIO read");
        assert_eq!(&b.host.mem[0x1000..0x1000 + 1536], &data[..], "DMA read");
        // DMA write 40 sectors (three Data FIS) and read back
        let big: Vec<u8> = (0..40 * 512u32).map(|i| (i ^ (i >> 8)) as u8).collect();
        b.host.mem[0x20000..0x20000 + big.len()].copy_from_slice(&big);
        b.host.issue(Cmd::WriteDma { lba: 1000, n: 40, addr: 0x20000 });
        b.host.issue(Cmd::ReadDma { lba: 1000, n: 40, addr: 0x40000 });
        assert!(b.run_idle(400_000), "stall {stall}");
        assert_eq!(&b.host.mem[0x40000..0x40000 + big.len()], &big[..]);
    }
}

#[test]
fn ncq_reads_and_writes_complete_out_of_order() {
    for stall in [false, true] {
        let mut b = bench(stall);
        assert!(b.run_idle(5000));
        b.host.issue(Cmd::SetFeatures { feat: 0x10, code: 2 });
        assert!(b.run_idle(20_000));
        let mut want = vec![];
        for t in 0..8u8 {
            let data: Vec<u8> = (0..(t as usize + 1) * 512).map(|i| (i as u8).wrapping_mul(t + 1)).collect();
            let a = 0x10000 * (t as usize + 1);
            b.host.mem[a..a + data.len()].copy_from_slice(&data);
            b.host.issue(Cmd::WriteNcq { tag: t, lba: 500 + 20 * u64::from(t), n: u32::from(t) + 1, addr: a as u64 });
            want.push((t, data));
        }
        assert!(b.run_idle(600_000), "stall {stall}");
        assert_eq!(b.host.sactive, 0);
        for (t, _) in &want {
            b.host.issue(Cmd::ReadNcq { tag: *t + 8, lba: 500 + 20 * u64::from(*t), n: u32::from(*t) + 1, addr: 0x200000 + 0x10000 * u64::from(*t) });
        }
        assert!(b.run_idle(600_000), "stall {stall}");
        for (t, data) in &want {
            let a = 0x200000 + 0x10000 * *t as usize;
            assert_eq!(&b.host.mem[a..a + data.len()], &data[..], "tag {t}");
        }
        assert_eq!(b.host.stats.ncq_completed, 16);
    }
}

#[test]
fn soft_reset_returns_the_signature_and_flush_completes() {
    let mut b = bench(false);
    assert!(b.run_idle(5000));
    b.host.issue(Cmd::Flush);
    b.host.issue(Cmd::SoftReset);
    assert!(b.run_idle(50_000));
    let f = b.host.done.pop_front().unwrap();
    assert_eq!(f.status & 0x81, 0);
    let s = b.host.done.pop_front().unwrap();
    assert_eq!(s.signature, Some((1, 1)));
}

#[test]
fn atapi_packet_inquiry_and_read() {
    let mut d = DevCfg::new();
    d.packet = true;
    d.sectors = 64;
    d.link.host = false;
    let mut b = LinkBench::new(LinkCfg::new(true), d, 2);
    assert!(b.run_idle(5000));
    assert_eq!(b.host.signature, Some((1, 0xEB_1401)));
    let mut cdb = [0u8; 12];
    cdb[0] = 0x12;
    b.host.issue(Cmd::Packet { cdb, len: 36 });
    assert!(b.run_idle(50_000));
    let r = b.host.done.pop_front().unwrap();
    assert_eq!(&r.data[8..16], b"CARCMODL");
}

#[test]
fn golden_runs_are_clean_for_the_checker() {
    use sata::checker::CheckCfg;
    use sata::oob::Speed;
    for stall in [false, true] {
        let mut b = bench(stall);
        b.dev.speed = Speed::G3;
        assert!(b.run_idle(5000));
        b.host.issue(Cmd::Identify);
        b.host.issue(Cmd::SetFeatures { feat: 0x10, code: 2 });
        let data: Vec<u8> = (0..3 * 512u32).map(|i| (i * 7 + 3) as u8).collect();
        b.host.issue(Cmd::WritePio { lba: 100, data: data.clone() });
        b.host.issue(Cmd::ReadPio { lba: 100, n: 3 });
        b.host.mem[0x20000..0x20000 + 20480].copy_from_slice(&vec![0x5A; 20480]);
        b.host.issue(Cmd::WriteDma { lba: 1000, n: 40, addr: 0x20000 });
        b.host.issue(Cmd::ReadDma { lba: 1000, n: 40, addr: 0x40000 });
        b.host.issue(Cmd::Flush);
        assert!(b.run_idle(600_000), "stall {stall}");
        for t in 0..6u8 {
            b.host.issue(Cmd::WriteNcq { tag: t, lba: 500 + 20 * u64::from(t), n: u32::from(t) + 1, addr: 0x60000 });
        }
        for t in 0..6u8 {
            b.host.issue(Cmd::ReadNcq { tag: t + 8, lba: 500 + 20 * u64::from(t), n: u32::from(t) + 1, addr: 0x80000 });
        }
        assert!(b.run_idle(900_000), "stall {stall}");
        b.host.issue(Cmd::SoftReset);
        b.host.issue(Cmd::ExecDiag);
        assert!(b.run_idle(100_000), "stall {stall}");
        let c = b.replay(CheckCfg::default(), Speed::G3);
        assert!(c.violations.is_empty(), "stall {stall}: {:#?}", &c.violations[..c.violations.len().min(8)]);
        assert!(c.frames > 50, "{} frames", c.frames);
    }
}
