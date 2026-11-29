// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol layer models (USB 3.2 ch. 8): a host controller and a device with the default control pipe and a bulk loopback function (endpoint 1 OUT -> endpoint 1 IN,
//! `bMaxBurst` 0). Both sit on a [`Mac`]; `tick` takes and gives one line item. The device descriptors are the minimum an SS host needs for enumeration (no BOS: the host
//! model does not ask for one; a request for it is answered with a protocol STALL).

use crate::hdr::*;
use crate::mac::*;
use std::collections::VecDeque;

pub const MPS0: usize = 512;
pub const MPS_BULK: usize = 1024;

/// Device descriptor (9.6.1): bcdUSB 3.00, vendor class, bMaxPacketSize0 = 2^9, VID 1234h, PID 5678h.
pub fn device_descriptor() -> Vec<u8> {
    vec![18, 1, 0x00, 0x03, 0xff, 0xff, 0xff, 9, 0x34, 0x12, 0x78, 0x56, 0x00, 0x01, 0, 0, 0, 1]
}

/// Configuration descriptor set: configuration, interface, bulk OUT 1 + SuperSpeed companion, bulk IN 1 + companion.
pub fn config_descriptor() -> Vec<u8> {
    let mut v = vec![9, 2, 44, 0, 1, 1, 0, 0xc0, 0x32];
    v.extend_from_slice(&[9, 4, 0, 0, 2, 0xff, 0, 0, 0]);
    v.extend_from_slice(&[7, 5, 0x01, 2, 0x00, 0x04, 0]);
    v.extend_from_slice(&[6, 0x30, 0, 0, 0, 0]);
    v.extend_from_slice(&[7, 5, 0x81, 2, 0x00, 0x04, 0]);
    v.extend_from_slice(&[6, 0x30, 0, 0, 0, 0]);
    v
}

fn ack(addr: u8, ep: u8, dir_in: bool, seq: u8, nump: u8) -> Pkt {
    Pkt::Tp(Tp { sub: SUB_ACK, addr, ep, dir_in, seq, nump, ..Default::default() })
}

/// Device-side counters.
#[derive(Clone, Debug, Default)]
pub struct DevStats {
    pub setups: u32,
    pub out_packets: u32,
    pub in_packets: u32,
    pub nrdy: u32,
    pub erdy: u32,
    pub retries_requested: u32,
    pub address: u8,
    pub configured: bool,
    /// Device notification TPs sent.
    pub notifications: u32,
    /// FUNCTION_SUSPEND with function remote wake enabled has been set.
    pub func_wake_enabled: bool,
    /// U1_ENABLE / U2_ENABLE set by the host (9.4.9): the device may initiate that entry. Cleared by ClearFeature and by a reset.
    pub ux_enabled: [bool; 2],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Idle,
    DataIn,
    DataOut,
    Status,
}

pub struct Device {
    pub mac: Mac,
    pub addr: u8,
    pub stats: DevStats,
    stage: Stage,
    setup: [u8; 8],
    ctl_data: Vec<u8>,
    ctl_off: usize,
    pending_addr: Option<u8>,
    u0_seen: u32,
    // bulk
    cfg: u8,
    fifo: VecDeque<(u64, Vec<u8>)>,
    out_expect: u8,
    in_next: u8,
    inflight: Option<(u8, Vec<u8>)>,
    out_nrdy: bool,
    in_nrdy: bool,
    /// Capacity of the loopback fifo in packets.
    pub fifo_cap: usize,
    /// Ticks between an OUT packet being accepted and its echo being available on the IN endpoint (flow control tests).
    pub echo_delay: u64,
    /// Optional device-initiated low power entry after this many idle ticks.
    pub auto_ux: Option<(u64, Ux)>,
    /// Remote wakeup: this many ticks after the link entered U3 the device wakes it (LFPS) and sends a FUNCTION_WAKE notification (needs function remote wake enabled).
    pub remote_wake: Option<u64>,
    wake_sent: bool,
    hot_seen: u32,
    warm_seen: u32,
    cap_due: bool,
}

impl Device {
    pub fn new(cfg: Timing) -> Device {
        Device {
            mac: Mac::new(Role::Up, cfg),
            addr: 0,
            stats: DevStats::default(),
            stage: Stage::Idle,
            setup: [0; 8],
            ctl_data: Vec::new(),
            ctl_off: 0,
            pending_addr: None,
            u0_seen: 0,
            cfg: 0,
            fifo: VecDeque::new(),
            out_expect: 0,
            in_next: 0,
            inflight: None,
            out_nrdy: false,
            in_nrdy: false,
            fifo_cap: 4,
            echo_delay: 0,
            auto_ux: None,
            remote_wake: None,
            wake_sent: false,
            hot_seen: 0,
            warm_seen: 0,
            cap_due: false,
        }
    }

