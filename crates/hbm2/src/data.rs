// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The data path: read bursts (RDQS preamble / postamble, DQ preconditioning, DBIac, ECC bits, read parity), write bursts (WDQS capture on both
//! edges, tDQSS / tDSS / tDSH / tDS checks, DM, write DBI, ECC bits, write parity, memory commit). JESD235D §6.2, §6.3.3.2, §6.3.3.3, §6.4.2.

use crate::command::Target;
use crate::config::Mode;
use crate::device::Channel;
use crate::memory::{Addr, Granule};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;

/// What the channel last drove on the data pins (the DBIac state, §6.2.5): per byte DQ, DBI, DM and the DWORD PAR.
#[derive(Clone, Copy, Debug, Default)]
pub struct BusState {
    pub dq: Bits,
    pub dbi: u32,
    pub dm: Bits,
    pub par: u32,
}

/// A scheduled read burst of one pseudo channel.
#[derive(Clone, Debug)]
pub struct ReadBurst {
    pub pc: usize,
    /// Half-cycle index of the first RDQS edge of the preamble (`2 x (cycle + RL - 1)`).
    pub k0: u64,
    pub bl: u32,
    pub pl: u32,
    /// Raw beats before DBIac: (DQ bytes at their pin positions, ECC bits at DM positions).
    pub beats: Vec<(Bits, Bits)>,
    pub dbi_en: bool,
    pub ecc_en: bool,
    pub par_en: bool,
    /// Parity bit per beat and DWORD (bit d), filled when the beat is driven.
    pub par_bits: Vec<u8>,
    /// A DWORD loopback read (§6.9): raw beats from the MISR registers, `lb_dbi` the raw DBI bits per beat; DPAR carries DQ2 of each DWORD.
    pub lb: bool,
    pub lb_dbi: Vec<u32>,
}

/// One captured write beat.
#[derive(Clone, Copy, Debug, Default)]
pub struct WBeat {
    pub dq: Bits,
    pub dm: Bits,
    pub dbi: Bits,
    pub par: Bits,
    /// DWORDs whose data was captured (bit d), DWORDs whose PAR was captured.
    pub seen: u8,
    pub par_seen: u8,
}

/// A write burst waiting for its data.
#[derive(Clone, Debug)]
pub struct WriteBurst {
    pub pc: usize,
    pub bank: u32,
    pub row: u32,
    pub col: u32,
    pub n_cmd: u64,
    /// Expected time (ps) of the first data edge (`WL x tCK` after the command's rising edge).
    pub t0: i64,
    /// tCK in ps used for this burst.
    pub tck: i64,
    pub bl: u32,
    pub pl: u32,
    pub wl: u32,
    pub beats: Vec<WBeat>,
    pub tainted: bool,
    pub pre_rise: u8,
    pub pre_fall: u8,
    pub dm_en: bool,
    pub ecc_en: bool,
    pub dbi_en: bool,
    pub par_en: bool,
    /// A DWORD loopback write: the raw beats go to the MISR registers.
    pub lb: bool,
}

impl WriteBurst {
    /// Expected time of edge index `i` (beat i of the data; -2 / -1 the preamble edges).
    pub fn edge_t(&self, i: i64) -> i64 {
        self.t0 + i * self.tck / 2
    }
    pub fn last_edge_t(&self) -> i64 {
        self.edge_t((self.bl + 2 * self.pl) as i64 - 1)
    }
}

/// Read-side output registers computed at the last edge.
#[derive(Clone, Copy, Debug, Default)]
pub struct RdOut {
    pub dq: Bits,
    pub dq_oe: u128,
    pub dm: Bits,
    pub dm_oe: u128,
    pub dbi: Bits,
    pub dbi_oe: u128,
    pub par: Bits,
    pub par_oe: u128,
    pub strobe: u8,
    pub h_even: bool,
}

fn byte_bits(b: &Bits, g: usize) -> (u8, u8) {
    ((b.val >> (8 * g)) as u8, (b.unk >> (8 * g)) as u8)
}

