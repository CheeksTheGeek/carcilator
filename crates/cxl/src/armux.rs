// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL ARB/MUX (CXL 4.0 chapter 5): ARB/MUX link management packets (ALMPs), the virtual link state machines (vLSMs) of the CXL.io and CXL.cachemem interfaces, entry to
//! Active, power-management entry and exit, Status Synchronisation after Recovery (68B), L0p width negotiation (256B), the multi-vLSM resolution of Table 5-2 and the rule
//! checker (CXL-AM*, CXL-FL12, CXL-FL13).

use crate::flex::Dir;
use crate::flit68::pid;
use crate::mutation::th;
use crate::report::Reporter;
use crate::rules::Rule;
use periph::Ps;
use std::collections::VecDeque;

/// vLSM states (Table 5-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Vlsm {
    Reset,
    Active,
    ActivePmNak,
    L1,
    L2,
    Retrain,
    LinkReset,
    LinkDisable,
    LinkError,
}

/// State encodings of Table 5-6.
pub mod enc {
    pub const RESET: u8 = 0;
    pub const ACTIVE: u8 = 1;
    pub const PMNAK: u8 = 2;
    pub const DAPM: u8 = 3;
    pub const L1_0: u8 = 4;
    pub const L2: u8 = 8;
    pub const RETRAIN: u8 = 0xB;
}

pub const INST_IO: u8 = 1;
pub const INST_CACHEMEM: u8 = 2;

/// An ALMP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Almp {
    /// vLSM request (`req`) or status ALMP: state encoding and instance (1 CXL.io, 2 CXL.cache and CXL.mem).
    Vlsm { req: bool, state: u8, inst: u8 },
    /// L0p negotiation (256B): request or response, priority, width encoding (0 x16, 1 x8, 2 x4, 3 x2, 4 x1; 8 = NAK in a response).
    L0p { req: bool, prio: bool, width: u8 },
}

impl Almp {
    pub fn bytes(&self) -> [u8; 4] {
        match *self {
            Almp::Vlsm { req, state, inst } => [0, 0x08, (state & 15) | (req as u8) << 7, inst & 15],
            Almp::L0p { req, prio, width } => [0, 0x01, (prio as u8) << 6 | (req as u8) << 7, 0x04 | (width & 15) << 4],
        }
    }

    /// Decode; `None` for a reserved message encoding. Reserved bits that are set make the result `Err(bytes)` for the checker.
    pub fn decode(b: [u8; 4]) -> Result<Almp, [u8; 4]> {
        if b[0] != 0 {
            return Err(b);
        }
        match b[1] {
            0x08 => {
                if b[2] & 0x70 != 0 || b[3] & 0xF0 != 0 {
                    return Err(b);
                }
                Ok(Almp::Vlsm { req: b[2] & 0x80 != 0, state: b[2] & 15, inst: b[3] & 15 })
            }
            0x01 => {
                if b[2] & 0x3F != 0 || b[3] & 15 != 4 {
                    return Err(b);
                }
                Ok(Almp::L0p { req: b[2] & 0x80 != 0, prio: b[2] & 0x40 != 0, width: b[3] >> 4 })
            }
            _ => Err(b),
        }
    }

    /// The 68B flit image: four copies of the DWORD in the lower 16 bytes, zero padded (CXL 4.0 5.2).
    pub fn flit68(&self) -> [u8; 66] {
        let b = self.bytes();
        let mut f = [0u8; 66];
        for c in 0..4 {
            f[4 * c..4 * c + 4].copy_from_slice(&b);
        }
        f
    }

    /// The 256B flit body: FlitHdr (2 B, Flit Type 11b) then the ALMP bytes at 2..5 and zeros.
    pub fn flit256(&self) -> [u8; 242] {
        let mut f = [0u8; 242];
        f[0] = 0xC0;
        f[1] = 0;
        f[2..6].copy_from_slice(&self.bytes());
        f
    }
}

/// Table 5-2: the single request resolved from the vLSM states (only the states a vLSM can request of the physical layer: Reset, Active, L1.0, L2).
pub fn resolve_multi(a: Vlsm, b: Vlsm) -> Vlsm {
    use Vlsm::*;
    let rank = |s: Vlsm| match s {
        Reset => 0,
        Active => 1,
        L1 => 2,
        L2 => 3,
        _ => 0,
    };
    let _ = rank;
    match (a, b) {
        (Active, _) | (_, Active) => Active,
        (Reset, x) | (x, Reset) => x,
        (L1, _) | (_, L1) => L1,
        _ => L2,
    }
}

/// Table 5-4: the state a vLSM resolves to after the Status exchange (`sent`, `received` Status ALMP states).
pub fn resolve_sync(sent: Vlsm, recv: Vlsm) -> Option<Vlsm> {
    use Vlsm::*;
    Some(match (sent, recv) {
        (Reset, Reset) => Reset,
        (Reset, Active) => Active,
        (Reset, L2) => Reset,
        (Active, Reset) => Active,
        (Active, Active) => Active,
        (Active, Retrain) => Active,
        (Active, L1) => Retrain,
        (Active, L2) => Reset,
        (Retrain, Active) => Active,
        (Retrain, Retrain) => Retrain,
        (Retrain, L1) => Retrain,
        (L1, Active) => L1,
        (L1, Retrain) => L1,
        (L1, L1) => L1,
        (L2, Active) => L2,
        (L2, Reset) => L2,
        (L2, L2) => L2,
        _ => return None,
    })
}

