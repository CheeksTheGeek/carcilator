// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared test harness: run the session on the in-process model with the checker attached.
#![allow(dead_code)]
use nvme::checker::{Checker, Rule, Traced};
use nvme::driver::{DrvFault, NvmeDriver, Stats};
use nvme::mem::block_on;
use nvme::model::{IntrMode, ModelFault, NvmeCfg};
use nvme::scenario::Opts;
use nvme::sim::Sim;
use std::cell::RefCell;
use std::rc::Rc;

pub struct Run {
    pub rules: Vec<Rule>,
    pub res: Result<Stats, String>,
    pub chk: Rc<RefCell<Checker>>,
}

pub fn run_cfg(cfg: NvmeCfg, df: DrvFault, mf: ModelFault, o: Opts) -> Run {
    let msix = cfg.intr == IntrMode::Msix;
    let vectors = cfg.nvec;
    let table = cfg.msix_table;
    let pmr_bytes = cfg.pmr_kib as u64 * 1024;
    let sim = Sim::new(cfg);
    sim.fault(mf);
    let chk = Rc::new(RefCell::new(Checker::new()));
    chk.borrow_mut().msix = msix;
    chk.borrow_mut().msix_table = table;
    chk.borrow_mut().pmr_bytes = pmr_bytes;
    chk.borrow_mut().vectors = vectors;
    let mut d = NvmeDriver::new(Traced::new(sim, chk.clone()), 0x10_0000);
    d.fault = df;
    if pmr_bytes != 0 {
        d.pmr_bytes = pmr_bytes;
    }
    let res = block_on(nvme::scenario::session(&mut d, o));
    let rules = chk.borrow().rules();
    Run { rules, res, chk }
}

pub fn opts(seed: u64) -> Opts {
    Opts { seed, coalescing: true, ..Opts::default() }
}

pub fn run(df: DrvFault, mf: ModelFault, seed: u64) -> Run {
    run_cfg(NvmeCfg::default(), df, mf, opts(seed))
}

pub fn dump(r: &Run) -> String {
    let c = r.chk.borrow();
    let v: Vec<String> = c.viol.iter().take(8).map(|v| v.to_string()).collect();
    format!("rules {:?} res {:?}\n{}", r.rules.iter().map(|x| x.id()).collect::<Vec<_>>(), r.res.as_ref().map(|_| "ok"), v.join("\n"))
}
