// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One end of an HMC link at FLIT granularity: the link master (sequence numbers, forward / return retry pointers, retry buffer, StartRetry and LinkRetry sequences, token
//! flow control) and the link slave (packet assembly, LNG / CRC / sequence checks, error abort mode, IRTRY counters). HMC 2.1 "Link Layer", "Packet Flow Control",
//! "Link Retry". Call `rx` with the FLIT that arrived in a clock and `tx` for the FLIT to send in that clock (a FLIT of zeros is a NULL FLIT).

use crate::cmd::{self, Kind};
use crate::pkt::{CrcState, Flit, Packet, Rev, rtc_code_for, rtc_tokens};
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct LinkCfg {
    pub rev: Rev,
    /// IRTRY packets per StartRetry / LinkRetry stream ("Init_Retry Packet Transmit Number"; defined here, the Register Addendum is not on disk)
    pub irtry_tx: u32,
    /// consecutive IRTRY packets with a flag that make the slave act ("Init_Retry Packet Receiver Number", defined here)
    pub irtry_rx: u32,
    /// retry timer in FLIT times (at least 3 times the retry buffer full period: 3 * 512, defined here)
    pub retry_timeout: u64,
    /// retry attempt limit (defined here)
    pub retry_limit: u32,
    /// size of this end's link input buffer in FLITs (announced with TRETs)
    pub rx_tokens: u32,
    /// response open loop mode: the transmitter needs no tokens (HMC 2.1 "Response Open Loop Mode")
    pub open_loop: bool,
    /// NULL FLITs sent after the link layer became active before the first non-NULL flow packet (steps 5e, 5f)
    pub null_hold: u32,
}

impl LinkCfg {
    pub fn new(rev: Rev) -> LinkCfg {
        LinkCfg { rev, irtry_tx: 6, irtry_rx: 3, retry_timeout: 3 * 512, retry_limit: 3, rx_tokens: 128, open_loop: false, null_hold: 32 }
    }
    /// retry buffer positions: 2^FRP bits (512 for 2.1, 256 for 1.1)
    pub fn frp_mod(&self) -> u32 {
        match self.rev {
            Rev::V2_1 => 512,
            Rev::V1_1 => 256,
        }
    }
}

/// Protocol-fault injection points of a link end (one-shot behaviours used by the tests and the fault runs of the end-to-end benches).
#[derive(Clone, Copy, Default, Debug)]
pub struct Quirks {
    /// do not start the StartRetry stream after the next error abort
    pub no_start_retry: bool,
    /// do not run the LinkRetry sequence after the next StartRetry threshold
    pub no_clear_error: bool,
    /// change a reserved header bit of the first retransmitted packet (the CRC is recomputed)
    pub replay_alter: bool,
    /// add this to the SEQ of the first retransmitted packet (mod 8, the CRC is recomputed); 0 = off
    pub replay_seq_add: u8,
    /// send a new packet before the saved packets are retransmitted
    pub new_before_replay: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// before the CRC is generated: the fault is a protocol fault
    Pre,
    /// after the CRC was generated: the packet leaves with a wrong CRC
    Post,
}

