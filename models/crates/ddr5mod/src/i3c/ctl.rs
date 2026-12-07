// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sideband controller engine: executes a list of bus operations as a waveform (SCL, SDA drive) at exact times and records what it
//! sampled. Open-drain phases (I2C mode, the address byte and its ACK in I3C mode) and push-pull phases (SDR bytes with the T bit) are
//! separate operations; every timing parameter is in `Timing` so a violating waveform is a changed field.

use super::{Drv, Pins, Timing};
use crate::sb::{crc8, t_bit};
use super::Ps;
use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// Bus released for this long.
    Idle(Ps),
    /// Bus released until this absolute time (ps).
    Until(Ps),
    /// Record the external input pins (`set_ext`) at this moment (`Res::Probe`).
    Probe,
    /// Drive the external stimulus pins (`stim`) with this value.
    Stim(u64),
    /// START, or repeated START inside a frame.
    Start,
    Stop,
    /// Address byte in open drain (7-bit address + R/W) and its ACK clock (`Res::Ack`). 0x7E / W is not part of the PEC.
    Addr(u8, bool),
    /// The same with the SDA driven push-pull high on the 1 bits (the I3C-H8 defect).
    AddrPp(u8, bool),
    /// I2C-mode byte (open drain) and its ACK clock.
    Wr(u8),
    /// SDR byte (push-pull) with the T bit = odd parity.
    WrSdr(u8),
    /// SDR byte with the T bit inverted (defect).
    WrSdrBadT(u8),
    /// PEC byte over the frame so far.
    WrPec,
    WrPecBad,
    /// I2C read byte; the flag = acknowledge it.
    RdI2c(bool),
    /// SDR read byte; the flag = end the open read after this byte (the controller pulls SDA low in the T window).
    RdSdr(bool),
    /// Hold SDA low for one extra clock after a byte (used for the IBI ACK: the controller acknowledges the target's address).
    IbiAck(bool),
    /// SCL held low for this long (the timed reset of the targets).
    HoldLow(Ps),
    /// Wait for a target-initiated START (SDA pulled low while idle) up to this long, then clock the address and ACK.
    IbiListen(Ps),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Res {
    /// ACK of an address / I2C byte
    Ack(bool),
    /// a read byte and the sampled T bit (SDR) or the ACK we gave (I2C)
    Byte(u8, bool),
    /// an IBI was seen: the address byte (7 bit address + R) the target sent
    IbiAddr(u8),
    /// the external input pins at a probe
    Probe(u64),
    /// nothing happened (an IBI listen that timed out)
    None,
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Scl(bool),
    Sda(Drv),
    /// sample the bus SDA into the byte shift register
    Bit,
    /// finish the current byte: push the result
    Done(DoneKind),
    Probe,
    Stim(u64),
}

#[derive(Clone, Copy, Debug)]
enum DoneKind {
    Ack,
    ByteSdr,
    ByteI2c(bool),
    IbiAddr,
}

pub struct Ctl {
    pub tm: Timing,
    /// wake grid (ps): the quantum of every scheduled time
    pub q: Ps,
    ops: VecDeque<Op>,
    acts: VecDeque<(Ps, Act)>,
    cursor: Ps,
    in_frame: bool,
    frame: Vec<u8>,
    sh: u16,
    nbits: u8,
    pub res: Vec<(usize, Res)>,
    opn: usize,
    /// current drive
    pub scl: bool,
    pub sda: Drv,
    started: bool,
    listen_until: Option<Ps>,
    pub done: bool,
    ext: u64,
    /// the external stimulus pins
    pub stim: u64,
}

impl Ctl {
    pub fn new(tm: Timing, q: Ps) -> Ctl {
        Ctl {
            tm,
            q,
            ops: VecDeque::new(),
            acts: VecDeque::new(),
            cursor: 0,
            in_frame: false,
            frame: Vec::new(),
            sh: 0,
            nbits: 0,
            res: Vec::new(),
            opn: 0,
            scl: true,
            sda: Drv::Z,
            started: false,
            listen_until: None,
            done: false,
            ext: 0,
            stim: 0,
        }
    }

    /// The external input pins sampled by `Op::Probe` (set before each `eval`).
    pub fn set_ext(&mut self, v: u64) {
        self.ext = v;
    }

    pub fn push(&mut self, op: Op) {
        self.ops.push_back(op);
        self.done = false;
    }
    pub fn extend(&mut self, ops: impl IntoIterator<Item = Op>) {
        for o in ops {
            self.push(o);
        }
    }
    pub fn pending(&self) -> usize {
        self.ops.len() + self.acts.len() + usize::from(self.listen_until.is_some())
    }
    /// The PEC the controller would append now (CRC-8 over the message bytes of this frame).
    pub fn frame_pec(&self) -> u8 {
        crc8(&self.frame)
    }
    pub fn frame_bytes(&self) -> &[u8] {
        &self.frame
    }
    /// Results as a flat list of the last `n` entries (Ack / Byte) in op order.
    pub fn results(&self) -> Vec<&Res> {
        self.res.iter().map(|r| &r.1).collect()
    }

