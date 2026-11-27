// SPDX-License-Identifier: GPL-3.0-or-later
//! The signal-integrity sublayer: C `codec_si.c` and `si_*.c`. Per-node state of every submodule is gathered in
//! `SiNodeState` (defined by group A4 in `codec_si.rs`, extended by A5).

/// C: codec_si.c/.h (A4)
pub mod codec_si;
/// C: si_channel.c/.h (A4)
pub mod channel;
/// C: si_eq.c/.h (A4)
pub mod eq;
/// C: si_noise.c/.h (A4)
pub mod noise;
/// C: si_margin.c/.h (A5)
pub mod margin;
/// C: si_com.c/.h (A5)
pub mod com;
/// C: si_pam4.c/.h (A5)
pub mod pam4;
/// C: si_stateye.c/.h (A5)
pub mod stateye;
/// C: si_compliance.c/.h (A5)
pub mod compliance;
/// C: si_gen7.c/.h (A5)
pub mod gen7;
/// PCIe Gen8 SI evaluation; no C counterpart (docs/design/pcie-gen8.md).
pub mod gen8;
/// C: si_ssc.c/.h (A5)
pub mod ssc;
