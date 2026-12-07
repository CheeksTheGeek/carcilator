// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Flow control in Flit Mode: PCIe 6.0 2.6.1 (rules, Tables 2-44..2-47, pp.236-249) and 3.4 (initialisation, Table 3-2, Table
//! 3-5, pp.270-274), shared + dedicated credits, merged Completion credits, the Optimized_Update_FC of 4.2.3.4.2.
//!
//! Credit units: 1 header unit per TLP header, 1 data unit per 4 DW of payload (Table 2-45). Each (VC, class P/NP/Cpl) has a
//! dedicated pool and a shared pool, each with header and data credits. A Transmitter uses the shared gate (Equation 2-8, summed
//! over VCs) or the dedicated gate (Equation 2-11) and marks a TLP that used dedicated credits with the Flit Mode Local TLP Prefix.
//! Not modelled (README KNOWN_GAPS): the Shared Flow Control Usage Limit (Equation 2-9), per-Function Rx_MPS_Limit sizing.

use crate::dlp::{Dllp, DlpPayload, FcClass, FcFields, FcKind, OptUpdateFc};
use crate::tlp::FmTlp;
use crate::typetab::{FcType, type_info};

/// Number of VCs a port tracks.
pub const MAX_VC: usize = 8;

/// One advertised credit quantity (header or data) as in Table 3-2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adv {
    /// Scale 00b, value 0: infinite.
    Infinite,
    /// Scale 01b, value 0: zero credits.
    Zero,
    /// Scale 10b, value 0: Merged (shared Completion credits use shared Posted credits).
    Merged,
    /// A finite credit count: `scale` is the 2-bit code (01b = x1, 10b = x4, 11b = x16), `value` is HdrFC / DataFC.
    Credits {
        /// HdrScale / DataScale code, 1..=3.
        scale: u8,
        /// HdrFC (8 bit) or DataFC (12 bit) field value.
        value: u16,
    },
}

impl Adv {
    /// (scale code, field value) for the DLLP.
    pub fn wire(&self) -> (u8, u16) {
        match *self {
            Adv::Infinite => (0, 0),
            Adv::Zero => (1, 0),
            Adv::Merged => (2, 0),
            Adv::Credits { scale, value } => (scale, value),
        }
    }
    /// Interpret received (scale, value) per Table 3-2 / 3-5.
    pub fn from_wire(scale: u8, value: u16) -> Adv {
        match (scale & 3, value) {
            (0, 0) => Adv::Infinite,
            (1, 0) => Adv::Zero,
            (2, 0) => Adv::Merged,
            (s, v) => Adv::Credits { scale: s, value: v },
        }
    }
    /// Units granted (0 for Infinite / Zero / Merged, which the caller treats specially).
    pub fn units(&self) -> u32 {
        match *self {
            Adv::Credits { scale, value } => (value as u32) << shift(scale),
            _ => 0,
        }
    }
    /// True for Infinite.
    pub fn infinite(&self) -> bool {
        *self == Adv::Infinite
    }
}

fn shift(scale: u8) -> u32 {
    match scale & 3 {
        0 | 1 => 0,
        2 => 2,
        _ => 4,
    }
}

/// `[Field Size]` of Table 2-47 in bits, for headers.
pub fn hdr_field_bits(scale: u8) -> u32 {
    [8, 8, 10, 12][(scale & 3) as usize]
}
/// `[Field Size]` of Table 2-47 in bits, for data.
pub fn data_field_bits(scale: u8) -> u32 {
    [12, 12, 14, 16][(scale & 3) as usize]
}

/// The six advertisements of one VC (dedicated P/NP/Cpl then shared P/NP/Cpl), (header, data) each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VcAdv {
    /// Dedicated, indexed by class.
    pub ded: [(Adv, Adv); 3],
    /// Shared, indexed by class.
    pub shared: [(Adv, Adv); 3],
}

