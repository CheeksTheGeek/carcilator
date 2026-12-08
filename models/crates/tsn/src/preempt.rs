// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Frame preemption as the Bridge sees it (IEEE Std 802.1Q-2022 6.7.2 frame preemption status table, 8.6.8 availability of preemptable frames, 8.6.8.4 Table 8-7
//! Set-And-Hold-MAC / Set-And-Release-MAC with holdAdvance and releaseAdvance, 12.30), on top of the MAC Merge sublayer of IEEE 802.3-2022 Clause 99 (`eth::merge`, which judges the
//! mPackets themselves). [`PreChecker`] judges the frames of a Port at the level of their mPackets against the status table and the hold / release schedule of its gate control
//! list (`TSN-P*`).

use crate::gcl::{GateList, OpKind};
use crate::mutation::lim;
use crate::rules::{Log, PreRule};
use periph::Ps;

#[derive(Clone, Debug)]
pub struct PreCfg {
    /// frame preemption status per priority: true = preemptable (default express, 6.7.2)
    pub preemptable: [bool; 8],
    /// holdAdvance and releaseAdvance (Table 12-33), ps
    pub hold_advance: Ps,
    pub release_advance: Ps,
    /// the longest an express frame may wait for the end of a fragment, ps (defined here from 99.3.5: `(80 + 64 addFragSize)` octets)
    pub express_delay: Ps,
    /// selection latency after availability, ps (defined here)
    pub lat: Ps,
}

impl PreCfg {
    pub fn xgmii(add_frag_size: u64) -> PreCfg {
        PreCfg { preemptable: [false; 8], hold_advance: 100_000, release_advance: 50_000, express_delay: (80 + 64 * add_frag_size) * 800, lat: 12_800 }
    }
}

/// The hold windows `[start, end)` of a gate control list: from the start of a Set-And-Hold-MAC operation to the start of the next Set-And-Release-MAC (8.6.8.4 Table 8-7),
/// for the cycles that start in `[0, until)`.
pub fn hold_windows(l: &GateList, until: Ps) -> Vec<(Ps, Ps)> {
    let mut w = Vec::new();
    let mut cur: Option<Ps> = None;
    let mut k = 0;
    while l.base + k * l.cycle < until && l.cycle > 0 {
        let cs = l.base + k * l.cycle;
        let mut off = 0;
        for op in &l.ops {
            let at = cs + off;
            if off < l.cycle {
                match op.kind {
                    OpKind::SetAndHoldMac if cur.is_none() => cur = Some(at),
                    OpKind::SetAndReleaseMac => {
                        if let Some(s) = cur.take() {
                            w.push((s, at));
                        }
                    }
                    _ => {}
                }
            }
            off += op.eff_interval();
        }
        k += 1;
    }
    if let Some(s) = cur {
        w.push((s, Ps::MAX));
    }
    w
}

/// One transmitted frame as the Port put it on the wire.
#[derive(Clone, Debug)]
pub struct TxFrame {
    pub prio: u8,
    /// sent with SMD-E (an express packet) rather than SMD-S / SMD-C (preemptable)
    pub express: bool,
    /// the mPackets: `(start, end)` of each fragment on the wire
    pub fragments: Vec<(Ps, Ps)>,
    /// when the frame became available for transmission (queued and its class allowed)
    pub available: Ps,
    /// when the line became free before the frame's first fragment (the end of the previous mPacket and its gap)
    pub line_free: Ps,
    /// until when earlier EXPRESS packets (which cannot be interrupted) occupied the line: an express frame behind them waits legitimately; behind a preemptable mPacket it does not
    /// (`TSN-P4` measures the wait behind a preemptable frame)
    pub express_busy_until: Ps,
    /// for an express frame: until when the preemptable mPacket on the line at the instant the frame became available could not legally be preempted (802.3-2022 99.4.4: preemption
    /// occurs only if at least 60 octets of the mPacket have been sent and at least 64 octets, with the frame CRC, remain); the express frame then waits for the end of that mPacket
    /// and its gap. 0 when a preemption point existed (the `TSN-P4` bound applies)
    pub uncut_until: Ps,
    /// for a preemptable frame sent in several mPackets: the instant the line was free before each continuation fragment (`fragments[1..]`): after the express packet or the fragment
    /// before it and the gap (`TSN-P3` judges the restart of an interrupted frame as it judges a frame start)
    pub cont_free: Vec<Ps>,
}

