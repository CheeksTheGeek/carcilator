// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The remaining IEEE 1500 instructions of JESD235D §13.2.3 (Table 84) that are not loopback: EXTEST_RX / EXTEST_TX (the boundary scan register of Table 86, 215 / 217 bits),
//! CHANNEL_ID (every TX IO high, Table 96), and the vendor registers MBIST, SOFT_REPAIR, HARD_REPAIR, INTEST_RX, INTEST_TX. The text fixes the boundary register completely
//! (positions, types, capture / update effects) and the effects of CHANNEL_ID; for MBIST, SOFT_REPAIR, HARD_REPAIR and INTEST_x it fixes only that a data register of vendor
//! specific length is connected and what CaptureWR / UpdateWR do with its W / R / R/W fields: the length and the field meaning here are **defined here** (comments).

use crate::bscan::WBR;
use crate::device::Channel;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::port1500::op;

/// Length of the vendor registers MBIST, SOFT_REPAIR and HARD_REPAIR (defined here): bit 0 START (W), bits 31:1 the vector (W); MBIST: bit 1 DONE (R), bit 2 FAIL (R), the rest R/W.
pub const VENDOR_LEN: usize = 32;

#[derive(Clone, Debug, Default)]
pub struct TestRegs {
    /// CHANNEL_ID ENABLE (Table 96): every TX IO of the channel drives high.
    pub chan_id: bool,
    /// EXTEST_TX: the values of the boundary register applied by the last UpdateWR (None before the first update).
    pub tx_vec: Option<Vec<bool>>,
    pub mbist: u32,
    /// The soft repair vectors applied since reset (revert on RESET_n, §13.2.3.8) and the hard repair vectors (permanent, applied by a reset).
    pub soft: Vec<u32>,
    pub hard: Vec<u32>,
    /// INTEST_RX: the last vector applied to the receivers (defined here: the model has no input to block, the vector is only stored).
    pub intest_rx: Vec<bool>,
}

impl TestRegs {
    pub fn reset_by_resetn(&mut self) {
        self.soft.clear();
        self.tx_vec = None;
    }
}

fn level(b: Bits, i: u32) -> bool {
    b.get(i).unwrap_or(false)
}

impl Channel {
    /// Length of the boundary scan register of this device (Table 86 note 1).
    pub fn bscan_len(&self) -> usize {
        if self.wsp.has_r6() { 217 } else { 215 }
    }

    fn cell_present(&self, pos: u16) -> bool {
        // bits 215 / 216 (C8 / R6) only on devices with RA14 / SID1; the MIDSTACK cells carry TEMP / CATTRIP of channels A / B only
        match pos {
            215 | 216 => self.wsp.has_r6(),
            214 | 213 => self.cfg.opts.channel == 0,
            212 => self.cfg.opts.channel <= 1,
            _ => true,
        }
    }

    /// EXTEST_RX capture (Table 86): the level at every micro bump (unknown reads 0); outputs have no input net in the pin model and read 0.
    pub(crate) fn bscan_capture(&self, p: &PinsIn) -> Vec<bool> {
        let mut b = vec![false; self.bscan_len()];
        for &(pos, k, n, t) in WBR.iter() {
            if (pos as usize) >= b.len() || !self.cell_present(pos) || t == "O" {
                continue;
            }
            let n = n as u32;
            b[pos as usize] = match k {
                "DQ" => level(p.dq, n),
                "DM" => level(p.dm, n),
                "DBI" => level(p.dbi, n),
                "PAR" => level(p.par, n),
                "RD" => level(p.rd, n),
                "R" => level(p.r, n),
                "C" => level(p.c, n),
                "CKE" => level(p.cke, 0),
                "RR" => level(p.rr, 0),
                "RC" => level(p.rc, 0),
                "CK_t" => level(p.ck_t, 0),
                "CK_c" => level(p.ck_c, 0),
                "WDQS_t" => level(p.wdqs_t, n),
                "WDQS_c" => level(p.wdqs_c, n),
                _ => false,
            };
        }
        b
    }

    /// The outputs while an EXTEST instruction is current: RX = every functional pin High-Z, TX = the outputs and bidirectional pins drive the values of the last update.
    pub(crate) fn bscan_outputs(&self) -> Option<PinsOut> {
        if !self.wsp.extest_on {
            return None;
        }
        let mut o = PinsOut { hiz: true, ..PinsOut::default() };
        let tx = self.wsp.instruction() == op::EXTEST_TX;
        if !tx {
            return Some(o);
        }
        // I/O signals power up in input mode and change to output mode on the update of EXTEST_TX (§13.2.3.3): before the first update the pins stay High-Z
        let Some(v) = &self.tr.tx_vec else { return Some(o) };
        o.hiz = false;
        let (mut dq, mut dm, mut dbi, mut par, mut rd, mut derr, mut rt, mut rc) = (0u128, 0u128, 0u128, 0u128, 0u128, 0u128, 0u128, 0u128);
        let (mut aerr, mut temp, mut cattrip) = (false, 0u128, false);
        for &(pos, k, n, t) in WBR.iter() {
            if t == "I" || (pos as usize) >= v.len() || !self.cell_present(pos) {
                continue;
            }
            let bit = v[pos as usize] as u128;
            match k {
                "DQ" => dq |= bit << n,
                "DM" => dm |= bit << n,
                "DBI" => dbi |= bit << n,
                "PAR" => par |= bit << n,
                "RD" => rd |= bit << n,
                "DERR" => derr |= bit << n,
                "RDQS_t" => rt |= bit << n,
                "RDQS_c" => rc |= bit << n,
                "AERR" => aerr = bit == 1,
                "TEMP" if pos == 212 && self.cfg.opts.channel == 1 => cattrip = bit == 1,
                "TEMP" => temp |= bit << n,
                _ => {}
            }
        }
        o.dq = Bits::known(dq);
        o.dq_oe = u128::MAX;
        o.dm = Bits::known(dm);
        o.dm_oe = u128::MAX;
        o.dbi = Bits::known(dbi);
        o.dbi_oe = u128::MAX;
        o.par = Bits::known(par);
        o.par_oe = u128::MAX;
        o.rd = Bits::known(rd);
        o.rd_oe = u128::MAX;
        o.derr = Bits::known(derr);
        o.rdqs_t = Bits::known(rt);
        o.rdqs_c = Bits::known(rc);
        o.rdqs_oe = true;
        o.aerr = Bits::bit(aerr);
        o.temp = Bits::known(temp);
        o.cattrip = Bits::bit(cattrip);
        Some(o)
    }

