// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The receive path of the Hard IP in TL / TLP Bypass mode, shared by the four Bypass shells (R-tile Upstream / Downstream, F-tile Upstream / Downstream): what the IP does with each TLP that
//! arrives from the link before the application sees it (Appendix D of both guides; R-tile 683501 3.3.4.3 .. 3.3.4.5, F-tile 683140 3.3.4.3 .. 3.3.4.5).
//!
//! * [`BpRx`] decides (`pcie4_axis::bypass::decide`): a TLP that Appendix D forwards goes to the application (with its digest removed when the Strip ECRC option is on), the others are
//!   consumed or, when malformed, dropped: "In TL Bypass mode, a malformed TLP is dropped in the R-Tile IP for PCIe and its event is logged in the AER capability registers. R-Tile also notifies
//!   you of this event by asserting the serr_out_o signal" (3.3.4.4); an ECRC error (only detected with Strip ECRC: "with the Strip ECRC option enabled, the cfg_ecrc_err_sts field in the
//!   TLPBYPASS_ERR_STATUS register is set when there is an ECRC error", 3.3.4.5) is reported the same way. `TLPBYPASS_ERR_EN` gates both the status bit and `serr_out_o`
//!   (Tbl 43: "Enable error indication on serr_out_o for Malformed TLP Error"; "When this feature is disabled, the TLPBYPASS_ERR_STATUS bit associated with an error is not set").
//! * [`Probes`] is the link partner's stimulus that makes the filter visible: one TLP for every row of Appendix D (and every malformed condition, the digest cases, the windows in which the
//!   application has cleared a `TLPBYPASS_ERR_EN` bit), paced so that a reference application with a small receive queue digests each one.
//! * Fault injection for the rule runs (`+RTILE_BP_FAULT=<n>` / `+FTILE_BP_FAULT=<n>`, `..._PORT=<k>`): the filter deviates in one way (the numbers in [`FAULTS`]); the checkers recompute the
//!   decision from the arrival and name the rule the deviation breaks.

use crate::lite::{LiteCfg, UE_ECRC, UE_MALFORMED};
use pcie4_axis::bypass::{self, decide, ecrc, table_rows, Arrival, Corr, Malformed, Role, ERR_BIT_ECRC, ERR_BIT_MALFORMED};
use ftile_axis::Tlp;
use std::collections::VecDeque;

/// The fault runs: (number, rule suffix it ends in, what the IP gets wrong).
pub const FAULTS: [(u8, u8, &str); 10] = [
    (1, 2, "an undefined Fmt / Type is not recognised as malformed: the TLP is forwarded"),
    (2, 3, "a poisoned TLP that Appendix D forwards is dropped"),
    (3, 4, "a malformed TLP is dropped without TLPBYPASS_ERR_STATUS and serr_out_o"),
    (4, 5, "TLPBYPASS_ERR_EN is ignored: a malformed TLP is reported although its enable bit is clear"),
    (5, 6, "Strip ECRC is on and the digest stays in the payload"),
    (6, 7, "Strip ECRC is off and the digest is removed from the payload"),
    (7, 4, "an ECRC error is not reported (Strip ECRC on)"),
    (8, 5, "serr_out_o is pulsed with no error"),
    (9, 8, "F-tile: rx_st_tlp_abort_o is never asserted for a TLP with a bad digest (Strip ECRC on)"),
    (10, 8, "F-tile: rx_st_tlp_abort_o is asserted for a poisoned TLP whose digest is good"),
];

/// Tags / address window the probes use (the reference applications ignore these).
pub const PROBE_TAG: u32 = 0xF0;
pub const PROBE_ADDR: u64 = 0xE000_0000;
/// Cycles between two probes, and after the TLP of an enable window.
pub const PROBE_GAP: u64 = 40;
const WINDOW_GAP: u64 = 300;
/// Cycles after the link comes up before the probes start, and how long a window of the application is waited for.
const START_DELAY: u64 = 100;
const WINDOW_WAIT: u64 = 6000;

