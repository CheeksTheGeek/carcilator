// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DSC transport signalling as far as DP2 defines it (no codec, no PPS content: the PPS bytes are the DSC standard's): the DSC capability registers 00060h..0006Fh of the
//! receiver capability field (`caps_regs`), DSC_ENABLE (00160h bit 0), and the AUX level rules DP-Q4 (DSC is enabled only for a DPRX that reports DSC_SUPPORT and only with FEC_READY
//! set: "FEC shall be used for transporting DSC bitstreams", 3.5.1.5) and DP-Q5 (the capability values of a DSC-capable DPRX). The PPS SDP is `sdps::pps`, its per-frame
//! schedule `sdps::check_frame`.

use crate::aux::{Rep, Req};
use crate::rules::Rule;

pub const DSC_SUPPORT: u32 = 0x60;
pub const DSC_ENABLE: u32 = 0x160;

/// The DSC capability registers 00060h..0006Fh of a DSC-capable DPRX (DP2 Table 2-183): DSC support, algorithm revision 1.2, a 1 KB rate buffer block (value 0x7f blocks), 1 / 2 / 4 slices,
/// 8 bit line buffer, block prediction, RGB + YCbCr 4:4:4, 8 / 10 bpc, throughput mode 0 value 8, maximum slice width 8 (2560 pixels).
pub fn caps_regs(rgb: bool) -> [u8; 16] {
    let mut r = [0u8; 16];
    r[0] = 0x01;
    r[1] = 0x21;
    r[3] = 0x7f;
    r[4] = 0x0b;
    r[5] = 0x08;
    r[6] = 0x01;
    r[9] = if rgb { 0x03 } else { 0x02 };
    r[10] = 0x06;
    r[11] = 0x08;
    r[12] = 0x08;
    r
}

#[derive(Default)]
pub struct DscChk {
    pub viol: Vec<(Rule, String)>,
    supported: Option<bool>,
    fec_ready: bool,
    /// DSC_ENABLE (00160h bit 0) as last written.
    pub enabled: bool,
}

impl DscChk {
    pub fn txn(&mut self, req: &Req, rep: &Rep) {
        if !req.is_native() {
            return;
        }
        if req.is_read() && rep.native == 0 {
            self.read(req.addr, &rep.data);
        } else if req.is_write() && rep.native == 0 {
            for (i, &b) in req.data.iter().enumerate() {
                match req.addr + i as u32 {
                    0x120 => self.fec_ready = b & 1 != 0,
                    DSC_ENABLE => {
                        self.enabled = b & 1 != 0;
                        if b & 1 == 0 {
                            continue;
                        }
                        if self.supported == Some(false) {
                            self.viol.push((Rule::DscEnable, "DSC_ENABLE set for a DPRX without DSC_SUPPORT".into()));
                        } else if !self.fec_ready {
                            self.viol.push((Rule::DscEnable, "DSC_ENABLE set while FEC_READY is 0 (FEC is mandatory for DSC)".into()));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn read(&mut self, addr: u32, d: &[u8]) {
        let at = |a: u32| d.get(a.wrapping_sub(addr) as usize).copied();
        if let Some(s) = at(DSC_SUPPORT) {
            self.supported = Some(s & 1 != 0);
            if s & 0xf0 != 0 {
                self.viol.push((Rule::DscCaps, format!("DSC SUPPORT reserved bits {s:02x}")));
            }
            if s & 1 != 0 {
                if at(0x69).is_some_and(|b| b & 1 == 0) {
                    self.viol.push((Rule::DscCaps, "a DSC DPRX must support RGB (00069h bit 0)".into()));
                }
                if at(0x6a).is_some_and(|b| b & 2 == 0 || b & 0xf1 != 0) {
                    self.viol.push((Rule::DscCaps, "a DSC DPRX must support 8 bpc and has reserved bits clear (0006Ah)".into()));
                }
                if at(0x61).is_some_and(|b| b & 0xf != 1) {
                    self.viol.push((Rule::DscCaps, "DSC Version Major must be 1 (00061h)".into()));
                }
                if at(0x65).is_some_and(|b| b & 0xf0 != 0 || (b & 0xf) > 8) {
                    self.viol.push((Rule::DscCaps, "undefined Line Buffer Bit Depth (00065h)".into()));
                }
            }
        }
    }
}
