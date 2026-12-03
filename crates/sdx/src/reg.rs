// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The scenario registry shared by the unit tests, the Carcilator modules and the run scripts: a scenario name selects a card model, a
//! host program and a rule checker; a fault name (the `name()` of the fault enum of the scenario's group) selects the injected defect.

use crate::chk::PhysChecker;
use crate::eng::Dev;
use crate::fault::PFault;
use crate::link::{BusMon, Link};
use crate::phys::{PhysCfg, PhysDev};
use crate::rev::SdRev;
use crate::scen::Sc;

/// Scenario names of the SD bus.
pub const SCENARIOS: &[&str] = &["phys_sduc", "phys_sdhc"];

fn pfault(f: &str) -> PFault {
    if f.is_empty() { PFault::None } else { PFault::parse(f).unwrap_or_else(|| panic!("sdx: unknown +SDX_FAULT={f} for a phys scenario")) }
}

/// The card model of a scenario.
pub fn make_dev(sc: &str, fault: &str) -> Box<dyn Dev> {
    match sc {
        "phys_sduc" | "phys_sdhc" => {
            let mut cfg = if sc == "phys_sduc" { PhysCfg::sduc() } else { PhysCfg::sdhc() };
            cfg.fault = pfault(fault);
            Box::new(PhysDev::new(cfg))
        }
        _ => panic!("sdx: unknown +SDX_SC={sc} (known: {SCENARIOS:?})"),
    }
}

/// The host program of a scenario; returns the scoreboard mismatches.
pub fn run_prog(sc: &str, fault: &str, l: &mut dyn Link) -> Vec<String> {
    match sc {
        "phys_sduc" | "phys_sdhc" => Sc::new(l, sc == "phys_sduc", pfault(fault)).run(),
        _ => panic!("sdx: unknown +SDX_SC={sc}"),
    }
}

/// The rule checker of a scenario held to revision `rev` (the latest when `None`).
pub fn make_mon(sc: &str, rev: Option<&str>) -> Box<dyn BusMon> {
    match sc {
        "phys_sduc" | "phys_sdhc" => {
            let mut c = PhysChecker::new();
            if let Some(r) = rev {
                c.rev = SdRev::parse(r).unwrap_or_else(|| panic!("sdx: unknown +SDX_REV={r}"));
            }
            Box::new(c)
        }
        _ => panic!("sdx: unknown +SDX_SC={sc}"),
    }
}