/// Counters of what the filter did (the run summary; the runs require them to be non-zero where the stimulus reaches).
#[derive(Clone, Debug, Default)]
pub struct BpStats {
    pub arrived: u64,
    pub forwarded: u64,
    pub consumed: u64,
    pub malformed: u64,
    pub ecrc_errors: u64,
    pub digest_stripped: u64,
    pub digest_passed: u64,
    pub reported: u64,
    pub enable_clear: u64,
    pub poisoned_fwd: u64,
}

#[derive(Clone, Debug)]
pub struct BpCfg {
    pub role: Role,
    /// The Strip ECRC option.
    pub strip: bool,
    pub fault: u8,
    /// `serr_out_o` stays high this many `coreclkout_hip` cycles per event (R-tile: one `slow_clk` cycle = 2 `[I]`; F-tile: 1 `[I]`).
    pub serr_cycles: u32,
}

pub struct BpRx {
    pub cfg: BpCfg,
    /// The TLPs that arrived since the shell last took them (for the checker).
    pub arrivals: Vec<Arrival>,
    serr: u32,
    spurious_done: bool,
    pub st: BpStats,
}

impl BpRx {
    pub fn new(cfg: BpCfg) -> BpRx {
        BpRx { cfg, arrivals: Vec::new(), serr: 0, spurious_done: false, st: BpStats::default() }
    }

    /// The TLP `hdr` / `body` (every DW after the header as on the link: payload, then the digest if TD is set) arrived from the link: what the application gets.
    pub fn accept(&mut self, lite: &mut LiteCfg, hdr: Vec<u32>, body: Vec<u32>, mism: Corr) -> Option<Tlp> {
        self.arrivals.push(Arrival { hdr: hdr.clone(), body: body.clone(), mism, en: lite.err_en() });
        self.st.arrived += 1;
        let mut v = decide(self.cfg.role, self.cfg.strip, &hdr, &body, mism);
        let f = self.cfg.fault;
        let td = pcie4_axis::tlp::td(hdr[0]);
        if f == 1 && v.malformed == Some(Malformed::UndefinedType) {
            v.malformed = None;
            v.forward = true;
        }
        if f == 2 && v.forward && v.corr == Corr::Poisoned {
            v.forward = false;
        }
        if f == 5 && v.forward && self.cfg.strip && td {
            v.payload = body.clone();
        }
        if f == 6 && v.forward && !self.cfg.strip && td && !body.is_empty() {
            v.payload = body[..body.len() - 1].to_vec();
        }
        for (hit, bit, ue) in [(v.malformed.is_some(), ERR_BIT_MALFORMED, UE_MALFORMED), (v.ecrc_bad, ERR_BIT_ECRC, UE_ECRC)] {
            if !hit {
                continue;
            }
            if bit == ERR_BIT_MALFORMED {
                self.st.malformed += 1;
            } else {
                self.st.ecrc_errors += 1;
            }
            lite.aer_log(ue, &hdr); // "its event is logged in the AER capability registers"
            if (f == 3 && bit == ERR_BIT_MALFORMED) || (f == 7 && bit == ERR_BIT_ECRC) {
                continue;
            }
            let en = lite.en_bit(bit);
            if en || f == 4 {
                if en {
                    lite.error(bit);
                } else {
                    lite.force_status(bit);
                }
                self.serr = self.cfg.serr_cycles;
                self.st.reported += 1;
            } else {
                self.st.enable_clear += 1;
            }
        }
        if v.forward {
            self.st.forwarded += 1;
            if v.corr == Corr::Poisoned {
                self.st.poisoned_fwd += 1;
            }
            if td {
                if v.payload.len() < body.len() {
                    self.st.digest_stripped += 1;
                } else {
                    self.st.digest_passed += 1;
                }
            }
            if f == 8 && !self.spurious_done && !v.ecrc_bad {
                self.spurious_done = true;
                self.serr = self.cfg.serr_cycles;
            }
            // the F-tile's `rx_st_tlp_abort_o`: "indicates to the application logic to drop a TLP because of an ECRC error ... while in TLP Bypass mode, errored TLPs are forwarded to the RX packet
            // interface" (Tbl 52); carried as `Tlp::err` of the RX TLP (the R-tile has no such output and ignores it)
            let abort = match f {
                9 => false,
                10 => v.ecrc_bad || v.corr == Corr::Poisoned,
                _ => v.ecrc_bad,
            };
            Some(Tlp { hdr, data: v.payload, err: abort, ..Default::default() })
        } else {
            if v.malformed.is_none() {
                self.st.consumed += 1;
            }
            None
        }
    }

