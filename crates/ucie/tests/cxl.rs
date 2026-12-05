// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL flit mapping over the Adapter (UCIe 4.0 3.2.1.2, 3.3.2 .. 3.3.4, Tables 3-8, 3-9, Figures 3-4, 3-17 .. 3-24): CXL 68B Flit Mode (Format 2) and CXL 256B Flit Mode (Formats 4, 5, 6)
//! with a stub Protocol Layer (CXL.io, CXL.cachemem and ARB/MUX flits, data path only), the DP / UP parameter exchange with {AdvCap.CXL} / {FinCap.CXL}, and the checker's rules.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::{self, Adapter, CxlCfg};
use ucie::flit256::{self, Class};
use ucie::link::Link;
use ucie::pins::Geometry;

fn cfg(dp: bool) -> CxlCfg {
    CxlCfg { mode256: true, mode68: true, lat5: false, lat6: false, io: true, cache: true, mem: true, dp }
}

fn link(a: CxlCfg, b: CxlCfg, total: u64) -> Link {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(Adapter::with_cxl(total, a));
    l.adb = Some(Adapter::with_cxl(total, b));
    l
}

#[test]
fn table_3_9_gives_the_cxl_flit_format() {
    use d2d::{ADV_68B, ADV_CXL256, ADV_LAT5, ADV_LAT6, ADV_RETRY, ADV_STACK0};
    let base = ADV_RETRY | ADV_STACK0;
    let fmt = |a: u64, b: u64| d2d::fmt_of(d2d::resolve(base | a, base | b));
    // CXL 256B Flit Mode: Format 4, or 6 with CXL_LatOpt_Fmt6 (both), or 5 with CXL_LatOpt_Fmt5 (both)
    assert_eq!(fmt(ADV_CXL256 | ADV_68B, ADV_CXL256 | ADV_68B), 4);
    assert_eq!(fmt(ADV_CXL256 | ADV_LAT5, ADV_CXL256 | ADV_LAT5), 5);
    assert_eq!(fmt(ADV_CXL256 | ADV_LAT6, ADV_CXL256 | ADV_LAT6), 6);
    assert_eq!(fmt(ADV_CXL256 | ADV_LAT5 | ADV_LAT6, ADV_CXL256 | ADV_LAT5 | ADV_LAT6), 6);
    // only one side advertises the LatOpt format: Format 4
    assert_eq!(fmt(ADV_CXL256 | ADV_LAT6, ADV_CXL256), 4);
    // CXL 256B only when both advertise it, else CXL 68B Flit Mode (Format 2)
    assert_eq!(fmt(ADV_CXL256 | ADV_68B, ADV_68B), 2);
    assert_eq!(fmt(ADV_68B, ADV_68B), 2);
    // Streaming wins over nothing here: no common protocol
    assert_eq!(fmt(ADV_CXL256, ADV_68B), 0);
}

#[test]
fn cxl_io_flits_have_dlp_bytes_where_the_figures_put_them() {
    let io = |f| flit256::layout(f, Class::Io).unwrap();
    // Figure 3-18 (Format 4): 46B of chunk 3 then DLP at 238..241; Figure 3-20 (Format 5): DLP at 122..125, FM at 250..253; Figure 3-23 (Format 6): same, 56B of chunk 3
    assert_eq!((io(4).payload_len(), io(4).dlp), (236, &[(238, 4)][..]));
    assert_eq!((io(5).payload_len(), io(5).dlp, io(5).rsvd), (240, &[(122, 4)][..], &[(244, 6)][..]));
    assert_eq!((io(6).payload_len(), io(6).dlp, io(6).rsvd), (244, &[(122, 4)][..], &[(248, 2)][..]));
    for f in [4u8, 5, 6] {
        let l = io(f);
        let mut owner = [0u8; flit256::FLIT];
        for &(s, n) in l.pay.iter().chain(l.rsvd.iter()).chain(l.dlp.iter()) {
            for b in &mut owner[s..s + n] {
                *b += 1;
            }
        }
        for b in [l.fh, l.fh + 1, l.c0_at, l.c0_at + 1, l.c1_at, l.c1_at + 1] {
            owner[b] += 1;
        }
        assert!(owner.iter().all(|&o| o == 1), "CXL.io Format {f}: {:?}", owner.iter().enumerate().filter(|(_, o)| **o != 1).collect::<Vec<_>>());
        // the DLP bytes are not payload, the cachemem layout of the same format has no DLP bytes
        assert!(flit256::layout(f, Class::Cache).unwrap().dlp.is_empty());
    }
}

