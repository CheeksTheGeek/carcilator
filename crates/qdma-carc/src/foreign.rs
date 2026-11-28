// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The qdma-shaped shell as a Carcilator foreign module (`docs/design/qdma-shell.md`):
//! `(* carc_foreign = "qdma_carc::QdmaCore", carc_clock = "axi_aclk" *)`. The ports are the Vivado names of `docs/ref/qdma_ports.md`;
//! the module looks them up by name, so a configuration that lacks a group (no streams, no bypass, no SR-IOV) simply has no ports of
//! that group. Behind the ports: `pcie4_carc::core::Core` and [`QdmaDev`].

use crate::axi::{Ar, Aw, LiteMIn, MmIn, MmOut, W};
use crate::cfg::ShellCfg;
use crate::env::*;
use crate::ports::*;
use crate::shell::QdmaDev;
use carcilator_rt::foreign::{Foreign, Init, Io};
use std::collections::HashMap;

/// Name -> port index, both directions.
struct Pins {
    i: HashMap<String, usize>,
    o: HashMap<String, usize>,
}

impl Pins {
    fn new(init: &Init<'_>) -> Pins {
        let i = init.inputs().iter().filter_map(|n| init.input_index(n).map(|k| (n.to_string(), k))).collect();
        let o = init.outputs().iter().filter_map(|n| init.output_index(n).map(|k| (n.to_string(), k))).collect();
        Pins { i, o }
    }

    fn has_in(&self, n: &str) -> bool {
        self.i.contains_key(n)
    }

    fn u(&self, io: &Io<'_>, n: &str) -> u64 {
        self.i.get(n).map_or(0, |&k| io.input_u64(k))
    }

    fn b(&self, io: &Io<'_>, n: &str) -> bool {
        self.u(io, n) & 1 != 0
    }

    /// The low `len` bytes of a (wide) input, X bits read as 0.
    fn bytes(&self, io: &Io<'_>, n: &str, len: usize) -> Vec<u8> {
        let Some(&k) = self.i.get(n) else { return vec![0; len] };
        let b = io.input(k);
        let (v, u) = (b.val_plane(), b.unk_plane());
        (0..len)
            .map(|j| {
                let w = v.get(j / 8).copied().unwrap_or(0) & !u.get(j / 8).copied().unwrap_or(0);
                (w >> (8 * (j % 8))) as u8
            })
            .collect()
    }

    fn set(&self, io: &mut Io<'_>, n: &str, v: u64) {
        if let Some(&k) = self.o.get(n) {
            io.set_output(k, v);
        }
    }

    fn set_bytes(&self, io: &mut Io<'_>, n: &str, data: &[u8]) {
        if let Some(&k) = self.o.get(n) {
            let width = (io.output_width(k) as usize).div_ceil(8);
            let mut words = vec![0u64; width.div_ceil(8).max(1)];
            for (j, b) in data.iter().take(width).enumerate() {
                words[j / 8] |= u64::from(*b) << (8 * (j % 8));
            }
            io.set_output_planes(k, &words, &[]);
        }
    }
}

pub struct QdmaCore {
    dev: QdmaDev,
    pins: Pins,
    /// Control inputs (valid / ready / request) whose X / Z is a protocol error, with their names.
    ctl: Vec<(usize, String)>,
    beat: usize,
    instance: String,
    lnk: bool,
    stopped: bool,
}

// SAFETY: the same argument as `pcie4_carc::Pcie4Core`: everything reachable through `Rc`/`RefCell` (the two core engines, their
// programs and mailboxes) is created by and owned by this one value, and a simulation stays on one thread; the engine thread of
// `task::Task` owns its own data and runs only while this value waits for it.
unsafe impl Send for QdmaCore {}