    pub fn tick(&mut self, rx: Item, far: bool) -> Item {
        let out = self.mac.tick(rx, far);
        if self.mac.stats.u0_entries != self.u0_seen {
            self.u0_seen = self.mac.stats.u0_entries;
            if self.u0_seen == 1 || self.cap_due {
                self.cap_due = false;
                self.mac.send(Pkt::Lmp(Lmp::port_cap_gen(2, 0, self.mac.cfg.gen2)), None);
            }
        }
        while let Some(p) = self.mac.poll_rx() {
            self.handle(p);
        }
        if self.in_nrdy || self.out_nrdy {
            self.try_erdy();
        }
        if self.mac.stats.hot_resets != self.hot_seen || self.mac.stats.warm_resets != self.warm_seen {
            // a Hot Reset resets the device: default state, address 0, unconfigured, endpoint state cleared, remote wake disabled (7.4.2; port configuration is kept);
            // a Warm Reset also resets the port configuration (the Port Capability / Configuration exchange happens again)
            self.hot_seen = self.mac.stats.hot_resets;
            if self.mac.stats.warm_resets != self.warm_seen {
                self.warm_seen = self.mac.stats.warm_resets;
                self.cap_due = true;
            }
            self.addr = 0;
            self.stats.address = 0;
            self.stats.configured = false;
            self.stats.func_wake_enabled = false;
            self.stats.ux_enabled = [false; 2];
            self.stage = Stage::Idle;
            self.pending_addr = None;
            self.cfg = 0;
            self.fifo.clear();
            self.out_expect = 0;
            self.in_next = 0;
            self.inflight = None;
            self.out_nrdy = false;
            self.in_nrdy = false;
            self.wake_sent = false;
        }
        if let Some((idle, ux)) = self.auto_ux {
            if self.mac.in_u0() && self.mac.idle_for() > idle && self.mac.quiescent() && (ux == Ux::U3 || self.stats.ux_enabled[usize::from(ux == Ux::U2)]) {
                self.mac.request_ux(ux);
            }
        }
        if let Some(delay) = self.remote_wake {
            // a suspended function with remote wakeup enabled: wake the link (the queued packet makes the MAC start the LFPS wakeup), then say which function (9.2.5.4, 8.5.6.1)
            if self.mac.st == L::U3 && self.stats.func_wake_enabled && !self.wake_sent && self.mac.state_age() >= delay {
                self.wake_sent = true;
                self.stats.notifications += 1;
                self.send(Pkt::Tp(Tp { sub: SUB_DEVNOTIF, addr: self.addr, ntype: NOTIF_FUNCTION_WAKE, dnp: 0, ..Default::default() }));
            }
            if self.wake_sent && self.mac.in_u0() && self.mac.tx_backlog() == 0 && self.mac.state_age() > 100 {
                self.wake_sent = false;
                self.remote_wake = None;
            }
        }
        out
    }

    fn send(&mut self, p: Pkt) {
        self.mac.send(p, None);
    }

    fn handle(&mut self, p: RxPkt) {
        match p.pkt {
            Pkt::Lmp(l) => {
                if l.sub == LMP_PORT_CFG {
                    self.send(Pkt::Lmp(Lmp::port_cfg_resp(true)));
                }
            }
            Pkt::Tp(t) => {
                if t.addr != self.addr {
                    return;
                }
                match t.sub {
                    SUB_ACK if t.ep == 0 => self.ctl_in_request(t),
                    SUB_ACK if t.ep == 1 && t.dir_in => self.bulk_in_request(t),
                    SUB_STATUS if t.ep == 0 => self.status(),
                    SUB_PING => self.send(Pkt::Tp(Tp { sub: SUB_PINGRESP, addr: self.addr, ep: t.ep, dir_in: t.dir_in, ..Default::default() })),
                    _ => {}
                }
            }
            Pkt::Dp(d) => {
                if d.addr != self.addr {
                    return;
                }
                let (data, bad) = p.dpp.unwrap_or((Vec::new(), true));
                if d.ep == 0 {
                    if d.setup {
                        self.on_setup(d, data, bad);
                    } else if self.stage == Stage::DataOut {
                        if bad {
                            self.send(ack_retry(self.addr, 0, d.seq));
                        } else {
                            self.ctl_data.extend_from_slice(&data);
                            self.send(ack(self.addr, 0, false, d.seq.wrapping_add(1) & 31, 1));
                        }
                    }
                } else if d.ep == 1 && !d.dir_in {
                    self.bulk_out(d, data, bad);
                }
            }
            Pkt::Itp { .. } => {}
        }
    }

