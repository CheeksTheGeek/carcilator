// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL.cachemem link layer endpoint for 68B Flit mode (CXL 4.0 4.2): flit packing with rollover, credits, link layer initialisation, Ack accounting, the Link
//! Layer Retry Buffer and the local / remote retry state machines. One endpoint is the transmitter and the receiver of one side of the link.

use crate::flit68::*;
use crate::msg::{Kind, Msg};
use std::collections::VecDeque;

/// Credit counters saturate here (4.2.7: "the credit counters at the sender be saturating"; the value is defined here).
pub const CREDIT_MAX: u32 = 255;

/// Local retry state machine (4.2.8.5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lrsm {
    Normal,
    LlrReq,
    Idle,
    PhyReinit,
    Abort,
}

/// Remote retry state machine (4.2.8.5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rrsm {
    Normal,
    LlrAck,
}

/// Initialisation of the link layer (4.2.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitSt {
    WaitRx,
    SendParam,
    WaitParam,
    Done,
}

/// Configuration of an endpoint.
#[derive(Clone, Debug)]
pub struct LlCfg {
    /// Direction the endpoint transmits: `Dn` (host: H2D / M2S) or `Up` (device: D2H / S2M).
    pub tx_dir: Dir,
    /// LLR Wrap Value of this endpoint's Retry Buffer (entries - 1); at least 21 (22 entries: 16 + 4 + 2, 4.2.8.1).
    pub llr_wrap: u8,
    /// Credits this endpoint advertises (its receive queue sizes): [cache, mem] x [req, data, rsp].
    pub rx_credits: [[u32; 3]; 2],
    pub cache: bool,
    pub mem: bool,
    /// Ack Force Threshold (Table 8-110): pending Acks that force an LLCRD (recommended >= 16, 4.2.8.2).
    pub ack_force: u32,
    /// Ack or CRD Flush Retimer: flit times with credits / Acks pending before an LLCRD is forced.
    pub flush_timer: u32,
    /// TIMEOUT of the local retry state machine in transmitted flits (suggested >= 4096, defined here).
    pub timeout: u32,
    /// MAX_NUM_RETRY and MAX_NUM_PHY_REINIT (suggested >= Ah, defined here).
    pub max_num_retry: u8,
    pub max_phy_reinit: u8,
}

impl LlCfg {
    pub fn new(tx_dir: Dir) -> LlCfg {
        LlCfg { tx_dir, llr_wrap: 31, rx_credits: [[16, 16, 16], [16, 16, 16]], cache: true, mem: true, ack_force: 16, flush_timer: 64, timeout: 4096, max_num_retry: 10, max_phy_reinit: 10 }
    }
}

/// Fault knobs: each makes the endpoint break one rule (fault runs and negative tests).
#[derive(Clone, Debug, Default)]
pub struct LlFaults {
    pub protocol_before_init: bool,
    pub ak_early: bool,
    pub ignore_credits: bool,
    pub frame_count: Option<u8>,
    pub ack_wrong_eseq: bool,
    pub no_retry_ack: bool,
    pub init_twice: bool,
    pub init_wrap: Option<u8>,
    pub bad_crc_next: bool,
    /// Viral is raised but no CRC error is forced (VR1).
    pub viral_no_crc: bool,
    /// The RETRY.Ack omits the viral status (VR2).
    pub viral_ack_missing: bool,
    pub rsvd_bit: bool,
    pub no_retry_req: bool,
    pub req_stuck: bool,
    pub ignore_free_buf: bool,
    pub never_force: bool,
    pub replay_wrong: bool,
    pub bad_sz: bool,
    pub no_timeout_resend: bool,
}

/// A flit handed to the PHY.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TxFlit {
    pub bytes: [u8; 66],
    /// The flit enters the retry buffer.
    pub retryable: bool,
    pub replay: bool,
    pub all_data: bool,
}

#[derive(Clone, Debug)]
struct PendData {
    msg: Msg,
    chunks: Vec<[u8; 16]>,
    need: usize,
}

#[derive(Clone, Debug, Default)]
pub struct LlStats {
    pub tx_protocol: u64,
    pub tx_all_data: u64,
    pub tx_llcrd: u64,
    pub tx_replays: u64,
    pub rx_errors: u64,
    pub rx_msgs: u64,
    pub retries: u64,
}

fn qi(k: Kind) -> usize {
    k as usize
}

/// The transmit formats the packer uses (single data header only; MDH formats are accepted by the receiver but not generated).
fn pref_h(dir: Dir) -> &'static [u8] {
    match dir {
        Dir::Dn => &[0, 1, 2, 4, 5],
        Dir::Up => &[0, 3, 1],
    }
}

fn pref_g(dir: Dir) -> &'static [u8] {
    match dir {
        Dir::Dn => &[2, 4, 5, 1],
        Dir::Up => &[2, 4, 1, 5],
    }
}