const CTL_NAMES: &[&str] = &[
    "sys_rst_n",
    "m_axi_awready",
    "m_axi_wready",
    "m_axi_bvalid",
    "m_axi_arready",
    "m_axi_rvalid",
    "m_axil_awready",
    "m_axil_wready",
    "m_axil_bvalid",
    "m_axil_arready",
    "m_axil_rvalid",
    "m_axis_h2c_tready",
    "s_axis_c2h_tvalid",
    "s_axis_c2h_cmpt_tvalid",
    "tm_dsc_sts_rdy",
    "qsts_out_rdy",
    "usr_irq_in_vld",
    "dsc_crdt_in_vld",
    "h2c_byp_in_mm_vld",
    "c2h_byp_in_mm_vld",
    "h2c_byp_in_st_vld",
    "c2h_byp_in_st_csh_vld",
    "h2c_byp_out_rdy",
    "c2h_byp_out_rdy",
    "usr_flr_done_vld",
];

fn need(init: &Init<'_>, out: bool, name: &str) -> usize {
    let r = if out { init.output_index(name) } else { init.input_index(name) };
    r.unwrap_or_else(|| panic!("qdma: instance {} has no {} port `{name}`", init.instance, if out { "output" } else { "input" }))
}

impl Foreign for QdmaCore {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        crate::programs::register_all();
        let cfg = ShellCfg::from_params(&|n| init.param_int(n)).unwrap_or_else(|e| panic!("qdma: {}: unsupported IP configuration: {e}", init.instance));
        let core = pcie4_carc::build_core(init, cfg.core.clone());
        let beat = cfg.beat_bytes();
        let pins = Pins::new(init);
        for n in ["sys_rst_n", "user_lnk_up", "axi_aresetn"] {
            let _ = need(init, n != "sys_rst_n", n);
        }
        let ctl = CTL_NAMES.iter().filter_map(|n| pins.i.get(*n).map(|&k| (k, (*n).to_string()))).collect();
        let dev = QdmaDev::new(cfg, core).unwrap_or_else(|e| panic!("qdma: {}: {e}", init.instance));
        QdmaCore { dev, pins, ctl, beat, instance: init.instance.to_string(), lnk: false, stopped: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        // every output starts at 0 (the ports this model does not drive stay there)
        let n: Vec<usize> = self.pins.o.values().copied().collect();
        for k in n {
            let words = (io.output_width(k) as usize).div_ceil(64).max(1);
            io.set_output_planes(k, &vec![0u64; words], &[]);
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.stopped {
            return;
        }
        if self.lnk
            && let Some((_, n)) = self.ctl.iter().find(|(i, _)| io.input_has_x(*i))
        {
            let msg = format!("qdma: {}: X/Z on {n} at axi_aclk cycle {} (time {}): a protocol error", self.instance, self.dev.cycle + 1, io.time());
            self.stopped = true;
            io.fatal(&msg);
            return;
        }
        let u = self.read_inputs(io);
        let out = self.dev.tick(&u);
        self.drive(io, &out);
        for l in &out.log {
            io.print(&format!("{l}\n"));
        }
        if let Some(f) = &out.fatal {
            self.stopped = true;
            io.fatal(&format!("{f} (instance {})", self.instance));
        } else if let Some(pass) = out.done {
            self.stopped = true;
            if pass {
                io.finish();
            } else {
                io.fatal(&format!("qdma: {}: the host program failed", self.instance));
            }
        }
    }
}

impl QdmaCore {
    fn read_inputs(&self, io: &Io<'_>) -> UserIn {
        let p = &self.pins;
        let beat = self.beat;
        let mut u = UserIn { sys_reset_n: p.b(io, "sys_rst_n"), ..Default::default() };
        if p.has_in("m_axi_awready") {
            u.mm = MmIn {
                aw_ready: p.b(io, "m_axi_awready"),
                w_ready: p.b(io, "m_axi_wready"),
                b_valid: p.b(io, "m_axi_bvalid"),
                b_resp: p.u(io, "m_axi_bresp") as u8 & 3,
                b_id: p.u(io, "m_axi_bid") as u8 & 0xf,
                ar_ready: p.b(io, "m_axi_arready"),
                r_valid: p.b(io, "m_axi_rvalid"),
                r_data: p.bytes(io, "m_axi_rdata", beat),
                r_resp: p.u(io, "m_axi_rresp") as u8 & 3,
                r_last: p.b(io, "m_axi_rlast"),
                r_id: p.u(io, "m_axi_rid") as u8 & 0xf,
            };
        }
        if p.has_in("m_axil_awready") {
            u.lite_m = LiteMIn {
                aw_ready: p.b(io, "m_axil_awready"),
                w_ready: p.b(io, "m_axil_wready"),
                b_valid: p.b(io, "m_axil_bvalid"),
                b_resp: p.u(io, "m_axil_bresp") as u8 & 3,
                ar_ready: p.b(io, "m_axil_arready"),
                r_valid: p.b(io, "m_axil_rvalid"),
                r_data: p.u(io, "m_axil_rdata") as u32,
                r_resp: p.u(io, "m_axil_rresp") as u8 & 3,
            };
        }
        if p.b(io, "usr_irq_in_vld") {
            u.usr_irq = Some((p.u(io, "usr_irq_in_vec") as u16, p.u(io, "usr_irq_in_fnc") as u16));
        }
        u.h2c_tready = p.b(io, "m_axis_h2c_tready");
        if p.b(io, "s_axis_c2h_tvalid") {
            u.c2h = Some(C2hBeat {
                data: p.bytes(io, "s_axis_c2h_tdata", beat),
                last: p.b(io, "s_axis_c2h_tlast"),
                mty: p.u(io, "s_axis_c2h_mty") as u8,
                len: p.u(io, "s_axis_c2h_ctrl_len") as u16,
                qid: p.u(io, "s_axis_c2h_ctrl_qid") as u16,
                has_cmpt: p.b(io, "s_axis_c2h_ctrl_has_cmpt"),
                marker: p.b(io, "s_axis_c2h_ctrl_marker"),
                port_id: p.u(io, "s_axis_c2h_ctrl_port_id") as u8,
            });
        }
        if p.b(io, "s_axis_c2h_cmpt_tvalid") {
            let size = p.u(io, "s_axis_c2h_cmpt_size") as u8 & 3;
            u.cmpt = Some(CmptBeat {
                data: p.bytes(io, "s_axis_c2h_cmpt_tdata", 8 << size),
                size,
                qid: p.u(io, "s_axis_c2h_cmpt_ctrl_qid") as u16,
                marker: p.b(io, "s_axis_c2h_cmpt_ctrl_marker"),
                user_trig: p.b(io, "s_axis_c2h_cmpt_ctrl_user_trig"),
                cmpt_type: p.u(io, "s_axis_c2h_cmpt_ctrl_cmpt_type") as u8 & 3,
                wait_pld_pkt_id: p.u(io, "s_axis_c2h_cmpt_ctrl_wait_pld_pkt_id") as u16,
                port_id: p.u(io, "s_axis_c2h_cmpt_ctrl_port_id") as u8,
                col_idx: p.u(io, "s_axis_c2h_cmpt_ctrl_col_idx") as u8 & 7,
                err_idx: p.u(io, "s_axis_c2h_cmpt_ctrl_err_idx") as u8 & 7,
                no_wrb_marker: p.b(io, "s_axis_c2h_cmpt_ctrl_no_wrb_marker"),
            });
        }
        u.tm_rdy = p.b(io, "tm_dsc_sts_rdy");
        u.qsts_rdy = p.b(io, "qsts_out_rdy");
        if p.b(io, "dsc_crdt_in_vld") {
            u.crdt = Some((p.b(io, "dsc_crdt_in_dir"), p.u(io, "dsc_crdt_in_qid") as u16, p.u(io, "dsc_crdt_in_crdt") as u16, p.b(io, "dsc_crdt_in_fence")));
        }
        let mm = |pre: &str| BypInMm {
            radr: p.u(io, &format!("{pre}_radr")),
            wadr: p.u(io, &format!("{pre}_wadr")),
            len: p.u(io, &format!("{pre}_len")) as u32,
            sdi: p.b(io, &format!("{pre}_sdi")),
            mrkr_req: p.b(io, &format!("{pre}_mrkr_req")),
            no_dma: p.b(io, &format!("{pre}_no_dma")),
            error: p.b(io, &format!("{pre}_error")),
            qid: p.u(io, &format!("{pre}_qid")) as u16,
            func: p.u(io, &format!("{pre}_func")) as u16,
            cidx: p.u(io, &format!("{pre}_cidx")) as u16,
            port_id: p.u(io, &format!("{pre}_port_id")) as u8,
        };
        if p.b(io, "h2c_byp_in_mm_vld") {
            u.byp.h2c_mm = Some(mm("h2c_byp_in_mm"));
        }
        if p.b(io, "c2h_byp_in_mm_vld") {
            u.byp.c2h_mm = Some(mm("c2h_byp_in_mm"));
        }
        if p.b(io, "h2c_byp_in_st_vld") {
            u.byp.h2c_st = Some(BypInSt {
                addr: p.u(io, "h2c_byp_in_st_addr"),
                len: p.u(io, "h2c_byp_in_st_len") as u32,
                sop: p.b(io, "h2c_byp_in_st_sop"),
                eop: p.b(io, "h2c_byp_in_st_eop"),
                sdi: p.b(io, "h2c_byp_in_st_sdi"),
                mrkr_req: p.b(io, "h2c_byp_in_st_mrkr_req"),
                no_dma: p.b(io, "h2c_byp_in_st_no_dma"),
                error: p.b(io, "h2c_byp_in_st_error"),
                qid: p.u(io, "h2c_byp_in_st_qid") as u16,
                func: p.u(io, "h2c_byp_in_st_func") as u16,
                cidx: p.u(io, "h2c_byp_in_st_cidx") as u16,
                port_id: p.u(io, "h2c_byp_in_st_port_id") as u8,
            });
        }
        if p.b(io, "c2h_byp_in_st_csh_vld") {
            u.byp.c2h_st = Some(BypInC2hSt {
                addr: p.u(io, "c2h_byp_in_st_csh_addr"),
                qid: p.u(io, "c2h_byp_in_st_csh_qid") as u16,
                func: p.u(io, "c2h_byp_in_st_csh_func") as u16,
                port_id: p.u(io, "c2h_byp_in_st_csh_port_id") as u8,
                pfch_tag: p.u(io, "c2h_byp_in_st_csh_pfch_tag") as u8,
                error: p.b(io, "c2h_byp_in_st_csh_error"),
            });
        }
        u.byp_out_rdy = [p.b(io, "h2c_byp_out_rdy"), p.b(io, "c2h_byp_out_rdy")];
        if p.b(io, "usr_flr_done_vld") {
            u.flr_done = Some(p.u(io, "usr_flr_done_fnc") as u16);
        }
        u
    }