#[test]
fn every_cxl_mode_is_clean_and_every_kind_of_flit_arrives() {
    // (a's modes, b's modes, format expected)
    let cases: Vec<(CxlCfg, CxlCfg, u8)> = vec![
        (cfg(true), cfg(false), 4),
        (CxlCfg { lat5: true, ..cfg(true) }, CxlCfg { lat5: true, ..cfg(false) }, 5),
        (CxlCfg { lat6: true, ..cfg(true) }, CxlCfg { lat6: true, lat5: true, ..cfg(false) }, 6),
        (CxlCfg { mode256: false, ..cfg(true) }, cfg(false), 2),
        (CxlCfg { mode256: false, ..cfg(true) }, CxlCfg { mode256: false, ..cfg(false) }, 2),
    ];
    for (a, b, fmt) in cases {
        let mut l = link(a, b, 120);
        let r = run_checked_ad(&mut l, 5_000_000, 120);
        assert!(r.reached && r.ids.is_empty(), "format {fmt}: reached {} {:?}\n{}", r.reached, r.ids, r.text);
        for ad in [l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap()] {
            assert_eq!(ad.fmt, fmt);
            assert_eq!(ad.cnt.kind_rx, [120, 120, 120], "format {fmt}: CXL.io, CXL.cachemem and ARB/MUX flits");
            assert_eq!((ad.cnt.payload_bad, ad.cnt.dlp_bad), (0, 0));
        }
    }
}

#[test]
fn the_protocols_of_fincap_cxl_select_the_flit_kinds() {
    // a Type 3 device (CXL.io and CXL.mem), a CXL.io only port, and a mismatch of the two (the intersection is CXL.io)
    for (a_cache, a_mem, b_cache, b_mem, kinds) in [(false, true, false, true, [120u64, 120, 120]), (false, false, false, false, [120, 0, 0]), (true, true, false, false, [120, 0, 0])] {
        let mut l = link(CxlCfg { cache: a_cache, mem: a_mem, ..cfg(true) }, CxlCfg { cache: b_cache, mem: b_mem, ..cfg(false) }, 120);
        let r = run_checked_ad(&mut l, 5_000_000, 120);
        assert!(r.reached && r.ids.is_empty(), "{kinds:?}: {:?}\n{}", r.ids, r.text);
        assert_eq!(l.ada.as_ref().unwrap().cnt.kind_rx, kinds);
        assert_eq!(l.adb.as_ref().unwrap().cnt.kind_rx, kinds);
    }
}

#[test]
fn cxl_survives_bit_errors_in_every_format() {
    for (a, b) in [(cfg(true), cfg(false)), (CxlCfg { lat6: true, ..cfg(true) }, CxlCfg { lat6: true, ..cfg(false) }), (CxlCfg { mode256: false, ..cfg(true) }, cfg(false))] {
        let mut l = link(a, b, 200);
        l.a.rdi_req = ucie::phy::RDI_ACTIVE;
        l.b.rdi_req = ucie::phy::RDI_ACTIVE;
        let mut chk = Checker::new(l.g, MS);
        let (mut armed, mut reached) = (false, false);
        for _ in 0..8_000_000u64 {
            l.step();
            chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
            if !armed && l.ada.as_ref().is_some_and(|a| a.cnt.flits_tx > 40) {
                armed = true;
                let t0 = l.t;
                l.a_to_b.flips = (1..8).map(|k| (t0 + 2_700 * k, 3)).collect();
                l.b_to_a.flips = (1..8).map(|k| (t0 + 3_100 * k, 5)).collect();
            }
            if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
                reached = true;
                break;
            }
        }
        let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
        let (x, y) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        assert!(reached && chk.rule_ids().is_empty(), "format {}: reached {reached}\n{text}", x.fmt);
        assert!(x.cnt.replays + y.cnt.replays > 0, "format {}: no replay", x.fmt);
        assert_eq!((x.cnt.kind_rx, y.cnt.kind_rx), ([200, 200, 200], [200, 200, 200]));
        assert_eq!((x.cnt.payload_bad, y.cnt.payload_bad), (0, 0));
    }
}

