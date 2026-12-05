// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `ufs` models as Carcilator foreign modules on the UniPro T_CO_SAP boundary: one 32-bit word per link clock, `valid` and `last` (EOM) per
//! direction, one UPIU per message (JESD220 9.3: "once per UPIU with the EOM flag set"), plus RST_n and the three supply ramp levels.
//!
//! * [`UfsHost`]: the UFSHCI controller (`ufs::hci`), host memory, the UFSHCI checker (`ufs::hchk`) and the driver (`ufs::drv`, run on a
//!   thread through `ufs::scen::session`). Plusargs: `+UFS_DRVFAULT=<name>`, `+UFS_HCIFAULT=<name>`, `+UFS_SEED=n`, `+UFS_MIN` (the reduced
//!   scenario of the SV reference device), `+UFS_FASTPOWER` (1 ms supply ramps; the rail runs use the specification ramps).
//! * [`UfsDev`]: the device (`ufs::dev`), plusargs `+UFS_DEVFAULT=<name>`, `+UFS_REV=3.1|4.0`.
//! * [`UfsMon`]: the link monitor (`ufs::chk`), plusarg `+UFS_REV=`.
//!
//! Output: `UFS VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>`, `UFS E2E PASS [<i>] <counters>` or `UFS E2E FAIL [<i>]: <reason>`
//! from the host, `UFS MON [<i>] <counters>` and `UFS VIOLATIONS: <n>` from the monitor.

#![allow(clippy::collapsible_if, clippy::should_implement_trait)]

pub mod common;
pub mod devm;
pub mod host;
pub mod mon;

pub use devm::UfsDev;
pub use host::UfsHost;
pub use mon::UfsMon;
