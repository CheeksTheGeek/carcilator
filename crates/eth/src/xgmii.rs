// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 10 Gigabit Media Independent Interface of IEEE 802.3-2022 Clause 46 as 64-bit columns (eight lanes, two 32-bit XGMII transfers per column: the
//! 156.25 MHz single-data-rate form used by MAC / PCS implementations). Lanes 0..3 are the first transfer, lanes 4..7 the second; octet `k` of a column
//! presented at time `t` is placed at `t + k * 800 ps` (the serial time of the octet at 10 Gb/s).
//!
//! [`XgmiiChecker`] assembles the frames of one direction (the Start character takes the place of the first preamble octet, the SFD is the octet after the
//! seven, 46.2.2) and judges the character stream (rules `ETH-X*`); [`LinkFaultFsm`] is the link fault signalling state diagram of 46.3.4 (Figure 46-11).

use crate::frame::{PREAMBLE, PREAMBLE_LEN};
use crate::mac::WireFrame;
use crate::mutation::lim;
use crate::rules::{Log, XgmiiRule};
use periph::Ps;

/// One octet at 10 Gb/s.
pub const OCT_PS: Ps = 800;

/// XGMII control characters (Table 46-3).
pub const IDLE: u8 = 0x07;
pub const LPI: u8 = 0x06;
pub const SEQ: u8 = 0x9C;
pub const START: u8 = 0xFB;
pub const TERM: u8 = 0xFD;
pub const ERR: u8 = 0xFE;

/// A column: data octets in `d` (lane k in bits 8k+7:8k) and control flags in `c` (bit k set: lane k carries a control character).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Col {
    pub d: u64,
    pub c: u8,
}

impl Col {
    pub const IDLE: Col = Col { d: 0x0707_0707_0707_0707, c: 0xFF };
    /// A Local Fault / Remote Fault / Link Interruption ordered set (Table 46-5) on both transfers; `ty` is the lane 3 value.
    pub fn fault(ty: u8) -> Col {
        let mut c = Col::IDLE;
        for base in [0, 4] {
            c.set(base, SEQ, true);
            c.set(base + 1, 0, false);
            c.set(base + 2, 0, false);
            c.set(base + 3, ty, false);
        }
        c
    }
    pub fn lane(&self, k: usize) -> (u8, bool) {
        ((self.d >> (8 * k)) as u8, self.c >> k & 1 == 1)
    }
    pub fn set(&mut self, k: usize, v: u8, ctl: bool) {
        self.d = self.d & !(0xFFu64 << (8 * k)) | (u64::from(v) << (8 * k));
        self.c = self.c & !(1 << k) | (u8::from(ctl) << k);
    }
}

#[derive(Clone, Debug, Default)]
pub struct XgmiiCfg {
    /// A receiving RS: the gap is judged by the five-octet minimum (46.2.1) instead of the deficit idle count of a transmitting RS.
    pub rx_side: bool,
    /// LPI (0x06) accepted (EEE).
    pub lpi: bool,
}

struct Cur {
    t_first: Ps,
    t_sfd: Ps,
    t_ts: Ps,
    pre: Vec<u8>,
    sfd: Option<u8>,
    body: Vec<u8>,
    err: bool,
    bad: bool,
}

/// Frame assembler and rule checker for one direction of an XGMII.
pub struct XgmiiChecker {
    pub cfg: XgmiiCfg,
    pub log: Log<XgmiiRule>,
    pub frames: Vec<WireFrame>,
    cur: Option<Cur>,
    /// Octets since the last Terminate (inclusive); `None` before the first frame.
    ifg: Option<u64>,
    dic: u64,
    /// Terminate seen earlier in the current column: lanes after it must be control characters.
    after_t: bool,
    /// A data octet outside a frame was already reported in this run of stray data.
    stray: bool,
    /// Data lanes of a Sequence ordered set still to come (they are data octets outside a frame by design).
    ord: u8,
    pub columns: u64,
}

impl XgmiiChecker {
    pub fn new(cfg: XgmiiCfg) -> XgmiiChecker {
        XgmiiChecker { cfg, log: Log::default(), frames: Vec::new(), cur: None, ifg: None, dic: 0, after_t: false, stray: false, ord: 0, columns: 0 }
    }

    pub fn in_frame(&self) -> bool {
        self.cur.is_some()
    }

    /// The current deficit idle count.
    pub fn dic(&self) -> u64 {
        self.dic
    }

    fn end_frame(&mut self, ot: Ps) {
        let c = self.cur.take().unwrap();
        self.frames.push(WireFrame { t_first: c.t_first, t_sfd: c.t_sfd, t_ts: c.t_ts, t_end: ot, pre: c.pre, sfd: c.sfd.unwrap_or(0), body: c.body, err: c.err });
        self.ifg = Some(1);
    }

