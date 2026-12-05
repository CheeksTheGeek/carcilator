// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The scenario registry shared by the unit tests, the Carcilator modules and the run scripts: a scenario name selects a card model, a
//! host program and a rule checker; a fault name (the `name()` of the fault enum of the scenario's group) selects the injected defect.

use crate::chk::PhysChecker;
use crate::eng::Dev;
use crate::fault::{PFault, SFault};
use crate::link::{BusMon, Link};
use crate::phys::{PhysCfg, PhysDev};
use crate::rev::SdRev;
use crate::scen::Sc;
use crate::sdio::{SdioCfg, SdioDev};
use crate::sdio_chk::SdioChecker;
use crate::sdio_scen::SdioSc;

/// Scenario names of the SD bus.
pub const SCENARIOS: &[&str] = &["phys_sduc", "phys_sdhc", "sdio", "sdhci", "sdhci4"];

fn sfault(f: &str) -> SFault {
    if f.is_empty() { SFault::None } else { SFault::parse(f).unwrap_or_else(|| panic!("sdx: unknown +SDX_FAULT={f} for the sdio scenario")) }
}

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
        "sdio" => Box::new(SdioDev::new(SdioCfg { fault: sfault(fault), ..SdioCfg::default() })),
        // the card of the SD Host Controller scenario: an SDHC card (the controller's driver does the initialisation)
        "sdhci" => Box::new(PhysDev::new(PhysCfg::sdhc())),
        // the Version 4 scenario: the same card behind the test wrapper that answers CMD13 with argument bits 7:0 = E5h with OUT_OF_RANGE (the response error check)
        "sdhci4" => Box::new(crate::sdhci::v4::ErrDev { inner: PhysDev::new(PhysCfg::sdhc()) }),
        _ => panic!("sdx: unknown +SDX_SC={sc} (known: {SCENARIOS:?})"),
    }
}

/// The host program of a scenario; returns the scoreboard mismatches.
pub fn run_prog(sc: &str, fault: &str, l: &mut dyn Link) -> Vec<String> {
    match sc {
        "phys_sduc" | "phys_sdhc" => Sc::new(l, sc == "phys_sduc", pfault(fault)).run(),
        "sdio" => SdioSc::new(l, sfault(fault)).run(),
        "sdhci" | "sdhci4" => panic!("sdx: the sdhci scenarios are run by the sdhci_sys module (the driver program), not by a bus host"),
        _ => panic!("sdx: unknown +SDX_SC={sc}"),
    }
}

/// The rule checker of a scenario held to revision `rev` (the latest when `None`).
pub fn make_mon(sc: &str, rev: Option<&str>) -> Box<dyn BusMon> {
    match sc {
        "phys_sduc" | "phys_sdhc" | "sdhci" | "sdhci4" => {
            let mut c = PhysChecker::new();
            if let Some(r) = rev {
                c.rev = SdRev::parse(r).unwrap_or_else(|| panic!("sdx: unknown +SDX_REV={r}"));
            }
            Box::new(c)
        }
        "sdio" => Box::new(SdioChecker::new()),
        _ => panic!("sdx: unknown +SDX_SC={sc}"),
    }
}
