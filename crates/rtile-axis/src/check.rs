// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The protocol checker of the R-tile Avalon-ST interface: every rule of `docs/ref/intel_rtile_rules.md` as an executable assertion,
//! evaluated once per `coreclkout_hip` edge on a [`Sample`] of the whole user-facing interface. A violation names its rule ID, the
//! cycle and what was seen; rules flagged `[I]` in the document set `Violation::inferred`. `tests/rules_gate.rs` ties [`RULES`], the
//! document's table and the negative tests together.

use crate::credit::{self, AppCredits, INIT_GAP};
use crate::{has_data, tlp, Cycle, Mode, Tlp, SEG_DWS};
use pcie4_axis::tlprules::{self, Class, CplTracker};
use std::collections::{HashMap, HashSet};

/// (rule ID, who: `A` application, `M` model, `AM` both).
pub const RULES: &[(&str, &str)] = &[
    ("RT-FR-01", "AM"), ("RT-FR-02", "AM"), ("RT-FR-03", "A"), ("RT-FR-04", "AM"), ("RT-FR-05", "AM"), ("RT-FR-06", "AM"),
    ("RT-FR-07", "M"), ("RT-FR-08", "A"), ("RT-FR-09", "M"), ("RT-FR-10", "A"),
    ("RT-RD-01", "A"), ("RT-RD-02", "M"), ("RT-RD-03", "A"),
    ("RT-RX-01", "M"), ("RT-RX-02", "M"),
    ("RT-CR-01", "M"), ("RT-CR-02", "A"), ("RT-CR-03", "A"), ("RT-CR-04", "A"), ("RT-CR-05", "M"), ("RT-CR-06", "M"),
    ("RT-CR-07", "M"), ("RT-CR-08", "M"), ("RT-CR-09", "A"), ("RT-CR-10", "A"),
    ("RT-ID-01", "A"), ("RT-ID-02", "A"), ("RT-ID-03", "A"), ("RT-ID-04", "A"), ("RT-ID-05", "M"),
    ("RT-IN-01", "A"), ("RT-IN-02", "A"), ("RT-IN-03", "A"), ("RT-IN-04", "A"), ("RT-IN-05", "A"),
    ("RT-RC-01", "A"), ("RT-RC-02", "A"), ("RT-RC-03", "M"),
    ("RT-FL-01", "A"), ("RT-FL-02", "M"), ("RT-FL-03", "A"), ("RT-FL-04", "A"),
    ("RT-TL-01", "AM"), ("RT-TL-02", "AM"), ("RT-TL-03", "AM"), ("RT-TL-04", "AM"), ("RT-TL-05", "AM"), ("RT-TL-06", "AM"),
    ("RT-TL-07", "AM"), ("RT-TL-08", "AM"),
];

/// The RT-TL rule of a PCIe Base Specification finding (`pcie4_axis::tlprules`).
fn tl_rule(c: Class) -> &'static str {
    match c {
        Class::Be => "RT-TL-01",
        Class::Addr => "RT-TL-02",
        Class::IoCfg => "RT-TL-03",
        Class::Atomic => "RT-TL-04",
        Class::Msg => "RT-TL-05",
        Class::CplFields => "RT-TL-06",
        Class::Split => "RT-TL-07",
        Class::CplVsReq => "RT-TL-08",
    }
}

/// Rules whose statement rests on an `[I]` in the document.
pub const INFERRED: &[&str] = &["RT-FR-03", "RT-FR-10", "RT-CR-03", "RT-CR-04", "RT-CR-08", "RT-RD-02", "RT-FL-02", "RT-FL-03", "RT-FL-04", "RT-ID-04"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub cycle: u64,
    pub msg: String,
    pub inferred: bool,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at cycle {}: {}{}", self.rule, self.cycle, self.msg, if self.inferred { " [I: the guide leaves this open]" } else { "" })
    }
}

/// The configuration the checker holds the application to (the shell supplies the endpoint's actual state each edge).
#[derive(Clone, Debug, Default)]
pub struct CfgSnap {
    pub msi_en: bool,
    pub mme: u8,
    pub msi_addr: u64,
    pub msi_data: u16,
    pub mps: usize,
    pub mrrs: usize,
    /// Device Control 2 bit 12: the 10-bit tag requester is enabled.
    pub ten_bit_tag_en: bool,
}

