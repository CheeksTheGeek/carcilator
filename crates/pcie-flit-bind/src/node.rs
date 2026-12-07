// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `pcie-flit` Flit Mode node as a node of the GPL `pcie-flit-phy` interface ([`pcie_flit_phy::node`]): [`Node`] implements `PortNode` and `TestNode`, [`Check`] implements
//! `FlitCheck`, [`codec`] reads the DLLPs the way `pcie-flit` encodes them. The GPL crate's flit port ([`pcie_flit_phy::port::NodePort`]), Retimer data path and scenarios
//! then run with the real model.

use pcie_flit::check::{Checker, CheckerConfig};
use pcie_flit::dlp::{Dllp, Dlp, DlpPayload, Flit, L0pCmd as FlitL0pCmd, l0p_width_lanes};
use pcie_flit::l0p::L0pEvent;
use pcie_flit::node::{FlitNode, NodeConfig, NodeEvent};
use pcie_flit::phy::PhyRx;
use pcie_flit::tlp::{Base, FmTlp};
use pcie_flit_phy::node::{DlpCodec, DlpInfo, FlitCheck, L0pCmd, L0pDllp, NodeOpts, PortNode, TestNode};

/// A `pcie-flit` Flit Mode node.
pub struct Node(pub FlitNode);

/// The DLP codec of `pcie-flit`.
pub fn codec() -> DlpCodec {
    fn decode(b: &[u8; 6]) -> DlpInfo {
        let d = Dlp::from_bytes(b);
        let l0p = match d.dlp_payload() {
            DlpPayload::Dllp(Dllp::L0p { cmd, resp, width, .. }) => {
                let cmd = match cmd {
                    FlitL0pCmd::Request => L0pCmd::Request,
                    FlitL0pCmd::Ack => L0pCmd::Ack,
                    FlitL0pCmd::Nak => L0pCmd::Nak,
                };
                Some(L0pDllp { cmd, resp, width })
            }
            _ => None,
        };
        DlpInfo { explicit: d.is_explicit(), seq: d.seq, ack: d.replay == pcie_flit::dlp::ReplayCmd::Ack, l0p }
    }
    DlpCodec { decode, width_lanes: l0p_width_lanes }
}

impl PortNode for Node {
    fn start(&mut self) {
        self.0.dll.enter_idle_handshake();
    }

    fn tx_flit(&mut self) -> [u8; 242] {
        self.0.tx_flit()
    }

    fn rx_flit(&mut self, body: &[u8; 242], valid: bool) {
        self.0.rx_flit(&PhyRx { body: *body, valid });
    }

    fn ltssm_l0(&mut self) {
        self.0.ltssm_l0();
    }

    fn l0p_width_since(&self, seen: usize) -> (usize, Option<(u8, bool)>) {
        let mut found = None;
        for e in self.0.events.iter().skip(seen) {
            if let NodeEvent::L0p(L0pEvent::WidthChange { to, .. }) = e {
                found = Some((*to, !self.0.l0p.last_resize_by_remote()));
            }
        }
        (self.0.events.len(), found)
    }

    fn recovery(&mut self) {
        self.0.l0p.recovery();
    }
}

/// The rule checker of `pcie-flit` on the flits of both directions.
pub struct Check(Checker);

impl FlitCheck for Check {
    fn new(link_latency_ns: u64) -> Self {
        Check(Checker::new(CheckerConfig { link_latency_ns, ..Default::default() }))
    }

    fn flit(&mut self, dir: u8, t_ps: u64, body: &[u8; 242]) {
        self.0.flit(dir.into(), t_ps, &Flit::from_body(body));
    }

    fn violations(&self) -> Vec<String> {
        self.0.violations.iter().map(|v| format!("{} at {} ns: {}", v.rule.id(), v.at_ns, v.detail)).collect()
    }
}

impl TestNode for Node {
    type Check = Check;

    fn create(name: &str, opts: NodeOpts) -> Self {
        let mut cfg = NodeConfig::default();
        if opts.selective_nak {
            cfg.dll.selective_nak = true;
        }
        Node(FlitNode::new(name, cfg))
    }

    fn codec() -> DlpCodec {
        codec()
    }

    fn active(&self) -> bool {
        self.0.active()
    }

    fn phase_dbg(&self) -> String {
        format!("{:?}", self.0.phase())
    }

    fn submit_write(&mut self, requester: u16, tag: u16, addr: u64, payload: &[u8]) {
        self.0.submit(0, FmTlp::mem_write(requester, tag, addr, payload, 0xf, 0xf));
    }

    fn rx_tags(&self) -> Vec<u16> {
        self.0.rx.iter().filter_map(|r| if let Base::Mem { tag, .. } = r.tlp.base { Some(tag) } else { None }).collect()
    }

    fn rx_len(&self) -> usize {
        self.0.rx.len()
    }

    fn l0p_setup(&mut self, max_lanes: u8, lanes: u8, downstream: bool) {
        self.0.l0p.max_width = max_lanes;
        self.0.l0p.width = lanes;
        self.0.l0p.downstream = downstream;
    }

    fn l0p_setup_downstream(&mut self) {
        self.0.l0p.downstream = true;
    }

    fn l0p_lanes(&self) -> u8 {
        self.0.l0p.width
    }

    fn l0p_request(&mut self, lanes: u8) -> Result<(), String> {
        self.0.l0p.request(lanes, false).map_err(|e| format!("{e:?}"))
    }

    fn l0p_log_non_width(&self) -> usize {
        self.0.l0p.log.iter().filter(|e| !matches!(e, L0pEvent::WidthChange { .. })).count()
    }

    fn bad_events(&self) -> usize {
        self.0.events.iter().filter(|e| matches!(e, NodeEvent::Dll(_) | NodeEvent::Malformed(_))).count()
    }

    fn event_summary(&self) -> String {
        let mut m = std::collections::BTreeMap::new();
        for e in &self.0.events {
            *m.entry(format!("{e:?}").chars().take(40).collect::<String>()).or_insert(0) += 1;
        }
        format!("{m:?}")
    }

    fn replays(&self) -> u64 {
        self.0.dll.stats.replays_standard + self.0.dll.stats.replays_selective
    }
}