    /// Whether the foreign shell should run its fine wake clock now (an action is due within 3 us).
    pub fn fast(&self, t: Ps) -> bool {
        !self.acts.is_empty() || self.listen_until.is_some() || (!self.ops.is_empty() && self.cursor <= t + 3_000_000)
    }

    fn at(&mut self, dt: Ps, a: Act) {
        let t = self.cursor + dt;
        // keep the queue ordered by time (stable for equal times)
        let i = self.acts.partition_point(|e| e.0 <= t);
        self.acts.insert(i, (t, a));
    }

    fn clock(&mut self, lo: Ps, hi: Ps, dly: Ps, drv: Option<Drv>, sample: bool, extra_low_at: Option<(Ps, Drv)>) {
        if let Some(d) = drv {
            self.at(dly, Act::Sda(d));
        }
        if let Some((dt, d)) = extra_low_at {
            self.at(lo + dt, Act::Sda(d));
        }
        self.at(lo, Act::Scl(true));
        if sample {
            self.at(lo + hi - self.q, Act::Bit);
        }
        self.at(lo + hi, Act::Scl(false));
        self.cursor += lo + hi;
    }

    fn plan(&mut self, t: Ps) -> bool {
        let Some(op) = self.ops.pop_front() else { return false };
        let tm = self.tm;
        if !self.started {
            // the bus idles for 2 us before the first operation (the monitor needs its first sample, and tBUF)
            self.started = true;
            self.cursor = self.cursor.max(t) + 2_000_000;
        }
        self.opn += 1;
        match op {
            Op::Idle(d) => {
                self.cursor = self.cursor.max(t) + d;
            }
            Op::Until(at) => {
                self.cursor = self.cursor.max(t).max(at);
            }
            Op::Probe => {
                self.cursor = self.cursor.max(t);
                self.at(0, Act::Probe);
            }
            Op::Stim(v) => {
                self.cursor = self.cursor.max(t);
                self.at(0, Act::Stim(v));
            }
            Op::Start => {
                self.cursor = self.cursor.max(t);
                if self.in_frame {
                    // repeated START: SDA high while SCL is low, SCL high, SDA low
                    self.at(tm.dly_od, Act::Sda(Drv::Z));
                    self.at(tm.lo_od, Act::Scl(true));
                    self.at(tm.lo_od + tm.su_sta, Act::Sda(Drv::LOW));
                    self.at(tm.lo_od + tm.su_sta + tm.hd_sta, Act::Scl(false));
                    self.cursor += tm.lo_od + tm.su_sta + tm.hd_sta;
                } else {
                    self.at(0, Act::Sda(Drv::LOW));
                    self.at(tm.hd_sta, Act::Scl(false));
                    self.cursor += tm.hd_sta;
                }
                self.in_frame = true;
                self.frame.clear();
            }
            Op::Stop => {
                self.cursor = self.cursor.max(t);
                self.at(tm.dly_od, Act::Sda(Drv::LOW));
                self.at(tm.lo_od, Act::Scl(true));
                self.at(tm.lo_od + tm.su_sto, Act::Sda(Drv::Z));
                self.cursor += tm.lo_od + tm.su_sto + tm.t_buf;
                self.in_frame = false;
            }
            Op::Addr(a7, rnw) | Op::AddrPp(a7, rnw) => {
                let pp = matches!(op, Op::AddrPp(..));
                let b = a7 << 1 | u8::from(rnw);
                if !(a7 == 0x7E && !rnw) {
                    self.frame.push(b);
                }
                for i in (0..8).rev() {
                    let bit = b >> i & 1 == 1;
                    let d = if pp { Drv::pp(bit) } else { Drv::od(bit) };
                    self.clock(tm.lo_od, tm.hi_od, tm.dly_od, Some(d), false, None);
                }
                // ACK clock: released, sampled before the fall
                self.nbits = 0;
                self.sh = 0;
                self.clock(tm.lo_od, tm.hi_od, tm.dly_od, Some(Drv::Z), true, None);
                self.at(0, Act::Done(DoneKind::Ack));
            }
            Op::Wr(b) => {
                self.frame.push(b);
                for i in (0..8).rev() {
                    self.clock(tm.lo_od, tm.hi_od, tm.dly_od, Some(Drv::od(b >> i & 1 == 1)), false, None);
                }
                self.nbits = 0;
                self.sh = 0;
                self.clock(tm.lo_od, tm.hi_od, tm.dly_od, Some(Drv::Z), true, None);
                self.at(0, Act::Done(DoneKind::Ack));
            }
            Op::WrSdr(b) | Op::WrSdrBadT(b) => {
                let bad = matches!(op, Op::WrSdrBadT(_));
                self.frame.push(b);
                self.sdr_write(b, t_bit(b) ^ bad);
            }
            Op::WrPec | Op::WrPecBad => {
                let mut c = crc8(&self.frame);
                if op == Op::WrPecBad {
                    c ^= 0x21;
                }
                self.sdr_write(c, t_bit(c));
            }
            Op::RdI2c(ack) => {
                self.nbits = 0;
                self.sh = 0;
                for _ in 0..8 {
                    self.clock(tm.lo_od, tm.hi_od, tm.dly_od, Some(Drv::Z), true, None);
                }
                self.at(0, Act::Done(DoneKind::ByteI2c(ack)));
                let d = Drv::od(!ack);
                self.clock(tm.lo_od, tm.hi_od, tm.dly_od, Some(d), false, None);
            }
            Op::RdSdr(end) => {
                self.nbits = 0;
                self.sh = 0;
                for _ in 0..8 {
                    self.clock(tm.lo_pp, tm.hi_pp, tm.dly_pp, Some(Drv::Z), true, None);
                }
                if end {
                    // T window of an open read: the target releases SDA after the T bit's SCL rise (T = 1); the controller ends the read with a
                    // repeated START inside the T clock (SDA falls while SCL is high, tSU:STA after the rise)
                    self.at(tm.dly_pp, Act::Sda(Drv::Z));
                    self.at(tm.lo_pp, Act::Scl(true));
                    self.at(tm.lo_pp + tm.su_sta - self.q, Act::Bit);
                    self.at(tm.lo_pp + tm.su_sta, Act::Sda(Drv::LOW));
                    let hi = tm.hi_pp.max(tm.su_sta + tm.hd_sta);
                    self.at(tm.lo_pp + hi, Act::Scl(false));
                    self.cursor += tm.lo_pp + hi;
                    self.at(0, Act::Done(DoneKind::ByteSdr));
                    self.frame.clear();
                } else {
                    self.clock(tm.lo_pp, tm.hi_pp, tm.dly_pp, Some(Drv::Z), true, None);
                    self.at(0, Act::Done(DoneKind::ByteSdr));
                }
            }
            Op::IbiAck(ack) => {
                // clock 9 of the target's IBI address: the controller drives the ACK (low) or releases (NACK)
                self.clock(tm.lo_od, tm.hi_od, tm.dly_od, Some(Drv::od(!ack)), false, None);
            }
            Op::HoldLow(d) => {
                self.cursor = self.cursor.max(t) + d;
            }
            Op::IbiListen(d) => {
                self.cursor = self.cursor.max(t);
                self.listen_until = Some(t + d);
            }
        }
        true
    }

