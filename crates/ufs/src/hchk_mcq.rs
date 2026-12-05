// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `HciChk` rules of Multi-Circular Queue mode (HCI-H15 .. H17, HCI-X17 .. X21), JESD223G 4.4, 5.9, 6.2. A child module of `hchk`. The checker
//! keeps its own shadow of the submission queues (the entries software enqueued, in order), of the arbitration pointer and of the commands in
//! flight, and judges the controller by the pointers, the completion queue entries and the order of the commands on the link.

use super::*;
use crate::mcq::{self, bytes, ENTRY, MAXQ};

#[derive(Clone, Debug, Default)]
struct Entry {
    words: [u32; 8],
    at: Ps,
    tag: u8,
    /// a nullified UTRD (CT = Fh): fetched, never sent
    nul: bool,
}

#[derive(Clone, Debug)]
pub(super) struct MqShadow {
    /// entries enqueued per submission queue (head first) and the tail pointer the host last wrote
    sq: [Vec<Entry>; MAXQ],
    tail: [u32; MAXQ],
    /// MCQConfig as the host wrote it, the round robin pointer of the arbiter
    mac: u32,
    arb: u32,
    pl: [u32; MAXQ],
    rr: usize,
    /// commands in flight: tag -> (submission queue, entry, initiator ID, LUN)
    inflight: BTreeMap<u8, (usize, [u32; 8], u8, u8)>,
    /// pointers at the last look
    hp: [u32; MAXQ],
    cq_tp: [u32; MAXQ],
}

impl Default for MqShadow {
    fn default() -> MqShadow {
        MqShadow { sq: Default::default(), tail: [0; MAXQ], mac: 0x1f, arb: 0, pl: [0; MAXQ], rr: 0, inflight: BTreeMap::new(), hp: [0; MAXQ], cq_tp: [0; MAXQ] }
    }
}

impl HciChk {
    /// Register writes of MCQ mode, before the controller reacts (H15, H16, H17).
    pub(super) fn mq_mmio(&mut self, t: Ps, off: u32, v: u32, hci: &Hci, mem: &Mem) {
        if off == reg::CONFIG && (hci.utrldbr != 0 || hci.mcq.active != 0 || hci.mcq.sq.iter().any(|s| s.en && s.hp != s.tp)) {
            self.rep.flag(t, Rule::McqMode, "Config.QT written with requests outstanding".into());
        }
        if off == reg::UTRLDBR && hci.mcq.qt && v != 0 {
            self.rep.flag(t, Rule::McqMode, "UTRLDBR written in multi-circular queue mode".into());
        }
        if off == mcq::MCQCFG {
            self.mq.mac = v >> 8 & 0x1ff;
            self.mq.arb = v & 3;
        }
        if (mcq::QCFG..mcq::QCFG + 0x40 * MAXQ as u32).contains(&off) {
            let (y, o) = (((off - mcq::QCFG) / 0x40) as usize, (off - mcq::QCFG) % 0x40);
            match o {
                mcq::q::SQATTR => {
                    let (en, size, cqid) = (v >> 31 != 0, v & 0xffff, (v >> 16 & 0xff) as usize);
                    self.mq.pl[y] = v >> 28 & 7;
                    if en && (size < 15 || !hci.mcq.cq.get(cqid).is_some_and(|c| c.en)) {
                        self.rep.flag(t, Rule::McqEnable, format!("SQ {y} enabled with SIZE {size} and CQ {cqid} {}", if hci.mcq.cq.get(cqid).is_some_and(|c| c.en) { "enabled" } else { "not enabled" }));
                    }
                    if en && !hci.mcq.sq[y].en {
                        self.mq.sq[y].clear();
                        self.mq.tail[y] = 0;
                        self.mq.hp[y] = 0;
                    }
                }
                mcq::q::CQATTR => {
                    let (en, size) = (v >> 31 != 0, v & 0xffff);
                    if en && size < 15 {
                        self.rep.flag(t, Rule::McqEnable, format!("CQ {y} enabled with SIZE {size}"));
                    }
                    if en && !hci.mcq.cq[y].en {
                        self.mq.cq_tp[y] = 0;
                    }
                }
                mcq::q::SQLBA | mcq::q::CQLBA if v & 0x3ff != 0 => self.rep.flag(t, Rule::McqEnable, format!("queue base {v:08x} is not 1 KB aligned")),
                _ => {}
            }
        }
        for y in 0..MAXQ {
            if off != mcq::sqdao(y) + 4 {
                continue;
            }
            let s = &hci.mcq.sq[y];
            let sz = bytes(s.size);
            let raw = v & 0x3ffff;
            let tail = raw & !(ENTRY - 1);
            // the entries added must fit in front of the head (4.4.1: the tail may not become equal to the head by filling the queue)
            let added = (tail + sz - self.mq.tail[y]) % sz;
            let free = (s.hp + sz - self.mq.tail[y] + sz - ENTRY) % sz;
            if raw % ENTRY != 0 || tail >= sz || !s.en || added > free {
                self.rep.flag(t, Rule::McqTail, format!("SQ {y} tail {tail:#x}: queue of {sz} bytes, head {:#x}, old tail {:#x}, enabled {}", s.hp, self.mq.tail[y], s.en));
            }
            // the entries between the old and the new tail are the new commands
            let mut p = self.mq.tail[y];
            let mut guard = 0;
            while p != tail && tail % ENTRY == 0 && tail < sz && guard < 64 {
                let w: [u32; 8] = std::array::from_fn(|k| mem.r32(s.base + u64::from(p) + 4 * k as u64));
                let ucd = u64::from(w[5]) << 32 | u64::from(w[4] & !0x7f);
                let tag = Upiu::parse(&mem.vec(ucd, 32)).map_or(0, |u| u.tag);
                self.mq.sq[y].push(Entry { words: w, at: t, tag, nul: w[0] >> 28 == 0xf });
                p = (p + ENTRY) % sz;
                guard += 1;
            }
            self.mq.tail[y] = tail;
        }
    }

