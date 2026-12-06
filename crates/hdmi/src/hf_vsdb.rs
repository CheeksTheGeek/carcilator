// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HDMI Forum Vendor Specific Data Block (HDMI 2.1 section 10.3.2, Table 10-6): builder, parser and the E-EDID rules of the fields that SCDC, scrambling and the
//! 340..600 Mcsc TMDS character rates depend on ([`HfRule`]). The VRR / ALLM / FVA / DSC fields are carried bit-exactly (they are parsed and rebuilt) but their
//! rules belong to the feature slices (`ext`, `frl`).

use crate::edid::data_blocks;
use crate::mutation::enabled;
use crate::rev::Rev;
use crate::{Ps, Violation};
use periph::rule_enum;

/// The IEEE OUI of the HDMI Forum, in the byte order of the block (third octet first).
pub const OUI: [u8; 3] = [0xD8, 0x5D, 0xC4];

rule_enum! {
    /// HF-VSDB (E-EDID) rules of the SCDC / scrambling slice; IDs `HDMI2-E*` (2.0).
    pub enum HfRule {
        Framing => ("HDMI2-E1", "10.3.2, Table 10-6", "an HF-VSDB has tag 3, a length of 7..=31 and the IEEE OUI C4-5D-D8 (bytes D8 5D C4)"),
        Version => ("HDMI2-E2", "10.3.2, Table 10-6", "the HF-VSDB Version byte is 1"),
        ScdcDependent => ("HDMI2-E3", "10.3.2 (RR_Capable, LTE_340Mcsc_scramble)", "RR_Capable and LTE_340Mcsc_scramble are 0 when SCDC_Present is 0"),
        RateConsistency => ("HDMI2-E4", "10.3.2 (Max_TMDS_Character_Rate, Max_FRL_Rate), 6.1.1", "a non-zero Max_TMDS_Character_Rate needs SCDC_Present (scrambling control is SCDC, 6.1.3.1); Max_FRL_Rate 1 needs Max_TMDS_Character_Rate >= 60, 2 or more needs 120"),
        Table105 => ("HDMI2-E5", "7.1 (Deep Color 4:2:0 only above 590 MHz pixel clock, so above 340 Mcsc), 10.3.2; defined here", "the Deep Color 4:2:0 bits (DC_30bit_420, DC_36bit_420, DC_48bit_420) need a non-zero Max_TMDS_Character_Rate or Max_FRL_Rate"),
    }
}

/// A parsed HF-VSDB (the bytes after the tag / length byte, Table 10-6 byte 1..N).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HfVsdb {
    pub version: u8,
    /// Max_TMDS_Character_Rate in 5 MHz units (0: the sink does not support more than 340 Mcsc).
    pub max_tmds_char_rate: u8,
    pub scdc_present: bool,
    pub rr_capable: bool,
    pub lte_340_scramble: bool,
    pub ccbpci: bool,
    pub independent_view: bool,
    pub dual_view: bool,
    pub osd_disparity: bool,
    pub dc_48_420: bool,
    pub dc_36_420: bool,
    pub dc_30_420: bool,
    pub max_frl_rate: u8,
    pub fapa_start_location: bool,
    pub allm: bool,
    pub fva: bool,
    pub cnmvrr: bool,
    pub cinema_vrr: bool,
    pub mdelta: bool,
    pub vrrmin: u8,
    pub vrrmax: u16,
    pub dsc_1p2: bool,
    pub dsc_native_420: bool,
    pub dsc_all_bpp: bool,
    pub dsc_16bpc: bool,
    pub dsc_12bpc: bool,
    pub dsc_10bpc: bool,
    pub dsc_max_frl_rate: u8,
    pub dsc_max_slices: u8,
    pub dsc_total_chunk_kbytes: u8,
    /// Extra reserved bytes after byte 13 (must be zero, 10.3.2).
    pub tail: Vec<u8>,
    /// Override of the OUI bytes (tests).
    pub oui: Option<[u8; 3]>,
    /// Number of payload bytes to emit (default: the shortest length that carries every non-zero field, at least 7 as the minimum Length of 10.3.2 says).
    pub length: Option<usize>,
}

