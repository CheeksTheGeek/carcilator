// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR2 / NV-DDR3 data-interface layer of the target (ONFI 5.2 Section 4.20.3). NV-DDR is in `nvddr.rs`.
//!
//! * Command / address cycles: WE_n rising edge, as SDR (timing names tCALS / tCALH / tCAS / tCAH, Table 4-75).
//! * Data input burst (CLE = ALE = 0, WE_n high): the host drives DQS low (write preamble), the first DQS rising edge latches D0, the
//!   falling edge D1, ... The first falling edge after idle is the preamble. Set Features data bytes are sent twice (D0 D0 D1 D1):
//!   the target latches one copy.
//! * Data output burst: RE_n falls (preamble), the target drives DQS low `tDQSD` later; every following RE_n edge produces a DQS edge
//!   `tDQSRE` later, aligned with a new DQ byte (D0 on the first rising RE_n edge, D1 on the next falling one ...). DQ is unknown
//!   (four-state X) from the RE_n edge until the DQS edge. Read ID / Read Status / Get Features repeat each byte twice.
//! * The target releases DQ / DQS `tCHZ` after CE_n rises, `tCLHZ` after CLE / ALE rises or WE_n falls.
//!
//! Defined here: the complementary pins (RE_c, DQS_c), ODT, warm-up cycles, training and VREFQ are not modelled.

use crate::Ps;
use crate::cfg::DevFault;
use crate::device::Device;
use crate::pins::PinsIn;

#[derive(Default, Clone, Debug)]
pub struct DdrState {
    /// data input: 0 idle, 1 preamble seen, 2 active
    pub din: u8,
    pub feat_toggle: bool,
    /// data output: 0 idle, 1 preamble (RE_n fell), 2 active
    pub dout: u8,
    pub out_edges: u64,
    pub out_cur: u8,
    pub out_toggle: bool,
    pub rel_token: u64,
    pub t_last: Ps,
    /// NV-DDR: data-input latches granted, and a CLK fall owed to a data-output cycle
    pub nvq: u32,
    pub nv_fall: bool,
}

pub fn eval_ddr(d: &mut Device, t: Ps, p: &PinsIn) {
    if d.nand.iface == crate::spec::Iface::NvDdr {
        return crate::nvddr::eval_nvddr(d, t, p);
    }
    let q = d.prev();
    if q.ce_n && !p.ce_n {
        d.apply_pending_iface();
        if matches!(d.nand.iface, crate::spec::Iface::Sdr | crate::spec::Iface::NvDdr) {
            return;
        }
        d.bump();
        d.dd.din = 0;
        d.dd.dout = 0;
    }
    if !q.ce_n && p.ce_n {
        d.bump();
        let dly = d.tim.max("tCHZ") + if d.fault() == DevFault::TchzLate { d.nand.cfg.fault_ps } else { 0 };
        d.push_oe(t + dly, false);
        d.push_dqs_oe(t + dly, false);
        d.dd.din = 0;
        d.dd.dout = 0;
        return;
    }
    if p.ce_n {
        return;
    }
    let ca = p.cle || p.ale;
    // a command / address / WE_n fall ends a burst: release the outputs within tCLHZ
    if (!q.cle && p.cle || !q.ale && p.ale || q.we_n && !p.we_n) && d.dd.dout != 0 {
        d.bump();
        d.dd.dout = 0;
    }
    if (!q.cle && p.cle) || (!q.ale && p.ale) || (q.we_n && !p.we_n) {
        d.dd.din = 0;
    }
    // command / address / (confirm) latch
    if !q.we_n && p.we_n {
        let wb = d.wb_delay();
        if p.cle && !p.ale {
            d.nand.cmd(t, p.dq, wb);
        } else if p.ale && !p.cle {
            d.nand.addr(t, p.dq);
        }
    }
    if ca {
        return;
    }
    // data input
    if p.we_n && d.nand.expects_din() && q.dqs != p.dqs {
        if !p.dqs {
            // falling edge
            if d.dd.din == 0 {
                d.dd.din = 1;
            } else if d.dd.din == 2 {
                latch_din(d, t, p.dq);
            }
        } else {
            d.dd.din = 2;
            latch_din(d, t, p.dq);
        }
    }
    // data output
    if q.re_n != p.re_n && d.nand.out_active() && !p.cle && !p.ale {
        // a device under fault injection runs at the limit it breaks: tDQSD(max) / tDQSRE(max) + fault_ps - fault_sub
        let (dqsd, late) = if d.fault() == DevFault::TdqsdLate {
            (d.tim.max("tDQSD"), d.nand.cfg.fault_ps.saturating_sub(d.nand.cfg.fault_sub))
        } else {
            (d.tim.min("tDQSD"), 0)
        };
        let dqsre = if d.fault() == DevFault::TdqsreLate {
            (d.tim.max("tDQSRE") + d.nand.cfg.fault_ps).saturating_sub(d.nand.cfg.fault_sub)
        } else if d.fault() == DevFault::TdqsreEarly {
            (d.tim.min("tDQSRE") + d.nand.cfg.fault_sub).saturating_sub(d.nand.cfg.fault_ps)
        } else {
            d.tim.min("tDQSRE")
        };
        if d.dd.dout == 0 {
            if !p.re_n {
                // preamble: the target starts driving DQS low
                d.bump();
                d.dd.dout = 1;
                d.dd.out_edges = 0;
                d.dd.out_toggle = false;
                d.push_dqs(t + dqsd + late, false, false);
                d.push_dqs_oe(t + dqsd + late, true);
                d.push_oe(t + dqsd + late, true);
                d.push_dq(t + dqsd + late, 0, 0xFF);
            }
        } else {
            d.dd.dout = 2;
            // a new byte every edge, except for the commands that repeat each byte
            let dup = d.nand.out_dup();
            let new_byte = !dup || !d.dd.out_toggle;
            if new_byte {
                d.dd.out_cur = d.nand.dout(t);
            }
            d.dd.out_toggle = !d.dd.out_toggle;
            d.dd.out_edges += 1;
            let level = p.re_n; // DQS follows RE_n
            let cur = d.dd.out_cur;
            // DQ unknown for tDQSQ before the DQS edge, valid from the DQS edge on
            let dqsq = d.tim.max("tDQSQ").min(dqsre);
            d.push_dq(t + dqsre - dqsq, cur, 0xFF);
            d.push_dq(t + dqsre, cur, 0);
            d.push_dqs(t + dqsre, level, false);
            // the burst ends tRC after the last edge: release DQ / DQS (cancelled by the next edge)
            let tail = d.tim.min("tRC(avg) or tRC");
            d.push_rel(t + dqsre + tail);
        }
    }
}

pub(crate) fn latch_din(d: &mut Device, t: Ps, b: u8) {
    let wb = d.wb_delay();
    if d.nand.in_feat_data() {
        // Set Features: every byte is sent twice, the target latches one copy
        d.dd.feat_toggle = !d.dd.feat_toggle;
        if d.dd.feat_toggle {
            d.nand.din(t, b, wb);
        }
    } else {
        d.nand.din(t, b, wb);
    }
}
