// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Auto Low-Latency Mode (HDMI 2.1 section 10.11) and the HDMI Forum Vendor Specific InfoFrame that carries it (section 10.2, Tables 10-3 and 10-4): the HF-VSIF
//! builder / parser, the sink's low-latency state machine (Figure 10-18) and the checker of [`AllmRule`].

use super::rules::AllmRule;
use crate::hf_vsdb::{HfVsdb, OUI};
use crate::mutation::{enabled, lim};
use crate::packet::{Packet, ty};
use crate::rev::Rev;
use crate::{Ps, Violation};

/// One second in ps (10.11: "within 1 second").
pub const ONE_SECOND: Ps = 1_000_000_000_000;

/// The HF-VSIF fields the ALLM model uses (PB5 of Table 10-4; the 3D fields PB6.. are carried as `rest`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HfVsif {
    pub allm_mode: bool,
    pub ccbpc: u8,
    pub three_d_valid: bool,
    /// PB6..PB(Length): the 3D payload (all zero with `three_d_valid` clear).
    pub rest: Vec<u8>,
    pub version: u8,
    pub oui: [u8; 3],
    /// Reserved bits 3:2 of PB5.
    pub reserved: u8,
}

impl Default for HfVsif {
    fn default() -> HfVsif {
        HfVsif { allm_mode: false, ccbpc: 0, three_d_valid: false, rest: vec![], version: 1, oui: OUI, reserved: 0 }
    }
}

impl HfVsif {
    pub fn new(allm_mode: bool) -> HfVsif {
        HfVsif { allm_mode, ..Default::default() }
    }

    /// The InfoFrame data bytes PB1..: OUI, version, PB5, rest.
    pub fn data(&self) -> Vec<u8> {
        let mut d = vec![self.oui[0], self.oui[1], self.oui[2], self.version];
        d.push((self.ccbpc & 0xF) << 4 | (self.reserved & 3) << 2 | u8::from(self.allm_mode) << 1 | u8::from(self.three_d_valid));
        d.extend_from_slice(&self.rest);
        d
    }

    pub fn to_packet(&self) -> Packet {
        Packet::infoframe(ty::IF_VENDOR, 1, &self.data())
    }

    /// Parse a vendor InfoFrame packet whose OUI field is read as is (the checker judges it); `None` when it is not a vendor InfoFrame or too short for PB5.
    pub fn from_packet(p: &Packet) -> Option<HfVsif> {
        if p.hb[0] != ty::IF_VENDOR {
            return None;
        }
        let len = (p.hb[2] & 0x1F) as usize;
        if len < 5 {
            return None;
        }
        let b = p.body();
        Some(HfVsif {
            oui: [b[1], b[2], b[3]],
            version: b[4],
            ccbpc: b[5] >> 4,
            reserved: b[5] >> 2 & 3,
            allm_mode: b[5] & 2 != 0,
            three_d_valid: b[5] & 1 != 0,
            rest: b[6..=len.min(27)].to_vec(),
        })
    }
}

/// Is `p` an HF-VSIF (a vendor InfoFrame with the HDMI Forum OUI)?
pub fn is_hf_vsif(p: &Packet) -> bool {
    p.hb[0] == ty::IF_VENDOR && p.hb[2] & 0x1F >= 3 && p.body()[1..4] == OUI
}

/// The sink side of Figure 10-18: low latency = (ALLM_Mode OR user setting); the change shows `response` ps after the HF-VSIF (spec: should be within 1 s).
#[derive(Clone, Debug)]
pub struct AllmSink {
    pub allm_capable: bool,
    pub user_low_latency: bool,
    /// Reaction time to a change of ALLM_Mode (fault injection: more than a second).
    pub response: Ps,
    allm_mode: bool,
    pending: Option<(Ps, bool)>,
    ll: bool,
}

impl AllmSink {
    pub fn new(allm_capable: bool) -> AllmSink {
        AllmSink { allm_capable, user_low_latency: false, response: 100_000_000_000, allm_mode: false, pending: None, ll: false }
    }

    /// An HF-VSIF was received at `t`.
    pub fn hf_vsif(&mut self, t: Ps, v: &HfVsif) {
        if !self.allm_capable {
            return;
        }
        if v.allm_mode != self.allm_mode {
            self.allm_mode = v.allm_mode;
            self.pending = Some((t + self.response, self.allm_mode || self.user_low_latency));
        }
    }

    /// The HF-VSIF stopped being sent (or a hot plug): ALLM_Mode counts as cleared (10.11, persists "until ... HF-VSIF packets are no longer sent").
    pub fn hf_vsif_lost(&mut self, t: Ps) {
        self.hf_vsif(t, &HfVsif::new(false));
    }

