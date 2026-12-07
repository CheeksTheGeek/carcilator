// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! xHCI (eXtensible Host Controller Interface for USB, Revision 2.0): codecs, controller model, driver and checker.

pub mod backend;
pub mod checker;
pub mod ctx;
pub mod driver;
pub mod model;
pub mod regs;
pub mod scenario;
pub mod sim;
pub mod trb;
pub mod pinlink;
