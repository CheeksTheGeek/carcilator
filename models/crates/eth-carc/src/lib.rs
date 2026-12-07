// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `eth` models as Carcilator foreign modules.
//!
//! * [`EthXgmiiLink`]: CLOCKED on the XGMII clock: both directions of a 10 Gb/s link, assembled into frames and judged by the XGMII and MAC checkers; it ends the run.
//! * [`EthGmiiMon`], [`EthMiiMon`]: COMBINATIONAL monitors of the GMII / MII pins (exact setup / hold / clock-to-output timing); they end the run.
//! * [`EthPcsMon`] (CLOCKED: a transmitting 10GBASE-R PCS at the block interface) and [`EthPcsSrc`] (CLOCKED: the PMA side towards a receiving PCS, with a model of the lock and BER diagrams).
//! * [`EthMdioPhy`] (CLOCKED on MDC: the PHY and MMD register models) and [`EthMdioMon`] (COMBINATIONAL bus monitor, ends the run).
//!
//! Facts inherited from the other wrappers (docs/ref/carcilator-findings.md 6, 7): every output is set on EVERY evaluation, an unknown (X / Z) pin value is
//! never indexed or trusted: it is counted and fails the run.
//!
//! Output lines: `ETH VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>`, at the end `ETH E2E PASS [<instance>] <counters>` or
//! `ETH E2E FAIL [<instance>]: <reason>` followed by `ETH RULES [<instance>] <sorted ids>` (every rule id any module reported in this run, process wide),
//! then `$finish`.

pub mod common;
pub mod fec;
pub mod hs;
pub mod lf;
pub mod link;
pub mod mdio;
pub mod p119;
pub mod pd;
pub mod rx;
pub mod rsfec;
pub mod t136;
pub mod ml;
pub mod nic;
pub mod pcs;
pub mod xmii;

pub use fec::EthFecMon;
pub use hs::{EthAnMon, EthEeeMon, EthMergeMon, EthTrainMon};
pub use lf::EthLfMon;
pub use p119::EthP119Mon;
pub use pd::EthPdMon;
pub use rx::{EthAnRxMon, EthEeeRxMon, EthKrMon, EthMlRxMon4, EthMlRxMon20, EthRsDecMon, EthFecRxMon};
pub use link::EthXgmiiLink;
pub use mdio::{EthMdioMon, EthMdioPhy};
pub use rsfec::{EthRs25Mon, EthRsfecMon};
pub use ml::{EthMlMon4, EthMlMon20};
pub use nic::EthNicPartner;
pub use pcs::{EthPcsMon, EthPcsSrc};
pub use t136::{EthT136Mon, EthT136Tick};
pub use xmii::{EthGmiiMon, EthMiiMon};
