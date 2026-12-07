// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD330-4 SPHBM4 (standard-package HBM4) quad-channel device model at the pins (docs/design/sphbm4.md).
//!
//! `Quad::eval(t_fs, &PinsIn) -> PinsOut` is the whole interface: call it on every input change with the resolved pins; the time unit is the
//! femtosecond (SD2). One [`Quad`] is one quad channel (four HBM4 channels behind one FEC-coded CA bus); a stack is eight of them
//! sharing RESET_n, the IEEE 1500 pins and CATTRIP. Violations are collected as [`Violation`]s (rule, time, citation).

pub mod chan;
pub mod cmd;
#[rustfmt::skip]
pub mod generated;
pub mod host;
pub mod ieee1500;
pub mod mr;
pub mod mutation;
pub mod pins;
pub mod quad;
pub mod rs;
pub mod rules;
pub mod timing;

pub use chan::{Channel, EcsEntry, Out};
pub use pins::{Bits, PinsIn, PinsOut};
pub use quad::Quad;
pub use rules::{ParamUse, Rule, Violation, classify_param};
pub use timing::{CheckMode, Config, Die, Height, InitLimits, Limits, Options, Uninit};