/// Everything the checker looks at, sampled at one edge.
#[derive(Clone, Debug)]
pub struct Sample {
    pub rx: Cycle,
    pub rx_ready: bool,
    pub tx: Cycle,
    pub tx_ready: bool,
    pub x_tx_ctl: bool,
    pub rx_init: [bool; 6],
    pub rx_update: [bool; 6],
    pub rx_cnt: [u32; 6],
    pub rx_ack: [bool; 6],
    pub tx_init: [bool; 6],
    pub tx_update: [bool; 6],
    pub tx_cnt: [u32; 6],
    pub tx_ack: [bool; 6],
    pub link_up: bool,
    pub reset_n: bool,
    pub app_int: u8,
    pub app_int_ready: u8,
    pub rc_read: bool,
    pub rc_wait: bool,
    pub rc_valid: bool,
    pub flr_rcvd: u8,
    pub flr_completed: u8,
    pub cfg: CfgSnap,
}

impl Sample {
    pub fn idle(mode: Mode) -> Sample {
        Sample {
            rx: Cycle::idle(mode),
            rx_ready: true,
            tx: Cycle::idle(mode),
            tx_ready: false,
            x_tx_ctl: false,
            rx_init: [false; 6],
            rx_update: [false; 6],
            rx_cnt: [0; 6],
            rx_ack: [false; 6],
            tx_init: [false; 6],
            tx_update: [false; 6],
            tx_cnt: [0; 6],
            tx_ack: [false; 6],
            link_up: false,
            reset_n: true,
            app_int: 0,
            app_int_ready: 0xff,
            rc_read: false,
            rc_wait: false,
            rc_valid: false,
            flr_rcvd: 0,
            flr_completed: 0,
            cfg: CfgSnap { mps: 256, mrrs: 512, ..Default::default() },
        }
    }
}

#[derive(Clone, Debug)]
pub struct CheckCfg {
    pub mode: Mode,
    pub funcs: u8,
    /// Minimum finite credits per counter an application grants at initialisation (RT-CR-04 `[I]`).
    pub min_grant: i64,
    /// `coreclkout_hip` cycles of the 100 ms FLR limit.
    pub flr_limit: u64,
    /// RT-FL-02 `[I]`: longest `flr_rcvd_pf_o` pulse (cycles).
    pub flr_pulse_max: u64,
    /// RT-FL-03 `[I]`: longest `flr_completed_pf_i` pulse (cycles; one `slow_clk` cycle).
    pub flr_done_max: u64,
    /// Credits the IP's TX FIFO lets the application overdraw (the guide gives no size, `[I]`).
    pub credit_slack: [u64; 2],
    pub max_violations: usize,
    /// Read Completion Boundary (bytes) of the completer, 64 or 128: RT-TL-07 flags a Split Completion that ends off it (64 is the
    /// smallest legal RCB and never reports a conforming completer).
    pub rcb: u32,
}

impl CheckCfg {
    pub fn new(mode: Mode) -> Self {
        CheckCfg { mode, funcs: 1, min_grant: 32, flr_limit: 25_000_000, flr_pulse_max: 8, flr_done_max: 2, credit_slack: [0, 0], max_violations: 64, rcb: 64 }
    }
}

#[derive(Default)]
struct Dir {
    open: Option<Tlp>,
    /// Data DWs counted on the wire for the open TLP.
    got: usize,
    /// Segment where the next slot of the open TLP is expected.
    next_seg: usize,
}

