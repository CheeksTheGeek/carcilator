// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Model-to-model LPM: a tick-based device ([`LpmDevice`], the Rust twin of `rtl/usb2x_ref/lpm_dev.sv`), a scripted host
//! ([`LpmHostSm`]) and the loop that joins them. The host is also the stimulus of the Carcilator run (`bench.rs`), with the RTL
//! device on the pins instead of [`LpmDevice`].
//!
//! Interface of the device (defined here: "UTMI-lite" at packet level): the host side delivers a decoded packet in the first tick
//! at or after its end; the device answers in a later tick; every signal crosses the tick boundary once in each direction, so the
//! loop latency is two ticks and the host stamps a device event with `now - tick` (the tick in which the device decided it).

use crate::lpm::*;
use crate::line::{Speed, Src};
use crate::pkt::{Packet, Pid};
use crate::rev::Rev;
use crate::Ps;

/// What the device sees in one tick (the input pins of `lpm_dev.sv`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LpmIn {
    /// a packet ended in this tick
    pub pkt_v: bool,
    /// PID nibble of the packet (for the extended token: its SubPID nibble)
    pub pkt_pid: u8,
    /// PID check and CRC5 were good
    pub pkt_ok: bool,
    /// the 11-bit field of the token-shaped packet (ADDR + ENDP, or bmAttributes)
    pub pkt_field: u16,
    /// the host drives K
    pub host_k: bool,
    /// the end of resume (EOP) of the host in this tick
    pub host_eor: bool,
    /// application: wake the host / answer NYET
    pub wake_req: bool,
    pub nyet_req: bool,
}

impl LpmIn {
    pub fn from_word(w: u32) -> LpmIn {
        LpmIn {
            pkt_v: w & 1 != 0,
            pkt_pid: ((w >> 1) & 0xF) as u8,
            pkt_ok: w & 0x20 != 0,
            pkt_field: ((w >> 6) & 0x7FF) as u16,
            host_k: w & (1 << 17) != 0,
            host_eor: w & (1 << 18) != 0,
            wake_req: w & (1 << 19) != 0,
            nyet_req: w & (1 << 20) != 0,
        }
    }

    /// The 32-bit port word of the Carcilator bench (`a_out`).
    pub fn to_word(&self) -> u32 {
        u32::from(self.pkt_v)
            | (u32::from(self.pkt_pid & 0xF) << 1)
            | (u32::from(self.pkt_ok) << 5)
            | (u32::from(self.pkt_field & 0x7FF) << 6)
            | (u32::from(self.host_k) << 17)
            | (u32::from(self.host_eor) << 18)
            | (u32::from(self.wake_req) << 19)
            | (u32::from(self.nyet_req) << 20)
    }
}

/// What the device drives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LpmOut {
    /// start a handshake in this tick
    pub hs_v: bool,
    pub hs_pid: u8,
    /// the high-speed termination is off (FS J)
    pub fs_mode: bool,
    pub drive_k: bool,
    pub l1: bool,
}

impl LpmOut {
    pub fn to_word(&self) -> u32 {
        u32::from(self.hs_v) | (u32::from(self.hs_pid & 0xF) << 1) | (u32::from(self.fs_mode) << 5) | (u32::from(self.drive_k) << 6) | (u32::from(self.l1) << 7)
    }

    pub fn from_word(w: u32) -> LpmOut {
        LpmOut { hs_v: w & 1 != 0, hs_pid: ((w >> 1) & 0xF) as u8, fs_mode: w & 0x20 != 0, drive_k: w & 0x40 != 0, l1: w & 0x80 != 0 }
    }
}

/// Fault knobs of a device (the RTL has the same set behind its `fault` input).
#[derive(Clone, Copy, Debug, Default)]
pub struct LpmDevFaults {
    /// enter L1 this many ticks late (positive) or early (negative)
    pub entry_adjust: i32,
    /// remote wake although bRemoteWake was 0
    pub force_wake: bool,
    /// shorten the device K by this many ticks
    pub k_short: u32,
    /// answer ACK to an unsupported link state
    pub ack_unsupported: bool,
    /// answer this many ticks late
    pub extra_resp_ticks: u32,
    /// enter L1 although the answer was NYET
    pub enter_after_nyet: bool,
    /// answer NAK
    pub nak: bool,
}