    fn drive_mm(&self, io: &mut Io<'_>, o: &MmOut) {
        let p = &self.pins;
        let aw = o.aw.clone().unwrap_or(Aw::default());
        p.set(io, "m_axi_awvalid", u64::from(o.aw.is_some()));
        p.set(io, "m_axi_awid", u64::from(aw.id));
        p.set(io, "m_axi_awaddr", aw.addr);
        p.set(io, "m_axi_awlen", u64::from(aw.len));
        p.set(io, "m_axi_awsize", u64::from(aw.size));
        p.set(io, "m_axi_awburst", u64::from(aw.burst));
        let w = o.w.clone().unwrap_or(W::default());
        p.set_bytes(io, "m_axi_wdata", &w.data);
        p.set(io, "m_axi_wstrb", w.strb);
        p.set(io, "m_axi_wlast", u64::from(w.last));
        p.set(io, "m_axi_wvalid", u64::from(o.w.is_some()));
        p.set(io, "m_axi_bready", u64::from(o.b_ready));
        let ar = o.ar.clone().unwrap_or(Ar::default());
        p.set(io, "m_axi_arvalid", u64::from(o.ar.is_some()));
        p.set(io, "m_axi_arid", u64::from(ar.id));
        p.set(io, "m_axi_araddr", ar.addr);
        p.set(io, "m_axi_arlen", u64::from(ar.len));
        p.set(io, "m_axi_arsize", u64::from(ar.size));
        p.set(io, "m_axi_arburst", u64::from(ar.burst));
        p.set(io, "m_axi_rready", u64::from(o.r_ready));
    }

