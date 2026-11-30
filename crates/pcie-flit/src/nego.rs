// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Flit Mode negotiation and Data Link layer bring-up: Flit_Mode_Enabled (4.2.7.1.1 / 4.2.7.3.2: both ends advertise the Flit Mode
//! Supported bit, Symbol 4 bit 0 of TS1/TS2, pp.468-469), the Data Link Control and Management State Machine (3.2.1,
//! pp.265-268), Data Link Feature exchange (3.3, Table 3-1, pp.268-270) and the per-VC Flow Control initialisation protocol (3.4.1,
//! pp.270-274, Table 3-2) with six InitFC DLLPs in Flit Mode.

use crate::dlp::{Dllp, FcClass, FcFields, FcKind};
use crate::fc::{Adv, VcAdv};

/// Flit_Mode_Enabled (the LTSSM variable): set when this component transmitted the Flit Mode Supported bit in its TS1 / TS2 (which
/// requires Flit Mode Supported = 1 and Flit Mode Disable = 0) and received it set in the eight consecutive TS2s that caused
/// the Polling.Configuration -> Configuration transition, with LinkUp = 0.
pub fn flit_mode_enabled(local_supported: bool, local_disable: bool, remote_ts2_flit_bit: bool, link_up: bool) -> bool {
    local_supported && !local_disable && remote_ts2_flit_bit && !link_up
}

/// Data Link Feature Supported bits (Table 3-1).
pub mod feature {
    /// Scaled Flow Control (bit 0): must be Set if Flit Mode is enabled and for Ports that support 16.0 GT/s or higher.
    pub const SCALED_FC: u32 = 1 << 0;
    /// Immediate Readiness (bit 1).
    pub const IMMEDIATE_READINESS: u32 = 1 << 1;
    /// Extended VC Count field shift (bits 4:2).
    pub const EXT_VC_COUNT_SHIFT: u32 = 2;
    /// L0p Exit Latency field shift (bits 7:5).
    pub const L0P_EXIT_LATENCY_SHIFT: u32 = 5;
}

/// DLCMSM states (Figure 3-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DlState {
    /// DL_Inactive.
    Inactive,
    /// DL_Feature.
    Feature,
    /// DL_Init.
    Init,
    /// DL_Active.
    Active,
}

/// Inputs to the DLCMSM.
#[derive(Clone, Copy, Debug, Default)]
pub struct DlInputs {
    /// Physical Layer reports Physical LinkUp = 1.
    pub phys_link_up: bool,
    /// The Transaction Layer indicates the Link is disabled by software.
    pub link_disabled: bool,
    /// The Port supports the Data Link Feature Exchange.
    pub feature_supported: bool,
    /// Data Link Feature Exchange Enable bit is Set (or the capability is not implemented).
    pub feature_enabled: bool,
    /// The feature exchange has completed successfully (or the partner does not support it).
    pub feature_done: bool,
    /// Flow Control initialisation of VC0 completed (exited FC_INIT2).
    pub fc_init_done: bool,
}

/// The DLCMSM (3.2.1).
#[derive(Clone, Copy, Debug)]
pub struct Dlcmsm {
    /// Current state.
    pub state: DlState,
    /// FC_INIT2 reached while in DL_Init (DL_Up is reported in FC_INIT2, 3.2.1).
    pub in_fc_init2: bool,
}

impl Default for Dlcmsm {
    fn default() -> Self {
        Self::new()
    }
}

impl Dlcmsm {
    /// Reset state: DL_Inactive.
    pub fn new() -> Dlcmsm {
        Dlcmsm { state: DlState::Inactive, in_fc_init2: false }
    }

    /// One evaluation of the state machine.
    pub fn step(&mut self, i: &DlInputs) -> DlState {
        match self.state {
            DlState::Inactive => {
                if !i.link_disabled && i.phys_link_up {
                    self.state = if i.feature_supported && i.feature_enabled { DlState::Feature } else { DlState::Init };
                }
            }
            DlState::Feature => {
                if !i.phys_link_up {
                    self.state = DlState::Inactive;
                } else if i.feature_done {
                    self.state = DlState::Init;
                }
            }
            DlState::Init => {
                if !i.phys_link_up {
                    self.state = DlState::Inactive;
                    self.in_fc_init2 = false;
                } else if i.fc_init_done {
                    self.state = DlState::Active;
                }
            }
            DlState::Active => {
                if !i.phys_link_up {
                    self.state = DlState::Inactive;
                }
            }
        }
        self.state
    }

    /// DL_Up status: reported in DL_Active and (3.2.1) while in FC_INIT2 of DL_Init; DL_Down otherwise.
    pub fn dl_up(&self) -> bool {
        self.state == DlState::Active || (self.state == DlState::Init && self.in_fc_init2)
    }
}

/// Data Link Feature exchange (3.3).
#[derive(Clone, Copy, Debug)]
pub struct FeatureExchange {
    /// Local Data Link Feature Supported.
    pub local: u32,
    /// Remote Data Link Feature Supported.
    pub remote: u32,
    /// Remote Data Link Feature Supported Valid.
    pub remote_valid: bool,
    ack_received: bool,
    init_fc1_seen: bool,
}