pub struct Checker {
    cfg: CheckCfg,
    cycle: u64,
    tx: Dir,
    rx: Dir,
    out: Vec<Violation>,
    reported: HashSet<(&'static str, u64)>,
    pub tx_done: Vec<Tlp>,
    pub rx_done: Vec<Tlp>,
    tx_low: u64,
    tx_high: u64,
    rx_ready_seen: bool,
    // credits
    rx_ack_prev: [bool; 6],
    rx_init_prev: [bool; 6],
    rx_last_update: [u64; 6],
    rx_acked: [bool; 6],
    rx_total: [i64; 6],
    rx_inf: [bool; 6],
    rx_done_all: [bool; 6],
    rx_grant: [i64; 6],
    rx_used: [i64; 6],
    tx_init_prev: [bool; 6],
    tx_last_update: [u64; 6],
    tx_acked: [bool; 6],
    tx_ack_prev: [bool; 6],
    app: AppCredits,
    // interrupts
    int_prev: u8,
    int_pending: [bool; 8],
    // reconfig
    rc_busy: bool,
    rc_read_prev: bool,
    rc_wait_prev: bool,
    // FLR
    flr_prev: u8,
    flr_since: [Option<u64>; 8],
    flr_done_since: [u64; 8],
    flr_rcvd_since: [u64; 8],
    flr_open: [bool; 8],
    outstanding: HashMap<u16, u32>,
    /// Requests the application sent -> completions delivered on RX (key: 10-bit tag; the IP rewrites the Requester ID).
    trk_tx: CplTracker,
    /// Requests delivered on RX -> completions the application sends (key: Requester ID and tag).
    trk_rx: CplTracker,
    last_cfg: CfgSnap,
}

fn bit(v: u32, i: u32) -> bool {
    v >> i & 1 != 0
}

impl Checker {
    pub fn new(cfg: CheckCfg) -> Checker {
        let rcb = cfg.rcb;
        Checker {
            cfg,
            cycle: 0,
            tx: Dir::default(),
            rx: Dir::default(),
            out: Vec::new(),
            reported: HashSet::new(),
            tx_done: Vec::new(),
            rx_done: Vec::new(),
            tx_low: 0,
            tx_high: 0,
            rx_ready_seen: false,
            rx_ack_prev: [false; 6],
            rx_init_prev: [false; 6],
            rx_last_update: [0; 6],
            rx_acked: [false; 6],
            rx_total: [0; 6],
            rx_inf: [false; 6],
            rx_done_all: [false; 6],
            rx_grant: [0; 6],
            rx_used: [0; 6],
            tx_init_prev: [false; 6],
            tx_last_update: [0; 6],
            tx_acked: [false; 6],
            tx_ack_prev: [false; 6],
            app: AppCredits::default(),
            int_prev: 0,
            int_pending: [false; 8],
            rc_busy: false,
            rc_read_prev: false,
            rc_wait_prev: false,
            flr_prev: 0,
            flr_since: [None; 8],
            flr_done_since: [0; 8],
            flr_rcvd_since: [0; 8],
            flr_open: [false; 8],
            outstanding: HashMap::new(),
            trk_tx: CplTracker::new(rcb, false),
            trk_rx: CplTracker::new(rcb, true),
            last_cfg: CfgSnap::default(),
        }
    }

    pub fn violations(&self) -> &[Violation] {
        &self.out
    }
    pub fn take(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.out)
    }

    fn v(&mut self, rule: &'static str, msg: String) {
        if self.out.len() >= self.cfg.max_violations || !self.reported.insert((rule, self.cycle)) {
            return;
        }
        self.out.push(Violation { rule, cycle: self.cycle, msg, inferred: INFERRED.contains(&rule) });
    }

    /// One edge.
    pub fn edge(&mut self, s: &Sample) {
        self.cycle += 1;
        self.tx_done.clear();
        self.rx_done.clear();
        if s.x_tx_ctl {
            self.v("RT-FR-08", "X/Z on a valid/sop/eop or (with sop) header bit of the TX interface".into());
        }
        self.ready(s);
        self.direction(s, false);
        self.direction(s, true);
        self.rx_credits(s);
        self.tx_credits(s);
        self.irq(s);
        self.reconfig(s);
        self.flr(s);
    }

    pub fn finish(&mut self) {
        if let Some(t) = self.rx.open.take() {
            self.v("RT-RX-02", format!("RX TLP {:08x?} never ended: lost or truncated", t.hdr));
        }
        if let Some(t) = self.tx.open.take() {
            self.v("RT-FR-06", format!("TX TLP {:08x?} never ended", t.hdr));
        }
    }

