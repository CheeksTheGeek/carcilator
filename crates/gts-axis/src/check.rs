// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The protocol checker of the GTS AXI Streaming IP interfaces: every rule of `docs/ref/intel_gts_rules.md` as an executable assertion, evaluated once per `p0_axi_st_clk` edge on a
//! [`Sample`] of the whole user-facing interface. A violation names its rule ID, the cycle and what was seen; rules flagged `[I]` in the document (the guide leaves a point open) set
//! `Violation::inferred`. `tests/rules_gate.rs` ties [`RULES`], the document's table and the negative tests together.

use crate::credit::{self, AppCredits};
use crate::{data_dws, decode_header, has_data, reserved_nonzero, tlp, Beat, Side, Tlp, Unpacker, HDR_BYTES};
use pcie4_axis::tlprules::{self, Class, CplTracker};
use std::collections::HashSet;

/// (rule ID, who: `A` application, `M` model, `AM` both).
pub const RULES: &[(&str, &str)] = &[
    ("GT-AX-01", "AM"), ("GT-AX-02", "AM"), ("GT-AX-03", "AM"), ("GT-AX-04", "AM"), ("GT-AX-05", "AM"), ("GT-AX-06", "A"), ("GT-AX-07", "AM"),
    ("GT-RX-01", "M"), ("GT-RD-01", "M"),
    ("GT-CR-01", "M"), ("GT-CR-02", "M"), ("GT-CR-03", "M"), ("GT-CR-04", "A"),
    ("GT-ID-01", "A"), ("GT-ID-02", "A"), ("GT-ID-03", "A"),
    ("GT-FL-01", "M"), ("GT-FL-02", "A"), ("GT-FL-03", "A"), ("GT-FL-04", "A"), ("GT-FL-05", "M"),
    ("GT-CS-01", "M"), ("GT-CS-02", "A"), ("GT-CS-03", "M"),
    ("GT-ST-01", "M"), ("GT-ST-02", "M"), ("GT-SH-01", "M"),
    ("GT-RS-01", "A"), ("GT-RS-02", "M"), ("GT-RS-03", "A"),
    ("GT-TL-01", "AM"), ("GT-TL-02", "AM"), ("GT-TL-03", "AM"), ("GT-TL-04", "AM"), ("GT-TL-05", "AM"), ("GT-TL-06", "AM"), ("GT-TL-07", "AM"), ("GT-TL-08", "AM"),
];

/// Rules whose statement rests on an `[I]` in the document.
pub const INFERRED: &[&str] = &["GT-AX-06", "GT-CR-03", "GT-CR-04", "GT-FL-05", "GT-ID-03", "GT-ST-01", "GT-RS-02"];

/// The GT-TL rule of a PCIe Base Specification finding (`pcie4_axis::tlprules`).
fn tl_rule(c: Class) -> &'static str {
    match c {
        Class::Be => "GT-TL-01",
        Class::Addr => "GT-TL-02",
        Class::IoCfg => "GT-TL-03",
        Class::Atomic => "GT-TL-04",
        Class::Msg => "GT-TL-05",
        Class::CplFields => "GT-TL-06",
        Class::Split => "GT-TL-07",
        Class::CplVsReq => "GT-TL-08",
    }
}

/// Valid CSR address ranges (guide Tbl 89): the control, debug and performance registers, the Root Port interrupt status and PTM registers, the four PF configuration spaces.
pub const CSR_RANGES: &[(u32, u32)] = &[(0x0_0000, 0x0_0bff), (0x1_414c, 0x1_415b), (0x1_41a0, 0x1_41af), (0x8_0000, 0x8_3fff)];

/// Is `addr` inside the register map of Tbl 89?
pub fn csr_in_map(addr: u32) -> bool {
    CSR_RANGES.iter().any(|&(lo, hi)| addr >= lo && addr <= hi)
}

/// `FLR` bound in cycles (PCIe Base 6.0 6.6.2: 100 ms) of the checker; `CHECK_ABYTES` is the width of the datapath.
pub const FLR_LIMIT_100MS_AT_250MHZ: u64 = 25_000_000;
/// GT-FL-05 `[I]`: cycles after an FLR notification during which a TLP already queued may still reach the application.
pub const FLR_DISCARD_GRACE: u64 = 64;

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