impl HfVsdb {
    /// An HF-VSDB with SCDC (version 1).
    pub fn scdc() -> HfVsdb {
        HfVsdb { version: 1, scdc_present: true, ..Default::default() }
    }

    fn bytes_full(&self) -> [u8; 13] {
        let b6 = u8::from(self.scdc_present) << 7
            | u8::from(self.rr_capable) << 6
            | u8::from(self.ccbpci) << 4
            | u8::from(self.lte_340_scramble) << 3
            | u8::from(self.independent_view) << 2
            | u8::from(self.dual_view) << 1
            | u8::from(self.osd_disparity);
        let b7 = (self.max_frl_rate & 0xF) << 4 | u8::from(self.dc_48_420) << 2 | u8::from(self.dc_36_420) << 1 | u8::from(self.dc_30_420);
        let b8 = u8::from(self.mdelta) << 5 | u8::from(self.cinema_vrr) << 4 | u8::from(self.cnmvrr) << 3 | u8::from(self.fva) << 2 | u8::from(self.allm) << 1 | u8::from(self.fapa_start_location);
        let b9 = ((self.vrrmax >> 8) as u8 & 3) << 6 | self.vrrmin & 0x3F;
        let b10 = self.vrrmax as u8;
        let b11 = u8::from(self.dsc_1p2) << 7
            | u8::from(self.dsc_native_420) << 6
            | u8::from(self.dsc_all_bpp) << 3
            | u8::from(self.dsc_16bpc) << 2
            | u8::from(self.dsc_12bpc) << 1
            | u8::from(self.dsc_10bpc);
        let b12 = (self.dsc_max_frl_rate & 0xF) << 4 | self.dsc_max_slices & 0xF;
        let b13 = self.dsc_total_chunk_kbytes & 0x3F;
        [self.version, self.max_tmds_char_rate, b6, b7, b8, b9, b10, b11, b12, b13, 0, 0, 0]
    }

    /// The block payload (bytes 1..=N of Table 10-6): OUI, Version, then as many field bytes as `length` asks for or the non-zero fields need (minimum 7 in all).
    pub fn payload(&self) -> Vec<u8> {
        let f = self.bytes_full();
        let need = f[..10].iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
        let n_fields = self.length.map_or(need.max(4), |l| l.saturating_sub(3));
        let mut p = self.oui.unwrap_or(OUI).to_vec();
        p.extend((0..n_fields).map(|i| f.get(i).copied().filter(|_| i < 10).unwrap_or(0)));
        p.extend(&self.tail);
        p
    }

    /// The data block with its tag / length byte.
    pub fn block(&self) -> Vec<u8> {
        let p = self.payload();
        let mut b = vec![3 << 5 | (p.len() as u8 & 0x1F)];
        b.extend(p);
        b
    }

