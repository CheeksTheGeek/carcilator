// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The clock edge of the shell: handshakes with the core and the user, the engine task, interrupts, and the outputs.

use super::*;

impl QdmaDev {
    /// One `axi_aclk` rising edge.
    pub fn tick(&mut self, u: &UserIn) -> UserOut {
        self.cycle += 1;
        let words = self.words;
        // ---- handshakes with the core's outputs of this cycle
        let out = self.core_out.clone();
        if let (Some(b), true) = (out.cq.as_ref(), self.next_in.cq_tready) {
            match self.cqu.push_all(b) {
                Ok(items) => self.cq_q.extend(items),
                Err(e) => self.violations.push(format!("qdma: CQ beat: {e}")),
            }
        }
        if let (Some(b), true) = (out.rc.as_ref(), self.next_in.rc_tready) {
            match self.rcu.push_all(b) {
                Ok(items) => {
                    for it in items {
                        if let Err(e) = self.req.completion(&it) {
                            self.violations.push(e);
                        }
                    }
                }
                Err(e) => self.violations.push(format!("qdma: RC beat: {e}")),
            }
        }
        if self.next_in.rq.tvalid && out.rq_tready {
            self.req.tx.pop_front();
        }
        if self.next_in.cc.tvalid && out.cc_tready {
            self.cc_q.pop_front();
        }
        // ---- handshakes with the user's inputs of this cycle (valid driven last cycle)
        if self.h2c_presented && u.h2c_tready {
            self.h2c_beats.pop_front();
        }
        if self.tm_presented && u.tm_rdy {
            self.tm_q.pop_front();
        }
        if self.qsts_presented && u.qsts_rdy {
            self.qsts_q.pop_front();
        }
        for i in 0..2 {
            if self.byp_presented[i] && u.byp_out_rdy[i] {
                self.byp_q[i].pop_front();
            }
        }
        self.mm.sample(&u.mm);
        self.lite.sample(&u.lite_m);
        self.req.set_limits(out.max_payload, out.max_read_req);
        // ---- the AXI4-Lite master BAR job
        let mut lite_cc = None;
        if let Some(j) = self.lite_job.as_mut() {
            while let Some(r) = self.lite.done.pop_front() {
                j.results.push(r);
            }
            if j.results.len() >= j.expect {
                lite_cc = self.lite_job.take();
            }
        }
        if let Some(j) = lite_cc
            && !j.write
        {
            let err = j.results.iter().any(|r| r.1 != 0);
            let data: Vec<u32> = (0..j.dc).map(|k| if err { 0xffff_ffff } else { j.results.get(k).map_or(0, |r| r.0) }).collect();
            self.complete(j.rid, j.tag, j.tc, j.attr, j.addr, j.dc, j.fbe, j.lbe, data, if err { 4 } else { 0 }, j.func);
        }
        // ---- link / reset / function state
        let lnk = out.lnk_up;
        let mut run = lnk;
        if out.flr_in_process {
            if !self.flr_in {
                self.abort_reads();
                self.cmdq.push_back((Cmd::Flr(0), Origin::None));
                self.cq_q.clear();
            }
            self.flr_in = true;
            self.flr_done = true;
            run = false;
        } else {
            self.flr_in = false;
            self.flr_done = false;
        }
        self.bus = out.bus_number;
        self.req.bus = out.bus_number;
        if self.cfg.core.multi.is_some() {
            self.req.explicit_id = true;
            // per function: bus master enable and the MSI-X capability state
            let n = out.fn_status.len();
            if self.fnc.len() != n {
                self.fnc.resize(n, (false, false, false));
            }
            for f in 0..n {
                let st = (out.fn_status[f] >> 2 & 1 != 0, out.fn_msix_enable[f], out.fn_msix_mask[f]);
                if st != self.fnc[f] {
                    self.fnc[f] = st;
                    self.cmdq.push_back((Cmd::SetFn { func: f as u16, bme: st.0, msix: st.1, fmask: st.2 }, Origin::None));
                }
            }
            // FLR of the functions other than 0: the core raises their bit, the application (this model) resets them and reports done
            let active = out.flr_fn & !1;
            let fresh = active & !self.fn_flr_done;
            for f in (1..64).filter(|f| fresh >> f & 1 != 0) {
                self.abort_reads();
                self.cmdq.push_back((Cmd::Flr(f as u16), Origin::None));
            }
            self.fn_flr_done = active;
        } else {
            let fnc = (out.function_status >> 2 & 1 != 0, out.msix_enable, out.msix_mask);
            if self.fnc.first() != Some(&fnc) {
                self.fnc = vec![fnc];
                self.cmdq.push_back((Cmd::SetFn { func: 0, bme: fnc.0, msix: fnc.1, fmask: fnc.2 }, Origin::None));
            }
        }
        let mut o = UserOut::default();
        if run {
            self.run_cq();
            self.intake(u);
            self.pump_engine();
            self.req.pump();
        }
        let room = run && self.cmdq.len() < 4;
        o.c2h_ready = room && !self.c2h_busy;
        o.cmpt_ready = room;
        o.crdt_rdy = room;
        o.byp_in_rdy = [room; 4];
        self.prev_c2h_rdy = o.c2h_ready;
        self.prev_cmpt_rdy = o.cmpt_ready;
        self.prev_crdt_rdy = o.crdt_rdy;
        self.prev_byp_rdy = o.byp_in_rdy;
        // ---- interrupts toward the core: one message at a time, after every posted write queued before it went out
        let (mut msix_int, mut addr, mut data, mut msix_func) = (false, 0u64, 0u32, 0u8);
        if self.pulse_gap {
            self.pulse_gap = false;
        } else if self.req.tx.is_empty()
            && run
            && let Some((f, a, d)) = self.msix_out.pop_front()
        {
            msix_func = f;
            msix_int = true;
            addr = a;
            data = d;
            self.pulse_gap = true;
        }
        let intx = if self.intx { 1u8 << (self.cfg.core.intx_pin.max(1) - 1) } else { 0 };
        // ---- inputs for the next core edge
        let rq_beat = self.req.tx.front();
        let cc_beat = self.cc_q.front();
        let cq_rdy = self.cq_q.len() < 16;
        let inp = Inputs {
            sys_reset_n: u.sys_reset_n,
            cq_tready: cq_rdy,
            rc_tready: true,
            cq_np_req: 3,
            cc: stream(cc_beat, words, self.uwords[0]),
            rq: stream(rq_beat, words, self.uwords[1]),
            msix_int,
            msix_addr: addr,
            msix_data: data,
            intx_int: intx,
            flr_done: u8::from(self.flr_done),
            msix_func,
            flr_done_mask: self.fn_flr_done | u64::from(self.flr_done),
            ..Default::default()
        };
        let prev = std::mem::replace(&mut self.next_in, inp);
        self.core_out = self.core.tick(&prev);
        // ---- drive
        o.lnk_up = self.core_out.lnk_up;
        o.aresetn = self.core_out.lnk_up;
        o.msi_enable = self.core_out.msi_enable;
        o.msix_enable = self.core_out.msix_enable;
        o.mm = self.mm.drive().clone();
        o.lite_m = self.lite.drive().clone();
        o.h2c = self.h2c_beats.front().cloned();
        self.h2c_presented = o.h2c.is_some();
        o.tm = self.tm_q.front().cloned();
        self.tm_presented = o.tm.is_some();
        o.qsts = self.qsts_q.front().cloned();
        self.qsts_presented = o.qsts.is_some();
        for i in 0..2 {
            o.byp_out[i] = self.byp_q[i].front().cloned();
            self.byp_presented[i] = o.byp_out[i].is_some();
        }
        if let Some((s, wr)) = self.stat_q.pop_front() {
            if wr {
                o.c2h_wr_cmp = true;
            } else {
                o.c2h_status = Some(s);
            }
        }
        o.flr_set = self.flr_set_q.pop_front();
        match self.irq_pulse.take() {
            Some(true) => o.usr_irq_ack = true,
            Some(false) => o.usr_irq_fail = true,
            None => {}
        }
        o.log = std::mem::take(&mut self.core_out.log);
        o.log.append(&mut self.last_log);
        o.done = self.core_out.done;
        o.fatal = self.core_out.fatal.clone();
        if let Some(v) = self.violations.first() {
            o.fatal.get_or_insert_with(|| v.clone());
        }
        if let Some(v) = self.mm.violations.first() {
            o.fatal.get_or_insert_with(|| v.clone());
        }
        o
    }