#[test]
fn two_cxl_stacks_can_be_multiplexed() {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(Adapter::with_cxl(100, cfg(true)).with_mux());
    l.adb = Some(Adapter::with_cxl(100, cfg(false)).with_mux());
    let r = run_checked_ad(&mut l, 6_000_000, 100);
    assert!(r.reached && r.ids.is_empty(), "{:?}\n{}", r.ids, r.text);
    let a = l.ada.as_ref().unwrap();
    assert!(a.mux);
    assert_eq!(a.cnt.stack_rx, [300, 300]);
}

#[test]
fn the_upstream_port_waits_and_only_the_downstream_port_finalizes() {
    // synthetic: an Upstream Port {AdvCap.Adapter} with no Downstream Port message before it, and a {FinCap.Adapter} from the Upstream Port
    let adv = |dp: bool| d2d::ADV_CXL256 | d2d::ADV_68B | d2d::ADV_RETRY | d2d::ADV_STACK0 | if dp { d2d::ADV_DP } else { d2d::ADV_UP };
    let run = |script: &dyn Fn(&mut Checker)| {
        let mut c = Checker::new(Geometry::STD16, MS);
        c.assume_state(0, ucie::seq_table::S_ACTIVE);
        c.assume_state(1, ucie::seq_table::S_ACTIVE);
        script(&mut c);
        c.rule_ids()
    };
    assert!(run(&|c| {
        c.inject(0, "AdvCap.Adapter", 0, adv(true));
        c.inject(1, "AdvCap.Adapter", 0, adv(false));
    })
    .is_empty());
    assert_eq!(run(&|c| c.inject(1, "AdvCap.Adapter", 0, adv(false))), vec!["UC-CX1"]);
    assert_eq!(
        run(&|c| {
            c.inject(0, "AdvCap.Adapter", 0, adv(true));
            c.inject(1, "AdvCap.Adapter", 0, adv(false));
            c.inject(1, "FinCap.Adapter", 0, d2d::resolve(adv(true), adv(false)));
        }),
        vec!["UC-CX1"]
    );
    // {AdvCap.CXL} before {FinCap.Adapter}
    assert_eq!(run(&|c| c.inject(0, "AdvCap.CXL", 0, d2d::CXL_IO)), vec!["UC-CX1"]);
}

#[test]
fn fincap_cxl_is_the_intersection_with_the_pcie_bit_cleared() {
    let adv = |dp: bool| d2d::ADV_CXL256 | d2d::ADV_68B | d2d::ADV_RETRY | d2d::ADV_STACK0 | if dp { d2d::ADV_DP } else { d2d::ADV_UP };
    let setup = |fin_cxl: u64| {
        let mut c = Checker::new(Geometry::STD16, MS);
        c.assume_state(0, ucie::seq_table::S_ACTIVE);
        c.assume_state(1, ucie::seq_table::S_ACTIVE);
        c.inject(0, "AdvCap.Adapter", 0, adv(true));
        c.inject(1, "AdvCap.Adapter", 0, adv(false));
        c.inject(0, "FinCap.Adapter", 0, d2d::resolve(adv(true), adv(false)));
        c.inject(0, "AdvCap.CXL", 0, d2d::CXL_IO | d2d::CXL_MEM | d2d::CXL_CACHE | d2d::CXL_68B_VH | d2d::CXL_PCIE);
        c.inject(1, "AdvCap.CXL", 0, d2d::CXL_IO | d2d::CXL_MEM | d2d::CXL_68B_VH | d2d::CXL_PCIE);
        c.inject(0, "FinCap.CXL", 0, fin_cxl);
        c.rule_ids()
    };
    assert!(setup(d2d::CXL_IO | d2d::CXL_MEM | d2d::CXL_68B_VH).is_empty());
    assert_eq!(setup(d2d::CXL_IO | d2d::CXL_MEM | d2d::CXL_68B_VH | d2d::CXL_PCIE), vec!["UC-CX2"], "PCIe bit left set");
    assert_eq!(setup(d2d::CXL_IO | d2d::CXL_MEM | d2d::CXL_CACHE | d2d::CXL_68B_VH), vec!["UC-CX2"], "CXL.cache is not common");
}