/// One endpoint.
#[derive(Clone, Debug)]
pub struct Ll {
    /// Link IDE (`ide`): the transmit and receive halves, the messages held back in Containment mode until their MAC epoch is verified, a pending key refresh.
    pub ide_tx: Option<crate::ide::IdeTx>,
    pub ide_rx: Option<crate::ide::IdeRx>,
    /// Messages the receiver already processed but may not release before the MAC of their epoch passed (Containment mode): (epoch id, message, data).
    ide_out: VecDeque<(u64, Msg, Option<[u8; 64]>)>,
    pub ide_refresh_req: bool,
    ide_start_sent: bool,
    ide_tmac_done: bool,
    /// This agent is in the viral state (4.2.9) / the peer reported viral in a RETRY.Ack.
    pub viral: bool,
    viral_pending: bool,
    pub peer_viral: bool,
    pub cfg: LlCfg,
    pub faults: LlFaults,
    pub init: InitSt,
    q: Vec<VecDeque<(Msg, Option<[u8; 64]>)>>,
    /// Credits held (given by the peer): [cache, mem][req, data, rsp].
    pub credits: [[u32; 3]; 2],
    roll: VecDeque<[u8; 16]>,
    pub llrb: Vec<[u8; 66]>,
    pub wr_ptr: usize,
    pub num_free_buf: usize,
    rd_ptr: usize,
    replay_left: usize,
    pub rrsm: Rrsm,
    ack_seq: u8,
    replay_from: usize,
    peer_num_retry: u8,
    pub eseq: usize,
    pub peer_wrap: usize,
    pub num_ack: u32,
    pub lrsm: Lrsm,
    pub num_retry: u8,
    last_req_nr: u8,
    pub num_phy_reinit: u8,
    timeout_ctr: u32,
    req_seq: u8,
    saw_good_rx: bool,
    init_rx_done: bool,
    init_sent: u8,
    rx_roll: usize,
    rx_pend: VecDeque<PendData>,
    prev_frame: bool,
    /// Credits to return to the peer: [cache, mem][req, data, rsp].
    pub to_return: [[u32; 3]; 2],
    pub rx_out: VecDeque<(Msg, Option<[u8; 64]>)>,
    flush_ctr: u32,
    pub retrain_requested: bool,
    pub link_failed: bool,
    pub stats: LlStats,
}

impl Ll {
    pub fn new(cfg: LlCfg) -> Ll {
        let size = cfg.llr_wrap as usize + 1;
        let mut to_return = [[0u32; 3]; 2];
        if cfg.cache {
            to_return[0] = cfg.rx_credits[0];
        }
        if cfg.mem {
            to_return[1] = cfg.rx_credits[1];
        }
        // the channels that do not exist in the direction this endpoint receives are never advertised: there is no S2M request channel (the host receives none) and no M2S
        // response channel (the device receives none)
        if cfg.tx_dir == Dir::Dn {
            to_return[1][0] = 0;
        } else {
            to_return[1][2] = 0;
        }
        Ll {
            ide_tx: None,
            ide_rx: None,
            ide_out: VecDeque::new(),
            ide_refresh_req: false,
            ide_start_sent: false,
            ide_tmac_done: false,
            faults: LlFaults::default(),
            init: InitSt::WaitRx,
            q: vec![VecDeque::new(); 12],
            credits: [[0; 3]; 2],
            roll: VecDeque::new(),
            llrb: vec![[0u8; 66]; size],
            wr_ptr: 0,
            num_free_buf: size,
            rd_ptr: 0,
            replay_left: 0,
            rrsm: Rrsm::Normal,
            ack_seq: 0,
            replay_from: 0,
            peer_num_retry: 0,
            eseq: 0,
            peer_wrap: 9,
            num_ack: 0,
            lrsm: Lrsm::Normal,
            num_retry: 0,
            last_req_nr: 0,
            num_phy_reinit: 0,
            timeout_ctr: 0,
            req_seq: 0,
            saw_good_rx: false,
            init_rx_done: false,
            init_sent: 0,
            rx_roll: 0,
            rx_pend: VecDeque::new(),
            prev_frame: false,
            to_return,
            rx_out: VecDeque::new(),
            flush_ctr: 0,
            retrain_requested: false,
            viral: false,
            viral_pending: false,
            peer_viral: false,
            link_failed: false,
            stats: LlStats::default(),
            cfg,
        }
    }

    pub fn dir(&self) -> Dir {
        self.cfg.tx_dir
    }

    /// Credit class of a transmitted message kind: (protocol, channel [req, data, rsp]).
    pub fn chan(k: Kind) -> Option<(usize, usize)> {
        Some(match k {
            Kind::H2dReq | Kind::D2hReq => (0, 0),
            Kind::H2dDh | Kind::D2hDh => (0, 1),
            Kind::H2dRsp | Kind::D2hRsp => (0, 2),
            Kind::M2sReq => (1, 0),
            Kind::M2sRwd | Kind::S2mDrs => (1, 1),
            Kind::S2mNdr => (1, 2),
            _ => return None,
        })
    }