    /// `serr_out_o` for this cycle.
    pub fn serr_level(&mut self) -> bool {
        let r = self.serr > 0;
        self.serr = self.serr.saturating_sub(1);
        r
    }

    pub fn take_arrivals(&mut self) -> Vec<Arrival> {
        std::mem::take(&mut self.arrivals)
    }

    /// The summary line of the run.
    pub fn summary(&self, tile: &str) -> String {
        let s = &self.st;
        format!(
            "{tile}: TL Bypass receive filter ({:?} port, Strip ECRC {}): arrived {}, forwarded {} ({} poisoned), consumed {}, malformed dropped {}, ECRC errors {}, reported on serr_out_o {} (enable clear {}), digest stripped {} / passed {}",
            self.cfg.role,
            if self.cfg.strip { "on" } else { "off" },
            s.arrived,
            s.forwarded,
            s.poisoned_fwd,
            s.consumed,
            s.malformed,
            s.ecrc_errors,
            s.reported,
            s.enable_clear,
            s.digest_stripped,
            s.digest_passed
        )
    }
}

/// One stimulus TLP of the link partner.
#[derive(Clone, Debug)]
pub struct ProbeTlp {
    pub hdr: Vec<u32>,
    pub body: Vec<u32>,
    pub mism: Corr,
    pub label: String,
}

fn dw0(fmt: u32, ty: u32, len: u32) -> u32 {
    fmt << 29 | ty << 24 | (len & 0x3ff)
}

