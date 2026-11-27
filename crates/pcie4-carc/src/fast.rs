// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The fast path of decision TL2: no DL/PL. The host program's TLPs go straight to the endpoint-side transaction layer (the
//! same [`TlTlp`] the endpoint engine's TL callback produces) and the endpoint's TLPs straight back, through two directed
//! channels with
//!
//! * a fixed latency in `user_clk` cycles ([`FastCfg::latency`]),
//! * a throughput in bytes per `user_clk` cycle, derived from the link width and speed (TL3: symbols per `user_clk` x lanes)
//!   or overridden ([`FastCfg::bytes_per_cycle`]); a TLP costs its header, payload and 8 bytes of framing (STP, sequence,
//!   LCRC, END), and the channel starts the next TLP once the previous one has left the wire,
//! * credit flow control per direction and class (posted / non-posted / completion, header + data credits, 0 = infinite):
//!   the endpoint's receive credits are consumed when a TLP is sent and returned when the RTL takes the TLP (the same
//!   consumption events as the composed path), the host's when the host program has the TLP; returns reach the sender
//!   `latency` cycles later (the UpdateFC DLLP).
//!
//! Order within a direction is strict FIFO (as the composed engine's transmit queue is), so the TLP sequence per direction
//! is the same on both paths. The channel model is deterministic (one `f64` per direction, IEEE arithmetic).

use crate::ep::{data_credits, TxCredit};
use pcievhost::tl::{classify, tlp_fields, TlTlp, TlpClass};
use std::collections::VecDeque;

/// Fast-path configuration (`+PCIE4_FAST_*` plusargs).
#[derive(Clone, Debug, PartialEq)]
pub struct FastCfg {
    /// One-way latency in `user_clk` cycles (may be fractional); `None`: the default for the link ([`FastCfg::default_latency`]).
    pub latency: Option<f64>,
    /// Override of the link throughput in bytes per `user_clk` cycle (per direction).
    pub bytes_per_cycle: Option<f64>,
    /// Credits the endpoint advertises (what the host may send): [P, NP, Cpl] x (header, data); 0 = infinite.
    pub ep_credits: [(u32, u32); 3],
    /// Credits the host advertises (what the endpoint may send).
    pub host_credits: [(u32, u32); 3],
    /// `user_clk` cycles from `sys_reset` release to link-up; `None`: the default for the link ([`FastCfg::default_link_up`]).
    pub link_up_cycles: Option<u64>,
}

impl Default for FastCfg {
    fn default() -> Self {
        FastCfg { latency: None, bytes_per_cycle: None, ep_credits: [(0, 0); 3], host_credits: [(0, 0); 3], link_up_cycles: None }
    }
}

/// Engine symbol clocks of fixed one-way TLP latency of the composed path beyond the serialization time (one: the engine's
/// pipeline); measured as <= 1 symbol clock, see README "Fast path timing".
pub const LATENCY_SYMBOLS: f64 = 1.0;
/// Engine symbol clocks from `sys_reset` release to link-up of the composed path at Gen1 (Detect, Polling, Configuration, L0,
/// flow-control init): `BASE + X1 / lanes` (measured at x1 1188, x2 1128, x4 1098, x8 1083, x16 1083 at 250 MHz; 1200, 1140,
/// 1112, 1096, 1096 at 62.5 MHz), less [`RESET_SKEW`] user_clk cycles the testbench's reset sequence and the core's own counter
/// take.
pub const LINK_UP_SYMBOLS_BASE: f64 = 1088.0;
pub const LINK_UP_SYMBOLS_X1: f64 = 110.0;
pub const RESET_SKEW: u64 = 5;
/// Gen2 and up: the engines train at 2.5 GT/s up to Recovery.Speed, where the link changes speed; measured 1384 symbol clocks
/// from `sys_reset` release at every width (1396 at 62.5 MHz: the speed change is seen at a `user_clk` edge, 4 symbols
/// apart), so the Gen1 part of the training costs `GEN1_SYMBOLS_TO_SPEED / symbols-per-user_clk-at-Gen1` cycles.
pub const GEN1_SYMBOLS_TO_SPEED: f64 = 1384.0;
/// ... and from the speed change to link-up (Recovery.Equalization at Gen3+, Recovery idle, flow-control init), at the new
/// rate: `base(gen) + X1 / lanes` symbol clocks with the base 128 at Gen2 and 660 at Gen3 and up (measured: Gen2 x1 240, x16 136;
/// Gen3 x1 768, x16 665; Gen4 771, 669; Gen5 771, 677; Gen6/Gen7 768..704, 672..704, within their 32/64-symbol `user_clk`
/// granularity).
pub const RECOVERY_SYMBOLS_GEN2: f64 = 128.0;
pub const RECOVERY_SYMBOLS_GEN3_UP: f64 = 660.0;

