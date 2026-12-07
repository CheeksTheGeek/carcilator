// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Flit Mode Port: Transaction Layer queues + flow control + Data Link Layer + DLCMSM bring-up, above a [`crate::phy::FlitPhy`].
//! [`FlitNode::tx_flit`] produces the next 242-byte flit body, [`FlitNode::rx_flit`] consumes one; [`crate::link::Link`] wires two
//! nodes through an identity PHY.
//!
//! Bring-up follows the specification: IDLE Flit Handshake Phase, Sequence Number Handshake Phase (DL_Feature exchange and FC_INIT
//! run here, 4.2.3.4.2.1.2), Normal Flit Exchange Phase; DL_Inactive -> DL_Feature -> DL_Init -> DL_Active (3.2.1).

use std::collections::VecDeque;

use crate::dll::{Dll, DllConfig, DllEvent, Phase};
use crate::dlp::{Dllp, DlpPayload, FcClass, FcKind, FlitStatus};
use crate::fc::{Adv, Charge, FcRx, FcTx, VcAdv, credits_of};
use crate::l0p::{L0pEngine, L0pEvent};
use crate::nego::{DlInputs, DlState, Dlcmsm, FcInit, FcInitState, FeatureExchange, feature};
use crate::phy::PhyRx;
use crate::stream::{TlpDeframer, TlpPacker};
use crate::tlp::{FmTlp, LocalPrefix, TlpError};

/// A typical endpoint advertisement: finite shared / dedicated Posted and Non-Posted credits, infinite Completion credits
/// (Table 3-2 rows 3 / 9; an Endpoint advertises infinite Completion credits, Table 2-46).
pub fn typical_adv() -> VcAdv {
    let c = |v| Adv::Credits { scale: 1, value: v };
    VcAdv { ded: [(c(2), c(16)), (c(2), c(4)), (Adv::Infinite, Adv::Infinite)], shared: [(c(48), c(512)), (c(32), c(64)), (Adv::Infinite, Adv::Infinite)] }
}

/// Configuration of a node.
#[derive(Clone, Debug)]
pub struct NodeConfig {
    /// DLL configuration.
    pub dll: DllConfig,
    /// Credits advertised per enabled VC.
    pub adv: VcAdv,
    /// Data Link Feature Supported to advertise (Scaled FC must be Set in Flit Mode, Table 3-1).
    pub features: u32,
    /// Release receive credits as soon as a TLP is delivered (a Transaction Layer that never stalls).
    pub auto_release: bool,
    /// Flit times between refresh UpdateFC DLLPs ("at least one Update_FC DLLP per VC every 10 us", 4.2.3.4.2); defined here.
    pub update_fc_refresh_flits: u32,
    /// Flit times between repeats of a bring-up DLLP (Feature, InitFC): the specification requires <= 34 us; defined here.
    pub init_repeat_flits: u32,
    /// Maximum TLPs queued in the packer at a time.
    pub packer_depth: usize,
    /// Duration of one flit in ns (256 B over x16 at 64 GT/s is 2 ns); drives the L0p timers. Defined here.
    pub flit_ns: u64,
}

impl Default for NodeConfig {
    fn default() -> Self {
        NodeConfig {
            dll: DllConfig::default(),
            adv: typical_adv(),
            features: feature::SCALED_FC | feature::IMMEDIATE_READINESS,
            auto_release: true,
            update_fc_refresh_flits: 200,
            init_repeat_flits: 4,
            packer_depth: 24,
            flit_ns: 2,
        }
    }
}

/// A received TLP as handed to the application.
#[derive(Clone, Debug)]
pub struct RxTlp {
    /// The TLP (for a nullified TLP: as received, ignored by the application).
    pub tlp: FmTlp,
    /// The Flit_Status said the TLP was nullified (credits are released, the TLP is ignored).
    pub nullified: bool,
    /// The Flit_Status said the TLP was poisoned.
    pub poisoned: bool,
}

/// A violation seen by the node's receive path (also fed to the checker).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeEvent {
    /// A DLL event.
    Dll(DllEvent),
    /// A TLP failed to decode (Malformed TLP).
    Malformed(TlpError),
    /// Receiver overflow / VC not enabled.
    Fc(crate::fc::FcError),
    /// L0p event.
    L0p(L0pEvent),
}

