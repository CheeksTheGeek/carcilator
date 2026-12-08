// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The user refresh port of the Versal NoC DDRMC (PG313 v1.1, "User Refresh and ZQ Periodic Calibration", Table 14, Figure 23, Table 15).
//!
//! PG313 defines the four ports of Table 14 (`ref_req_*` obsolete and unused, `ref_rank_en_<channel>_<controller>[3:0]`, `ref_ack_<channel>_<controller>[3:0]`,
//! `ref_usr_port_available/cal_done`), the four-step handshake that increments a per-rank "pending refresh counter", the timing of Figure 23 / Table 15
//! (`t_EN_HOLD` min 0, `t_ACK_DLY` max 16 `mc_clk` cycles) and eight notes (7*tREFI request interval, 9*tREFI changeover, no execution while the port is
//! unavailable, ...). It does NOT define the NoC data path, an address for `DDRMC_MAIN.reg_config1`, or when exactly the refresh command goes out
//! ("as soon as the controller can halt system traffic and DRAM timing is safe"): those are "defined here" and listed in `docs/ref/memshell/versal-uref-rules.md`.
//!
//! * [`model`]: the DDRMC side (synchroniser, handshake FSM, pending counters, refresh scheduler) with 7 DDRMC faults,
//! * [`chk`]: the port monitor with its own shadow, rules `UR-1..13` ([`rules`]),
//! * [`bench`]: a PL handshake master + PS register script + model + monitor, the unit of the fault-isolation tests.

pub mod bench;
pub mod chk;
pub mod fault;
pub mod model;
pub mod rules;

pub use fault::Fault;
pub use model::{Cfg, In, Model, Out, Reg1};
pub use rules::Rule;
