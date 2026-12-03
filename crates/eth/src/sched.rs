// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The frame schedules of the end-to-end runs (`tools/eth/sched.txt`, the single source shared with the SystemVerilog reference): which frame station A or B
//! sends as its i-th frame. The Carcilator monitors compare what they see on the pins against `Sched::frame` bit for bit.

use crate::frame::{Frame, Tag};

const TEXT: &str = include_str!("../../../tools/eth/sched.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    A,
    B,
}

impl Who {
    pub fn mac(self) -> [u8; 6] {
        [2, 0, 0, 0, 0, if self == Who::A { 0x0A } else { 0x0B }]
    }
    pub fn peer(self) -> Who {
        if self == Who::A { Who::B } else { Who::A }
    }
    fn salt(self) -> usize {
        if self == Who::A { 0x0A } else { 0x0B }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: char,
    pub tags: u8,
    pub len: usize,
    pub gap: usize,
}

/// The parsed schedule table.
pub struct Sched {
    pub a: Vec<Row>,
    pub b: Vec<Row>,
    /// The PTP runs: XGMII master and slave, and the xMII master (see sched.txt).
    pub pa: Vec<Row>,
    pub pb: Vec<Row>,
    pub pm: Vec<Row>,
    /// the peer delay rows of both stations ([DA] then [DB])
    pub pd: Vec<Row>,
    /// `+SEED=n` of the run: changes the payload octets (the SystemVerilog references read the same plusarg).
    pub seed: usize,
}

impl Sched {
    pub fn load() -> Sched {
        let (mut a, mut b, mut pa, mut pb, mut pm, mut pd) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut cur = &mut a;
        for line in TEXT.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            match l {
                "[A]" => cur = &mut a,
                "[B]" => cur = &mut b,
                "[PA]" => cur = &mut pa,
                "[PB]" => cur = &mut pb,
                "[PM]" => cur = &mut pm,
                "[DA]" | "[DB]" => cur = &mut pd,
                _ => {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    assert_eq!(f.len(), 4, "sched.txt: bad row `{l}`");
                    cur.push(Row { kind: f[0].chars().next().unwrap(), tags: f[1].parse().unwrap(), len: f[2].parse().unwrap(), gap: f[3].parse().unwrap() });
                }
            }
        }
        Sched { a, b, pa, pb, pm, pd, seed: 0 }
    }

    pub fn with_seed(mut self, seed: usize) -> Sched {
        self.seed = seed;
        self
    }

    pub fn rows(&self, w: Who) -> &[Row] {
        if w == Who::A { &self.a } else { &self.b }
    }

    /// The i-th frame of station `w`.
    pub fn frame(&self, w: Who, i: usize) -> Option<Frame> {
        let r = *self.rows(w).get(i)?;
        let sa = w.mac();
        let da = w.peer().mac();
        let payload = |n: usize| -> Vec<u8> { (0..n).map(|j| ((i * 37 + j * 11 + w.salt() + self.seed * 53) & 0xFF) as u8).collect() };
        let mut f = match r.kind {
            'D' => Frame::new(da, sa, 0x0800, payload(r.len)),
            'G' => Frame::new(da, sa, 0x88F7, payload(r.len)),
            'L' => Frame::new(da, sa, r.len as u16, payload(r.len)),
            'P' => Frame::pause(sa, r.len as u16),
            'F' => {
                let mut t = [0u16; 8];
                for (n, x) in t.iter_mut().enumerate() {
                    *x = 16 * (n as u16 + 1);
                }
                Frame::pfc(sa, r.len as u8, t)
            }
            k => panic!("sched.txt: unknown kind {k}"),
        };
        let (pcp, vid) = ((i & 7) as u8, 100 + i as u16);
        f.tags = match r.tags {
            0 => vec![],
            1 => vec![Tag::c(pcp, vid)],
            _ => vec![Tag::s(pcp ^ 1, 200 + i as u16), Tag::c(pcp, vid)],
        };
        Some(f)
    }
}