/// A Flit Mode Port.
pub struct FlitNode {
    /// Name for traces.
    pub name: String,
    /// Configuration.
    pub cfg: NodeConfig,
    /// Data Link Layer.
    pub dll: Dll,
    /// Packer of the transmit TLP stream.
    pub packer: TlpPacker,
    deframer: TlpDeframer,
    /// DLCMSM.
    pub dlcmsm: Dlcmsm,
    /// Feature exchange.
    pub feature: FeatureExchange,
    /// FC init state per VC.
    pub fc_init: [Option<FcInit>; 8],
    /// Transmit credits.
    pub fc_tx: FcTx,
    /// Receive credits.
    pub fc_rx: FcRx,
    /// L0p engine.
    pub l0p: L0pEngine,
    /// TLPs waiting for credits / the DLL (application side).
    pub app_tx: VecDeque<(usize, FmTlp)>,
    /// TLPs received.
    pub rx: Vec<RxTlp>,
    /// Pending Flit_Status for the next new payload flit (test hook for nullified / poisoned TLPs).
    pub next_status: FlitStatus,
    /// DLLPs other than FC / feature to send (PM, vendor, L0p).
    pub dllp_out: VecDeque<Dllp>,
    /// DLLPs received that the node does not interpret (PM, vendor): kept for the application.
    pub dllp_in: Vec<Dllp>,
    /// Event log.
    pub events: Vec<NodeEvent>,
    inputs: DlInputs,
    rx_charges: VecDeque<Charge>,
    tick: u64,
    last_init_tx: u64,
    last_refresh: u64,
    refresh_cursor: usize,
    /// Number of flits this node has sent / received.
    pub tx_count: u64,
    /// Flits received.
    pub rx_count: u64,
    enabled_vcs: Vec<usize>,
    /// Every flit body sent (kept when `trace` is true).
    pub trace: bool,
    /// The recorded transmit flits.
    pub tx_trace: Vec<crate::dlp::Flit>,
    /// The recorded receive flits (valid ones decoded).
    pub rx_trace: Vec<Option<crate::dlp::Flit>>,
}

impl FlitNode {
    /// New node, DL_Inactive, VC0 enabled for FC initialisation.
    pub fn new(name: &str, cfg: NodeConfig) -> FlitNode {
        let mut n = FlitNode {
            name: name.to_string(),
            dll: Dll::new(cfg.dll.clone()),
            packer: TlpPacker::new(),
            deframer: TlpDeframer::new(),
            dlcmsm: Dlcmsm::new(),
            feature: FeatureExchange::new(cfg.features),
            fc_init: Default::default(),
            fc_tx: FcTx::new(),
            fc_rx: FcRx::new(),
            l0p: L0pEngine::new(16, 16),
            app_tx: VecDeque::new(),
            rx: Vec::new(),
            next_status: FlitStatus::None,
            dllp_out: VecDeque::new(),
            dllp_in: Vec::new(),
            events: Vec::new(),
            inputs: DlInputs { feature_supported: true, feature_enabled: true, ..DlInputs::default() },
            rx_charges: VecDeque::new(),
            tick: 0,
            last_init_tx: 0,
            last_refresh: 0,
            refresh_cursor: 0,
            tx_count: 0,
            rx_count: 0,
            enabled_vcs: vec![0],
            trace: false,
            tx_trace: Vec::new(),
            rx_trace: Vec::new(),
            cfg,
        };
        n.fc_init[0] = Some(FcInit::new(0, n.cfg.adv));
        n.fc_rx.enable_vc(0, n.cfg.adv);
        n
    }

    /// Enable another VC (software sets the VC Enable bit): it runs FC_INIT on its own while TLPs flow on the others.
    pub fn enable_vc(&mut self, vc: usize) {
        if !self.enabled_vcs.contains(&vc) {
            self.enabled_vcs.push(vc);
            self.fc_init[vc] = Some(FcInit::new(vc as u8, self.cfg.adv));
            self.fc_rx.enable_vc(vc, self.cfg.adv);
        }
    }

    /// The LTSSM entered L0 (Physical LinkUp = 1): the DLL moves to the Sequence Number Handshake Phase.
    pub fn ltssm_l0(&mut self) {
        self.inputs.phys_link_up = true;
        self.dll.ltssm_l0();
    }

    /// DL_Inactive / link down: reset everything but the configuration.
    pub fn link_down(&mut self) {
        self.inputs.phys_link_up = false;
        self.dll.reset_inactive();
        self.dll.enter_idle_handshake();
        self.packer = TlpPacker::new();
        self.deframer = TlpDeframer::new();
        self.dlcmsm = Dlcmsm::new();
        self.feature = FeatureExchange::new(self.cfg.features);
        self.fc_tx = FcTx::new();
        self.fc_rx = FcRx::new();
        self.fc_init = Default::default();
        for &vc in &self.enabled_vcs {
            self.fc_init[vc] = Some(FcInit::new(vc as u8, self.cfg.adv));
            self.fc_rx.enable_vc(vc, self.cfg.adv);
        }
        self.inputs.feature_done = false;
        self.inputs.fc_init_done = false;
    }

    /// True in DL_Active.
    pub fn active(&self) -> bool {
        self.dlcmsm.state == DlState::Active
    }

