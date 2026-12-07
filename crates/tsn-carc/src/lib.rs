// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `tsn` models as Carcilator foreign modules.
//!
//! * [`TsnPortMon`]: CLOCKED on the XGMII clock: a transmitting Bridge Port (frames and side bands), judged by the `eth` XGMII / MAC checkers and the TSN port judge; it ends the run.
//!
//! Facts inherited from the `eth-carc` wrappers (docs/ref/carcilator-findings.md 6, 7): every output is set on EVERY evaluation, an unknown (X / Z) pin value is
//! never indexed or trusted: it is counted and fails the run.
//!
//! Output lines: `TSN VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>`, at the end `TSN E2E PASS [<instance>] <counters>` or
//! `TSN E2E FAIL [<instance>]: <reason>` followed by `TSN RULES [<instance>] <sorted ids>` (every rule id any module reported in this run, process wide, `ETH-*` included), then `$finish`.

#![allow(clippy::collapsible_if, clippy::too_many_arguments)]

pub mod common;
pub mod gptp;
pub mod port;

pub use gptp::TsnGptpMon;
pub use port::TsnPortMon;
