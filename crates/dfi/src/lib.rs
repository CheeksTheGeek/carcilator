// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DFI 5.x / 6.0 interface definitions and a protocol checker generic over the memory type (docs/design/dfi.md, docs/ref/dfi/rules-dfi6.md).
//!
//! The definitions follow DFI 6.0.1 (DDR PHY Interface, Version 6.0.1, June 2026), which keeps the 5.x interface families of DDR5 and LPDDR5
//! (5.2: separate command and data frequency ratios; 5.0: independent control / data low power handshakes, WCK control; the signal-level form differs,
//! docs/ref/dfi/versions.md) and adds LPDDR6 and HBM4. A PHY attaches by producing
//! [`PhyCycle`]s from the [`McCycle`]s it receives and by giving the checker a [`Classifier`] for its memory's command encoding.

pub mod check;
pub mod mem;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod ratio;
pub mod rules;
pub mod signals;
pub mod types;

pub use check::{Checker, Classifier};
pub use mem::MemType;
pub use ratio::Ratio;
pub use rules::{RULES, RuleInfo, Side, Violation};
pub use signals::{Dir, Group, Phasing, SigDef, signal_defs};
pub use types::{CmdKind, CmdPhase, DataPhase, LinkCfg, MAXP, McCycle, PhyCycle, Timing};
