// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HDMI 1.4 models (DVI 1.0 compatible), written from the HDMI Specification Version 1.4 (see `docs/ref/hdmi/README.md` for the sources, every
//! interpretation and every "defined here" choice; the rule catalogue is `docs/ref/hdmi/rules.md`). Pure Rust, simulator independent.
//!
//! * [`tmds`]: control / TERC4 / video characters, guard bands, the DC-balancing encoder and its decoder.
//! * [`bch`], [`packet`], [`infoframe`]: data island packets with BCH parity, packet builders and parsers, AVI / Audio / Vendor Specific InfoFrames.
//! * [`deepcolor`]: pixel packing for 24 / 30 / 36 / 48 bit colour, HSYNC / VSYNC groups, YCbCr 4:2:2.
//! * [`stream`]: a character stream builder; [`source`] (a complete HDMI / DVI source) and [`sink`] (a complete sink) at the TMDS-character level.
//! * [`link`]: the period tracker both the sink and the checker are built on; [`checker`]: the link rule checker.
//! * [`edid`], [`ddc`]: E-EDID with the CEA extension and the HDMI VSDB, the E-DDC target (segment pointer + the `periph` I2C EEPROM), the DDC / HPD checker.
//! * [`cec`]: the CEC line (bit timing, frames, arbitration), a node model and the CEC checker.
//!
//! Time is picoseconds ([`Ps`]); the pin-level models follow the time contract of `periph` (`eval(t, pins)`).

pub mod bch;
pub mod cec;
pub mod checker;
pub mod ddc;
pub mod deepcolor;
pub mod earc;
pub mod earc_rules;
pub mod edid;
pub mod frl;
pub mod ext;
pub mod hf_vsdb;
pub mod infoframe;
pub mod link;
pub mod link20;
pub mod mutation;
pub mod packet;
pub mod descr;
pub mod rev;
pub mod scramble;
pub mod rules;
pub mod rules20;
pub mod scdc;
pub mod sink;
pub mod source;
pub mod stream;
pub mod tmds;
pub mod ycc420;

pub use periph::{MS, NS, Ps, Rng, US, Violation};
