// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! What arrives at a Port (README section 18). The checker observes the pins where each Port drives them. On a Link without Re-timers the LFPS a Port receives is the LFPS
//! the other Port drives; with Re-timers a Re-timer answers the Port on its own and forwards the LFPS to the other Port (Re-Timer Specification 4.2.4.3.2.2), so the rules that
//! relate a Port's LFPS to "the partner's LFPS" (U4L-I7, U4L-H7, U4L-H8) read the LFPS that arrives at the Port: the harness gives it to `Checker::feed_arrival`.

use super::*;
use crate::gen4::TsKind;
use crate::lane::{LaneRx4, Rx4};

/// The LFPS on Lane 0 that arrives at one Port.
#[derive(Clone, Debug, Default)]
pub(super) struct Arr {
    lit: bool,
    /// LFPS cycles (rising edges) since the first LFPS.
    pub(super) cycles: u32,
    /// Time of the first LFPS unit (0: none yet).
    pub(super) first: u64,
    /// Rising edges of the burst in progress.
    pub(super) rises: Vec<u64>,
    last: u64,
    idle_from: u64,
    /// Time the Training Sequences TS1 (2h), TS2 (4h), TS3 (5h) completed at this Port (0: none yet since the handshake began): the events the CL0s_EXIT phases 01t, 02t and 10t answer.
    pub(super) ts_t: [u64; 3],
    dec: Option<LaneRx4>,
    /// Start times of the LFPS bursts on Lane 1 and Lane 2 (the new lane of an asymmetric transition carries its own LFPS handshake).
    pub(super) xb: Vec<u64>,
    xlit: [bool; 2],
    /// TS1 (2h), TS2 (4h), TS3 (5h) completion times on Lane 1 / 2 since the last LFPS burst there.
    pub(super) xts: [[u64; 3]; 2],
    xdec: [Option<LaneRx4>; 2],
}

/// Electrical idle this long after the last LFPS ends the handshake: the next LFPS is a new one (defined here).
const NEW_HANDSHAKE_IDLE: u64 = 5 * US;

impl Checker {
    /// `at_a` is what arrives at Port A, `at_b` what arrives at Port B at time `t` (after the Re-timers, if any). Only Lane 0 is read.
    pub fn feed_arrival(&mut self, t: u64, at_a: &Pins, at_b: &Pins) {
        let mut bursts: Vec<usize> = Vec::new();
        for (p, pins) in [(0usize, at_a), (1usize, at_b)] {
            self.arr_unit(p, t, &pins.lane[0]);
            for l in 1..3 {
                let lfps = pins.lane[l].kind == Kind::Lfps;
                let a = &mut self.ext.arr[p];
                let burst = lfps && !a.xlit[l - 1];
                if burst && a.xb.len() < 64 {
                    a.xb.push(t);
                    a.xts[l - 1] = [0; 3];
                    a.xdec[l - 1] = Some(LaneRx4::new(l));
                }
                a.xlit[l - 1] = lfps;
                if burst {
                    bursts.push(p);
                }
                if pins.lane[l].kind == Kind::Set {
                    if let Some(Rx4::Ts { kind, value, body_ok: true }) = a.xdec[l - 1].get_or_insert_with(|| LaneRx4::new(l)).push(&pins.lane[l]) {
                        let k = match (kind, value) {
                            (TsKind::Ts1, 2) => 0,
                            (TsKind::Ts2, 4) => 1,
                            (TsKind::Ts3, 5) => 2,
                            _ => continue,
                        };
                        if a.xts[l - 1][k] == 0 {
                            a.xts[l - 1][k] = t;
                        }
                    }
                }
            }
        }
        // the bursts counted above are on Lane 1 or Lane 2 (Lane 0 is read by `arr_unit`)
        for p in bursts {
            self.asym_arrival(p, t);
        }
    }

    fn arr_unit(&mut self, p: usize, t: u64, w: &Word) {
        if w.kind == Kind::Lfps {
            let lvl = w.d & 1 == 1;
            let own = self.l4[p][0].lfps_cycles;
            let a = &mut self.ext.arr[p];
            if a.idle_from != 0 && t.saturating_sub(a.idle_from) >= NEW_HANDSHAKE_IDLE {
                *a = Arr::default();
            }
            if a.idle_from != 0 {
                // a new burst begins
                a.rises.clear();
                a.idle_from = 0;
            }
            if a.first == 0 {
                a.first = t;
                self.cyc_at[p] = own;
            }
            let a = &mut self.ext.arr[p];
            if lvl && !a.lit {
                a.cycles += 1;
                a.rises.push(t);
            }
            a.lit = lvl;
            a.last = t;
        } else if w.kind == Kind::Set {
            let a = &mut self.ext.arr[p];
            if let Some(Rx4::Ts { kind, value, body_ok: true }) = a.dec.get_or_insert_with(|| LaneRx4::new(0)).push(w) {
                let k = match (kind, value) {
                    (TsKind::Ts1, 2) => 0,
                    (TsKind::Ts2, 4) => 1,
                    (TsKind::Ts3, 5) => 2,
                    _ => return,
                };
                if a.ts_t[k] == 0 {
                    a.ts_t[k] = t;
                }
            }
        } else {
            let a = &mut self.ext.arr[p];
            if a.last != 0 && a.idle_from == 0 {
                a.idle_from = t;
            }
            a.lit = false;
        }
    }

    /// The LFPS Port `d` received: (cycles, time of the first, LFPS cycles Port `d` had sent when it arrived, rising edges of the burst in progress).
    pub(super) fn partner_lfps(&self, d: usize) -> (u32, u64, u32, Vec<u64>) {
        if self.cfg.retimers > 0 {
            let a = &self.ext.arr[d];
            (a.cycles, a.first, self.cyc_at[d], a.rises.clone())
        } else {
            let p = &self.l4[1 - d][0];
            (p.lfps_cycles, p.lfps_first_t, self.cyc_at[d], self.ext.lp.d[1 - d].lfps_rise.clone())
        }
    }
}