pub type PacketHook = Box<dyn FnMut(&mut Packet, Stage) + Send>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cause {
    Crc,
    Seq,
    Lng,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ev {
    /// a good transaction-layer packet (request or response) for the upper layer; it holds `lng` tokens of the input buffer until `release`
    Rx(Packet),
    /// a previously poisoned packet: the upper layer drops it and must release its tokens
    RxPoisoned(Packet),
    ErrorAbort(Cause),
    ErrorAbortCleared,
    /// the slave counted the StartRetry threshold: the master runs the LinkRetry sequence
    StartRetry,
    RetryFailed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Normal,
    StartRetry(u32),
    LinkRetryInit(u32),
    LinkRetryFlit(usize),
}

pub struct LinkEnd {
    pub cfg: LinkCfg,
    // ---- master ----
    out_q: VecDeque<Packet>,
    cur: VecDeque<Flit>,
    saved: VecDeque<Packet>,
    wptr: u32,
    seq: u8,
    pub tokens: i64,
    ret_tokens: u32,
    rrp_val: u16,
    rrp_pending: bool,
    mode: Mode,
    pending_start: bool,
    pending_link_retry: bool,
    null_left: u32,
    // ---- slave ----
    asm: Vec<Flit>,
    asm_len: usize,
    rx_seq: u8,
    pub error_abort: bool,
    start_cnt: u32,
    clear_cnt: u32,
    timer: u64,
    attempts: u32,
    pub failed: bool,
    pub quirks: Quirks,
    /// called for every packet the master sends (saved and unsaved), before and after the CRC generation
    pub hook: Option<PacketHook>,
    // ---- statistics ----
    pub stat_retries: u64,
    pub stat_replayed: u64,
    pub stat_rx_crc_errors: u64,
}

impl LinkEnd {
    pub fn new(cfg: LinkCfg) -> LinkEnd {
        let null_left = cfg.null_hold;
        let ret = cfg.rx_tokens;
        LinkEnd {
            cfg,
            out_q: VecDeque::new(),
            cur: VecDeque::new(),
            saved: VecDeque::new(),
            wptr: 0,
            seq: 1,
            tokens: 0,
            ret_tokens: ret,
            rrp_val: 0,
            rrp_pending: false,
            mode: Mode::Normal,
            pending_start: false,
            pending_link_retry: false,
            null_left,
            asm: Vec::new(),
            asm_len: 0,
            rx_seq: 0,
            error_abort: false,
            start_cnt: 0,
            clear_cnt: 0,
            timer: 0,
            attempts: 0,
            failed: false,
            quirks: Quirks::default(),
            hook: None,
            stat_retries: 0,
            stat_replayed: 0,
            stat_rx_crc_errors: 0,
        }
    }

    /// Queue a transaction-layer packet (request or response); CRC, SEQ, FRP, RRP and RTC are filled in when it is sent.
    pub fn send(&mut self, p: Packet) {
        self.out_q.push_back(p);
    }

    /// A (re)training finished: the NULL FLITs of the hold period follow and a packet in the middle of reception or transmission is gone (the link was quiesced).
    pub fn restart(&mut self) {
        self.null_left = self.cfg.null_hold;
        self.asm.clear();
        self.cur.clear();
    }

    pub fn queued(&self) -> usize {
        self.out_q.len()
    }

    /// The upper layer forwarded packets: `n` FLITs of the input buffer are free again (tokens to return).
    pub fn release(&mut self, n: u32) {
        self.ret_tokens += n;
    }

    pub fn pending_tokens(&self) -> u32 {
        self.ret_tokens
    }

    pub fn saved_flits(&self) -> u32 {
        self.saved.iter().map(|p| p.flits() as u32).sum()
    }

    pub fn saved_packets(&self) -> usize {
        self.saved.len()
    }

    pub fn idle(&self) -> bool {
        self.out_q.is_empty() && self.cur.is_empty() && self.mode == Mode::Normal && !self.pending_start && !self.pending_link_retry && self.ret_tokens == 0 && !self.rrp_pending
    }

    fn rtc_encode(&self, n: u32) -> (u8, u32) {
        match self.cfg.rev {
            Rev::V2_1 => {
                let c = rtc_code_for(n.min(64) as u16);
                (c, rtc_tokens(c) as u32)
            }
            Rev::V1_1 => {
                let k = n.min(31);
                (k as u8, k)
            }
        }
    }

    fn make_flow(&self, code: u8) -> Packet {
        Packet::new(self.cfg.rev, code)
    }

    /// Fill the tail of a packet that is saved for retransmission and queue its FLITs.
    fn emit_saved(&mut self, mut p: Packet) {
        let lng = p.flits() as u32;
        let (c, used) = self.rtc_encode(self.ret_tokens);
        self.ret_tokens -= used;
        p.set_rtc(c);
        p.set_seq(self.seq);
        self.seq = (self.seq + 1) & 7;
        self.wptr = (self.wptr + lng) % self.cfg.frp_mod();
        p.set_frp(self.wptr as u16);
        p.set_rrp(self.rrp_val);
        self.rrp_pending = false;
        if let Some(h) = self.hook.as_mut() {
            h(&mut p, Stage::Pre);
        }
        p.seal();
        self.saved.push_back(p.clone());
        if let Some(h) = self.hook.as_mut() {
            h(&mut p, Stage::Post);
        }
        self.cur.extend(p.to_flits());
    }

    fn emit_unsaved(&mut self, mut p: Packet) {
        p.set_rrp(self.rrp_val);
        self.rrp_pending = false;
        if let Some(h) = self.hook.as_mut() {
            h(&mut p, Stage::Pre);
        }
        p.seal();
        if let Some(h) = self.hook.as_mut() {
            h(&mut p, Stage::Post);
        }
        self.cur.extend(p.to_flits());
    }

    fn near_full(&self, lng: u32) -> bool {
        self.saved_flits() + lng + 1 >= self.cfg.frp_mod()
    }

    /// The FLIT to transmit in this clock (0 = NULL FLIT).
    pub fn tx(&mut self) -> Flit {
        // retry timer (slave in error abort)
        if self.error_abort && !self.failed {
            self.timer += 1;
            if self.timer >= self.cfg.retry_timeout {
                self.timer = 0;
                if self.attempts < self.cfg.retry_limit {
                    self.attempts += 1;
                    self.pending_start = true;
                } else {
                    self.failed = true;
                }
            }
        }
        if let Some(f) = self.cur.pop_front() {
            return f;
        }
        if self.null_left > 0 {
            self.null_left -= 1;
            return 0;
        }
        // a packet boundary: pick the next mode
        if self.mode == Mode::Normal {
            if self.pending_start {
                self.pending_start = false;
                self.mode = Mode::StartRetry(self.cfg.irtry_tx);
            } else if self.pending_link_retry {
                self.pending_link_retry = false;
                self.mode = Mode::LinkRetryInit(self.cfg.irtry_tx);
            }
        }
        match self.mode {
            Mode::StartRetry(n) => {
                let mut p = self.make_flow(cmd::IRTRY);
                p.set_frp(1);
                self.emit_unsaved(p);
                self.mode = if n <= 1 {
                    if self.pending_link_retry {
                        self.pending_link_retry = false;
                        Mode::LinkRetryInit(self.cfg.irtry_tx)
                    } else {
                        Mode::Normal
                    }
                } else {
                    Mode::StartRetry(n - 1)
                };
                return self.cur.pop_front().unwrap();
            }
            Mode::LinkRetryInit(n) => {
                let mut p = self.make_flow(cmd::IRTRY);
                p.set_frp(2);
                self.emit_unsaved(p);
                self.mode = if n > 1 {
                    Mode::LinkRetryInit(n - 1)
                } else if self.saved.is_empty() {
                    Mode::Normal
                } else {
                    Mode::LinkRetryFlit(0)
                };
                return self.cur.pop_front().unwrap();
            }
            Mode::LinkRetryFlit(i) => {
                // retransmit the saved packets in order; the RRP is refreshed and the CRC recomputed
                // with 8 saved packets (every 3-bit SEQ in use) the early packet would carry the SEQ of the oldest retransmission and could not be told apart from it: the quirk waits for a retry with room
                if i == 0 && self.quirks.new_before_replay && self.saved.len() < 8 {
                    if let Some(q) = self.out_q.pop_front() {
                        self.quirks.new_before_replay = false;
                        self.tokens -= q.flits() as i64;
                        self.emit_saved(q);
                        self.mode = Mode::LinkRetryFlit(0);
                        return self.cur.pop_front().unwrap();
                    }
                }
                let mut p = self.saved[i].clone();
                p.set_rrp(self.rrp_val);
                self.rrp_pending = false;
                p.seal();
                self.saved[i] = p.clone();
                if self.quirks.replay_alter {
                    // a reserved header bit (RES[60:58], reserved in both revisions; bit 23 is TAG[8] in 1.1) changes: the packet differs from the original, nothing a receiver acts on
                    self.quirks.replay_alter = false;
                    p.hdr ^= 1 << 59;
                    p.seal();
                }
                if self.quirks.replay_seq_add != 0 {
                    p.set_seq(p.seq().wrapping_add(self.quirks.replay_seq_add) & 7);
                    self.quirks.replay_seq_add = 0;
                    p.seal();
                }
                self.cur.extend(p.to_flits());
                self.stat_replayed += 1;
                self.mode = if i + 1 < self.saved.len() { Mode::LinkRetryFlit(i + 1) } else { Mode::Normal };
                return self.cur.pop_front().unwrap();
            }
            Mode::Normal => {}
        }
        // normal flow: a queued packet if tokens and retry buffer room allow
        if let Some(front) = self.out_q.front() {
            let lng = front.flits() as u32;
            let tok_ok = self.cfg.open_loop && front.is_response() || self.tokens >= lng as i64;
            if tok_ok && !self.near_full(lng) {
                let p = self.out_q.pop_front().unwrap();
                if !(self.cfg.open_loop && p.is_response()) {
                    self.tokens -= lng as i64;
                }
                self.emit_saved(p);
                return self.cur.pop_front().unwrap();
            }
        }
        if self.ret_tokens > 0 && !self.near_full(1) {
            let p = self.make_flow(cmd::TRET);
            self.emit_saved(p);
            return self.cur.pop_front().unwrap();
        }
        if self.rrp_pending {
            let p = self.make_flow(cmd::PRET);
            self.emit_unsaved(p);
            return self.cur.pop_front().unwrap();
        }
        0
    }

    fn take_rrp(&mut self, rrp: u16) {
        // retire the saved packets up to and including the one whose FRP equals `rrp`
        if let Some(i) = self.saved.iter().position(|p| p.frp() == rrp) {
            for _ in 0..=i {
                self.saved.pop_front();
            }
            if let Mode::LinkRetryFlit(k) = &mut self.mode {
                *k = k.saturating_sub(i + 1);
                if *k >= self.saved.len() {
                    self.mode = Mode::Normal;
                }
            }
        }
    }

    fn extract(&mut self, p: &Packet, frp_too: bool) {
        self.take_rrp(p.rrp());
        if frp_too {
            self.rrp_val = p.frp();
            self.rrp_pending = true;
        }
    }

    fn abort(&mut self, cause: Cause, ev: &mut Vec<Ev>) {
        if !self.error_abort {
            self.error_abort = true;
            self.timer = 0;
            self.attempts = 0;
            if self.quirks.no_start_retry {
                self.quirks.no_start_retry = false;
            } else {
                self.pending_start = true;
            }
            self.start_cnt = 0;
            self.clear_cnt = 0;
            self.stat_retries += 1;
            ev.push(Ev::ErrorAbort(cause));
        }
    }

    /// A FLIT arrived (0 = NULL FLIT when no packet is being received).
    pub fn rx(&mut self, f: Flit) -> Vec<Ev> {
        let mut ev = Vec::new();
        if self.asm.is_empty() {
            if f == 0 {
                self.start_cnt = 0;
                self.clear_cnt = 0;
                return ev;
            }
            let h = f as u64;
            let lng = match self.cfg.rev {
                Rev::V2_1 => ((h >> 7) & 0x1F) as usize,
                Rev::V1_1 => ((h >> 7) & 0xF) as usize,
            };
            if lng == 0 || lng > 17 {
                self.abort(Cause::Lng, &mut ev);
                self.start_cnt = 0;
                self.clear_cnt = 0;
                return ev;
            }
            self.asm_len = lng;
        }
        self.asm.push(f);
        if self.asm.len() < self.asm_len {
            return ev;
        }
        let p = Packet::from_flits(self.cfg.rev, &self.asm);
        self.asm.clear();
        self.on_packet(p, &mut ev);
        ev
    }

    fn on_packet(&mut self, p: Packet, ev: &mut Vec<Ev>) {
        let info = cmd::by_code(p.cmd());
        let is_irtry = p.cmd() == cmd::IRTRY && info.is_some_and(|c| c.kind == Kind::Flow);
        let st = p.crc_state();
        if st == CrcState::Bad {
            self.stat_rx_crc_errors += 1;
            self.abort(Cause::Crc, ev);
            self.start_cnt = 0;
            self.clear_cnt = 0;
            return;
        }
        if is_irtry {
            if p.start_retry() {
                self.clear_cnt = 0;
                self.start_cnt += 1;
                if self.start_cnt == self.cfg.irtry_rx {
                    if !self.error_abort {
                        self.extract(&p, false);
                    } else {
                        self.take_rrp(p.rrp());
                    }
                    if self.quirks.no_clear_error {
                        self.quirks.no_clear_error = false;
                    } else {
                        self.pending_link_retry = true;
                    }
                    ev.push(Ev::StartRetry);
                } else if !self.error_abort {
                    self.extract(&p, false);
                }
            } else if p.clear_error_abort() {
                self.start_cnt = 0;
                self.clear_cnt += 1;
                if self.clear_cnt == self.cfg.irtry_rx && self.error_abort {
                    self.error_abort = false;
                    self.timer = 0;
                    self.attempts = 0;
                    self.take_rrp(p.rrp());
                    ev.push(Ev::ErrorAbortCleared);
                } else if !self.error_abort {
                    self.extract(&p, false);
                }
            } else if !self.error_abort {
                self.extract(&p, false);
            }
            return;
        }
        self.start_cnt = 0;
        self.clear_cnt = 0;
        if self.error_abort {
            return;
        }
        match info.map(|c| c.kind) {
            Some(Kind::Flow) if p.cmd() == cmd::PRET => {
                self.take_rrp(p.rrp());
            }
            Some(Kind::Flow) => {
                // TRET (NULL never reaches here: a header of zeros is a NULL FLIT)
                if p.seq() != (self.rx_seq + 1) & 7 {
                    self.abort(Cause::Seq, ev);
                    return;
                }
                self.rx_seq = p.seq();
                self.extract(&p, true);
                self.grant(&p);
            }
            _ => {
                if p.seq() != (self.rx_seq + 1) & 7 {
                    self.abort(Cause::Seq, ev);
                    return;
                }
                self.rx_seq = p.seq();
                self.extract(&p, true);
                self.grant(&p);
                if st == CrcState::Poisoned {
                    ev.push(Ev::RxPoisoned(p));
                } else {
                    ev.push(Ev::Rx(p));
                }
            }
        }
    }

    fn grant(&mut self, p: &Packet) {
        let t = match self.cfg.rev {
            Rev::V2_1 => rtc_tokens(p.rtc()) as i64,
            Rev::V1_1 => p.rtc() as i64,
        };
        self.tokens += t;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two link ends connected back to back with a one-clock wire; `flip` corrupts (cycle, direction a->b) FLITs.
    pub struct Pair {
        pub a: LinkEnd,
        pub b: LinkEnd,
        pub wa: Flit,
        pub wb: Flit,
        pub t: u64,
        pub got_a: Vec<Packet>,
        pub got_b: Vec<Packet>,
        pub flips_ab: Vec<(u64, u128)>,
        pub evs: Vec<(u64, char, Ev)>,
    }

    impl Pair {
        pub fn new(cfg: LinkCfg) -> Pair {
            Pair { a: LinkEnd::new(cfg.clone()), b: LinkEnd::new(cfg), wa: 0, wb: 0, t: 0, got_a: vec![], got_b: vec![], flips_ab: vec![], evs: vec![] }
        }
        pub fn step(&mut self) {
            let (ra, rb) = (self.wb, self.wa);
            for e in self.a.rx(ra) {
                self.evs.push((self.t, 'a', e.clone()));
                if let Ev::Rx(p) = e {
                    self.a.release(p.flits() as u32);
                    self.got_a.push(p);
                }
            }
            for e in self.b.rx(rb) {
                self.evs.push((self.t, 'b', e.clone()));
                if let Ev::Rx(p) = e {
                    self.b.release(p.flits() as u32);
                    self.got_b.push(p);
                }
            }
            self.wa = self.a.tx();
            self.wb = self.b.tx();
            if let Some(&(_, m)) = self.flips_ab.iter().find(|(t, _)| *t == self.t) {
                self.wa ^= m;
            }
            self.t += 1;
        }
        pub fn run(&mut self, n: u64) {
            for _ in 0..n {
                self.step();
            }
        }
    }

    fn wr(tag: u16, bytes: usize) -> Packet {
        let name = format!("WR{bytes}");
        let mut p = Packet::new(Rev::V2_1, cmd::by_name(&name).code);
        p.set_tag(tag);
        p.set_adrs(0x1000 * tag as u64);
        for (i, b) in p.data.iter_mut().enumerate() {
            *b = (tag as u8).wrapping_add(i as u8);
        }
        p
    }

    #[test]
    fn tokens_are_exchanged_and_packets_flow_in_order() {
        let mut p = Pair::new(LinkCfg::new(Rev::V2_1));
        p.run(200);
        assert_eq!(p.a.tokens, 128);
        assert_eq!(p.b.tokens, 128);
        for t in 0..20u16 {
            p.a.send(wr(t, 32));
        }
        p.run(400);
        assert_eq!(p.got_b.len(), 20);
        for (i, g) in p.got_b.iter().enumerate() {
            assert_eq!(g.tag(), i as u16);
        }
        assert_eq!(p.a.stat_retries + p.b.stat_retries, 0);
        // everything acknowledged: nothing left in the retry buffers
        assert_eq!(p.a.saved_packets(), 0);
    }

    #[test]
    fn the_first_tret_has_frp_1_and_rrp_0() {
        let mut a = LinkEnd::new(LinkCfg::new(Rev::V2_1));
        let mut flits = vec![];
        for _ in 0..40 {
            let f = a.tx();
            if f != 0 {
                flits.push(f);
            }
            if flits.len() == 2 {
                break;
            }
        }
        let p = Packet::from_flits(Rev::V2_1, &flits[..1]);
        assert_eq!((p.cmd(), p.frp(), p.rrp(), p.seq()), (cmd::TRET, 1, 0, 1));
        assert_eq!(p.rtc(), 7, "the largest RTC code (64 tokens) first");
    }

    #[test]
    fn a_corrupted_packet_is_retried_and_delivered_once_in_order() {
        let mut p = Pair::new(LinkCfg::new(Rev::V2_1));
        p.run(200);
        for t in 0..12u16 {
            p.a.send(wr(t, 48));
        }
        // flip a data bit of some FLIT of the stream
        let t0 = p.t + 14;
        p.flips_ab.push((t0, 1 << 70));
        p.run(1200);
        assert_eq!(p.got_b.len(), 12, "all packets delivered after the retry");
        for (i, g) in p.got_b.iter().enumerate() {
            assert_eq!(g.tag(), i as u16, "order preserved");
        }
        assert!(p.evs.iter().any(|(_, w, e)| *w == 'b' && matches!(e, Ev::ErrorAbort(Cause::Crc))));
        assert!(p.evs.iter().any(|(_, w, e)| *w == 'a' && matches!(e, Ev::StartRetry)));
        assert!(p.evs.iter().any(|(_, w, e)| *w == 'b' && matches!(e, Ev::ErrorAbortCleared)));
        assert!(p.a.stat_replayed >= 1);
        assert!(!p.a.failed && !p.b.failed);
    }

    #[test]
    fn sequence_error_aborts_too() {
        let mut p = Pair::new(LinkCfg::new(Rev::V2_1));
        p.run(200);
        // swallow one FLIT of a one-FLIT packet stream: the receiver sees a SEQ gap
        for t in 0..6u16 {
            let mut r = Packet::new(Rev::V2_1, cmd::by_name("RD16").code);
            r.set_tag(t);
            p.a.send(r);
        }
        let t0 = p.t + 2;
        p.run(1);
        // replace the wire FLIT of one cycle with NULL (drop)
        for _ in 0..t0 - p.t {
            p.step();
        }
        p.step();
        p.wa = 0;
        p.run(800);
        assert!(p.evs.iter().any(|(_, w, e)| *w == 'b' && matches!(e, Ev::ErrorAbort(Cause::Seq) | Ev::ErrorAbort(Cause::Crc))), "{:?}", p.evs.iter().map(|x| format!("{:?}", x.2)).collect::<Vec<_>>());
        assert_eq!(p.got_b.len(), 6);
        for (i, g) in p.got_b.iter().enumerate() {
            assert_eq!(g.tag(), i as u16);
        }
    }

    #[test]
    fn tokens_stop_the_transmitter() {
        let mut cfg = LinkCfg::new(Rev::V2_1);
        cfg.rx_tokens = 10;
        let mut p = Pair::new(cfg);
        p.run(100);
        assert_eq!(p.a.tokens, 10);
        // the receiver never releases (swap the receiving behaviour): send 3 packets of 5 FLITs, only 2 fit
        p.a.send(wr(1, 64));
        p.a.send(wr(2, 64));
        p.a.send(wr(3, 64));
        let mut sent = 0;
        for _ in 0..200 {
            let (ra, rb) = (p.wb, p.wa);
            p.a.rx(ra);
            for e in p.b.rx(rb) {
                if let Ev::Rx(_) = e {
                    sent += 1; // no release
                }
            }
            p.wa = p.a.tx();
            p.wb = p.b.tx();
        }
        assert_eq!(sent, 2);
        assert_eq!(p.a.queued(), 1);
    }
}