    /// Queue a message (with 64 bytes of data for a data header).
    pub fn send(&mut self, m: Msg, data: Option<[u8; 64]>) {
        assert!(m.kind.upstream() == (self.cfg.tx_dir == Dir::Up), "message kind {:?} is not transmitted by this endpoint", m.kind);
        assert!(m.kind.is_dh() == data.is_some(), "a data header carries data");
        self.q[qi(m.kind)].push_back((m, data));
    }

    /// Pop a received message; its receive resource is freed and the credit goes back to the peer.
    pub fn recv(&mut self) -> Option<(Msg, Option<[u8; 64]>)> {
        let r = self.rx_out.pop_front()?;
        if let Some((p, c)) = Self::chan(r.0.kind) {
            self.to_return[p][c] += 1;
        }
        Some(r)
    }

    pub fn tx_idle(&self) -> bool {
        self.q.iter().all(|x| x.is_empty()) && self.roll.is_empty()
    }

    /// The per-flit maximum of messages of a kind (4.2.5).
    pub fn max_per_flit(k: Kind) -> usize {
        match k {
            Kind::D2hReq => 4,
            Kind::D2hRsp => 2,
            Kind::D2hDh => 4,
            Kind::S2mNdr => 2,
            Kind::S2mDrs => 3,
            Kind::H2dReq => 2,
            Kind::H2dRsp => 4,
            Kind::H2dDh => 4,
            Kind::M2sReq => 2,
            Kind::M2sRwd => 1,
            _ => 0,
        }
    }

    fn frames(&self) -> u8 {
        self.faults.frame_count.unwrap_or(5)
    }

    // ---------------------------------------------------------------------------------------------------------------
    // transmit
    // ---------------------------------------------------------------------------------------------------------------

    /// The next flit to transmit, if any.
    /// The agent detects viral (4.2.9): the next outgoing flit goes out with a CRC error (it stays correct in the retry buffer) and the RETRY.Ack carries the status.
    pub fn raise_viral(&mut self) {
        self.viral = true;
        self.viral_pending = true;
    }

    /// The next flit to transmit, if any.
    pub fn tx_next(&mut self) -> Option<TxFlit> {
        let mut r = self.tx_next_inner();
        if self.viral_pending && !self.link_failed {
            match r.as_mut() {
                Some(t) if t.retryable && !t.replay => {
                    self.viral_pending = false;
                    if !self.faults.viral_no_crc {
                        t.bytes[64] ^= 0xFF;
                        t.bytes[65] ^= 0xFF;
                    }
                }
                None if self.init == InitSt::Done && self.lrsm == Lrsm::Normal && self.replay_left == 0 => {
                    // no traffic: an LLCRD flit with a CRC error
                    let mut t = self.retryable_ctl(Ctl::llcrd(0, false, 0, 0, 0));
                    self.viral_pending = false;
                    if !self.faults.viral_no_crc {
                        t.bytes[64] ^= 0xFF;
                        t.bytes[65] ^= 0xFF;
                    }
                    r = Some(t);
                }
                _ => {}
            }
        }
        r
    }

    fn tx_next_inner(&mut self) -> Option<TxFlit> {
        if self.link_failed || self.lrsm == Lrsm::Abort {
            return None;
        }
        if self.req_seq > 0 {
            return Some(self.seq_flit(true));
        }
        if self.ack_seq > 0 {
            return Some(self.seq_flit(false));
        }
        if self.roll.len() >= 4 {
            return Some(self.all_data());
        }
        if self.rrsm == Rrsm::LlrAck && !self.faults.no_retry_ack {
            self.rrsm = Rrsm::Normal;
            self.ack_seq = self.frames() + 1;
            return Some(self.seq_flit(false));
        }
        match self.lrsm {
            Lrsm::LlrReq if !self.faults.no_retry_req => {
                self.req_seq = self.frames() + 1;
                return Some(self.seq_flit(true));
            }
            Lrsm::LlrReq => return None,
            Lrsm::Idle => {
                // TIMEOUT counts transmitted flits; a repeated RETRY.Req goes out when it expires
                self.timeout_ctr += 1;
                if self.timeout_ctr >= self.cfg.timeout && !self.faults.no_timeout_resend {
                    self.timeout_ctr = 0;
                    self.lrsm = Lrsm::LlrReq;
                    self.req_seq = self.frames() + 1;
                    return Some(self.seq_flit(true));
                }
            }
            Lrsm::PhyReinit | Lrsm::Abort => return None,
            Lrsm::Normal => {}
        }
        // initialisation (4.2.7)
        if self.init == InitSt::WaitRx && !self.faults.protocol_before_init {
            if !self.saw_good_rx {
                return Some(self.control(CtlKind::RetryIdle));
            }
            self.init = InitSt::SendParam;
        }
        if self.init == InitSt::SendParam {
            self.init = InitSt::WaitParam;
            self.init_sent = 1;
            let wrap = self.faults.init_wrap.unwrap_or(self.cfg.llr_wrap);
            return Some(self.retryable_ctl(Ctl::new(CtlKind::InitParam { version: 2, llr_wrap: wrap })));
        }
        if self.faults.init_twice && self.init == InitSt::WaitParam && self.init_sent < 2 {
            self.init_sent = 2;
            return Some(self.retryable_ctl(Ctl::new(CtlKind::InitParam { version: 2, llr_wrap: self.cfg.llr_wrap })));
        }
        if self.init == InitSt::WaitParam && self.init_rx_done {
            self.init = InitSt::Done;
        }
        if self.init != InitSt::Done && !self.faults.protocol_before_init {
            return None;
        }
        if self.replay_left > 0 {
            return Some(self.replay());
        }
        if let Some(c) = self.ide_control() {
            return Some(c);
        }
        let free = self.num_free_buf;
        let r = if free <= 1 && !self.faults.ignore_free_buf { None } else { self.new_flit(free == 2 && !self.faults.ignore_free_buf) };
        // waiting for a RETRY.Ack with nothing else to send: RETRY.Idle keeps the TIMEOUT counter running
        if r.is_none() && self.lrsm == Lrsm::Idle {
            return Some(self.control(CtlKind::RetryIdle));
        }
        r
    }