impl FastCfg {
    /// Default one-way latency in `user_clk` cycles for `sym_per_clk` symbol clocks per `user_clk` (TL3 ratio): the composed
    /// path's fixed latency is a constant number of symbol clocks.
    pub fn default_latency(sym_per_clk: f64) -> f64 {
        LATENCY_SYMBOLS / sym_per_clk
    }

    /// Default `sys_reset` release to link-up in `user_clk` cycles of a link that trains up to generation `speed` on a
    /// `user_clk_khz` clock: the Gen1 part at the Gen1 symbol rate, then (Gen2 and up) the Recovery part at the rate of `speed`.
    pub fn default_link_up(speed: u32, user_clk_khz: u64, lanes: u32) -> u64 {
        let per_clk = |g: u32| {
            let (n, d) = crate::cfg::symbol_ratio_at(g, user_clk_khz);
            n as f64 / d as f64
        };
        let x1 = LINK_UP_SYMBOLS_X1 / f64::from(lanes);
        let cycles = if speed <= 1 {
            (LINK_UP_SYMBOLS_BASE + x1) / per_clk(1)
        } else {
            let base = if speed == 2 { RECOVERY_SYMBOLS_GEN2 } else { RECOVERY_SYMBOLS_GEN3_UP };
            GEN1_SYMBOLS_TO_SPEED / per_clk(1) + (base + x1) / per_clk(speed)
        };
        (cycles.round() as u64).saturating_sub(RESET_SKEW)
    }

    /// Parse `ph,pd,nph,npd,cplh,cpld` (0 = infinite).
    pub fn parse_credits(s: &str) -> Result<[(u32, u32); 3], String> {
        let v: Result<Vec<u32>, _> = s.split(',').map(|x| x.trim().parse::<u32>()).collect();
        match v.as_deref() {
            Ok([ph, pd, nph, npd, ch, cd]) => Ok([(*ph, *pd), (*nph, *npd), (*ch, *cd)]),
            _ => Err(format!("credits '{s}': want ph,pd,nph,npd,cplh,cpld (6 integers, 0 = infinite)")),
        }
    }
}

/// Credit pool of one direction.
#[derive(Clone, Debug)]
pub struct Pool {
    adv: [(u32, u32); 3],
    used: [(u32, u32); 3],
}

impl Pool {
    fn new(adv: [(u32, u32); 3]) -> Pool {
        Pool { adv, used: [(0, 0); 3] }
    }

    /// Can a TLP of class `c` with `h` header and `d` data credits ever be sent (it fits the advertised total)?
    fn possible(&self, c: usize, h: u32, d: u32) -> bool {
        let (ah, ad) = self.adv[c];
        (ah == 0 || h <= ah) && (ad == 0 || d <= ad)
    }

    fn fits(&self, c: usize, h: u32, d: u32) -> bool {
        let (ah, ad) = self.adv[c];
        (ah == 0 || self.used[c].0 + h <= ah) && (ad == 0 || self.used[c].1 + d <= ad)
    }

    fn take(&mut self, c: usize, h: u32, d: u32) {
        self.used[c].0 += h;
        self.used[c].1 += d;
    }

    fn give(&mut self, c: usize, h: u32, d: u32) {
        self.used[c].0 = self.used[c].0.saturating_sub(h);
        self.used[c].1 = self.used[c].1.saturating_sub(d);
    }

    /// Credits left in class `c`.
    pub fn avail(&self, c: usize) -> TxCredit {
        let (ah, ad) = self.adv[c];
        TxCredit {
            hdr: (ah != 0).then(|| ah.saturating_sub(self.used[c].0)),
            data: (ad != 0).then(|| ad.saturating_sub(self.used[c].1)),
        }
    }
}