    fn drive(&mut self, io: &mut Io<'_>, o: &UserOut) {
        let p = &self.pins;
        self.lnk = o.lnk_up;
        p.set(io, "user_lnk_up", u64::from(o.lnk_up));
        p.set(io, "axi_aresetn", u64::from(o.aresetn));
        p.set(io, "phy_ready", u64::from(o.lnk_up));
        if self.pins.o.contains_key("m_axi_awvalid") {
            self.drive_mm(io, &o.mm);
        }
        let p = &self.pins;
        let l = &o.lite_m;
        p.set(io, "m_axil_awvalid", u64::from(l.aw.is_some()));
        p.set(io, "m_axil_awaddr", u64::from(l.aw.unwrap_or(0)));
        p.set(io, "m_axil_wvalid", u64::from(l.w.is_some()));
        p.set(io, "m_axil_wdata", u64::from(l.w.map_or(0, |w| w.0)));
        p.set(io, "m_axil_wstrb", u64::from(l.w.map_or(0, |w| w.1)));
        p.set(io, "m_axil_bready", u64::from(l.b_ready));
        p.set(io, "m_axil_arvalid", u64::from(l.ar.is_some()));
        p.set(io, "m_axil_araddr", u64::from(l.ar.unwrap_or(0)));
        p.set(io, "m_axil_rready", u64::from(l.r_ready));
        match &o.h2c {
            Some(b) => {
                p.set_bytes(io, "m_axis_h2c_tdata", &b.data);
                p.set(io, "m_axis_h2c_tvalid", 1);
                p.set(io, "m_axis_h2c_tlast", u64::from(b.last));
                p.set(io, "m_axis_h2c_tuser_qid", u64::from(b.qid));
                p.set(io, "m_axis_h2c_tuser_port_id", u64::from(b.port_id));
                p.set(io, "m_axis_h2c_tuser_err", u64::from(b.err));
                p.set(io, "m_axis_h2c_tuser_mdata", u64::from(b.mdata));
                p.set(io, "m_axis_h2c_tuser_mty", u64::from(b.mty));
                p.set(io, "m_axis_h2c_tuser_zero_byte", u64::from(b.zero_byte));
            }
            None => {
                p.set(io, "m_axis_h2c_tvalid", 0);
                p.set(io, "m_axis_h2c_tlast", 0);
            }
        }
        p.set(io, "s_axis_c2h_tready", u64::from(o.c2h_ready));
        p.set(io, "s_axis_c2h_cmpt_tready", u64::from(o.cmpt_ready));
        p.set(io, "dsc_crdt_in_rdy", u64::from(o.crdt_rdy));
        p.set(io, "usr_irq_out_ack", u64::from(o.usr_irq_ack));
        p.set(io, "usr_irq_out_fail", u64::from(o.usr_irq_fail));
        match &o.tm {
            Some(t) => {
                p.set(io, "tm_dsc_sts_vld", 1);
                p.set(io, "tm_dsc_sts_qid", u64::from(t.qid));
                p.set(io, "tm_dsc_sts_dir", u64::from(t.c2h));
                p.set(io, "tm_dsc_sts_mm", u64::from(t.mm));
                p.set(io, "tm_dsc_sts_byp", u64::from(t.byp));
                p.set(io, "tm_dsc_sts_avl", u64::from(t.avl));
                p.set(io, "tm_dsc_sts_qinv", u64::from(t.qinv));
                p.set(io, "tm_dsc_sts_qen", u64::from(t.qen));
                p.set(io, "tm_dsc_sts_irq_arm", u64::from(t.irq_arm));
                p.set(io, "tm_dsc_sts_error", u64::from(t.error));
                p.set(io, "tm_dsc_sts_pidx", u64::from(t.pidx));
                p.set(io, "tm_dsc_sts_port_id", u64::from(t.port_id));
            }
            None => p.set(io, "tm_dsc_sts_vld", 0),
        }
        match &o.qsts {
            Some(q) => {
                p.set(io, "qsts_out_vld", 1);
                p.set(io, "qsts_out_op", u64::from(q.op));
                p.set(io, "qsts_out_data", q.data);
                p.set(io, "qsts_out_port_id", u64::from(q.port_id));
                p.set(io, "qsts_out_qid", u64::from(q.qid));
            }
            None => p.set(io, "qsts_out_vld", 0),
        }
        match &o.c2h_status {
            Some(s) => {
                p.set(io, "axis_c2h_status_valid", 1);
                p.set(io, "axis_c2h_status_drop", u64::from(s.drop));
                p.set(io, "axis_c2h_status_cmp", u64::from(s.cmp));
                p.set(io, "axis_c2h_status_error", u64::from(s.error));
                p.set(io, "axis_c2h_status_last", 1);
                p.set(io, "axis_c2h_status_qid", u64::from(s.qid));
            }
            None => {
                p.set(io, "axis_c2h_status_valid", 0);
                p.set(io, "axis_c2h_status_last", 0);
            }
        }
        p.set(io, "axis_c2h_dmawr_cmp", u64::from(o.c2h_wr_cmp));
        for (k, n) in ["h2c_byp_in_mm_rdy", "c2h_byp_in_mm_rdy", "h2c_byp_in_st_rdy", "c2h_byp_in_st_csh_rdy"].iter().enumerate() {
            p.set(io, n, u64::from(o.byp_in_rdy[k]));
        }
        for (k, pre) in ["h2c_byp_out", "c2h_byp_out"].iter().enumerate() {
            match &o.byp_out[k] {
                Some(b) => {
                    p.set(io, &format!("{pre}_vld"), 1);
                    p.set_bytes(io, &format!("{pre}_dsc"), &b.dsc);
                    p.set(io, &format!("{pre}_st_mm"), u64::from(b.mm));
                    p.set(io, &format!("{pre}_dsc_sz"), match b.dsc.len() {
                        8 => 0,
                        16 => 1,
                        32 => 2,
                        _ => 3,
                    });
                    p.set(io, &format!("{pre}_qid"), u64::from(b.qid));
                    p.set(io, &format!("{pre}_error"), u64::from(b.error));
                    p.set(io, &format!("{pre}_func"), u64::from(b.func));
                    p.set(io, &format!("{pre}_cidx"), u64::from(b.cidx));
                    p.set(io, &format!("{pre}_port_id"), u64::from(b.port_id));
                    p.set(io, &format!("{pre}_pfch_tag"), u64::from(b.pfch_tag));
                }
                None => p.set(io, &format!("{pre}_vld"), 0),
            }
        }
        match o.flr_set {
            Some(f) => {
                p.set(io, "usr_flr_set", 1);
                p.set(io, "usr_flr_fnc", u64::from(f));
            }
            None => p.set(io, "usr_flr_set", 0),
        }
    }
}