    fn control(&mut self, k: CtlKind) -> TxFlit {
        let b = Ctl::new(k).pack();
        let mut bytes = with_crc(&b);
        self.tx_faults(&mut bytes);
        TxFlit { bytes, retryable: false, replay: false, all_data: false }
    }

    fn tx_faults(&mut self, bytes: &mut [u8; 66]) {
        if self.faults.rsvd_bit {
            bytes[0] |= 0x02;
            let c = crc16(&bytes[..64]);
            bytes[64] = c as u8;
            bytes[65] = (c >> 8) as u8;
        }
        if self.faults.bad_crc_next {
            self.faults.bad_crc_next = false;
            bytes[64] ^= 1;
        }
    }

    fn retryable_ctl(&mut self, c: Ctl) -> TxFlit {
        let mut bytes = with_crc(&c.pack());
        self.tx_faults(&mut bytes);
        self.store(bytes);
        TxFlit { bytes, retryable: true, replay: false, all_data: false }
    }

    fn store(&mut self, bytes: [u8; 66]) {
        let size = self.llrb.len();
        self.llrb[self.wr_ptr] = bytes;
        self.wr_ptr = (self.wr_ptr + 1) % size;
        self.rd_ptr = self.wr_ptr;
        self.num_free_buf = self.num_free_buf.saturating_sub(1);
    }

    /// One flit of a RETRY.Req / RETRY.Ack sequence: `frames()` RETRY.Frame flits and then the Req / Ack flit.
    fn seq_flit(&mut self, req: bool) -> TxFlit {
        let cnt = if req { &mut self.req_seq } else { &mut self.ack_seq };
        *cnt -= 1;
        if *cnt != 0 {
            return self.control(CtlKind::RetryFrame);
        }
        if req {
            let k = CtlKind::RetryReq { eseq: self.eseq as u8, num_retry: self.num_retry, num_phy_reinit: self.num_phy_reinit };
            self.last_req_nr = self.num_retry;
            self.lrsm = Lrsm::Idle;
            self.timeout_ctr = 0;
            if !self.faults.req_stuck {
                self.num_retry = (self.num_retry + 1) & 31;
            }
            self.stats.retries += 1;
            self.control(k)
        } else {
            let size = self.llrb.len();
            let eseq = if self.faults.ack_wrong_eseq { (self.replay_from as u8).wrapping_add(1) } else { self.replay_from as u8 };
            let n = (self.wr_ptr + size - self.replay_from % size) % size;
            let empty = n == 0;
            let k = CtlKind::RetryAck { empty, viral: self.viral && !self.faults.viral_ack_missing, num_retry: self.peer_num_retry, wr_ptr: self.wr_ptr as u8, eseq, num_free_buf: self.num_free_buf as u8 };
            self.rd_ptr = self.replay_from % size;
            self.replay_left = n;
            self.control(k)
        }
    }

    /// Encrypt the 64 bytes of a new protocol / all-data flit when IDE is active (the link CRC is computed after the encryption).
    fn ide_protect(&mut self, bytes: &mut [u8; 66], adf: bool, mac_flit: bool) {
        let Some(ide) = self.ide_tx.as_mut() else { return };
        if !ide.active || ide.idle_left > 0 {
            return;
        }
        let mut b = [0u8; 64];
        b.copy_from_slice(&bytes[..64]);
        ide.protect(&mut b, adf, mac_flit);
        bytes[..64].copy_from_slice(&b);
        let c = crc16(&bytes[..64]);
        bytes[64] = c as u8;
        bytes[65] = (c >> 8) as u8;
    }

