// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 8b/10b lane checker (2.5 and 5.0 GT/s): it watches the code groups of ONE direction (rows of 16 lanes, 10 bits each), decodes them with its own
//! decoder ([`super::enc8::Decoder`], pinned by the codec tests) and reports the rules it sees broken, like [`super::checker`] does for 128b/130b and
//! 1b/1b. Two modes: Loopback (a Lead's training sets, EIOS and the electrical idle after them, the [`LbState`] rules PHY-LBK-01..04) and Polling.Compliance
//! (the Compliance and Modified Compliance Pattern of 4.2.9 / 4.2.10, PHY-CMP-07 and PHY-CMP-08). The rules are in `docs/ref/pcie-phy/rules.md`.
#![allow(clippy::needless_range_loop, clippy::collapsible_if)]

use super::checker::{is_rule, LbState, Violation};
use super::compl;
use super::enc8::{k, Decoder, Rx};
use super::tsx::{TsKind, TsMsg, K_COM};

type Row = [u16; 16];

/// What a lane is collecting.
#[derive(Clone, Debug, Default)]
struct LaneOs {
    cur: Vec<u16>,
    data: u32,
}

/// SKP Ordered Set scheduling at 8b/10b (4.2.8.4 p.540): "a SKP Ordered Set must be scheduled for transmission at an interval between 1180 and 1538
/// Symbol Times" (Link not in SRIS), "transmitted if a packet or Ordered Set is not already in progress, otherwise they are accumulated and then inserted
/// consecutively at the next packet or Ordered Set boundary". Armed by the first run of 16 data symbols on Lane 0 (the Data Stream of L0 or Recovery.Idle;
/// defined here: no Training Sequence has 16 data symbols in a row) and disarmed by electrical idle ("time spent ... electrically idle does not count").
/// One row is one Symbol Time.
#[derive(Clone, Debug, Default)]
struct SkpSched {
    armed: bool,
    run: u32,
    /// Row of the last SKP Ordered Set's COM (or of the arming).
    last: u64,
    /// Row of the first SKP Ordered Set after the arming and how many there have been.
    first: u64,
    n: u64,
    in_pkt: bool,
    late: bool,
}

/// 1538 Symbol Times plus three: a 32-bit PIPE MAC sends symbols in words of four, so a scheduled SKP Ordered Set waits for the next word (defined here).
const SKP_MAX: u64 = 1538 + 3;
/// The minimum scheduling interval of 4.2.8.4 p.540.
const SKP_MIN: u64 = 1180;
/// What a maximum payload packet in flight can delay a SKP Ordered Set by: 4096 B payload, 16 B header, 4 B ECRC, 4 B LCRC, 2 B sequence number, STP and
/// END (4.2.8 p.531 "the extra time it may take to schedule a SKP Ordered Set if the latter falls immediately after a maximum payload sized packet"; the
/// number is defined here).
const SKP_DELAY: u64 = 4096 + 16 + 4 + 4 + 2 + 2;

/// The 8b/10b checker.
pub struct Checker8 {
    w: usize,
    /// Data rate (0 = 2.5 GT/s, 1 = 5.0 GT/s): the symbol time of the electrical idle rule.
    rate: u8,
    clk: u64,
    dec: Vec<Decoder>,
    lane: Vec<LaneOs>,
    lb: Option<LbState>,
    /// Compliance: `Some(modified)`; symbols seen per lane since the pattern started.
    cmp: Option<bool>,
    /// Compliance: the eight EIOS that end the pattern began on this lane (the pattern is no longer compared).
    ending: Vec<bool>,
    /// The transmit pins of a Retimer Pseudo Port (its TS2 carry Retimer Present at 2.5 GT/s).
    retimer: bool,
    n: Vec<u64>,
    err_pair: Vec<Option<u8>>,
    /// SKP Ordered Set shape and scheduling rules ([`Checker8::with_l0_skp`]).
    skp: Option<SkpSched>,
    rev: crate::specrev::RevFilter,
    pub violations: Vec<Violation>,
    pub symbols: u64,
    pub ts: u64,
    pub eios: u64,
}