/// A TLP of Appendix D type `kind` / `routing`, the `n`-th of the battery: (header, payload), well formed, TD clear.
fn build(kind: &str, routing: &str, n: u32, vendor1: bool) -> Option<(Vec<u32>, Vec<u32>)> {
    let tag = PROBE_TAG + n % 16;
    let rid = 0x0200u32;
    let cid = 0x0100u32;
    let r = |s: &str| ["Route_to_RC", "Address", "Route_by_ID", "Broadcast", "Local", "Gather"].iter().position(|x| *x == s).map(|x| x as u32);
    // (a multiple of 0x80: the Lower Address a Completion to a read carries is 0 in the reference applications' Unsupported Request completions)
    let addr = (PROBE_ADDR + u64::from(n) * 0x80) as u32;
    let msg = |code: u32, data: &[u32], rt: u32, dw2: u32, dw3: u32| {
        let fmt = if data.is_empty() { 1 } else { 3 };
        (vec![dw0(fmt, 0b10000 | rt, data.len() as u32), rid << 16 | tag << 8 | code, dw2, dw3], data.to_vec())
    };
    let rt = r(routing)?;
    let by_id = if rt == 2 { cid << 16 } else { 0 };
    let sig = |sub: u32| msg(0x7f, &[], rt, by_id | 1, sub << 24);
    Some(match kind {
        "ASSERT/DEASSERT INTx" => msg(0x20 + n % 8, &[], rt, 0, 0),
        "VENDOR_MESSAGE_0/1" => msg(if vendor1 { 0x7f } else { 0x7e }, &[], rt, by_id | 0x1172, 0),
        "PM_ACTIVE_STATE_NAK" => msg(0x14, &[], rt, 0, 0),
        "PM_PME" => msg(0x18, &[], rt, 0, 0),
        "PME_TURN_OFF" => msg(0x19, &[], rt, 0, 0),
        "PME_TO_ACK" => msg(0x1b, &[], rt, 0, 0),
        "ERR_COR" => msg(0x30, &[], rt, 0, 0),
        "ERR_NONFATAL" => msg(0x31, &[], rt, 0, 0),
        "ERR_FATAL" => msg(0x33, &[], rt, 0, 0),
        "UNLOCK" => msg(0x00, &[], rt, 0, 0),
        "SET_SLOT_POWER_LIMIT" => msg(0x50, &[0x0000_0123], rt, 0, 0),
        "LN_MESSAGE" => sig(0x00),
        "DRS_MESSAGE" => sig(0x08),
        "FRS_MESSAGE" => sig(0x09),
        "HIERARCHY_ID_MSG" => {
            let (mut h, d) = msg(0x7f, &[0x0000_0001], rt, 1, 0x01 << 24);
            h[0] = dw0(3, 0b10000 | rt, 1);
            (h, d)
        }
        "IGNORED_MSG_ATT_OFF" => msg(0x40, &[], rt, 0, 0),
        "IGNORED_MSG_ATT_ON" => msg(0x41, &[], rt, 0, 0),
        "IGNORED_MSG_ATT_BLINK" => msg(0x43, &[], rt, 0, 0),
        "IGNORED_MSG_IND_OFF" => msg(0x44, &[], rt, 0, 0),
        "IGNORED_MSG_IND_ON" => msg(0x45, &[], rt, 0, 0),
        "IGNORED_MSG_IND_BLINK" => msg(0x47, &[], rt, 0, 0),
        "IGNORED_MSG_ATT_BT_PRESS" => msg(0x48, &[], rt, 0, 0),
        "LTR_MESSAGE" => msg(0x10, &[], rt, 0, 0x0800_0800),
        "OBFF_MESSAGE" => msg(0x12, &[], rt, 0, 0),
        "PTM_REQUEST" => msg(0x52, &[], rt, 0, 0),
        "PTM_RESPONSE" => msg(0x53, &[], rt, 0, 0),
        "PTM_RESPONSE_D" => msg(0x53, &[0x0000_0040], rt, 0, 0),
        "INVALIDATE_REQUEST" => msg(0x01, &[0x1111_1111, 0x2222_2222], rt, by_id, 0),
        "INVALIDATE_COMPLETION" => msg(0x02, &[], rt, by_id, 0),
        // requests: Configuration (bus 1, register 0x20: a register the reference applications do not implement), I/O and memory (the probe window)
        "CFG_WR_0" | "CFG_WR_1" | "CFG_RD_0" | "CFG_RD_1" => {
            let wr = kind.contains("WR");
            let ty = if kind.ends_with('0') { 0b00100 } else { 0b00101 };
            (vec![dw0(if wr { 2 } else { 0 }, ty, 1), rid << 16 | tag << 8 | 0xf, 1 << 24 | 0x20 << 2], if wr { vec![0x5a5a_0000 + n] } else { vec![] })
        }
        "IO_WR" | "IO_RD" => {
            let wr = kind == "IO_WR";
            (vec![dw0(if wr { 2 } else { 0 }, 0b00010, 1), rid << 16 | tag << 8 | 0xf, addr], if wr { vec![0xaa55_0000 + n] } else { vec![] })
        }
        "MEM_WR_32/64" | "MEM_RD_32/64" | "MEM_RD_LK_32/64" => {
            let (wr, lk) = (kind.starts_with("MEM_WR"), kind.starts_with("MEM_RD_LK"));
            // a read is one DW: the applications answer it with an Unsupported Request completion of Byte Count 4 (PCIe Base 2.2.9.1), which is the request's whole count
            let len = if wr { 1 + n % 4 } else { 1 };
            let long = n % 2 == 1;
            let fmt = u32::from(long) | if wr { 2 } else { 0 };
            let mut h = vec![dw0(fmt, u32::from(lk), len), rid << 16 | tag << 8 | if len == 1 { 0xf } else { 0xff }];
            if long {
                h.push(1); // a 64-bit address is above 4 GB (PCIe Base 2.2.4.1: below 4 GB the 32-bit format must be used)
            }
            h.push(addr);
            (h, if wr { (0..len).map(|k| 0xc0de_0000 + n * 16 + k).collect() } else { vec![] })
        }
        "ATOMIC_FETCH_ADD_32/64" | "ATOMIC_SWAP_32/64" | "ATOMIC_CAS_32/64/128" => {
            let (ty, len) = if kind.contains("FETCH") { (0b01100, 1) } else if kind.contains("SWAP") { (0b01101, 1) } else { (0b01110, 2) };
            (vec![dw0(2, ty, len), rid << 16 | tag << 8 | 0xf, addr], (0..len).map(|k| 0xa70_0000 + k).collect())
        }
        "CPL" => (vec![dw0(0, 0b01010, 0), cid << 16 | 4, rid << 16 | tag << 8], vec![]),
        "CPLD" => (vec![dw0(2, 0b01010, 1), cid << 16 | 4, rid << 16 | tag << 8], vec![0xd47a_0000 + n]),
        _ => return None,
    })
}