/// Table 5-3 arcs a vLSM may take (the implementation-specific Reset exits included).
pub fn arc_ok(from: Vlsm, to: Vlsm, f256: bool) -> bool {
    use Vlsm::*;
    if from == to {
        return true;
    }
    if matches!(to, LinkReset | LinkDisable | LinkError) {
        return true;
    }
    match (from, to) {
        (Reset, Active) => true,
        (Active, L1) | (Active, L2) => true,
        (Active, ActivePmNak) => f256,
        (ActivePmNak, Active) => f256,
        (Active, Retrain) => !f256,
        (Active, Reset) => false,
        (L1, Retrain) => true,
        (Retrain, Active) => true,
        (Retrain, Reset) => !f256,
        (L2, Reset) | (LinkReset, Reset) | (LinkDisable, Reset) | (LinkError, Reset) => true,
        _ => false,
    }
}

/// What a link layer asks its vLSM for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Reset,
    Active,
    L1,
    L2,
}

/// Fault knobs of the ARB/MUX model.
#[derive(Clone, Copy, Debug, Default)]
pub struct AmFaults {
    /// The Upstream Port sends its first ALMP before the Downstream Port has.
    pub up_first: bool,
    /// The Downstream Port sends a PM Request (L1).
    pub dp_pm_request: bool,
    /// 68B: answer a refused PM request with Status(Active).
    pub refuse_with_active: bool,
    /// 256B: do not answer a PM request with PMNAK (silence).
    pub no_pmnak: bool,
    /// 256B: send the PMNAK right away (before 1 us).
    pub fast_pmnak: bool,
    /// Send the PM response after this many ps (default: immediately accepted / NAKed at the 1 us wait).
    pub slow_response_ps: Option<Ps>,
    /// Send flits before Active (the caller consults `can_send`; this makes `can_send` always true).
    pub flits_early: bool,
    /// Repeat the PM request sooner than 1 ms (68B).
    pub fast_pm_retry: bool,
    /// Skip the status synchronisation after recovery (send a Request instead).
    pub no_sync_status: bool,
    /// Send an unprompted Status(Active).
    pub unprompted_status: bool,
    /// Reply to an L0p request with a wrong width in the ACK.
    pub l0p_wrong_width: bool,
    /// Send a second L0p request while one is outstanding.
    pub l0p_double: bool,
    /// Delay of the L0p response beyond 1 us.
    pub l0p_slow: bool,
    /// Send Request(Active) in 68B without waiting for the sync / first-flit rule.
    pub bad_arc: bool,
    /// Skip the Active Status answering a Request (never answer).
    pub no_active_status: bool,
}

/// One port's ARB/MUX.
#[derive(Clone, Debug)]
pub struct ArbMux {
    pub role: Dir,
    pub f256: bool,
    pub faults: AmFaults,
    /// [CXL.io, CXL.cachemem].
    pub v: [Vlsm; 2],
    pub want: [Want; 2],
    pub link_ready: bool,
    pub pcie_mode: bool,
    sent_req_active: [bool; 2],
    sent_status_active: [bool; 2],
    status_queued: [bool; 2],
    recv_status_active: [bool; 2],
    rx_req_active: [bool; 2],
    pm_req_rx: [Option<(u8, Ps)>; 2],
    pm_req_tx: [Option<(u8, Ps)>; 2],
    /// A flit that the physical layer of the Downstream Port did not generate was received (Upstream Port).
    pub seen_nonphy: bool,
    sync_pending: [bool; 2],
    sync_sent: [Option<Vlsm>; 2],
    sync_recv: [Option<Vlsm>; 2],
    pub recovery: bool,
    out: VecDeque<Almp>,
    /// Time (ps) the model sees.
    pub now: Ps,
    /// 256B: the Downstream Port's decision time for a PM request (ps after the request); at least 1 us (4.2: AM9), at most 10 us (AM10).
    pub pm_decide_ps: Ps,
    /// The Downstream Port accepts PM entry.
    pub accept_pm: bool,
    l0p_out: Option<(Ps, u8)>,
    pub l0p_width: u8,
    pub l0p_cmd: Option<(bool, u8)>,
    l0p_rx: Option<(Ps, u8, bool)>,
    pub retrain_request: bool,
}

impl ArbMux {
    pub fn new(role: Dir, f256: bool) -> ArbMux {
        ArbMux {
            role,
            f256,
            faults: AmFaults::default(),
            v: [Vlsm::Reset; 2],
            want: [Want::Reset; 2],
            link_ready: false,
            pcie_mode: false,
            sent_req_active: [false; 2],
            sent_status_active: [false; 2],
            status_queued: [false; 2],
            recv_status_active: [false; 2],
            rx_req_active: [false; 2],
            pm_req_rx: [None; 2],
            pm_req_tx: [None; 2],
            seen_nonphy: false,
            sync_pending: [false; 2],
            sync_sent: [None; 2],
            sync_recv: [None; 2],
            recovery: false,
            out: VecDeque::new(),
            now: 0,
            pm_decide_ps: 1_000_000,
            accept_pm: true,
            l0p_out: None,
            l0p_width: 0,
            l0p_cmd: None,
            l0p_rx: None,
            retrain_request: false,
        }
    }

    fn idx(inst: u8) -> Option<usize> {
        match inst {
            INST_IO => Some(0),
            INST_CACHEMEM => Some(1),
            _ => None,
        }
    }

    /// May the link layer of interface `i` transmit flits?
    pub fn can_send(&self, i: usize) -> bool {
        self.faults.flits_early || (self.v[i] == Vlsm::Active && !self.sync_pending[i])
    }

    /// The link layer asks for a state.
    pub fn ll_request(&mut self, i: usize, w: Want) {
        self.want[i] = w;
    }

    pub fn state(&self, i: usize) -> Vlsm {
        self.v[i]
    }

    fn push(&mut self, a: Almp) {
        self.out.push_back(a);
    }

    fn inst(i: usize) -> u8 {
        if i == 0 { INST_IO } else { INST_CACHEMEM }
    }