    fn on_setup(&mut self, d: Dph, data: Vec<u8>, bad: bool) {
        if bad || d.seq != 0 || d.len != 8 || data.len() != 8 {
            // 8.11.4: payload error -> ACK with sequence number 0, rty, NumP 1
            let mut t = ack(self.addr, 0, false, 0, 1);
            if let Pkt::Tp(x) = &mut t {
                x.rty = true;
            }
            self.send(t);
            return;
        }
        self.stats.setups += 1;
        self.setup.copy_from_slice(&data);
        let (rt, req, wval, wlen) = (data[0], data[1], u16::from_le_bytes([data[2], data[3]]), u16::from_le_bytes([data[6], data[7]]));
        self.ctl_data.clear();
        self.ctl_off = 0;
        self.out_ep_reset(req == 9);
        let mut ok = true;
        match (rt, req) {
            (0x80, 6) => {
                let d = match (wval >> 8) as u8 {
                    1 => Some(device_descriptor()),
                    2 => Some(config_descriptor()),
                    _ => None,
                };
                match d {
                    Some(mut v) => {
                        v.truncate(wlen as usize);
                        self.ctl_data = v;
                    }
                    None => ok = false,
                }
            }
            (0x00, 5) => self.pending_addr = Some((wval & 0x7f) as u8),
            (0x00, 9) => {
                self.cfg = wval as u8;
                self.stats.configured = wval != 0;
                self.out_expect = 0;
                self.in_next = 0;
                self.inflight = None;
                self.fifo.clear();
            }
            (0x00, 0x31) | (0x00, 0x30) => {}
            // SET_FEATURE(U1_ENABLE / U2_ENABLE / LTM_ENABLE), device recipient (9.4.9): accepted (U1 / U2 enable lets the device initiate the entry)
            (0x00, 3) if matches!(wval, 48..=50) => {
                if wval != 50 {
                    self.stats.ux_enabled[usize::from(wval == 49)] = true;
                }
            }
            (0x00, 1) if matches!(wval, 48 | 49) => self.stats.ux_enabled[usize::from(wval == 49)] = false,
            // SET_FEATURE(FUNCTION_SUSPEND): wIndex bit 8 = function suspend, bit 9 = function remote wake enable (9.2.5.4, Table 9-7)
            (0x01, 3) if wval == 0 => {
                let idx = u16::from_le_bytes([data[4], data[5]]);
                self.stats.func_wake_enabled = idx & 0x200 != 0;
            }
            _ => ok = false,
        }
        if !ok {
            self.stage = Stage::Idle;
            self.send(Pkt::Tp(Tp { sub: SUB_STALL, addr: self.addr, ep: 0, ..Default::default() }));
            return;
        }
        self.stage = if wlen == 0 {
            Stage::Status
        } else if rt & 0x80 != 0 {
            Stage::DataIn
        } else {
            Stage::DataOut
        };
        self.send(ack(self.addr, 0, false, 1, 1));
    }

    fn out_ep_reset(&mut self, _cfg: bool) {}

    fn ctl_in_request(&mut self, t: Tp) {
        if t.nump == 0 {
            return;
        }
        if self.stage != Stage::DataIn {
            if self.stage == Stage::Idle {
                self.send(Pkt::Tp(Tp { sub: SUB_STALL, addr: self.addr, ep: 0, ..Default::default() }));
            }
            return;
        }
        let per = (t.seq as usize) * MPS0;
        let off = per.min(self.ctl_data.len());
        let end = (off + MPS0).min(self.ctl_data.len());
        let chunk = self.ctl_data[off..end].to_vec();
        let d = Dph { addr: self.addr, seq: t.seq, ep: 0, dir_in: false, len: chunk.len() as u16, ..Default::default() };
        self.mac.send(Pkt::Dp(d), Some(chunk));
    }

    fn status(&mut self) {
        if self.stage == Stage::Idle {
            self.send(Pkt::Tp(Tp { sub: SUB_STALL, addr: self.addr, ep: 0, ..Default::default() }));
            return;
        }
        self.stage = Stage::Idle;
        let a = self.addr;
        self.send(ack(a, 0, false, 1, 0));
        if let Some(n) = self.pending_addr.take() {
            self.addr = n;
            self.stats.address = n;
        }
    }

    fn bulk_out(&mut self, d: Dph, data: Vec<u8>, bad: bool) {
        if self.cfg == 0 {
            return;
        }
        if bad {
            self.stats.retries_requested += 1;
            self.send(ack_retry(self.addr, 1, self.out_expect));
            return;
        }
        if d.seq != self.out_expect {
            return;
        }
        if self.fifo.len() >= self.fifo_cap {
            self.out_nrdy = true;
            self.stats.nrdy += 1;
            self.send(Pkt::Tp(Tp { sub: SUB_NRDY, addr: self.addr, ep: 1, dir_in: false, ..Default::default() }));
            return;
        }
        self.stats.out_packets += 1;
        self.fifo.push_back((self.mac.now + self.echo_delay, data));
        self.out_expect = (self.out_expect + 1) & 31;
        let nump = if self.fifo.len() < self.fifo_cap { 1 } else { 0 };
        if nump == 0 {
            self.out_nrdy = true;
        }
        self.send(ack(self.addr, 1, false, self.out_expect, nump));
        self.try_erdy();
    }