    /// IDE control flits: IDE.Start (begin encryption / switch to the new key), IDE.Idle flits before the first protocol flit of a key, IDE.TMAC (early MAC termination when
    /// there is nothing to send).
    fn ide_control(&mut self) -> Option<TxFlit> {
        let work = !self.roll.is_empty() || self.formats_have_work();
        let ide = self.ide_tx.as_mut()?;
        if !ide.active && !self.ide_start_sent {
            self.ide_start_sent = true;
            ide.active = true;
            ide.idle_left = crate::ide::KEY_REFRESH_IDLE;
            return Some(self.retryable_ctl(Ctl::new(CtlKind::Ide(crate::ide::SUB_START, [0; 12]))));
        }
        if self.ide_refresh_req && ide.active {
            if ide.mid_epoch() && !ide.f.start_mid_epoch {
                if let Some(mac) = ide.truncate() {
                    return Some(self.retryable_ctl(Ctl::new(CtlKind::Ide(crate::ide::SUB_TMAC, mac))));
                }
                if ide.mac_pending() {
                    // the MAC of the finished epoch goes out first (in a flit of the protocol stream)
                    return None;
                }
            }
            self.ide_refresh_req = false;
            let ide = self.ide_tx.as_mut()?;
            ide.new_key();
            return Some(self.retryable_ctl(Ctl::new(CtlKind::Ide(crate::ide::SUB_START, [0; 12]))));
        }
        if ide.f.empty_tmac && ide.active && ide.idle_left == 0 && !ide.mid_epoch() && !self.ide_tmac_done {
            self.ide_tmac_done = true;
            return Some(self.retryable_ctl(Ctl::new(CtlKind::Ide(crate::ide::SUB_TMAC, [0xAA; 12]))));
        }
        if ide.active && ide.idle_left > 0 {
            ide.idle_left -= 1;
            return Some(self.retryable_ctl(Ctl::new(CtlKind::Ide(crate::ide::SUB_IDLE, [0; 12]))));
        }
        if ide.active && !work && ide.mid_epoch() {
            if let Some(mac) = ide.truncate() {
                return Some(self.retryable_ctl(Ctl::new(CtlKind::Ide(crate::ide::SUB_TMAC, mac))));
            }
        }
        None
    }

    fn replay(&mut self) -> TxFlit {
        let size = self.llrb.len();
        let mut idx = self.rd_ptr % size;
        if self.faults.replay_wrong && self.replay_left > 1 {
            idx = (idx + 1) % size;
        }
        let bytes = self.llrb[idx];
        self.rd_ptr = (self.rd_ptr + 1) % size;
        self.replay_left -= 1;
        self.stats.tx_replays += 1;
        TxFlit { bytes, retryable: false, replay: true, all_data: false }
    }

    fn all_data(&mut self) -> TxFlit {
        let mut d = [[0u8; 16]; 4];
        for c in d.iter_mut() {
            *c = self.roll.pop_front().expect("rollover chunk");
        }
        let mut bytes = Flit::AllData(d).encode(self.cfg.tx_dir);
        self.ide_protect(&mut bytes, true, false);
        self.tx_faults(&mut bytes);
        self.store(bytes);
        self.stats.tx_all_data += 1;
        TxFlit { bytes, retryable: true, replay: false, all_data: true }
    }

    /// Credit return fields (req, data, rsp): one protocol per field per flit.
    fn credit_fields(&mut self) -> [u8; 3] {
        let mut out = [0u8; 3];
        for ch in 0..3 {
            let (mut best, mut bn) = (0usize, 0u32);
            for p in 0..2 {
                if self.to_return[p][ch] > bn {
                    best = p;
                    bn = self.to_return[p][ch];
                }
            }
            if bn == 0 {
                continue;
            }
            let n = [64u32, 32, 16, 8, 4, 2, 1].into_iter().find(|x| *x <= bn).unwrap_or(1);
            self.to_return[best][ch] -= n;
            out[ch] = crd_encode(best == 1, n).expect("count");
        }
        out
    }

    fn credits_pending(&self) -> bool {
        self.to_return.iter().any(|x| x.iter().any(|y| *y > 0))
    }

    fn avail(&self, k: Kind, already: usize) -> bool {
        if self.q[qi(k)].len() <= already || already >= Self::max_per_flit(k) {
            return false;
        }
        match Self::chan(k) {
            Some((p, c)) => self.faults.ignore_credits || self.credits[p][c] as usize > already,
            None => true,
        }
    }

