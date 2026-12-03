// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `eth` models as Carcilator foreign modules.
//!
//! * [`EthXgmiiLink`]: CLOCKED on the XGMII clock: both directions of a 10 Gb/s link, assembled into frames and judged by the XGMII and MAC checkers; it ends the run.
//! * [`EthGmiiMon`], [`EthMiiMon`]: COMBINATIONAL monitors of the GMII / MII pins (exact setup / hold / clock-to-output timing); they end the run.
//! * [`EthMdioPhy`] (CLOCKED on MDC: the PHY and MMD register models) and [`EthMdioMon`] (COMBINATIONAL bus monitor, ends the run).
//!
//! Facts inherited from the other wrappers (docs/ref/carcilator-findings.md 6, 7): every output is set on EVERY evaluation, an unknown (X / Z) pin value is
//! never indexed or trusted: it is counted and fails the run.
//!
//! Output lines: `ETH VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>`, at the end `ETH E2E PASS [<instance>] <counters>` or
//! `ETH E2E FAIL [<instance>]: <reason>` followed by `ETH RULES [<instance>] <sorted ids>` (every rule id any module reported in this run, process wide),
//! then `$finish`.

pub mod common;
pub mod link;
pub mod mdio;
pub mod xmii;

pub use link::EthXgmiiLink;
pub use mdio::{EthMdioMon, EthMdioPhy};
pub use xmii::{EthGmiiMon, EthMiiMon};
