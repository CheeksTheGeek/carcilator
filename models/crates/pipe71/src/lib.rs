// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PIPE Rev 7.1 (Intel ref. 643108) for every PHY mode the specification covers, beyond what `pcie-pipe` (PCIe, original architecture) and `usb3-pipe` (USB 3.2, original
//! architecture) model: the per-mode rate / width / PCLK tables generated from the specification text, the SerDes architecture, USB4, SATA, DisplayPort, MacCLK lanes, deep
//! power management, near-end loopback, Rx / Tx pair switching, with a PHY model, a MAC model and a protocol checker whose rules cite the specification.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop, clippy::collapsible_if, clippy::collapsible_match, clippy::type_complexity, clippy::manual_range_contains)]

pub mod checker;
pub mod mac;
pub mod mbus;
pub mod mode;
pub mod phy;
pub mod pins;
pub mod rules;
pub mod tables;
pub mod time;

pub use mode::{Arch, Mode};
