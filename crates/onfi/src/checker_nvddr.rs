// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR rules of the checker (ONFI 5.2 Section 4.18.3, 4.19.2, 4.20.2).

use crate::Ps;
use crate::checker::Checker;
use crate::pins::{PinsIn, PinsOut};

#[derive(Default, Clone, Debug)]
pub struct NvChk {
    pub t_last: Ps,
}

impl Checker {
    pub(crate) fn nvddr_edges(&mut self, _t: Ps, _q: &PinsIn, _p: &PinsIn, _qo: &PinsOut, _o: &PinsOut) {}
    pub(crate) fn nvddr_hold(&mut self, _t: Ps, _q: &PinsIn, _p: &PinsIn, _dq_changed: bool) {}
}