    /// Physical layer: Recovery entered (68B: the vLSMs go to Retrain after a snapshot; 256B: no effect on the vLSMs).
    pub fn recovery_enter(&mut self) {
        if self.f256 {
            return;
        }
        self.recovery = true;
        for i in 0..2 {
            if self.sync_sent[i].is_none() {
                self.sync_sent[i] = Some(self.v[i]);
            }
            if self.v[i] == Vlsm::Active {
                self.v[i] = Vlsm::Retrain;
            }
        }
    }

    /// Physical layer: back in L0 after Recovery (68B: Status Synchronisation follows).
    pub fn recovery_exit(&mut self) {
        if self.f256 || !self.recovery {
            return;
        }
        self.recovery = false;
        for i in 0..2 {
            if !self.faults.no_sync_status {
                self.sync_pending[i] = true;
                let st = self.sync_sent[i].unwrap_or(Vlsm::Reset);
                let e = match st {
                    Vlsm::Reset => enc::RESET,
                    Vlsm::Active => enc::ACTIVE,
                    Vlsm::Retrain => enc::RETRAIN,
                    Vlsm::L1 => enc::L1_0,
                    _ => enc::L2,
                };
                self.push(Almp::Vlsm { req: false, state: e, inst: Self::inst(i) });
            }
        }
    }

    fn st_of(e: u8) -> Vlsm {
        match e {
            enc::RESET => Vlsm::Reset,
            enc::ACTIVE => Vlsm::Active,
            enc::PMNAK => Vlsm::ActivePmNak,
            enc::L1_0 => Vlsm::L1,
            enc::L2 => Vlsm::L2,
            _ => Vlsm::Retrain,
        }
    }