impl VcAdv {
    /// True when shared Completion credits are merged with Posted (Table 3-2 notes 8).
    pub fn merged(&self) -> bool {
        self.shared[2].0 == Adv::Merged || self.shared[2].1 == Adv::Merged
    }
    /// Check the advertisement against Table 3-2 / 2.6.1 rules; returns the first problem.
    pub fn problem(&self) -> Option<&'static str> {
        for c in 0..3 {
            for (h, d) in [self.ded[c], self.shared[c]] {
                if matches!(h, Adv::Credits { value: 0, .. }) || matches!(d, Adv::Credits { value: 0, .. }) {
                    return Some("finite advertisement with value 0");
                }
                if matches!(h, Adv::Credits { scale: 0, .. }) || matches!(d, Adv::Credits { scale: 0, .. }) {
                    return Some("finite credits with Scale Factor 00b (only infinite uses 00b in Flit Mode)");
                }
            }
        }
        if self.shared[0].0 == Adv::Merged || self.shared[0].1 == Adv::Merged || self.shared[1].0 == Adv::Merged || self.shared[1].1 == Adv::Merged {
            return Some("Merged is only permitted on shared Completion credits");
        }
        if self.ded.iter().any(|(h, d)| *h == Adv::Merged || *d == Adv::Merged) {
            return Some("Dedicated credits must not be merged");
        }
        if (self.shared[2].0 == Adv::Merged) != (self.shared[2].1 == Adv::Merged) {
            return Some("shared header and data merging must agree");
        }
        for c in 0..3 {
            if self.shared[c].0.infinite() != self.ded[c].0.infinite() || self.shared[c].1.infinite() != self.ded[c].1.infinite() {
                return Some("infinite shared credits require infinite dedicated credits for that FC (and vice versa)");
            }
        }
        None
    }
}

/// Credits a TLP consumes (Table 2-45): (class, header units, data units); `None` for TLPs with no FC (NOP, prefixes, suffixes).
pub fn credits_of(t: &FmTlp) -> Option<(FcClass, u32, u32)> {
    let info = type_info(t.typ);
    let class = match info.fc {
        FcType::None => return None,
        FcType::P => FcClass::P,
        FcType::Np => FcClass::Np,
        FcType::Cpl => FcClass::Cpl,
    };
    let d = if info.data { (t.payload.len() as u32).div_ceil(16) } else { 0 };
    Some((class, 1, d))
}

#[derive(Clone, Copy, Default, Debug)]
struct Pool {
    limit_h: u32,
    limit_d: u32,
    cons_h: u32,
    cons_d: u32,
    rem_h: u32,
    rem_d: u32,
    inf_h: bool,
    inf_d: bool,
    scale_h: u8,
    scale_d: u8,
}

fn gate(limit: u32, consumed: u32, req: u32, bits: u32) -> bool {
    let m = (1u64 << bits) - 1;
    let need = (consumed as u64 + req as u64) & m;
    (limit as u64).wrapping_sub(need) & m <= (1u64 << bits) / 2
}

/// Transmitter-side credit tracking for all VCs.
#[derive(Clone, Debug)]
pub struct FcTx {
    ded: [[Pool; 3]; MAX_VC],
    shared: [[Pool; 3]; MAX_VC],
    merged: [bool; MAX_VC],
    ready: [bool; MAX_VC],
}

impl Default for FcTx {
    fn default() -> Self {
        Self::new()
    }
}

impl FcTx {
    /// All VCs uninitialised (TLPs blocked).
    pub fn new() -> FcTx {
        FcTx { ded: [[Pool::default(); 3]; MAX_VC], shared: [[Pool::default(); 3]; MAX_VC], merged: [false; MAX_VC], ready: [false; MAX_VC] }
    }

    /// Set VC `vc` up from the values the partner advertised in InitFC1.
    pub fn init_vc(&mut self, vc: usize, adv: &VcAdv) {
        for c in 0..3 {
            for (pool, a) in [(&mut self.ded[vc][c], adv.ded[c]), (&mut self.shared[vc][c], adv.shared[c])] {
                *pool = Pool {
                    limit_h: a.0.units(),
                    limit_d: a.1.units(),
                    inf_h: a.0.infinite(),
                    inf_d: a.1.infinite(),
                    scale_h: a.0.wire().0.max(1),
                    scale_d: a.1.wire().0.max(1),
                    ..Pool::default()
                };
            }
        }
        self.merged[vc] = adv.merged();
        self.ready[vc] = true;
    }

    /// True once `init_vc` ran.
    pub fn ready(&self, vc: usize) -> bool {
        self.ready[vc]
    }

    fn pool_class(&self, vc: usize, class: FcClass) -> usize {
        if class == FcClass::Cpl && self.merged[vc] { 0 } else { class.idx() }
    }

    fn granularity(&self, vc: usize, class: FcClass) -> u32 {
        if self.merged[vc] && matches!(class, FcClass::P | FcClass::Cpl) { 8 } else { 4 }
    }

    /// Consumption in the shared pool: whole groups of `g`, the unused part of the last group serves the next TLP.
    fn shared_take(p: &Pool, req_h: u32, req_d: u32, g: u32) -> (u32, u32, u32, u32) {
        group_take(p.rem_h, p.rem_d, req_h, req_d, g)
    }