/// The device's tick-based LPM state machine.
#[derive(Clone, Debug)]
pub struct LpmDevice {
    pub addr: u8,
    pub tick: Ps,
    pub f: LpmDevFaults,
    ext_seen: bool,
    pending: Option<(u8, u32)>,
    since_ack: Option<u64>,
    entry_ticks: u64,
    fs: bool,
    l1: bool,
    rwake: bool,
    k_left: u64,
    k_ticks: u64,
    residency_ticks: u64,
    nyet_enter: bool,
    nyet_ticks: u64,
}

impl LpmDevice {
    pub fn new(addr: u8, tick: Ps) -> LpmDevice {
        let t = |us: Ps| (us * US).div_ceil(tick);
        LpmDevice {
            addr,
            tick,
            f: LpmDevFaults::default(),
            ext_seen: false,
            pending: None,
            since_ack: None,
            entry_ticks: t(9),
            fs: false,
            l1: false,
            rwake: false,
            k_left: 0,
            k_ticks: t(60),
            residency_ticks: t(50),
            nyet_enter: false,
            nyet_ticks: 0,
        }
    }

    pub fn tick(&mut self, i: &LpmIn) -> LpmOut {
        let mut o = LpmOut::default();
        if i.pkt_v && i.pkt_ok {
            if self.ext_seen {
                self.ext_seen = false;
                if i.pkt_pid == SUBPID_LPM {
                    let ls = (i.pkt_field & 0xF) as u8;
                    let resp = if ls != LINK_L1 && !self.f.ack_unsupported {
                        Pid::Stall
                    } else if i.nyet_req {
                        Pid::Nyet
                    } else if self.f.nak {
                        Pid::Nak
                    } else {
                        Pid::Ack
                    };
                    self.pending = Some((resp.nibble(), 1 + self.f.extra_resp_ticks));
                    if resp == Pid::Ack {
                        self.rwake = i.pkt_field & 0x100 != 0;
                    }
                    if resp == Pid::Nyet && self.f.enter_after_nyet {
                        self.nyet_enter = true;
                        self.nyet_ticks = 0;
                    }
                }
            } else if i.pkt_pid == Pid::Ext.nibble() && i.pkt_field & 0x7F == u16::from(self.addr) {
                self.ext_seen = true;
            }
        }
        if let Some((p, wait)) = self.pending {
            if wait > 1 {
                self.pending = Some((p, wait - 1));
            } else {
                o.hs_v = true;
                o.hs_pid = p;
                self.pending = None;
                if p == Pid::Ack.nibble() {
                    self.since_ack = Some(0);
                }
            }
        } else if let Some(n) = self.since_ack.as_mut() {
            *n += 1;
            let at = (self.entry_ticks as i64 + i64::from(self.f.entry_adjust)).max(1) as u64;
            if *n >= at && !self.fs {
                self.fs = true;
                self.l1 = true;
            }
        } else if self.nyet_enter {
            self.nyet_ticks += 1;
            if self.nyet_ticks >= self.entry_ticks {
                self.fs = true;
                self.nyet_enter = false;
            }
        }
        if self.l1 {
            let since = self.since_ack.unwrap_or(0);
            let can = self.rwake || self.f.force_wake;
            if self.k_left == 0 && !i.host_k && i.wake_req && can && since >= self.residency_ticks {
                self.k_left = self.k_ticks.saturating_sub(u64::from(self.f.k_short)).max(1);
            }
            if i.host_eor {
                self.l1 = false;
                self.fs = false;
                self.since_ack = None;
                self.k_left = 0;
            }
        }
        if self.k_left > 0 {
            o.drive_k = true;
            self.k_left -= 1;
        }
        o.fs_mode = self.fs;
        o.l1 = self.l1;
        o
    }
}