    fn direction(&mut self, s: &Sample, rx: bool) {
        let cyc = if rx { &s.rx } else { &s.tx };
        let pfx = if rx { "rx" } else { "tx" };
        let n = cyc.0.len();
        let mut st = std::mem::take(if rx { &mut self.rx } else { &mut self.tx });
        let started_open = st.open.is_some();
        let mut sops = 0;
        for (k, sg) in cyc.0.iter().enumerate() {
            if !sg.valid() {
                if sg.sop || sg.eop {
                    self.v("RT-FR-01", format!("{pfx}_st{k}_{} asserted without hvalid/dvalid/pvalid", if sg.sop { "sop" } else { "eop" }));
                }
                continue;
            }
            // RT-FR-04: the header is valid exactly with sop
            if sg.hvalid != sg.sop {
                self.v("RT-FR-04", format!("{pfx}_st{k}: hvalid {} with sop {}", sg.hvalid, sg.sop));
            }
            // RT-FR-05: the prefix is valid only with sop and is a prefix (Fmt 100)
            if sg.pvalid && (!sg.sop || sg.prfx >> 29 != 0b100) {
                self.v("RT-FR-05", format!("{pfx}_st{k}: pvalid with sop {} and prefix {:#010x}", sg.sop, sg.prfx));
            }
            if sg.sop {
                sops += 1;
                if !rx && !self.cfg.mode.tx_sop_ok(k) {
                    self.v("RT-FR-03", format!("tx_st{k}_sop_i: a TLP may start only in segment 0{}", if self.cfg.mode == Mode::X16W { " or 2" } else { "" }));
                }
                if st.open.is_some() {
                    self.v("RT-FR-01", format!("{pfx}_st{k}_sop while the previous TLP has not ended"));
                }
                let hdr = crate::bus_to_hdr(&sg.hdr);
                let t = Tlp { prfx: if sg.pvalid { sg.prfx } else { 0 }, hdr, bar: sg.bar, func: sg.func, vf_active: sg.vf_active, vf_num: sg.vf_num, ..Default::default() };
                if rx {
                    self.rx_sop(&t);
                } else {
                    self.tx_sop(&t);
                }
                st.open = Some(t);
                st.got = 0;
            } else if st.open.is_none() {
                self.v("RT-FR-02", format!("{pfx}_st{k} valid outside a TLP (no sop)"));
                continue;
            } else if rx && k != st.next_seg {
                self.v("RT-RX-01", format!("rx_st{k} carries the next slot of the TLP in progress; segment {} was expected (process in segment order)", st.next_seg));
            } else if !rx && k != st.next_seg {
                self.v("RT-FR-10", format!("tx_st{k} carries the next slot of the TLP in progress; segment {} was expected (a segment was skipped inside the TLP)", st.next_seg));
            }
            let Some(t) = st.open.as_mut() else { continue };
            let hd = has_data(t.hdr[0]);
            let len = usize::from(tlp::length_dw(t.hdr[0]));
            // RT-FR-06: dvalid only for a TLP with data, never beyond Length
            if sg.dvalid && !hd {
                self.v("RT-FR-06", format!("{pfx}_st{k}_dvalid for a TLP without data {:08x?}", t.hdr));
            }
            if hd && sg.sop && !sg.dvalid {
                self.v("RT-FR-06", format!("{pfx}_st{k}: the sop slot of a TLP with data has no dvalid"));
            }
            if sg.dvalid && hd {
                let n_dw = if sg.eop && rx { SEG_DWS - usize::from(sg.empty & 7) } else { SEG_DWS.min(len.saturating_sub(st.got)) };
                if st.got + n_dw > len {
                    self.v("RT-FR-06", format!("{pfx}: {} data DWs for Length {len}", st.got + n_dw));
                }
                t.data.extend_from_slice(&sg.data[..n_dw.min(SEG_DWS)]);
                st.got += n_dw;
            }
            st.next_seg = (k + 1) % n;
            if sg.eop {
                if hd && st.got != len {
                    self.v("RT-FR-06", format!("{pfx}: TLP {:08x?} ended with {} of {len} data DWs", t.hdr, st.got));
                }
                if rx && sg.dvalid && hd && usize::from(sg.empty) + (len - (len.div_ceil(SEG_DWS) - 1) * SEG_DWS) != SEG_DWS {
                    self.v("RT-FR-07", format!("rx_st{k}_empty {} does not match the last slot of a Length-{len} TLP", sg.empty));
                }
                let t = st.open.take().expect("open");
                if rx {
                    self.rx_eop(&t);
                    self.rx_done.push(t);
                } else {
                    self.tx_eop(&t);
                    self.tx_done.push(t);
                }
            } else if hd && st.got >= len && st.got != 0 {
                self.v("RT-FR-06", format!("{pfx}: all {len} data DWs sent but eop is not asserted"));
            }
        }
        if rx && sops > 3 {
            self.v("RT-FR-09", format!("{sops} sop in one RX cycle (at most three, Tbl 57)"));
        }
        // RT-FR-10: no idle cycle inside a TX TLP while the IP is ready
        if !rx && started_open && !cyc.any_valid() && self.tx_high >= 3 {
            self.v("RT-FR-10", "tx: no valid segment between sop and eop in a cycle with tx_st_ready_o high".into());
        }
        *(if rx { &mut self.rx } else { &mut self.tx }) = st;
    }

