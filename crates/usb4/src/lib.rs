// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Simulator-independent USB4 Version 2.0 models: the transport layer, the configuration layer (control packets, configuration spaces, router operations, DROM), time
//! synchronization, the connection manager flow, the tunneling adapter layers and the rule checker. Sources, "defined here" choices, the CTS map: `docs/ref/usb4/README.md`.
//! "USB4 n" in the rule catalogue is the USB4 Specification Version 2.0 (November 2025) cited by section / table, with the V1 / V2 ECNs where one changes the text.

pub mod codec;
pub mod cfg;
pub mod ctrl;
pub mod ops;
pub mod router;
pub mod tlp;
pub mod cm;
pub mod drom;
pub mod net;
pub mod chk;
pub mod chk_proto;
pub mod chk_ext;
pub mod chk_nhi;
pub mod dvsec;
pub mod nhi_regs;
pub mod ptm;
pub mod iface;
pub mod mutation;
pub mod rules;

pub use chk::Checker;
pub use rules::Rule;
pub mod pcie;
pub mod dp;
pub mod nhi;
pub mod tmu;
pub mod tmu_id;
pub mod usb3;
pub mod ids;
