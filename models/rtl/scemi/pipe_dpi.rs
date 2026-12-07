// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DPI module of the pipe example (rtl/scemi/tb_pipe.sv). Carcilator compiles this file into the model (it contains no `main`, so
//! it is the design's DPI module); `--rust-dep scemi-carc=crates/scemi-carc` makes the `scemi_carc` crate visible to it.
//! The imports of `scemi_pipes.sv` are served by the macros: the host program is `scemi_carc::hosts::setup`.

scemi_carc::scemi_dpi_core!(scemi_carc::hosts::setup);
scemi_carc::scemi_dpi_in_pipe!();
scemi_carc::scemi_dpi_out_pipe!();
