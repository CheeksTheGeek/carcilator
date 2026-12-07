// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol layer models (USB 3.2 ch. 8): a host controller and a device with the default control pipe and a bulk loopback function (endpoint 1 OUT -> endpoint 1 IN,
//! `bMaxBurst` 0). Both sit on a [`Mac`]; `tick` takes and gives one line item. The device descriptors are the minimum an SS host needs for enumeration (no BOS: the host
//! model does not ask for one; a request for it is answered with a protocol STALL).

use crate::hdr::*;
use crate::mac::*;
use std::collections::{HashMap, VecDeque};

pub const MPS0: usize = 512;
pub const MPS_BULK: usize = 1024;

/// Device descriptor (9.6.1): bcdUSB 3.00, vendor class, bMaxPacketSize0 = 2^9, VID 1234h, PID 5678h.
pub fn device_descriptor() -> Vec<u8> {
    vec![18, 1, 0x00, 0x03, 0xff, 0xff, 0xff, 9, 0x34, 0x12, 0x78, 0x56, 0x00, 0x01, 0, 0, 0, 1]
}

/// Configuration descriptor set: configuration, interface, bulk OUT 1 + SuperSpeed companion, bulk IN 1 + companion.
pub fn config_descriptor() -> Vec<u8> {
    // wTotalLength (offsets 2..4) and bNumEndpoints (offset 13) are computed from the descriptors below (9.6.3, 9.6.5); patched at the end
    let mut v = vec![9, 2, 0, 0, 1, 1, 0, 0xc0, 0x32];
    v.extend_from_slice(&[9, 4, 0, 0, 0, 0xff, 0, 0, 0]);
    v.extend_from_slice(&[7, 5, 0x01, 2, 0x00, 0x04, 0]);
    v.extend_from_slice(&[6, 0x30, 0, 0, 0, 0]);
    v.extend_from_slice(&[7, 5, 0x81, 2, 0x00, 0x04, 0]);
    v.extend_from_slice(&[6, 0x30, 0, 0, 0, 0]);
    // endpoint 2 IN: bulk with streams (companion bmAttributes MaxStreams = 2, 8.12.1.4), endpoint 3 IN: isochronous, 1024 byte packets, bMaxBurst 1 (Table 9-24), 1064 bytes per interval
    v.extend_from_slice(&[7, 5, 0x82, 2, 0x00, 0x04, 0]);
    v.extend_from_slice(&[6, 0x30, 0, 2, 0, 0]);
    v.extend_from_slice(&[7, 5, 0x83, 1, 0x00, 0x04, 1]);
    v.extend_from_slice(&[6, 0x30, 1, 0, 0x28, 0x04]);
    // endpoint 4 OUT: isochronous, 1024 byte packets, bMaxBurst 1 (Table 9-24), 1064 bytes per interval
    v.extend_from_slice(&[7, 5, 0x04, 1, 0x00, 0x04, 1]);
    v.extend_from_slice(&[6, 0x30, 1, 0, 0x28, 0x04]);
    // endpoint 5 OUT: bulk with streams (companion bmAttributes MaxStreams = 2, 8.12.1.4.3)
    v.extend_from_slice(&[7, 5, 0x05, 2, 0x00, 0x04, 0]);
    v.extend_from_slice(&[6, 0x30, 0, 2, 0, 0]);
    // walk the set by bLength: the interface's bNumEndpoints counts the endpoint descriptors, wTotalLength is the sum of all lengths
    let (mut pos, mut eps) = (0usize, 0u8);
    while pos < v.len() {
        eps += u8::from(v[pos + 1] == 5);
        pos += v[pos] as usize;
    }
    v[13] = eps;
    let total = v.len() as u16;
    v[2..4].copy_from_slice(&total.to_le_bytes());
    v
}

/// Length of the configuration descriptor set (wTotalLength; a unit test checks it against `config_descriptor()`).
pub const CONFIG_LEN: u16 = 96;
/// Bulk OUT endpoint with streams (README 7.12): the host sends the Function Buffer data of stream `n` (1..=3) as `n + 1` packets, `n` of 1024 bytes and a last one of `40 + n`
/// bytes (**defined here**; the device accepts two packets per grant, so streams 2 and 3 end a burst before their last packet).
pub const EP_STREAM_OUT: u8 = 5;
/// Length of packet `p` of the data of OUT stream `sid`.
pub fn sout_len(sid: u16, p: usize) -> usize {
    if p < sid as usize { MPS_BULK } else { 40 + sid as usize }
}
/// Packets of the data of OUT stream `sid`.
pub fn sout_pkts(sid: u16) -> usize {
    sid as usize + 1
}
/// Data of packet `p` of OUT stream `sid`.
pub fn sout_data(sid: u16, p: usize) -> Vec<u8> {
    (0..sout_len(sid, p)).map(|j| (sid as usize * 37 + p * 11 + j * 3) as u8).collect()
}
/// What the device function reports for the OUT streams 1..=n (vendor request C0h 54h, 8 bytes): packets accepted and the byte sum of their data, little endian.
pub fn sout_report(n: u16) -> Vec<u8> {
    let (mut pk, mut sum) = (0u32, 0u32);
    for s in 1..=n {
        for p in 0..sout_pkts(s) {
            pk += 1;
            sum = sum.wrapping_add(sout_data(s, p).iter().map(|&b| b as u32).sum::<u32>());
        }
    }
    let mut v = pk.to_le_bytes().to_vec();
    v.extend_from_slice(&sum.to_le_bytes());
    v
}
/// Streams and isochronous endpoints of the device function.
pub const EP_STREAM: u8 = 2;
pub const EP_ISO: u8 = 3;
/// Isochronous OUT endpoint (the host sends two packets of 1024 and 40 bytes per service interval; the device never answers).
pub const EP_ISO_OUT: u8 = 4;
/// Isochronous IN packet sizes of one service interval: a full packet of 1024 bytes (MaxPacketSize) and a last packet of 40 bytes.
pub const ISO_MPS: usize = 1024;
pub const ISO_LAST: usize = 40;

/// The Function Data of stream `sid`: 16 + 8 x sid bytes (the host checks what it receives).
pub fn stream_data(sid: u16) -> Vec<u8> {
    (0..16 + 8 * sid as usize).map(|i| (sid as usize * 31 + i * 7) as u8).collect()
}

/// Packets of the Function Data of IN stream `sid` (README 7.34, defined here): streams 1..=3 are one packet (`stream_data`), the streams 4 and 5 of the burst programs are
/// `sid - 1` packets, all of MaxPacketSize (1024) bytes but the last, which has `40 + sid` bytes.
pub fn sin_pkts(sid: u16) -> u8 {
    if sid >= 4 {
        (sid - 1) as u8
    } else {
        1
    }
}

/// Data of packet `p` of IN stream `sid`.
pub fn sin_data(sid: u16, p: u8) -> Vec<u8> {
    if sid < 4 {
        return stream_data(sid);
    }
    let n = if p + 1 == sin_pkts(sid) { 40 + sid as usize } else { 1024 };
    (0..n).map(|i| (sid as usize * 17 + p as usize * 5 + i * 3) as u8).collect()
}

/// Isochronous IN data of service interval `n`, packet `p` (0 = full packet, 1 = last packet).
pub fn iso_data(n: u32, p: u8) -> Vec<u8> {
    iso_data_n(n, p, 2)
}

/// Isochronous IN data of service interval `n`, packet `p` of `total` (all but the last are MaxPacketSize bytes, 8.12.6.5 Table 8-33).
pub fn iso_data_n(n: u32, p: u8, total: u8) -> Vec<u8> {
    let len = if p + 1 == total { ISO_LAST } else { ISO_MPS };
    (0..len).map(|j| (n as u8).wrapping_mul(13).wrapping_add(j as u8).wrapping_add(p << 7)).collect()
}

/// Isochronous OUT data of service interval `n`, packet `p` (0 = full packet, 1 = last packet).
pub fn iso_out_data(n: u32, p: u8) -> Vec<u8> {
    iso_out_data_n(n, p, 2)
}

/// Isochronous OUT data of service interval `n`, packet `p` of `total`.
pub fn iso_out_data_n(n: u32, p: u8, total: u8) -> Vec<u8> {
    let len = if p + 1 == total { ISO_LAST } else { ISO_MPS };
    (0..len).map(|j| (n as u8).wrapping_mul(29).wrapping_add(j as u8).wrapping_add(p << 6).wrapping_add(3)).collect()
}

/// What the device function reports for the isochronous OUT endpoint (vendor request C0h 52h, 8 bytes): packets accepted and the byte sum of their data, little endian.
pub fn iso_out_report(intervals: u32) -> Vec<u8> {
    iso_out_report_n(intervals, 2)
}

/// The same for `pkts` packets per service interval.
pub fn iso_out_report_n(intervals: u32, pkts: u8) -> Vec<u8> {
    let (mut pk, mut sum) = (0u32, 0u32);
    for n in 0..intervals {
        for p in 0..pkts {
            pk += 1;
            sum = sum.wrapping_add(iso_out_data_n(n, p, pkts).iter().map(|&b| b as u32).sum::<u32>());
        }
    }
    let mut v = pk.to_le_bytes().to_vec();
    v.extend_from_slice(&sum.to_le_bytes());
    v
}