impl FeatureExchange {
    /// New exchange advertising `local`.
    pub fn new(local: u32) -> FeatureExchange {
        FeatureExchange { local, remote: 0, remote_valid: false, ack_received: false, init_fc1_seen: false }
    }

    /// The DLLP to transmit (at least once per 34 us): Feature Supported = local, Feature Ack = Remote Valid.
    pub fn tx_dllp(&self) -> Dllp {
        Dllp::Feature { ack: self.remote_valid, supported: self.local & 0x7f_ffff }
    }

    /// Process a received DLLP while in DL_Feature.
    pub fn on_dllp(&mut self, d: &Dllp) {
        match *d {
            Dllp::Feature { ack, supported } => {
                if !self.remote_valid {
                    self.remote = supported;
                    self.remote_valid = true;
                }
                if ack {
                    self.ack_received = true;
                }
            }
            Dllp::Fc { kind: FcKind::Init1, .. } => self.init_fc1_seen = true,
            _ => {}
        }
    }

    /// Exit DL_Feature when an InitFC1 was received or a Feature DLLP with Feature Ack Set was received.
    pub fn done(&self) -> bool {
        self.init_fc1_seen || self.ack_received
    }

    /// A feature is activated when the remote is valid and the bit is Set in both Local and Remote fields.
    pub fn activated(&self, bit: u32) -> bool {
        self.remote_valid && self.local & bit != 0 && self.remote & bit != 0
    }
}

/// FC_INIT state (3.4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FcInitState {
    /// FC_INIT1.
    Init1,
    /// FC_INIT2.
    Init2,
    /// Completed.
    Done,
}

/// The Flow Control initialisation protocol for one VC in Flit Mode: six InitFC DLLPs per round (dedicated P, NP, Cpl then shared P,
/// NP, Cpl).
#[derive(Clone, Debug)]
pub struct FcInit {
    /// VC being initialised.
    pub vc: u8,
    /// Current state.
    pub state: FcInitState,
    local: VcAdv,
    recorded: [Option<(Adv, Adv)>; 6],
    next: usize,
}

impl FcInit {
    /// Start FC_INIT1 for `vc`, advertising `local`.
    pub fn new(vc: u8, local: VcAdv) -> FcInit {
        FcInit { vc, state: FcInitState::Init1, local, recorded: [None; 6], next: 0 }
    }

    fn slot(i: usize) -> (FcClass, bool) {
        (FcClass::from_idx(i % 3), i >= 3)
    }

    /// The next InitFC DLLP of the round-robin (InitFC1 in FC_INIT1, InitFC2 in FC_INIT2); `None` once done. The six DLLPs must be
    /// repeated at least every 34 us; the caller schedules how often.
    pub fn next_dllp(&mut self) -> Option<Dllp> {
        if self.state == FcInitState::Done {
            return None;
        }
        let (class, shared) = Self::slot(self.next);
        let (h, d) = if shared { self.local.shared[class.idx()] } else { self.local.ded[class.idx()] };
        let (hs, hv) = h.wire();
        let (ds, dv) = d.wire();
        self.next = (self.next + 1) % 6;
        Some(Dllp::Fc {
            kind: if self.state == FcInitState::Init1 { FcKind::Init1 } else { FcKind::Init2 },
            class,
            shared,
            vc: self.vc,
            f: FcFields { hdr_scale: hs, hdr_fc: hv as u8, data_scale: ds, data_fc: dv },
        })
    }

    /// Process a received DLLP (InitFC1 / InitFC2 / UpdateFC) for this VC. `tlp` is true for the receipt of any TLP on the VC.
    pub fn on_dllp(&mut self, d: Option<&Dllp>, tlp_or_opt_update: bool) {
        match (self.state, d) {
            (FcInitState::Init1, Some(Dllp::Fc { kind: FcKind::Init1 | FcKind::Init2, class, shared, vc, f })) if *vc == self.vc => {
                let i = class.idx() + if *shared { 3 } else { 0 };
                self.recorded[i] = Some((Adv::from_wire(f.hdr_scale, f.hdr_fc as u16), Adv::from_wire(f.data_scale, f.data_fc)));
                if self.recorded.iter().all(|r| r.is_some()) {
                    self.state = FcInitState::Init2; // flag FI1
                    self.next = 0;
                }
            }
            (FcInitState::Init2, Some(Dllp::Fc { kind, vc, .. })) if *vc == self.vc && matches!(kind, FcKind::Init2 | FcKind::Update) => {
                self.state = FcInitState::Done; // flag FI2
            }
            (FcInitState::Init2, None) if tlp_or_opt_update => self.state = FcInitState::Done,
            (FcInitState::Init2, Some(Dllp::Fc { kind: FcKind::Init1, .. })) => {}
            _ => {}
        }
    }

    /// The credits the partner advertised (valid once FI1 was set).
    pub fn remote_adv(&self) -> Option<VcAdv> {
        let r = |i: usize| self.recorded[i];
        Some(VcAdv { ded: [r(0)?, r(1)?, r(2)?], shared: [r(3)?, r(4)?, r(5)?] })
    }
}
