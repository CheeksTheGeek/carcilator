// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! The scenarios that drive the flit ports, the spec PHY and the Retimer with a Flit Mode node, generic over [`crate::node::TestNode`]: each `pub fn` is one test.
//! `pcie-flit-phy`'s own tests run them with the GPL double [`crate::toy::ToyNode`]; the proprietary `pcie-flit-bind` runs the same functions with the `pcie-flit` model.

pub mod flit_over_pipe;
pub mod integrated;
pub mod l0p;
pub mod l0p_retimer;
pub mod retimer_latency;
pub mod trained;