impl Channel {
    /// Lanes (bytes) per beat of one access: 16 in legacy mode, 8 per pseudo channel.
    pub(crate) fn lanes(&self) -> usize {
        if self.cfg.mode == Mode::Legacy { 16 } else { 8 }
    }

    pub(crate) fn first_byte(&self, pc: usize) -> usize {
        if self.cfg.mode == Mode::Legacy { 0 } else { pc * 8 }
    }

    pub(crate) fn start_burst(&mut self, t: Target, row: u32, col: u32, _ap: bool, is_rd: bool, tainted: bool) {
        if is_rd {
            self.start_read(t, row, col, tainted);
            return;
        }
        let n = self.cyc;
        let bl = self.bl();
        let tck = if self.period > 0 { self.period as i64 } else { self.t.tck };
        let wl = self.wl();
        let b = WriteBurst {
            pc: t.pc,
            bank: t.bank,
            row,
            col,
            n_cmd: n,
            t0: self.t_rise as i64 + wl as i64 * tck,
            tck,
            bl,
            pl: if self.mr.dq_parity_write() { self.mr.pl() } else { 0 },
            wl,
            beats: vec![WBeat::default(); bl as usize],
            tainted,
            pre_rise: 0,
            pre_fall: 0,
            dm_en: self.mr.dm_enabled(),
            ecc_en: self.mr.ecc_enabled(),
            dbi_en: self.mr.dbi_write(),
            par_en: self.mr.dq_parity_write(),
            lb: self.lb_dword(),
        };
        self.wr.push(b);
    }

    fn start_read(&mut self, t: Target, row: u32, col: u32, tainted: bool) {
        let n = self.cyc;
        if self.lb_dword() {
            let bl = self.bl() as usize;
            let (beats, lb_dbi) = self.lb_read_beats(bl, self.cfg.dwords_of(t.pc));
            let rl = self.rl() as u64;
            self.rd.push(ReadBurst { pc: t.pc, k0: 2 * (n + rl).saturating_sub(1), bl: bl as u32, pl: 0, beats, dbi_en: self.mr.dbi_read(), ecc_en: true, par_en: false, par_bits: vec![0; bl], lb: true, lb_dbi });
            return;
        }
        let bl = self.bl() as usize;
        let lanes = self.lanes();
        let fb = self.first_byte(t.pc);
        let legacy4 = self.cfg.mode == Mode::Legacy && bl == 4;
        let a0 = Addr { pc: t.pc as u8, bank: t.bank as u16, row, col: col as u16 };
        let g0 = self.mem.read(a0);
        let g1 = if legacy4 { Some(self.mem.read(Addr { col: (col ^ 1) as u16, ..a0 })) } else { None };
        let mut beats = Vec::new();
        for i in 0..bl {
            let (g, bi): (&Granule, usize) = match (&g1, i) {
                (Some(g1), 2..) => (g1, i - 2),
                _ => (&g0, i),
            };
            let (mut dq, mut ecc) = (Bits::known(0), Bits::known(0));
            for j in 0..lanes {
                let (v, u) = if tainted { (0, 0xff) } else { g.byte(bi * lanes + j) };
                let pin = fb + j;
                dq.val |= (v as u128) << (8 * pin);
                dq.unk |= (u as u128) << (8 * pin);
                match if tainted { None } else { g.ecc(bi * lanes + j) } {
                    Some(l) => ecc.val |= (l as u128) << pin,
                    None => ecc.unk |= 1 << pin,
                }
            }
            beats.push((dq, ecc));
        }
        // a READ after a WRITE resets the DBIac state to LOW (§6.2.5): the previous column command (before this one) was a WRITE
        if self.prev_col_was_write {
            self.reset_dbi_state();
        }
        let rl = self.rl() as u64;
        let pl = if self.mr.dq_parity_read() { self.mr.pl() } else { 0 };
        self.rd.push(ReadBurst {
            pc: t.pc,
            k0: 2 * (n + rl).saturating_sub(1),
            bl: bl as u32,
            pl,
            beats,
            dbi_en: self.mr.dbi_read(),
            ecc_en: self.mr.ecc_enabled(),
            par_en: self.mr.dq_parity_read(),
            par_bits: vec![0; bl],
            lb: false,
            lb_dbi: Vec::new(),
        });
    }

