// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The time-driven eARC nodes: the eARC RX (Slave, the Figure 9-23 state machine, COMMA sender, register file and Capabilities Data Structure) and the eARC TX (Master,
//! Figure 9-22, heartbeat, status handshake, Capabilities Data Structure read and latency request), and a wired bench ([`EarcBus`]) with the checker on the line.

use super::*;

/// Collects the level changes of the resolved line while the node itself is not driving and returns a decoded packet after the line was quiet for [`QUIET`].
#[derive(Clone, Debug, Default)]
struct Rcv {
    edges: Vec<Ps>,
    last: bool,
    primed: bool,
    was_own: bool,
}

impl Rcv {
    fn feed(&mut self, t: Ps, line: bool, own: bool) {
        if !self.primed {
            self.last = line;
            self.primed = true;
        }
        if own || self.was_own {
            // the node's own bursts and its release edge are not input
            self.edges.clear();
            self.last = line;
            self.was_own = own;
            return;
        }
        if line != self.last {
            self.last = line;
            self.edges.push(t);
        }
    }
    fn wake(&self) -> Option<Ps> {
        self.edges.last().map(|e| e + QUIET)
    }
    /// A finished burst: the packet (when framing, ECC and parity are right) and the end time of its parity bit.
    fn take(&mut self, t: Ps) -> Option<(Option<Pkt>, Ps)> {
        let last = *self.edges.last()?;
        if t < last + QUIET {
            return None;
        }
        let e = std::mem::take(&mut self.edges);
        let d = decode_edges(&e, 26);
        let ok = d.bits.len() == 26 && !d.broken && d.bits[..6].iter().all(|b| *b) && d.bits[6..10].iter().all(|b| !*b) && !d.bits[11];
        let p = ok.then(|| Pkt::from_bits(&d.bits)).filter(|p| p.ecc == ecc5(p.cd, p.rsvd, p.payload) && p.parity == p.parity_ok_value());
        Some((p, if d.end == 0 { last } else { d.end }))
    }
}

/// What a node does wrong on purpose (fault injection for the negative tests and the end-to-end runs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PktFault {
    #[default]
    None,
    BadEcc,
    BadParity,
    /// A packet of 27 bits.
    Framing,
}

fn faulty_bits(p: Pkt, fault: Option<(u32, PktFault)>, n: u32) -> Vec<bool> {
    match fault {
        Some((k, PktFault::BadEcc)) if k == n => p.bad_ecc().bits(),
        Some((k, PktFault::BadParity)) if k == n => p.bad_parity().bits(),
        Some((k, PktFault::Framing)) if k == n => {
            let mut b = p.bits();
            b.push(true);
            b
        }
        _ => p.bits(),
    }
}

#[derive(Clone, Debug)]
pub struct RxCfg {
    /// Time from HPD high to the first COMMA.
    pub conn_start: Ps,
    pub comma_on: Ps,
    pub comma_off: Ps,
    pub comma_pairs: u32,
    /// Delay between the parity bit of the Master packet and the start of the response.
    pub turnover: Ps,
    pub bt: BitTime,
    /// Lost heartbeat timeout (120 .. 130 ms).
    pub lost_hb: Ps,
    /// Discovery timeout: back to idle this long after entering discovery without a heartbeat.
    pub disc_timeout: Ps,
    pub cds: Vec<u8>,
    pub latency: u8,
    /// Fault on the n-th response packet (counting from 0).
    pub fault_at: Option<(u32, PktFault)>,
    /// Acknowledge every Device ID (instead of NACK for the unsupported ones).
    pub ack_all_devices: bool,
    /// Reserved bit set in EARC_RX_STAT.
    pub stat_reserved: bool,
    /// Answer Master packets at all.
    pub respond: bool,
    /// Report EARC_HPD; `earc_hpd_pulse` = (after entering eARC, length): EARC_HPD low for that time.
    pub earc_hpd: bool,
    pub earc_hpd_pulse: Option<(Ps, Ps)>,
    /// Leave the eARC / discovery state this long after HPD went low (None: at once).
    pub disconn_delay: Option<Ps>,
}

