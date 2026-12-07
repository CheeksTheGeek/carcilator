// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::collapsible_if, clippy::field_reassign_with_default)]
//! Host to AFU command / response exchange over the DL endpoints in all three TL revisions: writes of 64 / 128 / 256 bytes, reads (answered whole or split into dPart
//! responses), partial and configuration accesses, credits flowing both ways; the data come back as written, both checkers report nothing. 20 seeds.

use opencapi::tlchk::TlCfg;
use opencapi::tlmodel::*;
use opencapi::tlspec::*;
use periph::Rng;

fn traffic(r: &mut Rng, n: usize) -> Vec<Req> {
    let mut v = vec![];
    for _ in 0..n {
        let blk = (r.below(64)) * 256;
        match r.below(8) {
            0 | 1 => {
                let bytes = 64 << r.below(3);
                let data: Vec<u8> = (0..bytes).map(|_| r.byte()).collect();
                v.push(Req::Write { pa: 0x10_0000 + blk, data });
            }
            2 | 3 => v.push(Req::Read { pa: 0x10_0000 + blk, bytes: 64 << r.below(3) }),
            4 => {
                let len = 1u32 << r.below(6);
                let pa = 0x10_0000 + blk + (r.below(64 / len as u64) * len as u64);
                v.push(Req::PrWrite { pa, data: (0..len).map(|_| r.byte()).collect() });
            }
            5 => {
                let len = 1u32 << r.below(6);
                let pa = 0x10_0000 + blk + (r.below(64 / len as u64) * len as u64);
                v.push(Req::PrRead { pa, len });
            }
            6 => {
                let len = 1u32 << r.below(4);
                v.push(Req::CfgWrite { pa: 0x100 + r.below(16) * 16, data: (0..len).map(|_| r.byte()).collect() });
            }
            _ => v.push(Req::CfgRead { pa: 0x100 + r.below(16) * 16, len: 1 << r.below(4) }),
        }
    }
    v
}

#[test]
fn exchange_over_the_dl_in_every_revision_and_20_seeds() {
    let mut total = 0;
    for rev in Rev::ALL {
        for seed in 1..=20u64 {
            let mut h = HostCfg::new(rev);
            h.seed = seed;
            h.batch = 1 + (seed % 3) as usize;
            let mut a = AfuCfg::new(rev);
            a.seed = seed * 31;
            a.split = seed % 2 == 0;
            let mut l = TlLink::with(h, a);
            let mut r = Rng::new(seed * 977 + rev as u64);
            let n = 40 + r.below(40) as usize;
            let reqs = traffic(&mut r, n);
            for q in &reqs {
                l.host.submit(q.clone());
            }
            let mut slots = 0;
            while !l.host.idle() && slots < 20_000 {
                l.run(200);
                slots += 200;
            }
            assert!(l.host.idle(), "{rev:?} seed {seed}: {} commands still pending / outstanding", l.host.outstanding());
            assert_eq!(l.host.completed as usize, n, "{rev:?} seed {seed}");
            assert_eq!(l.host.mismatches, 0, "{rev:?} seed {seed}: read data differ from what was written: {:?}", l.host.mismatch_info);
            let v: Vec<String> = l.chk.violations().iter().take(4).map(|v| v.to_string()).collect();
            assert!(v.is_empty(), "{rev:?} seed {seed}: {v:?}");
            let d: Vec<String> = l.link.chk.violations().iter().take(4).map(|v| v.to_string()).collect();
            assert!(d.is_empty(), "{rev:?} seed {seed} (DL): {d:?}");
            assert_eq!(l.chk.outstanding(), 0);
            total += 1;
        }
    }
    assert_eq!(total, 60);
    let _ = TlCfg::new(Rev::Tl30);
}

#[test]
fn credits_are_exercised_both_ways() {
    // a tiny credit grant forces the host to wait for returns
    let mut a = AfuCfg::new(Rev::Tl40);
    a.grant_vc = 1;
    a.grant_dcp = 4;
    let mut l = TlLink::with(HostCfg::new(Rev::Tl40), a);
    let mut r = Rng::new(5);
    for q in traffic(&mut r, 60) {
        l.host.submit(q);
    }
    let mut slots = 0;
    while !l.host.idle() && slots < 40_000 {
        l.run(200);
        slots += 200;
    }
    assert!(l.host.idle());
    assert_eq!(l.host.mismatches, 0);
    assert!(l.chk.violations().is_empty(), "{:?}", l.chk.violations().iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(l.chk.frames[0] > 20 && l.chk.frames[1] > 20);
}