    fn bulk_in_request(&mut self, t: Tp) {
        if self.cfg == 0 {
            return;
        }
        if t.rty {
            // retry request (8.12.1.2): resend the data packet with that sequence number
            if let Some((s, data)) = self.inflight.clone() {
                if s == t.seq {
                    self.stats.retries_requested += 1;
                    let d = Dph { addr: self.addr, seq: s, ep: 1, dir_in: true, len: data.len() as u16, ..Default::default() };
                    self.mac.send(Pkt::Dp(d), Some(data));
                }
            }
            return;
        }
        // the sequence number in the ACK TP is the next packet the host wants (it acknowledges every earlier one)
        if let Some((s, _)) = &self.inflight {
            if t.seq == (*s + 1) & 31 {
                self.inflight = None;
            }
        }
        if t.nump == 0 || t.seq != self.in_next || self.inflight.is_some() {
            return;
        }
        if self.fifo.front().is_some_and(|f| f.0 <= self.mac.now) {
            let data = self.fifo.pop_front().unwrap().1;
            self.stats.in_packets += 1;
            let d = Dph { addr: self.addr, seq: t.seq, ep: 1, dir_in: true, len: data.len() as u16, ..Default::default() };
            self.inflight = Some((t.seq, data.clone()));
            self.in_next = (t.seq + 1) & 31;
            self.mac.send(Pkt::Dp(d), Some(data));
            self.try_erdy();
        } else {
            self.in_nrdy = true;
            self.stats.nrdy += 1;
            self.send(Pkt::Tp(Tp { sub: SUB_NRDY, addr: self.addr, ep: 1, dir_in: true, ..Default::default() }));
        }
    }

    /// Send ERDY for an endpoint that was flow controlled and can now proceed.
    fn try_erdy(&mut self) {
        if self.in_nrdy && self.fifo.front().is_some_and(|f| f.0 <= self.mac.now) {
            self.in_nrdy = false;
            self.stats.erdy += 1;
            self.send(Pkt::Tp(Tp { sub: SUB_ERDY, addr: self.addr, ep: 1, dir_in: true, nump: 1, ..Default::default() }));
        }
        if self.out_nrdy && self.fifo.len() < self.fifo_cap {
            self.out_nrdy = false;
            self.stats.erdy += 1;
            self.send(Pkt::Tp(Tp { sub: SUB_ERDY, addr: self.addr, ep: 1, dir_in: false, nump: 1, ..Default::default() }));
        }
    }
}

fn ack_retry(addr: u8, ep: u8, seq: u8) -> Pkt {
    Pkt::Tp(Tp { sub: SUB_ACK, addr, ep, dir_in: false, seq, nump: 1, rty: true, ..Default::default() })
}

// ----------------------------------------------------------------------------------------------------------------------------------

/// A step of the host program.
#[derive(Clone, Debug)]
pub enum Job {
    /// A control transfer: 8-byte setup packet and, for an OUT data stage, the data.
    Control { setup: [u8; 8], out: Vec<u8> },
    /// Bulk OUT of this data (split into 1024-byte packets, a zero-length packet when the length is a multiple of 1024).
    BulkOut(Vec<u8>),
    /// Bulk IN until a short packet; the data must equal `expect`.
    BulkIn { expect: Vec<u8> },
    /// Direct the link to a low power state and wait until it is there.
    GoUx(Ux),
    /// Idle for this many ticks.
    Delay(u64),
    /// Wait until the link is in this state (entered at the device's request, for example).
    WaitLink(L),
    /// Wait until the link is in U0 and idle again (the device woke it).
    WaitU0,
    /// Wait for a device notification of this type.
    WaitNotification(u8),
    /// Direct a Hot Reset and wait until the link is back in U0; the host forgets the device address and the endpoint sequence numbers.
    HotReset,
    /// Direct a Warm Reset (LFPS for tReset, then the whole link bring-up again, the port configuration exchange included) and wait until the link is in U0.
    WarmReset,
    /// Bulk IN as `BulkIn`, but when the device answers NRDY the host abandons the transfer and issues a Hot Reset (as `Job::HotReset`).
    BulkInHotReset { expect: Vec<u8> },
    /// Bulk IN as `BulkIn`, but when the device answers NRDY the host puts the link into this low power state and waits for the device's ERDY (which wakes the link).
    BulkInUx { expect: Vec<u8>, ux: Ux },
}