    /// Parse a VSDB payload (bytes after the tag / length byte). `None` when the OUI is not the HDMI Forum's. Fields beyond the length are absent (0).
    pub fn parse(p: &[u8]) -> Option<HfVsdb> {
        if p.len() < 3 || p[..3] != OUI {
            return None;
        }
        let g = |i: usize| p.get(3 + i).copied().unwrap_or(0);
        let mut v = HfVsdb { version: g(0), max_tmds_char_rate: g(1), ..Default::default() };
        let b6 = g(2);
        v.scdc_present = b6 & 0x80 != 0;
        v.rr_capable = b6 & 0x40 != 0;
        v.ccbpci = b6 & 0x10 != 0;
        v.lte_340_scramble = b6 & 0x08 != 0;
        v.independent_view = b6 & 0x04 != 0;
        v.dual_view = b6 & 0x02 != 0;
        v.osd_disparity = b6 & 0x01 != 0;
        let b7 = g(3);
        v.max_frl_rate = b7 >> 4;
        v.dc_48_420 = b7 & 4 != 0;
        v.dc_36_420 = b7 & 2 != 0;
        v.dc_30_420 = b7 & 1 != 0;
        let b8 = g(4);
        v.mdelta = b8 & 0x20 != 0;
        v.cinema_vrr = b8 & 0x10 != 0;
        v.cnmvrr = b8 & 0x08 != 0;
        v.fva = b8 & 0x04 != 0;
        v.allm = b8 & 0x02 != 0;
        v.fapa_start_location = b8 & 1 != 0;
        v.vrrmin = g(5) & 0x3F;
        v.vrrmax = u16::from(g(5) >> 6) << 8 | u16::from(g(6));
        let b11 = g(7);
        v.dsc_1p2 = b11 & 0x80 != 0;
        v.dsc_native_420 = b11 & 0x40 != 0;
        v.dsc_all_bpp = b11 & 0x08 != 0;
        v.dsc_16bpc = b11 & 0x04 != 0;
        v.dsc_12bpc = b11 & 0x02 != 0;
        v.dsc_10bpc = b11 & 0x01 != 0;
        v.dsc_max_frl_rate = g(8) >> 4;
        v.dsc_max_slices = g(8) & 0xF;
        v.dsc_total_chunk_kbytes = g(9) & 0x3F;
        Some(v)
    }

    /// The highest TMDS character rate in Hz the sink declares (Max_TMDS_Character_Rate * 5 MHz), 0 when it declares none above 340 Mcsc.
    pub fn max_char_rate_hz(&self) -> u64 {
        u64::from(self.max_tmds_char_rate) * 5_000_000
    }
}

/// Find the HF-VSDB of a CEA extension block (the first data block with tag 3 and the HDMI Forum OUI): the payload and its declared length.
pub fn find(cea: &[u8]) -> Option<(HfVsdb, usize)> {
    data_blocks(cea).into_iter().filter(|(tag, _)| *tag == 3).find_map(|(_, p)| HfVsdb::parse(&p).map(|v| (v, p.len())))
}

/// Check the HF-VSDB of an E-EDID's first CEA extension. `rev` selects the rules that apply (all of these are 2.0 rules: nothing is checked for 1.4).
pub fn check(edid: &[u8], rev: Rev) -> Vec<Violation<HfRule>> {
    let mut v = Vec::new();
    if !rev.applies(Rev::V20) || edid.len() < 256 {
        return v;
    }
    let mut flag = |r: HfRule, m: String| {
        if enabled(r.id()) {
            v.push(Violation { rule: r, t: 0 as Ps, msg: m });
        }
    };
    for (tag, p) in data_blocks(&edid[128..256]) {
        if tag != 3 || p.len() < 3 || p[..3] != [0x03, 0x0C, 0x00] && p[..3] != OUI {
            continue;
        }
        let Some(h) = HfVsdb::parse(&p) else { continue };
        let n = p.len();
        if !(7..=31).contains(&n) {
            flag(HfRule::Framing, format!("length {n}"));
        }
        if h.version != 1 {
            flag(HfRule::Version, format!("version {}", h.version));
        }
        if !h.scdc_present && (h.rr_capable || h.lte_340_scramble) {
            flag(HfRule::ScdcDependent, "RR_Capable / LTE_340Mcsc_scramble without SCDC_Present".into());
        }
        let rate = h.max_tmds_char_rate;
        let bad_rate = (rate != 0 && !h.scdc_present) || (h.max_frl_rate == 1 && rate < 60) || (h.max_frl_rate >= 2 && rate != 120);
        if bad_rate {
            flag(HfRule::RateConsistency, format!("Max_TMDS_Character_Rate {rate}, Max_FRL_Rate {}", h.max_frl_rate));
        }
        if (h.dc_30_420 || h.dc_36_420 || h.dc_48_420) && rate == 0 && h.max_frl_rate == 0 {
            flag(HfRule::Table105, "Deep Color 4:2:0 without a rate above 340 Mcsc".into());
        }
    }
    v
}