    fn rx_sop(&mut self, t: &Tlp) {
        if !self.rx_done_all.iter().all(|&d| d) {
            self.v("RT-CR-06", format!("an RX TLP {:08x?} before the RX credit initialisation finished", t.hdr));
        }
        if let Some((c, h, d)) = credit::cost(t.hdr[0], t.data.len().max(usize::from(has_data(t.hdr[0])) * usize::from(tlp::length_dw(t.hdr[0])))) {
            for (k, need) in [(c, i64::from(h)), (credit::PD + c, i64::from(d))] {
                self.rx_used[k] += need;
                if !self.rx_inf[k] && self.rx_used[k] > self.rx_grant[k] {
                    self.v("RT-CR-05", format!("RX TLP {:08x?} overdraws counter {k}: {} used of {} granted", t.hdr, self.rx_used[k], self.rx_grant[k]));
                }
            }
        }
    }

    fn rx_eop(&mut self, t: &Tlp) {
        self.tl_checks(t, true);
        if has_data(t.hdr[0]) && t.data.len() * 4 > self.cfg_mps() {
            self.v("RT-ID-03", format!("RX payload {} bytes exceeds Max Payload Size {}", t.data.len() * 4, self.cfg_mps()));
        }
        // completions free their tag (the application owns the table; a completion nobody waits for is the application's concern)
        if tlp::typ(t.hdr[0]) == 0b01010 && t.hdr.len() >= 3 {
            let key = tag10(t.hdr[0], t.hdr[2] >> 8);
            if !self.outstanding.contains_key(&key) && self.outstanding.keys().any(|&o| o & 0xff == key & 0xff) {
                self.v("RT-ID-05", format!("a completion with tag {key:#x}: the request in flight has the same low 8 bits but other T9/T8 bits"));
            }
            if self.outstanding.contains_key(&key) {
                let bc = match (t.hdr[1] & 0xfff) as usize { 0 => 4096, n => n };
                if t.data.len() * 4 >= bc + (t.hdr[2] & 3) as usize || !has_data(t.hdr[0]) {
                    self.outstanding.remove(&key);
                }
            }
        }
    }

    /// The PCIe Base Specification TLP rules (RT-TL-01..08) on a completed TLP: requests are checked on their own and recorded
    /// for the completions that answer them; completions are checked against the request and as a Split Completion chain.
    fn tl_checks(&mut self, t: &Tlp, rx: bool) {
        let dw0 = t.hdr[0];
        let mut found = tlprules::check_request(&t.hdr);
        if matches!(tlp::typ(dw0), 0b01010 | 0b01011) {
            found.extend(if rx { self.trk_tx.on_completion(&t.hdr) } else { self.trk_rx.on_completion(&t.hdr) });
        } else if rx {
            self.trk_rx.on_request(&t.hdr);
        } else {
            self.trk_tx.on_request(&t.hdr);
        }
        for f in found {
            self.v(tl_rule(f.class), format!("{} TLP {:08x?}: {}", if rx { "RX" } else { "TX" }, t.hdr, f.msg));
        }
    }