#[derive(Clone, Debug, Default)]
pub struct HostStats {
    pub controls: u32,
    pub bulk_out_bytes: u64,
    pub bulk_in_bytes: u64,
    pub nrdy: u32,
    pub erdy: u32,
    pub itps: u32,
    pub retries: u32,
    pub mismatches: u32,
    pub done: bool,
    pub failed: Option<String>,
    pub got_descriptor: Vec<u8>,
    /// Device notifications received: (type, payload).
    pub notifications: Vec<(u8, u16)>,
    pub hot_resets: u32,
    pub warm_resets: u32,
}

#[derive(Clone, Debug)]
enum Cur {
    Ctl { setup: [u8; 8], out: Vec<u8>, st: CtlSt, rx: Vec<u8>, seq: u8 },
    Out { data: Vec<u8>, off: usize, seq: u8, inflight: bool, waiting_erdy: bool, sent_off: usize },
    In { expect: Vec<u8>, got: Vec<u8>, seq: u8, requested: bool, waiting_erdy: bool, done: bool, ux_nrdy: Option<Ux>, reset_nrdy: bool },
    Ux(Ux),
    Delay(u64),
    HotReset(u32),
    WarmReset(u32),
    WaitLink(L),
    WaitU0,
    WaitNotification(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CtlSt {
    SetupAck,
    Data,
    Status,
}

pub struct Host {
    pub mac: Mac,
    pub addr: u8,
    pub jobs: VecDeque<Job>,
    pub stats: HostStats,
    cur: Option<Cur>,
    cur_since: u64,
    u0_seen: u32,
    itp_next: u64,
    bus_interval: u32,
    peer_cap: bool,
    warm_seen: u32,
    cap_due: bool,
    bulk_out_seq: u8,
    bulk_in_seq: u8,
    pub send_itps: bool,
    /// Host defect for fault runs: answer an NRDY of a bulk IN endpoint with another ACK TP that has the Retry bit set (rule U3-X10).
    pub fault_retry_nrdy: bool,
    /// Give up on a job after this many ticks without progress.
    pub job_timeout: u64,
}

impl Host {
    pub fn new(cfg: Timing) -> Host {
        let cfg_tick = cfg.tick_ps;
        Host {
            mac: Mac::new(Role::Down, cfg),
            addr: 0,
            jobs: VecDeque::new(),
            stats: HostStats::default(),
            cur: None,
            cur_since: 0,
            u0_seen: 0,
            itp_next: 0,
            bus_interval: 0,
            peer_cap: false,
            warm_seen: 0,
            cap_due: false,
            bulk_out_seq: 0,
            bulk_in_seq: 0,
            send_itps: true,
            fault_retry_nrdy: false,
            job_timeout: ms(30) * 2000 / cfg_tick,
        }
    }

    /// The enumeration + bulk loopback program: GET_DESCRIPTOR(device), SET_ADDRESS, GET_DESCRIPTOR(device, config), SET_CONFIGURATION, then one OUT + IN per size.
    pub fn enumerate_and_loopback(&mut self, sizes: &[usize], addr: u8, seed: u64) {
        let ctl = |rt: u8, req: u8, val: u16, idx: u16, len: u16| {
            let mut s = [rt, req, 0, 0, 0, 0, 0, 0];
            s[2..4].copy_from_slice(&val.to_le_bytes());
            s[4..6].copy_from_slice(&idx.to_le_bytes());
            s[6..8].copy_from_slice(&len.to_le_bytes());
            Job::Control { setup: s, out: Vec::new() }
        };
        self.jobs.push_back(ctl(0x80, 6, 0x0100, 0, 18));
        self.jobs.push_back(ctl(0x00, 5, addr as u16, 0, 0));
        self.jobs.push_back(ctl(0x80, 6, 0x0100, 0, 18));
        self.jobs.push_back(ctl(0x80, 6, 0x0200, 0, 9));
        self.jobs.push_back(ctl(0x80, 6, 0x0200, 0, 44));
        self.jobs.push_back(ctl(0x00, 9, 1, 0, 0));
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        for &n in sizes {
            let data: Vec<u8> = (0..n)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    (x >> 24) as u8
                })
                .collect();
            self.jobs.push_back(Job::BulkOut(data.clone()));
            self.jobs.push_back(Job::BulkIn { expect: data });
        }
    }