    /// A command on the link in MCQ mode: which queue it came from (X19), the number in flight (X20).
    pub(super) fn mq_tx(&mut self, t: Ps, u: &Upiu, hci: &Hci) {
        if !hci.mcq.qt || !matches!(u.code(), tc::COMMAND | tc::NOP_OUT | tc::QUERY_REQ) {
            return;
        }
        // the queue whose head entry is this command
        let Some(y) = (0..MAXQ).find(|&y| self.mq.sq[y].first().is_some_and(|e| !e.nul && e.tag == u.tag)) else {
            self.rep.flag(t, Rule::McqPointers, format!("command with tag {} that is no head entry of a submission queue", u.tag));
            return;
        };
        // arbitration among the queues whose head entry was there before this instant (5.9.2, AS)
        let cand: Vec<usize> = (0..MAXQ).filter(|&k| self.mq.sq[k].first().is_some_and(|e| e.at < t)).collect();
        let want = if self.mq.arb == 1 {
            cand.iter().copied().min_by_key(|&k| (self.mq.pl[k], k))
        } else {
            (0..MAXQ).map(|i| (self.mq.rr + i) % MAXQ).find(|k| cand.contains(k))
        };
        if want != Some(y) {
            self.rep.flag(t, Rule::McqArb, format!("command of SQ {y} sent, arbitration {} wants {want:?} (candidates {cand:?})", if self.mq.arb == 1 { "strict priority" } else { "round robin" }));
        }
        if self.mq.arb != 1 {
            self.mq.rr = (y + 1) % MAXQ;
        }
        let e = self.mq.sq[y].remove(0);
        self.mq.inflight.insert(u.tag, (y, e.words, u.ext_iid() << 4 | u.iid(), u.lun));
        let out = self.mq.inflight.len() as u32;
        if out > lim("mcq_mac", i64::from(self.mq.mac + 1)) as u32 {
            self.rep.flag(t, Rule::McqMac, format!("{out} commands outstanding, MaxActiveCommand {}", self.mq.mac));
        }
    }

    /// Pointers and completion queue entries (X17, X18, X21).
    pub(super) fn mq_sync(&mut self, t: Ps, hci: &Hci, mem: &Mem) {
        if !hci.mcq.qt {
            return;
        }
        for y in 0..MAXQ {
            let s = &hci.mcq.sq[y];
            // the head as the register shows it to software
            let hp = hci.mcq_read(mcq::sqdao(y)).unwrap_or(0);
            if s.en && hp != self.mq.hp[y] {
                let sz = bytes(s.size);
                if hp != (self.mq.hp[y] + ENTRY) % sz && !self.mq.sq[y].is_empty() || hp >= sz {
                    self.rep.flag(t, Rule::McqPointers, format!("SQ {y} head moved from {:#x} to {hp:#x} (one entry is {ENTRY} bytes, queue {sz} bytes)", self.mq.hp[y]));
                }
                if self.mq.sq[y].first().is_some_and(|e| e.nul) {
                    self.mq.sq[y].remove(0);
                }
                self.mq.hp[y] = hp;
            }
            let c = &hci.mcq.cq[y];
            if c.en && c.tp != self.mq.cq_tp[y] {
                let sz = bytes(c.size);
                let old = self.mq.cq_tp[y];
                if c.tp != (old + ENTRY) % sz {
                    self.rep.flag(t, Rule::McqPointers, format!("CQ {y} tail moved from {old:#x} to {:#x} (queue {sz} bytes)", c.tp));
                }
                if c.is & 1 == 0 {
                    self.rep.flag(t, Rule::McqIrq, format!("CQ {y} entry pushed and CQIS.TEPS = 0"));
                }
                let e: [u32; 8] = std::array::from_fn(|k| mem.r32(c.base + u64::from(old) + 4 * k as u64));
                let tag = (e[5] & 0xff) as u8;
                match self.mq.inflight.remove(&tag) {
                    Some((sq, w, iid, lun)) => {
                        let ok = e[0] == ((w[4] & !0x7f) | sq as u32) && e[1] == w[5] && e[2] == w[6] && e[3] == w[7] && e[4] & 0xffff == 0 && e[5] >> 16 == u32::from(iid) && e[5] >> 8 & 0xff == u32::from(lun);
                        if !ok {
                            self.rep.flag(t, Rule::McqCqEntry, format!("CQ entry {e:08x?} for the command of SQ {sq} {w:08x?}"));
                        }
                    }
                    None if e[4] & 0xff == u32::from(ocs::ABORTED) => {}
                    None => self.rep.flag(t, Rule::McqCqEntry, format!("CQ entry {e:08x?} for a command that is not in flight")),
                }
                self.mq.cq_tp[y] = c.tp % sz;
            }
        }
    }
}
