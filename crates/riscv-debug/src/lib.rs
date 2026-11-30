// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RISC-V External Debug Support 0.13.2 over JTAG, written from the public spec (`docs/ref/riscv-debug/README.md`, rule catalogue
//! `docs/ref/riscv-debug/rules.md`). Pure Rust, simulator independent, built on the `periph` JTAG TAP, driver and checker.
//!
//! * [`regs`]: DMI / DTM / dcsr register maps and field helpers.
//! * [`hart`]: a simple RV32 hart (RV32I subset + Zicsr, core debug CSRs) with RAM.
//! * [`dm`]: the reference Debug Module (dmcontrol, abstract commands, progbuf, system bus access, hart arrays, resets,
//!   authentication) with injectable faults.
//! * [`dtm`]: the JTAG DTM (IDCODE, dtmcs, dmi, BYPASS; busy / sticky error) as a `periph::jtag::TapExt`.
//! * [`bench`]: the [`bench::Jtag`] transport trait and a pin-level bench over the periph JTAG driver, TAP and checker.
//! * [`debugger`]: the host debugger (examine, halt, resume, step, registers, memory via abstract / system bus / program buffer).

// the DMI error response carries no information (spec 6.1.5: dmistat 2 only), so `Result<_, ()>` is the faithful type
#![allow(clippy::result_unit_err)]

pub mod bench;
pub mod checker;
pub mod debugger;
pub mod dm;
pub mod dtm;
pub mod hart;
pub mod regs;
pub mod scenario;
pub mod scan;