/// A scripted host scenario.
#[derive(Clone, Debug)]
pub struct LpmScenario {
    pub rev: Rev,
    pub addr: u8,
    /// bmAttributes (see [`attr`])
    pub attr: u16,
    /// when the EXT token starts (ps)
    pub start: Ps,
    /// host-initiated resume: after the ACK (ps); K duration (ps)
    pub host_resume_after: Ps,
    pub host_k: Option<Ps>,
    /// device-initiated resume: wake request after the ACK (ps), host reflection delay after the device K starts, host K length
    pub wake_after: Option<Ps>,
    pub reflect: Ps,
    pub reflect_k: Ps,
    /// gap between the EXT token end and the extended token start (ps)
    pub ext_gap: Ps,
    pub nyet: bool,
    /// first transaction after the end of resume (ps after it)
    pub txn_after: Ps,
    /// SubPID of the extended token; ENDP of the EXT token; extra reserved attribute bits; CRC defects
    pub subpid: u8,
    pub ext_endp: u8,
    pub bad_ext_crc: bool,
    /// the first SOF after resume slips by this much off the grid (ps)
    pub sof_slip: Ps,
}

impl LpmScenario {
    pub fn standard(rev: Rev) -> LpmScenario {
        LpmScenario {
            rev,
            addr: 5,
            attr: attr(LINK_L1, 3, true),
            start: 140 * US,
            host_resume_after: 200 * US,
            host_k: Some(300 * US),
            wake_after: None,
            reflect: 20 * US,
            reflect_k: 200 * US,
            ext_gap: Speed::Hs.bits_f(100.0),
            nyet: false,
            txn_after: 15 * US,
            subpid: SUBPID_LPM,
            ext_endp: 0,
            bad_ext_crc: false,
            sof_slip: 0,
        }
    }

    /// A scenario whose every timed quantity is drawn (from `seed`) inside its limits: the seed sweep of the Carcilator run and of
    /// `tests/lpm.rs`. `wake` selects a device-initiated exit.
    pub fn random(rev: Rev, seed: u64, wake: bool) -> LpmScenario {
        let mut r = periph::Rng::new(seed);
        let mut pick = |lo: Ps, hi: Ps| lo + r.next_u64() % (hi - lo + 1);
        let enc = if wake { 6 + pick(0, 9) as u8 } else { pick(0, 15) as u8 };
        let mut sc = if wake { LpmScenario::remote_wake(rev) } else { LpmScenario::standard(rev) };
        sc.attr = attr(LINK_L1, enc, true);
        sc.start = 140 * US + pick(0, 60) * US;
        sc.ext_gap = Speed::Hs.bits_f(88.0) + pick(0, 120) * 1_000;
        sc.host_resume_after = pick(50, 400) * US;
        let room = (host_drv_resume1(rev).1 - hird_us(enc, rev)).saturating_sub(3 * US);
        sc.host_k = Some(hird_us(enc, rev) + pick(0, room.min(100 * US) / US) * US);
        sc.wake_after = if wake { Some(pick(50, 300) * US) } else { None };
        sc.reflect = pick(0, 48) * US;
        sc.reflect_k = pick(60, 900 - 48) * US;
        sc.txn_after = pick(10, 150) * US;
        sc
    }