    /// An ALMP arrived.
    pub fn rx_almp(&mut self, a: Almp) {
        match a {
            Almp::Vlsm { req, state, inst } => {
                let Some(i) = Self::idx(inst) else { return };
                if req {
                    match state {
                        enc::ACTIVE => {
                            if self.v[i] == Vlsm::L1 {
                                self.v[i] = Vlsm::Retrain;
                                self.want[i] = Want::Active;
                            }
                            if self.pm_req_rx[i].is_some() {
                                // abort of a PM entry before the commit point: answer with Active Status
                                self.pm_req_rx[i] = None;
                                self.push(Almp::Vlsm { req: false, state: enc::ACTIVE, inst });
                            } else {
                                self.rx_req_active[i] = true;
                            }
                        }
                        enc::L1_0 | enc::L2 | enc::DAPM => {
                            self.pm_req_rx[i] = Some((state, self.now));
                        }
                        _ => {}
                    }
                } else {
                    match state {
                        enc::ACTIVE => {
                            if self.sync_pending[i] {
                                self.sync_recv[i] = Some(Vlsm::Active);
                                self.finish_sync(i);
                            } else {
                                self.recv_status_active[i] = true;
                            }
                        }
                        enc::PMNAK => {
                            self.pm_req_tx[i] = None;
                            if self.v[i] == Vlsm::Active {
                                self.v[i] = Vlsm::ActivePmNak;
                            }
                        }
                        enc::L1_0 | enc::L2 => {
                            if self.sync_pending[i] {
                                self.sync_recv[i] = Some(Self::st_of(state));
                                self.finish_sync(i);
                            } else if self.pm_req_tx[i].is_some() {
                                self.pm_req_tx[i] = None;
                                self.v[i] = if state == enc::L2 { Vlsm::L2 } else { Vlsm::L1 };
                                self.recv_status_active[i] = false;
                                self.sent_status_active[i] = false;
                                self.sent_req_active[i] = false;
                            }
                        }
                        enc::RESET | enc::RETRAIN => {
                            if self.sync_pending[i] {
                                self.sync_recv[i] = Some(Self::st_of(state));
                                self.finish_sync(i);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Almp::L0p { req, prio: _, width } => {
                if req {
                    self.l0p_rx = Some((self.now, width, false));
                } else {
                    self.l0p_out = None;
                    if width == 8 {
                        self.l0p_cmd = None;
                    } else {
                        self.l0p_width = width;
                        self.l0p_cmd = Some((true, width));
                    }
                }
            }
        }
        self.settle();
    }

    fn finish_sync(&mut self, i: usize) {
        let (Some(s), Some(r)) = (self.sync_sent[i], self.sync_recv[i]) else { return };
        let res = resolve_sync(s, r).unwrap_or(Vlsm::Reset);
        self.v[i] = res;
        self.sync_pending[i] = false;
        self.sync_sent[i] = None;
        self.sync_recv[i] = None;
        self.sent_req_active[i] = false;
        self.sent_status_active[i] = res == Vlsm::Active;
        self.recv_status_active[i] = res == Vlsm::Active;
        self.rx_req_active[i] = false;
    }

    /// Time passes (the model's `now` is advanced by the caller).
    pub fn settle(&mut self) {
        for i in 0..2 {
            let inst = Self::inst(i);
            if self.pcie_mode {
                continue;
            }
            // entry to Active
            if self.want[i] == Want::Active && matches!(self.v[i], Vlsm::Reset | Vlsm::Retrain | Vlsm::ActivePmNak | Vlsm::L1) && self.link_ready && !self.recovery && !self.sync_pending[i] {
                if self.v[i] == Vlsm::ActivePmNak {
                    self.v[i] = Vlsm::Active;
                    continue;
                }
                let may_start = self.role == Dir::Dn || self.seen_nonphy || self.faults.up_first;
                if !self.sent_req_active[i] && may_start {
                    self.sent_req_active[i] = true;
                    self.push(Almp::Vlsm { req: true, state: enc::ACTIVE, inst });
                }
                if self.v[i] == Vlsm::L1 {
                    continue;
                }
                if self.rx_req_active[i] && !self.sent_status_active[i] && !self.status_queued[i] && !self.faults.no_active_status {
                    // the vLSM counts the Status as sent when it has left the port (tx_almp)
                    self.status_queued[i] = true;
                    self.push(Almp::Vlsm { req: false, state: enc::ACTIVE, inst });
                }
                if self.sent_status_active[i] && self.recv_status_active[i] {
                    self.v[i] = Vlsm::Active;
                }
            }
            if self.faults.unprompted_status && self.v[i] == Vlsm::Reset && i == 0 {
                self.faults.unprompted_status = false;
                self.push(Almp::Vlsm { req: false, state: enc::ACTIVE, inst });
            }
            // power management: initiated by the Upstream Port
            if self.v[i] == Vlsm::Active && matches!(self.want[i], Want::L1 | Want::L2) && self.pm_req_tx[i].is_none() && (self.role == Dir::Up || self.faults.dp_pm_request) {
                let st = if self.want[i] == Want::L2 { enc::L2 } else { enc::L1_0 };
                self.pm_req_tx[i] = Some((st, self.now));
                self.push(Almp::Vlsm { req: true, state: st, inst });
            }
            // PM retry after 1 ms (68B)
            if let Some((st, t0)) = self.pm_req_tx[i]
                && !self.f256
                && self.now >= t0 + th("CXL-AM11", 0, if self.faults.fast_pm_retry { 100_000_000 } else { 1_000_000_000 }) as Ps
                && self.v[i] == Vlsm::Active
            {
                self.pm_req_tx[i] = Some((st, self.now));
                self.push(Almp::Vlsm { req: true, state: st, inst });
            }
            // the Downstream Port's response
            if let Some((st, t0)) = self.pm_req_rx[i]
                && self.role == Dir::Dn
            {
                let want_pm = self.accept_pm && matches!(self.want[i], Want::L1 | Want::L2);
                let wait = if self.faults.fast_pmnak { 0 } else { self.faults.slow_response_ps.unwrap_or(self.pm_decide_ps) };
                if want_pm && self.v[i] == Vlsm::Active {
                    self.pm_req_rx[i] = None;
                    self.v[i] = if st == enc::L2 { Vlsm::L2 } else { Vlsm::L1 };
                    self.push(Almp::Vlsm { req: false, state: st, inst });
                    self.sent_status_active[i] = false;
                    self.recv_status_active[i] = false;
                    self.sent_req_active[i] = false;
                } else if !want_pm && self.now >= t0 + wait {
                    if self.f256 {
                        if !self.faults.no_pmnak {
                            self.pm_req_rx[i] = None;
                            self.push(Almp::Vlsm { req: false, state: enc::PMNAK, inst });
                        }
                    } else if self.faults.refuse_with_active {
                        self.pm_req_rx[i] = None;
                        self.push(Almp::Vlsm { req: false, state: enc::ACTIVE, inst });
                    }
                }
            }
        }
        // L0p (256B)
        if self.f256 {
            if let Some((t0, w, _)) = self.l0p_rx {
                let lim: Ps = if self.faults.l0p_slow { 5_000_000 } else { 0 };
                if self.now >= t0 + lim {
                    self.l0p_rx = None;
                    let width = if self.faults.l0p_wrong_width { (w + 1) & 7 } else { w };
                    self.push(Almp::L0p { req: false, prio: false, width });
                    self.l0p_cmd = Some((false, w));
                }
            }
        }
    }

    /// Start an L0p width request (256B).
    pub fn l0p_request(&mut self, width: u8, prio: bool) {
        if self.l0p_out.is_none() || self.faults.l0p_double {
            self.l0p_out = Some((self.now, width));
            self.push(Almp::L0p { req: true, prio, width });
        }
    }

    /// The next ALMP to transmit.
    pub fn tx_almp(&mut self) -> Option<Almp> {
        if self.pcie_mode {
            return None;
        }
        self.settle();
        let a = self.out.pop_front();
        if let Some(Almp::Vlsm { req: false, state: enc::ACTIVE, inst }) = a
            && let Some(i) = Self::idx(inst)
            && self.status_queued[i]
        {
            self.status_queued[i] = false;
            self.sent_status_active[i] = true;
            self.rx_req_active[i] = false;
            self.settle();
        }
        a
    }
}

// ------------------------------------------------------------------------------------------------------------------------------
// frame level checks: Protocol ID, NULL flit, ALMP flit format
// ------------------------------------------------------------------------------------------------------------------------------

/// Check a 68B frame (2 B Protocol ID and the 66 B flit image) and return the ALMP bytes it carries, if any.
pub fn check_frame68(r: &mut Reporter, dir: Dir, f: &[u8; 68]) -> Option<([u8; 4], bool)> {
    let p = f[0] as u16 | (f[1] as u16) << 8;
    let valid = pid::ALL.contains(&p);
    let rep_ok = f[0] == f[1];
    r.chk(Rule::ProtocolId, valid && rep_ok, || format!("{dir:?} Protocol ID {p:#06x} is not a defined encoding with both halves equal"));
    match p {
        pid::NULL | pid::NULL_EDS => {
            let z = f[2..].iter().all(|b| *b == 0);
            r.chk(Rule::NullFlit, z, || format!("{dir:?} NULL flit with a nonzero payload"));
            None
        }
        pid::ALMP => {
            let mut c = [[0u8; 4]; 4];
            for k in 0..4 {
                c[k].copy_from_slice(&f[2 + 4 * k..6 + 4 * k]);
            }
            let same = c.iter().all(|x| *x == c[0]);
            let zero = f[18..].iter().all(|b| *b == 0);
            r.chk(Rule::AlmpFormat, same && zero, || format!("{dir:?} ALMP flit: the four copies differ or the upper bits are not zero"));
            Some((c[0], same && zero))
        }
        _ => None,
    }
}

/// Word-level framer: a 32-bit beat interface carrying ordered set blocks (4 beats), 68B frames (17 beats) and 256B frames (64 beats: the 242-byte body, 8 B CRC, 6 B FEC).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Os = 1,
    F68 = 2,
    F256 = 3,
}

impl BlockKind {
    pub fn beats(self) -> usize {
        match self {
            BlockKind::Os => 4,
            BlockKind::F68 => 17,
            BlockKind::F256 => 64,
        }
    }
    pub fn from_code(c: u8) -> Option<BlockKind> {
        match c {
            1 => Some(BlockKind::Os),
            2 => Some(BlockKind::F68),
            3 => Some(BlockKind::F256),
            _ => None,
        }
    }
}

/// Assembles beats into blocks for one direction and checks that a block is never interrupted (CXL-AM23).
#[derive(Debug)]
pub struct Framer {
    cur: Option<(BlockKind, Vec<u32>)>,
}

impl Framer {
    pub fn new() -> Framer {
        Framer { cur: None }
    }

    /// One beat: `kind` (0: idle), `sop` start of block. Returns a completed block.
    pub fn beat(&mut self, r: &mut Reporter, dir: Dir, kind: u8, sop: bool, data: u32) -> Option<(BlockKind, Vec<u32>)> {
        if kind == 0 {
            if let Some((k, v)) = &self.cur {
                let (kk, n) = (*k, v.len());
                r.fail(Rule::FlitBoundary, || format!("{dir:?} {kk:?} block interrupted after {n} beats by an idle beat"));
                self.cur = None;
            }
            return None;
        }
        let bk = BlockKind::from_code(kind);
        if sop {
            if let Some((k, v)) = &self.cur {
                let (kk, n) = (*k, v.len());
                r.fail(Rule::FlitBoundary, || format!("{dir:?} a new block started inside a {kk:?} block after {n} beats"));
            }
            self.cur = bk.map(|k| (k, vec![]));
        } else if self.cur.is_none() {
            r.fail(Rule::FlitBoundary, || format!("{dir:?} beat outside a block"));
            return None;
        }
        let (k, v) = self.cur.as_mut()?;
        if bk != Some(*k) {
            let kk = *k;
            r.fail(Rule::FlitBoundary, || format!("{dir:?} beat of kind {kind} inside a {kk:?} block"));
            self.cur = None;
            return None;
        }
        v.push(data);
        if v.len() == k.beats() {
            return self.cur.take();
        }
        None
    }
}

// ------------------------------------------------------------------------------------------------------------------------------
// ARB/MUX checker
// ------------------------------------------------------------------------------------------------------------------------------

/// What the ARB/MUX monitor sees.
#[derive(Clone, Copy, Debug)]
pub enum AmEv {
    /// An ALMP transmitted by the port with this transmit direction (raw bytes, and whether the four 68B copies agreed).
    Tx(Dir, [u8; 4], bool),
    /// An ALMP received by the port at the other end of direction `Dir`.
    Rx(Dir, [u8; 4], bool),
    /// A CXL.io (inst 1) or CXL.cachemem (inst 2) protocol flit transmitted (not NULL, not ALMP).
    Flit(Dir, u8),
    /// The physical layer entered Recovery / returned to L0 (68B) at the port with this transmit direction.
    RecoveryEnter(Dir),
    RecoveryExit(Dir),
    /// A vLSM state change of the port (as the device reports it): interface instance, new state.
    State(Dir, u8, Vlsm),
    /// The multi-vLSM resolved request to the physical layer.
    PhyRequest(Dir, Vlsm),
    /// The link reached the negotiated L0p width.
    L0pReached(Dir),
    /// Time passes (the reporter's `now`).
    Tick,
}

#[derive(Clone, Debug, Default)]
struct Ife {
    sent_req_active: bool,
    sent_status_active: bool,
    recv_status_active: bool,
    rx_req_active_pending: bool,
    pm_req_rx: Option<(u8, Ps)>,
    pm_req_tx: Option<(u8, Ps, Ps)>,
    state: Option<Vlsm>,
    sync_pending: bool,
    sync_sent: Option<Vlsm>,
    sync_recv: Option<Vlsm>,
    resolved_active: bool,
    resolved: Option<Vlsm>,
    abort_rx: bool,
    pending_unexpected: bool,
}

/// The ARB/MUX checker.
#[derive(Debug)]
pub struct ArbMuxChecker {
    pub r: Reporter,
    pub f256: bool,
    pub cxl_mode: bool,
    ife: [[Ife; 2]; 2],
    any_almp: bool,
    l0p_out: [Option<(Ps, u8)>; 2],
    l0p_in: [Option<(Ps, u8)>; 2],
    l0p_ack: [Option<Ps>; 2],
    states: [[Vlsm; 2]; 2],
}

fn ix(d: Dir) -> usize {
    d.idx()
}

impl ArbMuxChecker {
    pub fn new(f256: bool) -> ArbMuxChecker {
        let mut c = ArbMuxChecker { r: Reporter::new(), f256, cxl_mode: true, ife: Default::default(), any_almp: false, l0p_out: [None; 2], l0p_in: [None; 2], l0p_ack: [None; 2], states: [[Vlsm::Reset; 2]; 2] };
        for e in 0..2 {
            for i in 0..2 {
                c.ife[e][i].state = Some(Vlsm::Reset);
            }
        }
        c
    }

    pub fn feed(&mut self, ev: AmEv) {
        match ev {
            AmEv::Tx(d, b, rep) => self.tx(d, b, rep),
            AmEv::Rx(d, b, rep) => self.rx(d, b, rep),
            AmEv::Flit(d, inst) => {
                let e = ix(d);
                let Some(i) = ArbMux::idx(inst) else { return };
                let f = &self.ife[e][i];
                let ok = f.state == Some(Vlsm::Active) || (f.sent_status_active && f.recv_status_active && !f.sync_pending);
                let sync = f.sync_pending;
                self.r.chk(Rule::FlitsOnlyActive, ok && !sync, || format!("{d:?} inst {inst} flit while its vLSM is not Active"));
                if i == 1 {
                    let io = &self.ife[e][0];
                    let ioa = io.state == Some(Vlsm::Active) || (io.sent_status_active && io.recv_status_active);
                    self.r.chk(Rule::IoRequired, ioa, || format!("{d:?} CXL.cachemem flit while CXL.io is not Active"));
                }
                let f = &self.ife[e][i];
                if f.resolved_active || f.state == Some(Vlsm::Active) {
                } else if f.pending_unexpected {
                    let _ = f;
                }
                let pu = self.ife[e][i].pending_unexpected;
                self.r.chk(Rule::UnexpectedAlmp, !pu, || format!("{d:?} flit after an unexpected ALMP without entering Recovery"));
            }
            AmEv::RecoveryEnter(d) => {
                let e = ix(d);
                for i in 0..2 {
                    self.ife[e][i].pending_unexpected = false;
                    if self.ife[e][i].sync_sent.is_none() {
                        self.ife[e][i].sync_sent = self.ife[e][i].state;
                    }
                    if self.ife[e][i].state == Some(Vlsm::Active) {
                        self.ife[e][i].state = Some(Vlsm::Retrain);
                    }
                }
            }
            AmEv::RecoveryExit(d) => {
                let e = ix(d);
                if !self.f256 {
                    for i in 0..2 {
                        self.ife[e][i].sync_pending = true;
                    }
                }
            }
            AmEv::State(d, inst, s) => {
                let Some(i) = ArbMux::idx(inst) else { return };
                let e = ix(d);
                let from = self.states[e][i];
                self.r.chk(Rule::VlsmArcs, arc_ok(from, s, self.f256), || format!("{d:?} inst {inst} vLSM {from:?} -> {s:?} is not an arc of Table 5-3"));
                if s == Vlsm::Active && from != Vlsm::Active {
                    let f = &self.ife[e][i];
                    match f.resolved {
                        Some(res) => {
                            self.r.chk(Rule::SyncResolution, res == Vlsm::Active, || format!("{d:?} inst {inst} vLSM Active after a Status exchange that Table 5-4 resolves to {res:?}"));
                        }
                        None => {
                            let ok = f.sent_status_active && f.recv_status_active;
                            self.r.chk(Rule::ActiveHandshake, ok, || format!("{d:?} inst {inst} vLSM Active before an Active Status ALMP was both sent and received"));
                        }
                    }
                }
                self.ife[e][i].resolved = None;
                self.states[e][i] = s;
                self.ife[e][i].state = Some(s);
            }
            AmEv::PhyRequest(d, got) => {
                let e = ix(d);
                let want = resolve_multi(self.states[e][0], self.states[e][1]);
                self.r.chk(Rule::MultiVlsm, got == want, || format!("{d:?} vLSMs {:?} / {:?} resolve to {want:?}, the request was {got:?}", self.states[e][0], self.states[e][1]));
            }
            AmEv::L0pReached(d) => self.l0p_ack[ix(d)] = None,
            AmEv::Tick => self.tick(),
        }
    }

    fn tick(&mut self) {
        let now = self.r.now;
        for e in 0..2 {
            let d = if e == 0 { Dir::Dn } else { Dir::Up };
            // an L0p request of the other port unanswered after 1 us
            if let Some((t0, _)) = self.l0p_in[e]
                && now > t0 + th("CXL-AM20", 0, 1_000_000) as Ps
            {
                self.r.fail(Rule::L0pResponseTime, || format!("{d:?} L0p request not answered within 1 us"));
                self.l0p_in[e] = None;
            }
            if let Some(t0) = self.l0p_ack[e]
                && now > t0 + th("CXL-AM22", 0, 24_000_000_000) as Ps
            {
                self.r.fail(Rule::L0pReach, || format!("{d:?} link has not reached the L0p width 24 ms after the ACK"));
                self.l0p_ack[e] = None;
            }
            for i in 0..2 {
                // 256B Downstream Port: the PM request is unanswered after 10 us
                if self.f256
                    && e == 0
                    && let Some((_, t0)) = self.ife[e][i].pm_req_rx
                    && now > t0 + th("CXL-AM10", 0, 10_000_000) as Ps
                {
                    self.r.fail(Rule::PmResponseTime, || format!("{d:?} inst {} PM request unanswered after 10 us", i + 1));
                }
            }
        }
    }

    fn tx(&mut self, d: Dir, b: [u8; 4], rep: bool) {
        let e = ix(d);
        if !self.cxl_mode {
            self.r.fail(Rule::NoAlmpInPcie, || format!("{d:?} ALMP in PCIe mode"));
            return;
        }
        let a = Almp::decode(b);
        let ok_fmt = a.is_ok() && rep && !(matches!(a, Ok(Almp::L0p { .. })) && !self.f256);
        self.r.chk(Rule::AlmpFormat, ok_fmt, || format!("{d:?} ALMP {b:02X?} (copies equal: {rep}) is malformed"));
        let Ok(a) = a else { return };
        if !self.any_almp {
            self.any_almp = true;
            self.r.chk(Rule::FirstAlmpFromDp, d == Dir::Dn, || "the first ALMP of the link is sent by the Upstream Port".into());
        }
        match a {
            Almp::Vlsm { req, state, inst } => {
                let Some(i) = ArbMux::idx(inst) else {
                    self.r.fail(Rule::AlmpEncoding, || format!("{d:?} ALMP instance {inst}"));
                    return;
                };
                let valid_req = matches!(state, enc::ACTIVE | enc::DAPM | enc::L1_0 | enc::L2);
                let valid_st = matches!(state, enc::RESET | enc::ACTIVE | enc::L1_0 | enc::L2 | enc::RETRAIN) || (state == enc::PMNAK && self.f256);
                self.r.chk(Rule::AlmpEncoding, if req { valid_req } else { valid_st }, || format!("{d:?} {} ALMP with state encoding {state:#x}", if req { "Request" } else { "Status" }));
                let now = self.r.now;
                if self.ife[e][i].sync_pending && req && !self.f256 {
                    self.r.fail(Rule::StatusSync, || format!("{d:?} inst {inst} Request ALMP before the Status ALMP of the synchronisation"));
                }
                if req {
                    match state {
                        enc::ACTIVE => {
                            let f = &mut self.ife[e][i];
                            f.sent_req_active = true;
                            // an Active Request while a PM request of the peer is pending / own PM request outstanding is an abort
                            if f.pm_req_tx.is_some() {
                                f.pm_req_tx = None;
                            }
                        }
                        enc::L1_0 | enc::L2 | enc::DAPM => {
                            self.r.chk(Rule::PmFromUpstream, d == Dir::Up, || format!("{d:?} PM Request ALMP from the Downstream Port"));
                            let f = &mut self.ife[e][i];
                            if let Some((_, _, last)) = f.pm_req_tx
                                && !self.f256
                            {
                                let lim = th("CXL-AM11", 0, 1_000_000_000) as Ps;
                                let age = now.saturating_sub(last);
                                self.r.chk(Rule::PmRetry68, age >= lim, || format!("{d:?} inst {inst} PM Request repeated after {age} ps (1 ms required)"));
                            }
                            let f = &mut self.ife[e][i];
                            let first = f.pm_req_tx.map(|x| x.1).unwrap_or(now);
                            f.pm_req_tx = Some((state, first, now));
                            // peer is the receiver: recorded at Rx
                            let a2 = self.ife[e][i].state;
                            self.r.chk(Rule::VlsmArcs, a2 == Some(Vlsm::Active), || format!("{d:?} inst {inst} PM Request in state {a2:?}"));
                        }
                        _ => {}
                    }
                } else {
                    // Status ALMP
                    let sync = self.ife[e][i].sync_pending;
                    match state {
                        enc::ACTIVE => {
                            let f = &mut self.ife[e][i];
                            if sync {
                                f.sync_sent = f.sync_sent.or(Some(Vlsm::Active));
                                f.sync_sent = Some(Vlsm::Active);
                            } else if f.rx_req_active_pending {
                                f.rx_req_active_pending = false;
                                f.sent_status_active = true;
                            } else if f.abort_rx {
                                // the answer to an abort of PM entry
                                f.abort_rx = false;
                            } else if f.pm_req_rx.is_some() {
                                // an Active Status answering a PM request that was not aborted: a refusal; 68B sends no Status, 256B sends Active.PMNAK
                                f.pm_req_rx = None;
                                if self.f256 {
                                    self.r.fail(Rule::PmNak256, || format!("{d:?} inst {inst} Status ALMP{{Active}} in answer to a PM Request (256B: Active.PMNAK)"));
                                } else {
                                    self.r.fail(Rule::PmNoStatus68, || format!("{d:?} inst {inst} Status ALMP in answer to a refused PM request (68B)"));
                                }
                            } else if f.state == Some(Vlsm::Active) && f.sent_status_active {
                                // a repeated Status on an Active vLSM
                                self.r.fail(Rule::UnexpectedAlmp, || format!("{d:?} inst {inst} unprompted Status ALMP{{Active}}"));
                            } else {
                                self.r.fail(Rule::UnexpectedAlmp, || format!("{d:?} inst {inst} unprompted Status ALMP{{Active}}"));
                            }
                        }
                        enc::L1_0 | enc::L2 => {
                            let f = &mut self.ife[e][i];
                            if f.abort_rx {
                                self.r.fail(Rule::PmAbort, || format!("{d:?} inst {inst} completed PM entry after the Upstream Port aborted it with an Active Request"));
                                f.abort_rx = false;
                                return;
                            }
                            if sync {
                                f.sync_sent = Some(if state == enc::L2 { Vlsm::L2 } else { Vlsm::L1 });
                            } else if let Some((st, t0)) = f.pm_req_rx.take() {
                                f.sent_status_active = false;
                                f.recv_status_active = false;
                                f.sent_req_active = false;
                                let age = now.saturating_sub(t0);
                                if self.f256 {
                                    let lim = th("CXL-AM10", 1, 10_000_000) as Ps;
                                    self.r.chk(Rule::PmResponseTime, age <= lim, || format!("{d:?} inst {inst} PM Status after {age} ps"));
                                }
                                let _ = st;
                            } else {
                                self.r.fail(Rule::UnexpectedAlmp, || format!("{d:?} inst {inst} Status ALMP in a PM state without a Request"));
                            }
                        }
                        enc::PMNAK => {
                            let f = &mut self.ife[e][i];
                            if let Some((_, t0)) = f.pm_req_rx.take() {
                                let age = now.saturating_sub(t0);
                                let lo = th("CXL-AM9", 0, 1_000_000) as Ps;
                                let hi = th("CXL-AM10", 2, 10_000_000) as Ps;
                                self.r.chk(Rule::PmNakWait, age >= lo, || format!("{d:?} inst {inst} Active.PMNAK after {age} ps (at least 1 us)"));
                                self.r.chk(Rule::PmResponseTime, age <= hi, || format!("{d:?} inst {inst} Active.PMNAK after {age} ps (10 us)"));
                            } else {
                                self.r.fail(Rule::UnexpectedAlmp, || format!("{d:?} inst {inst} unprompted Active.PMNAK"));
                            }
                        }
                        enc::RESET | enc::RETRAIN => {
                            let f = &mut self.ife[e][i];
                            if sync {
                                f.sync_sent = Some(if state == enc::RESET { Vlsm::Reset } else { Vlsm::Retrain });
                            } else {
                                self.r.fail(Rule::UnexpectedAlmp, || format!("{d:?} inst {inst} Status ALMP in state {state:#x} outside Status Synchronisation"));
                            }
                        }
                        _ => {}
                    }
                    // 256B: a pending PM request answered by anything else
                    if sync {
                        self.ife[e][i].resolved_active = false;
                        self.maybe_resolve(e, i, d);
                    }
                }
                // pending unexpected reaction
                if self.ife[e][i].pending_unexpected {
                    self.r.fail(Rule::UnexpectedAlmp, || format!("{d:?} inst {inst} ALMP after an unexpected ALMP without entering Recovery"));
                    self.ife[e][i].pending_unexpected = false;
                }
                // the Active exchange complete?
                let f = &mut self.ife[e][i];
                if f.sent_status_active && f.recv_status_active && f.state != Some(Vlsm::Active) && !f.sync_pending {
                    f.state = Some(Vlsm::Active);
                    self.states[e][i] = Vlsm::Active;
                }
            }
            Almp::L0p { req, prio: _, width } => {
                if !self.f256 {
                    return;
                }
                if req {
                    if self.l0p_out[e].is_some() {
                        self.r.fail(Rule::L0pOutstanding, || format!("{d:?} second L0p request while one is outstanding"));
                    }
                    self.l0p_out[e] = Some((self.r.now, width));
                } else if let Some((t0, w)) = self.l0p_in[e].take() {
                    let _ = t0;
                    if width != 8 {
                        self.r.chk(Rule::L0pWidth, width == w, || format!("{d:?} L0p ACK width {width} for a request of width {w}"));
                        self.l0p_ack[e] = Some(self.r.now);
                    }
                }
            }
        }
    }

    fn maybe_resolve(&mut self, e: usize, i: usize, d: Dir) {
        let f = &mut self.ife[e][i];
        if let (Some(s), Some(r)) = (f.sync_sent, f.sync_recv) {
            let res = resolve_sync(s, r);
            f.sync_pending = false;
            f.sync_sent = None;
            f.sync_recv = None;
            if let Some(res) = res {
                f.resolved = Some(res);
                f.resolved_active = res == Vlsm::Active;
                f.state = Some(res);
                self.states[e][i] = res;
                if res == Vlsm::Active {
                    f.sent_status_active = true;
                    f.recv_status_active = true;
                } else {
                    f.sent_status_active = false;
                    f.recv_status_active = false;
                }
            }
            let _ = d;
        }
    }

    fn rx(&mut self, d: Dir, b: [u8; 4], _rep: bool) {
        // the receiver is the port transmitting in the other direction
        let e = ix(d.other());
        let Ok(a) = Almp::decode(b) else { return };
        match a {
            Almp::Vlsm { req, state, inst } => {
                let Some(i) = ArbMux::idx(inst) else { return };
                let now = self.r.now;
                if req {
                    match state {
                        enc::ACTIVE => {
                            let f = &mut self.ife[e][i];
                            if f.state == Some(Vlsm::L1) {
                                f.state = Some(Vlsm::Retrain);
                                self.states[e][i] = Vlsm::Retrain;
                            }
                            if f.pm_req_rx.take().is_some() {
                                // an abort of PM entry: the answer is an Active Status, no handshake
                                f.abort_rx = true;
                            } else {
                                f.rx_req_active_pending = true;
                            }
                        }
                        enc::L1_0 | enc::L2 | enc::DAPM => {
                            self.ife[e][i].pm_req_rx = Some((state, now));
                        }
                        _ => {}
                    }
                } else {
                    let f = &mut self.ife[e][i];
                    match state {
                        enc::ACTIVE => {
                            if f.sync_pending {
                                f.sync_recv = Some(Vlsm::Active);
                                self.maybe_resolve(e, i, d);
                            } else if f.sent_req_active {
                                f.recv_status_active = true;
                                f.sent_req_active = false;
                            } else if f.pm_req_tx.is_some() {
                                f.pm_req_tx = None;
                            } else if !self.f256 {
                                f.pending_unexpected = true;
                            }
                        }
                        enc::L1_0 | enc::L2 => {
                            if f.sync_pending {
                                f.sync_recv = Some(if state == enc::L2 { Vlsm::L2 } else { Vlsm::L1 });
                                self.maybe_resolve(e, i, d);
                            } else if f.pm_req_tx.take().is_some() {
                                let s = if state == enc::L2 { Vlsm::L2 } else { Vlsm::L1 };
                                f.state = Some(s);
                                self.states[e][i] = s;
                                f.sent_status_active = false;
                                f.recv_status_active = false;
                            } else if !self.f256 {
                                f.pending_unexpected = true;
                            }
                        }
                        enc::PMNAK => {
                            f.pm_req_tx = None;
                        }
                        enc::RESET | enc::RETRAIN => {
                            if f.sync_pending {
                                f.sync_recv = Some(if state == enc::RESET { Vlsm::Reset } else { Vlsm::Retrain });
                                self.maybe_resolve(e, i, d);
                            } else if !self.f256 {
                                f.pending_unexpected = true;
                            }
                        }
                        _ => {}
                    }
                }
                let f = &mut self.ife[e][i];
                if f.sent_status_active && f.recv_status_active && f.state != Some(Vlsm::Active) && !f.sync_pending {
                    f.state = Some(Vlsm::Active);
                    self.states[e][i] = Vlsm::Active;
                }
            }
            Almp::L0p { req, prio: _, width } => {
                if req {
                    self.l0p_in[e] = Some((self.r.now, width));
                } else {
                    self.l0p_out[e] = None;
                }
            }
        }
    }
}
