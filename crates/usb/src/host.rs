// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A USB 2.0 host controller model: straight-line `async` code over a [`Bus`] (reset with the high-speed chirp handshake,
//! SOF scheduling, enumeration, control / bulk / interrupt / isochronous transfers with data toggles, retries, NAK / STALL handling,
//! the high-speed PING protocol).

use crate::Ps;
use crate::bus::{Bus, RxMsg, TxReq};
use crate::desc::{EpDesc, EpType, Setup, dtype, parse_endpoints, parse_interfaces};
use crate::xfer::{PktEnd, PktRec, XferRec};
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
    /// Host resume signalling (K) length (spec minimum 20 ms, TDRSMDN; shortened only to make USB-L17 fail).
    pub resume_ps: Ps,
    /// Time the host leaves the device alone after the end of resume (spec minimum 10 ms, TRSMRCY; shortened only to make USB-L20 fail).
    pub resume_recovery_ps: Ps,
    /// How long the host lets the device drive resume K before it takes over (the device drives 1 ms .. 15 ms, TDRSMUP).
    pub takeover_ps: Ps,
    /// After a selective suspend the SOFs continue on the frame grid they had before (Phase-locked SOFs ECN, 7.1.7.7 / 10.2.3); false
    /// restarts the grid at the end of resume (a defect, for the negative run of rule USB-L10).
    pub sof_lock: bool,
    /// Defect for the negative run of rule USB-X12: `bulk_out_term` leaves out the zero-length packet that ends a transfer whose length
    /// is a multiple of wMaxPacketSize (the gap the usbclass bridge used to count).
    pub zlp_omit: bool,
}

impl Default for HostCfg {
    fn default() -> HostCfg {
        HostCfg { retries: 3, nak_limit: 400, hs_capable: true, sof: true, gap_fs: 4.0, gap_hs: 100.0, resp_fs: 4.0, resp_hs: 24.0, reset_ps: 10 * MS, resume_ps: 22 * MS, resume_recovery_ps: 10 * MS + 100 * US, takeover_ps: 2 * MS, sof_lock: true, zlp_omit: false }
    }
}

enum Resp {
    Data { bit: bool, pid: Pid, data: Vec<u8> },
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
    /// The active alternate setting of every interface (SET_INTERFACE, USB 2.0 9.4.10); absent: setting 0.
    pub alts: HashMap<u8, u8>,
    /// Every bulk transfer ended by a short packet, for rule USB-X12 (`usb::xfer::check`).
    pub xfer_log: Vec<XferRec>,
    /// Record every data packet of a non-SETUP transaction in `pkt_log` (off by default).
    pub log_pkts: bool,
    pub pkt_log: Vec<PktRec>,
    sof_t0: Option<Ps>,
    sof_n: u64,
    /// Statistics: transactions, retries (timeouts + corrupted), NAKs, PINGs.
    pub stat_txn: u64,
    pub stat_retry: u64,
    pub stat_nak: u64,
    pub stat_ping: u64,
    pub stat_sof: u64,
    pub stat_nyet: u64,
    /// STALL handshakes received on a non-control endpoint.
    pub stat_stall: u64,
    /// SET_FEATURE(ENDPOINT_HALT) requests issued.
    pub stat_halt: u64,
    pub stat_suspend: u64,
    pub stat_resume: u64,
    pub stat_wakeup: u64,
    /// Bytes written by control OUT data stages.
    pub stat_ctl_w: u64,
    pub stat_intr: u64,
    pub stat_iso_out: u64,
    pub stat_iso_in: u64,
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
            alts: HashMap::new(),
            xfer_log: Vec::new(),
            log_pkts: false,
            pkt_log: Vec::new(),
            sof_t0: None,
            sof_n: 0,
            stat_txn: 0,
            stat_retry: 0,
            stat_nak: 0,
            stat_ping: 0,
            stat_sof: 0,
            stat_nyet: 0,
            stat_stall: 0,
            stat_halt: 0,
            stat_suspend: 0,
            stat_resume: 0,
            stat_wakeup: 0,
            stat_ctl_w: 0,
            stat_intr: 0,
            stat_iso_out: 0,
            stat_iso_in: 0,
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
        self.alts.clear();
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