    pub fn tick(&mut self, rx: Item, far: bool) -> Item {
        let out = self.mac.tick(rx, far);
        let now = self.mac.now;
        if self.mac.stats.warm_resets != self.warm_seen {
            self.warm_seen = self.mac.stats.warm_resets;
            self.peer_cap = false;
            self.cap_due = true;
        }
        if self.mac.stats.u0_entries != self.u0_seen {
            self.u0_seen = self.mac.stats.u0_entries;
            if self.u0_seen == 1 || self.cap_due {
                self.cap_due = false;
                self.mac.send(Pkt::Lmp(Lmp::port_cap_gen(1, 0, self.mac.cfg.gen2)), None);
                self.itp_next = now + self.mac.cfg.ns(10_000);
            }
        }
        // ITPs: one per 125 us bus interval while in U0
        if self.send_itps && self.mac.in_u0() && now >= self.itp_next && self.mac.tx_backlog() < 3 {
            self.itp_next = now + self.mac.cfg.ns(125_000);
            self.bus_interval = (self.bus_interval + 1) & 0x3fff;
            self.stats.itps += 1;
            self.mac.send(Pkt::Itp { ts: self.bus_interval, corr: 0 }, None);
        }
        while let Some(p) = self.mac.poll_rx() {
            self.on_rx(p);
        }
        self.step(now);
        out
    }

    fn fail(&mut self, why: String) {
        if self.stats.failed.is_none() {
            self.stats.failed = Some(why);
        }
        self.stats.done = true;
    }

    fn on_rx(&mut self, p: RxPkt) {
        match p.pkt {
            Pkt::Lmp(l) => {
                if l.sub == LMP_PORT_CAP && !self.peer_cap {
                    self.peer_cap = true;
                    self.mac.send(Pkt::Lmp(Lmp::port_cfg_gen(self.mac.cfg.gen2)), None);
                }
            }
            Pkt::Tp(t) => self.on_tp(t),
            Pkt::Dp(d) => self.on_dp(d, p.dpp),
            Pkt::Itp { .. } => {}
        }
        self.cur_since = self.mac.now;
    }