    fn sdr_write(&mut self, b: u8, tbit: bool) {
        let tm = self.tm;
        for i in (0..8).rev() {
            self.clock(tm.lo_pp, tm.hi_pp, tm.dly_pp, Some(Drv::pp(b >> i & 1 == 1)), false, None);
        }
        self.clock(tm.lo_pp, tm.hi_pp, tm.dly_pp, Some(Drv::pp(tbit)), false, None);
    }

    /// The evaluation: the resolved bus at time `t`; returns (SCL level, SDA drive).
    pub fn eval(&mut self, t: Ps, p: Pins) -> (bool, Drv) {
        // an IBI listen: a target pulled SDA low while SCL is high and nothing is scheduled
        if let Some(until) = self.listen_until {
            if self.acts.is_empty() && p.scl && !p.sda && !self.in_frame {
                // START by the target: clock the address (8 bits, OD) and let the ACK op follow
                self.listen_until = None;
                self.cursor = t;
                self.in_frame = true;
                self.at(self.tm.hd_sta, Act::Scl(false));
                self.cursor += self.tm.hd_sta;
                self.nbits = 0;
                self.sh = 0;
                for _ in 0..8 {
                    self.clock(self.tm.lo_od, self.tm.hi_od, self.tm.dly_od, Some(Drv::Z), true, None);
                }
                self.at(0, Act::Done(DoneKind::IbiAddr));
            } else if t >= until {
                self.listen_until = None;
                self.res.push((self.opn, Res::None));
                self.cursor = t;
            }
        }
        loop {
            while let Some(&(at, a)) = self.acts.front() {
                if at > t {
                    break;
                }
                self.acts.pop_front();
                match a {
                    Act::Scl(v) => self.scl = v,
                    Act::Sda(d) => self.sda = d,
                    Act::Bit => {
                        self.sh = self.sh << 1 | u16::from(p.sda);
                        self.nbits += 1;
                    }
                    Act::Probe => self.res.push((self.opn, Res::Probe(self.ext))),
                    Act::Stim(v) => self.stim = v,
                    Act::Done(k) => match k {
                        DoneKind::Ack => self.res.push((self.opn, Res::Ack(self.sh & 1 == 0))),
                        DoneKind::ByteSdr => {
                            // 8 data bits then the T bit, sampled last
                            self.res.push((self.opn, Res::Byte((self.sh >> 1) as u8, self.sh & 1 == 1)));
                        }
                        DoneKind::ByteI2c(ack) => self.res.push((self.opn, Res::Byte(self.sh as u8, ack))),
                        DoneKind::IbiAddr => {
                            self.res.push((self.opn, Res::IbiAddr(self.sh as u8)));
                        }
                    },
                }
            }
            if self.acts.is_empty() && self.listen_until.is_none() && self.cursor <= t + self.q {
                if self.plan(t) {
                    continue;
                }
                self.done = self.ops.is_empty();
            }
            break;
        }
        (self.scl, self.sda)
    }
}