impl Default for RxCfg {
    fn default() -> RxCfg {
        RxCfg {
            conn_start: 100 * MS,
            comma_on: 10 * MS,
            comma_off: 10 * MS,
            comma_pairs: 10,
            turnover: 10 * US,
            bt: BitTime::default(),
            lost_hb: 125 * MS,
            disc_timeout: 280 * MS,
            cds: cds::build(&[cds::Block { id: 1, payload: vec![0x09, 0x07, 0x07] }, cds::Block::audio_stream_layout(false, 0, 1)]),
            latency: 40,
            fault_at: None,
            ack_all_devices: false,
            stat_reserved: false,
            respond: true,
            earc_hpd: true,
            earc_hpd_pulse: None,
            disconn_delay: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RxSt {
    Idle1,
    Disc,
    Earc,
    Idle2,
}

/// The eARC RX (Slave) of Figure 9-23.
#[derive(Clone, Debug)]
pub struct EarcRx {
    pub cfg: RxCfg,
    tx: Tx,
    rcv: Rcv,
    hpd: bool,
    hpd_seen: Option<bool>,
    hpd_rise: Ps,
    hpd_fall: Option<Ps>,
    disc_entry: Ps,
    next_on: Option<Ps>,
    pairs: u32,
    st: RxSt,
    last_hb: Ps,
    ph: u8,
    dev: u8,
    off: u8,
    idx: u8,
    resp_n: u32,
    pub rx_stat: u8,
    pub tx_stat: u8,
    pub latency_req: u8,
    pub hb_writes: u32,
    pub cds_reads: u32,
    pub entered_earc: u32,
    t_earc: Ps,
    pending: Option<(Ps, Pkt)>,
}

impl EarcRx {
    pub fn new(cfg: RxCfg) -> EarcRx {
        EarcRx {
            cfg,
            tx: Tx::default(),
            rcv: Rcv::default(),
            hpd: false,
            hpd_seen: None,
            hpd_rise: 0,
            hpd_fall: None,
            disc_entry: 0,
            next_on: None,
            pairs: 0,
            st: RxSt::Idle1,
            last_hb: 0,
            ph: 0,
            dev: 0,
            off: 0,
            idx: 0,
            resp_n: 0,
            rx_stat: 0,
            tx_stat: 0,
            latency_req: 0,
            hb_writes: 0,
            cds_reads: 0,
            entered_earc: 0,
            t_earc: 0,
            pending: None,
        }
    }

    pub fn in_earc(&self) -> bool {
        self.st == RxSt::Earc
    }

    pub fn state_name(&self) -> &'static str {
        match self.st {
            RxSt::Idle1 => "IDLE1",
            RxSt::Disc => "DISC",
            RxSt::Earc => "eARC",
            RxSt::Idle2 => "IDLE2",
        }
    }

    /// The audio latency changed: ERX_LATENCY is updated and STAT_CHNG is set (9.5.3.5).
    pub fn update_latency(&mut self, ms: u8) {
        self.cfg.latency = ms;
        self.rx_stat |= stat::STAT_CHNG;
    }

    /// The Capabilities Data Structure was updated (CAP_CHNG is set, 9.5.3.4).
    pub fn update_cds(&mut self, cds: Vec<u8>) {
        self.cfg.cds = cds;
        self.rx_stat |= stat::CAP_CHNG;
    }

    fn enter_disc(&mut self, t: Ps) {
        self.st = RxSt::Disc;
        self.disc_entry = t;
        self.pairs = 0;
        self.next_on = Some(t);
        self.ph = 0;
        self.tx.clear();
        self.pending = None;
    }

    fn respond(&mut self, end: Ps, p: Pkt) {
        self.pending = Some((end + self.cfg.turnover, p));
    }

    /// The level this node drives at `t`; `line` is the resolved wire level and `hpd` the physical HPD.
    pub fn eval(&mut self, t: Ps, line: bool, hpd: bool) -> Option<bool> {
        if self.hpd_seen != Some(hpd) {
            if hpd {
                self.hpd_rise = t;
                self.hpd_fall = None;
            } else {
                self.hpd_fall = Some(t);
            }
            self.hpd_seen = Some(hpd);
        }
        self.hpd = hpd;
        if !hpd
            && self.st != RxSt::Idle1
            && self.hpd_fall.is_some_and(|f| t >= f + self.cfg.disconn_delay.unwrap_or(0))
        {
            self.st = RxSt::Idle1;
            self.tx.clear();
            self.next_on = None;
            self.pending = None;
            self.ph = 0;
            self.rx_stat = 0;
        }
        let own = self.tx.busy(t);
        self.rcv.feed(t, line, own);
        if self.st == RxSt::Idle1 && hpd && t >= self.hpd_rise + self.cfg.conn_start {
            self.enter_disc(t);
        }
        match self.st {
            RxSt::Disc => {
                if let Some(n) = self.next_on
                    && t >= n
                {
                    if self.pairs < self.cfg.comma_pairs {
                        self.tx.push(Burst::comma_on(n, self.cfg.comma_on, self.cfg.bt));
                        self.pairs += 1;
                        self.next_on = Some(n + self.cfg.comma_on + self.cfg.comma_off);
                    } else {
                        self.next_on = None;
                    }
                }
                if t >= self.disc_entry + self.cfg.disc_timeout {
                    self.st = RxSt::Idle2;
                    self.next_on = None;
                }
            }
            RxSt::Earc if t >= self.last_hb + self.cfg.lost_hb => {
                self.rx_stat = 0;
                self.enter_disc(t);
                if let Some(n) = self.next_on.take() {
                    self.tx.push(Burst::comma_on(n, self.cfg.comma_on, self.cfg.bt));
                    self.pairs += 1;
                    self.next_on = Some(n + self.cfg.comma_on + self.cfg.comma_off);
                }
            }
            _ => {}
        }
        if let Some((at, p)) = self.pending
            && t >= at
        {
            self.pending = None;
            let bits = faulty_bits(p, self.cfg.fault_at, self.resp_n);
            self.resp_n += 1;
            self.tx.push(Burst::bits(&bits, at, self.cfg.bt));
        }
        if !self.tx.busy(t)
            && let Some((p, end)) = self.rcv.take(t)
            && let Some(p) = p
            && matches!(self.st, RxSt::Disc | RxSt::Earc)
        {
            self.master_packet(end, p);
        }
        self.tx.level(t)
    }

    fn reg_read(&self, dev: u8, off: u8) -> Option<u8> {
        match (dev, off) {
            (DEV_STATUS, REG_RX_STAT) => {
                let mut v = self.rx_stat;
                if self.cfg.earc_hpd {
                    v |= stat::EARC_HPD;
                    if let Some((after, len)) = self.cfg.earc_hpd_pulse
                        && self.t_earc != 0
                        && self.last_hb >= self.t_earc + after
                        && self.last_hb < self.t_earc + after + len
                    {
                        v &= !stat::EARC_HPD;
                    }
                }
                if self.cfg.stat_reserved {
                    v |= 0x20;
                }
                Some(v)
            }
            (DEV_STATUS, REG_TX_STAT) => Some(self.tx_stat),
            (DEV_STATUS, REG_LATENCY) => Some(self.cfg.latency),
            (DEV_STATUS, REG_LATENCY_REQ) => Some(self.latency_req),
            (DEV_CDS, o) => Some(self.cfg.cds.get(o as usize).copied().unwrap_or(0)),
            _ => None,
        }
    }

    fn master_packet(&mut self, end: Ps, p: Pkt) {
        let ack = Pkt::cmd(OP_ACK);
        let nack = Pkt::cmd(OP_NACK);
        if !self.cfg.respond {
            return;
        }
        if p.cd {
            match p.payload {
                OP_READ | OP_WRITE => {
                    self.ph = if p.payload == OP_READ { 1 } else { 5 };
                    self.respond(end, ack);
                }
                OP_CONT | OP_RETRY if self.ph == 4 => {
                    if p.payload == OP_CONT {
                        self.idx = self.idx.wrapping_add(1);
                    }
                    let v = self.reg_read(self.dev, self.off.wrapping_add(self.idx.wrapping_sub(1))).unwrap_or(0);
                    self.respond(end, Pkt::data(v));
                }
                OP_STOP => {
                    self.ph = 0;
                    self.respond(end, ack);
                }
                _ => {}
            }
            return;
        }
        match self.ph {
            1 | 5 => {
                self.dev = p.payload;
                if matches!(p.payload, DEV_STATUS | DEV_CDS) || self.cfg.ack_all_devices {
                    self.ph += 1;
                    self.respond(end, ack);
                } else {
                    self.ph = 0;
                    self.respond(end, nack);
                }
            }
            2 | 6 => {
                self.off = p.payload;
                self.idx = 0;
                if self.reg_read(self.dev, self.off).is_some() {
                    self.ph = if self.ph == 2 { 4 } else { 7 };
                    if self.ph == 4 && self.dev == DEV_CDS {
                        self.cds_reads += 1;
                    }
                    self.respond(end, ack);
                } else {
                    self.ph = 0;
                    self.respond(end, nack);
                }
            }
            7 => {
                let reg = self.off.wrapping_add(self.idx);
                self.idx = self.idx.wrapping_add(1);
                if self.dev == DEV_STATUS {
                    match reg {
                        REG_TX_STAT => self.write_tx_stat(end, p.payload),
                        REG_LATENCY_REQ => self.latency_req = p.payload,
                        _ => {}
                    }
                }
                self.respond(end, ack);
            }
            _ => {}
        }
    }

    fn write_tx_stat(&mut self, t: Ps, v: u8) {
        self.tx_stat = v;
        self.hb_writes += 1;
        self.last_hb = t;
        if self.st == RxSt::Disc && v & stat::EARC_VALID != 0 {
            self.st = RxSt::Earc;
            self.next_on = None;
            self.rx_stat |= stat::CAP_CHNG;
            self.latency_req = 0;
            self.entered_earc += 1;
            self.t_earc = t;
        }
        if v & stat::CAP_CHNG_CONF != 0 {
            self.rx_stat &= !stat::CAP_CHNG;
        }
        if v & stat::STAT_CHNG_CONF != 0 {
            self.rx_stat &= !stat::STAT_CHNG;
        }
    }

    pub fn wake(&self, t: Ps) -> Option<Ps> {
        let mut w: Vec<Ps> = Vec::new();
        w.extend(self.tx.next(t));
        w.extend(self.next_on);
        w.extend(self.rcv.wake());
        w.extend(self.pending.map(|p| p.0));
        match self.st {
            RxSt::Idle1 if self.hpd => w.push(self.hpd_rise + self.cfg.conn_start),
            RxSt::Disc => w.push(self.disc_entry + self.cfg.disc_timeout),
            RxSt::Earc => w.push(self.last_hb + self.cfg.lost_hb),
            _ => {}
        }
        if let Some(f) = self.hpd_fall {
            w.push(f + self.cfg.disconn_delay.unwrap_or(0));
        }
        w.into_iter().filter(|x| *x > t).min()
    }
}

#[derive(Clone, Debug)]
pub struct TxCfg {
    /// When the sink drives HPD high.
    pub hpd_at: Ps,
    /// Physical HPD low pulse: (start, length).
    pub hpd_pulse: Option<(Ps, Ps)>,
    pub bt: BitTime,
    pub hb_period: Ps,
    /// Delay from the start of a COMMA OFF to the first heartbeat packet.
    pub first_hb_delay: Ps,
    pub min_commas: u32,
    /// Idle time after a response before the next Master packet.
    pub gap: Ps,
    /// Read the RX Capabilities Data Structure after CAP_CHNG was confirmed.
    pub read_cds: bool,
    pub latency_req: Option<u8>,
    pub fault_at: Option<(u32, PktFault)>,
    pub valid_bit: bool,
    /// Reserved bit 5 set in EARC_TX_STAT writes.
    pub reserved_bit: bool,
    /// Send the next packet this long after the previous one, not waiting for the response (0: wait for it).
    pub blind_gap: Ps,
    /// Number of heartbeats to send (None: forever).
    pub heartbeats: Option<u32>,
    /// HDMI_HPD cleared in the heartbeats `after .. after + len`.
    pub hdmi_hpd_pulse: Option<(u32, u32)>,
    /// Never copy CAP_CHNG to CAP_CHNG_CONF.
    pub no_conf_copy: bool,
    /// Read the capabilities this much later than allowed (test of TEARC_CDS_RD_MAX): None = read at once.
    pub cds_delay: Option<Ps>,
    /// Once: <eARC_READ> with an unsupported Device ID (the Slave has to answer <NACK>, 9.5.3.3.4).
    pub probe_bad_device: bool,
}

impl Default for TxCfg {
    fn default() -> TxCfg {
        TxCfg {
            hpd_at: 10 * MS,
            hpd_pulse: None,
            bt: BitTime::default(),
            hb_period: 50 * MS,
            first_hb_delay: 3 * MS,
            min_commas: 3,
            gap: 5 * US,
            read_cds: true,
            latency_req: Some(100),
            fault_at: None,
            valid_bit: true,
            reserved_bit: false,
            blind_gap: 0,
            heartbeats: None,
            hdmi_hpd_pulse: None,
            no_conf_copy: false,
            cds_delay: None,
            probe_bad_device: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resp {
    Ack,
    Data,
    /// <ACK> or <NACK>.
    AckNack,
}

#[derive(Clone, Copy, Debug)]
struct Step {
    pkt: Pkt,
    resp: Resp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TxSt {
    Idle1,
    Disc1,
    Earc,
}

/// The eARC TX (Master) of Figure 9-22.
#[derive(Clone, Debug)]
pub struct EarcTx {
    pub cfg: TxCfg,
    tx: Tx,
    rcv: Rcv,
    st: TxSt,
    hpd: bool,
    on_start: Option<Ps>,
    last_edge: Ps,
    last_on_end: Option<Ps>,
    valid_commas: u32,
    hb_at: Option<Ps>,
    steps: Vec<Step>,
    idx: usize,
    sent_end: Option<Ps>,
    send_at: Option<Ps>,
    read_data: Vec<u8>,
    seq_kind: u8,
    pkt_n: u32,
    pub heartbeats_done: u32,
    pub failures: u32,
    pub rx_stat_seen: u8,
    pub cds_seen: Vec<u8>,
    cap_conf: bool,
    stat_conf: bool,
    hdmi_hpd: bool,
    cds_todo: Option<Ps>,
    lat_todo: bool,
    probe_todo: bool,
    last_hb_start: Ps,
    pub latency_seen: Option<u8>,
    pub cds_reads: u32,
}

impl EarcTx {
    pub fn new(cfg: TxCfg) -> EarcTx {
        EarcTx {
            lat_todo: cfg.latency_req.is_some(),
            probe_todo: cfg.probe_bad_device,
            cfg,
            tx: Tx::default(),
            rcv: Rcv::default(),
            st: TxSt::Idle1,
            hpd: false,
            on_start: None,
            last_edge: 0,
            last_on_end: None,
            valid_commas: 0,
            hb_at: None,
            steps: Vec::new(),
            idx: 0,
            sent_end: None,
            send_at: None,
            read_data: Vec::new(),
            seq_kind: 0,
            pkt_n: 0,
            heartbeats_done: 0,
            failures: 0,
            rx_stat_seen: 0,
            cds_seen: Vec::new(),
            cap_conf: false,
            stat_conf: false,
            hdmi_hpd: true,
            cds_todo: None,
            last_hb_start: 0,
            latency_seen: None,
            cds_reads: 0,
        }
    }

    pub fn in_earc(&self) -> bool {
        self.st == TxSt::Earc
    }

    fn seq_read(dev: u8, off: u8, n: usize) -> Vec<Step> {
        let s = |pkt, resp| Step { pkt, resp };
        let mut v = vec![s(Pkt::cmd(OP_READ), Resp::Ack), s(Pkt::data(dev), Resp::Ack), s(Pkt::data(off), Resp::Ack)];
        for _ in 0..n {
            v.push(s(Pkt::cmd(OP_CONT), Resp::Data));
        }
        v.push(s(Pkt::cmd(OP_STOP), Resp::Ack));
        v
    }

    fn seq_write(dev: u8, off: u8, data: &[u8]) -> Vec<Step> {
        let s = |pkt, resp| Step { pkt, resp };
        let mut v = vec![s(Pkt::cmd(OP_WRITE), Resp::Ack), s(Pkt::data(dev), Resp::Ack), s(Pkt::data(off), Resp::Ack)];
        for d in data {
            v.push(s(Pkt::data(*d), Resp::Ack));
        }
        v.push(s(Pkt::cmd(OP_STOP), Resp::Ack));
        v
    }

    fn start(&mut self, t: Ps, kind: u8, steps: Vec<Step>) {
        self.steps = steps;
        self.idx = 0;
        self.seq_kind = kind;
        self.send_at = Some(t);
        self.sent_end = None;
        self.read_data.clear();
    }

    fn fail(&mut self) {
        self.steps.clear();
        self.sent_end = None;
        self.send_at = None;
        self.failures += 1;
        self.st = TxSt::Disc1;
        self.valid_commas = 0;
        self.last_on_end = None;
        self.hb_at = None;
        self.cap_conf = false;
        self.stat_conf = false;
        self.lat_todo = self.cfg.latency_req.is_some();
    }

    fn next_step(&mut self, t: Ps) {
        let Some(step) = self.steps.get(self.idx).copied() else {
            return;
        };
        let bits = faulty_bits(step.pkt, self.cfg.fault_at, self.pkt_n);
        self.pkt_n += 1;
        let b = Burst::bits(&bits, t, self.cfg.bt);
        self.sent_end = Some(b.end);
        self.tx.push(b);
        self.send_at = None;
    }

    fn seq_done(&mut self, t: Ps) {
        match self.seq_kind {
            1 => {
                let rx = self.read_data.first().copied().unwrap_or(0);
                self.rx_stat_seen = rx;
                if rx & stat::CAP_CHNG != 0 && !self.cfg.no_conf_copy {
                    if !self.cap_conf {
                        self.cds_todo = self.cfg.read_cds.then_some(t + self.cfg.cds_delay.unwrap_or(0));
                    }
                    self.cap_conf = true;
                } else if rx & stat::CAP_CHNG == 0 {
                    self.cap_conf = false;
                }
                self.stat_conf = rx & stat::STAT_CHNG != 0;
                let mut v = 0;
                if self.hdmi_hpd {
                    v |= stat::HDMI_HPD;
                }
                if self.cfg.valid_bit {
                    v |= stat::EARC_VALID;
                }
                if self.cap_conf {
                    v |= stat::CAP_CHNG_CONF;
                }
                if self.stat_conf {
                    v |= stat::STAT_CHNG_CONF;
                }
                if self.cfg.reserved_bit {
                    v |= 0x20;
                }
                if let Some((after, len)) = self.cfg.hdmi_hpd_pulse
                    && (after..after + len).contains(&self.heartbeats_done)
                {
                    v &= !stat::HDMI_HPD;
                    self.hdmi_hpd = false;
                } else {
                    self.hdmi_hpd = true;
                }
                let st = Self::seq_write(DEV_STATUS, REG_TX_STAT, &[v]);
                self.start(t + self.cfg.gap, 2, st);
            }
            2 => {
                self.heartbeats_done += 1;
                self.st = TxSt::Earc;
                if let Some(at) = self.cds_todo
                    && !self.cap_conf_pending()
                    && t >= at
                {
                    self.cds_todo = None;
                    let st = Self::seq_read(DEV_CDS, 0, 256);
                    self.start(t + self.cfg.gap, 3, st);
                } else if self.lat_todo {
                    self.lat_todo = false;
                    let st = Self::seq_write(DEV_STATUS, REG_LATENCY_REQ, &[self.cfg.latency_req.unwrap_or(0)]);
                    self.start(t + self.cfg.gap, 4, st);
                } else if self.probe_todo {
                    self.probe_todo = false;
                    let s = |pkt, resp| Step { pkt, resp };
                    let st = vec![s(Pkt::cmd(OP_READ), Resp::Ack), s(Pkt::data(0x55), Resp::AckNack)];
                    self.start(t + self.cfg.gap, 6, st);
                } else if self.stat_conf {
                    self.stat_conf = false;
                    let st = Self::seq_read(DEV_STATUS, REG_LATENCY, 1);
                    self.start(t + self.cfg.gap, 5, st);
                }
            }
            3 => {
                self.cds_seen = std::mem::take(&mut self.read_data);
                self.cds_reads += 1;
            }
            5 => self.latency_seen = self.read_data.first().copied(),
            _ => {}
        }
    }

    /// The structure may be read once CAP_CHNG_CONF has been cleared again (the RX cleared CAP_CHNG after the confirmation).
    fn cap_conf_pending(&self) -> bool {
        false
    }

    fn heartbeat(&mut self, t: Ps) {
        self.last_hb_start = t;
        let st = Self::seq_read(DEV_STATUS, REG_RX_STAT, 1);
        self.start(t, 1, st);
    }

    /// `(HPD level, level driven on the line)` at `t` for the resolved line level `line`.
    pub fn eval(&mut self, t: Ps, line: bool) -> (bool, Option<bool>) {
        let mut hpd = t >= self.cfg.hpd_at;
        if let Some((s, l)) = self.cfg.hpd_pulse
            && t >= s
            && t < s + l
        {
            hpd = false;
        }
        if hpd != self.hpd {
            self.hpd = hpd;
            if hpd {
                self.st = TxSt::Disc1;
                self.valid_commas = 0;
                self.last_on_end = None;
                self.on_start = None;
            } else {
                self.st = TxSt::Idle1;
                self.tx.clear();
                self.steps.clear();
                self.sent_end = None;
                self.send_at = None;
                self.hb_at = None;
                self.lat_todo = self.cfg.latency_req.is_some();
            }
        }
        let own = self.tx.busy(t);
        let before = self.rcv.edges.len();
        self.rcv.feed(t, line, own);
        if self.rcv.edges.len() != before {
            self.last_edge = t;
            if self.on_start.is_none() && self.st == TxSt::Disc1 && self.steps.is_empty() {
                self.on_start = Some(t);
            }
        }
        if let Some(s) = self.on_start
            && t >= self.last_edge + QUIET
            && self.st == TxSt::Disc1
            && self.steps.is_empty()
        {
            let dur = self.last_edge - s;
            self.on_start = None;
            self.rcv.edges.clear();
            if (8 * MS..=12 * MS).contains(&dur) {
                let ok_off = self.last_on_end.is_none_or(|e| (8 * MS..=12 * MS).contains(&(s - e)));
                self.valid_commas = if ok_off { self.valid_commas + 1 } else { 1 };
                self.last_on_end = Some(self.last_edge + T_BIT);
                if self.valid_commas >= self.cfg.min_commas && self.hb_at.is_none() && self.steps.is_empty() {
                    self.hb_at = Some(self.last_edge + T_BIT + self.cfg.first_hb_delay);
                }
            } else {
                self.valid_commas = 0;
            }
        }
        if let Some(a) = self.hb_at
            && t >= a
            && self.steps.is_empty()
        {
            self.hb_at = None;
            if self.cfg.heartbeats.is_none_or(|n| self.heartbeats_done < n) {
                self.heartbeat(t);
            }
        }
        if self.st == TxSt::Earc && self.steps.is_empty() && self.hb_at.is_none() {
            self.hb_at = Some(self.last_hb_start + self.cfg.hb_period);
        }
        if let Some(at) = self.send_at
            && t >= at
        {
            self.next_step(at);
        }
        if let Some(end) = self.sent_end {
            if self.cfg.blind_gap != 0 {
                if t >= end + self.cfg.blind_gap {
                    self.idx += 1;
                    self.sent_end = None;
                    if self.idx >= self.steps.len() {
                        self.steps.clear();
                        self.seq_done(t);
                    } else {
                        self.send_at = Some(t);
                    }
                }
            } else if let Some((p, rend)) = self.rcv.take(t) {
                let step = self.steps[self.idx];
                let good = p.is_some_and(|p| match step.resp {
                    Resp::Ack => p.cd && p.payload == OP_ACK,
                    Resp::Data => !p.cd,
                    Resp::AckNack => p.cd && (p.payload == OP_ACK || p.payload == OP_NACK),
                });
                if good {
                    if step.resp == Resp::Data {
                        self.read_data.push(p.unwrap().payload);
                    }
                    self.idx += 1;
                    self.sent_end = None;
                    if self.seq_kind == 3 && cds::complete(&self.read_data) && self.idx < self.steps.len() - 1 {
                        self.idx = self.steps.len() - 1;
                    }
                    if self.idx >= self.steps.len() {
                        self.steps.clear();
                        self.seq_done(rend);
                    } else {
                        self.send_at = Some(rend.max(t) + self.cfg.gap);
                    }
                } else {
                    self.fail();
                }
            } else if t > end + 30 * US && self.rcv.edges.is_empty() {
                self.fail();
            }
        }
        (hpd, self.tx.level(t))
    }

    pub fn wake(&self, t: Ps) -> Option<Ps> {
        let mut w: Vec<Ps> = Vec::new();
        w.extend(self.tx.next(t));
        w.extend(self.hb_at);
        w.extend(self.send_at);
        w.extend(self.rcv.wake());
        w.extend(self.sent_end.map(|e| e + 30 * US + 1));
        w.extend(self.sent_end.filter(|_| self.cfg.blind_gap != 0).map(|e| e + self.cfg.blind_gap));
        if self.on_start.is_some() {
            w.push(self.last_edge + QUIET);
        }
        w.push(self.cfg.hpd_at);
        if let Some((s, l)) = self.cfg.hpd_pulse {
            w.push(s);
            w.push(s + l);
        }
        w.into_iter().filter(|x| *x > t).min()
    }
}

/// A wired bench: eARC TX, eARC RX, the line (idle high, one driver at a time) and the checker.
pub struct EarcBus {
    pub tx: EarcTx,
    pub rx: EarcRx,
    pub chk: CmChecker,
    pub t: Ps,
    pub line: bool,
    pub hpd: bool,
    pub m: Option<bool>,
    pub s: Option<bool>,
    pub quantum: Ps,
}

impl EarcBus {
    pub fn new(tx: TxCfg, rx: RxCfg) -> EarcBus {
        let mut chk = CmChecker::new(Rev::V21);
        chk.cfg.tx_reads_cds = tx.read_cds;
        EarcBus { tx: EarcTx::new(tx), rx: EarcRx::new(rx), chk, t: 0, line: true, hpd: false, m: None, s: None, quantum: 50 * US }
    }

    fn settle(&mut self) {
        for _ in 0..8 {
            let (hpd, m) = self.tx.eval(self.t, self.line);
            let s = self.rx.eval(self.t, self.line, hpd);
            let nl = m.or(s).unwrap_or(true);
            let same = nl == self.line && hpd == self.hpd && m == self.m && s == self.s;
            self.line = nl;
            self.hpd = hpd;
            self.m = m;
            self.s = s;
            if same {
                return;
            }
        }
        panic!("eARC bench: the line does not settle at t={}", self.t);
    }

    pub fn run(&mut self, t_end: Ps) {
        while self.t < t_end {
            self.settle();
            self.chk.eval(self.t, self.hpd, self.m, self.s);
            let next = [self.tx.wake(self.t), self.rx.wake(self.t)].into_iter().flatten().min().unwrap_or(self.t + self.quantum);
            self.t = next.min(self.t + self.quantum).max(self.t + 1);
        }
    }
}
