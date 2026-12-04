// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 68B link layer: initialisation, credits, data transfers, retry, checked by the link layer checker (clean runs: zero violations).

use cxl::flex::Dir;
use cxl::flit68::*;
use cxl::link68::Link68;
use cxl::ll::{Ll, LlCfg};
use cxl::msg::*;

fn link() -> Link68 {
    Link68::new(LlCfg::new(Dir::Dn), LlCfg::new(Dir::Up), 3)
}

fn init_done(l: &Link68) -> bool {
    // every channel that exists has its initial credits
    l.dn.credits[0] == [16, 16, 16] && l.up.credits[0] == [16, 16, 16] && l.dn.credits[1][0] == 16 && l.dn.credits[1][1] == 16 && l.up.credits[1][1] == 16 && l.up.credits[1][2] == 16
}

fn data(seed: u8) -> [u8; 64] {
    let mut d = [0u8; 64];
    for (i, b) in d.iter_mut().enumerate() {
        *b = seed.wrapping_mul(31).wrapping_add(i as u8);
    }
    d
}

#[test]
fn crc16_known_answers() {
    // unit vectors of the CRC (the data masks of 4.2.8.7.2 checked at all 512 x 16 positions by tools/cxl/crc_masks.py)
    for (bit, want) in [(0usize, 0xF053u16), (1, 0x10F5), (7, 0x1CAA), (8, 0x3954), (100, 0x8250), (255, 0x87B7), (256, 0xFF3D), (510, 0x9A17), (511, 0xC47D)] {
        let mut f = [0u8; 64];
        f[bit / 8] |= 1 << (bit % 8);
        assert_eq!(crc16(&f), want, "bit {bit}");
    }
    assert_eq!(crc16(&[0u8; 64]), 0);
}

#[test]
fn init_exchanges_credits_and_is_clean() {
    let mut l = link();
    assert!(l.run_until(200, init_done), "initialisation did not complete");
    assert!(l.chk.r.is_clean(), "{:?}", l.chk.r.v);
    assert_eq!(l.dn.credits[1][0], 16);
    assert_eq!(l.up.credits[1][1], 16);
}

fn rd(i: u16) -> Msg {
    let mut m = Msg::new(Kind::M2sReq);
    m.op = 1;
    m.id = i;
    m.addr = 0x1000 + 64 * i as u64;
    m
}

#[test]
fn m2s_reads_and_s2m_data_responses() {
    let mut l = link();
    assert!(l.run_until(200, init_done));
    let mut got = vec![];
    for round in 0..40u16 {
        for k in 0..4 {
            let i = round * 4 + k;
            l.dn.send(rd(i), None);
        }
        l.run(8);
        while let Some((m, _)) = l.up.recv() {
            let mut d = Msg::new(Kind::S2mDrs);
            d.id = m.id;
            d.op = 0;
            l.up.send(d, Some(data(m.id as u8)));
        }
        l.run(8);
        while let Some((m, dd)) = l.dn.recv() {
            got.push((m.id, dd.expect("data")));
        }
    }
    l.run(200);
    while let Some((m, dd)) = l.dn.recv() {
        got.push((m.id, dd.expect("data")));
    }
    assert_eq!(got.len(), 160);
    for (id, d) in &got {
        assert_eq!(*d, data(*id as u8));
    }
    assert!(l.chk.r.is_clean(), "{:?}", &l.chk.r.v[..l.chk.r.v.len().min(5)]);
}

#[test]
fn m2s_writes_with_data() {
    let mut l = link();
    assert!(l.run_until(200, init_done));
    let mut sent = 0u16;
    let mut seen = vec![];
    for _ in 0..200 {
        if sent < 40 {
            let mut m = Msg::new(Kind::M2sRwd);
            m.id = sent;
            m.op = 1;
            m.addr = 0x4000 + 64 * sent as u64;
            l.dn.send(m, Some(data(sent as u8)));
            sent += 1;
        }
        l.step();
        while let Some((m, d)) = l.up.recv() {
            seen.push((m.id, d.expect("data")));
            let mut n = Msg::new(Kind::S2mNdr);
            n.id = m.id;
            l.up.send(n, None);
        }
        while l.dn.recv().is_some() {}
    }
    l.run(100);
    assert_eq!(seen.len(), 40);
    for (id, d) in &seen {
        assert_eq!(*d, data(*id as u8));
    }
    assert!(l.chk.r.is_clean(), "{:?}", &l.chk.r.v[..l.chk.r.v.len().min(5)]);
}

