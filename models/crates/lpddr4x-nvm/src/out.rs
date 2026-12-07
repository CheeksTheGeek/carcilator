// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Output generation: read data, strobes and ECCO on the CK lattice (docs/design/lpddr4x-nvm.md LD2), command bus training feedback, INT_n,
//! the SPI data lines and the CA bus termination state.

use crate::device::*;
use crate::pins::{Bits, OdtState, PinsOut};

const PRE_HALVES: u64 = 4;
/// RZQ / n (ohms) for the termination codes 1..=6 (Table 35, RZQ = 240 ohm).
fn rzq(code: u8) -> u16 {
    match code {
        1 => 240,
        2 => 120,
        3 => 80,
        4 => 60,
        5 => 48,
        6 => 40,
        _ => 0,
    }
}

impl Device {
    /// The half-cycle index of the latest clock crossing: `2 * cycle` at a rising edge, `2 * cycle + 1` after the falling edge.
    pub(crate) fn half(&self) -> u64 {
        2 * self.cycle + if self.ck_is_low() { 1 } else { 0 }
    }

    pub(crate) fn outputs(&mut self, t: u64) -> PinsOut {
        // ---- INT_n and SPI
        let mut o = PinsOut { int_oe: self.nvm.int_low(t), ..PinsOut::default() };
        let (sd, soe) = self.spi.outputs();
        o.spi_dq = sd;
        o.spi_dq_oe = soe;
        if !self.lp4_up {
            o.dq = Bits::x(16);
            return o;
        }
        // ---- CA termination (Table 90), from the operating set point
        let code = self.mr.ca_odt();
        let r = rzq(code);
        let m22 = self.mr.op(crate::mr::MR22);
        o.odt = OdtState { ca: if m22 & 0x20 == 0 { r } else { 0 }, ck: if m22 & 0x08 == 0 { r } else { 0 }, cs: if m22 & 0x10 == 0 { r } else { 0 } };
        self.odt = o.odt;
        // ---- command bus training feedback on DQ[13:8]
        if self.cbt.active
            && !self.cke
            && let Some(ca) = self.cbt.ca
        {
            o.dq = Bits::new((ca as u32) << 8, 0);
            o.dq_oe = 0x3F00;
        }
        // ---- read bursts
        let h = self.half();
        self.bursts.retain(|b| h < b.first_half + b.beats.len() as u64 + b.post_halves + 2);
        let mut dqs: Option<bool> = None;
        let mut beat = None;
        for b in &self.bursts {
            let end = b.first_half + b.beats.len() as u64;
            if h >= b.first_half && h < end {
                let k = (h - b.first_half) as usize;
                dqs = Some(k.is_multiple_of(2));
                beat = Some((b, k));
                break;
            }
        }
        if beat.is_none() {
            // a following burst's preamble wins over the previous burst's postamble
            for b in &self.bursts {
                let ps = b.first_half.saturating_sub(PRE_HALVES);
                if h >= ps && h < b.first_half {
                    let i = h - ps;
                    dqs = Some(b.toggle && i == 1);
                    break;
                }
            }
            if dqs.is_none() {
                for b in &self.bursts {
                    let end = b.first_half + b.beats.len() as u64;
                    if h >= end && h < end + b.post_halves {
                        dqs = Some(false);
                        break;
                    }
                }
            }
        }
        if dqs.is_none()
            && let Some(s) = self.rpt_since
            && t >= s
            && self.rpt_until.is_none_or(|u| t < u)
        {
            dqs = Some(false);
        }
        if let Some(l) = dqs {
            o.dqs_t = Bits::known(if l { 3 } else { 0 });
            o.dqs_c = Bits::known(if l { 0 } else { 3 });
            o.dqs_oe = 3;
        }
        if let Some((b, k)) = beat {
            let bt = b.beats[k];
            o.dq = Bits::new(bt.dq as u32, bt.dq_unk as u32);
            o.dq_oe = 0xFFFF;
            if b.ecco_on {
                o.ecco = Bits::new(bt.ecco as u32, bt.ecco_unk as u32);
                o.ecco_oe = 3;
            }
        }
        o
    }
}