    /// One column at time `t`.
    pub fn step(&mut self, t: Ps, col: Col) {
        self.columns += 1;
        self.after_t = false;
        for k in 0..8 {
            let (b, ctl) = col.lane(k);
            let ot = t + k as u64 * OCT_PS;
            let lane0 = k % 4 == 0;
            if ctl && lane0 && (b == START || b == SEQ) {
                // a new frame or ordered set starts later in the column that holds the Terminate character: its data lanes are not "data after the Terminate"
                self.after_t = false;
            }
            if ctl {
                match b {
                    IDLE | TERM | ERR => {}
                    LPI if self.cfg.lpi => {}
                    SEQ => {
                        if !lane0 {
                            self.log.report(XgmiiRule::SequenceLane, ot, format!("Sequence character on lane {k}"));
                        } else {
                            let (l1, c1) = col.lane(k + 1);
                            let (l2, c2) = col.lane(k + 2);
                            let (l3, c3) = col.lane(k + 3);
                            if c1 || c2 || c3 || l1 != 0 || l2 != 0 || !(1..=3).contains(&l3) {
                                self.log.report(XgmiiRule::SequenceSet, ot, format!("ordered set 9c {l1:02x} {l2:02x} {l3:02x} (control flags {c1}{c2}{c3})"));
                            }
                        }
                    }
                    START => {
                        if !lane0 {
                            self.log.report(XgmiiRule::StartLane, ot, format!("Start character on lane {k}"));
                        }
                    }
                    _ => self.log.report(XgmiiRule::ControlCode, ot, format!("reserved control character {b:02x} on lane {k}")),
                }
            }
            if self.after_t && !ctl {
                self.log.report(XgmiiRule::AfterTerminate, ot, format!("data octet {b:02x} on lane {k} after the Terminate character"));
            }
            match &mut self.cur {
                None => {
                    if ctl && b == START {
                        if let Some(ifg) = self.ifg {
                            self.gap(ot, ifg);
                        }
                        self.cur = Some(Cur { t_first: ot, t_sfd: 0, t_ts: 0, pre: vec![PREAMBLE], sfd: None, body: Vec::new(), err: false, bad: false });
                    } else {
                        if let Some(g) = &mut self.ifg {
                            *g += 1;
                        }
                        if ctl {
                            self.stray = false;
                            self.ord = if b == SEQ && lane0 { 3 } else { 0 };
                        } else if self.ord > 0 {
                            self.ord -= 1;
                        } else if !self.after_t && !self.stray {
                            self.stray = true;
                            self.log.report(XgmiiRule::InFrame, ot, format!("data octet {b:02x} on lane {k} outside a frame"));
                        }
                    }
                }
                Some(c) => {
                    if ctl {
                        if b == ERR {
                            c.err = true;
                            continue;
                        }
                        if b == TERM {
                            self.after_t = true;
                        } else {
                            c.err = true;
                            if !c.bad {
                                c.bad = true;
                                self.log.report(XgmiiRule::InFrame, ot, format!("control character {b:02x} on lane {k} inside a frame"));
                            }
                        }
                        self.end_frame(ot);
                    } else if c.sfd.is_none() {
                        // the SFD is the octet after the 7 preamble octets, the first of which is the Start character (46.2.2: SFD on lane 3 of the second transfer)
                        if c.pre.len() == PREAMBLE_LEN {
                            c.sfd = Some(b);
                            c.t_sfd = ot;
                        } else {
                            c.pre.push(b);
                        }
                    } else {
                        if c.body.is_empty() {
                            c.t_ts = ot;
                        }
                        c.body.push(b);
                    }
                }
            }
        }
    }

    fn gap(&mut self, t: Ps, ifg: u64) {
        if self.cfg.rx_side {
            let min = lim("X8.min", 5) as u64;
            if ifg < min {
                self.log.report(XgmiiRule::RxMinIpg, t, format!("gap of {ifg} octets, the minimum at a receiving RS is {min}"));
            }
            return;
        }
        let nominal = lim("X7.ifg", 12) as u64;
        self.dic = (self.dic + nominal).saturating_sub(ifg);
        let max = lim("X7.dic", 3) as u64;
        if self.dic > max {
            self.log.report(XgmiiRule::DeficitIdle, t, format!("gap of {ifg} octets: deficit idle count {} exceeds {max}", self.dic));
        }
    }
}

/// `link_fault` of 46.3.4.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkFault {
    Ok,
    Local,
    Remote,
    LinkInterruption,
}

/// The link fault signalling state diagram (Figure 46-11), one call per 32-bit XGMII column (RX_CLK rising and falling edge each).
pub struct LinkFaultFsm {
    pub link_fault: LinkFault,
    seq_cnt: u32,
    col_cnt: u32,
    last: Option<u8>,
}

