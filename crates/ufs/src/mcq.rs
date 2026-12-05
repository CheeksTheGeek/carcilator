// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UFSHCI Multi-Circular Queue mode (JESD223G 4.4, 5.2.2, 5.9, 6.2). Submission queues of UTRDs (32 bytes), completion queues of CQ entries
//! (32 bytes, 6.2.2.1), head and tail pointers in the controller (byte offsets from the queue base), `Config.QT` selecting the mode, MCQConfig
//! (MaxActiveCommand, arbitration scheme), per queue interrupt status / enable. Modelled: queues 0 and 1 (MAXQ = 1), 1:1 and N:1 mapping, round
//! robin and strict priority arbitration, SQ run-time registers up to SQRTC.STOP (not the cleanup task, ICU), no interrupt aggregation groups, no
//! ESI. UFSHCI 4.0 / 4.1 (JESD223E / F) are not on disk: this follows the 5.0 text; the 4.1 changes to the CQ entry (I_T_L_Q information) are not
//! separated from it. The register addresses of the run-time registers (SQDAO, SQISAO, CQDAO, CQISAO) are implementation specific: defined here.

use crate::hci::{Hci, HciFault};
use crate::mem::Mem;
use periph::Ps;

pub const MAXQ: usize = 2;
/// Queue configuration array: SQATTR0 at QCFGPTR x 200h (5.2.2); 40h per queue pair.
pub const QCFGPTR: u32 = 8;
pub const QCFG: u32 = QCFGPTR * 0x200;
pub const MCQCFG: u32 = 0x380;
/// Run-time registers (defined here): SQDAO / SQISAO / CQDAO / CQISAO of queue y.
pub const fn sqdao(y: usize) -> u32 {
    0x2000 + 0x80 * y as u32
}
pub const fn sqisao(y: usize) -> u32 {
    0x2000 + 0x80 * y as u32 + 0x40
}
pub const fn cqdao(y: usize) -> u32 {
    0x3000 + 0x80 * y as u32
}
pub const fn cqisao(y: usize) -> u32 {
    0x3000 + 0x80 * y as u32 + 0x40
}
/// A queue entry: 8 Dwords.
pub const ENTRY: u32 = 32;
/// IS bits of MCQ mode (5.3.1).
pub const IS_CQES: u32 = 1 << 20;
pub const IS_SQES: u32 = 1 << 19;