    /// DBIac reset to LOW: the bus state the next read starts from (§6.2.5).
    pub(crate) fn reset_dbi_state(&mut self) {
        self.last_out = BusState { dq: Bits::known(0), dbi: 0, dm: Bits::known(0), par: 0 };
    }

    // ================================================================== read output
    /// Compute the data pins at the current half-cycle edge from the open read bursts.
    pub(crate) fn step_read_outputs(&mut self) {
        let h = self.h;
        let mut rd = std::mem::take(&mut self.rd);
        let mut out = RdOut::default();
        let mut next_last = self.last_out;
        let nbytes = self.lanes();
        for b in rd.iter_mut() {
            let k = h as i64 - b.k0 as i64;
            let window_end = 3 + (b.bl + 2 * b.pl) as i64;
            if k < 0 || k > window_end {
                continue;
            }
            for d in self.cfg.dwords_of(b.pc) {
                out.strobe |= 1 << d;
            }
            let fb = self.first_byte(b.pc);
            let in_data = k >= 2 && k < 2 + b.bl as i64;
            for j in 0..nbytes {
                let g = fb + j;
                let sh = 8 * g;
                let pre_start = if g % 2 == 1 { -2 } else { 0 };
                if in_data {
                    let (raw, ecc) = b.beats[(k - 2) as usize];
                    let (v, u) = byte_bits(&raw, g);
                    let prev_dq = (self.last_out.dq.val >> sh) as u8;
                    let prev_dbi = (self.last_out.dbi >> g) & 1 == 1;
                    let mut invert = false;
                    if b.lb {
                        // the DBI logic is not functional in the DWORD loopback modes: the raw DBI bit is sent with the raw data (§6.9.2 h)
                        invert = b.lb_dbi[(k - 2) as usize] >> g & 1 == 1;
                    } else if b.dbi_en {
                        let trans = ((v ^ prev_dq) & !u).count_ones();
                        invert = trans > 4 || (trans == 4 && prev_dbi);
                    }
                    let ov = if invert && !b.lb { !v & !u } else { v };
                    out.dq.val |= (ov as u128) << sh;
                    out.dq.unk |= (u as u128) << sh;
                    out.dq_oe |= 0xffu128 << sh;
                    next_last.dq.val = (next_last.dq.val & !(0xffu128 << sh)) | (ov as u128) << sh;
                    next_last.dq.unk = (next_last.dq.unk & !(0xffu128 << sh)) | (u as u128) << sh;
                    if b.dbi_en {
                        out.dbi.val |= (invert as u128) << g;
                        out.dbi_oe |= 1 << g;
                        next_last.dbi = (next_last.dbi & !(1 << g)) | (invert as u32) << g;
                    }
                    if b.ecc_en {
                        out.dm.val |= ecc.val & (1 << g);
                        out.dm.unk |= ecc.unk & (1 << g);
                        out.dm_oe |= 1 << g;
                        next_last.dm.val = (next_last.dm.val & !(1 << g)) | (ecc.val & (1 << g));
                        next_last.dm.unk = (next_last.dm.unk & !(1 << g)) | (ecc.unk & (1 << g));
                    }
                } else if b.dbi_en && k >= pre_start && k < 2 && (out.dq_oe >> sh) & 0xff == 0 {
                    // preconditioning with the last driven values (LOW after a DBI reset), odd bytes two clocks and even bytes one clock early;
                    // not while the byte is still driven by the data of an earlier burst (back-to-back reads)
                    out.dq.val |= self.last_out.dq.val & (0xffu128 << sh);
                    out.dq.unk |= self.last_out.dq.unk & (0xffu128 << sh);
                    out.dq_oe |= 0xffu128 << sh;
                    out.dbi.val |= ((self.last_out.dbi >> g & 1) as u128) << g;
                    out.dbi_oe |= 1 << g;
                    if b.ecc_en {
                        out.dm.val |= self.last_out.dm.val & (1 << g);
                        out.dm.unk |= self.last_out.dm.unk & (1 << g);
                        out.dm_oe |= 1 << g;
                    }
                }
            }
            if in_data && b.lb {
                // DPAR carries a copy of DQ2 of its DWORD without the parity latency (§6.9.2 j)
                for d in self.cfg.dwords_of(b.pc) {
                    out.par.val |= (out.dq.val >> (32 * d + 2) & 1) << d;
                    out.par_oe |= 1 << d;
                }
            }
            if in_data && b.par_en {
                // parity of the beat as transmitted: DQ[31:0] and DBI[3:0] of each DWORD (ECC bits are not included, §6.2.2)
                let i = (k - 2) as usize;
                for d in self.cfg.dwords_of(b.pc) {
                    let mut ones = 0u32;
                    for byte in 4 * d..4 * d + 4 {
                        let v = (out.dq.val >> (8 * byte)) as u8 & !((out.dq.unk >> (8 * byte)) as u8);
                        ones += v.count_ones();
                        if b.dbi_en {
                            ones += (out.dbi.val >> byte & 1) as u32;
                        }
                    }
                    b.par_bits[i] |= ((ones % 2) as u8) << d;
                }
            }
            if b.par_en {
                let first_par = 2 + 2 * b.pl as i64;
                for d in self.cfg.dwords_of(b.pc) {
                    let j = k - first_par;
                    if j >= 0 && j < b.bl as i64 {
                        let p = b.par_bits[j as usize] >> d & 1;
                        out.par.val |= (p as u128) << d;
                        out.par_oe |= 1 << d;
                        next_last.par = (next_last.par & !(1 << d)) | (p as u32) << d;
                    } else if k >= 0 && k < first_par {
                        out.par.val |= ((self.last_out.par >> d & 1) as u128) << d;
                        out.par_oe |= 1 << d;
                    }
                }
            }
        }
        self.last_out = next_last;
        rd.retain(|b| (h as i64 - b.k0 as i64) <= 3 + (b.bl + 2 * b.pl) as i64);
        self.rd = rd;
        out.h_even = h.is_multiple_of(2);
        self.rd_out = out;
    }