impl Default for LinkFaultFsm {
    fn default() -> Self {
        LinkFaultFsm { link_fault: LinkFault::Ok, seq_cnt: 0, col_cnt: 0, last: None }
    }
}

impl LinkFaultFsm {
    /// `seq`: the seq_type of the fault_sequence this column is (1 Local Fault, 2 Remote Fault, 3 Link Interruption), `None` for any other column.
    pub fn column(&mut self, seq: Option<u8>) {
        match seq {
            Some(ty) => {
                self.seq_cnt = if self.last == Some(ty) { self.seq_cnt + 1 } else { 1 };
                self.last = Some(ty);
                self.col_cnt = 0;
                if self.seq_cnt >= lim("X9.seq", 4) as u32 {
                    self.link_fault = match ty {
                        1 => LinkFault::Local,
                        2 => LinkFault::Remote,
                        _ => LinkFault::LinkInterruption,
                    };
                }
            }
            None => {
                self.col_cnt += 1;
                if self.col_cnt > lim("X9.cols", 127) as u32 {
                    self.link_fault = LinkFault::Ok;
                    self.seq_cnt = 0;
                    self.last = None;
                }
            }
        }
    }

    /// The fault_sequence type of a 32-bit transfer (lanes `base..base+4` of a 64-bit column), if it is one.
    pub fn seq_of(col: &Col, base: usize) -> Option<u8> {
        let l: Vec<(u8, bool)> = (0..4).map(|i| col.lane(base + i)).collect();
        (l[0] == (SEQ, true) && l[1] == (0, false) && l[2] == (0, false) && !l[3].1 && (1..=3).contains(&l[3].0)).then_some(l[3].0)
    }
}

/// The transmit side of the link fault response (46.3.4): fed with the columns this RS receives and the columns it sends.
pub struct LinkFaultTx {
    pub fsm: LinkFaultFsm,
    pub log: Log<XgmiiRule>,
    /// Columns (32-bit transfers) after link_fault changes during which the response may still lag (defined here).
    pub react: u64,
    since: u64,
    state: LinkFault,
}

impl LinkFaultTx {
    pub fn new() -> LinkFaultTx {
        LinkFaultTx { fsm: LinkFaultFsm::default(), log: Log::default(), react: 8, since: 0, state: LinkFault::Ok }
    }

    /// One 64-bit column received and the one sent in the same clock.
    pub fn step(&mut self, t: Ps, rx: Col, tx: Col) {
        for base in [0usize, 4] {
            self.fsm.column(LinkFaultFsm::seq_of(&rx, base));
            if self.fsm.link_fault != self.state {
                self.state = self.fsm.link_fault;
                self.since = 0;
            } else {
                self.since += 1;
            }
            if self.since < lim("X9.react", self.react as i64) as u64 {
                continue;
            }
            let ot = t + base as u64 * OCT_PS;
            match self.state {
                LinkFault::Local => {
                    if LinkFaultFsm::seq_of(&tx, base) != Some(2) {
                        self.log.report(XgmiiRule::LinkFaultTx, ot, "Local Fault received but no Remote Fault ordered set sent".into());
                    }
                }
                LinkFault::Remote | LinkFault::LinkInterruption => {
                    if (0..4).any(|i| tx.lane(base + i) != (IDLE, true)) {
                        self.log.report(XgmiiRule::LinkFaultIdle, ot, "Remote Fault / Link Interruption received but the transmitter is not idle".into());
                    }
                }
                LinkFault::Ok => {}
            }
        }
    }
}

impl Default for LinkFaultTx {
    fn default() -> Self {
        LinkFaultTx::new()
    }
}

/// Builds the columns that carry a frame: the preamble with the Start character, the data, the Terminate character, then idle to the end of the column.
/// `start_lane` is 0 or 4. Returns the columns (the first one starts with `start_lane` idle lanes).
pub fn encode(wire: &[u8], start_lane: usize) -> Vec<Col> {
    let mut cols = vec![Col::IDLE];
    let mut lane = start_lane;
    let push = |cols: &mut Vec<Col>, lane: &mut usize, v: u8, ctl: bool| {
        if *lane == 8 {
            cols.push(Col::IDLE);
            *lane = 0;
        }
        cols.last_mut().unwrap().set(*lane, v, ctl);
        *lane += 1;
    };
    for (i, &b) in wire.iter().enumerate() {
        if i == 0 {
            push(&mut cols, &mut lane, START, true);
        } else {
            push(&mut cols, &mut lane, b, false);
        }
    }
    push(&mut cols, &mut lane, TERM, true);
    cols
}