    /// Queue a TLP for transmission on `vc`; it leaves when credits and the DLL allow.
    pub fn submit(&mut self, vc: usize, tlp: FmTlp) {
        self.app_tx.push_back((vc, tlp));
    }

    /// Release the receive credits of every TLP delivered so far (for `auto_release = false`).
    pub fn release_all(&mut self) {
        while let Some(c) = self.rx_charges.pop_front() {
            self.fc_rx.release(c);
        }
    }

    fn step_dlcmsm(&mut self) {
        // DL_Feature completes when the exchange is done; DL_Init completes when VC0 left FC_INIT2.
        self.inputs.feature_done = self.feature.done();
        self.inputs.fc_init_done = self.fc_init[0].as_ref().is_some_and(|f| f.state == FcInitState::Done);
        let before = self.dlcmsm.state;
        self.dlcmsm.step(&self.inputs);
        self.dlcmsm.in_fc_init2 = self.fc_init[0].as_ref().is_some_and(|f| f.state != FcInitState::Init1);
        if before != self.dlcmsm.state && self.dlcmsm.state == DlState::Active {
            // FC_INIT of VC0 done: the transmit credits are the partner's advertisement
            self.setup_tx_credits(0);
        }
        for vc in 1..8 {
            if self.fc_init[vc].as_ref().is_some_and(|f| f.state == FcInitState::Done) && !self.fc_tx.ready(vc) {
                self.setup_tx_credits(vc);
            }
        }
    }

    fn setup_tx_credits(&mut self, vc: usize) {
        if let Some(adv) = self.fc_init[vc].as_ref().and_then(|f| f.remote_adv()) {
            self.fc_tx.init_vc(vc, &adv);
        }
    }

    fn pick_dllp(&mut self) -> Option<DlpPayload> {
        let state = self.dlcmsm.state;
        let due_init = self.tick >= self.last_init_tx + self.cfg.init_repeat_flits as u64;
        // bring-up DLLPs
        if due_init || state == DlState::Inactive {
            match state {
                DlState::Feature => {
                    self.last_init_tx = self.tick;
                    return Some(DlpPayload::Dllp(self.feature.tx_dllp()));
                }
                DlState::Init => {
                    if let Some(f) = self.fc_init[0].as_mut()
                        && let Some(d) = f.next_dllp()
                    {
                        self.last_init_tx = self.tick;
                        return Some(DlpPayload::Dllp(d));
                    }
                }
                _ => {}
            }
        }
        if state == DlState::Active {
            // other VCs initialising
            if due_init {
                for vc in 1..8 {
                    if let Some(f) = self.fc_init[vc].as_mut()
                        && let Some(d) = f.next_dllp()
                    {
                        self.last_init_tx = self.tick;
                        return Some(DlpPayload::Dllp(d));
                    }
                }
            }
            if let Some(p) = self.fc_rx.poll_update() {
                return Some(p);
            }
            if let Some(d) = self.dllp_out.pop_front() {
                return Some(DlpPayload::Dllp(d));
            }
            if let Some(d) = self.l0p.poll_tx() {
                return Some(DlpPayload::Dllp(d));
            }
            // periodic UpdateFC refresh per VC
            if self.tick >= self.last_refresh + self.cfg.update_fc_refresh_flits as u64 {
                for _ in 0..(8 * 6) {
                    let k = self.refresh_cursor;
                    self.refresh_cursor = (self.refresh_cursor + 1) % (8 * 6);
                    let (vc, c, s) = (k / 6, (k % 6) % 3, (k % 6) >= 3);
                    if let Some(d) = self.fc_rx.update_dllp(vc, FcClass::from_idx(c), s) {
                        if k % 6 == 5 {
                            self.last_refresh = self.tick;
                        }
                        return Some(DlpPayload::Dllp(d));
                    }
                }
                self.last_refresh = self.tick;
            }
        }
        None
    }

    /// Move TLPs from the application queue into the packer when credits and the DLL allow.
    fn feed_packer(&mut self) {
        if !self.active() || !self.dll.accepts_tlps() {
            return;
        }
        while self.packer.queued() < self.cfg.packer_depth {
            let Some((vc, t)) = self.app_tx.front() else { break };
            let vc = *vc;
            let credit = credits_of(t);
            let dedicated = match credit {
                None => false,
                Some((class, h, d)) => match self.fc_tx.gate(vc, class, h, d) {
                    Some(ded) => {
                        self.fc_tx.consume(vc, class, h, d, ded);
                        ded
                    }
                    None => break,
                },
            };
            let (_, mut t) = self.app_tx.pop_front().expect("front exists");
            if dedicated {
                t.prefixes.retain(|p| !matches!(p, LocalPrefix::FlitMode { .. }));
                t.prefixes.insert(0, LocalPrefix::FlitMode { dedicated: true });
            }
            if self.packer.push(&t).is_err() {
                break;
            }
        }
    }

