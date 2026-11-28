// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A timed bus recorder: turns packets, resets, chirps and resume signalling into line edges and feeds them to a [`Checker`].
//! It is the line the model-to-model runs and the negative tests drive.

use crate::Ps;
use crate::checker::{Checker, CheckerCfg};
use crate::line::{Line, Speed, Src, TxOpts, encode};
use crate::pkt::{Fault, Packet, Pid};

/// A bus with a checker on it.
pub struct Wire {
    pub chk: Checker,
    /// Current bus time (the end of the last thing placed on the wire).
    pub t: Ps,
    pub speed: Speed,
    /// The end of the last packet (SE0 to J / return to idle).
    pub last_end: Ps,
    /// Every packet placed on the wire: (src, sop, end, description).
    pub log: Vec<(Src, Ps, Ps, String)>,
}

impl Wire {
    pub fn new(cfg: CheckerCfg) -> Wire {
        let speed = cfg.speed;
        Wire { chk: Checker::new(cfg), t: 0, speed, last_end: 0, log: Vec::new() }
    }

    pub fn set_speed(&mut self, s: Speed) {
        self.speed = s;
        self.chk.set_speed(s);
    }

    /// Place raw packet bytes `gap_bits` bit times after the end of the last packet; returns (sop, end).
    pub fn send_bytes(&mut self, src: Src, bytes: &[u8], gap_bits: f64, opts: &TxOpts, note: &str) -> (Ps, Ps) {
        let gap = (self.speed.bits_ps(1000) as f64 * gap_bits / 1000.0) as Ps;
        let sop = (self.last_end + gap).max(self.t);
        let is_sof = bytes.first() == Some(&Pid::Sof.byte());
        let w = encode(self.speed, sop, bytes, is_sof, opts);
        for (t, st) in &w.edges {
            self.chk.line(*t, *st, src);
        }
        self.last_end = w.end;
        self.t = w.end;
        self.log.push((src, sop, w.end, note.to_string()));
        (sop, w.end)
    }

    /// Place a packet so that its SYNC starts at `sop` exactly.
    pub fn send_at(&mut self, src: Src, p: &Packet, sop: Ps) -> (Ps, Ps) {
        self.t = self.t.max(self.last_end);
        self.last_end = sop;
        self.t = 0;
        self.send_bytes(src, &p.to_bytes(), 0.0, &TxOpts::default(), &p.describe())
    }

    pub fn send(&mut self, src: Src, p: &Packet, gap_bits: f64) -> (Ps, Ps) {
        self.send_bytes(src, &p.to_bytes(), gap_bits, &TxOpts::default(), &p.describe())
    }

    pub fn send_fault(&mut self, src: Src, p: &Packet, gap_bits: f64, f: Fault) -> (Ps, Ps) {
        self.send_bytes(src, &p.to_bytes_with(f), gap_bits, &TxOpts::default(), &format!("{} [{f:?}]", p.describe()))
    }

    pub fn send_opts(&mut self, src: Src, p: &Packet, gap_bits: f64, o: &TxOpts) -> (Ps, Ps) {
        self.send_bytes(src, &p.to_bytes(), gap_bits, o, &p.describe())
    }

    /// Hold the line in `st` from the current time for `dur`, driven by `src`.
    pub fn hold(&mut self, src: Src, st: Line, dur: Ps) {
        self.chk.line(self.t, st, src);
        self.t += dur;
    }

    /// An edge to `st` now (no time passes).
    pub fn edge(&mut self, src: Src, st: Line) {
        self.chk.line(self.t, st, src);
    }

    /// Idle for `dur` (the bus idle state at the current speed is the last state held).
    pub fn idle(&mut self, dur: Ps) {
        self.t += dur;
    }

    /// The idle line level.
    pub fn idle_state(&self) -> Line {
        if self.speed == Speed::Hs { Line::Idle } else { Line::J }
    }
}
