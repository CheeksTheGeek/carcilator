// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR data-interface layer of the target (ONFI 5.2 Section 4.3.2, 4.20.2). Pins: `we_n` is CLK, `re_n` is W/R_n.
//!
//! * Bus state sampled on every CLK rising edge with CE_n low (Table 4-5): CLE ALE W/R_n = 1 0 1 command, 0 1 1 address (DQ latched on
//!   that edge), 1 1 1 data input, 1 1 0 data output, 0 0 x idle / bus driving.
//! * Data input: every data-input bus state grants two latches; the host's DQS edges latch (rising = even byte, falling = odd byte).
//!   A DQS edge with no grant outstanding is the preamble / postamble and is ignored. Set Features bytes arrive twice.
//! * Data output: the target drives DQS low `tDQSD` (max: the worst case a conforming target may show) after W/R_n falls; every CLK
//!   edge of a data-output bus state (the rising edge that samples it and the falling edge after it) produces a DQS edge `tDQSCK`
//!   (max) later with a new DQ item: valid from `tDQSQ` (max) after that DQS edge, unknown again `tQH` after it. Read ID / Read
//!   Status / Get Features repeat each byte twice. DQ / DQS are released `tDQSHZ` (max) after W/R_n rises.
//!
//! Defined here: ODT, VREFQ, the complementary pins and CLK-stopped data input are not modelled.

use crate::Ps;
use crate::cfg::DevFault;
use crate::device::Device;
use crate::pins::PinsIn;
use crate::spec::Iface;

/// A device under fault injection runs at the limit it breaks: `base + fault_ps - fault_sub` (limit + 1 ps, the limit, limit - 1 ps).
fn adj(d: &Device, f: DevFault, base: Ps) -> Ps {
    if d.fault() == f { (base + d.nand.cfg.fault_ps).saturating_sub(d.nand.cfg.fault_sub) } else { base }
}

/// One output item (a DQS edge with a DQ byte) for the CLK edge at `t`.
fn item(d: &mut Device, t: Ps, level: bool) {
    let dup = d.nand.out_dup();
    if !dup || !d.dd.out_toggle {
        d.dd.out_cur = d.nand.dout(t);
    }
    d.dd.out_toggle = !d.dd.out_toggle;
    let cur = d.dd.out_cur;
    let mut e = t + adj(d, DevFault::TdqsckLate, d.tim.max("tDQSCK"));
    if d.fault() == DevFault::TdqsckEarly {
        e = t + (d.tim.min("tDQSCK") + d.nand.cfg.fault_sub).saturating_sub(d.nand.cfg.fault_ps);
    }
    d.push_dqs(e, level, false);
    let dqsq = adj(d, DevFault::TdqsqLate, d.tim.max("tDQSQ"));
    d.push_dq(e + dqsq, cur, 0);
    let tqh_fs = d.tim.min_fs("tCKH(abs)").unwrap_or(0) - d.tim.max_fs("tQHS").unwrap_or(0);
    let mut tqh = ((tqh_fs.max(0) + 999) / 1000) as Ps;
    if d.fault() == DevFault::TqhEarly {
        tqh = (tqh + d.nand.cfg.fault_sub).saturating_sub(d.nand.cfg.fault_ps);
    }
    d.push_dq(e + tqh, cur, 0xFF);
}

pub fn eval_nvddr(d: &mut Device, t: Ps, p: &PinsIn) {
    let q = d.prev();
    if q.ce_n && !p.ce_n {
        d.apply_pending_iface();
        if d.nand.iface != Iface::NvDdr {
            return;
        }
        d.bump();
        d.dd.nvq = 0;
        d.dd.nv_fall = false;
    }
    if p.ce_n {
        d.dd.nvq = 0;
        return;
    }
    // W/R_n: bus ownership
    if q.re_n && !p.re_n {
        d.bump();
        let dqsd = adj(d, DevFault::TdqsdLate, d.tim.max("tDQSD"));
        d.dd.out_toggle = false;
        d.push_dqs(t + dqsd, false, false);
        d.push_dqs_oe(t + dqsd, true);
        d.push_oe(t + dqsd, true);
        d.push_dq(t + dqsd, 0, 0xFF);
    }
    if !q.re_n && p.re_n {
        d.bump();
        d.dd.nv_fall = false;
        let dz = adj(d, DevFault::TdqshzLate, d.tim.max("tDQSHZ"));
        d.push_oe(t + dz, false);
        d.push_dqs_oe(t + dz, false);
    }
    // CLK rising edge: sample the bus state
    if !q.we_n && p.we_n {
        match (p.cle, p.ale, p.re_n) {
            (true, false, true) => {
                let wb = d.wb_delay();
                d.nand.cmd(t, p.dq, wb);
                d.dd.nvq = 0;
                d.dd.feat_toggle = false;
            }
            (false, true, true) => {
                d.nand.addr(t, p.dq);
                d.dd.nvq = 0;
                d.dd.feat_toggle = false;
            }
            (true, true, true) => {
                if d.nand.expects_din() {
                    d.dd.nvq += 2;
                }
            }
            (true, true, false) => {
                if d.nand.out_active() {
                    item(d, t, true);
                    d.dd.nv_fall = true;
                }
            }
            _ => {}
        }
    }
    if q.we_n && !p.we_n && d.dd.nv_fall {
        d.dd.nv_fall = false;
        item(d, t, false);
    }
    // data input: the host's DQS edges
    if p.re_n && q.dqs != p.dqs && p.host_dqs_oe && d.dd.nvq > 0 {
        d.dd.nvq -= 1;
        crate::ddr::latch_din(d, t, p.dq);
    }
}