    /// Produce the next flit body (242 bytes).
    pub fn tx_flit(&mut self) -> [u8; 242] {
        self.tick += 1;
        for e in self.l0p.advance(self.tick * self.cfg.flit_ns) {
            self.events.push(NodeEvent::L0p(e));
        }
        self.step_dlcmsm();
        self.feed_packer();
        let dllp = self.pick_dllp();
        let status = std::mem::replace(&mut self.next_status, FlitStatus::None);
        let f = self.dll.next_tx(&mut self.packer, dllp, status);
        self.collect_dll_events();
        self.tx_count += 1;
        if self.trace {
            self.tx_trace.push(f.clone());
        }
        f.to_body()
    }

    fn collect_dll_events(&mut self) {
        for e in self.dll.take_events() {
            self.events.push(NodeEvent::Dll(e));
        }
    }

    /// Consume one received flit.
    pub fn rx_flit(&mut self, rx: &PhyRx) {
        self.rx_count += 1;
        let out = self.dll.rx(rx.valid, &rx.body);
        self.collect_dll_events();
        if self.trace {
            self.rx_trace.push(if rx.valid { Some(crate::dlp::Flit::from_body(&rx.body)) } else { None });
        }
        if let Some(p) = out.dllp {
            self.on_dlp_payload(p);
        }
        for d in out.deliver {
            let scan = self.deframer.push_flit(&d.tl);
            let n = scan.tlps.len();
            for (i, t) in scan.tlps.into_iter().enumerate() {
                match t {
                    Err(e) => self.events.push(NodeEvent::Malformed(e)),
                    Ok(t) => {
                        // Flit_Status applies to the last TLP ending in the flit
                        let last = i + 1 == n;
                        let nullified = last && d.status == FlitStatus::Nullified;
                        let poisoned = last && d.status == FlitStatus::Poisoned;
                        self.on_tlp(t, nullified, poisoned);
                    }
                }
            }
        }
        self.step_dlcmsm();
    }

    fn on_tlp(&mut self, t: FmTlp, nullified: bool, poisoned: bool) {
        // flow control accounting
        if let Some((class, h, d)) = credits_of(&t) {
            let vc = 0; // TC -> VC mapping: a single VC in the model unless the TC map says otherwise (defined here: VC = 0)
            if let Some(f) = self.fc_init[vc].as_mut() {
                f.on_dllp(None, true);
            }
            match self.fc_rx.on_tlp(vc, class, h, d, t.uses_dedicated_credits()) {
                Ok(c) => {
                    if self.cfg.auto_release {
                        self.fc_rx.release(c);
                    } else {
                        self.rx_charges.push_back(c);
                    }
                }
                Err(e) => self.events.push(NodeEvent::Fc(e)),
            }
        }
        if t.typ != 0 {
            self.rx.push(RxTlp { tlp: t, nullified, poisoned });
        }
    }

    fn on_dlp_payload(&mut self, p: DlpPayload) {
        match p {
            DlpPayload::OptUpdateFc(u) => {
                self.fc_tx.on_opt_update(&u);
                if let Some(f) = self.fc_init[u.vc as usize].as_mut() {
                    f.on_dllp(None, true);
                }
            }
            DlpPayload::FlitMarker(_) => {}
            DlpPayload::Dllp(d) => self.on_dllp(d),
        }
    }

    fn on_dllp(&mut self, d: Dllp) {
        match d {
            Dllp::Feature { .. } => {
                if self.dlcmsm.state == DlState::Feature || self.dlcmsm.state == DlState::Inactive {
                    self.feature.on_dllp(&d);
                }
            }
            Dllp::Fc { kind, class, shared, vc, f } => {
                let v = vc as usize;
                match kind {
                    FcKind::Init1 | FcKind::Init2 => {
                        if kind == FcKind::Init1 && self.dlcmsm.state == DlState::Feature {
                            self.feature.on_dllp(&d);
                        }
                        if let Some(fi) = self.fc_init[v].as_mut() {
                            fi.on_dllp(Some(&d), false);
                        }
                    }
                    FcKind::Update => {
                        if let Some(fi) = self.fc_init[v].as_mut() {
                            fi.on_dllp(Some(&d), false);
                        }
                        self.fc_tx.on_update(v, class, shared, &f);
                    }
                }
            }
            Dllp::L0p { .. } => {
                if let Some(ev) = self.l0p.on_dllp(&d) {
                    self.events.push(NodeEvent::L0p(ev));
                }
            }
            Dllp::Nop2 | Dllp::Nop(_) | Dllp::LinkMgmtIgnored | Dllp::Unknown(_) => {}
            other => self.dllp_in.push(other),
        }
    }

    /// DLL phase (for tests).
    pub fn phase(&self) -> Phase {
        self.dll.tx_phase
    }
}