    /// The user's menu selection changed at `t`.
    pub fn set_user(&mut self, t: Ps, on: bool) {
        self.user_low_latency = on;
        self.pending = Some((t, self.allm_mode || on));
    }

    /// The low-latency state at `t`.
    pub fn low_latency(&mut self, t: Ps) -> bool {
        if let Some((at, v)) = self.pending
            && t >= at
        {
            self.ll = v;
            self.pending = None;
        }
        self.ll
    }
}

/// The ALLM / HF-VSIF checker.
#[derive(Clone, Debug)]
pub struct AllmChecker {
    pub violations: Vec<Violation<AllmRule>>,
    rev: Rev,
    caps: HfVsdb,
    /// The ALLM_Mode value of the last HF-VSIF and when it last changed.
    mode: bool,
    change: Option<(Ps, bool)>,
    user: bool,
    t: Ps,
}

impl AllmChecker {
    pub fn new(rev: Rev, caps: &HfVsdb) -> AllmChecker {
        AllmChecker { violations: Vec::new(), rev, caps: caps.clone(), mode: false, change: None, user: false, t: 0 }
    }

    pub fn rules(&self) -> Vec<AllmRule> {
        let mut v: Vec<AllmRule> = self.violations.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    fn flag(&mut self, rule: AllmRule, msg: String) {
        if self.rev.applies(Rev::V21) && enabled(rule.id()) {
            self.violations.push(Violation { rule, t: self.t, msg });
        }
    }

    /// The user's own low-latency selection in the sink (the expected sink state is `ALLM_Mode OR user`).
    pub fn set_user(&mut self, on: bool) {
        self.user = on;
    }

    /// A vendor InfoFrame packet (any OUI) at `t`. Non-HF vendor InfoFrames (the 1.4 VSIF) are ignored.
    pub fn packet(&mut self, t: Ps, p: &Packet) {
        self.t = t;
        if !self.looks_hf(p) {
            return;
        }
        let (version, len, bytes) = p.infoframe_bytes();
        let sum = p.hb.iter().chain(bytes.iter()).fold(0u8, |a, x| a.wrapping_add(*x));
        if sum != 0 {
            self.flag(AllmRule::HfVsifChecksum, format!("byte sum {sum:#04x}"));
        }
        let Some(v) = HfVsif::from_packet(p) else {
            self.flag(AllmRule::HfVsifFormat, format!("Length {len} too short for PB5"));
            return;
        };
        let mut bad = Vec::new();
        if version != 1 {
            bad.push(format!("HB1 {version}"));
        }
        if v.oui != OUI {
            bad.push(format!("OUI {:02X?}", v.oui));
        }
        if v.version != 1 {
            bad.push(format!("PB4 {}", v.version));
        }
        if len as i64 > lim("V21.hfvsif_len.max", 27) {
            bad.push(format!("Length {len}"));
        }
        if v.reserved != 0 {
            bad.push("reserved PB5 bits".into());
        }
        if !v.three_d_valid && v.rest.iter().any(|b| *b != 0) {
            bad.push("PB6.. not zero with 3D_Valid clear".into());
        }
        if !bad.is_empty() {
            self.flag(AllmRule::HfVsifFormat, bad.join(", "));
        }
        if v.allm_mode && !self.caps.allm {
            self.flag(AllmRule::AllmCapability, "ALLM_Mode set, sink ALLM bit clear".into());
        }
        if v.allm_mode != self.mode {
            self.mode = v.allm_mode;
            self.change = Some((t, self.mode || self.user));
        }
    }

    /// A vendor InfoFrame is an HF-VSIF candidate when its OUI is the Forum's, or when the OUI bytes cannot be told from corruption of it (the first byte differs from the 1.4 OUI
    /// 03 0C 00): a corrupted Forum OUI is judged as an HF-VSIF format error, the 1.4 VSIF is not this checker's.
    fn looks_hf(&self, p: &Packet) -> bool {
        let b = p.body();
        p.hb[0] == ty::IF_VENDOR && (b[1..4] == OUI || b[1..4] != [0x03, 0x0C, 0x00] && b[1] != 0x03)
    }

    /// The sink's observed low-latency state at `t` (L4).
    pub fn sink_state(&mut self, t: Ps, low_latency: bool) {
        self.t = t;
        if let Some((tc, want)) = self.change {
            if low_latency == want {
                self.change = None;
            } else if t as i64 > tc as i64 + lim("V21.allm_response_ps.max", ONE_SECOND as i64) {
                self.change = None;
                self.flag(AllmRule::AllmSinkResponse, format!("low-latency mode still {low_latency} at {t} ps, change due since {tc} ps"));
            }
        }
    }
}