    /// Restart the SOFs after a selective suspend on the old frame grid: the first SOF at the first grid point after the inter-packet
    /// gap, with the frame number the grid gives it (the frame counter kept running).
    async fn resume_sof(&mut self) {
        let Some(t0) = self.sof_t0 else {
            self.start_sof().await;
            return;
        };
        if !self.cfg.sof {
            return;
        }
        let per = self.sof_period();
        let earliest = self.bus.now() + self.speed().bits_ps(self.gap() as u64 + 1);
        let n = earliest.saturating_sub(t0).div_ceil(per);
        self.sof_n = n;
        self.bus.sleep_until(t0 + n * per).await;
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
        let need = self.speed().bits_f(bits + 2.0 * self.gap());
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
            Parsed::Ok(Packet::Data { pid, data }) => Resp::Data { bit: pid == Pid::Data1, pid, data },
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

    pub async fn ping_until_ack(&mut self, ep: u8) -> Result<(), XferError> {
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
                    // let some bus time pass between polls (a microframe), keeping the SOFs going
                    self.run(125 * US).await;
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

    fn log_pkt(&mut self, ep: u8, dir_in: bool, len: usize, r: Result<(), &XferError>, naks: u32) {
        if !self.log_pkts {
            return;
        }
        let end = match r {
            Ok(()) => PktEnd::Data,
            Err(XferError::Nak) => PktEnd::Nak,
            Err(XferError::Stall) => PktEnd::Stall,
            Err(_) => PktEnd::Timeout,
        };
        let t = self.bus.now();
        self.pkt_log.push(PktRec { ep, dir_in, len, end, naks, t, pid: 0 });
    }

    /// One OUT transfer packet on a bulk / control / interrupt endpoint with toggle, retry, NAK and PING handling.
    async fn out_packet(&mut self, ep: u8, data: &[u8]) -> Result<(), XferError> {
        let n0 = self.stat_nak;
        let r = self.out_packet_inner(ep, data).await;
        let naks = (self.stat_nak - n0) as u32;
        self.log_pkt(ep, false, data.len(), r.as_ref().map(|_| ()), naks);
        r
    }

    async fn out_packet_inner(&mut self, ep: u8, data: &[u8]) -> Result<(), XferError> {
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
                    self.stat_nyet += 1;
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
                Resp::Hs(Pid::Stall) => {
                    self.stat_stall += u64::from(ep != 0);
                    return Err(XferError::Stall);
                }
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
        let n0 = self.stat_nak;
        let r = self.in_packet_inner(ep, max).await;
        let naks = (self.stat_nak - n0) as u32;
        self.log_pkt(ep, true, r.as_ref().map_or(0, Vec::len), r.as_ref().map(|_| ()), naks);
        r
    }

    async fn in_packet_inner(&mut self, ep: u8, max: usize) -> Result<Vec<u8>, XferError> {
        let mut naks = 0;
        let mut tries = 0;
        loop {
            self.stat_txn += 1;
            let bit = *self.tog.get(&(ep, true)).unwrap_or(&false);
            self.token(Pid::In, ep, self.need_bits(max)).await;
            match self.get_resp().await {
                Resp::Data { bit: b, data, .. } => {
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
                Resp::Hs(Pid::Stall) => {
                    self.stat_stall += u64::from(ep != 0);
                    return Err(XferError::Stall);
                }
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
                    self.stat_ctl_w += c.len() as u64;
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

    /// Write `data` to bulk OUT endpoint `ep` as one transfer that is ended by a short packet: when its length is a multiple of the
    /// endpoint's wMaxPacketSize (zero included) a zero-length packet follows the last full one (USB 2.0 5.8.3).
    pub async fn bulk_out_term(&mut self, ep: u8, data: &[u8]) -> Result<(), XferError> {
        let mps = self.ep(ep, false).map(|e| usize::from(e.max_packet)).filter(|&m| m > 0).ok_or(XferError::Protocol("no such endpoint".into()))?;
        let mut pkts = Vec::new();
        for c in data.chunks(mps) {
            self.out_packet(ep, c).await?;
            pkts.push(c.len());
        }
        if data.len().is_multiple_of(mps) && !self.cfg.zlp_omit {
            self.out_packet(ep, &[]).await?;
            pkts.push(0);
        }
        let t = self.bus.now();
        self.xfer_log.push(XferRec { ep, dir_in: false, mps, pkts, delimited: false, t });
        Ok(())
    }

    /// Read one transfer ended by a short packet from bulk IN endpoint `ep`: packets until one is shorter than wMaxPacketSize (a
    /// zero-length packet included). More than `max` bytes (plus one packet) is a protocol error: the loop is bounded.
    pub async fn bulk_in_term(&mut self, ep: u8, max: usize) -> Result<Vec<u8>, XferError> {
        let mps = self.ep(ep, true).map(|e| usize::from(e.max_packet)).filter(|&m| m > 0).ok_or(XferError::Protocol("no such endpoint".into()))?;
        let limit = max / mps + 2;
        let mut got = Vec::new();
        let mut pkts = Vec::new();
        loop {
            if pkts.len() >= limit {
                return Err(XferError::Protocol(format!("a transfer of more than {max} bytes")));
            }
            let d = self.in_packet(ep, mps).await?;
            pkts.push(d.len());
            let short = d.len() < mps;
            got.extend_from_slice(&d);
            if short {
                break;
            }
        }
        let t = self.bus.now();
        self.xfer_log.push(XferRec { ep, dir_in: true, mps, pkts, delimited: false, t });
        Ok(got)
    }

    /// One interrupt IN poll.
    pub async fn interrupt_in(&mut self, ep: u8) -> Result<Vec<u8>, XferError> {
        let e = self.ep(ep, true).ok_or(XferError::Protocol("no such endpoint".into()))?;
        if e.ty != EpType::Interrupt {
            return Err(XferError::Protocol("not an interrupt endpoint".into()));
        }
        self.stat_intr += 1;
        self.in_packet(ep, usize::from(e.max_packet)).await
    }

    /// Write full-size packets to bulk OUT `ep` until the device stops accepting them (NAK, and at high speed the PING that follows a
    /// NYET is NAKed): returns the bytes accepted, which hold the pattern `(i as u8) ^ 0x5a`. The NAK limit is lowered meanwhile.
    pub async fn bulk_fill(&mut self, ep: u8) -> Result<Vec<u8>, XferError> {
        let mps = self.ep(ep, false).map(|e| usize::from(e.max_packet)).ok_or(XferError::Protocol("no such endpoint".into()))?;
        let limit = std::mem::replace(&mut self.cfg.nak_limit, 2);
        let mut sent = Vec::new();
        let r = loop {
            let c: Vec<u8> = (0..mps).map(|i| ((sent.len() + i) as u8) ^ 0x5a).collect();
            match self.out_packet(ep, &c).await {
                Ok(()) => sent.extend_from_slice(&c),
                Err(XferError::Nak) => break Ok(()),
                Err(e) => break Err(e),
            }
            if sent.len() > 64 * 1024 {
                break Err(XferError::Protocol("the device never stops accepting data".into()));
            }
        };
        self.cfg.nak_limit = limit;
        r.map(|()| sent)
    }

    /// One bulk IN poll with a low NAK limit: `Err(Nak)` when the endpoint has nothing to send.
    pub async fn bulk_in_nak(&mut self, ep: u8) -> Result<Vec<u8>, XferError> {
        let limit = std::mem::replace(&mut self.cfg.nak_limit, 2);
        let r = self.bulk_in(ep, 1).await;
        self.cfg.nak_limit = limit;
        r
    }

    /// SET_FEATURE(ENDPOINT_HALT) on endpoint address `ep` (bit 7 = IN).
    pub async fn set_halt(&mut self, ep: u8) -> Result<(), XferError> {
        self.stat_halt += 1;
        self.control(Setup::new(0x02, 3, 0, u16::from(ep), 0), &[]).await.map(|_| ())
    }

    /// CLEAR_FEATURE(ENDPOINT_HALT): the endpoint's data toggle is reset to DATA0 on both sides (9.4.1, 5.8.5).
    pub async fn clear_halt(&mut self, ep: u8) -> Result<(), XferError> {
        self.control(Setup::new(0x02, 1, 0, u16::from(ep), 0), &[]).await?;
        self.tog.remove(&(ep & 0xF, ep & 0x80 != 0));
        Ok(())
    }

    /// Reset the host's data toggle of endpoint address `ep` (bit 7 = IN) to DATA0 without any bus traffic (a host controller does
    /// this on its own on a Reset Endpoint command; added for the usbhc models).
    pub fn clear_toggle(&mut self, ep: u8) {
        self.tog.remove(&(ep & 0xF, ep & 0x80 != 0));
        self.tog.remove(&((ep & 0xF) | 0x40, false));
    }

    /// GET_STATUS of an endpoint (bit 0 = halted).
    pub async fn endpoint_status(&mut self, ep: u8) -> Result<u16, XferError> {
        let d = self.control(Setup::new(0x82, 0, 0, u16::from(ep), 2), &[]).await?;
        if d.len() != 2 {
            return Err(XferError::Protocol("GET_STATUS length".into()));
        }
        Ok(u16::from(d[0]) | (u16::from(d[1]) << 8))
    }

    /// SET_INTERFACE(0, alt): the data toggles of the interface's endpoints are initialised (9.1.1.5).
    pub async fn set_interface(&mut self, alt: u8) -> Result<(), XferError> {
        self.set_interface_n(0, alt).await
    }

    /// SET_INTERFACE(`iface`, `alt`) (9.4.10): the data toggles of the endpoints of that interface setting are initialised on the host
    /// side (9.1.1.5), those of the other interfaces continue, and the endpoint table follows the active alternate settings.
    pub async fn set_interface_n(&mut self, iface: u8, alt: u8) -> Result<(), XferError> {
        self.control(Setup::new(0x01, 11, u16::from(alt), u16::from(iface), 0), &[]).await?;
        let settings = parse_interfaces(&self.cfg_desc).unwrap_or_default();
        if let Some((_, _, eps)) = settings.iter().find(|(i, a, _)| *i == iface && *a == alt) {
            for e in eps {
                self.clear_toggle(e.address);
            }
        } else {
            self.tog.retain(|(ep, _), _| *ep & 0x3F == 0);
        }
        self.alts.insert(iface, alt);
        self.refresh_endpoints(&settings);
        Ok(())
    }

    /// The endpoint table: the endpoints of the active alternate setting of every interface.
    fn refresh_endpoints(&mut self, settings: &[crate::desc::IfSetting]) {
        let alts = &self.alts;
        let eps: Vec<EpDesc> = settings.iter().filter(|(i, a, _)| alts.get(i).copied().unwrap_or(0) == *a).flat_map(|(_, _, e)| e.iter().copied()).collect();
        if !eps.is_empty() {
            self.endpoints = eps;
        }
    }

    /// Write `data` to the device's vendor register file (control OUT data stage, vendor request 0x10).
    pub async fn vendor_write(&mut self, data: &[u8]) -> Result<(), XferError> {
        self.control(Setup::new(0x40, 0x10, 0, 0, data.len() as u16), data).await.map(|_| ())
    }

    /// Read `len` bytes of the vendor register file back (control IN data stage, vendor request 0x11).
    pub async fn vendor_read(&mut self, len: usize) -> Result<Vec<u8>, XferError> {
        self.control(Setup::new(0xC0, 0x11, 0, 0, len as u16), &[]).await
    }

    /// An isochronous OUT transaction: token and DATA0, no handshake, no retry (8.5.5).
    /// The wMaxPacketSize of an isochronous endpoint split into the packet size and the transactions a microframe may carry (USB 2.0 9.6.6
    /// Table 9-14: bits 12..11 are the additional transactions of a high-speed endpoint; at low and full speed there are none).
    fn iso_geometry(&self, ep: u8, is_in: bool) -> (usize, usize) {
        let raw = self.ep(ep, is_in).map_or(64, |e| e.max_packet);
        let extra = if self.speed() == Speed::Hs { usize::from((raw >> 11) & 3) } else { 0 };
        (usize::from(raw & 0x7FF), extra.min(2) + 1)
    }

    /// An isochronous OUT service interval. A high-speed endpoint with additional transactions gets as many transactions as the data
    /// needs (not more than the descriptor allows, USB 2.0 5.9.2), each of at most wMaxPacketSize bytes, with the data PIDs of Figure 5-12:
    /// DATA0 for one transaction, MDATA and DATA1 for two, MDATA, MDATA and DATA2 for three.
    pub async fn iso_out(&mut self, ep: u8, data: &[u8]) {
        let (size, max_tr) = self.iso_geometry(ep, false);
        let n = if size == 0 { 1 } else { data.len().div_ceil(size).clamp(1, max_tr) };
        let chunk = if n == 1 { data.len().max(1) } else { size };
        let mut at = 0;
        for k in 0..n {
            let end = if k + 1 == n { data.len() } else { (at + chunk).min(data.len()) };
            let part = data.get(at..end).unwrap_or(&[]);
            let pid = if k + 1 < n {
                Pid::MData
            } else {
                match n {
                    1 => Pid::Data0,
                    2 => Pid::Data1,
                    _ => Pid::Data2,
                }
            };
            self.token(Pid::Out, ep, self.need_bits(part.len())).await;
            let d = Packet::data(pid, part);
            self.send_pkt(&d, self.gap()).await;
            self.stat_iso_out += 1;
            if self.log_pkts {
                let t = self.bus.now();
                self.pkt_log.push(PktRec { ep, dir_in: false, len: part.len(), end: PktEnd::Iso, naks: 0, t, pid: pid as u8 });
            }
            at = end;
        }
    }

    /// An isochronous IN service interval: the data (None if the endpoint did not answer or the packet was corrupted). On a high-speed
    /// endpoint with additional transactions the first data PID tells how many transactions the endpoint needs: DATA2 three, DATA1 two,
    /// DATA0 one; the host issues the following IN tokens until DATA0 (USB 2.0 5.9.2) and returns the concatenated data.
    pub async fn iso_in(&mut self, ep: u8) -> Option<Vec<u8>> {
        let (size, max_tr) = self.iso_geometry(ep, true);
        let mut out: Vec<u8> = Vec::new();
        for k in 0..max_tr {
            self.token(Pid::In, ep, self.need_bits(size)).await;
            match self.get_resp().await {
                Resp::Data { data, pid, .. } => {
                    self.stat_iso_in += 1;
                    if self.log_pkts {
                        let t = self.bus.now();
                        self.pkt_log.push(PktRec { ep, dir_in: true, len: data.len(), end: PktEnd::Iso, naks: 0, t, pid: pid as u8 });
                    }
                    out.extend(data);
                    // DATA2 announces two more transactions, DATA1 one, DATA0 none; a PID the sequence does not allow ends the microframe
                    let left = match pid {
                        Pid::Data2 => 2,
                        Pid::Data1 => 1,
                        _ => 0,
                    };
                    if left == 0 || k + 1 >= max_tr || left > max_tr - 1 - k {
                        break;
                    }
                }
                _ => {
                    if k == 0 {
                        return None;
                    }
                    break;
                }
            }
        }
        Some(out)
    }

    // ---------------------------------------------------------------------------------------------------------------
    // suspend and resume (7.1.7.6, 7.1.7.7)
    // ---------------------------------------------------------------------------------------------------------------

    /// Suspend: stop the SOFs and leave the bus idle for `dur` (a device enters the suspended state after 3 ms of idle).
    pub async fn suspend(&mut self, dur: Ps) {
        // the frame timer keeps running (Phase-locked SOFs ECN): `sof_t0` stays, the SOFs just stop
        if !self.cfg.sof_lock {
            self.sof_t0 = None;
        }
        self.stat_suspend += 1;
        let t = self.bus.now() + dur;
        self.bus.sleep_until(t).await;
    }

    /// Host-initiated resume: K for `resume_ps` (>= 20 ms), then the end of resume.
    pub async fn resume(&mut self) {
        self.bus.drive(Line::K).await;
        let t = self.bus.now() + self.cfg.resume_ps;
        self.bus.sleep_until(t).await;
        self.end_resume().await;
    }

    /// The end of resume signalling: a low-speed EOP (SE0 for two low-speed bit times), then idle (a high-speed device returns to
    /// high speed); the SOFs restart at once and the host leaves the device alone for TRSMRCY.
    async fn end_resume(&mut self) {
        self.bus.drive_resume_eop().await;
        let t = self.bus.now() + Speed::Ls.bits_ps(2);
        self.bus.sleep_until(t).await;
        self.bus.drive(Line::Idle).await;
        self.stat_resume += 1;
        self.resume_sof().await;
        let dur = self.cfg.resume_recovery_ps;
        self.run(dur).await;
    }

    /// Wait until `deadline` for the device to drive resume K (remote wakeup). When it does, let it drive for `takeover_ps`, then
    /// drive K itself for `resume_ps` and end the resume. Returns whether the device woke the bus.
    pub async fn wait_remote_wakeup(&mut self, deadline: Ps) -> bool {
        loop {
            match self.bus.line_change(deadline).await {
                Some(Line::K) => break,
                Some(_) => continue,
                None => return false,
            }
        }
        self.stat_wakeup += 1;
        let t = self.bus.now() + self.cfg.takeover_ps;
        self.bus.sleep_until(t).await;
        self.bus.drive(Line::K).await;
        let t = self.bus.now() + self.cfg.resume_ps;
        self.bus.sleep_until(t).await;
        self.end_resume().await;
        true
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
        self.alts.clear();
        let settings = parse_interfaces(&self.cfg_desc).unwrap_or_default();
        self.refresh_endpoints(&settings);
        self.control(Setup::set_configuration(1), &[]).await?;
        self.tog.clear();
        Ok(speed)
    }
}