/// Flow-control class (0 P, 1 NP, 2 Cpl) and (header, data) credits of a TLP.
pub fn cost(t: &TlTlp) -> (usize, u32, u32) {
    let f = tlp_fields(&t.hdr);
    let c = match classify(f.fmt, f.type_) {
        Some(TlpClass::NonPosted) => 1,
        Some(TlpClass::Completion) => 2,
        _ => 0,
    };
    (c, 1, data_credits(t.payload.len()))
}

/// Bytes a TLP occupies on the wire (header, payload, STP + sequence + LCRC + END).
fn wire_bytes(t: &TlTlp) -> usize {
    4 * (t.hdr.len() + t.payload.len()) + 8
}

/// Which way a channel carries TLPs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Root complex to endpoint.
    ToEp,
    /// Endpoint to root complex.
    ToHost,
}

#[derive(Default)]
struct Chan {
    free_at: f64,
    /// (arrival cycle, TLP), in order.
    flight: VecDeque<(u64, TlTlp)>,
}

/// The two channels, their credit pools and the pending credit returns.
pub struct FastLink {
    pub cfg: FastCfg,
    bpc: f64,
    /// Resolved one-way latency, `user_clk` cycles.
    pub latency: f64,
    /// Resolved `sys_reset` release to link-up, `user_clk` cycles.
    pub link_up_cycles: u64,
    /// The wire moves whole symbol columns of this many bytes (the lane count; 1 when the throughput is overridden).
    quantum: u64,
    to_ep: Chan,
    to_host: Chan,
    /// Credits toward the endpoint (the endpoint's receive buffers).
    pub ep_pool: Pool,
    /// Credits toward the host.
    pub host_pool: Pool,
    /// (due cycle, to the endpoint pool, class, header, data).
    returns: VecDeque<(u64, bool, usize, u32, u32)>,
    /// TLPs / bytes sent per direction (diagnostics).
    pub sent: [(u64, u64); 2],
}

impl FastLink {
    /// `ratio`: symbol clocks per `user_clk` (TL3 ratio num/den) of the settled link speed; `default_link_up`: the link-up
    /// time the training of the link would take ([`FastCfg::default_link_up`]).
    pub fn new(cfg: FastCfg, ratio: (u128, u128), lanes: u32, default_link_up: u64) -> FastLink {
        let sym = ratio.0 as f64 / ratio.1 as f64;
        let bpc = cfg.bytes_per_cycle.unwrap_or(sym * f64::from(lanes));
        FastLink {
            bpc,
            latency: cfg.latency.unwrap_or_else(|| FastCfg::default_latency(sym)),
            link_up_cycles: cfg.link_up_cycles.unwrap_or(default_link_up),
            quantum: if cfg.bytes_per_cycle.is_some() { 1 } else { u64::from(lanes) },
            ep_pool: Pool::new(cfg.ep_credits),
            host_pool: Pool::new(cfg.host_credits),
            cfg,
            to_ep: Chan::default(),
            to_host: Chan::default(),
            returns: VecDeque::new(),
            sent: [(0, 0); 2],
        }
    }

    /// Nothing in flight in either direction.
    pub fn is_idle(&self) -> bool {
        self.to_ep.flight.is_empty() && self.to_host.flight.is_empty()
    }

    /// Bytes per `user_clk` cycle per direction.
    pub fn bytes_per_cycle(&self) -> f64 {
        self.bpc
    }

    /// Schedule a credit return (`to_ep`: the endpoint pool, else the host pool), effective `latency` (rounded up) cycles after `now`.
    pub fn give_credits(&mut self, now: u64, to_ep: bool, c: usize, h: u32, d: u32) {
        self.returns.push_back((now + self.latency.ceil() as u64, to_ep, c, h, d));
    }

    /// Apply the returns due at `now`.
    pub fn apply_returns(&mut self, now: u64) {
        while self.returns.front().is_some_and(|r| r.0 <= now) {
            let (_, to_ep, c, h, d) = self.returns.pop_front().expect("return");
            if to_ep { self.ep_pool.give(c, h, d) } else { self.host_pool.give(c, h, d) }
        }
    }