impl Checker8 {
    pub fn new(w: usize, rate: u8) -> Checker8 {
        Checker8 {
            w,
            rate,
            clk: 0,
            dec: vec![Decoder::default(); w],
            lane: vec![LaneOs::default(); w],
            lb: None,
            cmp: None,
            ending: vec![false; w],
            retimer: false,
            n: vec![0; w],
            err_pair: vec![None; w],
            skp: None,
            rev: crate::specrev::RevFilter::default(),
            violations: vec![],
            symbols: 0,
            ts: 0,
            eios: 0,
        }
    }

    /// Loopback Lead / Follower Entry (4.2.7.10, [`LbState`]).
    pub fn with_loopback(mut self, lead: bool) -> Self {
        self.lb = Some(LbState::new(lead));
        self
    }

    /// Tell the Loopback rules about the Lane under test procedure (see [`LbState::set_lut`]).
    pub fn lb_flags(&mut self, lut: bool, from_eq: bool) {
        if let Some(lb) = self.lb.as_mut() {
            lb.set_lut(lut, from_eq);
        }
    }

    /// Check the transmit pins of a Retimer Pseudo Port (PHY-RT-03) instead of a Port's (PHY-RT-04).
    pub fn with_retimer_port(mut self) -> Self {
        self.retimer = true;
        self
    }

    /// Polling.Compliance: the Compliance Pattern (`modified` false) or the Modified Compliance Pattern from the first row on.
    pub fn with_compliance(mut self, modified: bool) -> Self {
        self.cmp = Some(modified);
        self
    }

    /// The SKP Ordered Set rules of 4.2.8.1 / 4.2.8.4 (`PHY-SKP-06..08`): the shape of every SKP Ordered Set (not on a Retimer's pins or a Loopback
    /// Follower's, which may lengthen or shorten it) and, once a Data Stream started, the scheduling interval (Link not in SRIS).
    pub fn with_l0_skp(mut self) -> Self {
        self.skp = Some(SkpSched::default());
        self
    }

    fn v(&mut self, id: &'static str, detail: String) {
        debug_assert!(is_rule(id), "{id}");
        self.violations.push(Violation { id, clock: self.clk, detail });
    }

    fn lbv(&mut self, ids: Vec<&'static str>) {
        for id in ids {
            self.v(id, "Loopback".into());
        }
    }

    /// Check against Base Specification revision `f.rev` (default 6.0: every rule, the behaviour before the setting existed). A rule that
    /// did not exist at the revision is not reported ([`Self::ids`], [`Self::reported`]); the raw `violations` stay complete.
    pub fn with_spec_rev(mut self, f: crate::specrev::RevFilter) -> Self {
        self.rev = f;
        self
    }

    /// The violations that exist at the checker's revision.
    pub fn reported(&self) -> Vec<&Violation> {
        self.violations.iter().filter(|x| self.rev.keeps(x.id)).collect()
    }

