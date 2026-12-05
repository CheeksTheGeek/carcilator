// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR / NV-DDR2 / NV-DDR3 data-interface layers of the target (filled in after the SDR path is through the whole bar).

use crate::Ps;
use crate::device::Device;
use crate::pins::PinsIn;

#[derive(Default, Clone, Debug)]
pub struct DdrState {
    pub t_last: Ps,
}

pub fn eval_ddr(_d: &mut Device, _t: Ps, _p: &PinsIn) {}