    /// Output pins of the channel from the state of the last edge.
    pub(crate) fn read_pins_out(&self) -> PinsOut {
        let o = &self.rd_out;
        let mut out = PinsOut::default();
        for g in 0..16usize {
            let lval = (o.dm.val >> g & 1) | ((o.dq.val >> (8 * g) & 0xff) << 1) | (o.dbi.val >> g & 1) << 9;
            let lu = (o.dm.unk >> g & 1) | ((o.dq.unk >> (8 * g) & 0xff) << 1) | (o.dbi.unk >> g & 1) << 9;
            let loe = (o.dm_oe >> g & 1) | ((o.dq_oe >> (8 * g) & 0xff) << 1) | (o.dbi_oe >> g & 1) << 9;
            if loe == 0 {
                continue;
            }
            let (pv, pu, poe) = self.remap.byte_out(g, lval, lu, loe);
            out.dm.val |= (pv & 1) << g;
            out.dm.unk |= (pu & 1) << g;
            out.dm_oe |= (poe & 1) << g;
            out.dq.val |= (pv >> 1 & 0xff) << (8 * g);
            out.dq.unk |= (pu >> 1 & 0xff) << (8 * g);
            out.dq_oe |= (poe >> 1 & 0xff) << (8 * g);
            out.dbi.val |= (pv >> 9 & 1) << g;
            out.dbi.unk |= (pu >> 9 & 1) << g;
            out.dbi_oe |= (poe >> 9 & 1) << g;
            if poe >> 10 & 1 == 1 {
                // mode 2: the DBI of the repaired byte rides on the RD pin of the double byte
                out.rd.val |= (pv >> 10 & 1) << (g / 2);
                out.rd.unk |= (pu >> 10 & 1) << (g / 2);
                out.rd_oe |= 1 << (g / 2);
            }
        }
        out.par = o.par;
        out.par_oe = o.par_oe;
        let mut t = 0u128;
        for d in 0..4 {
            if o.strobe >> d & 1 == 1 && o.h_even {
                t |= 1 << d;
            }
        }
        out.rdqs_t = Bits::known(t);
        out.rdqs_c = Bits::known(!t & 0xf);
        out.rdqs_oe = true;
        out
    }