/// The `n`-th TLP of the battery for an Appendix D row.
fn realize(kind: &str, routing: &str, corr: Corr, n: u32, vendor1: bool) -> Option<ProbeTlp> {
    let (mut hdr, body) = build(kind, routing, n, vendor1)?;
    let mut body = body;
    let mut mism = Corr::None;
    match corr {
        Corr::None => {}
        Corr::Poisoned => hdr[0] |= 1 << 14,
        Corr::Ecrc => {
            hdr[0] |= 1 << 15;
            let d = ecrc(&hdr, &body) ^ 0x0100_0000;
            body.push(d);
        }
        Corr::Malformed => hdr[0] |= 1 << 15, // TD set and no digest
        Corr::IdMismatch | Corr::AddrMismatch | Corr::LutMismatch => mism = corr,
        Corr::CaStatus => hdr[1] = hdr[1] & !0xe000 | 4 << 13,
        Corr::UrStatus => hdr[1] = hdr[1] & !0xe000 | 1 << 13,
        Corr::CrsStatus => hdr[1] = hdr[1] & !0xe000 | 2 << 13,
    }
    Some(ProbeTlp { hdr, body, mism, label: format!("{kind} / {routing} / {}{}", corr.name(), if kind.starts_with("VENDOR") { if vendor1 { " (1)" } else { " (0)" } } else { "" }) })
}

/// The extra TLPs of the battery: every malformed condition, a good digest on a few types, 64-bit addresses.
fn extras(n0: u32) -> Vec<ProbeTlp> {
    let mut v = Vec::new();
    let mut n = n0;
    let mut push = |label: &str, hdr: Vec<u32>, body: Vec<u32>| {
        v.push(ProbeTlp { hdr, body, mism: Corr::None, label: label.to_string() });
    };
    let mwr = |n: u32, addr: u32, len: u32| (vec![dw0(2, 0, len), 0x0200 << 16 | (PROBE_TAG + n % 16) << 8 | 0xff, addr], (0..len).map(|k| 0xbad0_0000 + k).collect::<Vec<u32>>());
    for reason in Malformed::ALL {
        n += 1;
        let (h, b) = match reason {
            Malformed::UndefinedType => (vec![0x0300_0000, (PROBE_TAG + n % 16) << 8, 0], vec![]),
            Malformed::DigestMissing => {
                let (mut h, b) = mwr(n, PROBE_ADDR as u32 + 0x100, 2);
                h[0] |= 1 << 15;
                (h, b)
            }
            Malformed::ExtraDw => {
                let (h, mut b) = mwr(n, PROBE_ADDR as u32 + 0x100, 2);
                b.push(7);
                (h, b)
            }
            Malformed::LengthMismatch => {
                let (h, mut b) = mwr(n, PROBE_ADDR as u32 + 0x100, 4);
                b.truncate(2);
                (h, b)
            }
            Malformed::CfgIoLength => (vec![dw0(2, 0b00100, 2), 0x0200 << 16 | (PROBE_TAG + n % 16) << 8 | 0xf, 1 << 24 | 0x20 << 2], vec![1, 2]),
            Malformed::Crosses4K => mwr(n, PROBE_ADDR as u32 + 0xffc, 2),
            Malformed::MessageTc => (vec![dw0(1, 0b10100, 0) | 1 << 20, 0x0200 << 16 | (PROBE_TAG + n % 16) << 8 | 0x20, 0, 0], vec![]),
        };
        push(&format!("malformed: {}", reason.name()), h, b);
    }
    // a good digest (Strip ECRC removes it, otherwise it stays in the payload) on a posted write, a completion with data, a message with data, a read
    for (label, kind, routing) in [("MWr", "MEM_WR_32/64", "Address"), ("CplD", "CPLD", "Route_by_ID"), ("MsgD", "SET_SLOT_POWER_LIMIT", "Local"), ("MRd", "MEM_RD_32/64", "Address"), ("Msg", "VENDOR_MESSAGE_0/1", "Route_to_RC")] {
        n += 1;
        let (mut h, mut b) = build(kind, routing, n, true).expect("kind");
        h[0] |= 1 << 15;
        b.push(ecrc(&h, &b[..b.len()]));
        push(&format!("good digest on {label}"), h, b);
    }
    // 64-bit memory addresses and the whole range of payload lengths
    for len in [1u32, 8, 16, 32] {
        n += 1;
        let mut h = vec![dw0(3, 0, len), 0x0200 << 16 | (PROBE_TAG + n % 16) << 8 | if len == 1 { 0x0f } else { 0xff }, 1, PROBE_ADDR as u32 + 0x200];
        h[3] &= !3;
        push(&format!("MWr 64-bit, {len} DW"), h, (0..len).map(|k| 0x6400_0000 + k).collect());
    }
    v
}