    fn on_tp(&mut self, t: Tp) {
        if t.sub == SUB_DEVNOTIF {
            self.stats.notifications.push((t.ntype, t.dnp));
            return;
        }
        let addr = self.addr;
        match self.cur.as_mut() {
            Some(Cur::Ctl { st, setup, out, seq, rx }) => match (t.sub, *st) {
                (SUB_ACK, CtlSt::SetupAck) if t.ep == 0 => {
                    let wlen = u16::from_le_bytes([setup[6], setup[7]]);
                    if wlen == 0 {
                        *st = CtlSt::Status;
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_STATUS, addr, ep: 0, ..Default::default() }), None);
                    } else if setup[0] & 0x80 != 0 {
                        *st = CtlSt::Data;
                        *seq = 0;
                        rx.clear();
                        self.mac.send(ack(addr, 0, false, 0, 1), None);
                    } else {
                        *st = CtlSt::Data;
                        *seq = 0;
                        let n = out.len().min(MPS0);
                        let d = Dph { addr, seq: 0, ep: 0, len: n as u16, ..Default::default() };
                        self.mac.send(Pkt::Dp(d), Some(out[..n].to_vec()));
                    }
                }
                (SUB_ACK, CtlSt::Data) if t.ep == 0 => {
                    // OUT data stage: ACK of a data packet
                    let sent = (t.seq as usize) * MPS0;
                    if sent >= out.len() {
                        *st = CtlSt::Status;
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_STATUS, addr, ep: 0, ..Default::default() }), None);
                    } else {
                        let n = (out.len() - sent).min(MPS0);
                        let d = Dph { addr, seq: t.seq, ep: 0, len: n as u16, ..Default::default() };
                        self.mac.send(Pkt::Dp(d), Some(out[sent..sent + n].to_vec()));
                    }
                }
                (SUB_ACK, CtlSt::Status) => {
                    let (s, req) = (*setup, setup[1]);
                    let rxd = std::mem::take(rx);
                    if s[0] == 0x80 && req == 6 {
                        self.stats.got_descriptor = rxd;
                    }
                    if s[0] == 0x00 && req == 5 {
                        self.addr = u16::from_le_bytes([s[2], s[3]]) as u8;
                    }
                    self.stats.controls += 1;
                    self.cur = None;
                }
                (SUB_STALL, _) => {
                    self.fail("control STALL".into());
                }
                _ => {}
            },
            Some(Cur::Out { waiting_erdy, inflight, off, sent_off, .. }) => match t.sub {
                SUB_ACK if t.ep == 1 && !t.dir_in => {
                    if t.rty {
                        // the device asks for the packet again (a payload error): send it again from the start of the packet (8.12.1.3)
                        self.stats.retries += 1;
                        *off = *sent_off;
                    }
                    *inflight = false;
                    self.bulk_out_seq = t.seq;
                    if t.nump == 0 {
                        *waiting_erdy = true;
                    }
                }
                SUB_NRDY if t.ep == 1 && !t.dir_in => {
                    self.stats.nrdy += 1;
                    *waiting_erdy = true;
                    *inflight = false;
                    // the packet was not accepted: it is sent again after the ERDY
                    *off = *sent_off;
                }
                SUB_ERDY if t.ep == 1 && !t.dir_in => {
                    self.stats.erdy += 1;
                    *waiting_erdy = false;
                }
                _ => {}
            },
            Some(Cur::In { waiting_erdy, requested, ux_nrdy, reset_nrdy, seq, .. }) => match t.sub {
                SUB_NRDY if t.ep == 1 && t.dir_in => {
                    self.stats.nrdy += 1;
                    *waiting_erdy = true;
                    *requested = false;
                    if self.fault_retry_nrdy {
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: 1, dir_in: true, seq: *seq, nump: 1, rty: true, ..Default::default() }), None);
                    }
                    if let Some(u) = ux_nrdy.take() {
                        self.mac.request_ux(u);
                    }
                    if *reset_nrdy {
                        // abandon the transfer and reset the device
                        self.cur = Some(Cur::HotReset(self.mac.stats.hot_resets));
                        self.mac.request_recovery(true);
                    }
                }
                SUB_ERDY if t.ep == 1 && t.dir_in => {
                    self.stats.erdy += 1;
                    *waiting_erdy = false;
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn on_dp(&mut self, d: Dph, dpp: Option<(Vec<u8>, bool)>) {
        let (data, bad) = dpp.unwrap_or((Vec::new(), true));
        let addr = self.addr;
        match self.cur.as_mut() {
            Some(Cur::Ctl { st: CtlSt::Data, rx, seq, setup, .. }) if d.ep == 0 => {
                if bad || d.seq != *seq {
                    // retry: ACK with rty and the sequence number of the packet to resend
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: 0, seq: d.seq, nump: 1, rty: true, ..Default::default() }), None);
                    self.stats.retries += 1;
                    return;
                }
                rx.extend_from_slice(&data);
                *seq = (*seq + 1) & 31;
                let wlen = u16::from_le_bytes([setup[6], setup[7]]) as usize;
                if data.len() < MPS0 || rx.len() >= wlen {
                    // short packet or everything received: ACK with NumP 0 and go to the status stage
                    self.mac.send(ack(addr, 0, false, *seq, 0), None);
                    if let Some(Cur::Ctl { st, .. }) = self.cur.as_mut() {
                        *st = CtlSt::Status;
                    }
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_STATUS, addr, ep: 0, ..Default::default() }), None);
                } else {
                    self.mac.send(ack(addr, 0, false, *seq, 1), None);
                }
            }
            Some(Cur::In { expect, got, seq, requested, done, .. }) if d.ep == 1 && d.dir_in => {
                if bad {
                    self.stats.retries += 1;
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: 1, dir_in: true, seq: d.seq, nump: 1, rty: true, ..Default::default() }), None);
                    return;
                }
                if d.seq != *seq {
                    return;
                }
                *seq = (*seq + 1) & 31;
                got.extend_from_slice(&data);
                *requested = false;
                self.stats.bulk_in_bytes += data.len() as u64;
                self.bulk_in_seq = *seq;
                if data.len() < MPS_BULK {
                    // short packet: the transfer is complete, ACK with NumP 0 (8.10.3)
                    *done = true;
                    let ok = got == expect;
                    self.mac.send(ack(addr, 1, true, *seq, 0), None);
                    if !ok {
                        self.stats.mismatches += 1;
                        self.stats.failed.get_or_insert(format!("bulk loopback mismatch: got {} bytes want {}", got.len(), expect.len()));
                        self.stats.done = true;
                    }
                    self.cur = None;
                } else {
                    // more expected: ACK the packet and request the next one
                    *requested = true;
                    self.mac.send(ack(addr, 1, true, *seq, 1), None);
                }
            }
            _ => {}
        }
    }

    fn step(&mut self, now: u64) {
        if self.stats.done {
            return;
        }
        if self.cur.is_none() {
            if !(self.mac.in_u0() || self.mac.ux_state().is_some()) || self.addr_pending_wait() {
                return;
            }
            let Some(j) = self.jobs.pop_front() else {
                if self.mac.quiescent() {
                    self.stats.done = true;
                }
                return;
            };
            self.cur_since = now;
            match j {
                Job::Control { setup, out } => {
                    let d = Dph { addr: self.addr, seq: 0, ep: 0, setup: true, len: 8, pp: true, ..Default::default() };
                    self.mac.send(Pkt::Dp(d), Some(setup.to_vec()));
                    self.cur = Some(Cur::Ctl { setup, out, st: CtlSt::SetupAck, rx: Vec::new(), seq: 0 });
                }
                Job::BulkOut(data) => {
                    self.stats.bulk_out_bytes += data.len() as u64;
                    self.cur = Some(Cur::Out { data, off: 0, seq: self.bulk_out_seq, inflight: false, waiting_erdy: false, sent_off: 0 });
                }
                Job::BulkIn { expect } => {
                    self.cur = Some(Cur::In { expect, got: Vec::new(), seq: self.bulk_in_seq, requested: false, waiting_erdy: false, done: false, ux_nrdy: None, reset_nrdy: false });
                }
                Job::BulkInHotReset { expect } => {
                    self.cur = Some(Cur::In { expect, got: Vec::new(), seq: self.bulk_in_seq, requested: false, waiting_erdy: false, done: false, ux_nrdy: None, reset_nrdy: true });
                }
                Job::WarmReset => {
                    self.cur = Some(Cur::WarmReset(self.mac.stats.warm_resets));
                    self.mac.warm_reset();
                }
                Job::HotReset => {
                    self.cur = Some(Cur::HotReset(self.mac.stats.hot_resets));
                    self.mac.request_recovery(true);
                }
                Job::BulkInUx { expect, ux } => {
                    self.cur = Some(Cur::In { expect, got: Vec::new(), seq: self.bulk_in_seq, requested: false, waiting_erdy: false, done: false, ux_nrdy: Some(ux), reset_nrdy: false });
                }
                Job::WaitLink(l) => self.cur = Some(Cur::WaitLink(l)),
                Job::WaitU0 => self.cur = Some(Cur::WaitU0),
                Job::WaitNotification(n) => self.cur = Some(Cur::WaitNotification(n)),
                Job::GoUx(u) => {
                    self.mac.request_ux(u);
                    self.cur = Some(Cur::Ux(u));
                }
                Job::Delay(n) => self.cur = Some(Cur::Delay(now + n)),
            }
            return;
        }
        if now - self.cur_since > self.job_timeout {
            self.fail(format!("job timeout in {:?}", self.cur.as_ref().map(|c| format!("{c:?}").chars().take(60).collect::<String>())));
            return;
        }
        let addr = self.addr;
        match self.cur.as_mut().unwrap() {
            Cur::Out { data, off, seq, inflight, waiting_erdy, sent_off } => {
                if *inflight || *waiting_erdy || self.mac.tx_backlog() > 1 {
                    return;
                }
                *seq = self.bulk_out_seq;
                let zlp = !data.is_empty() && data.len() % MPS_BULK == 0;
                let total = if zlp { data.len() + 1 } else { data.len().max(1) };
                let sent_pkts_end = *off;
                if sent_pkts_end >= total {
                    self.cur = None;
                    return;
                }
                let n = if *off >= data.len() { 0 } else { (data.len() - *off).min(MPS_BULK) };
                let d = Dph { addr, seq: *seq, ep: 1, dir_in: false, len: n as u16, pp: *off + n < total, ..Default::default() };
                let payload = data[*off..*off + n].to_vec();
                // wait for the ACK before sending the next (burst size 1); the next call sees `inflight` clear and the ACK's sequence number
                *sent_off = *off;
                *off += if n == 0 { 1 } else { n };
                *inflight = true;
                self.mac.send(Pkt::Dp(d), Some(payload));
                self.cur_since = now;
            }
            Cur::In { seq, requested, waiting_erdy, .. } => {
                if *requested || *waiting_erdy || self.mac.tx_backlog() > 1 {
                    return;
                }
                *requested = true;
                let s = *seq;
                self.mac.send(ack(addr, 1, true, s, 1), None);
            }
            Cur::Ux(u) => {
                let st = match u {
                    Ux::U1 => L::U1,
                    Ux::U2 => L::U2,
                    Ux::U3 => L::U3,
                };
                if self.mac.st == st {
                    self.cur = None;
                }
            }
            Cur::Delay(t) => {
                if now >= *t {
                    self.cur = None;
                }
            }
            Cur::HotReset(n) => {
                if self.mac.stats.hot_resets > *n && self.mac.in_u0() && self.mac.quiescent() {
                    self.stats.hot_resets += 1;
                    self.addr = 0;
                    self.bulk_out_seq = 0;
                    self.bulk_in_seq = 0;
                    self.cur = None;
                }
            }
            Cur::WarmReset(n) => {
                if self.mac.stats.warm_resets > *n && self.mac.in_u0() && self.mac.quiescent() && self.peer_cap {
                    self.stats.warm_resets += 1;
                    self.addr = 0;
                    self.bulk_out_seq = 0;
                    self.bulk_in_seq = 0;
                    self.cur = None;
                }
            }
            Cur::WaitLink(l) => {
                if self.mac.st == *l {
                    self.cur = None;
                }
            }
            Cur::WaitU0 => {
                if self.mac.in_u0() && self.mac.quiescent() {
                    self.cur = None;
                }
            }
            Cur::WaitNotification(n) => {
                if self.stats.notifications.iter().any(|x| x.0 == *n) {
                    self.cur = None;
                }
            }
            Cur::Ctl { .. } => {}
        }
    }

    fn addr_pending_wait(&self) -> bool {
        // the device needs its LMP exchange done before the first control request
        !self.peer_cap
    }
}
