// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The checker of the 68B CXL.cachemem link layer: flit format (CXL-FL*), initialisation, credits and Acks (CXL-LL*) and Link Layer Retry (CXL-RT*), judged from the
//! flits both endpoints transmit and receive. The monitor sits at the transmit pins (a flit that fails its CRC there is the transmitter's error) and at the receive pins
//! (a CRC failure there is a channel error and starts the retry flow).

use crate::flit68::*;
use crate::ll::{CREDIT_MAX, Ll};
use crate::msg::Kind;
use crate::mutation::{skip, th};
use crate::report::Reporter;
use periph::Ps;
use crate::rules::Rule;

/// What the monitor sees.
#[derive(Clone, Copy, Debug)]
pub enum LlEv {
    /// A flit transmitted by the endpoint whose transmit direction is `Dir` (it travels in that direction).
    Tx(Dir, [u8; 66]),
    /// A flit that travelled in `Dir` arrived (`None`: CRC error at the receiver).
    Rx(Dir, Option<[u8; 66]>),
    /// The endpoint with this transmit direction asked the physical layer to retrain.
    Retrain(Dir),
    /// The agent whose transmit direction is `Dir` detected viral locally (testbench stimulus).
    Viral(Dir),
}

/// Parameters the checker needs from the configuration of the endpoints (both defined here unless the specification gives them).
#[derive(Clone, Copy, Debug)]
pub struct LlChkCfg {
    pub ack_force: u32,
    pub force_window: u32,
    pub timeout: u32,
    pub max_num_retry: u8,
    pub max_phy_reinit: u8,
    pub mdh: bool,
    /// Protocols enabled: credits for others are dropped.
    pub cache: bool,
    pub mem: bool,
}

impl Default for LlChkCfg {
    fn default() -> Self {
        LlChkCfg { ack_force: 16, force_window: 8, timeout: 4096, max_num_retry: 10, max_phy_reinit: 10, mdh: true, cache: true, mem: true }
    }
}

#[derive(Clone, Debug)]
struct Ep {
    sent_param: bool,
    got_param: bool,
    saw_clean_rx: bool,
    wrap_sent: usize,
    peer_wrap: usize,
    credits: [[i64; 3]; 2],
    num_ack: u32,
    num_free: i64,
    size: usize,
    tx_roll: usize,
    rx_roll: usize,
    frames_run: u8,
    // retry
    in_retry: bool,
    req_owed: bool,
    ack_owed: bool,
    /// When the owed RETRY.Req / RETRY.Ack became due (the end of the flit that caused it).
    owed_at: Ps,
    req_nr_next: u8,
    waiting_ack: bool,
    flits_since_req: u32,
    peer_req: Option<(u8, u8)>,
    prev_frame_rx: bool,
    rx_eseq: usize,
    log: Vec<[u8; 66]>,
    replay: Vec<[u8; 66]>,
    force_wait: u32,
    tx_count: u64,
    viral_active: bool,
    viral_done: bool,
    viral_start: u64,
    tx_seq: usize,
}

impl Ep {
    fn new() -> Ep {
        Ep {
            sent_param: false,
            got_param: false,
            saw_clean_rx: false,
            wrap_sent: 31,
            peer_wrap: 9,
            credits: [[0; 3]; 2],
            num_ack: 0,
            num_free: 32,
            size: 32,
            tx_roll: 0,
            rx_roll: 0,
            frames_run: 0,
            in_retry: false,
            req_owed: false,
            ack_owed: false,
            owed_at: 0,
            req_nr_next: 0,
            waiting_ack: false,
            flits_since_req: 0,
            peer_req: None,
            prev_frame_rx: false,
            rx_eseq: 0,
            log: vec![],
            replay: vec![],
            force_wait: 0,
            tx_count: 0,
            viral_active: false,
            viral_done: false,
            viral_start: 0,
            tx_seq: 0,
        }
    }
}

/// The checker.
#[derive(Debug)]
pub struct LlChecker {
    /// Link IDE (`ide`): a receiver mirror per transmit direction with the test keys: it decrypts the flits for the checks below and judges CXL-ID1 .. ID4.
    pub ide: [Option<crate::ide::IdeRx>; 2],
    ide_idle: [u32; 2],
    wire_img: [u8; 66],
    /// (ciphertext, plaintext) of the new protocol flits of each transmit direction: the receive events carry the ciphertext.
    plain_log: [Vec<([u8; 66], [u8; 66])>; 2],
    ide_flagged: [bool; 2],
    pub cfg: LlChkCfg,
    pub r: Reporter,
    ep: [Ep; 2],
    /// A violation by an endpoint stops judgement of the same flit by higher-level rules.
    pub flits_seen: u64,
    /// The valid messages of the protocol flits transmitted so far (drained by the monitor).
    pub msgs: Vec<(Dir, crate::msg::Msg)>,
    /// When the block carrying the flit under judgement started (set by the monitor; `None`: judge strictly in event order).
    pub tx_start: Option<Ps>,
}