    fn new_flit(&mut self, need_ack: bool) -> Option<TxFlit> {
        let dir = self.cfg.tx_dir;
        let work = !self.roll.is_empty() || self.formats_have_work() || self.ide_tx.as_ref().is_some_and(|i| i.active && i.idle_left == 0 && i.mac_pending());
        let ak_possible = self.num_ack >= 8 || (self.faults.ak_early && self.num_ack >= 1);
        let force = !self.faults.never_force && (self.num_ack >= self.cfg.ack_force || (self.flush_ctr >= self.cfg.flush_timer && (self.credits_pending() || self.num_ack > 1)));
        // NumFreeBuf == 2 (4.2.8.1): only a flit that returns at least one Ack may be sent: a protocol flit with Ak, or an LLCRD with Full_Ack >= 1
        let llcrd_only = (need_ack && !ak_possible) || (!work && self.roll.is_empty());
        if llcrd_only {
            if need_ack && !ak_possible {
                if self.num_ack == 0 {
                    return None;
                }
            } else if !(force || (self.num_ack >= 1 && need_ack)) {
                if self.credits_pending() || self.num_ack > 1 {
                    self.flush_ctr += 1;
                } else {
                    self.flush_ctr = 0;
                }
                return None;
            }
            let crd = self.credit_fields();
            let full = self.num_ack.min(255) as u8;
            self.num_ack -= full as u32;
            if full == 0 && crd == [0, 0, 0] {
                return None;
            }
            self.flush_ctr = 0;
            self.stats.tx_llcrd += 1;
            return Some(self.retryable_ctl(Ctl::llcrd(full & 0xF7, full & 8 != 0, crd[0], crd[1], crd[2])));
        }
        let mut hdr = Hdr::default();
        let mut slots: [Slot; 4] = [Slot::Msgs(0, vec![]), Slot::Msgs(1, vec![]), Slot::Msgs(1, vec![]), Slot::Msgs(1, vec![])];
        let mut counts = [0usize; 12];
        let r = self.roll.len().min(3);
        for s in 1..=r {
            slots[s] = Slot::Data(self.roll.pop_front().expect("chunk"));
        }
        let mut dh_slot: Option<usize> = None;
        let mut new_data: Option<[u8; 64]> = None;
        let mut any_msg = false;
        let mut mac_flit = false;
        if r == 0 && self.ide_tx.as_ref().is_some_and(|i| i.active && i.idle_left == 0 && i.mac_pending()) {
            // the MAC header of a finished epoch goes in Slot 0 (H6): this flit carries messages in Slots 1 to 3 only
            let mac = self.ide_tx.as_mut().expect("ide").take_mac();
            slots[0] = Slot::Mac(mac);
            mac_flit = true;
            any_msg = true;
        }
        for s in 0..4 {
            if matches!(slots[s], Slot::Data(_)) || (s == 0 && mac_flit) {
                continue;
            }
            // once a data header is packed, no message slot may follow it before its data (4.2.5: the next available slot carries the data)
            if dh_slot.is_some() {
                break;
            }
            let order: Vec<u8> = if s == 0 { pref_h(dir).to_vec() } else { pref_g(dir).to_vec() };
            let mut chosen: Option<(u8, usize)> = None;
            for f in order {
                let fmt = if s == 0 { h_format(dir, f) } else { g_format(dir, f) }.expect("fmt");
                let mut take = [0usize; 12];
                let mut n = 0;
                let mut dhs = 0;
                for k in fmt {
                    if self.avail(*k, counts[qi(*k)] + take[qi(*k)]) {
                        take[qi(*k)] += 1;
                        n += 1;
                        if k.is_dh() {
                            dhs += 1;
                        }
                    }
                }
                if dhs > 1 || (dhs == 1 && new_data.is_some()) {
                    continue;
                }
                if n > 0 && chosen.is_none_or(|c| n > c.1) {
                    chosen = Some((f, n));
                }
            }
            let Some((f, _)) = chosen else { continue };
            let fmt = if s == 0 { h_format(dir, f) } else { g_format(dir, f) }.expect("fmt");
            let mut ms = vec![];
            for k in fmt {
                if self.avail(*k, counts[qi(*k)]) && !(k.is_dh() && new_data.is_some()) {
                    let (m, d) = self.q[qi(*k)].pop_front().expect("msg");
                    if let Some((p, c)) = Self::chan(*k)
                        && !self.faults.ignore_credits
                    {
                        self.credits[p][c] -= 1;
                    }
                    counts[qi(*k)] += 1;
                    if let Some(d) = d {
                        new_data = Some(d);
                        dh_slot = Some(s);
                    }
                    ms.push(Some(m));
                    any_msg = true;
                } else {
                    ms.push(None);
                }
            }
            slots[s] = Slot::Msgs(f, ms);
        }
        if let Some(d) = new_data {
            let hs = dh_slot.expect("dh slot");
            let mut chunks: VecDeque<[u8; 16]> = (0..4).map(|c| <[u8; 16]>::try_from(&d[16 * c..16 * c + 16]).expect("chunk")).collect();
            for s in (hs + 1)..4 {
                if matches!(&slots[s], Slot::Msgs(_, ms) if ms.iter().all(|m| m.is_none())) && !matches!(slots[s], Slot::Data(_)) {
                    if let Some(c) = chunks.pop_front() {
                        slots[s] = Slot::Data(c);
                    }
                }
            }
            for c in chunks {
                self.roll.push_back(c);
            }
            hdr.sz = !self.faults.bad_sz;
        }
        if !any_msg && r == 0 {
            return None;
        }
        let crd = self.credit_fields();
        hdr.req_crd = crd[0];
        hdr.data_crd = crd[1];
        hdr.rsp_crd = crd[2];
        if self.num_ack >= 8 || (self.faults.ak_early && self.num_ack >= 1) {
            hdr.ak = true;
            self.num_ack = self.num_ack.saturating_sub(8);
        }
        self.flush_ctr = 0;
        let mut bytes = Flit::Protocol { hdr, slots }.encode(dir);
        self.ide_protect(&mut bytes, false, mac_flit);
        self.tx_faults(&mut bytes);
        self.store(bytes);
        self.stats.tx_protocol += 1;
        Some(TxFlit { bytes, retryable: true, replay: false, all_data: false })
    }