    // ================================================================== write capture
    pub(crate) fn watch_wdqs(&mut self, p: &PinsIn) {
        let now = self.now as i64;
        for d in 0..4usize {
            let lvl = match (p.wdqs_t.get(d as u32), p.wdqs_c.get(d as u32)) {
                (Some(a), Some(b)) if a != b => Some(a),
                _ => None,
            };
            let Some(l) = lvl else { continue };
            let prev = self.wdqs_prev[d];
            self.wdqs_prev[d] = Some(l);
            if prev.is_some_and(|q| q != l) {
                self.wdqs_edge(d, l, p, now);
            }
        }
        self.retire_writes(false);
    }

    fn wdqs_edge(&mut self, d: usize, rising: bool, p: &PinsIn, now: i64) {
        let active = self.wdqs_dword_active(d);
        let tck = self.t.tck;
        if active {
            // pulse widths: HIGH (rise to fall) against tDQSH, LOW (fall to rise) against tDQSL
            let lim = crate::timing::frac_min(450_000, tck);
            let (tdqsh, tdqsl) = (self.need(Rule::tDQSH, lim), self.need(Rule::tDQSL, lim));
            let w = now - self.wdqs_edge_t[d];
            if self.wdqs_edge_dir[d] == Some(!rising) && self.wdqs_edge_t[d] > i64::MIN / 4 && w < tck {
                if rising && w < tdqsl {
                    self.viol(Rule::tDQSL, format!("WDQS{d} low pulse {w} ps (tDQSL {tdqsl} ps)"));
                } else if !rising && w < tdqsh {
                    self.viol(Rule::tDQSH, format!("WDQS{d} high pulse {w} ps (tDQSH {tdqsh} ps)"));
                }
            }
            if !rising {
                // tDSH: the falling edge must come tDSH after the CK rising edge
                let since = now - self.last_ck_rise_t;
                let tdsh = self.need(Rule::tDSH, self.c.tdsh);
                if since >= 0 && since < tdsh {
                    self.viol(Rule::tDSH, format!("WDQS{d} fell {since} ps after the CK rising edge (tDSH {tdsh} ps)"));
                }
                self.last_wdqs_fall_t[d] = now;
            }
        }
        self.wdqs_edge_t[d] = now;
        self.wdqs_edge_dir[d] = Some(rising);
        let mut wr = std::mem::take(&mut self.wr);
        for b in wr.iter_mut() {
            if !self.cfg.dwords_of(b.pc).contains(&d) {
                continue;
            }
            let half = b.tck / 2;
            // the nearest edge of the same polarity (WDQS rising edges are at even indices, falling edges at odd ones); a legal strobe edge is
            // within tDQSS of its CK edge, and pulse widths of 0.45 tCK put a falling edge up to 0.3 tCK from nominal (HBM1: tDQSS +-0.25 tCK)
            let x = (now - b.t0) as f64 / half as f64;
            let i = if rising { 2.0 * (x / 2.0).round() } else { 2.0 * ((x - 1.0) / 2.0).round() + 1.0 } as i64;
            let exp = b.edge_t(i);
            if (now - exp).abs() * 2 >= b.tck {
                continue;
            }
            if i < -2 || i >= (b.bl + 2 * b.pl) as i64 {
                continue;
            }
            if rising {
                let (lo, hi) = (self.need(Rule::tDQSS, self.c.tdqss_min), self.need(Rule::tDQSS, self.c.tdqss_max));
                let off = now - exp;
                if off < lo || off > hi {
                    self.viol(Rule::tDQSS, format!("WDQS{d} rising edge {off} ps from the CK edge (allowed {lo}..{hi} ps)"));
                    b.tainted = true;
                }
            }
            if i < 0 {
                if i == -2 {
                    b.pre_rise |= 1 << d;
                } else {
                    b.pre_fall |= 1 << d;
                }
                continue;
            }
            self.capture_edge(b, d, i as usize, p, now);
        }
        self.wr = wr;
    }

