// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB host controller models written from the Intel xHCI 2.0, EHCI 1.0, OHCI 1.0a and UHCI 1.1 specifications (docs:
//! `docs/ref/usbhc/README.md`, rule catalogue `docs/ref/usbhc/rules.md`). Pure Rust, simulator independent.

pub mod legacy;
pub mod ehci;
pub mod mem;
pub mod ohci;
pub mod uhci;
pub mod xhci;

pub use periph::{Ps, Violation};
