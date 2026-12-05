// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR / NV-DDR2 / NV-DDR3 rules of the checker (filled in after the SDR path is through the whole bar).

use crate::Ps;
use crate::checker::Checker;
use crate::pins::{PinsIn, PinsOut};

#[derive(Default, Clone, Debug)]
pub struct DdrChk {
    pub t_last: Ps,
}

impl Checker {
    pub(crate) fn ddr_edges(&mut self, _t: Ps, _q: &PinsIn, _p: &PinsIn, _qo: &PinsOut, _o: &PinsOut) {}
    pub(crate) fn ddr_hold(&mut self, _t: Ps, _q: &PinsIn, _p: &PinsIn, _dq_changed: bool) {}
}
