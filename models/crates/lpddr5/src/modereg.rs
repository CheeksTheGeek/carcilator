// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MRW / MRR and the frequency set point switch (JESD209-5C §6, §7.6.1-7.6.3).

use crate::device::{lim, Device};
use crate::mr::{rfu_mask, READABLE, READ_ONLY};
use crate::rules::Rule;

impl Device {
    pub(crate) fn mrw1(&mut self, ma: u8, _name: &'static str) {
        self.mrw1 = Some((ma, self.cycle));
    }

    pub(crate) fn mrw2(&mut self, op: u8, _r1: u8, _f1: u8, name: &'static str) {
        let cy = self.cycle;
        let Some((ma, _)) = self.mrw1.take() else { return };
        self.mrw_done_cy = Some(cy);
        self.last_mrw_cy = Some(cy);
        let ma_i = ma as usize;
        if self.cbt.is_some() && !(ma == 16) {
            self.v(Rule::CBT_mode, Some(name), None, format!("MRW to MR{ma} during command bus training (only the MR16 exit is legal)"));
            return;
        }
        if READ_ONLY.contains(&ma_i) {
            return; // Table 58 note 4: no effect
        }
        let rfu = rfu_mask(ma_i, self.cfg.kind);
        if op & rfu != 0 {
            self.v(Rule::MR_reserved, Some(name), None, format!("MR{ma} OP = {op:08b} sets RFU bits {:08b}", op & rfu));
        }
        let old_fsp_op = self.mr.fsp_op_reg();
        let old16 = self.mr.get(16);
        if ma == 16 {
            if op & 3 == 3 || (op >> 2) & 3 == 3 {
                self.v(Rule::MR_reserved, Some(name), None, "MR16 FSP-WR / FSP-OP = 11B is reserved".into());
            }
        }
        let wrote_fsp = self.mr.fsp_wr();
        // MR21 OP[3:0] and OP[7] are the read-only support bits (Table 107): a write keeps them
        let op = if ma == 21 { (op & 0x70) | (self.mr.get(21) & 0x8f) } else { op };
        self.mr.set(ma_i, op & !rfu);
        self.tr(|| format!("MRW MR{ma} = {op:08b} (FSP-WR {wrote_fsp})"));
        match ma {
            16 => {
                let new_fsp_op = self.mr.fsp_op_reg();
                // CBT entry / exit
                let cbt_old = (old16 >> 4) & 3;
                let cbt_new = (op >> 4) & 3;
                if cbt_new != 0 && cbt_old == 0 {
                    self.cbt_enter(cbt_new as usize, cy);
                } else if cbt_new == 0 && self.cbt.is_some() {
                    self.cbt_exit_mrw(cy, name);
                }
                if new_fsp_op != old_fsp_op {
                    // FSP switch: tFC_Short when the DVFS fields are unchanged, tFC_Long otherwise (Table 257, defined here)
                    let same = self.mr.get_fsp(19, old_fsp_op) & 0xf == self.mr.get_fsp(19, new_fsp_op) & 0xf;
                    let (rule_n, n) = if same { ("tFC_Short", self.nck("tFC_Short")) } else { ("tFC_Long", self.nck("tFC_Long")) };
                    let _ = rule_n;
                    self.fsp_busy_until = cy + lim(Rule::tFC, n);
                    self.remode();
                } else {
                    self.remode();
                }
            }
            1 | 2 | 3 | 10 | 13 | 18 | 19 | 20 | 21 | 22 => {
                if ma == 18 {
                    self.leveling_update(op, cy);
                }
                self.remode();
            }
            28 => {
                if op & 1 == 1 {
                    self.zq_reset_cy = Some(cy);
                    self.last_zq_cy = Some(cy);
                }
            }
            26 | 46 => {
                if (ma == 46 && op & 4 != 0) || (ma == 26 && op & 0x80 != 0) {
                    self.fifo = Default::default();
                }
            }
            _ => {}
        }
        if ma == 3 || ma == 1 || ma == 2 {
            self.combo_checked = false;
        }
    }

    pub(crate) fn mrr(&mut self, ma: u8, name: &'static str) {
        let cy = self.cycle;
        self.mrr_cy = Some(cy);
        if !self.sync_ok_dir(name, true) {
            return;
        }
        self.sync_wr = false;
        let ma_i = ma as usize;
        let (val, unk) = if READABLE.contains(&ma_i) { (self.mr.get(ma_i), 0u8) } else { (0u8, 0xffu8) };
        let rl = self.lat.rl as u64;
        let t0 = self.t_rise.unwrap_or(self.now) + rl * self.tck_meas;
        // Table 250: OPi on DQi for UI 0..7, valid but undefined (0) afterwards
        let mut data = vec![];
        for ui in 0..16 {
            if ui < 8 {
                data.push((val as u16, unk as u16));
            } else {
                data.push((0, 0));
            }
        }
        // each DQi carries OPi at every UI of the first eight: bit i of the byte = OPi: data[ui] is the byte on DQ[7:0]
        let mut d2 = vec![];
        for (ui, _) in data.iter().enumerate() {
            if ui < 8 {
                d2.push((val as u16, unk as u16));
            } else {
                d2.push((0, 0));
            }
        }
        let (_, _, blmax) = self.bln(false, true);
        self.sync_until = Some(cy + rl + blmax.max(8) + self.wckpst_nck());
        self.push_read(t0, d2, vec![0; 16], 1);
    }
}
