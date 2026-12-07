// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The end-to-end scripts on the Rust rig (controller + device + checker): no violations, every read matches the mirror.
use xspi::bench::Rig;
use xspi::device::DeviceCfg;
use xspi::proto::*;
use xspi::script::{run_on_rig, Script};

#[test]
fn p1_8d_script() {
    let mut r = Rig::new(DeviceCfg::new(Profile::P1));
    let n = r.dev.sfdp_bytes().len();
    let s = Script::p1(1, 12, Mode::D8, 1 << 20, n);
    let steps = run_on_rig(&mut r, s).unwrap();
    assert!(steps > 40);
    assert_eq!(r.violations(), Vec::<String>::new());
}

#[test]
fn p1_4s_script() {
    let mut c = DeviceCfg::new(Profile::P1);
    c.x4 = true;
    let mut r = Rig::new(c);
    let n = r.dev.sfdp_bytes().len();
    run_on_rig(&mut r, Script::p1(2, 8, Mode::Q4, 1 << 20, n)).unwrap();
    assert_eq!(r.violations(), Vec::<String>::new());
}

#[test]
fn p2_script() {
    let mut r = Rig::new(DeviceCfg::new(Profile::P2));
    let n = r.dev.sfdp_bytes().len();
    run_on_rig(&mut r, Script::p2(3, 6, 1 << 20, n, 6)).unwrap();
    assert_eq!(r.violations(), Vec::<String>::new());
}

/// Profile 2.0 writes with the initial latency and the DS write mask (JESD251D 6.10.3.3, 6.10.3.5.3): masked bytes are not written,
/// the mirror of the script says which, and the checker sees no violation (the target stops driving DS in the latency, the controller drives the mask).
#[test]
fn p2_write_latency_script() {
    for dbl in [false, true] {
        let mut c = DeviceCfg::new(Profile::P2);
        c.p2_write_latency = true;
        c.p2_double_latency = dbl;
        let mut r = Rig::new(c);
        let n = r.dev.sfdp_bytes().len();
        run_on_rig(&mut r, Script::p2_wl(7, 10, 1 << 20, n, if dbl { 12 } else { 6 })).unwrap();
        assert_eq!(r.violations(), Vec::<String>::new(), "double latency {dbl}");
    }
}