    fn formats_have_work(&self) -> bool {
        self.q.iter().enumerate().any(|(i, x)| !x.is_empty() && Kind::ALL.get(i).is_some_and(|k| self.avail(*k, 0)))
    }

    // ---------------------------------------------------------------------------------------------------------------
    // receive
    // ---------------------------------------------------------------------------------------------------------------

    /// A flit arrives; `None`: it failed the CRC check.
    pub fn rx_flit(&mut self, f: Option<&[u8; 66]>) {
        if self.lrsm == Lrsm::Abort {
            return;
        }
        let Some(f) = f else {
            self.stats.rx_errors += 1;
            self.rx_error();
            return;
        };
        self.saw_good_rx = true;
        let dir = self.cfg.tx_dir.other();
        if self.lrsm == Lrsm::Normal && self.rx_roll >= 4 {
            self.rx_retryable();
            self.rx_all_data(f);
            return;
        }
        if f[0] & 1 != 0 {
            let c = Ctl::unpack(&f[..64]);
            match c.kind {
                CtlKind::RetryFrame => {
                    self.prev_frame = true;
                    return;
                }
                CtlKind::RetryReq { eseq, num_retry, .. } if self.prev_frame => {
                    self.prev_frame = false;
                    self.peer_num_retry = num_retry;
                    self.replay_from = eseq as usize;
                    self.rrsm = Rrsm::LlrAck;
                    return;
                }
                CtlKind::RetryAck { empty, viral, num_retry, .. } if self.prev_frame => {
                    self.prev_frame = false;
                    if viral {
                        self.peer_viral = true;
                    }
                    if self.lrsm == Lrsm::Idle && num_retry == self.last_req_nr {
                        self.lrsm = Lrsm::Normal;
                        self.timeout_ctr = 0;
                        if empty {
                            self.num_retry = 0;
                            self.num_phy_reinit = 0;
                        }
                    }
                    return;
                }
                CtlKind::RetryIdle => {
                    self.prev_frame = false;
                    return;
                }
                _ => {}
            }
            self.prev_frame = false;
            if self.lrsm != Lrsm::Normal {
                return;
            }
            self.rx_retryable();
            self.rx_ctl(c);
            return;
        }
        self.prev_frame = false;
        if self.lrsm != Lrsm::Normal {
            return;
        }
        if !self.init_rx_done {
            self.link_failed = true;
            return;
        }
        let mut g = *f;
        let mut mac_flit = false;
        if self.ide_rx.as_ref().is_some_and(|i| i.started) && f[0] & 1 == 0 && (f[0] >> 5) == 6 {
            mac_flit = true;
        }
        if let Some(ide) = self.ide_rx.as_mut().filter(|i| i.started) {
            let mut b = [0u8; 64];
            b.copy_from_slice(&g[..64]);
            if mac_flit {
                // the MAC header belongs to the epoch before this flit (this flit is the first of the next one)
                let mut mac = [0u8; 12];
                mac.copy_from_slice(&f[4..16]);
                ide.on_mac(&mac, false);
            }
            ide.unprotect(&mut b, false, mac_flit);
            g[..64].copy_from_slice(&b);
        }
        if let Flit::Protocol { hdr, slots } = Flit::decode(&g, dir, false) {
            self.rx_retryable();
            self.rx_protocol(hdr, slots);
            self.ide_release();
        }
    }

    fn rx_error(&mut self) {
        match self.lrsm {
            Lrsm::Normal => self.lrsm = Lrsm::LlrReq,
            Lrsm::Idle => {}
            _ => {}
        }
        self.prev_frame = false;
        if self.lrsm == Lrsm::LlrReq && self.num_retry >= self.cfg.max_num_retry {
            if self.num_phy_reinit >= self.cfg.max_phy_reinit {
                self.lrsm = Lrsm::Abort;
                self.link_failed = true;
            } else {
                self.num_phy_reinit += 1;
                self.num_retry = 0;
                self.lrsm = Lrsm::PhyReinit;
                self.retrain_requested = true;
            }
        }
    }

    /// The physical layer finished retraining.
    pub fn phy_reinit_done(&mut self) {
        if self.lrsm == Lrsm::PhyReinit {
            self.lrsm = Lrsm::LlrReq;
            self.num_retry = 0;
            self.retrain_requested = false;
        }
    }

    fn rx_retryable(&mut self) {
        self.eseq = (self.eseq + 1) % (self.peer_wrap + 1);
        self.num_ack += 1;
        if self.lrsm == Lrsm::Normal {
            self.num_retry = 0;
            self.num_phy_reinit = 0;
        }
    }