/// DP of packet `p` of OUT stream `c` with its data (PP 0 on the last packet).
fn so_dp(addr: u8, seq: u8, c: u16, p: usize) -> (Pkt, Vec<u8>) {
    let last = p + 1 == sout_pkts(c);
    (Pkt::Dp(Dph { addr, seq, ep: EP_STREAM_OUT, dir_in: false, len: sout_len(c, p) as u16, pp: !last, sid: c, ..Default::default() }), sout_data(c, p))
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
    /// PING_RESPONSE TPs sent, isochronous data packets sent, stream data packets sent, streams started by the device (ERDY with a stream ID).
    pub ping_responses: u32,
    pub iso_dps: u32,
    pub stream_dps: u32,
    pub stream_erdys: u32,
    /// Isochronous OUT data packets accepted and discarded (Table 8-35).
    pub iso_out_accepted: u32,
    pub iso_out_discarded: u32,
}

/// The device side of the bulk IN stream protocol state machine (DISPSM, 8.12.1.4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sp {
    Disabled,
    Idle,
    /// The device proposed this stream with an ERDY.
    Start(u16),
    /// Move Data with CStream.
    Move(u16),
    /// INMvData Burst End: the host ended a burst (ACK NumP 0, PP 1) and the device waits for the next ACK of CStream (8.12.1.4.2.10).
    BurstEnd(u16),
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
    /// The device supports the FWStatus capability (ECN USB FW Update, 9.4.14, 9.4.15, 9.6.2.8): a BOS descriptor with the FWStatus capability, GET_FW_STATUS and SET_FW_STATUS.
    pub fw_status: bool,
    /// Fault injection (rule U3-X11): GET_FW_STATUS answers the update state 02H.
    pub fw_fault: bool,
    /// The firmware update state SET_FW_STATUS sets (default power-on state: allowed).
    fw_allowed: bool,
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
    sp: Sp,
    /// Active streams (1..=n) and which of them are Ready (data available).
    sp_ready: Vec<bool>,
    sp_seq: u8,
    sp_erdy_due: bool,
    /// The Active streams (vendor requests 51h, 55h) and the packets of each that the host has acknowledged (a stream interrupted by a Deferred ACK goes on from there).
    sp_active: Vec<bool>,
    sp_prog: Vec<u8>,
    /// The Deferred bit of the header packet being handled.
    rx_df: bool,
    /// ACK(Deferred) received (8.12.1.4.2), bursts the host ended and ACKs with Retry received on the IN stream endpoint.
    pub sp_deferred: u32,
    pub sp_bursts: u32,
    pub sp_retries: u32,
    /// Header packets received with the Delayed bit set.
    pub dl_rx: u32,
    iso_n: u32,
    /// Isochronous IN: data packets per service interval (default 2; more than two take several ACK TPs of at most bMaxBurst + 1 packets, 8.12.6.1) and the sequence number of
    /// the next ACK TP of the interval in progress (0 when a new interval starts).
    pub iso_pkts: u8,
    iso_next: u8,
    /// Link Delay Measurement (8.4.8, README 7.30): the device is the LDM Requester when `ldm` is set (`Device::enable_ldm`): `ldm_max` exchanges, `ldm_gap` ticks apart, from
    /// the first tick in U0 after configuration; the result is `ldm.link_delay_ps`. A defect: `fault_ldm_seq` repeats the sequence number (rule U3-M2).
    pub ldm: Option<crate::ptm::Requester>,
    pub ldm_max: u32,
    pub ldm_gap: u64,
    ldm_next: u64,
    pub fault_ldm_seq: bool,
    /// Isochronous OUT: next expected sequence number, discard the rest of the interval, packets accepted and their byte sum.
    iso_out_expect: u8,
    iso_out_skip: bool,
    iso_out_sum: (u32, u32),
    /// Fault injection for the model-to-model negatives: the nth Function Data DP uses a wrong stream ID, the ping response copies the wrong endpoint.
    pub fault_stream_sid: bool,
    /// Bulk OUT streams (device OUT stream protocol, 8.12.1.4.3): state, streams still with data to come (Ready), the next expected data packet sequence number, an ERDY is due
    /// in Idle, packets accepted in the current grant, packets accepted and byte sum (the report), whether the retry was injected.
    so: So,
    so_ready: Vec<bool>,
    so_seq: u8,
    so_erdy_due: bool,
    so_run: u8,
    so_sum: (u32, u32),
    so_retry_done: bool,
    /// Packets the device accepts per grant before it ends the burst with ACK(NumP 0) (defined here: 2).
    pub so_cap: u8,
    /// The device reports a payload error once on the second packet of stream 2 (ACK with Retry) although the copy was good (a defect injected into the function, defined here):
    /// the host resends it (8.12.1.4.3.8: "the host shall continue the current burst until all retries are exhausted").
    pub so_retry: bool,
    /// Deferred data packet headers received.
    pub so_deferred: u32,
    /// Fault injection: the device ACKs with Retry and NumP 0 (U3-S5) / sends an ERDY in the Disabled state (U3-S4).
    pub fault_so: u8,
}

/// The device side of the bulk OUT stream protocol state machine (DOSPSM, 8.12.1.4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum So {
    Disabled,
    Idle,
    /// The device proposed this stream with an ERDY.
    Start(u16),
    /// Move Data with CStream.
    Move(u16),
}

impl Device {
    /// The firmware update state (`false`: further updates disallowed by SET_FW_STATUS).
    pub fn fw_update_allowed(&self) -> bool {
        self.fw_allowed
    }

    pub fn new(cfg: Timing) -> Device {
        Device {
            mac: Mac::new(Role::Up, cfg),
            addr: 0,
            stats: DevStats::default(),
            stage: Stage::Idle,
            setup: [0; 8],
            ctl_data: Vec::new(),
            ctl_off: 0,
            fw_status: false,
            fw_fault: false,
            fw_allowed: true,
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
            sp: Sp::Disabled,
            sp_ready: Vec::new(),
            sp_seq: 0,
            sp_erdy_due: false,
            sp_active: Vec::new(),
            sp_prog: Vec::new(),
            rx_df: false,
            sp_deferred: 0,
            sp_bursts: 0,
            sp_retries: 0,
            dl_rx: 0,
            iso_n: 0,
            iso_pkts: 2,
            iso_next: 0,
            ldm: None,
            ldm_max: 3,
            ldm_gap: 10_000,
            ldm_next: 0,
            fault_ldm_seq: false,
            iso_out_expect: 0,
            iso_out_skip: false,
            iso_out_sum: (0, 0),
            fault_stream_sid: false,
            so: So::Disabled,
            so_ready: Vec::new(),
            so_seq: 0,
            so_erdy_due: false,
            so_run: 0,
            so_sum: (0, 0),
            so_retry_done: false,
            so_cap: 2,
            so_retry: true,
            so_deferred: 0,
            fault_so: 0,
        }
    }