    /// Try to put `t` on the wire of `dir` at cycle `now`: it needs credits, and the wire free before the end of this cycle.
    /// `charge` false skips the credit check (the engine's own completions). `Ok(false)`: not now. `Err`: it can never fit.
    pub fn send(&mut self, now: u64, dir: Dir, t: &TlTlp, charge: bool) -> Result<bool, String> {
        let (c, h, d) = cost(t);
        let pool = if dir == Dir::ToEp { &mut self.ep_pool } else { &mut self.host_pool };
        if charge {
            if !pool.possible(c, h, d) {
                return Err(format!(
                    "pcie4 fast path: a {} TLP of {h} header and {d} data credits exceeds the advertised credits {:?}",
                    ["posted", "non-posted", "completion"][c],
                    pool.adv[c]
                ));
            }
            if !pool.fits(c, h, d) {
                return Ok(false);
            }
        }
        let ch = if dir == Dir::ToEp { &mut self.to_ep } else { &mut self.to_host };
        if ch.free_at >= (now + 1) as f64 {
            return Ok(false);
        }
        let bytes = wire_bytes(t).div_ceil(self.quantum as usize) * self.quantum as usize;
        ch.free_at = ch.free_at.max(now as f64) + bytes as f64 / self.bpc;
        // the receiver has it in the cycle (tick) in which its last byte arrives
        let arrive = (ch.free_at + self.latency).floor() as u64;
        ch.flight.push_back((arrive, t.clone()));
        if charge {
            let pool = if dir == Dir::ToEp { &mut self.ep_pool } else { &mut self.host_pool };
            pool.take(c, h, d);
        }
        let s = &mut self.sent[usize::from(dir == Dir::ToHost)];
        s.0 += 1;
        s.1 += bytes as u64;
        Ok(true)
    }

    /// The TLPs that arrive at `dir`'s receiver by cycle `now`.
    pub fn arrivals(&mut self, now: u64, dir: Dir) -> Vec<TlTlp> {
        let ch = if dir == Dir::ToEp { &mut self.to_ep } else { &mut self.to_host };
        let mut v = Vec::new();
        while ch.flight.front().is_some_and(|f| f.0 <= now) {
            v.push(ch.flight.pop_front().expect("flight").1);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mwr(dws: usize) -> TlTlp {
        TlTlp { hdr: vec![0x4000_0000 | dws as u32, 0, 0x1000], payload: vec![0; dws], digest: None, status: 0 }
    }

    #[test]
    fn latency_and_throughput() {
        let cfg = FastCfg { latency: Some(10.0), bytes_per_cycle: Some(8.0), ..Default::default() };
        let mut l = FastLink::new(cfg, (1, 1), 1, 0);
        // 12 header + 64 payload + 8 framing = 84 bytes at 8 B/cycle: 10.5 cycles on the wire, 10 cycles latency
        assert_eq!(l.send(0, Dir::ToEp, &mwr(16), true), Ok(true));
        assert_eq!(l.send(0, Dir::ToEp, &mwr(16), true), Ok(false), "the wire is busy for the rest of the cycle");
        assert!(l.arrivals(19, Dir::ToEp).is_empty());
        assert_eq!(l.arrivals(20, Dir::ToEp).len(), 1, "delivered in the cycle its last byte arrives (20.5)");
        // the next one starts when the first has left the wire (cycle 10.5), so after cycle 10
        assert_eq!(l.send(10, Dir::ToEp, &mwr(16), true), Ok(true));
        assert_eq!(l.arrivals(30, Dir::ToEp).len(), 0);
        assert_eq!(l.arrivals(31, Dir::ToEp).len(), 1);
    }

    #[test]
    fn credits_gate_and_return_after_latency() {
        let cfg = FastCfg { latency: Some(4.0), bytes_per_cycle: Some(1000.0), ep_credits: [(2, 8), (0, 0), (0, 0)], ..Default::default() };
        let mut l = FastLink::new(cfg, (1, 1), 1, 0);
        assert_eq!(l.send(0, Dir::ToEp, &mwr(16), true), Ok(true)); // 1 header, 4 data credits
        assert_eq!(l.send(1, Dir::ToEp, &mwr(16), true), Ok(true));
        assert_eq!(l.send(2, Dir::ToEp, &mwr(4), true), Ok(false), "header credits exhausted");
        l.give_credits(5, true, 0, 1, 4);
        l.apply_returns(8);
        assert_eq!(l.send(8, Dir::ToEp, &mwr(4), true), Ok(false), "the return is not due yet");
        l.apply_returns(9);
        assert_eq!(l.send(9, Dir::ToEp, &mwr(4), true), Ok(true));
        assert!(l.send(9, Dir::ToEp, &mwr(64), true).is_err(), "bigger than the advertised data credits");
    }
}
