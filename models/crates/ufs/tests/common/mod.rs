// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared test harness: run the session on the in-process system with both checkers attached.
#![allow(dead_code)]
use ufs::desc::Rev;
use ufs::dev::{DevCfg, DevFault};
use ufs::drv::{Drv, DrvFault};
use ufs::hci::HciFault;
use ufs::rules::Rule;
use ufs::scen::{session, Opts};
use ufs::sys::Sys;

pub struct Run {
    pub rules: Vec<Rule>,
    pub res: Result<(), String>,
    pub sys: Sys,
    pub stats: ufs::drv::Stats,
}

pub fn run_cfg(cfg: DevCfg, df: DrvFault, mf: DevFault, hf: HciFault, o: &Opts) -> Run {
    let mut sys = Sys::new(cfg);
    sys.set_dev_fault(mf);
    sys.set_hci_fault(hf);
    let mut d = Drv::new(sys, o.seed);
    d.fault = df;
    let res = session(&mut d, o);
    let stats = d.st.clone();
    let sys = d.e;
    let mut rules = sys.chk.rules();
    rules.extend(sys.hchk.rules());
    rules.sort();
    rules.dedup();
    Run { rules, res, sys, stats }
}

pub fn opts(seed: u64) -> Opts {
    Opts { seed, ..Opts::default() }
}

pub fn run(df: DrvFault, mf: DevFault, hf: HciFault, seed: u64) -> Run {
    run_cfg(DevCfg::default(), df, mf, hf, &opts(seed))
}

pub fn rev_cfg(rev: Rev) -> DevCfg {
    DevCfg { rev, ..DevCfg::default() }
}

pub fn dump(r: &Run) -> String {
    let mut v: Vec<String> = r.sys.chk.rep.viol.iter().take(6).map(|v| v.to_string()).collect();
    v.extend(r.sys.hchk.rep.viol.iter().take(6).map(|v| v.to_string()));
    format!("rules {:?} res {:?}\n{}", r.rules.iter().map(|x| x.id()).collect::<Vec<_>>(), r.res, v.join("\n"))
}
