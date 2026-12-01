// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Model-to-model harness: two MACs joined by a line with one tick of latency; both directions are recorded for the checker.

use crate::mac::*;

/// One direction of the line in picoseconds. LFPS and electrical idle are levels: the item a sender put on the wire is valid for the sender's tick period. Symbols are
/// delivered in order, one per receiver sample, and none is lost: a receiver that starts sampling after the sender (the PHY's symbol lock, which the model has no
/// block-start signal for) still gets the first symbol first.
#[derive(Clone, Default)]
pub struct Wire {
    item: Option<Item>,
    start: u64,
    period: u64,
    syms: std::collections::VecDeque<(u64, Item)>,
}

impl Wire {
    /// The sender produced `item` at its tick at `start` (ps); it is on the line for `period` ps after that.
    pub fn put(&mut self, item: Item, start: u64, period: u64) {
        if matches!(item, Item::Sym(_) | Item::Sym2(..) | Item::Sym2One(..) | Item::Sym2Bh(..)) {
            self.item = None;
            self.syms.push_back((start, item));
        } else {
            self.item = Some(item);
            self.start = start;
            self.period = period;
        }
    }

    /// What a receiver sampling at `t` (ps) sees: the oldest symbol put before `t`, else the level whose interval `(start, start + period]` holds `t`, else electrical idle.
    pub fn sample(&mut self, t: u64) -> Item {
        if let Some(&(s, it)) = self.syms.front() {
            if s < t {
                self.syms.pop_front();
                return it;
            }
        }
        match self.item {
            Some(it) if t > self.start && t <= self.start + self.period => it,
            _ => Item::Idle,
        }
    }
}

/// One direction of the line as seen by the checker: `(ps, item)` for every non-idle tick of the sender (at the sender's own instants), with that tick's period.
#[derive(Default, Clone)]
pub struct Tap {
    pub items: Vec<(u64, Item)>,
    pub periods: Vec<u64>,
}

impl Tap {
    pub fn push(&mut self, t_ps: u64, it: Item, period: u64) {
        self.items.push((t_ps, it));
        self.periods.push(period);
    }
}

pub struct Link {
    pub host: Mac,
    pub dev: Mac,
    pub down: Tap,
    pub up: Tap,
    pub record: bool,
    /// The channel from the host to the device: it may corrupt what the host put on the wire (the taps record what was sent, the device sees the result).
    pub chan: Option<Box<dyn FnMut(u64, Item) -> Item>>,
    h2d: Wire,
    d2h: Wire,
    /// Time of the latest step (ps) and the next tick instant of each port.
    pub t: u64,
    next: [u64; 2],
}

impl Link {
    pub fn new(host_cfg: Timing, dev_cfg: Timing) -> Link {
        let next = [host_cfg.tick_ps, dev_cfg.tick_ps];
        Link { host: Mac::new(Role::Down, host_cfg), dev: Mac::new(Role::Up, dev_cfg), down: Tap::default(), up: Tap::default(), record: true, chan: None, h2d: Wire::default(), d2h: Wire::default(), t: 0, next }
    }

    /// A configuration with the long timers shortened so that unit tests finish quickly (the checker still uses the specification values).
    pub fn fast_timing() -> Timing {
        Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
    }

    /// Advance to the next tick instant of either port (both when they coincide): each ticking port samples the wire at its own instant, then both outputs are put on the wires.
    pub fn tick(&mut self) {
        let t = self.next[0].min(self.next[1]);
        self.t = t;
        let (dterm, hterm) = (self.dev.term_on, self.host.term_on);
        let hin = if self.next[0] == t { Some(self.d2h.sample(t)) } else { None };
        let din = if self.next[1] == t { Some(self.h2d.sample(t)) } else { None };
        if let Some(rx) = hin {
            let to_dev = self.host.tick(rx, dterm);
            let hp = self.host.cfg.tick_ps;
            let on_wire = match self.chan.as_mut() {
                Some(f) => f(t, to_dev),
                None => to_dev,
            };
            self.h2d.put(on_wire, t, hp);
            self.next[0] = t + self.host.cfg.tick_ps;
            if self.record && to_dev != Item::Idle {
                self.down.push(t, to_dev, hp);
            }
        }
        if let Some(rx) = din {
            let to_host = self.dev.tick(rx, hterm);
            let dp = self.dev.cfg.tick_ps;
            self.d2h.put(to_host, t, dp);
            self.next[1] = t + self.dev.cfg.tick_ps;
            if self.record && to_host != Item::Idle {
                self.up.push(t, to_host, dp);
            }
        }
    }

    /// Run for `n` periods of the host port's current tick (the same as `n` ticks while both ports share a tick).
    pub fn run(&mut self, n: u64) {
        let end = self.t + n * self.host.cfg.tick_ps;
        while self.next[0].min(self.next[1]) <= end {
            self.tick();
        }
    }

    /// Run until `f` is true or `max` host tick periods passed; returns whether it became true.
    pub fn run_until(&mut self, max: u64, mut f: impl FnMut(&Link) -> bool) -> bool {
        let end = self.t + max * self.host.cfg.tick_ps;
        while self.next[0].min(self.next[1]) <= end {
            if f(self) {
                return true;
            }
            self.tick();
        }
        f(self)
    }
}