    fn capture_edge(&mut self, b: &mut WriteBurst, d: usize, i: usize, p: &PinsIn, now: i64) {
        // setup: every pin of the DWORD must have been stable tDS before the edge
        let tds = self.need(Rule::tDS, self.c.tds);
        let mut worst: Option<(usize, i64)> = None;
        let mut check = |idx: usize, chg: i64| {
            let w = now - chg;
            if w < tds && worst.is_none_or(|(_, x)| w < x) {
                worst = Some((idx, w));
            }
        };
        for bit in 32 * d..32 * d + 32 {
            check(bit, self.chg_data[bit]);
        }
        for byte in 4 * d..4 * d + 4 {
            check(128 + byte, self.chg_data[128 + byte]);
            check(144 + byte, self.chg_data[144 + byte]);
        }
        if let Some((idx, w)) = worst {
            self.viol(Rule::tDS, format!("data pin {idx} changed {w} ps before the WDQS{d} edge (tDS {tds} ps)"));
            b.tainted = true;
        }
        self.last_dqs_for_hold[d] = now;
        if i < b.bl as usize {
            let beat = &mut b.beats[i];
            for byte in 4 * d..4 * d + 4 {
                let dm = Bits { val: p.dm.val >> byte & 1, unk: p.dm.unk >> byte & 1 };
                let dq = Bits { val: p.dq.val >> (8 * byte) & 0xff, unk: p.dq.unk >> (8 * byte) & 0xff };
                let dbi = Bits { val: p.dbi.val >> byte & 1, unk: p.dbi.unk >> byte & 1 };
                let rdp = Bits { val: p.rd.val >> (byte / 2) & 1, unk: p.rd.unk >> (byte / 2) & 1 };
                let (ldm, vq, uq, ldbi) = self.remap.byte_in(byte, dm, dq, dbi, rdp);
                beat.dq.val |= (vq as u128) << (8 * byte);
                beat.dq.unk |= (uq as u128) << (8 * byte);
                beat.dm.val |= ldm.val << byte;
                beat.dm.unk |= ldm.unk << byte;
                beat.dbi.val |= ldbi.val << byte;
                beat.dbi.unk |= ldbi.unk << byte;
            }
            beat.seen |= 1 << d;
        }
        // the parity bit of beat j arrives PL clocks later
        let j = i as i64 - 2 * b.pl as i64;
        if b.par_en && j >= 0 && (j as usize) < b.bl as usize {
            let beat = &mut b.beats[j as usize];
            beat.par.val |= (p.par.val >> d & 1) << d;
            beat.par.unk |= (p.par.unk >> d & 1) << d;
            beat.par_seen |= 1 << d;
        }
    }

    /// Finish write bursts whose last strobe edge has passed (or all of them with `all`).
    pub(crate) fn retire_writes(&mut self, all: bool) {
        if self.wr.is_empty() {
            return;
        }
        let now = self.now as i64;
        let mut keep = Vec::new();
        let list = std::mem::take(&mut self.wr);
        for b in list {
            if all || now > b.last_edge_t() + b.tck / 2 {
                self.finish_write(b);
            } else {
                keep.push(b);
            }
        }
        self.wr = keep;
    }

    fn finish_write(&mut self, mut b: WriteBurst) {
        let dws = self.cfg.dwords_of(b.pc);
        let mask: u8 = dws.clone().fold(0, |a, d| a | 1 << d);
        // the strobe: preamble and every beat
        if b.pre_rise & mask != mask || b.pre_fall & mask != mask {
            self.viol(Rule::wdqs_missing, format!("write at cycle {}: WDQS preamble missing (rise {:#x} fall {:#x} of DWORDs {:#x})", b.n_cmd, b.pre_rise, b.pre_fall, mask));
            b.tainted = true;
        }
        for (i, beat) in b.beats.iter().enumerate() {
            if beat.seen & mask != mask {
                self.viol(Rule::wdqs_missing, format!("write at cycle {}: no WDQS edge captured beat {i} (DWORDs seen {:#x} of {:#x})", b.n_cmd, beat.seen, mask));
                b.tainted = true;
                break;
            }
        }
        // data parity
        if b.par_en {
            self.check_write_parity(&b);
        }
        self.commit_write(&b);
    }