#[test]
fn crc_errors_are_retried_in_both_directions() {
    // TIMEOUT is shortened to 200 flit times (suggested >= 4096, defined here) so that lost RETRY.Req flits are repeated within the run
    let (mut a, mut b) = (LlCfg::new(Dir::Dn), LlCfg::new(Dir::Up));
    a.timeout = 200;
    b.timeout = 200;
    let mut l = Link68::new(a, b, 3);
    l.chk.cfg.timeout = 200;
    l.keep_log = true;
    assert!(l.run_until(200, init_done));
    for k in [3u64, 9, 12, 13, 30] {
        l.corrupt.insert((Dir::Dn, l.tx_count[0] + k));
        l.corrupt.insert((Dir::Up, l.tx_count[1] + k + 1));
    }
    let mut got = 0;
    for round in 0..80u16 {
        l.dn.send(rd(round), None);
        l.step();
        l.step();
        while let Some((m, _)) = l.up.recv() {
            let mut d = Msg::new(Kind::S2mDrs);
            d.id = m.id;
            l.up.send(d, Some(data(m.id as u8)));
        }
        while let Some((m, d)) = l.dn.recv() {
            assert_eq!(d.expect("data"), data(m.id as u8));
            got += 1;
        }
    }
    for _ in 0..60 {
        l.run(50);
        while let Some((m, _)) = l.up.recv() {
            let mut d = Msg::new(Kind::S2mDrs);
            d.id = m.id;
            l.up.send(d, Some(data(m.id as u8)));
        }
        while let Some((m, d)) = l.dn.recv() {
            assert_eq!(d.expect("data"), data(m.id as u8));
            got += 1;
        }
    }
    assert_eq!(got, 80, "stats dn {:?} up {:?} lrsm {:?} {:?} rrsm {:?} {:?} free {} {} credits {:?} {:?} ret {:?} {:?} viol {:?}", l.dn.stats, l.up.stats, l.dn.lrsm, l.up.lrsm, l.dn.rrsm, l.up.rrsm, l.dn.num_free_buf, l.up.num_free_buf, l.dn.credits, l.up.credits, l.dn.to_return, l.up.to_return, l.chk.r.v);
    assert!(l.dn.stats.retries + l.up.stats.retries >= 3);
    assert!(l.chk.r.is_clean(), "{:?}", &l.chk.r.v[..l.chk.r.v.len().min(8)]);
}

#[test]
fn llcrd_forcing_returns_acks_on_one_way_traffic() {
    let mut l = link();
    assert!(l.run_until(200, init_done));
    // 100 writes with data: the device has nothing to say back but credits and Acks
    let mut n = 0;
    for _ in 0..400 {
        if l.dn.tx_idle() && n < 100 {
            let mut m = Msg::new(Kind::M2sRwd);
            m.id = n;
            l.dn.send(m, Some(data(n as u8)));
            n += 1;
        }
        l.step();
        while l.up.recv().is_some() {}
    }
    assert_eq!(l.up.stats.rx_msgs, 100);
    assert!(l.up.stats.tx_llcrd > 0, "no LLCRD");
    assert!(l.chk.r.is_clean(), "{:?}", &l.chk.r.v[..l.chk.r.v.len().min(8)]);
}

#[test]
fn slot_codec_roundtrip_and_sizes() {
    // every format fits the length of Tables 4-7 / 4-8
    for dir in [Dir::Dn, Dir::Up] {
        for f in 0..=5u8 {
            if let Some(fm) = h_format(dir, f) {
                let n: u32 = fm.iter().map(|k| bits(*k, Pack::F68)).sum();
                assert!(n <= h_len(dir, f), "{dir:?} H{f}: {n} > {}", h_len(dir, f));
                assert!(n <= H_BITS);
            }
        }
        for f in 1..=6u8 {
            if let Some(fm) = g_format(dir, f) {
                let n: u32 = fm.iter().map(|k| bits(*k, Pack::F68)).sum();
                assert!(n <= g_len(dir, f), "{dir:?} G{f}: {n} > {}", g_len(dir, f));
            }
        }
    }
    let mut m = Msg::new(Kind::M2sReq);
    m.op = 9;
    m.snp = 5;
    m.mf = 2;
    m.mv = 3;
    m.id = 0xBEEF;
    m.addr = 0x0123_4567_89A0;
    m.ld_id = 7;
    m.tc = 2;
    let (v, n) = m.pack(Pack::F68);
    let back = Msg::unpack(Kind::M2sReq, Pack::F68, v).expect("valid");
    assert_eq!(back, m);
    assert_eq!(n, 81);
    // header
    let h = Hdr { ctl: false, ak: true, be: false, sz: true, req_crd: 5, data_crd: 3, rsp_crd: 0xA, slot: [1, 2, 3, 5], rsvd: 0 };
    assert_eq!(Hdr::unpack(&h.pack()), h);
    assert_eq!(h.pack(), [0x34, 0x5A, 0xA1, 0x35]);
}

#[test]
fn unused() {
    let _ = Ll::max_per_flit(Kind::D2hReq);
}