    /// Equation 2-8: sum limits and consumption over all VCs (for the pool class `pc`).
    /// True if the shared pools have credits for the request (Equation 2-8, summed over the VCs).
    pub fn shared_ok(&self, vc: usize, class: FcClass, req_h: u32, req_d: u32) -> bool {
        let pc = self.pool_class(vc, class);
        let p = &self.shared[vc][pc];
        let g = self.granularity(vc, class);
        let (add_h, add_d, _, _) = Self::shared_take(p, req_h, req_d, g);
        let mut sum_lim_h = 0u32;
        let mut sum_cons_h = 0u32;
        let mut sum_lim_d = 0u32;
        let mut sum_cons_d = 0u32;
        for v in 0..MAX_VC {
            if self.ready[v] {
                sum_lim_h = sum_lim_h.wrapping_add(self.shared[v][pc].limit_h);
                sum_cons_h = sum_cons_h.wrapping_add(self.shared[v][pc].cons_h);
                sum_lim_d = sum_lim_d.wrapping_add(self.shared[v][pc].limit_d);
                sum_cons_d = sum_cons_d.wrapping_add(self.shared[v][pc].cons_d);
            }
        }
        let hok = p.inf_h || gate(sum_lim_h, sum_cons_h, add_h, hdr_field_bits(p.scale_h));
        let dok = req_d == 0 || p.inf_d || gate(sum_lim_d, sum_cons_d, add_d, data_field_bits(p.scale_d));
        hok && dok
    }

    /// True if the dedicated pool of (`vc`, `class`) has credits for the request (Equation 2-11).
    pub fn ded_ok(&self, vc: usize, class: FcClass, req_h: u32, req_d: u32) -> bool {
        let p = &self.ded[vc][class.idx()];
        (p.inf_h || gate(p.limit_h, p.cons_h, req_h, hdr_field_bits(p.scale_h))) && (req_d == 0 || p.inf_d || gate(p.limit_d, p.cons_d, req_d, data_field_bits(p.scale_d)))
    }

    /// Transmitter gating (2.6.1.1): `Some(false)` = send with shared credits, `Some(true)` = with dedicated credits (the TLP
    /// needs the Flit Mode Local TLP Prefix with Dedicated set), `None` = blocked. Shared is tried first.
    pub fn gate(&self, vc: usize, class: FcClass, req_h: u32, req_d: u32) -> Option<bool> {
        if !self.ready[vc] {
            return None;
        }
        if self.shared_ok(vc, class, req_h, req_d) {
            Some(false)
        } else if self.ded_ok(vc, class, req_h, req_d) {
            Some(true)
        } else {
            None
        }
    }

    /// Account a transmitted TLP (also nullified ones, 2.6.1.1).
    pub fn consume(&mut self, vc: usize, class: FcClass, req_h: u32, req_d: u32, dedicated: bool) {
        if dedicated {
            let p = &mut self.ded[vc][class.idx()];
            p.cons_h = p.cons_h.wrapping_add(req_h);
            p.cons_d = p.cons_d.wrapping_add(req_d);
        } else {
            let pc = self.pool_class(vc, class);
            let g = self.granularity(vc, class);
            let (ah, ad, rh, rd) = Self::shared_take(&self.shared[vc][pc], req_h, req_d, g);
            let p = &mut self.shared[vc][pc];
            p.cons_h = p.cons_h.wrapping_add(ah);
            p.cons_d = p.cons_d.wrapping_add(ad);
            p.rem_h = rh;
            p.rem_d = rd;
        }
    }

    /// Apply an UpdateFC DLLP (an InitFC / UpdateFC for a disabled / uninitialised VC is discarded).
    pub fn on_update(&mut self, vc: usize, class: FcClass, shared: bool, f: &FcFields) {
        if !self.ready[vc] {
            return;
        }
        let pc = if shared { self.pool_class(vc, class) } else { class.idx() };
        let p = if shared { &mut self.shared[vc][pc] } else { &mut self.ded[vc][pc] };
        if !p.inf_h {
            p.limit_h = (f.hdr_fc as u32) << shift(p.scale_h);
        }
        if !p.inf_d {
            p.limit_d = (f.data_fc as u32) << shift(p.scale_d);
        }
    }