    /// What the user logic offers this cycle (valid, with the ready this model drove last cycle).
    fn intake(&mut self, u: &UserIn) {
        if self.irq_cool > 0 {
            self.irq_cool -= 1;
        }
        if let Some((vec, func)) = u.usr_irq
            && !self.irq_pending
            && self.irq_cool == 0
        {
            self.cmdq.push_back((Cmd::UsrIrq { func, vec }, Origin::None));
            self.irq_pending = true;
        }
        if self.irq_pending && self.irq_pulse.is_some() {
            self.irq_pending = false;
            self.irq_cool = 3;
        }
        if let (Some((c2h, qid, n, fence)), true) = (u.crdt, self.prev_crdt_rdy) {
            self.cmdq.push_back((Cmd::Credit { c2h, qid, n, fence }, Origin::None));
        }
        if self.prev_byp_rdy[0]
            && let Some(b) = &u.byp.h2c_mm
        {
            self.cmdq.push_back((Cmd::BypMm { c2h: false, b: b.clone() }, Origin::None));
        }
        if self.prev_byp_rdy[1]
            && let Some(b) = &u.byp.c2h_mm
        {
            self.cmdq.push_back((Cmd::BypMm { c2h: true, b: b.clone() }, Origin::None));
        }
        if self.prev_byp_rdy[2]
            && let Some(b) = &u.byp.h2c_st
        {
            self.cmdq.push_back((Cmd::BypSt(b.clone()), Origin::None));
        }
        if self.prev_byp_rdy[3]
            && let Some(b) = &u.byp.c2h_st
        {
            self.cmdq.push_back((Cmd::BypC2h(b.clone()), Origin::None));
        }
        if let (Some(f), true) = (u.flr_done, self.cfg.sriov) {
            self.cmdq.push_back((Cmd::FlrDone(f), Origin::None));
        }
        if let (Some(b), true) = (&u.cmpt, self.prev_cmpt_rdy) {
            self.cmdq.push_back((Cmd::Cmpt(b.clone()), Origin::None));
        }
        if let (Some(b), true) = (&u.c2h, self.prev_c2h_rdy) {
            if self.c2h_ctrl.is_none() {
                self.c2h_ctrl = Some(b.clone());
            }
            self.c2h_pkt.extend_from_slice(&b.data);
            if b.last {
                let ctrl = self.c2h_ctrl.take().expect("first beat seen");
                let mut data = std::mem::take(&mut self.c2h_pkt);
                if ctrl.marker {
                    data.clear();
                } else if ctrl.len != 0 && (ctrl.len as usize) <= data.len() {
                    data.truncate(ctrl.len as usize);
                } else {
                    data.truncate(data.len().saturating_sub(b.mty as usize));
                }
                let p = C2hPacket { qid: ctrl.qid, data, has_cmpt: ctrl.has_cmpt, marker: ctrl.marker, port_id: ctrl.port_id };
                self.cmdq.push_back((Cmd::C2hPacket(p), Origin::C2hPkt));
                self.c2h_busy = true;
            }
        }
        if self.timers && self.cmdq.is_empty() {
            self.tick_acc += 1;
            if self.tick_acc >= 64 {
                self.tick_acc = 0;
                self.cmdq.push_back((Cmd::Tick(64), Origin::None));
            }
        }
    }
}
