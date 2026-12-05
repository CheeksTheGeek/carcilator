// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `onfi` NAND target and checker as Carcilator foreign modules.
//!
//! Both modules are COMBINATIONAL (no `carc_clock`): Carcilator evaluates them on every input change, `io.time()` is the simulation
//! time, and the model is the time-driven `eval(t, pins)` of the `onfi` crate. The target has internal timers (output delays, busy
//! times), so both modules take a `wake` input that the testbench connects to a free-running clock: it guarantees an evaluation at
//! least every `WAKE_PS`, so a timer-driven output runs at most one wake period late, never early. Every output is set on every
//! evaluation (an unset output reads X).
//!
//! `onfi_nand` ports: inputs `wake` `ce_n` `cle` `ale` `we_n` `re_n` `wp_n` `dq[7:0]` (the resolved bus) `dqs` `h_dq_oe` `h_dqs_oe`
//! (the host drives); outputs `dq_o[7:0]` (four-state: unknown bits during the access window), `dq_oe`, `dqs_o`, `dqs_oe`, `rb_n`.
//! Parameters: `FAULT_PS` (how far past its limit a faulty output lands), plusarg `+ONFI_DEV_FAULT=<twb|trea|trhz|tchz|tfeat|trst|trloh|rdy>`
//! (a device-side rule break), `+ONFI_PAGE=<bytes>` is not supported (the geometry is the small test geometry).
//! `onfi_mon` ports: the same bus inputs plus `d_dq_oe`, `d_dq_x[7:0]`, `d_dqs_oe`, `d_rb_n` (the target's outputs); output `viol[31:0]`.
//! Parameters: `HOST_PERIOD_PS` (actual average host clock / strobe period for the relative limits, 0 = the mode's nominal one).
//! A line `ONFI VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>` per violation (40 printed per instance, all counted;
//! `+ONFI_PER_RULE=<n>` prints n per rule), `ONFI VIOLATIONS: <n>` from the last live monitor at the end of the run.

pub mod common;
pub mod nand;

pub use nand::{OnfiMon, OnfiNand};