    pub fn tick(&mut self, rx: Item, far: bool) -> Item {
        let out = self.mac.tick(rx, far);
        if self.ldm.is_some() {
            let now_ps = self.mac.now * self.mac.cfg.tick_ps;
            let ready = self.cfg != 0 && self.mac.in_u0() && self.mac.tx_backlog() == 0 && self.mac.now >= self.ldm_next;
            let fault = self.fault_ldm_seq;
            let max = self.ldm_max;
            if let Some(rq) = self.ldm.as_mut() {
                rq.tick(now_ps);
                if ready && rq.exchanges < max {
                    if fault {
                        rq.seq = 0;
                    }
                    if let Some(l) = rq.trigger(now_ps) {
                        self.ldm_next = self.mac.now + self.ldm_gap;
                        self.mac.send(Pkt::Lmp(l), None);
                    }
                }
            }
        }
        if self.fault_so == 1 && self.so == So::Disabled && !self.so_ready.is_empty() && self.mac.in_u0() && self.mac.tx_backlog() == 0 {
            // defect: an ERDY proposing a stream in the Disabled state (U3-S4)
            self.fault_so = 0;
            self.send(Pkt::Tp(Tp { sub: SUB_ERDY, addr: self.addr, ep: EP_STREAM_OUT, dir_in: false, nump: 1, sid: 1, ..Default::default() }));
        }
        if self.so_erdy_due && self.so == So::Idle && self.mac.in_u0() && self.mac.tx_backlog() == 0 {
            self.so_erdy_due = false;
            if let Some(i) = self.so_ready.iter().position(|&r| r) {
                let sid = i as u16 + 1;
                self.so = So::Start(sid);
                self.send(Pkt::Tp(Tp { sub: SUB_ERDY, addr: self.addr, ep: EP_STREAM_OUT, dir_in: false, nump: 1, sid, ..Default::default() }));
            }
        }
        if self.mac.stats.u0_entries != self.u0_seen {
            self.u0_seen = self.mac.stats.u0_entries;
            if self.u0_seen == 1 || self.cap_due {
                self.cap_due = false;
                self.mac.send(Pkt::Lmp(Lmp::port_cap_gen(2, 0, self.mac.splus())), None);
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
            // Table 9-10: Warm Reset and Hot Reset set the firmware update state back to allowed
            self.fw_allowed = true;
            self.sp = Sp::Disabled;
            self.sp_ready.clear();
            self.sp_seq = 0;
            self.sp_erdy_due = false;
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
        if self.sp_erdy_due && self.sp == Sp::Idle && self.mac.in_u0() && self.mac.tx_backlog() == 0 {
            self.stream_erdy();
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

    /// Make the device an LDM Requester (SET_FEATURE(LDM_ENABLE) on a PTM capable device).
    pub fn enable_ldm(&mut self) {
        let mut rq = crate::ptm::Requester::new(crate::ptm::lmp_tx_time_ps(self.mac.cfg.gen2, self.mac.x2_on()));
        rq.enable();
        self.ldm = Some(rq);
    }

    fn handle(&mut self, p: RxPkt) {
        self.rx_df = p.df;
        if p.dl {
            self.dl_rx += 1;
        }
        match p.pkt {
            Pkt::Lmp(l) => {
                if l.sub == LMP_PORT_CFG {
                    self.send(Pkt::Lmp(Lmp::port_cfg_resp(true)));
                }
                if l.sub == LMP_PTM {
                    let now = self.mac.now * self.mac.cfg.tick_ps;
                    if let Some(rq) = self.ldm.as_mut() {
                        rq.response(&l, p.dl, now);
                    }
                }
            }
            Pkt::Tp(t) => {
                if t.addr != self.addr {
                    return;
                }
                match t.sub {
                    SUB_ACK if t.ep == 0 => self.ctl_in_request(t),
                    SUB_ACK if t.ep == 1 && t.dir_in => self.bulk_in_request(t),
                    SUB_ACK if t.ep == EP_STREAM && t.dir_in => self.stream_ack(t),
                    SUB_ACK if t.ep == EP_ISO && t.dir_in => self.iso_request(t),
                    SUB_STATUS if t.ep == 0 => self.status(),
                    SUB_PING => {
                        self.stats.ping_responses += 1;
                        self.send(Pkt::Tp(Tp { sub: SUB_PINGRESP, addr: self.addr, ep: t.ep, dir_in: t.dir_in, ..Default::default() }))
                    }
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
                } else if d.ep == EP_ISO_OUT && !d.dir_in {
                    self.iso_out(d, data, bad);
                } else if d.ep == EP_STREAM_OUT && !d.dir_in {
                    self.stream_out_dp(d, data, bad, p.df);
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
                    // BOS (9.6.2) with the FWStatus capability (9.6.2.8, Table 9-22): bmAttributes bit 0 hash, bit 1 disallow update
                    0x0f if self.fw_status => Some(vec![5, 0x0f, 13, 0, 1, 8, 0x10, 0x11, 1, 3, 0, 0, 0]),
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
            // vendor request 51h (defined here): the host names the Active Stream IDs 1..=wValue of the stream endpoint (the out-of-band mechanism of 8.12.1.4)
            (0x40, 0x51) if (1..=3).contains(&wval) => {
                self.sp_ready = vec![false; wval as usize];
                self.sp_active = vec![true; wval as usize];
                self.sp_prog = vec![0; wval as usize];
                self.sp = Sp::Disabled;
            }
            // vendor request 55h (defined here, README 7.34): the one Active IN stream is the multi-packet stream wValue (4 or 5)
            (0x40, 0x55) if (4..=5).contains(&wval) => {
                self.sp_ready = vec![false; wval as usize];
                self.sp_active = (1..=wval).map(|i| i == wval).collect();
                self.sp_prog = vec![0; wval as usize];
                self.sp = Sp::Disabled;
            }
            // vendor request 53h (defined here): the host names the Active Stream IDs 1..=wValue of the OUT stream endpoint
            (0x40, 0x53) if (1..=3).contains(&wval) => {
                self.so_ready = vec![false; wval as usize];
                self.so = So::Disabled;
                self.so_seq = 0;
                self.so_sum = (0, 0);
            }
            // vendor request C0h 54h (defined here): the OUT stream report (packets accepted, byte sum)
            (0xc0, 0x54) => {
                let mut v = self.so_sum.0.to_le_bytes().to_vec();
                v.extend_from_slice(&self.so_sum.1.to_le_bytes());
                v.truncate(wlen as usize);
                self.ctl_data = v;
            }
            // vendor request C0h 52h (defined here): the isochronous OUT report (packets accepted, byte sum)
            (0xc0, 0x52) => {
                let mut v = self.iso_out_sum.0.to_le_bytes().to_vec();
                v.extend_from_slice(&self.iso_out_sum.1.to_le_bytes());
                v.truncate(wlen as usize);
                self.ctl_data = v;
            }
            // GET_FW_STATUS (9.4.15): wValue 0 the update state, wValue 1 the image hash (SHA256, 32 bytes; the value is the device's own: here a fixed pattern)
            (0x80, 0x1a) if self.fw_status && data[4] == 0 && data[5] == 0 && ((wval == 0 && wlen == 1) || (wval == 1 && wlen == 32)) => {
                self.ctl_data = if wval == 0 { vec![if self.fw_fault { 2 } else { u8::from(self.fw_allowed) }] } else { (0..32u8).map(|i| i.wrapping_mul(7).wrapping_add(3)).collect() };
            }
            // SET_FW_STATUS (9.4.14): wValue 0 disallow, 1 allow further firmware updates
            (0x00, 0x1b) if self.fw_status && data[4] == 0 && data[5] == 0 && wlen == 0 && wval <= 1 => self.fw_allowed = wval == 1,
            (0x00, 5) => self.pending_addr = Some((wval & 0x7f) as u8),
            (0x00, 9) => {
                self.cfg = wval as u8;
                self.stats.configured = wval != 0;
                self.out_expect = 0;
                self.in_next = 0;
                self.inflight = None;
                self.fifo.clear();
                self.sp = Sp::Disabled;
                self.sp_seq = 0;
                self.so = So::Disabled;
                self.so_seq = 0;
                self.so_sum = (0, 0);
                self.iso_n = 0;
                self.iso_next = 0;
                self.iso_out_expect = 0;
                self.iso_out_skip = false;
                self.iso_out_sum = (0, 0);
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

    /// ERDY(Stream n, NumP 1) for the first Ready stream: Idle -> Start Stream (8.12.1.4.2.4).
    fn stream_erdy(&mut self) {
        self.sp_erdy_due = false;
        if let Some(i) = self.sp_ready.iter().position(|&r| r) {
            let sid = i as u16 + 1;
            self.sp = Sp::Start(sid);
            self.stats.stream_erdys += 1;
            self.send(Pkt::Tp(Tp { sub: SUB_ERDY, addr: self.addr, ep: EP_STREAM, dir_in: true, nump: 1, sid, ..Default::default() }));
        }
    }

    /// An ACK TP of the host on the stream endpoint (8.12.1.4.2).
    fn stream_ack(&mut self, t: Tp) {
        let addr = self.addr;
        if self.cfg == 0 {
            return;
        }
        if self.rx_df {
            // ACK(Deferred) (8.12.1.4.2.1, .4, .5, .10): Disabled / Idle / Start Stream -> Deferred Prime Pipe (all Active streams Ready) -> Idle at once, no NRDY(Prime); Burst End -> Idle
            // (the stream stays Ready and goes on at its next ERDY); not defined in Move Data
            self.sp_deferred += 1;
            match self.sp {
                Sp::Move(_) => {}
                Sp::BurstEnd(_) => {
                    self.sp = Sp::Idle;
                    self.sp_erdy_due = true;
                }
                _ => {
                    for (i, r) in self.sp_ready.iter_mut().enumerate() {
                        *r = self.sp_active.get(i).copied().unwrap_or(true);
                    }
                    self.sp = Sp::Idle;
                    self.sp_erdy_due = true;
                }
            }
            return;
        }
        if t.sid == SID_PRIME && t.nump > 0 && !t.pp {
            // Disabled / Idle / Start Stream -> Prime Pipe: all Active streams are Ready; NRDY(Prime) -> Idle; then the device starts a stream with an ERDY
            for (i, r) in self.sp_ready.iter_mut().enumerate() {
                *r = self.sp_active.get(i).copied().unwrap_or(true);
            }
            self.sp = Sp::Idle;
            self.sp_erdy_due = true;
            self.send(Pkt::Tp(Tp { sub: SUB_NRDY, addr, ep: EP_STREAM, dir_in: true, sid: SID_PRIME, ..Default::default() }));
            return;
        }
        match self.sp {
            Sp::Move(c) if t.sid == c && c >= 4 => {
                // a multi-packet stream: the ACK answers the DP just sent (INMvData Host / INMvData Device Terminate, 8.12.1.4.2.8, .9)
                let i = c as usize - 1;
                if t.rty {
                    self.sp_retries += 1;
                } else {
                    self.sp_prog[i] += 1;
                }
                self.sp_seq = t.seq & 31;
                if t.nump == 0 && !t.pp {
                    // exits Move Data: the last DP was acknowledged (or the host's buffer is exhausted): Not Ready, Idle
                    self.sp_ready[i] = false;
                    self.sp = Sp::Idle;
                    self.sp_erdy_due = true;
                } else if t.nump == 0 {
                    self.sp_bursts += 1;
                    self.sp = Sp::BurstEnd(c);
                } else {
                    self.sin_dp(c);
                }
            }
            Sp::BurstEnd(c) if t.sid == c && t.nump > 0 && t.pp => {
                self.sp = Sp::Move(c);
                self.sp_seq = t.seq & 31;
                self.sin_dp(c);
            }
            Sp::Move(c) if t.sid == c && t.nump == 0 && !t.rty => {
                // the terminating ACK: the Function Data of the stream is exhausted -> Not Ready, Idle; the next Ready stream is proposed
                self.sp_ready[c as usize - 1] = false;
                self.sp_seq = t.seq & 31;
                self.sp = Sp::Idle;
                self.sp_erdy_due = true;
            }
            Sp::Start(_) if t.sid == SID_NOSTREAM && t.nump == 0 && !t.pp => {
                // the host rejected the proposal: the stream is Not Ready
                if let Sp::Start(n) = self.sp {
                    self.sp_ready[n as usize - 1] = false;
                }
                self.sp = Sp::Idle;
                self.sp_erdy_due = true;
            }
            Sp::Idle | Sp::Start(_) if (1..=self.sp_ready.len() as u16).contains(&t.sid) && t.nump > 0 => {
                // the host accepted the proposal (or started the stream itself, a HIMD, or the messages crossed): Move Data with CStream = the stream of the ACK
                let sid = t.sid;
                self.sp_ready[sid as usize - 1] = true;
                self.sp = Sp::Move(sid);
                if sid >= 4 {
                    self.sp_seq = t.seq & 31;
                }
                self.sin_dp(sid);
            }
            _ => {}
        }
    }

    /// The next DP of IN stream `sid` (the packet after the last one the host acknowledged): EOB on the last.
    fn sin_dp(&mut self, sid: u16) {
        let p = self.sp_prog.get(sid as usize - 1).copied().unwrap_or(0);
        let data = sin_data(sid, p);
        let wire_sid = if self.fault_stream_sid { 0 } else { sid };
        let d = Dph { addr: self.addr, seq: self.sp_seq, ep: EP_STREAM, dir_in: true, eob: p + 1 == sin_pkts(sid), len: data.len() as u16, sid: wire_sid, ..Default::default() };
        self.stats.stream_dps += 1;
        self.mac.send(Pkt::Dp(d), Some(data));
    }

    /// A data packet of the bulk OUT stream endpoint (Device OUT Stream Protocol, 8.12.1.4.3, Figures 8-41, 8-42). `df`: a deferred header (no payload).
    fn stream_out_dp(&mut self, d: Dph, data: Vec<u8>, bad: bool, df: bool) {
        let addr = self.addr;
        let ep = EP_STREAM_OUT;
        let tp = |sub: u8, seq: u8, nump: u8, rty: bool, sid: u16| Pkt::Tp(Tp { sub, addr, ep, dir_in: false, seq, nump, rty, sid, ..Default::default() });
        if self.cfg == 0 {
            return;
        }
        if df {
            // DPH(Deferred) in Disabled, Idle or Start Stream: (Deferred Prime Pipe,) Idle; in Move Data: exit to Idle; no payload, no handshake. All Active streams are Ready.
            self.so_deferred += 1;
            for r in self.so_ready.iter_mut() {
                *r = true;
            }
            self.so = So::Idle;
            self.so_erdy_due = true;
            return;
        }
        if d.sid == SID_PRIME && matches!(self.so, So::Disabled | So::Idle | So::Start(_)) {
            if bad || !data.is_empty() {
                self.send(tp(SUB_ACK, d.seq, 1, true, SID_PRIME));
                return;
            }
            // Prime Pipe: every Active stream is Ready; NRDY(Prime) -> Idle; the device then starts a stream with an ERDY
            for r in self.so_ready.iter_mut() {
                *r = true;
            }
            self.so = So::Idle;
            self.so_erdy_due = true;
            self.send(tp(SUB_NRDY, 0, 0, false, SID_PRIME));
            return;
        }
        if d.sid == SID_NOSTREAM {
            if let So::Start(n) = self.so {
                if bad || !data.is_empty() {
                    self.send(tp(SUB_ACK, d.seq, 1, true, SID_NOSTREAM));
                    return;
                }
                // Start Stream End: the proposal was rejected, the stream is Not Ready; NRDY(NoStream) -> Idle
                self.so_ready[n as usize - 1] = false;
                self.so = So::Idle;
                self.so_erdy_due = true;
                self.send(tp(SUB_NRDY, 0, 0, false, SID_NOSTREAM));
            }
            return;
        }
        if !(1..=self.so_ready.len() as u16).contains(&d.sid) {
            return;
        }
        match self.so {
            So::Idle | So::Start(_) => {
                // accepted proposal, host initiated Move Data, or crossing messages: Move Data with CStream = the stream of the packet
                self.so = So::Move(d.sid);
                self.so_ready[d.sid as usize - 1] = true;
                self.so_run = 0;
            }
            So::Move(c) if c == d.sid => {}
            _ => return,
        }
        let c = d.sid;
        if bad || d.seq != self.so_seq {
            // OUTMvData: payload error -> ACK with Retry and the sequence number to resend (the DOMDSM stays in Move Data)
            self.send(tp(SUB_ACK, self.so_seq, 1, true, c));
            return;
        }
        if self.so_retry && !self.so_retry_done && c == 2 && self.so_run == 1 {
            self.so_retry_done = true;
            self.stats.retries_requested += 1;
            self.send(tp(SUB_ACK, self.so_seq, 1, true, c));
            return;
        }
        self.so_sum.0 += 1;
        self.so_sum.1 = self.so_sum.1.wrapping_add(data.iter().map(|&b| b as u32).sum::<u32>());
        self.so_seq = (self.so_seq + 1) & 31;
        self.so_run += 1;
        if !d.pp {
            // OUTMvData Host Terminate: the host has sent the last packet; ACK with NumP > 0 -> Idle, the stream is Not Ready
            self.so_ready[c as usize - 1] = false;
            self.so = So::Idle;
            self.so_erdy_due = true;
            self.send(tp(SUB_ACK, self.so_seq, 1, false, c));
        } else if self.so_run >= self.so_cap {
            // OUTMvData Device: no more buffer space for CStream: ACK with NumP 0 ends the burst (Idle); the stream stays Ready
            self.so = So::Idle;
            self.so_erdy_due = true;
            let rty = self.fault_so == 2;
            if rty {
                self.fault_so = 0;
            }
            self.send(tp(SUB_ACK, self.so_seq, 0, rty, c));
        } else {
            self.send(tp(SUB_ACK, self.so_seq, 1, false, c));
        }
    }

    /// An isochronous IN ACK TP: the data packets of one service interval, sequence numbers 0..N-1, LPF on the last (8.12.6.1, Table 8-33).
    fn iso_request(&mut self, t: Tp) {
        // an ACK TP that is not the one expected (Seq Num[i+1] = Seq Num[i] + NumP[i] inside an interval, 0 at its start) is invalid: no response (Table 8-33)
        if self.cfg == 0 || t.nump == 0 || t.seq != self.iso_next || t.rty {
            return;
        }
        let n = self.iso_n;
        let total = self.iso_pkts;
        let count = t.nump.min(total - t.seq);
        let tt = if self.mac.splus() { TT_ISO } else { 0 };
        for p in t.seq..t.seq + count {
            let data = iso_data_n(n, p, total);
            let last = p + 1 == total;
            let d = Dph { addr: self.addr, seq: p, ep: EP_ISO, dir_in: true, eob: last, len: data.len() as u16, tt, ..Default::default() };
            self.stats.iso_dps += 1;
            self.mac.send(Pkt::Dp(d), Some(data));
        }
        if t.seq + count == total {
            self.iso_n += 1;
            self.iso_next = 0;
        } else {
            self.iso_next = t.seq + count;
        }
    }

    /// An isochronous OUT data packet (8.12.6.7, Table 8-35): a device never answers. A packet with an error (CRC, length, abort) is discarded; a packet with the expected
    /// sequence number is accepted; one with another number is discarded together with the rest of the service interval. The last packet (LPF) ends the interval.
    fn iso_out(&mut self, d: Dph, data: Vec<u8>, bad: bool) {
        let err = bad || data.len() != d.len as usize;
        if err || self.iso_out_skip || d.seq != self.iso_out_expect || self.cfg == 0 {
            self.stats.iso_out_discarded += 1;
            if !err && d.seq != self.iso_out_expect {
                self.iso_out_skip = true;
            }
        } else {
            self.stats.iso_out_accepted += 1;
            self.iso_out_sum.0 += 1;
            self.iso_out_sum.1 = self.iso_out_sum.1.wrapping_add(data.iter().map(|&b| b as u32).sum::<u32>());
            self.iso_out_expect = (d.seq + 1) & 31;
        }
        if d.eob {
            self.iso_out_expect = 0;
            self.iso_out_skip = false;
        }
    }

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
    /// Bulk IN streams on the stream endpoint (8.12.1.4): Prime the pipe, let the device start each of the `n` Active streams (ERDY with the stream ID), accept it (ACK with
    /// the stream ID), receive its Function Data and send the terminating ACK; `reject_first`: reject the first proposal (ACK NoStream) and start that stream itself (HIMD).
    StreamsIn { n: u16, reject_first: bool },
    /// Bulk OUT streams on the OUT stream endpoint (8.12.1.4.3): Prime the pipe with DP(Prime), let the device start each of the `n` Active streams (ERDY with the stream ID), accept it
    /// (DP of the stream), send the packets of its data (`sout_data`; the device acks each, ends a burst with ACK NumP 0 and the host resumes at the next ERDY; the last packet has PP 0)
    /// and reach Idle again. `reject_first`: reject the first proposal (DP NoStream) and start that stream itself (HIMD) once the others are done. `defer`: the Prime is a deferred data
    /// packet header (DF 1, hub depth 1, no payload: the stand-in for a hub, README 7.12).
    StreamsOut { n: u16, reject_first: bool, defer: bool },
    /// One multi-packet bulk IN stream (README 7.34): Prime, ERDY, ACK with NumP `burst`, the packets of `sin_data` acknowledged one by one, a burst end (ACK NumP 0, PP 1) after
    /// every `burst` good packets and a new burst after it; `retry_at`: the nth data packet is treated as received in error (ACK with Retry, a burst end with Retry when
    /// `retry_end`); `defer`: the first burst is restarted with ACK(Deferred) instead (the device goes to Idle and proposes the stream again).
    StreamsBurst { sid: u16, burst: u8, retry_at: Option<u32>, retry_end: bool, defer: bool },
    /// `intervals` isochronous IN service intervals (8.12.6.1): after each ITP a PING, the PING_RESPONSE, an ACK TP for two packets, the two data packets.
    IsoIn { intervals: u32 },
    /// `intervals` isochronous OUT service intervals (8.12.6.1, Figure 8-61): after each ITP two data packets (64 and 40 bytes, sequence numbers 0 and 1, LPF on the last), no
    /// PING, no handshake from the device.
    IsoOut { intervals: u32 },
    /// The data of the last control IN transfer (`HostStats::got_descriptor`) must equal this (a mismatch is counted and fails the program).
    ExpectIn(Vec<u8>),
    /// PING header packets, one for each (route string, device address, earliest time in ns after the start of the job) given, sent at once (the link's credits pace them) to endpoint 1: the job is done when every PING_RESPONSE is back
    /// (README 7.48: header packets for a downstream port that cannot take them yet).
    PingBurst(Vec<(u32, u8, u64, i16)>),
    /// An IN request (ACK TP, NumP 1) to endpoint 1 that is not waited for (README 7.48, the hub's Status Change endpoint): an NRDY / ERDY answer is counted (`HostStats::armed_nrdy`,
    /// `armed_erdy`), data is taken by a later `BulkIn`.
    InArm,
    /// Wait until the endpoint 1 ERDY of an `InArm`ed request arrives (`HostStats::armed_erdy` grows).
    WaitErdy,
    /// The route string of the packets to come and the device address (0: not yet assigned): the host goes on to the device behind the hub it has just configured (README 7.43).
    SetRoute(u32),
    /// The route string of the packets to come and the address of the device or hub they are for (it was enumerated before: README 7.47).
    SetTarget { route: u32, addr: u8 },
    /// Bulk IN as `BulkIn`, but when the device answers NRDY the host abandons the transfer and issues a Hot Reset (as `Job::HotReset`).
    BulkInHotReset { expect: Vec<u8> },
    /// Bulk IN as `BulkIn`, but when the device answers NRDY the host puts the link into this low power state and waits for the device's ERDY (which wakes the link).
    BulkInUx { expect: Vec<u8>, ux: Ux },
    /// Record a mark (`HostStats::marks`: the code, the data of the last control IN transfer and the last device notification at that point) and go on: the program's way of telling a testbench observer
    /// where it is (README 7.52).
    Mark(u8),
}

#[derive(Clone, Debug, Default)]
pub struct HostStats {
    /// NRDY / ERDY of endpoint 1 IN received while no bulk IN job was running (`Job::InArm`).
    pub armed_nrdy: u32,
    pub armed_erdy: u32,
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
    /// The marks of `Job::Mark`: (code, data of the last control IN transfer, last device notification).
    pub marks: Vec<(u8, Vec<u8>, Option<(u8, u16)>)>,
    pub hot_resets: u32,
    pub warm_resets: u32,
    /// Streams delivered (bulk IN stream job) and isochronous service intervals completed.
    pub streams: u32,
    pub iso_intervals: u32,
    /// Isochronous OUT service intervals sent.
    pub iso_out_intervals: u32,
    /// OUT streams delivered, packets the device asked to be resent (ACK with Retry) and bursts the device ended (ACK NumP 0 before the last packet).
    pub streams_out: u32,
    pub so_retries: u32,
    pub so_bursts: u32,
    /// Multi-packet IN streams delivered, data packets accepted, bursts the host ended, data packets the host asked to be resent, ACK(Deferred) sent.
    pub sin_streams: u32,
    pub sin_pkts: u32,
    pub sin_bursts: u32,
    pub sin_retries: u32,
    pub sin_deferred: u32,
    /// Deferred header packets that arrived from a hub (DF set) and the Hub Depth of the last one.
    pub deferred_rx: u32,
    pub df_depth: u8,
}

/// Host side of a stream OUT job (Host OUT Stream Protocol, 8.12.1.4.6 read as far as the device's view needs it).
#[derive(Clone, Debug)]
struct SoJob {
    n: u16,
    reject_first: bool,
    ph: SoPh,
    done: Vec<u16>,
    rejected: Option<u16>,
    /// The stream in Move Data, the packet in flight, and the next packet to send of each stream.
    cs: u16,
    p: usize,
    progress: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SoPh {
    /// DP(Prime) sent, NRDY(Prime) due.
    PrimeNrdy,
    /// Idle: waiting for the device's ERDY.
    Erdy,
    /// DP(NoStream) sent, NRDY(NoStream) due.
    NoStreamNrdy,
    Move,
}

#[derive(Clone, Debug)]
enum Cur {
    Ctl { setup: [u8; 8], out: Vec<u8>, st: CtlSt, rx: Vec<u8>, seq: u8 },
    Out { data: Vec<u8>, off: usize, seq: u8, inflight: bool, waiting_erdy: bool, sent_off: usize },
    In { expect: Vec<u8>, got: Vec<u8>, seq: u8, requested: bool, waiting_erdy: bool, done: bool, ux_nrdy: Option<Ux>, reset_nrdy: bool },
    Ux(Ux),
    Delay(u64),
    Pings { left: VecDeque<(u32, u8, u64, i16)>, expect: u32, got: u32, start: u64 },
    WaitErdy(u32),
    HotReset(u32),
    WarmReset(u32),
    WaitLink(L),
    WaitU0,
    WaitNotification(u8),
    Streams { n: u16, reject_first: bool, ph: StPh, done: Vec<u16>, rejected: Option<u16>, seq: u8 },
    Iso { left: u32, n: u32, ph: IsoPh, itps: u32, got: Vec<Vec<u8>>, lpf: bool, req: u8 },
    IsoOut { left: u32, n: u32, itps: u32 },
    StreamsOut(SoJob),
    StreamsBurst(SbJob),
}

/// Host side of a multi-packet IN stream job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SbPh {
    Prime,
    Erdy,
    Data,
    /// The host ended a burst: the next ACK restarts it (after the ACK(Deferred) of `defer` first).
    BurstEnd,
}

#[derive(Clone, Debug)]
struct SbJob {
    sid: u16,
    burst: u8,
    ph: SbPh,
    /// Packets accepted, the sequence number of the next data packet, packets of the burst the host may still accept, data packets seen.
    got: u8,
    seq: u8,
    left: u8,
    dps: u32,
    retry_at: Option<u32>,
    retry_end: bool,
    /// The last packet was received in error and its burst ended: the restart ACK carries Retry.
    rty_pending: bool,
    defer: bool,
}

/// Host side of a stream IN job: waiting for NRDY(Prime), for an ERDY, for the data packet of the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StPh {
    Prime,
    Erdy,
    Data(u16),
}

/// Isochronous IN service interval: wait for the ITP, PING sent, ACK TP sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IsoPh {
    Itp,
    Ping,
    Data,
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
    /// Notifications of each type that `Job::WaitNotification` has taken (a wait is satisfied by a notification it has not taken yet).
    notif_taken: [u32; 16],
    seqs: HashMap<(u32, u8), (u8, u8)>,
    u0_seen: u32,
    itp_next: u64,
    bus_interval: u32,
    peer_cap: bool,
    warm_seen: u32,
    cap_due: bool,
    bulk_out_seq: u8,
    bulk_in_seq: u8,
    /// Data packet sequence number of the stream endpoint (continues over stream jobs until the endpoint is reset).
    stream_seq: u8,
    /// Data packet sequence number of the OUT stream endpoint.
    sout_seq: u8,
    pub send_itps: bool,
    /// Host defect for fault runs: answer an NRDY of a bulk IN endpoint with another ACK TP that has the Retry bit set (rule U3-X10).
    pub fault_retry_nrdy: bool,
    /// Host defect for fault runs: the isochronous service interval starts with the ACK TP without a PING (rule U3-I2).
    pub fault_skip_ping: bool,
    /// The host program does not start while this is set (the testbench releases it when the hub port behind which the device sits is enabled and reset).
    pub hold: bool,
    /// LDM Responder of the host (8.4.8.3.2): answers every TS Request; `ldm_resp_delay_ps` is the time it takes (t3 - t2, the Response Delay field).
    pub ldm_resp: crate::ptm::Responder,
    pub ldm_resp_delay_ps: u64,
    /// Isochronous service intervals of `iso_pkts` data packets (IN and OUT, default 2); an IN interval is read with ACK TPs of at most `iso_burst` packets (default 2, bMaxBurst + 1).
    pub iso_pkts: u8,
    pub iso_burst: u8,
    /// Host defect for fault runs: a further isochronous ACK TP of a service interval carries Seq + NumP + 1 (rule U3-I3).
    pub fault_iso_seq: bool,
    /// Fault: the terminating ACK of a multi-packet IN stream (NumP 0, PP 0) carries Retry (rule `U3-S7`, README 7.34).
    pub fault_sin_retry: bool,
    /// Host defect for fault runs: 1 = the second isochronous OUT packet has sequence number 2 (rule U3-I5), 2 = the last one has LPF 0 (U3-I6).
    pub fault_iso_out: u8,
    /// Host defect for fault runs: ACK(Prime) with NumP 0 (rule U3-S3).
    pub fault_prime_nump0: bool,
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
            notif_taken: [0; 16],
            seqs: HashMap::new(),
            bulk_in_seq: 0,
            stream_seq: 0,
            sout_seq: 0,
            send_itps: true,
            fault_retry_nrdy: false,
            fault_skip_ping: false,
            hold: false,
            ldm_resp: crate::ptm::Responder::new(),
            ldm_resp_delay_ps: 0,
            iso_pkts: 2,
            iso_burst: 2,
            fault_iso_seq: false,
            fault_sin_retry: false,
            fault_iso_out: 0,
            fault_prime_nump0: false,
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
        self.jobs.push_back(ctl(0x80, 6, 0x0200, 0, CONFIG_LEN));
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

    /// `intervals` isochronous OUT service intervals, then the device's report (vendor request C0h 52h) which must show every packet accepted (`iso_out_report`).
    pub fn iso_out_program(&mut self, intervals: u32) {
        self.jobs.push_back(Job::IsoOut { intervals });
        self.jobs.push_back(Job::Delay(self.mac.cfg.ns(20_000)));
        self.jobs.push_back(Job::Control { setup: [0xc0, 0x52, 0, 0, 0, 0, 8, 0], out: Vec::new() });
        self.jobs.push_back(Job::ExpectIn(iso_out_report_n(intervals, self.iso_pkts)));
    }

    /// The out-of-band vendor request that names the Active streams 1..=n (defined here), then the stream job.
    pub fn streams_program(&mut self, n: u16, reject_first: bool) {
        let mut s = [0x40, 0x51, 0, 0, 0, 0, 0, 0];
        s[2..4].copy_from_slice(&n.to_le_bytes());
        self.jobs.push_back(Job::Control { setup: s, out: Vec::new() });
        self.jobs.push_back(Job::StreamsIn { n, reject_first });
    }

    /// The out-of-band vendor request 55h that names the one Active IN stream `sid` (4 or 5: `sin_pkts(sid)` packets), then the burst job (`Job::StreamsBurst`).
    pub fn streams_burst_program(&mut self, sid: u16, burst: u8, retry_at: Option<u32>, retry_end: bool, defer: bool) {
        let mut s = [0x40, 0x55, 0, 0, 0, 0, 0, 0];
        s[2..4].copy_from_slice(&sid.to_le_bytes());
        self.jobs.push_back(Job::Control { setup: s, out: Vec::new() });
        self.jobs.push_back(Job::StreamsBurst { sid, burst, retry_at, retry_end, defer });
    }

    /// The out-of-band vendor request that names the Active OUT streams 1..=n (defined here), the stream job, a pause, and the device's report (packets accepted, byte sum).
    pub fn streams_out_program(&mut self, n: u16, reject_first: bool, defer: bool) {
        let mut s = [0x40, 0x53, 0, 0, 0, 0, 0, 0];
        s[2..4].copy_from_slice(&n.to_le_bytes());
        self.jobs.push_back(Job::Control { setup: s, out: Vec::new() });
        self.jobs.push_back(Job::StreamsOut { n, reject_first, defer });
        self.jobs.push_back(Job::Delay(self.mac.cfg.ns(5_000)));
        self.jobs.push_back(Job::Control { setup: [0xc0, 0x54, 0, 0, 0, 0, 8, 0], out: Vec::new() });
        self.jobs.push_back(Job::ExpectIn(sout_report(n)));
    }

    /// DP of packet `p` of OUT stream `c` (PP 0 on the last one), sequence number `sout_seq`.
    fn so_send(&mut self, c: u16, p: usize) {
        let (pk, data) = so_dp(self.addr, self.sout_seq, c, p);
        self.mac.send(pk, Some(data));
    }

    /// DP(Prime) or DP(NoStream): a zero-length data packet that names no stream data.
    fn so_ctl_dp(&mut self, sid: u16, deferred: bool) {
        let d = Dph { addr: self.addr, seq: self.sout_seq, ep: EP_STREAM_OUT, dir_in: false, len: 0, pp: false, sid, ..Default::default() };
        if deferred {
            self.mac.df_next = true;
            self.mac.send(Pkt::Dp(d), None);
        } else {
            self.mac.send(Pkt::Dp(d), Some(Vec::new()));
        }
    }

    /// A TP of the device for the OUT stream job.
    fn so_tp(&mut self, t: Tp) {
        let Some(Cur::StreamsOut(j)) = self.cur.take() else { return };
        let mut j = j;
        match (t.sub, j.ph) {
            (SUB_NRDY, SoPh::PrimeNrdy) if t.sid == SID_PRIME => j.ph = SoPh::Erdy,
            (SUB_NRDY, SoPh::NoStreamNrdy) if t.sid == SID_NOSTREAM => j.ph = SoPh::Erdy,
            (SUB_ERDY, SoPh::Erdy) if t.nump > 0 && (1..=j.n).contains(&t.sid) => {
                self.stats.erdy += 1;
                if j.reject_first && j.rejected.is_none() {
                    j.rejected = Some(t.sid);
                    j.ph = SoPh::NoStreamNrdy;
                    self.so_ctl_dp(SID_NOSTREAM, false);
                } else if !j.done.contains(&t.sid) {
                    j.cs = t.sid;
                    j.p = j.progress[t.sid as usize - 1];
                    j.ph = SoPh::Move;
                    self.so_send(j.cs, j.p);
                }
            }
            (SUB_ACK, SoPh::Move) if t.sid == j.cs => {
                self.sout_seq = t.seq;
                if t.rty {
                    // the device asks for the packet again: the same packet, the sequence number of the ACK
                    self.stats.so_retries += 1;
                    self.so_send(j.cs, j.p);
                } else {
                    j.progress[j.cs as usize - 1] = j.p + 1;
                    if j.p + 1 == sout_pkts(j.cs) {
                        j.done.push(j.cs);
                        self.stats.streams_out += 1;
                        self.stats.bulk_out_bytes += (0..sout_pkts(j.cs)).map(|p| sout_len(j.cs, p) as u64).sum::<u64>();
                        j.ph = SoPh::Erdy;
                    } else if t.nump > 0 {
                        j.p += 1;
                        self.so_send(j.cs, j.p);
                    } else {
                        // the device has no buffer space left: the burst ends, the stream is resumed at its next ERDY
                        self.stats.so_bursts += 1;
                        j.ph = SoPh::Erdy;
                    }
                }
            }
            _ => {}
        }
        if j.done.len() as u16 == j.n {
            return;
        }
        self.cur = Some(Cur::StreamsOut(j));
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
                self.mac.send(Pkt::Lmp(Lmp::port_cap_gen(1, 0, self.mac.splus())), None);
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
        if !self.hold {
            self.step(now);
        }
        out
    }

    fn fail(&mut self, why: String) {
        if self.stats.failed.is_none() {
            self.stats.failed = Some(why);
        }
        self.stats.done = true;
    }

    fn on_rx(&mut self, p: RxPkt) {
        if p.df {
            self.stats.deferred_rx += 1;
            self.stats.df_depth = p.depth;
        }
        match p.pkt {
            Pkt::Lmp(l) => {
                if l.sub == LMP_PTM {
                    let now = self.mac.now * self.mac.cfg.tick_ps;
                    self.ldm_resp.enable(true);
                    self.ldm_resp.request(&l, now);
                    // the next opportunity to schedule a TS Response on the downstream link (8.4.8.3.2.3)
                    let tx = self.mac.now * self.mac.cfg.tick_ps + self.ldm_resp_delay_ps;
                    if let Some(r) = self.ldm_resp.trigger(tx) {
                        self.mac.send(Pkt::Lmp(r), None);
                    }
                }
                if l.sub == LMP_PORT_CAP && !self.peer_cap {
                    self.peer_cap = true;
                    self.mac.send(Pkt::Lmp(Lmp::port_cfg_gen(self.mac.splus())), None);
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
        if t.sub == SUB_PINGRESP {
            if let Some(Cur::Pings { got, .. }) = self.cur.as_mut() {
                *got += 1;
            }
        }
        if t.ep == 1 && t.dir_in && !matches!(self.cur, Some(Cur::In { .. })) {
            match t.sub {
                SUB_NRDY => self.stats.armed_nrdy += 1,
                SUB_ERDY => self.stats.armed_erdy += 1,
                _ => {}
            }
        }
        if t.ep == EP_STREAM_OUT && !t.dir_in && matches!(self.cur, Some(Cur::StreamsOut(_))) {
            self.so_tp(t);
            return;
        }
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
                    if (s[0] == 0x80 && (req == 6 || req == 0x1a)) || (s[0] == 0xc0 && (req == 0x52 || req == 0x54)) || s[0] & 0xe0 == 0xa0 {
                        self.stats.got_descriptor = rxd;
                    }
                    if s[0] == 0x00 && req == 5 {
                        self.addr = u16::from_le_bytes([s[2], s[3]]) as u8;
                    }
                    self.stats.controls += 1;
                    self.cur = None;
                }
                (SUB_STALL, _) => {
                    let sb = *setup;
                    self.fail(format!("control STALL (setup {sb:02x?})"));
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
            Some(Cur::Streams { n, reject_first, ph, done, rejected, seq }) if t.ep == EP_STREAM && t.dir_in => match (t.sub, *ph) {
                (SUB_NRDY, StPh::Prime) if t.sid == SID_PRIME => *ph = StPh::Erdy,
                (SUB_ERDY, StPh::Erdy) if t.nump > 0 && (1..=*n).contains(&t.sid) => {
                    self.stats.erdy += 1;
                    if *reject_first && rejected.is_none() {
                        // reject the proposal (ACK NoStream); the host starts that stream itself (a host initiated Move Data) once the other streams are done (`step`)
                        *rejected = Some(t.sid);
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq: *seq, nump: 0, sid: SID_NOSTREAM, ..Default::default() }), None);
                    } else if !done.contains(&t.sid) {
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq: *seq, nump: 1, pp: true, sid: t.sid, ..Default::default() }), None);
                        *ph = StPh::Data(t.sid);
                    }
                }
                _ => {}
            },
            Some(Cur::StreamsBurst(j)) if t.ep == EP_STREAM && t.dir_in => match (t.sub, j.ph) {
                (SUB_NRDY, SbPh::Prime) if t.sid == SID_PRIME => j.ph = SbPh::Erdy,
                (SUB_ERDY, SbPh::Erdy | SbPh::Prime) if t.nump > 0 && t.sid == j.sid => {
                    self.stats.erdy += 1;
                    j.ph = SbPh::Data;
                    j.left = j.burst;
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq: j.seq, nump: j.left, pp: true, rty: std::mem::take(&mut j.rty_pending), sid: j.sid, ..Default::default() }), None);
                }
                _ => {}
            },
            Some(Cur::Iso { ph, req, .. }) if t.sub == SUB_PINGRESP && t.ep == EP_ISO && *ph == IsoPh::Ping => {
                *ph = IsoPh::Data;
                let tt = if self.mac.splus() { TT_ISO } else { 0 };
                let nump = self.iso_burst.min(self.iso_pkts);
                *req = nump;
                self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_ISO, dir_in: true, seq: 0, nump, tt, ..Default::default() }), None);
            }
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
            Some(Cur::StreamsBurst(j)) if d.ep == EP_STREAM && d.dir_in && j.ph == SbPh::Data => {
                let (sid, p) = (j.sid, j.got);
                j.dps += 1;
                let total = sin_pkts(sid);
                if bad || d.sid != sid || data != sin_data(sid, p) || d.seq != j.seq || d.eob != (p + 1 == total) {
                    let msg = format!("burst stream {sid}: bad data packet {p} (sid {} seq {} len {} eob {} bad {bad})", d.sid, d.seq, data.len(), d.eob);
                    self.stats.mismatches += 1;
                    self.fail(msg);
                    return;
                }
                let inject = j.retry_at == Some(j.dps);
                if inject {
                    // the host detected an error in the DP (8.12.1.4.4.7): ACK with Retry and the sequence number of the DP to resend; when the DP was the last of the burst and
                    // `retry_end`, the burst ends with Retry (NumP 0, PP 1) and the next burst resends it
                    self.stats.sin_retries += 1;
                    let end = j.retry_end;
                    let nump = if end { 0 } else { j.left };
                    j.rty_pending = end;
                    if end {
                        j.ph = SbPh::BurstEnd;
                        self.stats.sin_bursts += 1;
                    }
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq: j.seq, nump, pp: true, rty: true, sid, ..Default::default() }), None);
                    return;
                }
                j.got += 1;
                j.seq = (j.seq + 1) & 31;
                j.left = j.left.saturating_sub(1);
                self.stats.sin_pkts += 1;
                self.stats.bulk_in_bytes += data.len() as u64;
                let (seq, left, last) = (j.seq, j.left, d.eob);
                self.stream_seq = seq;
                if last {
                    // the terminating ACK (NumP 0, no Retry): the Function Data of the stream was complete
                    self.stats.sin_streams += 1;
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq, nump: 0, rty: self.fault_sin_retry, sid, ..Default::default() }), None);
                    self.cur = None;
                } else if left > 0 {
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq, nump: left, pp: true, sid, ..Default::default() }), None);
                } else {
                    // the burst is complete and the host has buffer space for more: ACK(NumP 0, PP 1) ends it
                    self.stats.sin_bursts += 1;
                    j.ph = SbPh::BurstEnd;
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq, nump: 0, pp: true, sid, ..Default::default() }), None);
                }
            }
            Some(Cur::Streams { n, ph: StPh::Data(c), done, seq, .. }) if d.ep == EP_STREAM && d.dir_in => {
                let c = *c;
                if bad || d.sid != c || data != stream_data(c) || d.seq != *seq {
                    self.stats.mismatches += 1;
                    self.fail(format!("stream {c}: bad data packet (sid {} seq {} len {} bad {bad})", d.sid, d.seq, data.len()));
                    return;
                }
                // the terminating ACK (NumP 0, no Retry): the Function Data of the stream was complete (8.12.1.4.4.6)
                *seq = (*seq + 1) & 31;
                done.push(c);
                self.stats.streams += 1;
                let finished = done.len() as u16 == *n;
                let sq = *seq;
                self.stream_seq = sq;
                self.stats.bulk_in_bytes += data.len() as u64;
                self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq: *seq, nump: 0, sid: c, ..Default::default() }), None);
                if finished {
                    self.cur = None;
                } else if let Some(Cur::Streams { ph, .. }) = self.cur.as_mut() {
                    *ph = StPh::Erdy;
                }
            }
            Some(Cur::Iso { ph: IsoPh::Data, n, got, lpf, req, .. }) if d.ep == EP_ISO && d.dir_in => {
                let p = got.len() as u8;
                let total = self.iso_pkts;
                if bad || d.seq != p || data != iso_data_n(*n, p, total) || (d.eob != (p + 1 == total)) {
                    self.stats.mismatches += 1;
                    let msg = format!("isochronous interval {n}: bad data packet (seq {} lpf {} len {} bad {bad})", d.seq, d.eob, data.len());
                    self.fail(msg);
                    return;
                }
                got.push(data);
                *lpf = d.eob;
                self.stats.bulk_in_bytes += d.len as u64;
                if !d.eob && got.len() as u8 == *req {
                    // the burst asked for is complete and the interval is not: the next ACK TP carries Seq + NumP (8.12.6.1), no PING before it
                    let seq = got.len() as u8;
                    let nump = self.iso_burst.min(total - seq);
                    *req = seq + nump;
                    let tt = if self.mac.splus() { TT_ISO } else { 0 };
                    let wire_seq = if self.fault_iso_seq { seq + 1 } else { seq };
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_ISO, dir_in: true, seq: wire_seq, nump, tt, ..Default::default() }), None);
                }
                if d.eob {
                    // the interval is complete: wait for the next ITP
                    if let Some(Cur::Iso { left, n, ph, got, itps, .. }) = self.cur.as_mut() {
                        *left -= 1;
                        *n += 1;
                        self.stats.iso_intervals += 1;
                        got.clear();
                        *ph = IsoPh::Itp;
                        *itps = self.stats.itps;
                        if *left == 0 {
                            self.cur = None;
                        }
                    }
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
        if self.mac.stats.lb_exits > 0 {
            // a loopback run (the Loopback bit of the host's TS2, `Mac::set_loopback_master`) ends when the Loopback LFPS exit handshake is done
            self.stats.done = true;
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
                Job::StreamsIn { n, reject_first } => {
                    // ACK(Prime, NumP 1, PP 0): Disabled -> Prime Pipe (8.12.1.4.4.2)
                    self.cur = Some(Cur::Streams { n, reject_first, ph: StPh::Prime, done: Vec::new(), rejected: None, seq: self.stream_seq });
                    let nump = if self.fault_prime_nump0 { 0 } else { 1 };
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr: self.addr, ep: EP_STREAM, dir_in: true, nump, sid: SID_PRIME, ..Default::default() }), None);
                }
                Job::StreamsBurst { sid, burst, retry_at, retry_end, defer } => {
                    self.cur = Some(Cur::StreamsBurst(SbJob { sid, burst, ph: SbPh::Prime, got: 0, seq: self.stream_seq, left: 0, dps: 0, retry_at, retry_end, rty_pending: false, defer }));
                    self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr: self.addr, ep: EP_STREAM, dir_in: true, nump: 1, sid: SID_PRIME, ..Default::default() }), None);
                }
                Job::StreamsOut { n, reject_first, defer } => {
                    let ph = if defer { SoPh::Erdy } else { SoPh::PrimeNrdy };
                    self.cur = Some(Cur::StreamsOut(SoJob { n, reject_first, ph, done: Vec::new(), rejected: None, cs: 0, p: 0, progress: vec![0; n as usize] }));
                    // Disabled -> Prime Pipe: DP(Prime, PP 0) with a zero-length payload (a deferred header without payload when `defer`: the device goes to Idle by itself)
                    self.so_ctl_dp(SID_PRIME, defer);
                }
                Job::IsoOut { intervals } => {
                    self.cur = Some(Cur::IsoOut { left: intervals, n: 0, itps: self.stats.itps });
                }
                Job::ExpectIn(v) => {
                    if self.stats.got_descriptor != v {
                        self.stats.mismatches += 1;
                        let got = self.stats.got_descriptor.clone();
                        self.fail(format!("control IN data {got:02x?}, expected {v:02x?}"));
                    }
                }
                Job::IsoIn { intervals } => {
                    self.cur = Some(Cur::Iso { left: intervals, n: 0, ph: IsoPh::Itp, itps: self.stats.itps, got: Vec::new(), lpf: false, req: 0 });
                }
                Job::WaitLink(l) => self.cur = Some(Cur::WaitLink(l)),
                Job::WaitU0 => self.cur = Some(Cur::WaitU0),
                Job::PingBurst(v) => {
                    let n = v.iter().filter(|e| e.3 < 0).count() as u32;
                    self.cur = Some(Cur::Pings { left: v.into(), expect: n, got: 0, start: now });
                }
                Job::InArm => {
                    let a = ack(self.addr, 1, true, self.bulk_in_seq, 1);
                    self.mac.send(a, None);
                }
                Job::Mark(c) => {
                    let last = self.stats.notifications.last().copied();
                    self.stats.marks.push((c, self.stats.got_descriptor.clone(), last));
                }
                Job::WaitErdy => self.cur = Some(Cur::WaitErdy(self.stats.armed_erdy)),
                Job::WaitNotification(n) => self.cur = Some(Cur::WaitNotification(n)),
                Job::GoUx(u) => {
                    self.mac.request_ux(u);
                    self.cur = Some(Cur::Ux(u));
                }
                Job::Delay(n) => self.cur = Some(Cur::Delay(now + n)),
                Job::SetRoute(r) => {
                    // a device that was not enumerated before: no address, and the endpoint sequence numbers start again (9.4.5: a new configuration)
                    // the sequence numbers of the target left are kept (a second device is enumerated later, the first goes on); what is stored for the new route is gone with the device's reset
                    self.seqs.insert((self.mac.tx_route, self.addr), (self.bulk_in_seq, self.bulk_out_seq));
                    self.seqs.retain(|k, _| k.0 != r);
                    self.mac.tx_route = r;
                    self.addr = 0;
                    self.bulk_out_seq = 0;
                    self.bulk_in_seq = 0;
                    self.stream_seq = 0;
                    self.sout_seq = 0;
                }
                Job::SetTarget { route, addr } => {
                    // the bulk sequence numbers belong to the endpoint of one device (or hub): kept for the target left, taken up again when it is the target again (README 7.48)
                    self.seqs.insert((self.mac.tx_route, self.addr), (self.bulk_in_seq, self.bulk_out_seq));
                    let (i, o) = self.seqs.get(&(route, addr)).copied().unwrap_or((0, 0));
                    self.bulk_in_seq = i;
                    self.bulk_out_seq = o;
                    self.mac.tx_route = route;
                    self.addr = addr;
                }
            }
            return;
        }
        if now.saturating_sub(self.cur_since) > self.job_timeout {
            self.fail(format!("job timeout in {:?}", self.cur.as_ref().map(|c| format!("{c:?}").chars().take(160).collect::<String>())));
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
            Cur::Iso { ph, itps, req, .. } => {
                // the service interval starts with the ITP that opens the bus interval; the host pings the endpoint, waits for the PING_RESPONSE, then asks for the data
                if *ph == IsoPh::Itp && self.stats.itps != *itps && self.mac.tx_backlog() == 0 {
                    if self.fault_skip_ping {
                        *ph = IsoPh::Data;
                        let tt = if self.mac.splus() { TT_ISO } else { 0 };
                        let nump = self.iso_burst.min(self.iso_pkts);
                        *req = nump;
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_ISO, dir_in: true, seq: 0, nump, tt, ..Default::default() }), None);
                    } else {
                        *ph = IsoPh::Ping;
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_PING, addr, ep: EP_ISO, dir_in: true, ..Default::default() }), None);
                    }
                    self.cur_since = now;
                }
            }
            Cur::IsoOut { left, n, itps } => {
                // after the ITP that opens the bus interval the host sends the service interval's data packets (no PING, no handshake, 8.12.6.1)
                if self.stats.itps != *itps && self.mac.tx_backlog() == 0 {
                    *itps = self.stats.itps;
                    let tt = if self.mac.splus() { TT_ISO } else { 0 };
                    let total = self.iso_pkts;
                    for p in 0..total {
                        let data = iso_out_data_n(*n, p, total);
                        let seq = if self.fault_iso_out == 1 && p == 1 { 2 } else { p };
                        let eob = if self.fault_iso_out == 2 { false } else { p + 1 == total };
                        let d = Dph { addr, seq, ep: EP_ISO_OUT, dir_in: false, eob, len: data.len() as u16, tt, ..Default::default() };
                        self.mac.send(Pkt::Dp(d), Some(data));
                    }
                    *n += 1;
                    *left -= 1;
                    self.stats.iso_out_intervals += 1;
                    self.cur_since = now;
                    if *left == 0 {
                        self.cur = None;
                    }
                }
            }
            Cur::Streams { n, ph, done, rejected, seq, .. } => {
                // HIMD of the rejected stream: nothing else is Ready any more (every other stream is done) and the pipe is Idle
                if let Some(r) = *rejected {
                    if *ph == StPh::Erdy && done.len() as u16 + 1 == *n && !done.contains(&r) && self.mac.tx_backlog() == 0 {
                        *ph = StPh::Data(r);
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq: *seq, nump: 1, pp: true, sid: r, ..Default::default() }), None);
                    }
                }
            }
            Cur::StreamsBurst(j) => {
                // the next burst: after the burst end the host restarts with an ACK of the stream (or, once, with ACK(Deferred): the link went to U1 / U2 meanwhile)
                if j.ph == SbPh::BurstEnd && self.mac.tx_backlog() == 0 {
                    if j.defer {
                        j.defer = false;
                        j.ph = SbPh::Erdy;
                        self.stats.sin_deferred += 1;
                        self.mac.df_next = true;
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq: j.seq, nump: j.burst, pp: true, sid: j.sid, ..Default::default() }), None);
                    } else {
                        j.ph = SbPh::Data;
                        j.left = j.burst;
                        self.mac.send(Pkt::Tp(Tp { sub: SUB_ACK, addr, ep: EP_STREAM, dir_in: true, seq: j.seq, nump: j.left, pp: true, rty: std::mem::take(&mut j.rty_pending), sid: j.sid, ..Default::default() }), None);
                    }
                }
            }
            Cur::StreamsOut(j) => {
                // HIMD of the rejected stream: nothing else is Ready any more (every other stream is done) and the pipe is Idle
                if let Some(r) = j.rejected {
                    if j.ph == SoPh::Erdy && j.done.len() as u16 + 1 == j.n && !j.done.contains(&r) && self.mac.tx_backlog() == 0 {
                        j.cs = r;
                        j.p = j.progress[r as usize - 1];
                        j.ph = SoPh::Move;
                        let (pk, data) = so_dp(addr, self.sout_seq, r, j.p);
                        self.mac.send(pk, Some(data));
                    }
                }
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
            Cur::Pings { left, expect, got, start } => {
                while let Some(&(route, a, off, seq)) = left.front() {
                    if now < *start + self.mac.cfg.ns(off) {
                        break;
                    }
                    // seq < 0: a PING; else an ACK TP asking for one data packet of the IN endpoint with that sequence number (the answer is not collected: README 7.48)
                    let t = if seq < 0 { Tp { sub: SUB_PING, addr: a, ep: 1, dir_in: true, route, ..Default::default() } } else { Tp { sub: SUB_ACK, addr: a, ep: 1, dir_in: true, nump: 1, seq: seq as u8, route, ..Default::default() } };
                    if !self.mac.send(Pkt::Tp(t), None) {
                        break;
                    }
                    left.pop_front();
                }
                if left.is_empty() && *got >= *expect {
                    self.cur = None;
                }
            }
            Cur::WaitErdy(n) => {
                if self.stats.armed_erdy > *n {
                    self.cur = None;
                }
            }
            Cur::HotReset(n) => {
                if self.mac.stats.hot_resets > *n && self.mac.in_u0() && self.mac.quiescent() {
                    self.stats.hot_resets += 1;
                    self.addr = 0;
                    self.bulk_out_seq = 0;
                    self.bulk_in_seq = 0;
                    self.stream_seq = 0;
                    self.sout_seq = 0;
                    self.cur = None;
                }
            }
            Cur::WarmReset(n) => {
                if self.mac.stats.warm_resets > *n && self.mac.in_u0() && self.mac.quiescent() && self.peer_cap {
                    self.stats.warm_resets += 1;
                    self.addr = 0;
                    self.bulk_out_seq = 0;
                    self.bulk_in_seq = 0;
                    self.stream_seq = 0;
                    self.sout_seq = 0;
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
                let k = usize::from(*n & 15);
                if self.stats.notifications.iter().filter(|x| x.0 == *n).count() as u32 > self.notif_taken[k] {
                    self.notif_taken[k] += 1;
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
