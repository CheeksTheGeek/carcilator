// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Trace builder for the rule tests: hand-made Dword streams on both directions of the cable, fed to the checker one slot (one Gen3 Dword
//! time) at a time. Every violation carries the exact ps of the slot that caused it, which the tests assert.
#![allow(dead_code)]

use sata::checker::*;
use sata::code::*;
use sata::fis::*;
use sata::oob::*;
use sata::phy::Tx;
use sata::rules::Rule;
use sata::Ps;

pub const DW: Ps = 6_667;

pub fn sync() -> Dword {
    Prim::Sync.dword()
}
pub fn p(x: Prim) -> Dword {
    x.dword()
}

/// A trace: the checker, the clock and the two streams being built.
pub struct Tr {
    pub c: Checker,
    pub t: Ps,
    pub h: Vec<Dword>,
    pub d: Vec<Dword>,
    pub t0: Ps,
}

impl Tr {
    pub fn new() -> Tr {
        Tr::with(CheckCfg::default())
    }

    /// Both ends in the Link state at 1 000 000 ps, an ALIGNP pair and 16 SYNCP Dwords each way already past.
    pub fn with(cfg: CheckCfg) -> Tr {
        let mut c = Checker::new(cfg);
        c.tx(Dir::H2D, 1_000_000, Tx::Link(Speed::G3));
        c.tx(Dir::D2H, 1_000_000, Tx::Link(Speed::G3));
        let mut t = Tr { c, t: 1_000_000, h: vec![], d: vec![], t0: 1_000_000 };
        t.h.extend([p(Prim::Align), p(Prim::Align)]);
        t.d.extend([p(Prim::Align), p(Prim::Align)]);
        t.pad(16);
        t.flush();
        t
    }

    /// Append `n` SYNCP slots to both streams.
    pub fn pad(&mut self, n: usize) {
        for _ in 0..n {
            self.h.push(sync());
            self.d.push(sync());
        }
    }

    /// Make both streams as long as the longer one (SYNCP fills).
    pub fn level(&mut self) {
        let n = self.h.len().max(self.d.len());
        self.h.resize(n, sync());
        self.d.resize(n, sync());
    }

    /// Feed the built streams to the checker (the time of slot `k` is `t0 + k * DW` counted from the last flush).
    pub fn flush(&mut self) {
        self.level();
        for k in 0..self.h.len() {
            self.c.dword(Dir::H2D, self.t, self.h[k]);
            self.c.dword(Dir::D2H, self.t, self.d[k]);
            self.t += DW;
        }
        self.h.clear();
        self.d.clear();
    }

    /// The time of the next slot to be appended (after what has been flushed).
    pub fn now(&self) -> Ps {
        self.t + self.h.len().max(self.d.len()) as u64 * DW
    }

    /// The time of slot `k` of the current (unflushed) streams.
    pub fn at(&self, k: usize) -> Ps {
        self.t + k as u64 * DW
    }

    pub fn ids(&mut self) -> Vec<&'static str> {
        self.flush();
        self.c.ids()
    }

    pub fn finish(&mut self) -> Vec<(&'static str, Ps)> {
        self.flush();
        let t = self.t;
        self.c.finish(t);
        self.c.violations.iter().map(|v| (v.rule.id(), v.t)).collect()
    }

    pub fn only(&mut self, r: Rule) -> Ps {
        let v = self.finish();
        assert_eq!(v.iter().map(|x| x.0).collect::<Vec<_>>(), vec![r.id()], "{:#?}", self.c.violations);
        v[0].1
    }

    pub fn clean(&mut self) {
        let v = self.finish();
        assert!(v.is_empty(), "{:#?}", self.c.violations);
    }
}

/// Options of one frame.
#[derive(Clone)]
pub struct Fo {
    /// the receiver answers R_RDYP
    pub rrdy: bool,
    /// the sender sends X_RDYP before SOFP
    pub xrdy: bool,
    /// XOR into the transmitted CRC Dword (before scrambling)
    pub crc_xor: u32,
    /// the status the receiver gives (None: R_OKP for a good CRC else R_ERRP)
    pub status: Option<Prim>,
    /// WTRMP slots the sender sends after EOFP (at least 4 are needed for the status to arrive)
    pub wtrm: usize,
    /// after the status the sender goes on with this primitive for `post` slots before SYNCP
    pub post: Option<(Prim, usize)>,
    /// insert HOLDP / HOLDAP pairs in the data: (data index, HOLDP slots) sent by the sender, the receiver answers with HOLDAP
    pub holds: Vec<(usize, usize)>,
    /// leave the CRC out (a frame of only the FIS type Dword and nothing else)
    pub no_crc: bool,
}