    fn tx_sop(&mut self, t: &Tlp) {
        // RT-ID-01: the function in the requester / completer ID field (the IP supplies bus and device)
        let id = t.hdr.get(1).copied().unwrap_or(0) >> 16;
        let func = id & 7;
        if func >= u32::from(self.cfg.funcs) {
            self.v("RT-ID-01", format!("function {func} in the header ID field {id:#06x}: only {} function(s) enabled", self.cfg.funcs));
        }
    }

    fn tx_eop(&mut self, t: &Tlp) {
        let dw0 = t.hdr[0];
        let ty = tlp::typ(dw0);
        let len = usize::from(tlp::length_dw(dw0));
        self.tl_checks(t, false);
        if has_data(dw0) && len * 4 > self.cfg_mps() {
            self.v("RT-ID-03", format!("TX payload {} bytes exceeds Max Payload Size {}", len * 4, self.cfg_mps()));
        }
        if (ty == 0b00000 || ty == 0b00001) && !has_data(dw0) && len * 4 > self.last_cfg.mrrs.max(128) {
            self.v("RT-ID-03", format!("read request of {} bytes exceeds Max Read Request Size {}", len * 4, self.last_cfg.mrrs.max(128)));
        }
        // credits
        if !self.app.consume(dw0, t.data.len()) {
            let over: Vec<usize> = (0..6).filter(|&k| !self.app.infinite[k] && self.app.consumed[k] > self.app.granted[k] + self.cfg.credit_slack[usize::from(k >= credit::PD)]).collect();
            if !over.is_empty() {
                self.v("RT-CR-10", format!("a TLP {:08x?} was sent with counters {over:?} overdrawn (granted {:?}, consumed {:?})", t.hdr, self.app.granted, self.app.consumed));
            }
        }
        self.check_msi(t);
        if credit::class(dw0) == Some(1) && ty != 0b00100 {
            let key = tag10(dw0, t.hdr[1] >> 8);
            let wide = bit(dw0, 23) || bit(dw0, 19);
            if wide && !self.last_cfg.ten_bit_tag_en {
                self.v("RT-ID-04", format!("tag {key:#x} uses the 10-bit tag bits while 10-bit tag requests are not enabled (Device Control 2)"));
            }
            if self.outstanding.insert(key, 1).is_some() {
                self.v("RT-ID-02", format!("tag {key:#x} reused while its request is outstanding"));
            }
            // the low 8 bits of 8-bit and 10-bit tags must not be shared (683501 4.3.1.5)
            let low = key & 0xff;
            if self.outstanding.keys().any(|&o| o != key && o & 0xff == low && ((o >= 256) != (key >= 256))) {
                self.v("RT-ID-02", format!("tag {key:#x} shares its low 8 bits with an outstanding tag of the other kind"));
            }
        }
    }

    fn cfg_mps(&self) -> usize {
        self.last_cfg.mps.max(128)
    }

    fn check_msi(&mut self, t: &Tlp) {
        let dw0 = t.hdr[0];
        if tlp::typ(dw0) != 0 || tlp::fmt(dw0) & 2 == 0 || t.data.len() != 1 {
            return;
        }
        let c = self.last_cfg.clone();
        let addr = if t.hdr.len() == 4 { u64::from(t.hdr[2]) << 32 | u64::from(t.hdr[3]) } else { u64::from(t.hdr[2]) };
        if c.msi_addr == 0 || addr != c.msi_addr & !3 {
            return;
        }
        if !c.msi_en {
            self.v("RT-IN-05", format!("an MSI write to {addr:#x} while MSI is not enabled"));
        }
        let mask = (1u32 << c.mme) - 1;
        if (t.data[0] ^ u32::from(c.msi_data)) & 0xffff & !mask != 0 {
            self.v("RT-IN-04", format!("an MSI write with data {:#x}: outside the {} vector(s) enabled it differs from the base data {:#x}", t.data[0], 1u32 << c.mme, c.msi_data));
        }
        if ((c.msi_addr >> 32 == 0) != (t.hdr.len() == 3)) || t.data.len() != 1 {
            self.v("RT-IN-03", format!("an MSI write with a {}-DW header although the upper address is {:#x}", t.hdr.len(), c.msi_addr >> 32));
        }
    }