/// One AXI4-Stream channel at an edge.
#[derive(Clone, Debug, Default)]
pub struct Axi {
    pub valid: bool,
    pub ready: bool,
    pub beat: Beat,
}

/// The AXI4-Lite CSR responder interface at an edge (only what the rules look at).
#[derive(Clone, Debug, Default)]
pub struct Csr {
    pub awvalid: bool,
    pub awready: bool,
    pub awaddr: u32,
    pub wvalid: bool,
    pub wready: bool,
    pub bvalid: bool,
    pub bready: bool,
    pub bresp: u8,
    pub arvalid: bool,
    pub arready: bool,
    pub araddr: u32,
    pub rvalid: bool,
    pub rready: bool,
    pub rdata: u32,
    pub rresp: u8,
}

/// Everything the checker looks at, sampled at one edge.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub rx: Axi,
    pub tx: Axi,
    /// `x_*`: X / Z seen on the control signals of the channel (valid, ready, last, keep).
    pub x_rx: bool,
    pub x_tx: bool,
    pub crdt_valid: bool,
    pub crdt_data: u32,
    pub link_up: bool,
    pub dl_up: bool,
    pub ltssm: u8,
    pub reset_status_n: bool,
    pub perst_n: bool,
    pub ninit_done: bool,
    pub cold_rst_n: bool,
    pub cold_ack_n: bool,
    pub warm_rst_n: bool,
    pub warm_ack_n: bool,
    pub syspll_locked: bool,
    pub flr_rcvd_valid: bool,
    pub flr_rcvd_data: u32,
    pub flr_cmpl_valid: bool,
    pub flr_cmpl_data: u32,
    pub flr_cmpl_ready: bool,
    pub csr: Csr,
    /// The configuration the shell holds (Device Control: Max Payload Size, Max Read Request Size in bytes), as the application can read it through the CSR interface.
    pub mps: Option<usize>,
    pub mrrs: Option<usize>,
    /// The control shadow interface (guide 6.6, only with the interface enabled): `tvalid` and `tdata[39:0]`.
    pub shadow_valid: bool,
    pub shadow_data: u64,
}

#[derive(Clone, Debug)]
pub struct CheckCfg {
    /// Bytes per beat (`a/8`).
    pub abytes: usize,
    pub funcs: u8,
    pub sriov: bool,
    pub vfs: [u16; 8],
    /// BARs the configuration enables: bit k = BAR k (0..5), bit 7 = Expansion ROM.
    pub bars: u8,
    pub flr_limit: u64,
    pub spec_rev: pcie_rev::SpecRev,
    pub rcb: u32,
    /// GT-CR-04 `[I]`: header / data credits the IP's TX FIFO may take beyond the limit.
    pub credit_slack: [u32; 2],
    /// The reset sequence: the application holds a reset until its acknowledgement (GT-RS-03) only when it uses the handshake.
    pub reset_handshake: bool,
}

impl CheckCfg {
    pub fn new(abytes: usize) -> Self {
        CheckCfg { abytes, funcs: 1, sriov: false, vfs: [0; 8], bars: 0b1, flr_limit: FLR_LIMIT_100MS_AT_250MHZ, spec_rev: pcie_rev::SpecRev::V6_0, rcb: 64, credit_slack: [8, 64], reset_handshake: true }
    }
}

/// One direction's stream state.
#[derive(Default)]
struct Chan {
    prev: Option<Axi>,
    bytes: usize,
    first: Vec<u8>,
    un: Unpacker,
}

pub struct Checker {
    cfg: CheckCfg,
    cycle: u64,
    out: Vec<Violation>,
    rx: Chan,
    tx: Chan,
    pub tx_done: Vec<Tlp>,
    pub rx_done: Vec<Tlp>,
    trk_tx: CplTracker,
    trk_rx: CplTracker,
    tags: HashSet<u16>,
    app: AppCredits,
    crdt_seen: [bool; 6],
    crdt_last: [Option<u32>; 6],
    /// Categories whose first limit was the "infinite" encoding (all ones of the counter width: Completion credits the IP advertises as infinite): not credit-checked.
    crdt_inf: [bool; 6],
    flr_pending: Vec<((u8, u16, bool), u64, bool)>,
    shadow_last: Option<u64>,
    shadow_prev: bool,
    flr_prev: bool,
    cmpl_prev: bool,
    prev: Option<Sample>,
    csr_wr_open: bool,
    csr_rd_open: bool,
    csr_rd_addr: u32,
    csr_wr_addr: u32,
    cold_seen_low: bool,
    warm_seen_low: bool,
    cold_ack_prev: bool,
    warm_ack_prev: bool,
}