impl Default for Fo {
    fn default() -> Fo {
        Fo { rrdy: true, xrdy: true, crc_xor: 0, status: None, wtrm: 4, post: None, holds: vec![], no_crc: false }
    }
}

/// The two streams of a frame of `fis` sent by `dir`, aligned slot by slot.
pub fn frame(fis: &[u32], o: &Fo) -> (Vec<Dword>, Vec<Dword>) {
    let mut s = vec![];
    let mut r = vec![];
    if o.xrdy {
        s.extend([p(Prim::XRdy); 3]);
    } else {
        s.extend([sync(); 3]);
    }
    r.extend([sync()]);
    if o.rrdy {
        r.extend([p(Prim::RRdy); 3]);
    }
    r.resize(s.len(), sync());
    s.push(p(Prim::Sof));
    let mut scr = Scrambler::default();
    let mut crc = CRC_INIT;
    let mut words: Vec<u32> = vec![];
    for w in fis {
        words.push(*w);
        crc = crc_dword(crc, *w);
    }
    if !o.no_crc {
        words.push(crc ^ o.crc_xor);
    }
    for (i, w) in words.iter().enumerate() {
        for (at, n) in &o.holds {
            if *at == i {
                for _ in 0..*n {
                    s.push(p(Prim::Hold));
                }
            }
        }
        s.push(Dword::data(w ^ scr.next_dword()));
    }
    s.push(p(Prim::Eof));
    let eof = s.len() - 1;
    r.resize(eof + 1, p(Prim::RIp));
    let good = !o.no_crc && o.crc_xor == 0 && words.len() >= 2;
    let st = o.status.unwrap_or(if good { Prim::ROk } else { Prim::RErr });
    for k in 0..o.wtrm {
        s.push(p(Prim::Wtrm));
        r.push(if k < 2 { p(Prim::RIp) } else { p(st) });
    }
    if let Some((x, n)) = o.post {
        for _ in 0..n {
            s.push(p(x));
            r.push(p(st));
        }
    }
    s.push(sync());
    r.push(sync());
    (s, r)
}

/// Add a frame sent by `dir` to the trace.
pub fn send(t: &mut Tr, dir: Dir, fis: &[u32], o: &Fo) {
    t.level();
    let (s, r) = frame(fis, o);
    match dir {
        Dir::H2D => {
            t.h.extend(s);
            t.d.extend(r);
        }
        Dir::D2H => {
            t.d.extend(s);
            t.h.extend(r);
        }
    }
    t.level();
}

pub fn fis(f: Fis) -> Vec<u32> {
    f.dwords()
}

pub fn cmd(command: u8) -> RegH2D {
    RegH2D { c: true, command, device: 0x40, ..Default::default() }
}

pub fn regd2h(status: u8, error: u8, i: bool) -> Fis {
    Fis::RegD2H(RegD2H { pm: 0, i, status, error, lba: 0, device: 0, count: 0 })
}

/// A Register D2H signature FIS (11.2).
pub fn signature_fis() -> Vec<u32> {
    fis(Fis::RegD2H(RegD2H { pm: 0, i: false, status: 0, error: 1, lba: 1, device: 0, count: 1 }))
}

/// The conversation of a host that has seen the signature: the checker expects commands from here on.
pub fn after_signature(t: &mut Tr) {
    send(t, Dir::D2H, &signature_fis(), &Fo::default());
    t.pad(4);
}

/// OOB: a signal of `n` bursts from `t0` (nominal burst length, `gap` between them).
pub fn oob(c: &mut Checker, dir: Dir, t0: Ps, n: usize, burst: Ps, gap: Ps) -> Ps {
    let mut t = t0;
    for _ in 0..n {
        c.burst(dir, t, t + burst);
        t += burst + gap;
    }
    t - gap
}
