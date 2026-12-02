// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Data_Reset rules of the checker (`UPD-D1 .. UPD-D8`, USB PD R3.3 7.1.2, 4.6, 7.31.9 and the ECN "Data Reset Vconn Power Cycling Timing").
//! The process after the GoodCRC of the Accept: the VCONN Source turns VCONN off within tVCONNZero; when the UFP was the VCONN Source it then sends PS_RDY and the DFP
//! reapplies VCONN, when the DFP was the VCONN Source it reapplies VCONN itself; the DFP sends Data_Reset_Complete after tDataReset.

use super::{Checker, Dr, Frame, Key, limu};
use crate::cc::{MS, Ps};
use crate::ev::Side;
use crate::rules::Rule;

impl Checker {
    /// The Accept of a Data_Reset was acknowledged at `t0`.
    pub(crate) fn dr_start(&mut self, t0: Ps) {
        let dfp = if self.pe.roles[Side::Dut.idx()].dfp { Side::Dut } else { Side::Lp };
        let holder = if self.vconn_at(Side::Dut, t0) {
            Some(Side::Dut)
        } else if self.vconn_at(Side::Lp, t0) {
            Some(Side::Lp)
        } else {
            None
        };
        self.pe.dr = Some(Dr { t0, dfp, holder, off_at: None, ps_rdy_gc: None });
        // the Data Reset exits every Alternate Mode (PD 7.1.2 step 2)
        self.pe.alt.active.clear();
        if holder == Some(Side::Dut) {
            self.expect(Key::DrOff, t0 + limu("tVCONNZero_ms", 125) * MS, 0, Rule::DataResetVconnZero, "VCONN not off within tVCONNZero of the Accept of the Data_Reset");
        }
        if dfp == Side::Dut {
            self.expect(Key::DrFail, t0 + (limu("tDataResetFail_max_ms", 400) + limu("tInitiateErrorRecovery_ms", 15)) * MS, 0, Rule::DataResetFailDfp, "no Data_Reset_Complete and no ErrorRecovery within tDataResetFail");
        } else {
            self.expect(Key::DrFailUfp, t0 + (limu("tDataResetFailUFP_max_ms", 550) + limu("tInitiateErrorRecovery_ms", 15)) * MS, 0, Rule::DataResetFailUfp, "no Data_Reset_Complete and no ErrorRecovery within tDataResetFailUFP");
        }
    }

    /// A VCONN change of the DUT while a Data Reset runs.
    pub(crate) fn dr_dut_vconn(&mut self, t: Ps, on: bool) {
        let Some(mut d) = self.pe.dr else { return };
        let any = self.vconn_at(Side::Dut, t);
        if !on && !any && d.holder == Some(Side::Dut) && d.off_at.is_none() {
            d.off_at = Some(t);
            self.pe.dr = Some(d);
            self.resolve(Key::DrOff);
            if d.dfp == Side::Dut {
                self.expect(Key::DrOn, t + limu("tVCONNPowerCycle_ms", 25) * MS, 0, Rule::DataResetVconnCycle, "VCONN not back within tVCONNPowerCycle");
            }
        } else if on && any {
            // the DUT reapplies VCONN: the reference is the drop (DFP was the source) or the GoodCRC of the UFP's PS_RDY (DFP was not)
            let from = if d.dfp == Side::Dut { if d.holder == Some(Side::Dut) { d.off_at } else { d.ps_rdy_gc } } else { None };
            if let Some(from) = from {
                if t < from + limu("tVCONNReapplied_ms", 10) * MS {
                    self.flag(Rule::DataResetVconnReapplied, t, format!("VCONN reapplied {} us after the start, before tVCONNReapplied", (t - from) / 1_000_000));
                }
                self.resolve(Key::DrOn);
            }
        }
    }

    /// The DUT sends PS_RDY while a Data Reset runs. Returns whether it belonged to it.
    pub(crate) fn dr_dut_ps_rdy(&mut self, f: &Frame) -> bool {
        let Some(d) = self.pe.dr else { return false };
        if d.dfp == Side::Dut {
            return false;
        }
        if d.holder != Some(Side::Dut) || self.vconn_at(Side::Dut, f.start) {
            self.flag(Rule::DataResetPsRdy, f.start, "PS_RDY of the UFP before its VCONN is off (or while the DFP is the VCONN Source)");
        }
        true
    }

    /// The PS_RDY of the LP was acknowledged by the DUT (the DUT is the DFP and not the VCONN Source): it reapplies VCONN.
    pub(crate) fn dr_lp_ps_rdy(&mut self, t: Ps) -> bool {
        let Some(mut d) = self.pe.dr else { return false };
        if d.dfp != Side::Dut || d.holder == Some(Side::Dut) {
            return false;
        }
        d.ps_rdy_gc = Some(t);
        self.pe.dr = Some(d);
        self.expect(Key::DrOn, t + limu("tVCONNPowerCycle_ms", 25) * MS, 0, Rule::DataResetVconnCycle, "VCONN not applied within tVCONNPowerCycle of the UFP's PS_RDY");
        true
    }

    /// The DUT (the DFP) sends Data_Reset_Complete.
    pub(crate) fn dr_dut_complete(&mut self, f: &Frame) {
        let Some(d) = self.pe.dr else { return };
        if d.dfp != Side::Dut {
            return;
        }
        let dt = f.start.saturating_sub(d.t0);
        if f.start < d.t0 + limu("tDataReset_min_ms", 200) * MS || f.start > d.t0 + limu("tDataReset_max_ms", 250) * MS {
            self.flag(Rule::DataResetComplete, f.start, format!("Data_Reset_Complete {} ms after the Accept", dt / MS));
        }
        self.cancel(Key::DrFail);
        self.cancel(Key::DrOn);
        self.pe.dr = None;
    }

    /// The LP's Data_Reset_Complete was acknowledged.
    pub(crate) fn dr_lp_complete(&mut self) {
        self.cancel(Key::DrFailUfp);
        self.pe.dr = None;
    }
}