    /// Apply an Optimized_Update_FC (shared NPH, PH, PD of one VC).
    pub fn on_opt_update(&mut self, u: &OptUpdateFc) {
        let vc = u.vc as usize;
        if !self.ready[vc] {
            return;
        }
        for (c, v) in [(FcClass::Np, u.nph as u32), (FcClass::P, u.ph as u32)] {
            let p = &mut self.shared[vc][c.idx()];
            if !p.inf_h {
                p.limit_h = v << shift(p.scale_h);
            }
        }
        let p = &mut self.shared[vc][0];
        if !p.inf_d {
            p.limit_d = (u.pd as u32) << shift(p.scale_d);
        }
    }
}

/// Whole-group consumption of a shared pool (2.6.1, "granularity of 8 / 4 credits"): returns (header add, data add, new header
/// remainder, new data remainder). The unused part of the last group serves the next TLP of the same FC / VC / pool.
fn group_take(rem_h: u32, rem_d: u32, req_h: u32, req_d: u32, g: u32) -> (u32, u32, u32, u32) {
    let take = |req: u32, rem: u32| -> (u32, u32) {
        if req <= rem {
            (0, rem - req)
        } else {
            let need = req - rem;
            let groups = need.div_ceil(g);
            (groups * g, groups * g - need)
        }
    };
    let (ah, rh) = take(req_h, rem_h);
    let (ad, rd) = if req_d > 0 { take(req_d, rem_d) } else { (0, rem_d) };
    (ah, ad, rh, rd)
}

/// What a received TLP was charged to its pool; hand it back to [`FcRx::release`] once the TLP is processed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charge {
    vc: u8,
    pc: u8,
    shared: bool,
    h: u32,
    d: u32,
}

/// Receiver-side credit accounting for all VCs: CREDITS_ALLOCATED / CREDITS_RECEIVED per pool, release, update scheduling.
#[derive(Clone, Debug)]
pub struct FcRx {
    adv: [Option<VcAdv>; MAX_VC],
    alloc: [[[(u32, u32); 3]; 2]; MAX_VC],
    recv: [[[(u32, u32); 3]; 2]; MAX_VC],
    rem: [[(u32, u32); 3]; MAX_VC],
    dirty: [[[bool; 3]; 2]; MAX_VC],
}

/// A receiver-side flow control violation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FcError {
    /// TLP on a VC that is not enabled / initialised (Malformed TLP, 2.6.1).
    VcNotEnabled,
    /// The TLP consumed more credits than were allocated (Receiver Overflow, Equation 2-14).
    Overflow,
}

impl FcRx {
    /// New, no VC enabled.
    pub fn new() -> FcRx {
        FcRx { adv: [None; MAX_VC], alloc: Default::default(), recv: Default::default(), rem: Default::default(), dirty: Default::default() }
    }

    /// Enable VC `vc` with the credits this receiver advertised.
    pub fn enable_vc(&mut self, vc: usize, adv: VcAdv) {
        self.adv[vc] = Some(adv);
        for c in 0..3 {
            self.alloc[vc][0][c] = (adv.ded[c].0.units(), adv.ded[c].1.units());
            self.alloc[vc][1][c] = (adv.shared[c].0.units(), adv.shared[c].1.units());
            self.recv[vc][0][c] = (0, 0);
            self.recv[vc][1][c] = (0, 0);
            self.rem[vc][c] = (0, 0);
        }
    }

    fn merged(&self, vc: usize) -> bool {
        self.adv[vc].is_some_and(|a| a.merged())
    }

    fn pc(&self, vc: usize, class: FcClass, shared: bool) -> usize {
        if shared && class == FcClass::Cpl && self.merged(vc) { 0 } else { class.idx() }
    }

    fn g(&self, vc: usize, class: FcClass) -> u32 {
        if self.merged(vc) && matches!(class, FcClass::P | FcClass::Cpl) { 8 } else { 4 }
    }

    fn adv_of(&self, vc: usize, pc: usize, shared: bool) -> (Adv, Adv) {
        let a = self.adv[vc].expect("enabled");
        if shared { a.shared[pc] } else { a.ded[pc] }
    }

