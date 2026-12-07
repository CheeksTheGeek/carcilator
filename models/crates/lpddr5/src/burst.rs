// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Data path: write capture on WCK crossings, read drive, DBI-DC, DMI mask, link ECC (JESD209-5C §7.4.7-7.4.10, §7.7.8) and the output pins.

use crate::device::{Device, RdBurst, WrBurst, WrKind};
use crate::ecc::{self, EccStatus};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;
use crate::timing::Width;

/// Index of the UI at time `t` relative to a burst start (rounded to the nearest UI).
fn ui_index(t: u64, start: u64, tck: u64, ckr: u8) -> i64 {
    let d = t as i128 - start as i128;
    let n = d * 2 * ckr as i128;
    let q = (2 * n + tck as i128).div_euclid(2 * tck as i128);
    q as i64
}

impl Device {
    pub(crate) fn lanes(&self) -> usize {
        if self.cfg.width == Width::X8 { 1 } else { 2 }
    }

    pub(crate) fn lane_mask(&self) -> u8 {
        if self.cfg.width == Width::X8 { 1 } else { 3 }
    }

    pub(crate) fn start_write(&mut self, start_t: u64, bank: u8, row: u32, blk: u32, mwr: bool, bl32: bool) {
        self.push_write(start_t, bank, row, blk, mwr, bl32, WrKind::Mem);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_write(&mut self, start_t: u64, bank: u8, row: u32, blk: u32, mwr: bool, bl32: bool, kind: WrKind) {
        let ui = if bl32 { 32 } else { 16 };
        let w = WrBurst {
            start_t,
            ui,
            bank,
            row,
            blk,
            mwr,
            kind,
            dq: vec![(0, 0xffff); ui as usize],
            dmi: vec![(0, 3); ui as usize],
            par: vec![[(false, true); 2]; ui as usize],
            next: [0; 2],
            toggle_reported: false,
            dc: 0,
        };
        self.wr.push(w);
    }

    pub(crate) fn start_read(&mut self, start_t: u64, bank: u8, row: u32, blk: u32, bl32: bool, start: u32) {
        let n = if bl32 { 32u32 } else { 16 };
        let lm = self.lane_mask();
        let mut data = vec![];
        let mut dmi = vec![];
        for u in 0..n {
            let pos = (u + start) % n;
            let b = self.mem.read(bank, row, blk + pos / 16, (pos % 16) as usize);
            data.push((b.val as u16, b.unk as u16));
        }
        self.encode_read(&mut data, &mut dmi, lm);
        self.rd.push(RdBurst { start_t, ui: n, data, dmi, lane_mask: lm });
    }

    pub(crate) fn push_read(&mut self, start_t: u64, data: Vec<(u16, u16)>, dmi: Vec<u8>, lane_mask: u8) {
        let n = data.len() as u32;
        self.rd.push(RdBurst { start_t, ui: n, data, dmi, lane_mask });
    }

    /// Read side DBI-DC (DMI high = byte inverted, at most four ones per byte, §7.4.10) and read link ECC parity on DMI (§7.7.8.4).
    fn encode_read(&mut self, data: &mut [(u16, u16)], dmi: &mut Vec<u8>, lm: u8) {
        let n = data.len();
        dmi.clear();
        dmi.resize(n, 0);
        // read data copy (§7.7.2.2, enabled by MR21 OP[5]; not combined with the read link ECC parity, which owns DMI (defined here)): a group of eight UIs whose bytes are
        // all 0x00 or 0xFF is a hit; it returns the reference byte S[7:0] on DQ0 (DQ8), drives DQ[7:1] (DQ[15:9]) low and flags the hit on DMI at the first UI of the group.
        let rdc = self.mr.rd_dc_enable() && !self.mode.recc;
        let mut hits: Vec<(usize, usize, u8)> = vec![];
        if rdc {
            for lane in 0..2 {
                if lm >> lane & 1 == 0 {
                    continue;
                }
                for g in 0..n / 8 {
                    let mut s = 0u8;
                    let mut hit = true;
                    for j in 0..8 {
                        let d = data[g * 8 + j];
                        let (byte, unk) = (((d.0 >> (8 * lane)) & 0xff) as u8, ((d.1 >> (8 * lane)) & 0xff) as u8);
                        if unk != 0 || (byte != 0 && byte != 0xff) {
                            hit = false;
                            break;
                        }
                        s |= (byte & 1) << j;
                    }
                    if hit {
                        hits.push((lane, g, s));
                    }
                }
            }
        }
        if self.mode.recc {
            for lane in 0..2 {
                if lm >> lane & 1 == 0 {
                    continue;
                }
                for chunk in 0..n / 16 {
                    let mut beats = [0u8; 16];
                    for b in 0..16 {
                        beats[b] = ((data[chunk * 16 + b].0 >> (8 * lane)) & 0xff) as u8;
                    }
                    let par = ecc::read_parity(&beats);
                    for b in 0..16 {
                        if (par >> b) & 1 == 1 {
                            dmi[chunk * 16 + b] |= 1 << lane;
                        }
                    }
                }
            }
            return;
        }
        if self.mr.dbi_rd() {
            for d in data.iter_mut() {
                for lane in 0..2 {
                    if lm >> lane & 1 == 0 {
                        continue;
                    }
                    let _ = lane;
                }
                let _ = d;
            }
            for (i, d) in data.iter_mut().enumerate() {
                for lane in 0..2 {
                    if lm >> lane & 1 == 0 {
                        continue;
                    }
                    let byte = ((d.0 >> (8 * lane)) & 0xff) as u8;
                    let unk = ((d.1 >> (8 * lane)) & 0xff) as u8;
                    if unk == 0 && byte.count_ones() > 4 {
                        d.0 = (d.0 & !(0xff << (8 * lane))) | ((!byte as u16) << (8 * lane));
                        dmi[i] |= 1 << lane;
                    }
                }
            }
        }
        for (lane, g, s) in hits {
            self.st_copy[2] += 1;
            for j in 0..8 {
                let i = g * 8 + j;
                let mut byte: u16 = ((s >> j) & 1) as u16;
                // with read DBI on, DQ[7:1] of the first UI carry a pattern of more than four ones: the DMI bit is then the copy flag, not a DBI bit (§7.7.2.3)
                if j == 0 && self.mr.dbi_rd() {
                    byte |= 0xfe;
                }
                data[i].0 = (data[i].0 & !(0xff << (8 * lane))) | byte << (8 * lane);
                data[i].1 &= !(0xff << (8 * lane));
                dmi[i] = (dmi[i] & !(1 << lane)) | ((j == 0) as u8) << lane;
            }
        }
    }

    // ------------------------------------------------------------------ WCK crossings
    pub(crate) fn wck_events(&mut self, t: u64, p: &PinsIn) {
        for l in 0..self.lanes() {
            let tl = p.wck_t.get(l as u32);
            let cl = p.wck_c.get(l as u32);
            let lvl = match (tl, cl) {
                (Some(a), Some(b)) if a != b => Some(a),
                _ => None,
            };
            let Some(lv) = lvl else { continue };
            let prev = self.wck_prev[l];
            self.wck_prev[l] = Some(lv);
            if prev == Some(lv) || prev.is_none() {
                if prev.is_none() && lv {
                    self.wck_last_rise[l] = Some(t);
                }
                continue;
            }
            self.wck_edge(t, l, lv, p);
        }
    }

    fn wck_edge(&mut self, t: u64, l: usize, rising: bool, p: &PinsIn) {
        if rising {
            self.wck_last_rise[l] = Some(t);
        }
        self.wck_edge_t[l] = Some(t);
        self.leveling_edge(t, l, rising);
        let tck = self.tck_meas;
        let ckr = self.mode.ckr;
        let mut hits = vec![];
        for (i, w) in self.wr.iter().enumerate() {
            let idx = ui_index(t, w.start_t, tck, ckr);
            if idx >= 0 && idx < w.ui as i64 {
                hits.push((i, idx as u32));
            }
        }
        let dq = p.dq;
        let sh = 8 * l as u32;
        let (v, u) = (((dq.val >> sh) & 0xff) as u16, ((dq.unk >> sh) & 0xff) as u16);
        for (i, idx) in hits {
            let w = &mut self.wr[i];
            let nxt = w.next[l];
            let mut report = None;
            if idx < nxt {
                report = Some(format!("WCK lane {l} crossed at UI {idx} again (expected UI {nxt})"));
            } else if idx > nxt {
                report = Some(format!("WCK lane {l} skipped UIs {nxt}..{} of the write burst", idx - 1));
            }
            w.next[l] = idx + 1;
            let e = &mut w.dq[idx as usize];
            e.0 = (e.0 & !(0xff << sh)) | (v << sh);
            e.1 = (e.1 & !(0xff << sh)) | (u << sh);
            let d = &mut w.dmi[idx as usize];
            let (dm, du) = (p.dmi.get(l as u32), p.dmi.get(l as u32).is_none());
            d.0 = (d.0 & !(1 << l)) | ((dm == Some(true)) as u8) << l;
            d.1 = (d.1 & !(1 << l)) | (du as u8) << l;
            w.par[idx as usize][l] = (p.rdqs_t.get(l as u32) == Some(true), p.rdqs_t.get(l as u32).is_none());
            let rep = report.filter(|_| !w.toggle_reported);
            if let Some(r) = rep {
                w.toggle_reported = true;
                self.v(Rule::WCK_toggle, Some("WR"), None, r);
            }
        }
    }

    // ------------------------------------------------------------------ progress
    pub(crate) fn settle(&mut self, t: u64, _p: &PinsIn) {
        let tck = self.tck_meas;
        let ckr = self.mode.ckr;
        while let Some(w) = self.wr.first() {
            if ui_index(t, w.start_t, tck, ckr) < w.ui as i64 {
                break;
            }
            let w = self.wr.remove(0);
            self.finish_write(w);
        }
        self.rd.retain(|r| ui_index(t, r.start_t, tck, ckr) < r.ui as i64);
        self.cbt_dq7(t, _p);
        self.lvl_tick(t);
    }

    pub(crate) fn finish_write(&mut self, mut w: WrBurst) {
        let lanes = self.lanes();
        // missing WCK edges: the UIs never captured stay X
        for l in 0..lanes {
            if w.next[l] < w.ui {
                if !w.toggle_reported {
                    w.toggle_reported = true;
                    let msg = format!("WCK lane {l} delivered {} of {} write UIs", w.next[l], w.ui);
                    self.v(Rule::WCK_toggle, Some("WR"), None, msg);
                }
                for u in w.next[l]..w.ui {
                    let e = &mut w.dq[u as usize];
                    e.0 &= !(0xff << (8 * l));
                    e.1 |= 0xff << (8 * l);
                }
            }
        }
        let n = w.ui as usize;
        // write data copy (§7.7.2.1 Table 308): a hit group of eight UIs carries the reference byte S[7:0] on DQ0 (DQ8) only, one bit per UI; the die copies S_j to all
        // eight DQs of UI j. DQ[7:1] (DQ[15:9]) are don't care there. The recovered data goes through the link ECC and the memory like any other write.
        if w.dc != 0 && w.kind == WrKind::Mem && !w.mwr {
            for g in 0..n / 8 {
                if (w.dc >> g) & 1 == 0 {
                    continue;
                }
                self.st_copy[0] += 1;
                for l in 0..lanes {
                    let sh = 8 * l;
                    for j in 0..8 {
                        let e = &mut w.dq[g * 8 + j];
                        let (sv, su) = ((e.0 >> sh) & 1, (e.1 >> sh) & 1);
                        e.0 = (e.0 & !(0xff << sh)) | (if sv == 1 { 0xff } else { 0 }) << sh;
                        e.1 = (e.1 & !(0xff << sh)) | (if su == 1 { 0xff } else { 0 }) << sh;
                    }
                }
            }
        }
        let dc_hit = w.dc;
        // write link ECC: check / correct each BL16 chunk per lane (parity stream on RDQS_t)
        if self.mode.wecc && w.kind == WrKind::Mem {
            for lane in 0..lanes {
                for chunk in 0..n / 16 {
                    let mut beats = [0u8; 16];
                    let mut dm: u16 = 0;
                    let mut par = 0u16;
                    let mut bad = false;
                    for b in 0..16 {
                        let e = w.dq[chunk * 16 + b];
                        if (e.1 >> (8 * lane)) & 0xff != 0 {
                            bad = true;
                        }
                        beats[b] = ((e.0 >> (8 * lane)) & 0xff) as u8;
                        dm |= (((w.dmi[chunk * 16 + b].0 >> lane) & 1) as u16) << b;
                        par |= (w.par[chunk * 16 + b][lane].0 as u16) << b;
                        bad |= w.par[chunk * 16 + b][lane].1;
                    }
                    if bad {
                        self.ecc_err += 1;
                        continue;
                    }
                    let (dmc, dc) = ecc::split_write_parity(par);
                    let mut dmv = dm;
                    let (_, st_m) = ecc::decode_dmi(&mut dmv, dmc);
                    let d = ecc::decode_data(&mut beats, dc);
                    for b in 0..16 {
                        let e = &mut w.dq[chunk * 16 + b];
                        e.0 = (e.0 & !(0xff << (8 * lane))) | (beats[b] as u16) << (8 * lane);
                    }
                    for b in 0..16 {
                        let e = &mut w.dmi[chunk * 16 + b];
                        e.0 = (e.0 & !(1 << lane)) | (((dmv >> b) & 1) as u8) << lane;
                    }
                    match (d.status, st_m) {
                        (EccStatus::Ok, EccStatus::Ok) => {}
                        (EccStatus::Dbe, _) | (_, EccStatus::Dbe) => self.ecc_err += 1,
                        _ => self.ecc_sbe += 1,
                    }
                }
            }
        }
        if w.kind == WrKind::Fifo {
            let wp = self.fifo.wp;
            if wp as u64 >= crate::device::lit("FIFO_depth", 8) {
                self.v(Rule::FIFO_seq, Some("WFF"), None, "more than eight WFF entries without a FIFO reset".into());
                return;
            }
            let dbi = self.mr.dbi_wr();
            for u in 0..16 {
                let mut e = w.dq[u];
                if dbi {
                    for lane in 0..lanes {
                        if (w.dmi[u].0 >> lane) & 1 == 1 && (w.dmi[u].1 >> lane) & 1 == 0 {
                            e.0 ^= 0xff << (8 * lane);
                        }
                    }
                }
                self.fifo.entries[wp][u] = e;
            }
            self.fifo.written[wp] = true;
            self.fifo.wp += 1;
            return;
        }
        let dbi = self.mr.dbi_wr() && !w.mwr;
        let dm_on = !self.mr.dm_disable();
        for u in 0..n {
            let (mut v, mut unk) = w.dq[u];
            for lane in 0..lanes {
                let sh = 8 * lane;
                let dmi_hi = (w.dmi[u].0 >> lane) & 1 == 1;
                let dmi_unk = (w.dmi[u].1 >> lane) & 1 == 1;
                if w.mwr && dm_on {
                    if dmi_unk {
                        self.v(Rule::X_data, Some("MWR"), Some(w.bank as u32), "DMI is X during a masked write".into());
                        unk |= 0xff << sh;
                        continue;
                    }
                    if dmi_hi {
                        // masked byte: skip (handled below by lane mask)
                    }
                } else if (dc_hit >> (u / 8)) & 1 == 1 {
                    // a data copy hit group carries no DBI (the reference byte is the data, defined here)
                } else if dbi && dmi_hi && !dmi_unk {
                    v ^= 0xff << sh;
                } else if dbi && dmi_unk {
                    unk |= 0xff << sh;
                }
            }
            let mut lm = 0u8;
            for lane in 0..lanes {
                let masked = w.mwr && dm_on && (w.dmi[u].0 >> lane) & 1 == 1;
                if !masked {
                    lm |= 1 << lane;
                }
            }
            let blk = w.blk + (u / 16) as u32;
            self.mem.write(w.bank, w.row, blk, u % 16, Bits::new(v as u32, unk as u32), lm);
        }
        let live: u16 = if lanes == 1 { 0x00ff } else { 0xffff };
        let any_x = w.dq.iter().take(n).any(|e| e.1 & live != 0);
        if any_x && !w.toggle_reported {
            self.v(Rule::X_data, Some("WR"), Some(w.bank as u32), "DQ is X / Z during a write burst".into());
        }
    }

    // ------------------------------------------------------------------ outputs
    pub(crate) fn drive(&mut self, t: u64, _p: &PinsIn) -> PinsOut {
        let mut o = PinsOut::default();
        let tck = self.tck_meas;
        let ckr = self.mode.ckr;
        for r in &self.rd {
            let idx = ui_index(t, r.start_t, tck, ckr);
            if idx < 0 || idx >= r.ui as i64 {
                continue;
            }
            let (v, u) = r.data[idx as usize];
            let mask: u32 = if r.lane_mask == 1 { 0xff } else { 0xffff };
            o.dq = Bits::new(v as u32 & mask, u as u32 & mask);
            o.dq_oe = mask;
            let dm = r.dmi[idx as usize] as u32 & r.lane_mask as u32;
            o.dmi = Bits::new(dm, 0);
            o.dmi_oe = r.lane_mask as u32;
            let m = self.mr.rdqs_mode();
            if m != 0 {
                let hi = idx % 2 == 0;
                let lm = r.lane_mask as u32;
                o.rdqs_t = Bits::new(if hi { lm } else { 0 }, 0);
                o.rdqs_c = Bits::new(if hi { 0 } else { lm }, 0);
                if m == 1 || m == 2 {
                    o.rdqs_t_oe = lm;
                }
                if m == 2 || m == 3 {
                    o.rdqs_c_oe = lm;
                }
            }
            break;
        }
        self.drive_training(&mut o);
        (o.odt_dq, o.odt_dq_nt) = self.odt_dq_at(t);
        o.odt_cs = self.odt_cs_at(t);
        self.out = o;
        o
    }
}