    fn ready(&mut self, s: &Sample) {
        self.last_cfg = s.cfg.clone();
        // RT-RD-01: valid drops within 16 cycles of ready falling
        if s.tx_ready {
            self.tx_low = 0;
            self.tx_high += 1;
        } else {
            self.tx_low += 1;
            self.tx_high = 0;
        }
        if s.tx.any_valid() && self.tx_low > 16 {
            self.v("RT-RD-01", format!("a TX segment valid {} cycles after tx_st_ready_o fell (at most 16)", self.tx_low));
        }
        if s.tx_ready && !(s.link_up && s.reset_n) {
            self.v("RT-RD-02", "tx_st_ready_o high while the link is down or the IP is in reset".into());
        }
        // RT-RD-03: rx_st_ready_i is tied high
        if s.reset_n && !s.rx_ready && self.rx_ready_seen {
            self.v("RT-RD-03", "rx_st_ready_i low: it must be tied high (683501 4.3.1.3)".into());
        }
        if s.rx_ready {
            self.rx_ready_seen = true;
        }
    }

    fn rx_credits(&mut self, s: &Sample) {
        for k in 0..6 {
            let init = s.rx_init[k];
            if s.rx_ack[k] && !self.rx_init_prev[k] {
                self.v("RT-CR-01", format!("rx credit counter {k}: init_ack without init"));
            }
            if init && s.rx_ack[k] {
                self.rx_acked[k] = true;
            }
            if s.rx_update[k] {
                if init && !self.rx_acked[k] && !self.rx_ack_prev[k] {
                    self.v("RT-CR-02", format!("rx credit counter {k}: update before init_ack"));
                }
                if init || self.rx_done_all[k] {
                    if s.rx_cnt[k] == 0 && init {
                        self.rx_inf[k] = true;
                    }
                    self.rx_grant[k] += i64::from(s.rx_cnt[k]);
                    self.rx_total[k] += i64::from(s.rx_cnt[k]);
                }
                self.rx_last_update[k] = self.cycle;
            }
            if self.rx_init_prev[k] && !init {
                if self.cycle - self.rx_last_update[k] < INIT_GAP && self.rx_last_update[k] != 0 {
                    self.v("RT-CR-03", format!("rx credit counter {k}: init fell {} cycle(s) after the last update (at least 2 apart)", self.cycle - self.rx_last_update[k]));
                }
                if !self.rx_inf[k] && self.rx_total[k] < self.cfg.min_grant {
                    self.v("RT-CR-04", format!("rx credit counter {k}: only {} credits granted at initialisation (the IP halts below 32)", self.rx_total[k]));
                }
                self.rx_done_all[k] = true;
                self.rx_acked[k] = false;
            }
            self.rx_ack_prev[k] = s.rx_ack[k];
            self.rx_init_prev[k] = init;
        }
    }

    fn tx_credits(&mut self, s: &Sample) {
        for k in 0..6 {
            let init = s.tx_init[k];
            if s.tx_ack[k] && !init {
                self.v("RT-CR-09", format!("tx credit counter {k}: init_ack while init is low"));
            }
            if init && s.tx_ack[k] {
                self.tx_acked[k] = true;
            }
            if s.tx_update[k] {
                if init && !self.tx_acked[k] && !self.tx_ack_prev[k] {
                    self.v("RT-CR-07", format!("tx credit counter {k}: update_o before the application's init_ack"));
                }
                self.app.update(k, s.tx_cnt[k], init);
                self.tx_last_update[k] = self.cycle;
            }
            if self.tx_init_prev[k] && !init {
                if self.cycle - self.tx_last_update[k] < INIT_GAP {
                    self.v("RT-CR-08", format!("tx credit counter {k}: init_o fell {} cycle(s) after the last update_o (at least 2 apart)", self.cycle - self.tx_last_update[k]));
                }
                self.tx_acked[k] = false;
            }
            self.tx_ack_prev[k] = s.tx_ack[k];
            self.tx_init_prev[k] = init;
        }
    }

