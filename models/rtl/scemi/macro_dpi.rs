// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DPI module of the macro example (rtl/scemi/tb_macro.sv). Carcilator compiles this file into the model (it contains no `main`);
//! `--rust-dep scemi-carc=crates/scemi-carc` makes the `scemi_carc` crate visible to it. The imports of `scemi_macros.sv` are served
//! by the macros; the host program is `scemi_carc::mi_hosts::setup`.

scemi_carc::scemi_dpi_core!(scemi_carc::mi_hosts::setup);
scemi_carc::scemi_dpi_mi!();