pub struct PreChecker {
    pub cfg: PreCfg,
    pub log: Log<PreRule>,
    windows: Vec<(Ps, Ps)>,
}

impl PreChecker {
    pub fn new(cfg: PreCfg, list: Option<&GateList>, until: Ps) -> PreChecker {
        PreChecker { cfg, log: Log::default(), windows: list.map_or(Vec::new(), |l| hold_windows(l, until)) }
    }

    /// The Port transmitted `f`.
    pub fn frame(&mut self, f: &TxFrame) {
        let t = f.fragments.first().map_or(0, |x| x.0);
        let preemptable = self.cfg.preemptable[usize::from(f.prio & 7)];
        // P1: the frame preemption status table decides the service; an express frame is never fragmented
        if f.express == preemptable || (f.express && f.fragments.len() > 1) {
            self.log.report(PreRule::StatusTable, t, format!("priority {} is {} but the frame is sent as {} in {} mPackets", f.prio, if preemptable { "preemptable" } else { "express" }, if f.express { "express" } else { "preemptable" }, f.fragments.len()));
        }
        if !f.express {
            // P2: no preemptable transmission from the start of a hold window until its release: a fragment in progress at, or starting after, the window start is a violation
            for &(a, b) in &f.fragments {
                for &(hs, he) in &self.windows {
                    if (b as i64) > lim("P2.start", hs as i64) && a < he {
                        self.log.report(PreRule::Hold, a, format!("a preemptable mPacket {a}..{b} ps overlaps the hold window starting at {hs} ps"));
                    }
                }
            }
            // P3: after the release (or when available) a preemptable frame starts within the selection latency, unless it is inside a hold window; an interrupted frame restarts
            // the same way: each continuation fragment is judged from the instant the line was free before it
            let ready = f.available.max(f.line_free);
            let starts = std::iter::once((t, ready)).chain(f.fragments.iter().skip(1).zip(&f.cont_free).map(|(fr, &free)| (fr.0, free)));
            for (start, ready) in starts {
                let mut ready = ready;
                for &(hs, he) in &self.windows {
                    if ((ready + self.cfg.hold_advance + self.cfg.lat) as i64) >= lim("P3.lead", hs as i64) && ready < he {
                        ready = he;
                    }
                }
                if (start as i64) > lim("P3.lat", (ready + self.cfg.lat) as i64) {
                    self.log.report(PreRule::Release, start, format!("a preemptable frame was available from {ready} ps (hold released) but started at {start} ps"));
                }
            }
        } else if !preemptable {
            // P4: an express frame is delayed at most by the time to the next preemption point of the preemptable frame it waits behind; earlier express packets are waited for in full
            let ready = f.available.max(f.express_busy_until);
            // 99.4.4: an mPacket that cannot be preempted (too little left) is waited for to its end
            let bound = (ready + self.cfg.express_delay).max(f.uncut_until) + self.cfg.lat;
            if (t as i64) > lim("P4.delay", bound as i64) {
                self.log.report(PreRule::ExpressDelay, t, format!("an express frame available from {ready} ps started at {t} ps: later than the {} ps a fragment can take", self.cfg.express_delay));
            }
        }
    }

    /// The instants at which the Port issued the hold and release requests (holdRequest, 12.30.1.5) must precede the operation by holdAdvance / releaseAdvance (`TSN-P5`).
    pub fn requests(&mut self, hold_at: &[Ps], release_at: &[Ps]) {
        for (&(hs, he), (&h, &r)) in self.windows.iter().zip(hold_at.iter().zip(release_at)) {
            if (h as i64) > lim("P5.hold", hs as i64 - self.cfg.hold_advance as i64) {
                self.log.report(PreRule::Advance, h, format!("hold issued at {h} ps for the operation at {hs} ps: later than holdAdvance {} ps before", self.cfg.hold_advance));
            }
            if he != Ps::MAX && (r as i64) > lim("P5.release", he as i64 - self.cfg.release_advance as i64) {
                self.log.report(PreRule::Advance, r, format!("release issued at {r} ps for the operation at {he} ps: later than releaseAdvance {} ps before", self.cfg.release_advance));
            }
        }
    }
}
