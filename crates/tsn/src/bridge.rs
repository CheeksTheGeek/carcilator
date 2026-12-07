// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A TSN Bridge Port: ingress per-stream filtering and policing ([`crate::psfp`]), the priority that selects the queue (the IPV of a stream gate when it is not null, 8.6.6), the
//! Traffic Class Table, and the transmitting side ([`crate::port::PortChecker`]: gates, guard band, strict priority, credit-based shaper). [`BridgePort`] runs a frame from reception to
//! its queue and checks what the design under test did at each step, and [`BridgeCfg::check`] runs every configuration rule of the family on one configuration (`TSN-BR*`).

use crate::port::{PortCfg, PortChecker};
use crate::psfp::{Decision, Psfp, PsfpChecker};
use crate::rules::{BridgeRule, CbsRule, GclRule, Log, VlanRule};
use crate::vlan;
use periph::Ps;

/// The configuration of a Bridge Port that the configuration rules judge.
#[derive(Clone, Debug)]
pub struct BridgeCfg {
    pub port: PortCfg,
    pub num_classes: usize,
    /// None: the recommended Table 8-5; Some(true / false): Table 34-1 (SR classes A and B) / Table 34-2 (B only)
    pub fqtss: Option<bool>,
}

/// The rule ids found by the configuration rules (gate control list, credit-based shaper, Traffic Class Table).
#[derive(Default, Debug)]
pub struct CfgReport {
    pub gcl: Log<GclRule>,
    pub cbs: Log<CbsRule>,
    pub vlan: Log<VlanRule>,
}

impl CfgReport {
    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.gcl.ids();
        v.extend(self.cbs.ids());
        v.extend(self.vlan.ids());
        v.sort_unstable();
        v
    }
}

impl BridgeCfg {
    pub fn check(&self, caps: &crate::gcl::GclCaps) -> CfgReport {
        let mut r = CfgReport::default();
        self.port.cbs.check(&mut r.cbs);
        if let Some(l) = self.port.gates.oper_list_at(Ps::MAX / 2) {
            l.check(caps, &mut r.gcl);
            for tc in 0..8 {
                if self.port.cbs.idle[tc].is_some() {
                    self.port.cbs.check_gated(tc, l.cycle, l.open_time(tc), &mut r.cbs);
                }
            }
        }
        let map = self.port.prio_to_tc;
        vlan::check_tc_table(self.num_classes, self.fqtss, &|p| map[p as usize], &mut r.vlan);
        r
    }
}

pub struct BridgePort {
    pub ingress: PsfpChecker,
    pub egress: PortChecker,
    pub log: Log<BridgeRule>,
}

impl BridgePort {
    pub fn new(psfp: Psfp, port: PortCfg) -> BridgePort {
        BridgePort { ingress: PsfpChecker::new(psfp), egress: PortChecker::new(port), log: Log::default() }
    }

    /// A frame of stream `handle`, priority `prio`, `sdu` octets of SDU and `len` octets DA .. FCS (frame id `id`) is received at `t`. `dut` is what the design did: its
    /// ingress decision, the traffic class of the queue it put the frame in (None: discarded) and the priority the frame will be transmitted with.
    pub fn receive(&mut self, t: Ps, id: u32, handle: u32, prio: u8, sdu: u32, len: u32, dut: Decision, dut_queue: Option<usize>, dut_tx_prio: u8) {
        self.ingress.frame(t, handle, prio, sdu, len, false, dut);
        if let Decision::Pass { ipv, .. } = dut {
            // 8.6.6 c) .. e): the priority that selects the class is the IPV when it is not null, else the frame's priority
            let eff = ipv.unwrap_or(prio);
            let want = self.egress.cfg.prio_to_tc[usize::from(eff & 7)] as usize;
            if dut_queue != Some(want) {
                self.log.report(BridgeRule::Queue, t, format!("frame {id}: priority {prio} IPV {ipv:?} belongs in class {want}, the design queued it in {dut_queue:?}"));
            }
            if dut_tx_prio != prio {
                self.log.report(BridgeRule::KeepsPriority, t, format!("frame {id}: the IPV only selects the queue, the frame keeps priority {prio} but is transmitted with {dut_tx_prio}"));
            }
            if let Some(q) = dut_queue {
                self.egress.enq(t, id, (0..8u8).find(|&p| self.egress.cfg.prio_to_tc[p as usize] as usize == q).unwrap_or(0), len);
            }
        }
    }
}
