// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HDMI 2.0 / 2.1 models as Carcilator foreign modules. The shared plumbing (parameters, pins, the rule registry, `finish`) is `hdmi_carc::common`; one module per slice
//! (`tmds20`: scrambled TMDS link + SCDC; `frl`: Fixed Rate Link; `ext`: VRR / ALLM / EMP; `earc`: eARC), each declared in `tools/hdmi2/shell.d/<slice>.py`.
//! Output lines are those of `hdmi-carc` (`HDMI VIOLATION ..`, `HDMI E2E PASS|FAIL ..`, `HDMI RULES [..] ids`).

pub use hdmi_carc::common;

pub mod tmds20;

pub use tmds20::{Hdmi2DdcSink, Hdmi2LinkSink};
pub mod frl;

pub use frl::Hdmi2FrlSink;
pub mod earc;
pub mod ext;

pub use earc::{Hdmi2DmacMon, Hdmi2EarcMon, Hdmi2EarcTx};
pub use ext::Hdmi2ExtMon;