    fn irq(&mut self, s: &Sample) {
        for f in 0..8 {
            let (now, was) = (bit(u32::from(s.app_int), f), bit(u32::from(self.int_prev), f));
            if now != was {
                // RT-IN-01: the previous value must have been held until app_int_ready_o
                if self.int_pending[f as usize] {
                    self.v("RT-IN-01", format!("app_int_i[{f}] changed again before app_int_ready_o[{f}] acknowledged the last value"));
                }
                self.int_pending[f as usize] = true;
                if now && s.cfg.msi_en {
                    self.v("RT-IN-02", format!("legacy INTx for PF {f} requested while MSI is enabled"));
                }
            } else if bit(u32::from(s.app_int_ready), f) && self.int_pending[f as usize] {
                self.int_pending[f as usize] = false;
            }
        }
        self.int_prev = s.app_int;
    }

    fn reconfig(&mut self, s: &Sample) {
        // the request is accepted in a cycle with read high and waitrequest low
        let accepted = s.rc_read && !s.rc_wait;
        if self.rc_read_prev && self.rc_wait_prev && !s.rc_read {
            self.v("RT-RC-01", "hip_reconfig_read_i dropped while hip_reconfig_waitrequest_o was high: the request must be held until accepted".into());
        }
        if accepted && self.rc_busy && !s.rc_valid {
            self.v("RT-RC-02", "a hip_reconfig read was issued before the data of the previous one was returned (the interface is not pipelined)".into());
        }
        if s.rc_valid {
            if !self.rc_busy {
                self.v("RT-RC-03", "hip_reconfig_readdatavalid_o without an accepted read".into());
            }
            self.rc_busy = false;
        }
        if accepted {
            self.rc_busy = true;
        }
        self.rc_read_prev = s.rc_read;
        self.rc_wait_prev = s.rc_wait;
    }

    fn flr(&mut self, s: &Sample) {
        for f in 0..8u8 {
            let i = usize::from(f);
            let (rcvd, done) = (bit(u32::from(s.flr_rcvd), u32::from(f)), bit(u32::from(s.flr_completed), u32::from(f)));
            let was = bit(u32::from(self.flr_prev), u32::from(f));
            if rcvd && !was {
                self.flr_since[i] = Some(self.cycle);
                self.flr_rcvd_since[i] = self.cycle;
                self.flr_open[i] = true;
            }
            if rcvd && self.cycle - self.flr_rcvd_since[i] >= self.cfg.flr_pulse_max {
                self.v("RT-FL-02", format!("flr_rcvd_pf_o[{f}] high for more than {} cycles: it is a pulse", self.cfg.flr_pulse_max));
            }
            if done {
                let first = !was_done(self.flr_done_since[i]);
                if first {
                    self.flr_done_since[i] = self.cycle;
                }
                if self.cycle - self.flr_done_since[i] >= self.cfg.flr_done_max {
                    self.v("RT-FL-03", format!("flr_completed_pf_i[{f}] high for more than {} cycles: a one-cycle pulse", self.cfg.flr_done_max));
                }
                if first && !self.flr_open[i] {
                    self.v("RT-FL-04", format!("flr_completed_pf_i[{f}] without a pending FLR"));
                }
                self.flr_open[i] = false;
                self.flr_since[i] = None;
            } else {
                self.flr_done_since[i] = 0;
            }
            if let Some(c) = self.flr_since[i]
                && self.cycle - c > self.cfg.flr_limit
            {
                self.v("RT-FL-01", format!("PF {f} FLR not completed within {} cycles of flr_rcvd_pf_o", self.cfg.flr_limit));
                self.flr_since[i] = None;
            }
        }
        self.flr_prev = s.flr_rcvd;
    }
}

fn was_done(since: u64) -> bool {
    since != 0
}

/// The 10-bit tag of a request or completion: T9 = DW0 bit 23, T8 = DW0 bit 19, bits 7:0 from the tag field.
pub fn tag10(dw0: u32, dw1_or_2_shifted: u32) -> u16 {
    (u16::from(bit(dw0, 23)) << 9) | (u16::from(bit(dw0, 19)) << 8) | (dw1_or_2_shifted & 0xff) as u16
}