/// The windows the application opens: an enable bit of `TLPBYPASS_ERR_EN` it clears for a while (the reference applications clear bit 15, then bit 0, after link-up).
#[derive(Clone, Debug)]
enum Step {
    Send(ProbeTlp),
    Gap(u64),
    /// Wait until `TLPBYPASS_ERR_EN` bit `bit` is `want` (at most `WINDOW_WAIT` cycles); `slot` counts the windows that opened.
    WaitEn { bit: u32, want: bool, slot: usize },
}

pub struct Probes {
    steps: VecDeque<Step>,
    wake: u64,
    deadline: Option<u64>,
    started: Option<u64>,
    pub sent: u32,
    /// Windows of the application in which the malformed TLP and the ECRC-error TLP were sent with the enable bit clear.
    pub windows: [u32; 2],
    pub total: u32,
}

impl Probes {
    pub fn new(role: Role, strip: bool) -> Probes {
        let _ = (role, strip);
        let mut steps = VecDeque::new();
        // the windows first: the application clears TLPBYPASS_ERR_EN[15] and then [0] right after the link is up
        let mal = {
            let (mut h, b) = build("MEM_WR_32/64", "Address", 2, false).expect("MWr");
            h[0] |= 1 << 15;
            ProbeTlp { hdr: h, body: b, mism: Corr::None, label: "malformed TLP while TLPBYPASS_ERR_EN[15] is clear".into() }
        };
        let bad_ecrc = realize("MEM_WR_32/64", "Address", Corr::Ecrc, 4, false).expect("MWr");
        steps.extend([Step::WaitEn { bit: ERR_BIT_MALFORMED, want: false, slot: 0 }, Step::Send(mal), Step::Gap(WINDOW_GAP), Step::WaitEn { bit: ERR_BIT_MALFORMED, want: true, slot: 2 }]);
        steps.extend([Step::WaitEn { bit: ERR_BIT_ECRC, want: false, slot: 1 }, Step::Send(bad_ecrc), Step::Gap(WINDOW_GAP), Step::WaitEn { bit: ERR_BIT_ECRC, want: true, slot: 2 }]);
        let mut n = 0u32;
        for (kind, routing, _, corr) in table_rows() {
            let both: &[bool] = if kind.starts_with("VENDOR") { &[false, true] } else { &[false] };
            for &v1 in both {
                n += 1;
                if let Some(p) = realize(kind, routing, corr, n, v1) {
                    steps.push_back(Step::Send(p));
                    steps.push_back(Step::Gap(PROBE_GAP));
                }
            }
        }
        for p in extras(n) {
            steps.push_back(Step::Send(p));
            steps.push_back(Step::Gap(PROBE_GAP));
        }
        let total = steps.iter().filter(|s| matches!(s, Step::Send(_))).count() as u32;
        Probes { steps, wake: 0, deadline: None, started: None, sent: 0, windows: [0; 2], total }
    }