    /// CHANNEL_ID: every TX IO drives a logical high (Table 96).
    pub(crate) fn chan_id_outputs(&self) -> PinsOut {
        PinsOut {
            dq: Bits::known(u128::MAX),
            dq_oe: u128::MAX,
            dm: Bits::known(u128::MAX),
            dm_oe: u128::MAX,
            dbi: Bits::known(u128::MAX),
            dbi_oe: u128::MAX,
            par: Bits::known(u128::MAX),
            par_oe: u128::MAX,
            rd: Bits::known(u128::MAX),
            rd_oe: u128::MAX,
            rdqs_t: Bits::known(u128::MAX),
            rdqs_c: Bits::known(u128::MAX),
            rdqs_oe: true,
            derr: Bits::known(u128::MAX),
            aerr: Bits::known(1),
            ..PinsOut::default()
        }
    }

    /// The outputs as the boundary register would capture them (INTEST_TX, §13.2.3.5): the values at the HBM outputs and the IOs in output mode, in Table 86 order.
    fn outputs_vector(&self, o: &PinsOut) -> Vec<bool> {
        let mut b = vec![false; self.bscan_len()];
        for &(pos, k, n, t) in WBR.iter() {
            if t == "I" || (pos as usize) >= b.len() || !self.cell_present(pos) {
                continue;
            }
            let n = n as u32;
            let (val, oe) = match k {
                "DQ" => (level(o.dq, n), o.dq_oe >> n & 1 == 1),
                "DM" => (level(o.dm, n), o.dm_oe >> n & 1 == 1),
                "DBI" => (level(o.dbi, n), o.dbi_oe >> n & 1 == 1),
                "PAR" => (level(o.par, n), o.par_oe >> n & 1 == 1),
                "RD" => (level(o.rd, n), o.rd_oe >> n & 1 == 1),
                "DERR" => (level(o.derr, n), true),
                "RDQS_t" => (level(o.rdqs_t, n), o.rdqs_oe),
                "RDQS_c" => (level(o.rdqs_c, n), o.rdqs_oe),
                "AERR" => (level(o.aerr, 0), true),
                "TEMP" if pos == 212 && self.cfg.opts.channel == 1 => (level(o.cattrip, 0), true),
                "TEMP" => (level(o.temp, n), true),
                _ => (false, false),
            };
            b[pos as usize] = val && oe;
        }
        b
    }

    /// The registers a CaptureWR event loads (None: not an instruction of this module).
    pub(crate) fn capture_ext(&mut self, instr: u8, p: &PinsIn) -> Option<Vec<bool>> {
        Some(match instr {
            op::EXTEST_RX => self.bscan_capture(p),
            op::INTEST_TX => {
                let o = self.assemble_outputs();
                self.outputs_vector(&o)
            }
            op::MBIST => (0..VENDOR_LEN).map(|i| self.tr.mbist >> i & 1 == 1 && i != 0).collect(),
            _ => return None,
        })
    }

    /// The registers an UpdateWR event applies.
    pub(crate) fn update_ext(&mut self, instr: u8) {
        let w = self.wsp.wdr.bits.clone();
        let val = w.iter().take(32).enumerate().fold(0u32, |a, (i, b)| a | (*b as u32) << i);
        match instr {
            op::EXTEST_TX => self.tr.tx_vec = Some(w),
            op::INTEST_RX => self.tr.intest_rx = w,
            op::CHANNEL_ID => self.tr.chan_id = w.first().copied().unwrap_or(false),
            // MBIST: START (W) with the R/W scratch bits; START = 1 runs the (instantaneous, defined here) self test: DONE, no FAIL
            op::MBIST => self.tr.mbist = (val & !0b111) | if val & 1 == 1 { 0b10 } else { self.tr.mbist & 0b10 },
            // SOFT_REPAIR / HARD_REPAIR: START initiates the repair sequence of the vector (no array model: the vector is recorded, soft ones revert on a reset)
            op::SOFT_REPAIR => {
                if val & 1 == 1 {
                    self.tr.soft.push(val >> 1);
                }
            }
            op::HARD_REPAIR => {
                if val & 1 == 1 {
                    self.tr.hard.push(val >> 1);
                }
            }
            _ => {}
        }
    }
}
