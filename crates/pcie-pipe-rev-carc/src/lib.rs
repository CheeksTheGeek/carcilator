// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `PipePhyRev`: the PIPE PHY foreign module `pcie_pipe_carc::PipePhyCore` built with the revision rule table of `pcie-rev`
//! (`pcie_rev::applies_index`), so that `+PIPE_SPEC_REV=<rev>` reports only the rules that exist at that revision. Same ports, parameters and plusargs as `PipePhyCore`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use pcie_pipe_carc::PipePhyCore;

pub struct PipePhyRev(PipePhyCore);

impl Foreign for PipePhyRev {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        PipePhyRev(PipePhyCore::with_applies(init, pcie_rev::applies_index))
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        self.0.reset(io)
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        self.0.eval(io)
    }
}
