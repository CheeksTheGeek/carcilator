// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 256B flit mode: header, CRD codec, packing, a link layer pair exchanging requests and data (standard and Latency-Optimized flits), checker clean.

use cxl::flex::Dir;
use cxl::flit256::*;
use cxl::link256::Link256;
use cxl::msg::*;

fn data(seed: u8) -> [u8; 64] {
    let mut d = [0u8; 64];
    for (i, b) in d.iter_mut().enumerate() {
        *b = seed.wrapping_mul(7).wrapping_add(i as u8);
    }
    d
}

#[test]
fn header_and_crd_codec() {
    let h = Hdr { ty: FlitType::CacheMem, prior_payload: true, dllp_type: false, replay_cmd: 2, seq: 0x2A5 };
    assert_eq!(h.pack(), [0xAA, 0xA5]);
    assert_eq!(Hdr::unpack(&h.pack()), h);
    assert_eq!(crd_enc(0, 1), Some(0x04));
    assert_eq!(crd_enc(1, 16), Some(0x0D));
    assert_eq!(crd_enc(2, 8), Some(0x16));
    assert_eq!(crd_enc(3, 12), Some(0x1C));
    assert_eq!(crd_dec(0x1D), Some((3, 16)));
    assert_eq!(crd_dec(0x02), None);
    assert_eq!(crd_dec(0x13), None);
    assert!(crd_valid(1, true) && !crd_valid(1, false));
    assert!(!crd_valid(0x1E, true));
    // message sizes fit the formats
    for dir in [Dir::Dn, Dir::Up] {
        for f in 0..16u8 {
            if let Some(fm) = format(dir, f, false) {
                let n: u32 = fm.iter().map(|k| bits(*k, Pack::F256)).sum();
                assert!(n <= G_BITS, "{dir:?} G{f} {n}");
            }
            if let Some(fm) = format(dir, f, true) {
                let n: u32 = fm.iter().map(|k| bits(*k, Pack::F256)).sum();
                assert!(n <= H_BITS, "{dir:?} H{f} {n}");
            }
        }
    }
}

fn exchange(lopt: bool) {
    let mut l = Link256::new(lopt, 2);
    l.run(20);
    assert_eq!(l.dn.credits[Kind::M2sReq as usize], 16);
    assert_eq!(l.up.credits[Kind::S2mDrs as usize], 16);
    let mut got = vec![];
    let mut n = 0u16;
    for _ in 0..400 {
        if n < 120 {
            let mut m = Msg::new(Kind::M2sReq);
            m.id = n;
            m.addr = 0x8000 + 64 * n as u64;
            l.dn.send(m, None);
            n += 1;
        }
        l.step();
        while let Some((m, _)) = l.up.recv() {
            let mut r = Msg::new(Kind::S2mDrs);
            r.id = m.id;
            l.up.send(r, Some(data(m.id as u8)));
            let mut nd = Msg::new(Kind::S2mNdr);
            nd.id = m.id;
            l.up.send(nd, None);
        }
        while let Some((m, d)) = l.dn.recv() {
            if let Some(d) = d {
                got.push((m.id, d));
            }
        }
    }
    assert_eq!(got.len(), 120, "lopt={lopt}");
    for (id, d) in &got {
        assert_eq!(*d, data(*id as u8));
    }
    assert!(l.chk.r.is_clean(), "{:?}", &l.chk.r.v[..l.chk.r.v.len().min(5)]);
}

#[test]
fn standard_flits_exchange_requests_and_data() {
    exchange(false);
}

#[test]
fn lopt_flits_exchange_requests_and_data() {
    exchange(true);
}

#[test]
fn writes_with_data_and_back_invalidate() {
    let mut l = Link256::new(false, 2);
    l.run(20);
    let mut seen = 0;
    for i in 0..60u16 {
        let mut m = Msg::new(Kind::M2sRwd);
        m.id = i;
        l.dn.send(m, Some(data(i as u8)));
        let mut b = Msg::new(Kind::M2sBirsp);
        b.bi_id = i;
        b.bi_tag = i;
        l.dn.send(b, None);
        let mut s = Msg::new(Kind::S2mBisnp);
        s.bi_id = i;
        s.bi_tag = i;
        s.addr = 0x1000 + 64 * i as u64;
        l.up.send(s, None);
        l.run(4);
        while let Some((m, d)) = l.up.recv() {
            if m.kind == Kind::M2sRwd {
                assert_eq!(d.expect("data"), data(m.id as u8));
                seen += 1;
            }
        }
        while l.dn.recv().is_some() {}
    }
    l.run(100);
    while let Some((m, d)) = l.up.recv() {
        if m.kind == Kind::M2sRwd {
            assert_eq!(d.expect("data"), data(m.id as u8));
            seen += 1;
        }
    }
    assert_eq!(seen, 60);
    assert!(l.chk.r.is_clean(), "{:?}", &l.chk.r.v[..l.chk.r.v.len().min(5)]);
}
