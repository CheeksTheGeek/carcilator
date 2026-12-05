// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Debug helper: run one defect named in UFS_ONE ("drv:Name", "dev:Name" or "hci:Name") and print everything the checkers said.
mod common;
use common::*;
use ufs::dev::DevFault as M;
use ufs::drv::DrvFault as D;
use ufs::hci::HciFault as H;

#[test]
fn one() {
    let Ok(s) = std::env::var("UFS_ONE") else { return };
    let (k, n) = s.split_once(':').unwrap();
    let (mut d, mut m, mut h) = (D::None, M::None, H::None);
    match k {
        "drv" => d = *D::ALL.iter().find(|f| format!("{f:?}") == n).unwrap(),
        "dev" => m = *M::ALL.iter().find(|f| format!("{f:?}") == n).unwrap(),
        _ => h = *H::ALL.iter().find(|f| format!("{f:?}") == n).unwrap(),
    }
    let r = run(d, m, h, 1);
    let mut all: Vec<String> = r.sys.chk.rep.viol.iter().map(|v| v.to_string()).collect();
    all.extend(r.sys.hchk.rep.viol.iter().map(|v| v.to_string()));
    eprintln!("res {:?}\n{}", r.res, all.join("\n"));
}