    pub fn done(&self) -> bool {
        self.steps.is_empty()
    }

    /// One cycle: the next TLP of the battery if its time has come (`en`: `TLPBYPASS_ERR_EN` now).
    pub fn step(&mut self, now: u64, link_up: bool, en: u32) -> Option<ProbeTlp> {
        if !link_up {
            return None;
        }
        let t0 = *self.started.get_or_insert(now);
        if now < t0 + START_DELAY || now < self.wake {
            return None;
        }
        match self.steps.front()?.clone() {
            Step::Gap(n) => {
                self.steps.pop_front();
                self.wake = now + n;
                None
            }
            Step::WaitEn { bit, want, slot } => {
                let dl = *self.deadline.get_or_insert(now + WINDOW_WAIT);
                let seen = (en >> bit & 1 != 0) == want;
                if seen || now >= dl {
                    if seen && !want && slot < 2 {
                        self.windows[slot] += 1;
                    }
                    self.deadline = None;
                    self.steps.pop_front();
                }
                None
            }
            Step::Send(p) => {
                self.steps.pop_front();
                self.sent += 1;
                Some(p)
            }
        }
    }
}

/// The re-export the shells use for the role.
pub use bypass::Role as BpRole;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_of_appendix_d_has_a_probe_that_classifies_as_it() {
        let mut n = 0;
        for (kind, routing, _, corr) in table_rows() {
            for v1 in [false, true] {
                if v1 && !kind.starts_with("VENDOR") {
                    continue;
                }
                n += 1;
                let p = realize(kind, routing, corr, n, v1).unwrap_or_else(|| panic!("no probe for {kind} / {routing}"));
                let (k, r) = bypass::classify(&p.hdr).unwrap_or_else(|| panic!("{} does not classify", p.label));
                assert_eq!((k, r), (kind, routing), "{}", p.label);
                for role in [Role::Up, Role::Dn] {
                    let v = decide(role, true, &p.hdr, &p.body, p.mism);
                    assert_eq!(v.corr, corr, "{} ({role:?}) is seen as {:?}", p.label, v.corr);
                    // the probe meets the row it was made for
                    if bypass::row(role, kind, routing, corr, v1).is_some() {
                        assert!(v.known, "{} ({role:?}) has no row", p.label);
                    }
                }
            }
        }
        assert!(n >= 186);
    }

    #[test]
    fn every_probe_that_is_not_malformed_obeys_the_pcie_base_rules() {
        // the checkers (RT-TL-*, FT-TL-*) apply PCIe Base 6.0 2.2 to what reaches the application: the stimulus must be a legal TLP wherever it is not meant to be malformed
        let mut pr = Probes::new(Role::Up, true);
        let mut cyc = 0;
        let mut n = 0;
        while !pr.done() {
            cyc += 1;
            if let Some(t) = pr.step(cyc, true, if cyc < 3000 { 0x000f_7f00 } else { 0x000f_ff01 }) {
                let v = decide(Role::Up, true, &t.hdr, &t.body, t.mism);
                if v.malformed.is_none() {
                    n += 1;
                    let found = pcie4_axis::tlprules::check_request(&t.hdr);
                    assert!(found.is_empty(), "{}: {:08x?}: {:?}", t.label, t.hdr, found.iter().map(|f| f.msg.clone()).collect::<Vec<_>>());
                }
            }
        }
        assert!(n > 100);
    }

    #[test]
    fn the_battery_reaches_every_decision_of_both_columns() {
        let p = Probes::new(Role::Up, true);
        assert!(p.total >= 200, "{} probes", p.total);
        for role in [Role::Up, Role::Dn] {
            let (mut fwd, mut drop, mut mal) = (0, 0, 0);
            let mut pr = Probes::new(role, true);
            let mut cyc = 0;
            while !pr.done() {
                cyc += 1;
                // the application opens its windows at once
                let en = if cyc < 3000 { 0x000f_7f00 } else { 0x000f_ff01 };
                if let Some(t) = pr.step(cyc, true, en & !(1 << 0) | u32::from(cyc >= 3000)) {
                    let v = decide(role, true, &t.hdr, &t.body, t.mism);
                    match (v.forward, v.malformed.is_some()) {
                        (true, _) => fwd += 1,
                        (false, true) => mal += 1,
                        (false, false) => drop += 1,
                    }
                }
                assert!(cyc < 1_000_000);
            }
            // Upstream consumes 17 kinds of message (Appendix D "No" with no corruption); the Downstream column only drops the malformed ones
            assert!(fwd > 60 && mal > 40 && (drop > 5) == (role == Role::Up), "{role:?}: forwarded {fwd}, consumed {drop}, malformed {mal}");
        }
    }

    #[test]
    fn bprx_applies_the_filter_and_reports() {
        let mut lite = LiteCfg::default();
        let mut rx = BpRx::new(BpCfg { role: Role::Up, strip: true, fault: 0, serr_cycles: 2 });
        let (mut h, b) = build("MEM_WR_32/64", "Address", 2, false).unwrap();
        // a well-formed write is forwarded as it is
        let t = rx.accept(&mut lite, h.clone(), b.clone(), Corr::None).expect("forwarded");
        assert_eq!(t.data, b);
        // TD set without a digest: dropped, status bit 15, serr, AER Malformed TLP
        h[0] |= 1 << 15;
        assert!(rx.accept(&mut lite, h.clone(), b.clone(), Corr::None).is_none());
        assert_eq!(lite.status(), 1 << 15);
        assert!(rx.serr_level() && rx.serr_level() && !rx.serr_level(), "serr_out_o is high for serr_cycles");
        assert_eq!(lite.ue_status(), 1 << UE_MALFORMED);
        // the enable bit clear: dropped, logged in AER, neither status nor serr
        lite.write(crate::lite::ERR_EN + 1, 0x00);
        lite.write(crate::lite::ERR_STATUS + 1, 0x80);
        assert!(rx.accept(&mut lite, h.clone(), b.clone(), Corr::None).is_none());
        assert_eq!(lite.status(), 0);
        assert!(!rx.serr_level());
        // a digest: stripped; a wrong digest is an ECRC error and still forwarded
        let (mut h2, b2) = build("MEM_WR_32/64", "Address", 4, false).unwrap();
        h2[0] |= 1 << 15;
        let mut with = b2.clone();
        with.push(ecrc(&h2, &b2));
        assert_eq!(rx.accept(&mut lite, h2.clone(), with.clone(), Corr::None).expect("forwarded").data, b2);
        *with.last_mut().unwrap() ^= 1;
        assert_eq!(rx.accept(&mut lite, h2, with, Corr::None).expect("forwarded").data, b2);
        assert_eq!(lite.status(), 1, "cfg_ecrc_err_sts");
        assert!(rx.serr_level());
        assert_eq!((rx.st.malformed, rx.st.ecrc_errors, rx.st.digest_stripped), (2, 1, 2));
        assert_eq!(rx.take_arrivals().len(), 5);
    }

    #[test]
    fn every_fault_bends_the_filter() {
        for (f, _, _) in FAULTS {
            let mut lite = LiteCfg::default();
            let mut ok = BpRx::new(BpCfg { role: Role::Up, strip: f != 6, fault: 0, serr_cycles: 2 });
            let mut bad = BpRx::new(BpCfg { role: Role::Up, strip: f != 6, fault: f, serr_cycles: 2 });
            if f == 4 {
                lite.write(crate::lite::ERR_EN + 1, 0x00);
            }
            let mut lite2 = lite.clone();
            let mut diff = false;
            let mut n = 0;
            let mut pr = Probes::new(Role::Up, true);
            let mut cyc = 0;
            while !pr.done() {
                cyc += 1;
                if let Some(t) = pr.step(cyc, true, if f == 4 { 0 } else { 0x000f_ff01 }) {
                    n += 1;
                    let a = ok.accept(&mut lite, t.hdr.clone(), t.body.clone(), t.mism);
                    let b = bad.accept(&mut lite2, t.hdr, t.body, t.mism);
                    diff |= a != b || lite.status() != lite2.status() || ok.serr_level() != bad.serr_level();
                }
            }
            assert!(diff, "fault {f} changes nothing in {n} probes");
        }
    }
}