    /// A device-initiated exit.
    pub fn remote_wake(rev: Rev) -> LpmScenario {
        LpmScenario { host_k: None, wake_after: Some(100 * US), attr: attr(LINK_L1, 6, true), ..LpmScenario::standard(rev) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Start,
    WaitAck,
    L1,
    HostK,
    WaitReflect,
    Reflect,
    Drain,
    Done,
}

/// The scripted host: one `step` per tick.
pub struct LpmHostSm {
    pub sc: LpmScenario,
    pub tick: Ps,
    pub evs: Vec<LpmEv>,
    ph: Ph,
    ext_end: Ps,
    tok_sop: Ps,
    tok_end: Ps,
    ext_done: bool,
    tok_done: bool,
    ack_end: Option<Ps>,
    dev_k_t0: Option<Ps>,
    dev_k_t1: Option<Ps>,
    fs_seen: bool,
    k_run: Option<(Ps, Ps)>,
    reflect_at: Ps,
    wake_sent: bool,
    deadline: Ps,
    sof_grid: Ps,
    /// what the host saw the device do (for the run summary)
    pub resp: Option<Pid>,
    pub dev_exit: bool,
}

fn up(t: Ps, tick: Ps) -> Ps {
    t.div_ceil(tick) * tick
}

impl LpmHostSm {
    pub fn new(sc: LpmScenario, tick: Ps) -> LpmHostSm {
        let sofb = Packet::Sof { frame: 1 }.to_bytes();
        let mut evs = Vec::new();
        for s in [0, UFRAME] {
            evs.push(LpmEv::Pkt { src: Src::Host, sop: s, end: pkt_end(s, &sofb), bytes: sofb.clone() });
        }
        LpmHostSm {
            sc,
            tick,
            evs,
            ph: Ph::Start,
            ext_end: 0,
            tok_sop: 0,
            tok_end: 0,
            ext_done: false,
            tok_done: false,
            ack_end: None,
            dev_k_t0: None,
            dev_k_t1: None,
            fs_seen: false,
            k_run: None,
            reflect_at: 0,
            wake_sent: false,
            deadline: 0,
            sof_grid: 0,
            resp: None,
            dev_exit: false,
        }
    }

    pub fn done(&self) -> bool {
        self.ph == Ph::Done
    }

    pub fn finished_events(&self) -> Vec<LpmEv> {
        let mut e = self.evs.clone();
        e.sort_by_key(|x| match x {
            LpmEv::Pkt { sop, .. } => *sop,
            LpmEv::K { t0, .. } => *t0,
            LpmEv::Hs2Fs { t } => *t,
        });
        e
    }

    /// One tick at time `now` (a multiple of the tick). `out` is what the device drove in the previous tick.
    pub fn step(&mut self, now: Ps, out: &LpmOut) -> LpmIn {
        let tk = self.tick;
        let mut inp = LpmIn::default();
        let dev_t = now.saturating_sub(tk);
        // 1. the device's outputs of the previous tick
        if out.hs_v {
            let pid = Pid::from_nibble(out.hs_pid);
            let hs = Packet::Handshake(pid).to_bytes();
            let end = pkt_end(dev_t, &hs);
            self.evs.push(LpmEv::Pkt { src: Src::Device, sop: dev_t, end, bytes: hs });
            self.resp = Some(pid);
            if pid == Pid::Ack {
                self.ack_end = Some(end);
                self.ph = Ph::L1;
            } else {
                self.deadline = now + 100 * US;
                self.ph = Ph::Drain;
            }
        }
        if out.fs_mode && !self.fs_seen {
            self.fs_seen = true;
            self.evs.push(LpmEv::Hs2Fs { t: dev_t });
        }
        if out.drive_k && self.dev_k_t0.is_none() {
            self.dev_k_t0 = Some(dev_t);
        }
        if !out.drive_k && self.dev_k_t0.is_some() && self.dev_k_t1.is_none() {
            self.dev_k_t1 = Some(dev_t);
        }
        // 2. the host's own actions
        match self.ph {
            Ph::Start if now >= self.sc.start => {
                let mut ext = ext_bytes(self.sc.addr, self.sc.ext_endp);
                if self.sc.bad_ext_crc {
                    ext[2] ^= 0x10;
                }
                self.ext_end = pkt_end(now, &ext);
                self.evs.push(LpmEv::Pkt { src: Src::Host, sop: now, end: self.ext_end, bytes: ext });
                self.tok_sop = up(self.ext_end + self.sc.ext_gap, tk);
                let tok = ext_token_bytes(self.sc.subpid, self.sc.attr);
                self.tok_end = pkt_end(self.tok_sop, &tok);
                self.evs.push(LpmEv::Pkt { src: Src::Host, sop: self.tok_sop, end: self.tok_end, bytes: tok });
                self.deadline = self.tok_end + 400 * US;
                self.ph = Ph::WaitAck;
            }
            _ => {}
        }
        if !self.ext_done && self.ph != Ph::Start && now >= self.ext_end {
            inp.pkt_v = true;
            inp.pkt_pid = Pid::Ext.nibble();
            inp.pkt_ok = !self.sc.bad_ext_crc;
            inp.pkt_field = u16::from(self.sc.addr) | (u16::from(self.sc.ext_endp) << 7);
            self.ext_done = true;
        } else if !self.tok_done && self.ph != Ph::Start && now >= self.tok_end {
            inp.pkt_v = true;
            inp.pkt_pid = self.sc.subpid;
            inp.pkt_ok = true;
            inp.pkt_field = self.sc.attr & 0x7FF;
            self.tok_done = true;
        }
        inp.nyet_req = self.sc.nyet;
        match self.ph {
            Ph::WaitAck if now > self.deadline => self.ph = Ph::Done,
            Ph::Drain if now > self.deadline => self.ph = Ph::Done,
            Ph::L1 => {
                let a = self.ack_end.unwrap_or(0);
                if let (Some(k), None) = (self.sc.host_k, self.sc.wake_after) {
                    if now >= a + self.sc.host_resume_after {
                        self.k_run = Some((now, up(now + k, tk)));
                        self.ph = Ph::HostK;
                    }
                } else if let Some(w) = self.sc.wake_after {
                    if now >= a + w && !self.wake_sent {
                        inp.wake_req = true;
                    }
                    if let Some(t0) = self.dev_k_t0 {
                        self.wake_sent = true;
                        self.reflect_at = up(t0 + self.sc.reflect, tk);
                        self.ph = Ph::WaitReflect;
                    }
                } else {
                    self.ph = Ph::Done;
                }
            }
            _ => {}
        }
        if self.ph == Ph::WaitReflect && now >= self.reflect_at {
            self.k_run = Some((now, up(now + self.sc.reflect_k, tk)));
            self.ph = Ph::Reflect;
        }
        if matches!(self.ph, Ph::HostK | Ph::Reflect) {
            let (s, e) = self.k_run.unwrap_or((now, now));
            inp.host_k = now >= s && now < e;
            if now >= e {
                inp.host_eor = true;
                self.finish_resume(s, e);
            }
        }
        inp
    }

    fn finish_resume(&mut self, s: Ps, e: Ps) {
        let eop_end = e + Speed::Ls.bits_ps(2);
        if self.ph == Ph::Reflect {
            self.dev_exit = true;
            if let Some(t0) = self.dev_k_t0 {
                // the device K ends before or after the host's: the device's own end is when it released the line
                let t1 = self.dev_k_t1.unwrap_or(e).min(e);
                self.evs.push(LpmEv::K { src: Src::Device, t0, t1, eop_end: None });
            }
        }
        self.evs.push(LpmEv::K { src: Src::Host, t0: s, t1: e, eop_end: Some(eop_end) });
        // SOFs back on the grid, then the first transaction
        let sofb = Packet::Sof { frame: 2 }.to_bytes();
        let mut g = UFRAME * 2;
        while g < eop_end + 2 * US {
            g += UFRAME;
        }
        let sop = g + self.sc.sof_slip;
        self.evs.push(LpmEv::Pkt { src: Src::Host, sop, end: pkt_end(sop, &sofb), bytes: sofb });
        let tk = Packet::token(Pid::In, self.sc.addr, 1).to_bytes();
        let t = eop_end + self.sc.txn_after;
        self.evs.push(LpmEv::Pkt { src: Src::Host, sop: t, end: pkt_end(t, &tk), bytes: tk });
        self.sof_grid = g;
        self.ph = Ph::Done;
    }
}

/// Run a scenario against a Rust device and return the event stream (sorted by time).
pub fn run_pair(sc: &LpmScenario, dev: &mut LpmDevice) -> Vec<LpmEv> {
    let tick = dev.tick;
    let mut host = LpmHostSm::new(sc.clone(), tick);
    let mut out_prev = LpmOut::default();
    let mut inp_prev = LpmIn::default();
    let mut n = 0u64;
    while !host.done() && n < 400_000 {
        let now = n * tick;
        let inp = host.step(now, &out_prev);
        out_prev = dev.tick(&inp_prev);
        inp_prev = inp;
        n += 1;
    }
    host.finished_events()
}
