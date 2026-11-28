// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A USB 2.0 host controller model: straight-line `async` code over a [`Bus`] (reset with the high-speed chirp handshake,
//! SOF scheduling, enumeration, control / bulk / interrupt / isochronous transfers with data toggles, retries, NAK / STALL handling,
//! the high-speed PING protocol).

use crate::Ps;
use crate::bus::{Bus, RxMsg, TxReq};
use crate::desc::{EpDesc, EpType, Setup, dtype, parse_endpoints};
use crate::line::{Line, Speed, TxOpts};
use crate::pkt::{Packet, Parsed, Pid};
use std::collections::HashMap;

const US: Ps = 1_000_000;
const MS: Ps = 1_000_000_000;

/// Why a transfer failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XferError {
    /// No (valid) response after all retries.
    Timeout,
    Stall,
    /// The NAK limit was reached.
    Nak,
    Protocol(String),
}

/// Host controller configuration.
#[derive(Clone, Debug)]
pub struct HostCfg {
    /// Attempts per transaction on timeout / corrupted response (1 + retries).
    pub retries: u32,
    /// NAKs tolerated per transaction before giving up (bounded: a stuck device ends the run with an error).
    pub nak_limit: u32,
    /// Try the high-speed chirp handshake.
    pub hs_capable: bool,
    pub sof: bool,
    /// Bit times between two host packets (token to data); FS 4, HS 100 (>= 88, 7.1.18.2) (defined here).
    pub gap_fs: f64,
    pub gap_hs: f64,
    /// Bit times before the host's handshake after device data; FS 4 (<= 7.5), HS 24 (<= 192) (defined here).
    pub resp_fs: f64,
    pub resp_hs: f64,
    /// Reset length (spec value 10 ms, TDRST).
    pub reset_ps: Ps,
}

impl Default for HostCfg {
    fn default() -> HostCfg {
        HostCfg { retries: 3, nak_limit: 400, hs_capable: true, sof: true, gap_fs: 4.0, gap_hs: 100.0, resp_fs: 4.0, resp_hs: 24.0, reset_ps: 10 * MS }
    }
}

enum Resp {
    Data { bit: bool, data: Vec<u8> },
    Hs(Pid),
    None,
    Bad,
}

/// The host controller.
pub struct Host<B: Bus> {
    pub bus: B,
    pub cfg: HostCfg,
    pub addr: u8,
    pub mps0: usize,
    pub dev_desc: Vec<u8>,
    pub cfg_desc: Vec<u8>,
    pub endpoints: Vec<EpDesc>,
    tog: HashMap<(u8, bool), bool>,
    sof_t0: Option<Ps>,
    sof_n: u64,
    /// Statistics: transactions, retries (timeouts + corrupted), NAKs, PINGs.
    pub stat_txn: u64,
    pub stat_retry: u64,
    pub stat_nak: u64,
    pub stat_ping: u64,
    pub stat_sof: u64,
}

impl<B: Bus> Host<B> {
    pub fn new(bus: B, cfg: HostCfg) -> Host<B> {
        Host {
            bus,
            cfg,
            addr: 0,
            mps0: 8,
            dev_desc: Vec::new(),
            cfg_desc: Vec::new(),
            endpoints: Vec::new(),
            tog: HashMap::new(),
            sof_t0: None,
            sof_n: 0,
            stat_txn: 0,
            stat_retry: 0,
            stat_nak: 0,
            stat_ping: 0,
            stat_sof: 0,
        }
    }

    fn speed(&self) -> Speed {
        self.bus.speed()
    }

    fn gap(&self) -> f64 {
        if self.speed() == Speed::Hs { self.cfg.gap_hs } else { self.cfg.gap_fs }
    }

    fn resp_gap(&self) -> f64 {
        if self.speed() == Speed::Hs { self.cfg.resp_hs } else { self.cfg.resp_fs }
    }

