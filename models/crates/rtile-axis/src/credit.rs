// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The credit handshakes of the R-tile Avalon-ST interface (683501 4.3.1.2): per direction and per counter (header P, NP, CPL then data
//! P, NP, CPL) the sink asserts `init`, the source answers with `init_ack`, the sink then sends `update` cycles whose `cnt` adds to the
//! source's credit counter, and drops `init` at least two cycles after its last `update`. Infinite credits are one `update` with count 0
//! during init. One data credit is 16 bytes; one header credit covers header, prefix and digest.
//!
//! RX direction: the IP is the source, the application the sink ([`RxGrant`]). TX direction: the IP is the sink and reports what the link
//! partner granted ([`TxGen`]), the application is the source and tracks its own credits ([`AppCredits`]).

pub use ptile_axis::credit::{class, cost, CPLD, CPLH, NPD, NPH, PD, PH};

/// Largest `update_cnt` per counter and cycle: three for headers (2 bits), fifteen for data (4 bits).
pub fn max_cnt(k: usize) -> u32 {
    if k < PD { 3 } else { 15 }
}

/// Cycles between the last `update` and the falling `init` (683501 4.3.1.2.2: "a required minimum of 2 clock cycles" `[I]`: counted as the
/// number of cycles from the last update cycle to the first cycle with `init` low).
pub const INIT_GAP: u64 = 3;

/// The application's RX credit grants as the IP sees them (the IP is the source).
#[derive(Clone, Debug, Default)]
pub struct RxGrant {
    pub avail: [i64; 6],
    pub infinite: [bool; 6],
    /// `init` has been seen high and then low for the counter.
    pub done: [bool; 6],
    in_init: [bool; 6],
    ack: [bool; 6],
}

impl RxGrant {
    /// One cycle of the application's `init`, `update` and `cnt` inputs; returns the `init_ack` outputs for the next cycle (the IP acks one
    /// cycle after it sees `init` high).
    pub fn step(&mut self, init: [bool; 6], update: [bool; 6], cnt: [u32; 6]) -> [bool; 6] {
        for k in 0..6 {
            if update[k] && (init[k] && self.ack[k] || self.done[k]) {
                if cnt[k] == 0 && init[k] {
                    self.infinite[k] = true;
                }
                self.avail[k] += i64::from(cnt[k]);
            }
            if self.in_init[k] && !init[k] {
                self.done[k] = true;
            }
            self.in_init[k] = init[k];
        }
        self.ack = init;
        self.ack
    }

    /// All six counters initialised: the IP delivers TLPs from then on.
    pub fn ready(&self) -> bool {
        self.done.iter().all(|&d| d)
    }

    /// Does the TLP fit the granted credits (and, if so, take them)? Infinite counters always fit.
    pub fn take(&mut self, dw0: u32, payload_dws: usize) -> bool {
        let Some((c, h, d)) = cost(dw0, payload_dws) else { return true };
        let (kh, kd) = (c, PD + c);
        if !self.ready() || (!self.infinite[kh] && self.avail[kh] < i64::from(h)) || (!self.infinite[kd] && self.avail[kd] < i64::from(d)) {
            return false;
        }
        if !self.infinite[kh] {
            self.avail[kh] -= i64::from(h);
        }
        if !self.infinite[kd] {
            self.avail[kd] -= i64::from(d);
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Idle,
    /// `init` high, waiting for the application's `init_ack`.
    WaitAck,
    /// `init` high, the grant is being sent as updates.
    Updating,
    /// `init` low.
    Steady,
}

/// What the IP drives on the TX credit interface in one cycle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TxOut {
    pub init: [bool; 6],
    pub update: [bool; 6],
    pub cnt: [u32; 6],
}

/// The IP's TX credit generator: reports the link partner's grants (the engine's absolute flow-control limits) as init / update cycles.
#[derive(Clone, Debug, Default)]
pub struct TxGen {
    phase: [Phase; 6],
    sent: [u32; 6],
    last_update: [u64; 6],
    cyc: u64,
}

impl TxGen {
    /// One cycle. `limits` are the absolute limits per counter (0 = infinite, as the engine records it), valid once `started`; `ack` is the
    /// application's `init_ack` input.
    pub fn step(&mut self, started: bool, limits: [u32; 6], ack: [bool; 6]) -> TxOut {
        self.cyc += 1;
        let mut o = TxOut::default();
        for k in 0..6 {
            if self.phase[k] == Phase::Idle && started {
                self.phase[k] = Phase::WaitAck;
            }
            if self.phase[k] == Phase::WaitAck && ack[k] {
                self.phase[k] = Phase::Updating;
            }
            o.init[k] = matches!(self.phase[k], Phase::WaitAck | Phase::Updating);
            if matches!(self.phase[k], Phase::Updating | Phase::Steady) {
                let inf = limits[k] == 0;
                if inf && self.phase[k] == Phase::Updating && self.sent[k] == 0 {
                    o.update[k] = true; // infinite: one update with count 0 during init
                    self.sent[k] = u32::MAX;
                    self.last_update[k] = self.cyc;
                } else if !inf && self.sent[k] != u32::MAX {
                    let want = limits[k].wrapping_sub(self.sent[k]);
                    if want != 0 && want < 1 << 30 {
                        let c = want.min(max_cnt(k));
                        o.update[k] = true;
                        o.cnt[k] = c;
                        self.sent[k] = self.sent[k].wrapping_add(c);
                        self.last_update[k] = self.cyc;
                    }
                }
                if self.phase[k] == Phase::Updating && !o.update[k] && self.cyc - self.last_update[k] >= INIT_GAP && (self.sent[k] != 0 || self.last_update[k] != 0) {
                    self.phase[k] = Phase::Steady;
                    o.init[k] = false;
                }
            }
        }
        o
    }

    /// All six counters out of init.
    pub fn steady(&self) -> bool {
        self.phase.iter().all(|&p| p == Phase::Steady)
    }
}

/// The application's TX credits: what the checker (and a reference design) tracks.
#[derive(Clone, Debug, Default)]
pub struct AppCredits {
    pub granted: [u64; 6],
    pub consumed: [u64; 6],
    pub infinite: [bool; 6],
}

impl AppCredits {
    /// A new flow control initialisation of counter `k`: the granted and consumed counts and the infinite flag start again.
    pub fn restart(&mut self, k: usize) {
        self.granted[k] = 0;
        self.consumed[k] = 0;
        self.infinite[k] = false;
    }
    pub fn update(&mut self, k: usize, cnt: u32, in_init: bool) {
        if cnt == 0 && in_init {
            self.infinite[k] = true;
        }
        self.granted[k] += u64::from(cnt);
    }
    /// Take the cost of a TLP; false if a finite counter is overdrawn.
    pub fn consume(&mut self, dw0: u32, payload_dws: usize) -> bool {
        let Some((c, h, d)) = cost(dw0, payload_dws) else { return true };
        self.consumed[c] += u64::from(h);
        self.consumed[PD + c] += u64::from(d);
        [c, PD + c].iter().all(|&k| self.infinite[k] || self.consumed[k] <= self.granted[k])
    }
}