    fn rx_ctl(&mut self, c: Ctl) {
        match c.kind {
            CtlKind::InitParam { llr_wrap, .. } => {
                if self.init_rx_done {
                    self.link_failed = true;
                    return;
                }
                self.init_rx_done = true;
                self.peer_wrap = llr_wrap as usize;
                // the first retryable flit after reset was this one: its sequence number is 0 on both sides
                self.eseq = 1 % (self.peer_wrap + 1);
            }
            CtlKind::Ide(sub, pl) => {
                if let Some(ide) = self.ide_rx.as_mut() {
                    match sub {
                        crate::ide::SUB_START => ide.on_start(),
                        crate::ide::SUB_TMAC => {
                            ide.on_mac(&pl, true);
                            self.ide_release();
                        }
                        _ => {}
                    }
                }
            }
            CtlKind::Llcrd { ack } => {
                self.ack_credit(false, ack as usize | (c.ak as usize) << 3, &c);
            }
            _ => {}
        }
    }

    fn ack_credit(&mut self, _hdr: bool, acks: usize, c: &Ctl) {
        self.num_free_buf = (self.num_free_buf + acks).min(self.llrb.len());
        self.add_credits(c.req_crd, c.data_crd, c.rsp_crd);
    }

    fn add_credits(&mut self, req: u8, data: u8, rsp: u8) {
        let up = self.cfg.tx_dir == Dir::Up;
        for (ch, v) in [req, data, rsp].into_iter().enumerate() {
            let (mem, n) = crd_decode(v);
            if n == 0 {
                continue;
            }
            let p = mem as usize;
            // channels that do not exist in this direction (reserved combinations), and unsupported protocols, are dropped
            let reserved = (up && p == 1 && ch == 0) || (!up && p == 1 && ch == 2);
            let enabled = if p == 0 { self.cfg.cache } else { self.cfg.mem };
            if reserved || !enabled {
                continue;
            }
            self.credits[p][ch] = (self.credits[p][ch] + n).min(CREDIT_MAX);
        }
    }

    fn rx_protocol(&mut self, hdr: Hdr, slots: [Slot; 4]) {
        if hdr.ak {
            self.num_free_buf = (self.num_free_buf + 8).min(self.llrb.len());
        }
        self.add_credits(hdr.req_crd, hdr.data_crd, hdr.rsp_crd);
        for s in slots {
            match s {
                Slot::Msgs(_, ms) => {
                    for m in ms.into_iter().flatten() {
                        if m.kind.is_dh() {
                            let need = if hdr.sz { 4 } else { 2 } + hdr.be as usize;
                            self.rx_pend.push_back(PendData { msg: m, chunks: vec![], need });
                            self.rx_roll += need;
                        } else {
                            self.stats.rx_msgs += 1;
                            self.rx_emit(m, None);
                        }
                    }
                }
                Slot::Data(d) => self.rx_chunk(d),
                Slot::Mac(_) => {}
            }
        }
    }

    fn rx_chunk(&mut self, d: [u8; 16]) {
        let Some(p) = self.rx_pend.front_mut() else {
            self.link_failed = true;
            return;
        };
        p.chunks.push(d);
        self.rx_roll = self.rx_roll.saturating_sub(1);
        if p.chunks.len() == p.need {
            let p = self.rx_pend.pop_front().expect("pend");
            let mut data = [0u8; 64];
            for (i, c) in p.chunks.iter().take(4).enumerate() {
                data[16 * i..16 * i + 16].copy_from_slice(c);
            }
            self.stats.rx_msgs += 1;
            self.rx_emit(p.msg, Some(data));
        }
    }

    /// A message is complete at the receiver: in Containment mode it is released to the upper layer only after the MAC of its epoch passed (11.3.5.3); the link layer's own
    /// accounting (credits, acknowledgements, the rollover) is not delayed.
    fn rx_emit(&mut self, m: Msg, d: Option<[u8; 64]>) {
        match self.ide_rx.as_ref().filter(|i| i.started && i.mode == crate::ide::IdeMode::Containment) {
            Some(ide) => {
                let id = ide.epoch_id;
                self.ide_out.push_back((id, m, d));
                self.ide_release();
            }
            None => self.rx_out.push_back((m, d)),
        }
    }

    fn ide_release(&mut self) {
        let Some(ide) = self.ide_rx.as_ref() else { return };
        if ide.state == crate::ide::IdeRxState::Insecure {
            self.ide_out.clear();
            return;
        }
        let upto = ide.verified_upto;
        while self.ide_out.front().is_some_and(|(id, ..)| *id <= upto) {
            let (_, m, d) = self.ide_out.pop_front().expect("held");
            self.rx_out.push_back((m, d));
        }
    }

    fn rx_all_data(&mut self, f: &[u8; 66]) {
        let mut g = *f;
        if let Some(ide) = self.ide_rx.as_mut().filter(|i| i.started) {
            let mut b = [0u8; 64];
            b.copy_from_slice(&g[..64]);
            ide.unprotect(&mut b, true, false);
            g[..64].copy_from_slice(&b);
        }
        let f = &g;
        for i in 0..4 {
            let mut d = [0u8; 16];
            d.copy_from_slice(&f[16 * i..16 * i + 16]);
            self.rx_chunk(d);
        }
    }
}
