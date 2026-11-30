// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Read / write training commands LDFF, RDTR, WRTR (JESD250D §5.4, §5.5, Tables 26-27, Figures 23-28).

use crate::command::WKind;
use crate::device::Device;
use crate::lane::{RdReq, WrReq};
use crate::rules::Rule;

impl Device {
    /// §5.4 / §5.5: a bank is active, or a REFab is in progress with MR5 OP2 = 0.
    fn train_bank_check(&mut self, c: usize, what: &str) {
        let cycle = self.cycle;
        let open = self.ch[c].banks.iter().any(|b| b.open);
        let refab = self.ch[c].ref_busy_until.is_some_and(|b| cycle < b) && !self.ch[c].mr.lp3();
        if !open && !refab {
            self.viol(c, Rule::train_bank, format!("{what} with no active bank and no REFab in progress (MR5 OP2 = 0)"));
        }
    }

    pub(crate) fn ldff(&mut self, c: usize, burst: u8, d: u16) {
        let cycle = self.cycle;
        self.train_bank_check(c, "LDFF");
        let n = self.tim.nck("tRCDLTR");
        self.need(c, Rule::tRCDLTR, self.ch[c].last_act_any, n, "ACTIVATE to LDFF");
        let n = self.tim.nck("tLTLTR");
        self.need(c, Rule::tLTLTR, self.ch[c].fifo.last_ldff.map(|x| x.0), n, "LDFF to LDFF");
        let n = self.tim.nck("tRDTLT");
        self.need(c, Rule::tRDTLT, self.ch[c].last_rd, n, "READ/RDTR to LDFF");
        let f = &mut self.ch[c].fifo;
        let replicate = matches!(f.last_ldff, Some((_, 15)));
        f.scratch[burst as usize & 15] = d & 0x3FF;
        f.scratch_seen |= 1 << (burst & 15);
        let mut bad = false;
        if burst == 15 {
            if f.scratch_seen != 0xFFFF && !replicate {
                bad = true;
            }
            let w = f.wptr;
            for k in 0..16 {
                let dd = f.scratch[k];
                for l in 0..2 {
                    f.dq[w][l][k] = (dd & 0xFF) as u8;
                    f.dbi[w][l][k] = (dd >> 8) & 1 == 1;
                    f.edc[w][l][k] = (dd >> 9) & 1 == 1;
                }
            }
            f.wptr = (w + 1) % 6;
            f.scratch_seen = 0;
        }
        f.last_ldff = Some((cycle, burst));
        if bad {
            self.viol(c, Rule::ldff_order, "LDFF15 is not the last of 16 consecutive LDFF commands (a burst position is missing)");
        }
    }

    pub(crate) fn rdtr(&mut self, c: usize, ce: bool, t_r: u64) {
        let cycle = self.cycle;
        self.train_bank_check(c, "RDTR");
        let n = self.tim.nck("tRCDRTR");
        self.need(c, Rule::tRCDRTR, self.ch[c].last_act_any, n, "ACTIVATE to RDTR");
        if let Some((lc, 15)) = self.ch[c].fifo.last_ldff {
            let n = self.tim.nck("tLTRTR");
            self.need(c, Rule::tLTRTR, Some(lc), n, "LDFF15 to RDTR");
        }
        let n = self.tim.nck("tWTRTR");
        self.need(c, Rule::tWTRTR, self.ch[c].last_wrtr, n, "WRTR to RDTR");
        let n = self.tim.nck("tCCDS");
        self.need(c, Rule::tCCD, self.ch[c].last_col.map(|x| x.0), n, "column command to RDTR");
        self.wck_ready_check(c, "RDTR");
        if !ce && !self.rst.straps.pc_mode {
            self.viol(c, Rule::ce_2ch, "CE = L in two channel mode");
        }
        if ce {
            let rl = self.ch[c].mr.rl().unwrap_or(9) as u64;
            let crcrl = self.ch[c].mr.crcrl() as u64;
            let crc = self.ch[c].mr.rdcrc() && !self.ch[c].mr.rdqs();
            self.sched_read(c, RdReq { bank: 0, row: 0, col: 0, crc_on: crc, crcrl, tainted: false, training: true }, t_r, rl);
            let end = cycle + rl + if crc { crcrl } else { 0 } + 2;
            self.ch[c].rd_end = self.ch[c].rd_end.max(end);
            self.read_bus_note(c, cycle + rl, cycle + rl + 2);
            let f = &mut self.ch[c].fifo;
            f.rptr = (f.rptr + 1) % 6;
        }
        self.ch[c].last_rd = Some(cycle);
        self.ch[c].last_rdtr = Some(cycle);
        self.ch[c].last_col = Some((cycle, 0, true, false));
    }

    pub(crate) fn wrtr(&mut self, c: usize, ce: bool, t_r: u64) {
        let cycle = self.cycle;
        self.train_bank_check(c, "WRTR");
        let n = self.tim.nck("tRCDWTR");
        self.need(c, Rule::tRCDWTR, self.ch[c].last_act_any, n, "ACTIVATE to WRTR");
        let n = self.tim.nck("tWRWTR");
        self.need(c, Rule::tWRWTR, self.ch[c].last_wr.map(|x| x.0), n, "WRITE to WRTR");
        let n = self.tim.nck("tCCDS");
        self.need(c, Rule::tCCD, self.ch[c].last_col.map(|x| x.0), n, "column command to WRTR");
        self.wck_ready_check(c, "WRTR");
        if !ce && !self.rst.straps.pc_mode {
            self.viol(c, Rule::ce_2ch, "CE = L in two channel mode");
        }
        let wl = self.ch[c].mr.wl() as u64;
        self.write_bus_check(c, cycle + wl);
        if ce {
            self.sched_write(c, WrReq { kind: WKind::Wom, bank: 0, row: 0, col: 0, ap: false, tainted: false, training: true }, t_r, wl);
        }
        self.ch[c].wr_data_end = self.ch[c].wr_data_end.max(cycle + wl + 2);
        self.ch[c].last_wrtr = Some(cycle);
        self.ch[c].last_col = Some((cycle, 0, false, false));
    }
}