    /// The set of rule ids seen (sorted, unique) at the checker's revision.
    pub fn ids(&self) -> Vec<&'static str> {
        self.ids_at(self.rev)
    }

    /// The same at another revision (the rule table of the checker's own filter).
    pub fn ids_at(&self, f: crate::specrev::RevFilter) -> Vec<&'static str> {
        let mut v: Vec<_> = self.violations.iter().map(|x| x.id).filter(|id| f.keeps(id)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The lanes went to electrical idle (one call per row of idle).
    pub fn idle(&mut self) {
        if let Some(lb) = self.lb.as_mut() {
            let ids = lb.idle(if self.rate == 0 { 4000 } else { 2000 });
            self.lbv(ids);
        }
        self.restart();
    }

    /// Forget the open stream (a Loopback Follower's echo, a new pattern).
    pub fn restart(&mut self) {
        self.dec = vec![Decoder::default(); self.w];
        self.lane = vec![LaneOs::default(); self.w];
        self.n = vec![0; self.w];
        self.err_pair = vec![None; self.w];
        self.ending = vec![false; self.w];
        if let Some(s) = self.skp.as_mut() {
            *s = SkpSched::default();
        }
    }

    /// One clock of wire pins.
    pub fn clock(&mut self, row: &Row) {
        self.clk += 1;
        for l in 0..self.w {
            let rx = self.dec[l].decode(row[l]);
            let (b, kk, bad) = match rx {
                Rx::Sym { byte, k } => (byte, k, false),
                Rx::DispErr { byte, k } => (byte, k, false),
                Rx::DecodeErr => (0, false, true),
            };
            self.symbols += 1;
            self.skp_symbol(l, b, kk, bad);
            if let Some(modified) = self.cmp {
                self.compliance_symbol(l, modified, b, kk, bad);
                continue;
            }
            if bad {
                continue;
            }
            self.os_symbol(l, b, kk);
        }
    }

    // ---- SKP Ordered Set scheduling (4.2.8.4)

    /// One symbol of lane `l`: the packet framing, the arming of the schedule and, on lane 0, the late rule: a Symbol Time that starts more than 1538 (+3)
    /// after the previous SKP Ordered Set, outside a packet and an Ordered Set and as something other than a COM, is late (`PHY-SKP-07`).
    fn skp_symbol(&mut self, l: usize, b: u8, kk: bool, bad: bool) {
        let clk = self.clk;
        let open = !self.lane[0].cur.is_empty();
        let Some(s) = self.skp.as_mut() else { return };
        if l == 0 && s.armed && !s.late && !s.in_pkt && !open && clk - s.last > SKP_MAX && !(kk && b == K_COM as u8) {
            s.late = true;
            let d = format!("{} Symbol Times since the last SKP Ordered Set, none in progress", clk - s.last);
            self.v("PHY-SKP-07", d);
            return;
        }
        if bad {
            return;
        }
        if kk && (b == k::STP || b == k::SDP) {
            s.in_pkt = true;
        } else if kk && (b == k::END || b == k::EDB) {
            s.in_pkt = false;
        }
        if l == 0 && !s.armed {
            if kk {
                s.run = 0;
            } else {
                s.run += 1;
                if s.run >= 16 {
                    s.armed = true;
                    s.last = clk;
                    s.n = 0;
                }
            }
        }
    }

    /// A complete SKP Ordered Set on lane 0 (its COM was three rows ago): the interval since the first one (`PHY-SKP-08`).
    fn skp_seen(&mut self) {
        let start = self.clk - 3;
        let Some(s) = self.skp.as_mut() else { return };
        if !s.armed {
            return;
        }
        s.last = start;
        s.late = false;
        s.n += 1;
        if s.n == 1 {
            s.first = start;
        } else if (s.n - 1) * SKP_MIN > start - s.first + SKP_DELAY {
            let d = format!("SKP Ordered Set #{} {} Symbol Times after the first: more than one per {SKP_MIN}", s.n, start - s.first);
            self.v("PHY-SKP-08", d);
        }
    }

    // ---- Polling.Compliance (4.2.9, 4.2.10)

    fn compliance_symbol(&mut self, l: usize, modified: bool, b: u8, kk: bool, bad: bool) {
        if kk && b == k::IDL {
            self.ending[l] = true;
            self.eios += u64::from(l == 0);
        }
        if self.ending[l] {
            return;
        }
        let n = self.n[l];
        self.n[l] += 1;
        let (e0, k0) = compl::sym8(l, n, modified, 0x00);
        let (e1, k1) = compl::sym8(l, n, modified, 0xFF);
        let err_pos = modified && (e0, k0) != (e1, k1);
        if err_pos {
            // an error status symbol (a data symbol); the two of a pair are identical (4.2.10 p.544 "two identical error status Symbols")
            if bad || kk {
                self.v("PHY-CMP-07", format!("lane {l} symbol {n}: not an error status data symbol"));
            } else if let Some(first) = self.err_pair[l].take() {
                if first != b {
                    self.v("PHY-CMP-08", format!("lane {l} symbol {n}: second error status {b:#04x}, first {first:#04x}"));
                }
            } else {
                self.err_pair[l] = Some(b);
            }
            return;
        }
        if bad || (b, kk) != (e0, k0) {
            self.v("PHY-CMP-07", format!("lane {l} symbol {n}: got ({b:#04x}, K {kk}), expected ({e0:#04x}, K {k0})"));
        }
    }

    // ---- training sets / Loopback

    fn os_symbol(&mut self, l: usize, b: u8, kk: bool) {
        let s = u16::from(b) | if kk { 0x100 } else { 0 };
        let o = &mut self.lane[l];
        if o.cur.is_empty() && s != K_COM {
            // a data symbol outside any Ordered Set (Loopback.Active data): one call per 16
            o.data += 1;
            if o.data == 16 {
                o.data = 0;
                if l == 0 {
                    if let Some(lb) = self.lb.as_mut() {
                        let ids = lb.data();
                        self.lbv(ids);
                    }
                }
            }
            return;
        }
        o.cur.push(s);
        let n = o.cur.len();
        let want = if n >= 2 { if o.cur[1] == 0x100 | u16::from(k::SKP) || o.cur[1] == 0x100 | u16::from(k::IDL) { 4 } else { 16 } } else { 99 };
        if n != want {
            return;
        }
        let v = std::mem::take(&mut o.cur);
        let second = v[1];
        if second == 0x100 | u16::from(k::SKP) {
            // 4.2.8.1 p.531: a transmitted SKP Ordered Set is a COM followed by three SKP Symbols
            if self.skp.is_some() && !self.retimer && self.lb.is_none() && (v[2] != second || v[3] != second) {
                self.v("PHY-SKP-06", format!("lane {l}: SKP Ordered Set {v:03x?}"));
            }
            if l == 0 {
                self.skp_seen();
                if let Some(lb) = self.lb.as_mut() {
                    let ids = lb.other_os(false);
                    self.lbv(ids);
                }
            }
        } else if second == 0x100 | u16::from(k::IDL) {
            if l == 0 {
                self.eios += 1;
                if let Some(lb) = self.lb.as_mut() {
                    let ids = lb.eios();
                    self.lbv(ids);
                }
            }
        } else if second == 0x100 | u16::from(k::EIE) {
            if l == 0 {
                if let Some(lb) = self.lb.as_mut() {
                    let ids = lb.other_os(false);
                    self.lbv(ids);
                }
            }
        } else if let Ok(a) = <[u16; 16]>::try_from(v) {
            if let Some(t) = TsMsg::from_syms_8b10b(&a) {
                if t.kind == TsKind::Ts2 && self.rate == 0 && t.modts.is_none() {
                    let (present, two) = (t.ctl & 0x10 != 0, t.ctl & 0x20 != 0);
                    if self.retimer && (!present || (two && !present)) {
                        self.v("PHY-RT-03", format!("lane {l}: TS2 Training Control {:#04x}", t.ctl));
                    } else if !self.retimer && (present || two) {
                        self.v("PHY-RT-04", format!("lane {l}: TS2 Training Control {:#04x}", t.ctl));
                    }
                }
                if l == 0 {
                    self.ts += 1;
                    if let Some(lb) = self.lb.as_mut() {
                        let ids = lb.ts_t(t.kind == TsKind::Ts1, t.ctl, t.ec);
                        self.lbv(ids);
                    }
                }
            }
        }
    }
}