fn dix(d: Dir) -> usize {
    d.idx()
}

impl LlChecker {
    pub fn new(cfg: LlChkCfg) -> LlChecker {
        LlChecker { ide: [None, None], ide_idle: [0; 2], wire_img: [0; 66], plain_log: [vec![], vec![]], ide_flagged: [false; 2], cfg, r: Reporter::new(), ep: [Ep::new(), Ep::new()], flits_seen: 0, msgs: vec![], tx_start: None }
    }

    /// The flit being judged started before the event that made a RETRY sequence due completed: the transmitter could not know yet.
    fn predates(&self, i: usize) -> bool {
        self.tx_start.is_some_and(|s| s < self.ep[i].owed_at)
    }

    pub fn feed(&mut self, ev: LlEv) {
        match ev {
            LlEv::Tx(d, f) => self.tx(d, &f),
            LlEv::Rx(d, f) => self.rx(d, f.as_ref()),
            LlEv::Viral(d) => {
                let e = &mut self.ep[dix(d)];
                e.viral_active = true;
                e.viral_done = false;
                e.viral_start = e.tx_count;
            }
            LlEv::Retrain(d) => {
                let e = &mut self.ep[dix(d)];
                e.waiting_ack = false;
                e.req_nr_next = 0;
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // transmit side
    // ---------------------------------------------------------------------------------------------------------------

    fn tx(&mut self, d: Dir, f0: &[u8; 66]) {
        self.flits_seen += 1;
        let i = dix(d);
        self.ep[i].tx_count += 1;
        if self.ep[i].waiting_ack {
            self.ep[i].flits_since_req += 1;
        }
        let mut ff = *f0;
        let mut ok = crc_ok(f0);
        let mut viral_flit = false;
        if self.ep[i].viral_active && !self.ep[i].viral_done {
            // 4.2.9: the first flit after the viral event carries a CRC error on purpose; the checker continues with the flit as it is in the retry buffer
            if !ok {
                self.ep[i].viral_done = true;
                viral_flit = true;
                let c = crate::flit68::crc16(&f0[..64]);
                ff[64] = c as u8;
                ff[65] = (c >> 8) as u8;
                ok = true;
            } else if self.ep[i].tx_count - self.ep[i].viral_start > th("CXL-VR1", 0, 3) as u64 {
                self.ep[i].viral_done = true;
                self.r.fail(Rule::ViralCrcError, || format!("{d:?} sent {} flits after the viral event without a CRC error", th("CXL-VR1", 0, 3)));
            }
        }
        if !viral_flit {
            self.r.chk(Rule::FlitCrc, ok, || format!("{d:?} flit CRC {:02X}{:02X} is not the CRC-16 of the flit", f0[65], f0[64]));
        }
        if !ok {
            return;
        }
        let f = &ff;
        // retransmission from the retry buffer
        // (RETRY flits are not in the retry buffer: a Req / Ack / Frame / Idle may be sent between retransmitted flits)
        let retry_ctl = f[0] & 1 != 0 && {
            let c = Ctl::unpack(&f[..64]);
            c.is_retry() && !matches!(c.kind, CtlKind::Unknown { .. })
        };
        if !self.ep[i].replay.is_empty() && !retry_ctl {
            let want = self.ep[i].replay.remove(0);
            self.r.chk(Rule::ReplayContent, want == *f, || format!("{d:?} retransmitted flit differs from the retry buffer entry"));
            if want != *f {
                self.ep[i].replay.clear();
            }
            return;
        }
        let expect_all_data = self.ep[i].tx_roll >= 4;
        // while an all-data flit is owed a flit is taken as data unless it is a well-formed control flit (which is then CXL-FL11)
        let is_ctl = f[0] & 1 != 0 && (!expect_all_data || { let c = Ctl::unpack(&f[..64]); !c.static_bad && !matches!(c.kind, CtlKind::Unknown { .. }) });
        if is_ctl {
            self.tx_ctl(d, f, expect_all_data);
            return;
        }
        self.ep[i].frames_run = 0;
        if self.ep[i].req_owed && !self.ep[i].ack_owed && !expect_all_data && !self.predates(i) {
            self.r.fail(Rule::RetryReqAfterError, || format!("{d:?} sent a protocol flit after a CRC error before its RETRY.Req sequence"));
            self.ep[i].req_owed = false;
        }
        if self.ep[i].ack_owed && !expect_all_data && !self.predates(i) {
            self.r.fail(Rule::RetryAckSent, || format!("{d:?} sent a protocol flit before the RETRY.Ack sequence owed for a RETRY.Req"));
            self.ep[i].ack_owed = false;
        }
        // init
        let e = &self.ep[i];
        let init_done = e.sent_param && e.got_param;
        if !init_done {
            let (sp, gp) = (e.sent_param, e.got_param);
            if !sp {
                self.r.fail(Rule::InitFirst, || format!("{d:?} protocol flit before INIT.Param"));
            } else if !gp {
                self.r.fail(Rule::InitQuiet, || format!("{d:?} protocol flit before the peer's INIT.Param arrived"));
            }
        }
        let all_data = expect_all_data;
        self.wire_img = *f;
        let mut plain = *f;
        if let Some(m) = self.ide[i].as_mut().filter(|m| m.started) {
            let mac_flit = !all_data && f[0] & 1 == 0 && (f[0] >> 5) == 6;
            if self.ide_idle[i] < crate::ide::KEY_REFRESH_IDLE && !self.ide_flagged[i] {
                self.ide_flagged[i] = true;
                self.r.fail(Rule::IdeKeyRefresh, || format!("{d:?} a protocol flit follows IDE.Start after only {} IDE.Idle flits (Tx Key Refresh Time {})", self.ide_idle[i], crate::ide::KEY_REFRESH_IDLE));
            }
            let mut b = [0u8; 64];
            b.copy_from_slice(&f[..64]);
            if mac_flit {
                // the MAC header belongs to the epoch before this flit (this flit is the first of the next one)
                let mut mac = [0u8; 12];
                mac.copy_from_slice(&f[4..16]);
                m.on_mac(&mac, false);
            }
            m.unprotect(&mut b, all_data, mac_flit);
            plain[..64].copy_from_slice(&b);
            self.ide_report(d);
        }
        if plain != *f {
            self.plain_log[i].push((*f, plain));
            if self.plain_log[i].len() > 64 {
                self.plain_log[i].remove(0);
            }
        }
        let f = &plain;
        let fl = Flit::decode(f, d, all_data);
        match fl {
            Flit::AllData(_) => {
                self.ep[i].tx_roll -= 4;
                self.retryable_tx(d, f, false, 0);
            }
            Flit::Protocol { hdr, slots } => self.tx_protocol(d, f, hdr, &slots),
            Flit::Control(_) => {}
        }
    }

    fn retryable_tx(&mut self, d: Dir, f: &[u8; 66], returns_ack: bool, ackn: u32) {
        let i = dix(d);
        let _ = ackn;
        let free = self.ep[i].num_free;
        let ok1 = free > th("CXL-LL10", 0, 1);
        self.r.chk(Rule::RetryBufferRoom, ok1, || format!("{d:?} sent a retryable flit with NumFreeBuf = {free}"));
        if free == 2 && !returns_ack && !skip("CXL-LL10", 0) {
            self.r.fail(Rule::RetryBufferRoom, || format!("{d:?} sent a flit that returns no Ack with NumFreeBuf = 2"));
        }
        let wire = if self.ide[i].as_ref().is_some_and(|m| m.started) { self.wire_img } else { *f };
        let e = &mut self.ep[i];
        e.num_free -= 1;
        e.tx_seq += 1;
        e.log.push(wire);
        let keep = e.size + 1;
        if e.log.len() > keep {
            e.log.remove(0);
        }
    }

    fn ctl_ok(&mut self, d: Dir, c: &Ctl) {
        self.r.chk(Rule::CtlStatic, !c.static_bad && !matches!(c.kind, CtlKind::Unknown { .. }), || format!("{d:?} control flit with static / reserved bits or an undefined LLCTRL / SubType: {:?}", c.kind));
    }

    /// A failure of the IDE mirror is a violation by the transmitter of that direction.
    fn ide_report(&mut self, d: Dir) {
        let i = dix(d);
        let Some(m) = self.ide[i].as_mut() else { return };
        if let Some(why) = m.failed.take() {
            let rule = match why {
                "MAC mismatch" => Rule::IdeMac,
                "MAC header not received within six protocol flits" => Rule::IdeMacWindow,
                "IDE.Start in the middle of a MAC epoch" => Rule::IdeKeyRefresh,
                _ => Rule::IdeEpoch,
            };
            self.r.fail(rule, || format!("{d:?} IDE: {why}"));
            // the mirror carries on (the receiver under test decides its own state): re-arm
            m.state = crate::ide::IdeRxState::Active;
        }
    }

    fn tx_ctl(&mut self, d: Dir, f: &[u8; 66], expect_all_data: bool) {
        let i = dix(d);
        // link layer control flits are neither encrypted nor integrity protected (CXL 11.3): the retry buffer holds them as they are on the wire. (`wire_img` is the image of the
        // last protocol flit; leaving it stale made every replayed IDE.Idle / IDE.TMAC / INIT / LLCRD flit look different from its retry buffer entry.)
        self.wire_img = *f;
        let c = Ctl::unpack(&f[..64]);
        self.ctl_ok(d, &c);
        if expect_all_data {
            self.r.fail(Rule::ControlInAllData, || format!("{d:?} control flit {:?} before the all-data flit that the rollover owes", c.kind));
        }
        let is_retry = !c.retryable();
        if let CtlKind::Ide(sub, pl) = c.kind {
            if let Some(m) = self.ide[i].as_mut() {
                match sub {
                    crate::ide::SUB_START => {
                        m.on_start_tracking();
                        self.ide_idle[i] = 0;
                        self.ide_flagged[i] = false;
                    }
                    crate::ide::SUB_IDLE => self.ide_idle[i] += 1,
                    crate::ide::SUB_TMAC => m.on_mac(&pl, true),
                    _ => {}
                }
            }
            self.ide_report(d);
        }
        // INIT first
        if !self.ep[i].sent_param && !is_retry && !matches!(c.kind, CtlKind::InitParam { .. }) {
            self.r.fail(Rule::InitFirst, || format!("{d:?} {:?} before INIT.Param", c.kind));
        }
        if self.ep[i].sent_param && !self.ep[i].got_param && !is_retry && !matches!(c.kind, CtlKind::InitParam { .. }) {
            self.r.fail(Rule::InitQuiet, || format!("{d:?} {:?} after INIT.Param before the peer's INIT.Param", c.kind));
        }
        match c.kind {
            CtlKind::RetryFrame => {
                self.ep[i].frames_run += 1;
                return;
            }
            CtlKind::RetryIdle => {
                self.ep[i].frames_run = 0;
                if self.ep[i].waiting_ack {
                    self.timeout_check(d);
                }
                return;
            }
            CtlKind::RetryReq { eseq, num_retry, .. } => {
                let fr = self.ep[i].frames_run;
                self.r.chk(Rule::RetryFraming, fr == th("CXL-RT1", 0, 5) as u8, || format!("{d:?} RETRY.Req preceded by {fr} RETRY.Frame flits"));
                self.ep[i].frames_run = 0;
                let want_e = self.ep[i].rx_eseq as u8;
                self.r.chk(Rule::RetryReqEseq, eseq == want_e, || format!("{d:?} RETRY.Req ESeq {eseq}, {want_e} flits were received error-free"));
                let want_nr = self.ep[i].req_nr_next;
                self.r.chk(Rule::RetryNumRetry, num_retry == want_nr, || format!("{d:?} RETRY.Req NUM_RETRY {num_retry}, expected {want_nr}"));
                if self.ep[i].waiting_ack {
                    let fs = self.ep[i].flits_since_req;
                    let to = th("CXL-RT7", 0, self.cfg.timeout as i64) as u32;
                    self.r.chk(Rule::RetryTimeout, fs >= to, || format!("{d:?} repeated RETRY.Req after {fs} flits, TIMEOUT is {to}"));
                }
                let e = &mut self.ep[i];
                e.req_nr_next = num_retry.wrapping_add(1) & 31;
                e.waiting_ack = true;
                e.flits_since_req = 0;
                e.req_owed = false;
                if e.req_nr_next as i64 > th("CXL-RT8", 0, self.cfg.max_num_retry as i64) + 1 {
                    let nr = e.req_nr_next;
                    self.r.fail(Rule::RetryEscalation, || format!("{d:?} RETRY.Req number {nr} without a retrain request (MAX_NUM_RETRY {})", self.cfg.max_num_retry));
                }
                return;
            }
            CtlKind::RetryAck { num_retry, eseq, viral, .. } => {
                if self.ep[i].viral_active {
                    self.r.chk(Rule::ViralInRetryAck, viral, || format!("{d:?} RETRY.Ack without the viral status after a viral event"));
                }
                let fr = self.ep[i].frames_run;
                self.r.chk(Rule::RetryFraming, fr == 5, || format!("{d:?} RETRY.Ack preceded by {fr} RETRY.Frame flits"));
                self.ep[i].frames_run = 0;
                match self.ep[i].peer_req.take() {
                    None => self.r.fail(Rule::RetryAckSent, || format!("{d:?} RETRY.Ack sequence without a RETRY.Req sequence received")),
                    Some((nr, es)) => {
                        self.r.chk(Rule::RetryAckSent, nr == num_retry && es == eseq, || format!("{d:?} RETRY.Ack echoes NUM_RETRY {num_retry} / ESeq {eseq}, the Req had {nr} / {es}"));
                        // replay: flits from es to the end of the log
                        let size = self.ep[i].size;
                        let wr = self.ep[i].log.len();
                        let _ = size;
                        let n = self.replay_len(i, es);
                        let start = wr.saturating_sub(n);
                        self.ep[i].replay = self.ep[i].log[start..].to_vec();
                    }
                }
                self.ep[i].ack_owed = false;
                return;
            }
            _ => {}
        }
        self.ep[i].frames_run = 0;
        let was_waiting = self.ep[i].waiting_ack;
        if was_waiting {
            self.timeout_check(d);
        }
        // priorities
        if self.ep[i].ack_owed && !expect_all_data && !self.predates(i) {
            self.r.fail(Rule::RetryAckSent, || format!("{d:?} sent {:?} before the RETRY.Ack sequence", c.kind));
            self.ep[i].ack_owed = false;
        }
        match c.kind {
            CtlKind::InitParam { version, llr_wrap } => {
                let e = &self.ep[i];
                if e.sent_param {
                    self.r.fail(Rule::InitOnce, || format!("{d:?} second INIT.Param"));
                }
                if !e.saw_clean_rx {
                    self.r.fail(Rule::InitAfterRx, || format!("{d:?} INIT.Param before a CRC-clean flit was received"));
                }
                self.r.chk(Rule::InitParamFields, (version == 1 || version == 2) && llr_wrap as i64 >= th("CXL-LL5", 0, 21), || format!("{d:?} INIT.Param version {version}, LLR wrap {llr_wrap}"));
                let e = &mut self.ep[i];
                if !e.sent_param {
                    e.sent_param = true;
                    e.wrap_sent = llr_wrap as usize;
                    e.size = llr_wrap as usize + 1;
                    e.num_free = e.size as i64;
                }
                self.retryable_tx(d, f, false, 0);
            }
            CtlKind::Llcrd { ack } => {
                let full = (ack & 0xF7) as u32 | (c.ak as u32) << 3;
                self.credit_enc(d, &c);
                let pend = self.ep[i].num_ack;
                self.r.chk(Rule::FullAck, full <= pend, || format!("{d:?} LLCRD Full_Ack {full}, {pend} Acks pending"));
                let e = &mut self.ep[i];
                e.num_ack = e.num_ack.saturating_sub(full);
                e.force_wait = 0;
                self.retryable_tx(d, f, full >= 1, full);
            }
            _ => {
                self.retryable_tx(d, f, false, 0);
            }
        }
    }

    fn timeout_check(&mut self, d: Dir) {
        let i = dix(d);
        let to = self.cfg.timeout;
        let fs = self.ep[i].flits_since_req;
        if fs > to + 16 && !skip("CXL-RT7", 1) {
            self.r.fail(Rule::RetryTimeout, || format!("{d:?} no repeated RETRY.Req {fs} flits after the first, TIMEOUT is {to}"));
            self.ep[i].waiting_ack = false;
        }
    }

    fn replay_len(&self, i: usize, es: u8) -> usize {
        // WrPtr is the number of retryable flits sent modulo the buffer size; the replay is the flits from the requested ESeq up to WrPtr
        let e = &self.ep[i];
        let size = e.size;
        ((e.tx_seq % size) + size - (es as usize % size)) % size
    }

    fn credit_enc(&mut self, d: Dir, c: &Ctl) {
        // a flit travelling in `d` returns credits for the channels the receiver transmits: reserved for mem when the receiver is upstream (ReqCrd) or downstream (RspCrd)
        let to_up = d == Dir::Dn;
        let mut bad = false;
        for (ch, v) in [c.req_crd, c.data_crd, c.rsp_crd].into_iter().enumerate() {
            let (mem, n) = crd_decode(v);
            if n > 0 && ((to_up && mem && ch == 0) || (!to_up && mem && ch == 2)) {
                bad = true;
            }
        }
        self.r.chk(Rule::CreditEncoding, !bad, || format!("{d:?} credit return for a channel that does not exist in the direction: req {:X} data {:X} rsp {:X}", c.req_crd, c.data_crd, c.rsp_crd));
    }

    fn tx_protocol(&mut self, d: Dir, f: &[u8; 66], hdr: Hdr, slots: &[Slot; 4]) {
        let i = dix(d);
        self.r.chk(Rule::HdrReserved, hdr.rsvd == 0, || format!("{d:?} reserved header bits {:#x}", hdr.rsvd));
        // slot formats
        let mut fmt_ok = true;
        for s in 0..4 {
            let fm = hdr.slot[s];
            let ok = if s == 0 { h_format(d, fm).is_some() || (fm == 6 && self.ide[i].is_some()) } else { fm == 0 || g_format(d, fm).is_some() };
            if !ok {
                fmt_ok = false;
                self.r.fail(Rule::SlotFormat, || format!("{d:?} slot {s} format {fm}"));
            }
        }
        if !fmt_ok {
            return;
        }
        // rollover and data placement
        let roll = self.ep[i].tx_roll;
        let mut remaining_roll = roll;
        let mut hdr_pending = 0usize;
        let mut dh_count = 0usize;
        let mut dh_kinds: Vec<Kind> = vec![];
        let mut counts = [0usize; 12];
        let mut first_free: [Option<usize>; 12] = [None; 12];
        let mut credit_use = [[0i64; 3]; 2];
        for (s, sl) in slots.iter().enumerate() {
            match sl {
                Slot::Data(_) => {
                    if remaining_roll > 0 && s >= 1 {
                        remaining_roll -= 1;
                    } else if hdr_pending > 0 {
                        hdr_pending -= 1;
                    } else {
                        self.r.fail(Rule::DataAfterHeader, || format!("{d:?} data slot {s} without a data header"));
                    }
                }
                Slot::Mac(_) => {
                    if self.ide[i].is_none() {
                        self.r.fail(Rule::SlotFormat, || format!("{d:?} MAC slot without IDE"));
                    }
                }
                Slot::Msgs(fm, ms) => {
                    if let Some(lay) = crate::slots::fmt68(d == Dir::Dn, s == 0, *fm) {
                        let mut raw = [0u8; 16];
                        raw.copy_from_slice(&f[16 * s..16 * s + 16]);
                        let low = if s == 0 { 32 } else { 0 };
                        if let Some(bit) = crate::slots::reserved_bit_set(lay, lay.kinds.len(), low, 128, &raw) {
                            self.r.fail(Rule::SlotReserved, || format!("{d:?} slot {s} (format {fm}) has the reserved bit {bit} set"));
                        }
                    }
                    if remaining_roll > 0 && s >= 1 {
                        self.r.fail(Rule::Rollover, || format!("{d:?} slot {s} carries messages while {remaining_roll} rollover chunks are owed"));
                        remaining_roll = 0;
                    }
                    if hdr_pending > 0 {
                        self.r.fail(Rule::DataAfterHeader, || format!("{d:?} slot {s} carries messages before the data of an earlier header is complete"));
                        hdr_pending = 0;
                    }
                    let fmt = if s == 0 { h_format(d, *fm) } else { g_format(d, *fm) }.expect("fmt");
                    let mut seen_invalid: [bool; 12] = [false; 12];
                    for (pos, k) in fmt.iter().enumerate() {
                        let m = ms.get(pos).copied().flatten();
                        let ki = *k as usize;
                        match m {
                            Some(m) => {
                                self.msgs.push((d, m));
                                if seen_invalid[ki] {
                                    self.r.fail(Rule::TightPacking, || format!("{d:?} slot {s}: valid {} after an invalid position of the same kind", k.name()));
                                }
                                if let Some(fs) = first_free[ki]
                                    && fs < s
                                {
                                    self.r.fail(Rule::TightPacking, || format!("{d:?} slot {s}: {} packed though slot {fs} had a free position for it", k.name()));
                                }
                                counts[ki] += 1;
                                if let Some((p, c)) = Ll::chan(m.kind) {
                                    credit_use[p][c] += 1;
                                }
                                if k.is_dh() {
                                    dh_count += 1;
                                    dh_kinds.push(*k);
                                }
                            }
                            None => {
                                seen_invalid[ki] = true;
                                if first_free[ki].is_none() {
                                    first_free[ki] = Some(s);
                                }
                            }
                        }
                    }
                    let mdh_fmt = fmt.iter().filter(|k| k.is_dh()).count() > 1;
                    let valid_dh_here = ms.iter().flatten().filter(|m| m.kind.is_dh()).count();
                    if mdh_fmt {
                        self.r.chk(Rule::MdhRules, valid_dh_here > 1 && hdr.sz && !hdr.be && self.cfg.mdh, || format!("{d:?} slot {s}: MDH format {fm} with {valid_dh_here} valid data headers, Sz={}, BE={}, MDH {}", hdr.sz, hdr.be, self.cfg.mdh));
                    }
                    if valid_dh_here > 0 {
                        // data of this header starts after this slot
                        hdr_pending += valid_dh_here * if hdr.sz { 4 } else { 2 } + if hdr.be { 1 } else { 0 };
                    }
                }
            }
        }
        if dh_count > 1 {
            // more than one valid data header in the flit only through an MDH slot
            let in_mdh = slots.iter().any(|sl| matches!(sl, Slot::Msgs(fm, ms) if ms.iter().flatten().filter(|m| m.kind.is_dh()).count() > 1 && { let _ = fm; true }));
            self.r.chk(Rule::MdhRules, in_mdh && dh_count == slots.iter().map(|sl| if let Slot::Msgs(_, ms) = sl { ms.iter().flatten().filter(|m| m.kind.is_dh()).count() } else { 0 }).max().unwrap_or(0), || format!("{d:?} {dh_count} data headers in a flit outside a single MDH slot"));
        }
        if remaining_roll > 0 && roll > 0 {
            self.r.fail(Rule::Rollover, || format!("{d:?} {remaining_roll} rollover chunks (of {roll}) not placed in slots 1 to 3"));
            remaining_roll = 0;
        }
        // slot 0 only has 96 bits: all-data is required when the owed chunks exceed three
        self.ep[i].tx_roll = remaining_roll + hdr_pending;
        // Sz / BE
        for k in &dh_kinds {
            let bad = match k {
                Kind::M2sRwd => !hdr.sz,
                Kind::H2dDh | Kind::S2mDrs => hdr.be,
                _ => false,
            };
            self.r.chk(Rule::SzBe, !bad, || format!("{d:?} {} with Sz={} BE={}", k.name(), hdr.sz, hdr.be));
        }
        // max messages per type
        for k in Kind::ALL {
            let mx = Ll::max_per_flit(k);
            if mx > 0 {
                self.r.chk(Rule::MaxMessages, counts[k as usize] <= th("CXL-FL6", k as u32, mx as i64) as usize, || format!("{d:?} {} messages of {}, maximum {mx}", counts[k as usize], k.name()));
            }
        }
        // credits
        let mut neg = false;
        for p in 0..2 {
            for c in 0..3 {
                let e = &mut self.ep[i];
                e.credits[p][c] -= credit_use[p][c];
                if e.credits[p][c] < 0 {
                    neg = true;
                    e.credits[p][c] = 0;
                }
            }
        }
        self.r.chk(Rule::CreditAccounting, !neg, || format!("{d:?} message sent without a credit of its class"));
        // credit return fields
        let mut c = Ctl::new(CtlKind::RetryIdle);
        c.req_crd = hdr.req_crd;
        c.data_crd = hdr.data_crd;
        c.rsp_crd = hdr.rsp_crd;
        self.credit_enc(d, &c);
        // Ak
        let mut returns = 0;
        if hdr.ak {
            let pend = self.ep[i].num_ack;
            self.r.chk(Rule::AckGranularity, pend >= th("CXL-LL8", 0, 8) as u32, || format!("{d:?} Ak set with {pend} Acks pending"));
            let e = &mut self.ep[i];
            e.num_ack = e.num_ack.saturating_sub(8);
            e.force_wait = 0;
            returns = 8;
        }
        self.retryable_tx(d, f, returns >= 1, returns);
        // forcing
        let thr = self.cfg.ack_force;
        let e = &mut self.ep[i];
        if e.num_ack >= thr {
            e.force_wait += 1;
            let w = e.force_wait;
            let win = th("CXL-LL11", 0, self.cfg.force_window as i64) as u32;
            if w > win {
                self.r.fail(Rule::LlcrdForcing, || format!("{d:?} {} Acks pending (threshold {thr}) for {w} flits without an Ack-carrying flit", self.ep[i].num_ack));
                self.ep[i].force_wait = 0;
            }
        } else {
            e.force_wait = 0;
        }
    }

    // ---------------------------------------------------------------------------------------------------------------
    // receive side
    // ---------------------------------------------------------------------------------------------------------------

    fn rx(&mut self, d: Dir, f: Option<&[u8; 66]>) {
        // the receiver is the endpoint that transmits in the other direction
        let r = dix(d.other());
        let Some(f) = f else {
            let e = &mut self.ep[r];
            if !e.in_retry {
                e.in_retry = true;
                e.req_owed = true;
                e.owed_at = self.r.now;
            }
            e.prev_frame_rx = false;
            return;
        };
        let dec;
        let f = match self.plain_log[dix(d)].iter().rev().find(|(w, _)| w == f) {
            Some((_, p)) => {
                dec = *p;
                &dec
            }
            None => f,
        };
        self.ep[r].saw_clean_rx = true;
        // retry sequences
        if f[0] & 1 != 0 && !(self.ep[r].rx_roll >= 4 && !self.ep[r].in_retry) {
            let c = Ctl::unpack(&f[..64]);
            match c.kind {
                CtlKind::RetryFrame => {
                    self.ep[r].prev_frame_rx = true;
                    return;
                }
                CtlKind::RetryReq { eseq, num_retry, .. } if self.ep[r].prev_frame_rx => {
                    self.ep[r].prev_frame_rx = false;
                    self.ep[r].peer_req = Some((num_retry, eseq));
                    self.ep[r].ack_owed = true;
                    self.ep[r].owed_at = self.r.now;
                    return;
                }
                CtlKind::RetryAck { .. } if self.ep[r].prev_frame_rx => {
                    self.ep[r].prev_frame_rx = false;
                    let e = &mut self.ep[r];
                    e.in_retry = false;
                    e.waiting_ack = false;
                    e.req_owed = false;
                    return;
                }
                CtlKind::RetryIdle => {
                    self.ep[r].prev_frame_rx = false;
                    return;
                }
                _ => {}
            }
        }
        self.ep[r].prev_frame_rx = false;
        if self.ep[r].in_retry {
            return;
        }
        // good retryable flit: count it
        let all_data = self.ep[r].rx_roll >= 4;
        let wrap = self.ep[r].peer_wrap;
        let e = &mut self.ep[r];
        e.rx_eseq = (e.rx_eseq + 1) % (wrap + 1);
        e.num_ack += 1;
        if !e.waiting_ack {
            e.req_nr_next = 0;
        }
        if all_data {
            e.rx_roll -= 4;
            return;
        }
        if f[0] & 1 != 0 {
            let c = Ctl::unpack(&f[..64]);
            match c.kind {
                CtlKind::InitParam { llr_wrap, .. } => {
                    e.got_param = true;
                    e.peer_wrap = llr_wrap as usize;
                    e.rx_eseq = 1 % (llr_wrap as usize + 1);
                }
                CtlKind::Llcrd { ack } => {
                    let full = (ack & 0xF7) as i64 | (c.ak as i64) << 3;
                    e.num_free = (e.num_free + full).min(e.size as i64);
                    self.apply_credits(r, d, &c);
                }
                _ => {}
            }
            return;
        }
        if let Flit::Protocol { hdr, slots } = Flit::decode(f, d, false) {
            let e = &mut self.ep[r];
            if hdr.ak {
                e.num_free = (e.num_free + 8).min(e.size as i64);
            }
            let mut c = Ctl::new(CtlKind::RetryIdle);
            c.req_crd = hdr.req_crd;
            c.data_crd = hdr.data_crd;
            c.rsp_crd = hdr.rsp_crd;
            self.apply_credits(r, d, &c);
            // rollover shadow
            let e = &mut self.ep[r];
            let mut roll = e.rx_roll;
            let mut r_left = roll;
            let mut pend = 0usize;
            for (s, sl) in slots.iter().enumerate() {
                match sl {
                    Slot::Data(_) => {
                        if r_left > 0 && s >= 1 {
                            r_left -= 1;
                        } else {
                            pend = pend.saturating_sub(1);
                        }
                    }
                    Slot::Msgs(_, ms) => {
                        let n = ms.iter().flatten().filter(|m| m.kind.is_dh()).count();
                        pend += n * if hdr.sz { 4 } else { 2 } + if n > 0 && hdr.be { 1 } else { 0 };
                    }
                    _ => {}
                }
            }
            roll = r_left + pend;
            e.rx_roll = roll;
        }
    }

    fn apply_credits(&mut self, r: usize, d: Dir, c: &Ctl) {
        // credits received by endpoint `r` (transmit direction other than `d`)
        let to_up = d == Dir::Dn;
        let cfg = self.cfg;
        let e = &mut self.ep[r];
        for (ch, v) in [c.req_crd, c.data_crd, c.rsp_crd].into_iter().enumerate() {
            let (mem, n) = crd_decode(v);
            if n == 0 {
                continue;
            }
            let p = mem as usize;
            let reserved = (to_up && mem && ch == 0) || (!to_up && mem && ch == 2);
            let en = if p == 0 { cfg.cache } else { cfg.mem };
            if reserved || !en {
                continue;
            }
            e.credits[p][ch] = (e.credits[p][ch] + n as i64).min(CREDIT_MAX as i64);
        }
    }
}