    /// A TLP arrived (after the DL integrity checks). Updates CREDITS_RECEIVED, checks for overflow (Equation 2-14) and returns
    /// the charge to pass to [`FcRx::release`].
    pub fn on_tlp(&mut self, vc: usize, class: FcClass, req_h: u32, req_d: u32, dedicated: bool) -> Result<Charge, FcError> {
        if self.adv[vc].is_none() {
            return Err(FcError::VcNotEnabled);
        }
        let s = usize::from(!dedicated);
        let pc = self.pc(vc, class, !dedicated);
        let (ah, ad) = self.adv_of(vc, pc, !dedicated);
        let (add_h, add_d, rh, rd) = if dedicated { (req_h, req_d, 0, 0) } else { group_take(self.rem[vc][pc].0, self.rem[vc][pc].1, req_h, req_d, self.g(vc, class)) };
        let (alh, ald) = self.alloc[vc][s][pc];
        let (rch, rcd) = self.recv[vc][s][pc];
        let over = |alloc: u32, recv: u32, add: u32, bits: u32, inf: bool| -> bool {
            let m = (1u64 << bits) - 1;
            !inf && (alloc as u64).wrapping_sub(recv as u64 + add as u64) & m > (1u64 << bits) / 2
        };
        if over(alh, rch, add_h, hdr_field_bits(ah.wire().0.max(1)), ah.infinite()) || (req_d > 0 && over(ald, rcd, add_d, data_field_bits(ad.wire().0.max(1)), ad.infinite())) {
            return Err(FcError::Overflow);
        }
        self.recv[vc][s][pc] = (rch.wrapping_add(add_h), rcd.wrapping_add(add_d));
        if !dedicated {
            self.rem[vc][pc] = (rh, rd);
        }
        Ok(Charge { vc: vc as u8, pc: pc as u8, shared: !dedicated, h: add_h, d: add_d })
    }

    /// The Transaction Layer processed the TLP and freed its buffers: CREDITS_ALLOCATED advances by what the TLP was charged.
    pub fn release(&mut self, c: Charge) {
        let (vc, pc, s) = (c.vc as usize, c.pc as usize, usize::from(c.shared));
        let (h, d) = self.alloc[vc][s][pc];
        if c.h != 0 || c.d != 0 {
            self.alloc[vc][s][pc] = (h.wrapping_add(c.h), d.wrapping_add(c.d));
            self.dirty[vc][s][pc] = true;
        }
    }

    fn fields(&self, vc: usize, pc: usize, shared: bool) -> FcFields {
        let (ah, ad) = self.adv_of(vc, pc, shared);
        let (h, d) = self.alloc[vc][usize::from(shared)][pc];
        let (sh, sd) = (ah.wire().0.max(1), ad.wire().0.max(1));
        FcFields {
            hdr_scale: if ah.infinite() { 0 } else { sh },
            hdr_fc: if ah.infinite() { 0 } else { ((h >> shift(sh)) & 0xff) as u8 },
            data_scale: if ad.infinite() { 0 } else { sd },
            data_fc: if ad.infinite() { 0 } else { ((d >> shift(sd)) & 0xfff) as u16 },
        }
    }

    /// The UpdateFC DLLP for one pool (also used for the periodic refresh, 4.2.3.4.2: at least one UpdateFC per VC per 10 us).
    pub fn update_dllp(&self, vc: usize, class: FcClass, shared: bool) -> Option<Dllp> {
        self.adv[vc]?;
        let pc = class.idx();
        let (ah, ad) = self.adv_of(vc, pc, shared);
        if ah.infinite() && ad.infinite() {
            return None;
        }
        Some(Dllp::Fc { kind: FcKind::Update, class, shared, vc: vc as u8, f: self.fields(vc, pc, shared) })
    }

    /// Next pending Flow Control update, if any: an Optimized_Update_FC when only the shared PH / NPH / PD credits of a VC
    /// changed (the performance critical ones), otherwise an UpdateFC DLLP. Infinite credit types never send updates.
    pub fn poll_update(&mut self) -> Option<DlpPayload> {
        for vc in 0..MAX_VC {
            let Some(a) = self.adv[vc] else { continue };
            let d = self.dirty[vc];
            let ded_dirty = d[0].iter().any(|&x| x);
            if !ded_dirty && !d[1][2] && (d[1][0] || d[1][1]) && !a.shared[0].0.infinite() && !a.shared[1].0.infinite() && !a.shared[0].1.infinite() {
                self.dirty[vc][1] = [false; 3];
                let f0 = self.fields(vc, 0, true);
                let f1 = self.fields(vc, 1, true);
                return Some(DlpPayload::OptUpdateFc(OptUpdateFc { vc: vc as u8, nph: f1.hdr_fc, ph: f0.hdr_fc, pd: f0.data_fc }));
            }
            for s in 0..2 {
                for c in 0..3 {
                    if self.dirty[vc][s][c] {
                        self.dirty[vc][s][c] = false;
                        if let Some(dl) = self.update_dllp(vc, FcClass::from_idx(c), s == 1) {
                            return Some(DlpPayload::Dllp(dl));
                        }
                    }
                }
            }
        }
        None
    }
}

impl Default for FcRx {
    fn default() -> Self {
        Self::new()
    }
}