    fn check_write_parity(&mut self, b: &WriteBurst) {
        let tpar = self.c.tpardq as u64;
        for d in self.cfg.dwords_of(b.pc) {
            let mut err_cycles: Vec<u64> = Vec::new();
            for (j, beat) in b.beats.iter().enumerate() {
                if beat.seen >> d & 1 == 0 || beat.par_seen >> d & 1 == 0 {
                    continue;
                }
                let mut ones = (beat.par.val >> d & 1) as u32;
                let mut unknown = beat.par.unk >> d & 1 == 1;
                for byte in 4 * d..4 * d + 4 {
                    let v = (beat.dq.val >> (8 * byte)) as u8;
                    unknown |= (beat.dq.unk >> (8 * byte)) as u8 != 0;
                    ones += v.count_ones();
                    if b.dbi_en {
                        ones += (beat.dbi.val >> byte & 1) as u32;
                        unknown |= beat.dbi.unk >> byte & 1 == 1;
                    }
                    if b.dm_en {
                        ones += (beat.dm.val >> byte & 1) as u32;
                        unknown |= beat.dm.unk >> byte & 1 == 1;
                    }
                }
                if unknown || ones.is_multiple_of(2) {
                    continue;
                }
                // the cycle of the PAR beat: WL + j/2 + PL after the command
                let cyc = b.n_cmd + b.wl as u64 + (j / 2) as u64 + b.pl as u64;
                if !err_cycles.contains(&cyc) {
                    err_cycles.push(cyc);
                }
            }
            for c in err_cycles {
                self.derr[d].insert(c + tpar);
                self.det_dq += 1;
                self.viol(Rule::dq_parity_error, format!("DWORD {d} parity error in cycle {c}"));
            }
        }
    }

    fn commit_write(&mut self, b: &WriteBurst) {
        if b.lb {
            self.lb_commit(b);
            return;
        }
        let lanes = self.lanes();
        let fb = self.first_byte(b.pc);
        let legacy4 = self.cfg.mode == Mode::Legacy && b.bl == 4;
        let a0 = Addr { pc: b.pc as u8, bank: b.bank as u16, row: b.row, col: b.col as u16 };
        let mut unknown_data = false;
        for (i, beat) in b.beats.iter().enumerate() {
            let (addr, bi) = if legacy4 && i >= 2 { (Addr { col: (b.col ^ 1) as u16, ..a0 }, i - 2) } else { (a0, i) };
            for j in 0..lanes {
                let g = fb + j;
                let idx = bi * lanes + j;
                let (mut v, mut u) = byte_bits(&beat.dq, g);
                let dmv = beat.dm.val >> g & 1 == 1;
                let dmu = beat.dm.unk >> g & 1 == 1;
                let missing = beat.seen >> (g / 4) & 1 == 0;
                if b.dm_en && dmv && !dmu {
                    continue; // masked byte
                }
                if b.dbi_en && beat.dbi.val >> g & 1 == 1 {
                    v = !v & !u;
                }
                if b.dbi_en && beat.dbi.unk >> g & 1 == 1 {
                    u = 0xff;
                }
                if b.tainted || missing || (b.dm_en && dmu) {
                    u = 0xff;
                }
                if u != 0 && !b.tainted && !missing {
                    unknown_data = true;
                }
                let ecc = if b.ecc_en { Some(if dmu { None } else { Some(dmv) }) } else { None };
                let gr = self.mem.entry(addr);
                gr.set_byte(idx, v, u);
                if let Some(e) = ecc {
                    gr.set_ecc(idx, e);
                }
            }
        }
        if unknown_data {
            self.viol(Rule::dq_unknown, format!("write at cycle {}: unknown DQ/DM/DBI in an unmasked write beat (stored as X)", b.n_cmd));
        }
    }
}
