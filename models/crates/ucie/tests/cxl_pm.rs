// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL flits across L1 and L2 (UCIe 4.0 10.1.7). Regression: in CXL 68B Flit Mode the L2 exit used to cost a burst of CRC errors and replays: the PM state machine cleared the 68B deframer
//! when the FDI was Active again after the L2 exit, several hundred ticks after the partner's stream had started, cutting a flit in two. Now no CRC error and no replay in any mode.

mod common;
use common::*;
use ucie::d2d::{Adapter, CxlCfg};
use ucie::link::Link;
use ucie::phy::{RDI_L1, RDI_L2};
use ucie::pins::Geometry;

fn cfg(dp: bool) -> CxlCfg {
    CxlCfg { mode256: true, mode68: true, lat5: false, lat6: false, io: true, cache: true, mem: true, dp }
}

#[test]
fn cxl_survives_l1_and_l2() {
    for (a, b) in [(cfg(true), cfg(false)), (CxlCfg { mode256: false, ..cfg(true) }, cfg(false))] {
        let (ca, cb) = cfgs(Geometry::STD16);
        let mut l = Link::new(ca, cb, false);
        let (mut aa, mut ab) = (Adapter::with_cxl(60, a), Adapter::with_cxl(60, b));
        aa.pm_plan = vec![RDI_L1, RDI_L2];
        ab.pm_plan = vec![RDI_L1, RDI_L2];
        l.ada = Some(aa);
        l.adb = Some(ab);
        let r = run_checked_ad(&mut l, 80_000_000, 60);
        let (x, y) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        assert!(r.reached && r.ids.is_empty(), "format {}: {:?}\n{}", x.fmt, r.ids, r.text);
        assert_eq!((x.pm_rounds, y.pm_rounds), (2, 2));
        assert_eq!((x.cnt.crc_err, y.cnt.crc_err, x.cnt.replays, y.cnt.replays), (0, 0, 0, 0), "format {}", x.fmt);
        assert_eq!(x.cnt.kind_rx, [180, 180, 180]);
    }
}
