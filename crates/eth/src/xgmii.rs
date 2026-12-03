// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 10 Gigabit Media Independent Interface of IEEE 802.3-2022 Clause 46 as 64-bit columns (eight lanes, two 32-bit XGMII transfers per column: the
//! 156.25 MHz single-data-rate form used by MAC / PCS implementations). Lanes 0..3 are the first transfer, lanes 4..7 the second; octet `k` of a column
//! presented at time `t` is placed at `t + k * 800 ps` (the serial time of the octet at 10 Gb/s).

use crate::frame::PREAMBLE;
use crate::mac::WireFrame;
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
    pub fn lane(&self, k: usize) -> (u8, bool) {
        ((self.d >> (8 * k)) as u8, self.c >> k & 1 == 1)
    }
    pub fn set(&mut self, k: usize, v: u8, ctl: bool) {
        self.d = self.d & !(0xFFu64 << (8 * k)) | (u64::from(v) << (8 * k));
        self.c = self.c & !(1 << k) | (u8::from(ctl) << k);
    }
}

/// Turns the columns of one direction into frames.
#[derive(Default)]
pub struct XgmiiAsm {
    cur: Option<Cur>,
    pub frames: Vec<WireFrame>,
}

struct Cur {
    t_first: Ps,
    t_sfd: Ps,
    t_ts: Ps,
    pre: Vec<u8>,
    sfd: Option<u8>,
    body: Vec<u8>,
    err: bool,
}

impl XgmiiAsm {
    pub fn new() -> XgmiiAsm {
        XgmiiAsm::default()
    }

    pub fn in_frame(&self) -> bool {
        self.cur.is_some()
    }

    /// One column at time `t`.
    pub fn step(&mut self, t: Ps, col: Col) {
        for k in 0..8 {
            let (b, ctl) = col.lane(k);
            let ot = t + k as u64 * OCT_PS;
            match &mut self.cur {
                None => {
                    if ctl && b == START {
                        self.cur = Some(Cur { t_first: ot, t_sfd: 0, t_ts: 0, pre: vec![PREAMBLE], sfd: None, body: Vec::new(), err: false });
                    }
                }
                Some(c) => {
                    if ctl {
                        if b == ERR {
                            c.err = true;
                            continue;
                        }
                        if b != TERM {
                            c.err = true;
                        }
                        let c = self.cur.take().unwrap();
                        self.frames.push(WireFrame { t_first: c.t_first, t_sfd: c.t_sfd, t_ts: c.t_ts, t_end: ot, pre: c.pre, sfd: c.sfd.unwrap_or(0), body: c.body, err: c.err });
                    } else if c.sfd.is_none() {
                        // the SFD is the octet after the 7 preamble octets, the first of which is the Start character (46.2.2: SFD on lane 3 of the second transfer)
                        if c.pre.len() == crate::frame::PREAMBLE_LEN {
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
