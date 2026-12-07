// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB 2.0 models written from the specification (docs: `docs/ref/usb2/README.md`, rule catalogue `docs/ref/usb2/rules.md`).
//! Pure Rust, simulator independent.
//!
//! * [`crc`], [`pkt`]: CRC5 / CRC16, PIDs and the packet codec.
//! * [`line`]: speeds, NRZI, bit stuffing, SYNC / EOP as timed line edges and the edge decoder.
//! * [`checker`]: the line / packet / transaction protocol checker with named rules; [`wire`]: a timed bus recorder feeding it.
//! * [`desc`]: standard requests and descriptors. [`device`], [`host`], [`link`]: the device model, the (async) host controller
//!   model and the model-to-model bus at LS / FS / HS. [`utmi`]: the UTMI+ PHY + host model and the UTMI interface checker.

pub mod bc;
pub mod bench;
pub mod bus;
pub mod checker;
pub mod connect;
pub mod crc;
pub mod desc;
pub mod device;
pub mod e2e;
pub mod host;
pub mod hsic;
pub mod hsic_sim;
pub mod line;
pub mod link;
pub mod lpm;
pub mod lpm_sim;
pub mod eusb2;
pub mod eusb2_bench;
pub mod eusb2_hs;
pub mod eusb2_hsw;
pub mod eusb2_hsw_bench;
pub mod eusb2_l0;
pub mod eusb2_l0_bench;
pub mod eusb2_rsm;
pub mod eusb2_sim;
pub mod eusb2_v2;
pub mod eusb2_v2_bench;
pub mod eusb2x_bench;
pub mod otg;
pub mod otg_a;
pub mod otg_a_bench;
pub mod otg_a_sim;
pub mod otg_sim;
pub mod pins;
pub mod pkt;
pub mod rev;
pub mod rules;
pub mod tm;
pub mod utmi;
pub mod utmi_rules;
pub mod wire;
pub mod xfer;

pub use periph::{Ps, Violation};
pub use rules::Rule;
pub use utmi_rules::UtmiRule;