    fn window(&self) -> f64 {
        // the host waits for the maximum timeout of 7.1.19: 18 bit times (FS / LS), 816 (HS)
        if self.speed() == Speed::Hs { 816.0 } else { 18.0 }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // reset and SOF scheduling
    // ---------------------------------------------------------------------------------------------------------------

    /// Bus reset with the high-speed detection handshake (7.1.7.5). Returns the speed the bus runs at afterwards.
    pub async fn reset(&mut self) -> Speed {
        let t0 = self.bus.now();
        self.sof_t0 = None;
        self.addr = 0;
        self.tog.clear();
        self.bus.drive(Line::Se0).await;
        let mut chirp = false;
        if self.cfg.hs_capable {
            // the device chirp K starts after 2.5 us .. 3 ms and ends 1 ms .. 7 ms after T0
            loop {
                match self.bus.line_change(t0 + 6 * MS).await {
                    Some(Line::K) => {
                        chirp = true;
                        break;
                    }
                    Some(_) => continue,
                    None => break,
                }
            }
            if chirp && self.bus.line_change(t0 + 7 * MS + 200 * US).await.is_none() {
                chirp = false; // a chirp that never ends: not a device we can negotiate with
            }
        }
        let end = t0 + self.cfg.reset_ps;
        if chirp {
            // alternate chirp K / J of 50 us (40-60 us), ending 250 us (100-500 us) before the end of reset
            let stop = end - 250 * US;
            let mut st = Line::K;
            while self.bus.now() + 50 * US <= stop {
                self.bus.drive(st).await;
                let t = self.bus.now() + 50 * US;
                self.bus.sleep_until(t).await;
                st = if st == Line::K { Line::J } else { Line::K };
            }
            self.bus.drive(Line::Se0).await;
        }
        self.bus.sleep_until(end).await;
        self.bus.drive(Line::Idle).await;
        self.bus.speed()
    }

    /// Start sending SOF packets now; one per (micro)frame from here on.
    pub async fn start_sof(&mut self) {
        if !self.cfg.sof {
            return;
        }
        // the first SOF waits out the inter-packet gap, so that the frame grid starts at the SOF's own SYNC
        let t0 = self.bus.now() + self.speed().bits_ps(self.gap() as u64 + 1);
        self.bus.sleep_until(t0).await;
        self.sof_t0 = Some(t0);
        self.sof_n = 0;
        self.send_sof().await;
    }

    fn sof_period(&self) -> Ps {
        if self.speed() == Speed::Hs { 125 * US } else { MS }
    }

    async fn send_sof(&mut self) {
        let n = self.sof_n;
        let frame = if self.speed() == Speed::Hs { (n / 8) & 0x7FF } else { n & 0x7FF } as u16;
        let g = self.gap();
        let req = TxReq { bytes: Packet::Sof { frame }.to_bytes(), gap_bits: g, opts: TxOpts::default(), note: format!("SOF {frame}") };
        self.bus.send(req).await;
        self.sof_n += 1;
        self.stat_sof += 1;
    }

    /// Make room for a transaction of about `bits` bit times before the next SOF (sending SOFs that are due).
    async fn ensure_sof(&mut self, bits: f64) {
        let Some(t0) = self.sof_t0 else { return };
        let need = (self.speed().bits_ps(1000) as f64 * (bits + 2.0 * self.gap()) / 1000.0) as Ps;
        loop {
            let due = t0 + self.sof_n * self.sof_period();
            let now = self.bus.now();
            if now + need <= due {
                break;
            }
            if now < due {
                self.bus.sleep_until(due).await;
            }
            self.send_sof().await;
        }
    }

    /// Let `dur` pass, sending SOFs.
    pub async fn run(&mut self, dur: Ps) {
        let end = self.bus.now() + dur;
        loop {
            if let Some(t0) = self.sof_t0 {
                let due = t0 + self.sof_n * self.sof_period();
                if due <= end {
                    if self.bus.now() < due {
                        self.bus.sleep_until(due).await;
                    }
                    self.send_sof().await;
                    continue;
                }
            }
            break;
        }
        self.bus.sleep_until(end).await;
    }

    fn need_bits(&self, bytes: usize) -> f64 {
        if self.speed() == Speed::Hs { 1500.0 + 9.0 * bytes as f64 } else { 260.0 + 9.0 * bytes as f64 }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // transactions
    // ---------------------------------------------------------------------------------------------------------------

    async fn send_pkt(&mut self, p: &Packet, gap: f64) -> Ps {
        self.bus.send(TxReq { bytes: p.to_bytes(), gap_bits: gap, opts: TxOpts::default(), note: p.describe() }).await
    }

    async fn token(&mut self, pid: Pid, ep: u8, bits: f64) {
        self.ensure_sof(bits).await;
        let p = Packet::token(pid, self.addr, ep);
        self.send_pkt(&p, self.gap_after_last()).await;
    }

    fn gap_after_last(&self) -> f64 {
        self.gap()
    }

    async fn get_resp(&mut self) -> Resp {
        let w = self.window();
        let Some(m) = self.bus.recv(w).await else { return Resp::None };
        self.classify(m).await
    }

    async fn classify(&mut self, m: RxMsg) -> Resp {
        if m.line_error {
            self.after_bad().await;
            return Resp::Bad;
        }
        match m.parsed {
            Parsed::Ok(Packet::Data { pid, data }) => Resp::Data { bit: pid == Pid::Data1, data },
            Parsed::Ok(Packet::Handshake(h)) => Resp::Hs(h),
            _ => {
                self.after_bad().await;
                Resp::Bad
            }
        }
    }

    /// After a corrupted packet the host waits 16 bit times of idle (false EOP, 8.7.3); at high speed it waits for the idle state.
    async fn after_bad(&mut self) {
        if self.speed() != Speed::Hs {
            self.bus.idle_bits(16.0).await;
        }
    }

    async fn setup_txn(&mut self, s: &Setup) -> Result<(), XferError> {
        for attempt in 0..=self.cfg.retries {
            self.stat_txn += 1;
            self.token(Pid::Setup, 0, self.need_bits(8)).await;
            let d = Packet::data(Pid::Data0, &s.bytes());
            self.send_pkt(&d, self.gap()).await;
            match self.get_resp().await {
                Resp::Hs(Pid::Ack) => {
                    self.tog.insert((0, false), true);
                    self.tog.insert((0, true), true);
                    return Ok(());
                }
                Resp::Hs(Pid::Stall) => return Err(XferError::Stall),
                _ => {
                    self.stat_retry += u64::from(attempt < self.cfg.retries);
                }
            }
        }
        Err(XferError::Timeout)
    }

    async fn ping_until_ack(&mut self, ep: u8) -> Result<(), XferError> {
        let mut naks = 0;
        let mut tries = 0;
        loop {
            self.stat_ping += 1;
            self.token(Pid::Ping, ep, self.need_bits(0)).await;
            match self.get_resp().await {
                Resp::Hs(Pid::Ack) => return Ok(()),
                Resp::Hs(Pid::Nak) => {
                    naks += 1;
                    self.stat_nak += 1;
                    if naks > self.cfg.nak_limit {
                        return Err(XferError::Nak);
                    }
                    // let some bus time pass between polls (a microframe)
                    let t = self.bus.now() + 125 * US;
                    self.bus.sleep_until(t).await;
                }
                Resp::Hs(Pid::Stall) => return Err(XferError::Stall),
                _ => {
                    tries += 1;
                    self.stat_retry += 1;
                    if tries > self.cfg.retries {
                        return Err(XferError::Timeout);
                    }
                }
            }
        }
    }

    /// One OUT transfer packet on a bulk / control / interrupt endpoint with toggle, retry, NAK and PING handling.
    async fn out_packet(&mut self, ep: u8, data: &[u8]) -> Result<(), XferError> {
        let mut naks = 0;
        let mut tries = 0;
        let mut ping_first = self.tog.remove(&(ep | 0x40, false)).unwrap_or(false);
        loop {
            if ping_first && self.speed() == Speed::Hs {
                self.ping_until_ack(ep).await?;
                ping_first = false;
            }
            self.stat_txn += 1;
            let bit = *self.tog.get(&(ep, false)).unwrap_or(&false);
            self.token(Pid::Out, ep, self.need_bits(data.len())).await;
            let d = Packet::data(if bit { Pid::Data1 } else { Pid::Data0 }, data);
            self.send_pkt(&d, self.gap()).await;
            match self.get_resp().await {
                Resp::Hs(Pid::Ack) => {
                    self.tog.insert((ep, false), !bit);
                    return Ok(());
                }
                Resp::Hs(Pid::Nyet) => {
                    // accepted, but the next packet needs a PING first (8.5.1)
                    self.tog.insert((ep, false), !bit);
                    self.tog.insert((ep | 0x40, false), true);
                    return Ok(());
                }
                Resp::Hs(Pid::Nak) => {
                    naks += 1;
                    self.stat_nak += 1;
                    if naks > self.cfg.nak_limit {
                        return Err(XferError::Nak);
                    }
                    ping_first = true;
                    if self.speed() != Speed::Hs {
                        let t = self.bus.now() + self.speed().bits_ps(200);
                        self.bus.sleep_until(t).await;
                    }
                }
                Resp::Hs(Pid::Stall) => return Err(XferError::Stall),
                _ => {
                    tries += 1;
                    self.stat_retry += 1;
                    if tries > self.cfg.retries {
                        return Err(XferError::Timeout);
                    }
                }
            }
        }
    }

    /// One IN transfer packet: returns the data of the packet.
    async fn in_packet(&mut self, ep: u8, max: usize) -> Result<Vec<u8>, XferError> {
        let mut naks = 0;
        let mut tries = 0;
        loop {
            self.stat_txn += 1;
            let bit = *self.tog.get(&(ep, true)).unwrap_or(&false);
            self.token(Pid::In, ep, self.need_bits(max)).await;
            match self.get_resp().await {
                Resp::Data { bit: b, data } => {
                    // ACK even a repeated packet (a lost ACK, 8.6.4); the data is only used when the toggle matched
                    let g = self.resp_gap();
                    self.send_pkt(&Packet::Handshake(Pid::Ack), g).await;
                    if b == bit {
                        self.tog.insert((ep, true), !bit);
                        return Ok(data);
                    }
                    // a repeated packet is dropped; a device that never advances its toggle ends the transfer with an error
                    tries += 1;
                    self.stat_retry += 1;
                    if tries > self.cfg.retries {
                        return Err(XferError::Protocol("data toggle never advanced".into()));
                    }
                }
                Resp::Hs(Pid::Nak) => {
                    naks += 1;
                    self.stat_nak += 1;
                    if naks > self.cfg.nak_limit {
                        return Err(XferError::Nak);
                    }
                    let t = self.bus.now() + self.speed().bits_ps(if self.speed() == Speed::Hs { 1000 } else { 200 });
                    self.bus.sleep_until(t).await;
                }
                Resp::Hs(Pid::Stall) => return Err(XferError::Stall),
                _ => {
                    tries += 1;
                    self.stat_retry += 1;
                    if tries > self.cfg.retries {
                        return Err(XferError::Timeout);
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // transfers
    // ---------------------------------------------------------------------------------------------------------------

    /// A control transfer: setup, data stage (`out` for host-to-device requests), status. Returns the data read.
    pub async fn control(&mut self, s: Setup, out: &[u8]) -> Result<Vec<u8>, XferError> {
        self.setup_txn(&s).await?;
        let mut got = Vec::new();
        let mps = self.mps0.max(1);
        if s.w_length > 0 {
            if s.dir_in() {
                while got.len() < usize::from(s.w_length) {
                    let d = self.in_packet(0, mps).await?;
                    let short = d.len() < mps;
                    got.extend_from_slice(&d);
                    if short {
                        break;
                    }
                }
            } else {
                for c in out.chunks(mps) {
                    self.out_packet(0, c).await?;
                }
            }
        }
        // status stage: zero-length DATA1 in the opposite direction
        if s.w_length > 0 && s.dir_in() {
            self.tog.insert((0, false), true);
            self.out_packet(0, &[]).await?;
        } else {
            self.tog.insert((0, true), true);
            let d = self.in_packet(0, 0).await?;
            if !d.is_empty() {
                return Err(XferError::Protocol("status stage data".into()));
            }
        }
        Ok(got)
    }

    fn ep(&self, number: u8, is_in: bool) -> Option<EpDesc> {
        self.endpoints.iter().copied().find(|e| e.number() == number && e.is_in() == is_in)
    }

    /// Write `data` to bulk OUT endpoint `ep` (packets of the endpoint's wMaxPacketSize).
    pub async fn bulk_out(&mut self, ep: u8, data: &[u8]) -> Result<(), XferError> {
        let mps = self.ep(ep, false).map(|e| usize::from(e.max_packet)).ok_or(XferError::Protocol("no such endpoint".into()))?;
        for c in data.chunks(mps) {
            self.out_packet(ep, c).await?;
        }
        Ok(())
    }

    /// Read `len` bytes from bulk IN endpoint `ep` (stops early on a short packet).
    pub async fn bulk_in(&mut self, ep: u8, len: usize) -> Result<Vec<u8>, XferError> {
        let mps = self.ep(ep, true).map(|e| usize::from(e.max_packet)).ok_or(XferError::Protocol("no such endpoint".into()))?;
        let mut got = Vec::new();
        while got.len() < len {
            let d = self.in_packet(ep, mps).await?;
            let short = d.len() < mps;
            got.extend_from_slice(&d);
            if short {
                break;
            }
        }
        Ok(got)
    }

    /// One interrupt IN poll.
    pub async fn interrupt_in(&mut self, ep: u8) -> Result<Vec<u8>, XferError> {
        let e = self.ep(ep, true).ok_or(XferError::Protocol("no such endpoint".into()))?;
        if e.ty != EpType::Interrupt {
            return Err(XferError::Protocol("not an interrupt endpoint".into()));
        }
        self.in_packet(ep, usize::from(e.max_packet)).await
    }

    /// An isochronous OUT transaction: token and DATA0, no handshake, no retry (8.5.5).
    pub async fn iso_out(&mut self, ep: u8, data: &[u8]) {
        self.token(Pid::Out, ep, self.need_bits(data.len())).await;
        let d = Packet::data(Pid::Data0, data);
        self.send_pkt(&d, self.gap()).await;
    }

    /// An isochronous IN transaction: the data (None if the endpoint did not answer or the packet was corrupted).
    pub async fn iso_in(&mut self, ep: u8) -> Option<Vec<u8>> {
        let mps = self.ep(ep, true).map(|e| usize::from(e.max_packet)).unwrap_or(64);
        self.token(Pid::In, ep, self.need_bits(mps)).await;
        match self.get_resp().await {
            Resp::Data { data, .. } => Some(data),
            _ => None,
        }
    }

    /// Enumerate (9.1.2): reset, GET_DESCRIPTOR, SET_ADDRESS, GET_DESCRIPTOR x3, SET_CONFIGURATION.
    pub async fn enumerate(&mut self, new_addr: u8) -> Result<Speed, XferError> {
        let speed = self.reset().await;
        self.start_sof().await;
        // reset recovery: the host leaves the device alone for 10 ms (TRSTRCY), sending SOFs
        self.run(10 * MS + 100 * US).await;
        self.mps0 = if speed == Speed::Hs { 64 } else { 8 };
        let d = self.control(Setup::get_descriptor(dtype::DEVICE, 0, 8), &[]).await?;
        if d.len() < 8 || d[1] != dtype::DEVICE {
            return Err(XferError::Protocol("bad device descriptor".into()));
        }
        self.mps0 = usize::from(d[7]).max(8);
        self.control(Setup::set_address(new_addr), &[]).await?;
        self.addr = new_addr;
        self.tog.clear();
        self.run(2 * MS + 100 * US).await; // SET_ADDRESS recovery interval (9.2.6.3)
        self.dev_desc = self.control(Setup::get_descriptor(dtype::DEVICE, 0, 18), &[]).await?;
        let c9 = self.control(Setup::get_descriptor(dtype::CONFIGURATION, 0, 9), &[]).await?;
        if c9.len() < 9 {
            return Err(XferError::Protocol("short configuration descriptor".into()));
        }
        let total = u16::from(c9[2]) | (u16::from(c9[3]) << 8);
        self.cfg_desc = self.control(Setup::get_descriptor(dtype::CONFIGURATION, 0, total), &[]).await?;
        self.endpoints = parse_endpoints(&self.cfg_desc).ok_or(XferError::Protocol("bad configuration descriptor".into()))?;
        self.control(Setup::set_configuration(1), &[]).await?;
        self.tog.clear();
        Ok(speed)
    }
}
