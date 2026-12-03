// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The keep alive rules of the checker (`UPD-K1 .. UPD-K5`): PPS Mode (USB PD R3.3 7.31.16, Table 7.10 tPPSRequest, tPPSTimeout) and EPR Mode (7.30.5, 7.30.6, 7.31.18,
//! tSinkEPRKeepAlive, tSourceEPRKeepAlive). The timers count from the last bit of the last GoodCRC on the link, either direction ("defined here": the specification restarts them on
//! the GoodCRC of any message that keeps the port in its Ready state).

use super::{Checker, Frame, Key, limu};
use crate::cc::{MS, Ps, US};
use crate::ev::Side;
use crate::msg::{Msg, ext};
use crate::rules::Rule;

/// The Extended_Control type of a message (`None`: not an Extended_Control message).
pub(super) fn ectl_type(m: &Msg) -> Option<u8> {
    (m.hdr.ext && m.hdr.mtype == ext::EXTENDED_CONTROL).then(|| m.bytes.first().copied().unwrap_or(0))
}

impl Checker {
    /// A GoodCRC ended at `t`: every keep alive timer restarts.
    pub(crate) fn ka_traffic(&mut self, t: Ps) {
        self.pe.last_gc = Some(t);
        let dut_src = self.pe.roles[Side::Dut.idx()].pr_src;
        if self.pe.pps_mode {
            if dut_src {
                self.expect(Key::PpsTimeout, t + (limu("tPPSTimeout_max_ms", 15_000) + limu("tSendHardReset_ms", 15)) * MS, MS, Rule::PpsTimeout, "no Hard Reset within tPPSTimeout of the last traffic in PPS Mode");
            } else {
                self.expect(Key::PpsReq, t + limu("tPPSRequest_ms", 10_000) * MS, MS, Rule::PpsKeepAlive, "no Request within tPPSRequest of the last traffic in PPS Mode");
            }
        }
        if self.pe.epr_mode {
            if dut_src {
                self.expect(Key::EprSrcKa, t + (limu("tSourceEPRKeepAlive_max_ms", 1000) + limu("tSendHardReset_ms", 15)) * MS, MS, Rule::EprSourceTimeout, "no Hard Reset within tSourceEPRKeepAlive of the last traffic in EPR Mode");
            } else {
                self.expect(Key::EprKa, t + limu("tSinkEPRKeepAlive_max_ms", 500) * MS, MS, Rule::EprKeepAlive, "no EPR_KeepAlive within tSinkEPRKeepAlive of the last traffic in EPR Mode");
            }
        }
    }

    /// The DUT starts a message: it keeps its own keep alive duty (a message of its own restarts the timers when it is acknowledged).
    pub(crate) fn ka_dut_msg(&mut self) {
        if !self.pe.roles[Side::Dut.idx()].pr_src {
            self.cancel(Key::PpsReq);
            self.cancel(Key::EprKa);
        }
    }

    /// The DUT (a Sink in PPS Mode) sends a Request: no later than tPPSRequest after the last traffic.
    pub(crate) fn ka_dut_request(&mut self, f: &Frame) {
        if !self.pe.pps_mode || self.pe.roles[Side::Dut.idx()].pr_src {
            return;
        }
        if let Some(l) = self.pe.last_gc {
            if f.start > l + limu("tPPSRequest_ms", 10_000) * MS {
                self.flag(Rule::PpsKeepAlive, f.start, format!("Request {} ms after the last traffic in PPS Mode", (f.start - l) / MS));
            }
        }
    }

    /// The DUT (a Sink in EPR Mode) sends EPR_KeepAlive: between tSinkEPRKeepAlive min and max after the last traffic.
    pub(crate) fn ka_dut_keep_alive(&mut self, f: &Frame) {
        if let Some(l) = self.pe.last_gc {
            let dt = f.start.saturating_sub(l);
            if dt < limu("tSinkEPRKeepAlive_min_ms", 250) * MS || dt > limu("tSinkEPRKeepAlive_max_ms", 500) * MS {
                self.flag(Rule::EprKeepAlive, f.start, format!("EPR_KeepAlive {} us after the last traffic", dt / US));
            }
        }
    }

    /// The DUT (a Source) sends Hard Reset signalling while a keep alive timer runs.
    pub(crate) fn ka_dut_hard_reset(&mut self, f: &Frame) {
        for key in [Key::PpsTimeout, Key::EprSrcKa] {
            if let Some(o) = self.resolve(key) {
                if f.start > o.due {
                    self.flag(o.rule, f.start, format!("Hard Reset {} us after the due time", (f.start - o.due) / US));
                }
            }
        }
    }
}
