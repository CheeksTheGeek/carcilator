// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `hdmi` models as Carcilator foreign modules.
//!
//! * [`HdmiLinkSink`]: CLOCKED on the TMDS clock (`carc_clock = "tmds_clk"`): the link receiver + rule checker + bit-exact frame / audio comparison; it ends the run.
//! * [`HdmiDdcSink`], [`HdmiCecNode`], [`HdmiCecMon`]: COMBINATIONAL (no `carc_clock`), evaluated on every input change with `io.time()` as the simulation time and a `wake`
//!   clock input that guarantees an evaluation at least every `WAKE_PS` (a model is at most one wake period late, never early; the contract of `crates/periph-carc`).
//!
//! Facts inherited from the other wrappers (docs/ref/carcilator-findings.md 6, 7): every output is set on EVERY evaluation, open-drain lines are `*_lo` pull-low
//! outputs that the testbench wire-ANDs.
//!
//! Output lines: `HDMI VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>` (also `I2C VIOLATION` from the periph checker and `CEC VIOLATION`), at the end
//! `<HDMI|CEC> E2E PASS [<instance>] <counters>` or `<HDMI|CEC> E2E FAIL [<instance>]: <reason>` followed by `HDMI RULES [<instance>] <sorted ids>` (every rule id any module reported in
//! this run, process wide), then `$finish`.

pub mod cec;
pub mod common;
pub mod ddc;
pub mod link;

pub use cec::{HdmiCecMon, HdmiCecNode};
pub use ddc::HdmiDdcSink;
pub use link::HdmiLinkSink;