impl Checker {
    pub fn new(cfg: CheckCfg) -> Self {
        let rcb = cfg.rcb;
        Checker {
            cfg,
            cycle: 0,
            out: Vec::new(),
            rx: Chan::default(),
            tx: Chan::default(),
            tx_done: Vec::new(),
            rx_done: Vec::new(),
            trk_tx: CplTracker::new(rcb, false),
            trk_rx: CplTracker::new(rcb, true),
            tags: HashSet::new(),
            app: AppCredits::default(),
            crdt_seen: [false; 6],
            crdt_last: [None; 6],
            crdt_inf: [false; 6],
            flr_pending: Vec::new(),
            shadow_last: None,
            shadow_prev: false,
            flr_prev: false,
            cmpl_prev: false,
            prev: None,
            csr_wr_open: false,
            csr_rd_open: false,
            csr_rd_addr: 0,
            csr_wr_addr: 0,
            cold_seen_low: false,
            warm_seen_low: false,
            cold_ack_prev: true,
            warm_ack_prev: true,
        }
    }

    pub fn cfg(&self) -> &CheckCfg {
        &self.cfg
    }

    pub fn violations(&self) -> &[Violation] {
        &self.out
    }

    pub fn take(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.out)
    }

    fn v(&mut self, rule: &'static str, msg: String) {
        if self.cfg.spec_rev != pcie_rev::SpecRev::V6_0 && !pcie_rev::applies(rule, self.cfg.spec_rev) {
            return;
        }
        self.out.push(Violation { rule, cycle: self.cycle, msg, inferred: INFERRED.contains(&rule) });
    }

    /// One `p0_axi_st_clk` edge.
    pub fn edge(&mut self, s: &Sample) {
        self.tx_done.clear();
        self.rx_done.clear();
        if s.x_tx || s.x_rx {
            self.v("GT-AX-07", format!("X/Z on the control signals of the {} channel", if s.x_tx { "TX" } else { "RX" }));
        }
        self.channel(&s.rx, true, s);
        self.channel(&s.tx, false, s);
        self.credits(s);
        self.flr(s);
        self.csr(s);
        self.status(s);
        self.shadow(s);
        self.resets(s);
        self.prev = Some(s.clone());
        self.cycle += 1;
    }

    fn channel(&mut self, a: &Axi, rx: bool, s: &Sample) {
        let name = if rx { "RX" } else { "TX" };
        let abytes = self.cfg.abytes;
        let full = if abytes >= 64 { u64::MAX } else { (1u64 << abytes) - 1 };
        let prev = if rx { self.rx.prev.take() } else { self.tx.prev.take() };
        // GT-AX-01: a beat that was not accepted stays on the bus until it is
        if let Some(p) = &prev && p.valid && !p.ready {
            let same = a.valid && p.beat.tkeep == a.beat.tkeep && p.beat.tlast == a.beat.tlast
                && (0..abytes).all(|i| p.beat.tkeep >> i & 1 == 0 || p.beat.tdata.get(i) == a.beat.tdata.get(i));
            if !same {
                self.v("GT-AX-01", format!("{name}: the beat of the previous cycle was not accepted (tready low) and changed or was withdrawn"));
            }
        }
        if rx {
            self.rx.prev = Some(a.clone());
        } else {
            self.tx.prev = Some(a.clone());
        }
        if !a.valid {
            return;
        }
        let k = a.beat.tkeep;
        if k == 0 || k & (k.wrapping_add(1)) != 0 && k != u64::MAX {
            self.v("GT-AX-02", format!("{name}: tkeep {k:#x} is not contiguous from byte 0 (sparse tkeep is not allowed)"));
        } else if !a.beat.tlast && k != full {
            self.v("GT-AX-02", format!("{name}: tkeep {k:#x} has invalid bytes outside the tlast cycle"));
        }
        if !a.ready {
            return;
        }
        // an accepted beat
        let n = if k == u64::MAX { abytes.min(64) } else { (k.count_ones() as usize).min(abytes) };
        let ch = if rx { &mut self.rx } else { &mut self.tx };
        if ch.bytes == 0 {
            ch.first = a.beat.tdata.iter().copied().take(n).collect();
        } else if ch.first.len() < HDR_BYTES {
            let need = HDR_BYTES - ch.first.len();
            ch.first.extend(a.beat.tdata.iter().copied().take(n.min(need)));
        }
        ch.bytes += n;
        let un_done = ch.un.push(&a.beat);
        if !a.beat.tlast {
            return;
        }
        let total = std::mem::take(&mut ch.bytes);
        let first = std::mem::take(&mut ch.first);
        if total < HDR_BYTES || first.len() < HDR_BYTES {
            self.v("GT-AX-03", format!("{name}: a TLP of {total} bytes ends before the 32-byte header is complete (Tbl 23)"));
            return;
        }
        let (hdr, side) = decode_header(&first);
        let dw0 = hdr[0];
        let want = HDR_BYTES + 4 * data_dws(dw0);
        let digest = tlp::td(dw0) as usize * 4;
        if total != want && total != want + digest {
            self.v("GT-AX-04", format!("{name}: TLP {hdr:08x?} of {total} bytes: the 32-byte header and Length {} DW of data make {want}", data_dws(dw0)));
        }
        if reserved_nonzero(&first) {
            self.v("GT-AX-05", format!("{name}: reserved bits of the 32-byte header are not zero ({first:02x?})"));
        }
        if !side.prefix_present && (first[16] | first[17] | first[18] | first[19] & 0x1f) != 0 {
            self.v("GT-AX-06", format!("{name}: Prefix / Prefix Type are not zero while Prefix Present is 0"));
        }
        let Some((t, _)) = un_done else { return };
        if rx {
            self.rx_sideband(&side);
            self.rx_done.push(t.clone());
        } else {
            self.tx_sideband(&side, &t, s);
            self.tx_done.push(t.clone());
        }
        self.tl_checks(&t, rx);
    }

    /// GT-RX-01: the BAR number, function number and slot number of a received TLP name something that exists (Tbl 23, 4.8.3 / 4.8.4).
    fn rx_sideband(&mut self, side: &Side) {
        let bar_ok = matches!(side.bar, 0..=5 | 7) && (self.cfg.bars >> if side.bar == 7 { 7 } else { side.bar } & 1) != 0;
        let fn_ok = side.pf < self.cfg.funcs && (!side.vf_active || self.cfg.sriov && side.vf < self.cfg.vfs[usize::from(side.pf)]);
        if !bar_ok || !fn_ok || side.slot != 0 {
            self.v("GT-RX-01", format!("RX sideband: BAR {} PF {} VF {} (active {}) slot {}: not an enabled BAR / function, or a slot number other than 0 without a switch", side.bar, side.pf, side.vf, side.vf_active, side.slot));
        }
    }

    fn tx_sideband(&mut self, side: &Side, t: &Tlp, s: &Sample) {
        let dw0 = t.hdr[0];
        if side.pf >= self.cfg.funcs || (side.vf_active && (!self.cfg.sriov || side.vf >= self.cfg.vfs[usize::from(side.pf.min(7))])) {
            self.v("GT-ID-01", format!("TX header names PF {} VF {} (active {}): enabled PFs {}, SR-IOV {}", side.pf, side.vf, side.vf_active, self.cfg.funcs, self.cfg.sriov));
        }
        let ty = tlp::typ(dw0);
        let len = usize::from(tlp::length_dw(dw0));
        // a function in FLR has had its configuration space reset (Max Payload / Read Request back to 128): what the application already had in flight is not held to the new values
        let in_flr = self.flr_pending.iter().any(|p| !p.0.2 && p.0.0 == side.pf);
        if has_data(dw0) && !in_flr && let Some(m) = s.mps && data_dws(dw0) * 4 > m {
            self.v("GT-ID-03", format!("TX payload {} bytes exceeds Max Payload Size {m}", data_dws(dw0) * 4));
        }
        if (ty == 0 || ty == 1) && !has_data(dw0) && !in_flr && let Some(m) = s.mrrs && len.max(1) * 4 > m {
            self.v("GT-ID-03", format!("read request of {} bytes exceeds Max Read Request Size {m}", len.max(1) * 4));
        }
        // credits (GT-CR-04): the application transmits only against credits the link partner granted
        if let Some((c, _, _)) = credit::cost(dw0, t.data.len()) {
            self.app.consume(dw0, t.data.len());
            for k in [c, credit::PD + c] {
                if let Some(av) = self.app.avail(k)
                    && !self.crdt_inf[k]
                    && av >= credit::modulus(k) / 2
                    && credit::modulus(k) - av > self.cfg.credit_slack[usize::from(k >= credit::PD)]
                {
                    self.v("GT-CR-04", format!("TLP {:08x?} accepted with counter {k} overdrawn (limit {:?}, consumed {})", t.hdr, self.app.limit[k], self.app.consumed[k]));
                }
            }
        }
        // non-posted requests: a tag is not reused while it is outstanding (GT-ID-02)
        if matches!(ty, 0b00000 | 0b00001) && !has_data(dw0) || matches!(ty, 0b00010 | 0b00100 | 0b00101 | 0b01100..=0b01110) {
            let tag = tlprules::tag10(&t.hdr);
            if !self.tags.insert(tag) {
                self.v("GT-ID-02", format!("non-posted request with tag {tag:#x} while that tag is outstanding"));
            }
        }
    }

    fn tl_checks(&mut self, t: &Tlp, rx: bool) {
        let dw0 = t.hdr[0];
        let mut found = tlprules::check_request_at(&t.hdr, self.cfg.spec_rev);
        if matches!(tlp::typ(dw0), 0b01010 | 0b01011) {
            found.extend(if rx { self.trk_tx.on_completion(&t.hdr) } else { self.trk_rx.on_completion(&t.hdr) });
            if rx && t.hdr.len() >= 3 {
                // a Completion's tag is in DW2 [15:8] (T9 / T8 in DW0 as in a request); the request's tag is free again once its last Completion has arrived
                let tag = u16::from(t.hdr[0] >> 23 & 1 != 0) << 9 | u16::from(t.hdr[0] >> 19 & 1 != 0) << 8 | (t.hdr[2] >> 8 & 0xff) as u16;
                // the Byte Count counts the bytes still to come including this Completion's: this one is the last when it carries them all (or no data)
                let bc = match t.hdr[1] & 0xfff {
                    0 => 4096,
                    n => n as usize,
                };
                let carried = (data_dws(t.hdr[0]) * 4).saturating_sub((t.hdr[2] & 3) as usize);
                if !has_data(t.hdr[0]) || bc <= carried {
                    self.tags.remove(&tag);
                }
            }
        } else if rx {
            self.trk_rx.on_request(&t.hdr);
        } else {
            self.trk_tx.on_request(&t.hdr);
        }
        for f in found {
            self.v(tl_rule(f.class), format!("{} TLP {:08x?}: {}", if rx { "RX" } else { "TX" }, t.hdr, f.msg));
        }
    }

    fn credits(&mut self, s: &Sample) {
        if s.crdt_valid {
            let (ty, val) = ((s.crdt_data >> 16 & 7) as u8, s.crdt_data & 0xffff);
            match credit::counter_of_idx(ty) {
                None => self.v("GT-CR-02", format!("txcrdt credit type {ty:#05b} is reserved")),
                Some(k) => {
                    let m = credit::modulus(k);
                    let v = val % m;
                    if let Some(last) = self.crdt_last[k] {
                        // GT-CR-01: only an increase is reported (modulo the counter width)
                        if v == last || (v.wrapping_sub(last) % m) > m / 2 {
                            self.v("GT-CR-01", format!("txcrdt type {ty:#05b}: limit {v:#x} reported although the last one was {last:#x} (only an increase is reported)"));
                        }
                    }
                    if self.crdt_last[k].is_none() {
                        self.crdt_inf[k] = v == m - 1;
                    }
                    self.crdt_last[k] = Some(v);
                    self.crdt_seen[k] = true;
                    self.app.limit[k] = Some(v);
                }
            }
        }
        // GT-CR-03 `[I]`: the initial credits of every category are reported before the IP takes a TLP
        if s.tx.ready && s.tx.valid && !self.crdt_seen.iter().all(|x| *x) {
            self.v("GT-CR-03", format!("tready high with TX valid before every credit category was reported (seen {:?})", self.crdt_seen));
        }
    }

    fn flr(&mut self, s: &Sample) {
        if s.flr_rcvd_valid {
            let d = s.flr_rcvd_data;
            let (pf, vf, isvf) = ((d & 7) as u8, (d >> 3 & 0x7ff) as u16, d >> 14 & 1 != 0);
            if self.flr_prev || d >> 15 != 0 || pf >= self.cfg.funcs || isvf && (!self.cfg.sriov || vf >= self.cfg.vfs[usize::from(pf.min(7))]) {
                self.v("GT-FL-01", format!("flrrcvd: tdata {d:#x} (PF {pf} VF {vf} VF-active {isvf}): a one-cycle pulse naming an existing function, reserved bits zero"));
            }
            self.flr_pending.push(((pf, if isvf { vf } else { 0 }, isvf), self.cycle, false));
        }
        self.flr_prev = s.flr_rcvd_valid;
        let limit = self.cfg.flr_limit;
        let now = self.cycle;
        let late: Vec<_> = self.flr_pending.iter().filter(|p| now - p.1 > limit && !p.2).map(|p| p.0).collect();
        for k in late {
            self.v("GT-FL-03", format!("FLR of PF {} VF {} (VF-active {}) not completed within {limit} cycles", k.0, k.1, k.2));
            for p in self.flr_pending.iter_mut().filter(|p| p.0 == k) {
                p.2 = true;
            }
        }
        if s.flr_cmpl_valid {
            let d = s.flr_cmpl_data;
            let key = ((d & 7) as u8, if d >> 14 & 1 != 0 { (d >> 3 & 0x7ff) as u16 } else { 0 }, d >> 14 & 1 != 0);
            if self.cmpl_prev && s.flr_cmpl_ready {
                // a pulse held for a second cycle is one violation, not a second completion
                self.v("GT-FL-02", "flrcmpl_tvalid high for more than one cycle (the guide: valid for one clock cycle)".into());
            } else if let Some(i) = self.flr_pending.iter().position(|p| p.0 == key) {
                self.flr_pending.remove(i);
            } else {
                self.v("GT-FL-04", format!("flrcmpl for PF {} VF {} (VF-active {}): no FLR of that function is pending", key.0, key.1, key.2));
            }
        }
        self.cmpl_prev = s.flr_cmpl_valid && s.flr_cmpl_ready;
        // GT-FL-05 `[I]`: PF 0 in FLR receives nothing after the grace period (the IP discards posted requests and answers non-posted ones with UR)
        let pf0_in_flr = self.flr_pending.iter().any(|p| !p.0.2 && p.0.0 == 0 && now - p.1 > FLR_DISCARD_GRACE);
        if pf0_in_flr {
            for t in std::mem::take(&mut self.rx_done) {
                self.v("GT-FL-05", format!("RX TLP {:08x?} delivered for PF 0 while its FLR is pending", t.hdr));
            }
        }
    }

    fn csr(&mut self, s: &Sample) {
        let c = &s.csr;
        // GT-CS-02: valid / address / data are held until the handshake
        if let Some(p) = self.prev.as_ref().map(|p| p.csr.clone()) {
            if p.arvalid && !p.arready && (!c.arvalid || c.araddr != p.araddr) {
                self.v("GT-CS-02", "araddr / arvalid changed before arready".into());
            }
            if p.awvalid && !p.awready && (!c.awvalid || c.awaddr != p.awaddr) {
                self.v("GT-CS-02", "awaddr / awvalid changed before awready".into());
            }
        }
        // responses: one per accepted request; the code from the register map (Tbl 89)
        if c.arvalid && c.arready {
            self.csr_rd_open = true;
            self.csr_rd_addr = c.araddr;
        }
        if c.rvalid {
            if !self.csr_rd_open && !(c.arvalid && c.arready) {
                self.v("GT-CS-03", "rvalid without an accepted read".into());
            }
            let addr = if self.csr_rd_open { self.csr_rd_addr } else { c.araddr };
            let want = if csr_in_map(addr) { 0 } else { 3 };
            if c.rresp != want || (want == 3 && c.rdata != 0) {
                self.v("GT-CS-01", format!("read {addr:#x}: rresp {} rdata {:#x}: inside the register map OKAY (00), beyond it DECERR (11) with all-zero data", c.rresp, c.rdata));
            }
            if c.rready {
                self.csr_rd_open = false;
            }
        }
        if c.awvalid && c.awready {
            self.csr_wr_open = true;
            self.csr_wr_addr = c.awaddr;
        }
        if c.bvalid {
            if !self.csr_wr_open && !(c.awvalid && c.awready) {
                self.v("GT-CS-03", "bvalid without an accepted write".into());
            }
            let addr = if self.csr_wr_open { self.csr_wr_addr } else { c.awaddr };
            let want = if csr_in_map(addr) { 0 } else { 3 };
            if c.bresp != want {
                self.v("GT-CS-01", format!("write {addr:#x}: bresp {}: inside the register map OKAY (00), beyond it DECERR (11)", c.bresp));
            }
            if c.bready {
                self.csr_wr_open = false;
            }
        }
    }

    fn status(&mut self, s: &Sample) {
        if (s.link_up && !s.dl_up) || (s.link_up && !matches!(s.ltssm, 0x0d..=0x12 | 0x20..=0x23)) {
            self.v("GT-ST-01", format!("linkup {} dlup {} ltssm {:#04x}: linkup implies dlup and an L0 / recovery LTSSM state", s.link_up, s.dl_up, s.ltssm));
        }
        if s.reset_status_n && (!s.perst_n || s.ninit_done) {
            self.v("GT-ST-02", format!("reset_status_n high while PERST# is {} / ninit_done {}", if s.perst_n { "released" } else { "asserted" }, s.ninit_done));
        }
        // GT-RD-01: no TLP is accepted while the link is not up
        if s.tx.ready && !s.link_up {
            self.v("GT-RD-01", "tx_tready high while the link is down (the LTSSM is not ready)".into());
        }
    }

    /// GT-SH-01: a control shadow update is one cycle and reports a change of the monitored fields (Tbl 74 [39:20]) since the last update.
    fn shadow(&mut self, s: &Sample) {
        if s.shadow_valid {
            let fields = s.shadow_data >> 20;
            if self.shadow_prev || self.shadow_last == Some(fields) {
                self.v("GT-SH-01", format!("ctrlshadow update {:#012x}: {} (one cycle, only when a monitored field changed)", s.shadow_data, if self.shadow_prev { "held for a second cycle" } else { "nothing changed since the last update" }));
            }
            self.shadow_last = Some(fields);
        }
        self.shadow_prev = s.shadow_valid;
    }

    fn resets(&mut self, s: &Sample) {
        let Some(p) = self.prev.clone() else { return };
        // GT-RS-01: the System PLL is locked before a reset is asserted (Tbl 63)
        if (p.cold_rst_n && !s.cold_rst_n || p.warm_rst_n && !s.warm_rst_n) && !s.syspll_locked {
            self.v("GT-RS-01", "a subsystem reset was asserted while the System PLL was not locked (i_ss_vccl_syspll_locked low)".into());
        }
        // GT-RS-02 `[I]`: an acknowledgement (active low) appears only for a reset that is asserted
        if !s.cold_ack_n && self.cold_ack_prev && s.cold_rst_n && p.cold_rst_n {
            self.v("GT-RS-02", "cold_rst_ack_n asserted without cold_rst_n".into());
        }
        if !s.warm_ack_n && self.warm_ack_prev && s.warm_rst_n && p.warm_rst_n {
            self.v("GT-RS-02", "warm_rst_ack_n asserted without warm_rst_n".into());
        }
        self.cold_ack_prev = s.cold_ack_n;
        self.warm_ack_prev = s.warm_ack_n;
        // GT-RS-03: the application holds a reset asserted until the acknowledgement
        if self.cfg.reset_handshake {
            if !p.cold_rst_n && s.cold_rst_n && p.cold_ack_n {
                self.v("GT-RS-03", "cold_rst_n released before cold_rst_ack_n asserted".into());
            }
            if !p.warm_rst_n && s.warm_rst_n && p.warm_ack_n {
                self.v("GT-RS-03", "warm_rst_n released before warm_rst_ack_n asserted".into());
            }
        }
        self.cold_seen_low |= !s.cold_rst_n;
        self.warm_seen_low |= !s.warm_rst_n;
    }

    /// End of the run: a TLP the interface left open is the model's / the application's.
    pub fn finish(&mut self) {
        for (n, c) in [("RX", &self.rx), ("TX", &self.tx)] {
            if c.bytes != 0 {
                self.out.push(Violation { rule: "GT-AX-04", cycle: self.cycle, msg: format!("{n}: a TLP of {} bytes is open at the end of the run (no tlast)", c.bytes), inferred: false });
            }
        }
    }
}