/// Offsets inside a queue configuration block (5.9.4, 5.9.5).
pub mod q {
    pub const SQATTR: u32 = 0x00;
    pub const SQLBA: u32 = 0x04;
    pub const SQUBA: u32 = 0x08;
    pub const SQDAO: u32 = 0x0c;
    pub const SQISAO: u32 = 0x10;
    pub const CQATTR: u32 = 0x20;
    pub const CQLBA: u32 = 0x24;
    pub const CQUBA: u32 = 0x28;
    pub const CQDAO: u32 = 0x2c;
    pub const CQISAO: u32 = 0x30;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sq {
    pub en: bool,
    pub pl: u32,
    pub cqid: usize,
    pub size: u32,
    pub base: u64,
    pub hp: u32,
    pub tp: u32,
    pub stop: bool,
    pub is: u32,
    pub ie: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Cq {
    pub en: bool,
    pub size: u32,
    pub base: u64,
    pub hp: u32,
    pub tp: u32,
    pub is: u32,
    pub ie: u32,
}

#[derive(Clone, Debug)]
pub struct Mcq {
    pub qt: bool,
    pub mac: u32,
    pub arb: u32,
    pub sq: [Sq; MAXQ],
    pub cq: [Cq; MAXQ],
    pub rr: usize,
    /// commands sent to the device and not completed
    pub active: u32,
    /// completions that wait for room in their completion queue: (cqid, 8 Dwords)
    pub wait: Vec<(usize, [u32; 8])>,
    /// the queue size in bytes of a queue whose SIZE field is `s`: (s + 1) x 4
    pub fetching: bool,
}

impl Default for Mcq {
    fn default() -> Mcq {
        Mcq { qt: false, mac: 0x1f, arb: 0, sq: [Sq::default(); MAXQ], cq: [Cq::default(); MAXQ], rr: 0, active: 0, wait: Vec::new(), fetching: false }
    }
}

/// Bytes of a queue of SIZE `s` (a zero based count of Dwords, 5.9.4.1).
pub fn bytes(size: u32) -> u32 {
    (size + 1) * 4
}

impl Mcq {
    pub fn sq_full(&self, y: usize) -> bool {
        let s = &self.sq[y];
        (s.tp + ENTRY) % bytes(s.size) == s.hp
    }
}

/// Defects of the MCQ engine of the controller (carried by `HciFault`).
impl Hci {
    pub(crate) fn mcq_idle(&self) -> bool {
        !self.mcq.qt || (self.mcq.active == 0 && self.mcq.wait.is_empty() && self.mcq.sq.iter().all(|s| !s.en || s.hp == s.tp))
    }

    /// MCQ register read (None: not an MCQ register).
    pub fn mcq_read(&self, off: u32) -> Option<u32> {
        if off == MCQCFG {
            return Some(self.mcq.mac << 8 | self.mcq.arb);
        }
        if (QCFG..QCFG + 0x40 * 32).contains(&off) {
            let (y, o) = (((off - QCFG) / 0x40) as usize, (off - QCFG) % 0x40);
            if y >= MAXQ {
                return Some(0xdead_beef);
            }
            let (s, c) = (&self.mcq.sq[y], &self.mcq.cq[y]);
            return Some(match o {
                q::SQATTR => u32::from(s.en) << 31 | s.pl << 28 | (s.cqid as u32) << 16 | s.size,
                q::SQLBA => s.base as u32,
                q::SQUBA => (s.base >> 32) as u32,
                q::SQDAO => sqdao(y),
                q::SQISAO => sqisao(y),
                q::CQATTR => u32::from(c.en) << 31 | c.size,
                q::CQLBA => c.base as u32,
                q::CQUBA => (c.base >> 32) as u32,
                q::CQDAO => cqdao(y),
                q::CQISAO => cqisao(y),
                _ => 0,
            });
        }
        for y in 0..MAXQ {
            let (s, c) = (&self.mcq.sq[y], &self.mcq.cq[y]);
            let r = match off {
                // McqHeadSkip: the head register runs one entry ahead (software does not use it, the controller's own pointer is right)
                o if o == sqdao(y) => if self.fault == HciFault::McqHeadSkip && s.hp != 0 { (s.hp + ENTRY) % bytes(s.size) } else { s.hp },
                o if o == sqdao(y) + 4 => s.tp,
                o if o == sqdao(y) + 8 => u32::from(s.stop),
                o if o == sqdao(y) + 0x10 => u32::from(s.stop),
                o if o == sqisao(y) => s.is,
                o if o == sqisao(y) + 4 => s.ie,
                o if o == cqdao(y) => c.hp,
                o if o == cqdao(y) + 4 => c.tp,
                o if o == cqisao(y) => c.is,
                o if o == cqisao(y) + 4 => c.ie,
                _ => continue,
            };
            return Some(r);
        }
        None
    }

    /// The IS bits that MCQ mode derives from the queue interrupt registers (5.3.1 CQES, SQES).
    pub(crate) fn mcq_is(&self) -> u32 {
        if !self.mcq.qt {
            return 0;
        }
        let cq = self.mcq.cq.iter().any(|c| c.is & c.ie != 0);
        let sq = self.mcq.sq.iter().any(|s| s.is & s.ie != 0);
        (u32::from(cq) * IS_CQES) | (u32::from(sq) * IS_SQES)
    }

    /// MCQ register write; true when the offset belongs to MCQ.
    pub(crate) fn mcq_write(&mut self, t: Ps, off: u32, v: u32) -> bool {
        if off == MCQCFG {
            self.mcq.mac = v >> 8 & 0x1ff;
            self.mcq.arb = v & 3;
            return true;
        }
        if (QCFG..QCFG + 0x40 * 32).contains(&off) {
            let (y, o) = (((off - QCFG) / 0x40) as usize, (off - QCFG) % 0x40);
            if y >= MAXQ {
                return true;
            }
            match o {
                q::SQATTR => {
                    let s = &mut self.mcq.sq[y];
                    let en = v >> 31 != 0;
                    if en && !s.en {
                        s.hp = 0;
                        s.tp = 0;
                    }
                    s.en = en;
                    s.pl = v >> 28 & 7;
                    s.cqid = ((v >> 16 & 0xff) as usize).min(MAXQ - 1);
                    s.size = v & 0xffff;
                }
                q::SQLBA => self.mcq.sq[y].base = self.mcq.sq[y].base & !0xffff_ffff | u64::from(v & !0x3ff),
                q::SQUBA => self.mcq.sq[y].base = self.mcq.sq[y].base & 0xffff_ffff | u64::from(v) << 32,
                q::CQATTR => {
                    let c = &mut self.mcq.cq[y];
                    let en = v >> 31 != 0;
                    if en && !c.en {
                        c.hp = 0;
                        c.tp = 0;
                    }
                    c.en = en;
                    c.size = v & 0xffff;
                }
                q::CQLBA => self.mcq.cq[y].base = self.mcq.cq[y].base & !0xffff_ffff | u64::from(v & !0x3ff),
                q::CQUBA => self.mcq.cq[y].base = self.mcq.cq[y].base & 0xffff_ffff | u64::from(v) << 32,
                _ => {}
            }
            return true;
        }
        for y in 0..MAXQ {
            match off {
                o if o == sqdao(y) + 4 => {
                    if self.mcq.sq[y].en {
                        // the pointer is a multiple of an entry (a misaligned value is rounded down: defined here)
                        self.mcq.sq[y].tp = v & 0x3ffff & !(ENTRY - 1);
                        self.mcq_kick(t);
                    }
                }
                o if o == sqdao(y) + 8 => self.mcq.sq[y].stop = v & 1 != 0,
                o if o == sqisao(y) => self.mcq.sq[y].is &= !v,
                o if o == sqisao(y) + 4 => self.mcq.sq[y].ie = v & 0xf,
                o if o == cqdao(y) => {
                    self.mcq.cq[y].hp = v & 0x3ffff;
                    self.ev_mcq_push(t);
                }
                o if o == cqisao(y) => self.mcq.cq[y].is &= !v,
                o if o == cqisao(y) + 4 => self.mcq.cq[y].ie = v & 1,
                _ => continue,
            }
            return true;
        }
        false
    }
}

impl Hci {
    /// A tail pointer was written or room appeared: run the fetch loop after the fetch latency.
    pub(crate) fn mcq_kick(&mut self, t: Ps) {
        if !self.mcq.fetching {
            self.mcq.fetching = true;
            self.ev_mcq_fetch(t + self.lat.fetch);
        }
    }

    /// The submission queue the arbiter serves next (None: nothing to fetch).
    fn mcq_pick(&mut self) -> Option<usize> {
        let ready: Vec<usize> = (0..MAXQ).filter(|&y| self.mcq.sq[y].en && !self.mcq.sq[y].stop && self.mcq.sq[y].hp != self.mcq.sq[y].tp).collect();
        let strict = self.mcq.arb == 1 && self.fault != HciFault::McqStrictIgnored;
        let y = if strict {
            *ready.iter().min_by_key(|&&y| (self.mcq.sq[y].pl, y))?
        } else if self.fault == HciFault::McqRrStuck {
            *ready.first()?
        } else {
            let y = (0..MAXQ).map(|i| (self.mcq.rr + i) % MAXQ).find(|y| ready.contains(y))?;
            self.mcq.rr = (y + 1) % MAXQ;
            y
        };
        Some(y)
    }

    /// Fetch one entry (4.4.5 step 3): arbitration among the queues with entries, MaxActiveCommand respected.
    pub(crate) fn mcq_fetch(&mut self, t: Ps, mem: &mut Mem) {
        self.mcq.fetching = false;
        if !self.mcq.qt {
            return;
        }
        if self.mcq.active > self.mcq.mac && self.fault != HciFault::McqMacIgnored {
            return;
        }
        let Some(y) = self.mcq_pick() else { return };
        let (b, sz) = (self.mcq.sq[y].base + u64::from(self.mcq.sq[y].hp), bytes(self.mcq.sq[y].size));
        let s = &mut self.mcq.sq[y];
        s.hp = (s.hp + ENTRY) % sz;
        s.is |= 1;
        self.mcq.active += 1;
        self.dispatch_mcq(t, b, y as u8, mem);
        if self.mcq.sq.iter().any(|s| s.en && !s.stop && s.hp != s.tp) {
            self.mcq_kick(t);
        }
    }

    /// Push the completions that have room in their completion queue (a full queue keeps them until the host moves CQHP).
    pub(crate) fn mcq_push(&mut self, _t: Ps, mem: &mut Mem) {
        let mut i = 0;
        while i < self.mcq.wait.len() {
            let (cq, e) = self.mcq.wait[i];
            let c = self.mcq.cq[cq];
            let sz = bytes(c.size);
            let next = (c.tp + ENTRY) % sz;
            if !c.en || next == c.hp {
                i += 1;
                continue;
            }
            for (k, w) in e.iter().enumerate() {
                mem.w32(c.base + u64::from(c.tp) + 4 * k as u64, *w);
            }
            let c = &mut self.mcq.cq[cq];
            c.tp = if self.fault == HciFault::McqCqNoWrap && c.tp + ENTRY >= sz { sz } else { next };
            if self.fault != HciFault::McqNoTeps {
                c.is |= 1;
            }
            self.mcq.wait.remove(i);
        }
    }
}
