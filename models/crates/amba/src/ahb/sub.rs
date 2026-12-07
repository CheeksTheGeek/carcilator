// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AHB Subordinate model: memory with wait states, the two-cycle ERROR response, an exclusive access monitor, junk on the
//! signals the specification leaves free, and a default-Subordinate mode (ERROR for every NONSEQ / SEQ).
//!
//! The Subordinate samples the address phase when the bus `HREADY` is HIGH and `HSEL` is HIGH, and completes its data phase at the first
//! edge with `HREADY` HIGH afterwards. It drives `HREADYOUT` in [`Subordinate::sig`]`.hready`.

use super::addr;
use super::*;
use crate::mem::Memory;
use crate::types::Rng;

/// Addresses `[lo, hi)` that answer ERROR.
#[derive(Clone, Debug)]
pub struct ErrRange {
    pub lo: u64,
    pub hi: u64,
    pub read: bool,
    pub write: bool,
}

pub fn err_for(r: &[ErrRange], a: u64, write: bool) -> bool {
    r.iter().any(|e| a >= e.lo && a < e.hi && if write { e.write } else { e.read })
}

#[derive(Clone, Debug)]
pub struct SubCfg {
    pub cfg: AhbCfg,
    pub seed: u64,
    pub mem_base: u64,
    /// Bytes of memory; accesses outside answer ERROR. 0 = the whole address space.
    pub mem_size: u64,
    /// Wait states per transfer, uniform in `lo..=hi`.
    pub waits: (u32, u32),
    /// Extra wait states inserted before an ERROR response (the two ERROR cycles come after them).
    pub err_waits: (u32, u32),
    pub err: Vec<ErrRange>,
    /// Exclusive access monitor present (else HEXOKAY is always LOW).
    pub exclusive: bool,
    /// Drive random data on HRDATA while waiting and on inactive lanes (both free in the specification).
    pub junk: bool,
    /// Default Subordinate: ERROR for every NONSEQ / SEQ, no memory.
    pub default_sub: bool,
}

impl SubCfg {
    pub fn new(cfg: AhbCfg) -> Self {
        SubCfg { cfg, seed: 1, mem_base: 0, mem_size: 0, waits: (0, 0), err_waits: (0, 0), err: Vec::new(), exclusive: true, junk: false, default_sub: false }
    }
    pub fn stress(cfg: AhbCfg, seed: u64) -> Self {
        SubCfg { seed, waits: (0, 3), err_waits: (0, 2), junk: true, ..Self::new(cfg) }
    }
}

#[derive(Clone, Debug)]
struct Pend {
    addr: u64,
    write: bool,
    size: u8,
    burst: u8,
    excl: bool,
    master: u32,
    prot: u8,
    nonsec: bool,
    wait: u32,
    err: bool,
    ph: Ph,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Wait,
    Err1,
    Err2,
    Ok,
}

#[derive(Clone, Debug, Default)]
pub struct SubStats {
    pub reads: u64,
    pub writes: u64,
    pub errors: u64,
    pub wait_states: u64,
    pub excl_reads_ok: u64,
    pub excl_writes_ok: u64,
    pub excl_writes_failed: u64,
    pub locked: u64,
}

pub struct Subordinate {
    pub sig: AhbS,
    pub cfg: SubCfg,
    pub mem: Memory,
    pub stats: SubStats,
    rng: Rng,
    pend: Option<Pend>,
    resv: Vec<(u32, u64, u8, u8, u8, bool)>,
}

impl Subordinate {
    pub fn new(cfg: SubCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        Subordinate { sig: AhbS { hrdata: vec![0; cfg.cfg.data_bytes], ..Default::default() }, cfg, mem: Memory::new(), stats: SubStats::default(), rng, pend: None, resv: Vec::new() }
    }

    pub fn idle(&self) -> bool {
        self.pend.is_none()
    }

    fn in_window(&self, a: u64) -> bool {
        self.cfg.mem_size == 0 || (a >= self.cfg.mem_base && a < self.cfg.mem_base + self.cfg.mem_size)
    }

    fn byte_addrs(p: &Pend) -> impl Iterator<Item = u64> {
        let sz = addr::size_bytes(p.size);
        let lo = p.addr & !(sz - 1);
        (0..sz).map(move |i| lo + i)
    }

    fn resv_match(&self, p: &Pend) -> bool {
        self.resv.contains(&(p.master, p.addr, p.size, p.prot, p.burst, p.nonsec))
    }

    /// HEXOKAY of an exclusive transfer in its (successful) last cycle.
    fn exokay(&self, p: &Pend) -> bool {
        p.excl && self.cfg.exclusive && self.cfg.cfg.excl && (!p.write || self.resv_match(p))
    }

    fn complete(&mut self, p: &Pend, m: &AhbM) {
        if p.err {
            self.stats.errors += 1;
            return;
        }
        let bus = self.cfg.cfg.data_bytes;
        let e = self.cfg.cfg.endian;
        if p.write {
            self.stats.writes += 1;
            let ok = !p.excl || self.exokay(p);
            if p.excl {
                if ok {
                    self.stats.excl_writes_ok += 1;
                } else {
                    self.stats.excl_writes_failed += 1;
                }
                self.resv.retain(|r| r.0 != p.master);
            }
            if ok {
                let mut touched = Vec::new();
                for a in Self::byte_addrs(p) {
                    let lane = addr::lane_of_byte(a, bus, e);
                    if !self.cfg.cfg.write_strobes || m.hwstrb >> lane & 1 != 0 {
                        self.mem.write_byte(a, m.wbyte(lane));
                    }
                    touched.push(a);
                }
                // any completed write to a reserved location ends the reservation (a same-Manager update is IMPLEMENTATION DEFINED, C 10.1)
                self.resv.retain(|r| {
                    let rs = addr::size_bytes(r.2);
                    let rlo = r.1 & !(rs - 1);
                    !touched.iter().any(|&a| a >= rlo && a < rlo + rs)
                });
            }
        } else {
            self.stats.reads += 1;
            if p.excl && self.exokay(p) {
                self.stats.excl_reads_ok += 1;
                self.resv.retain(|r| r.0 != p.master);
                self.resv.push((p.master, p.addr, p.size, p.prot, p.burst, p.nonsec));
            }
        }
    }

    fn read_data(&mut self, p: &Pend) -> Vec<u8> {
        let bus = self.cfg.cfg.data_bytes;
        let mut d: Vec<u8> = if self.cfg.junk { (0..bus).map(|_| self.rng.next_u64() as u8).collect() } else { vec![0; bus] };
        for a in Self::byte_addrs(p) {
            d[addr::lane_of_byte(a, bus, self.cfg.cfg.endian)] = self.mem.read_byte(a);
        }
        d
    }

    /// One clock edge. `hsel`: this Subordinate's select; `hready_in`: the bus HREADY (the multiplexor output).
    pub fn clock(&mut self, reset_n: bool, m: &AhbM, hsel: bool, hready_in: bool) {
        if !reset_n {
            self.sig = AhbS { hrdata: vec![0; self.cfg.cfg.data_bytes], ..Default::default() };
            self.pend = None;
            self.resv.clear();
            return;
        }
        if hready_in {
            if let Some(p) = self.pend.take() {
                self.complete(&p, m);
            }
            if hsel && m.htrans >= NONSEQ {
                if m.hmastlock {
                    self.stats.locked += 1;
                }
                let sz = addr::size_bytes(m.hsize);
                let a = m.haddr & !(sz - 1);
                let err = self.cfg.default_sub || !self.in_window(a) || err_for(&self.cfg.err, m.haddr, m.hwrite) || sz > self.cfg.cfg.data_bytes as u64;
                let (lo, hi) = self.cfg.waits;
                let (elo, ehi) = self.cfg.err_waits;
                let wait = if self.cfg.default_sub { 0 } else { self.rng.range(u64::from(lo), u64::from(hi.max(lo))) as u32 } + if err && !self.cfg.default_sub { self.rng.range(u64::from(elo), u64::from(ehi.max(elo))) as u32 } else { 0 };
                let mut p = Pend { addr: m.haddr, write: m.hwrite, size: m.hsize, burst: m.hburst, excl: self.cfg.cfg.excl && m.hexcl, master: m.hmaster, prot: m.hprot, nonsec: m.hnonsec, wait, err, ph: Ph::Wait };
                p.ph = Self::next_phase(&p);
                self.pend = Some(p);
            }
        } else if let Some(p) = self.pend.as_mut() {
            match p.ph {
                Ph::Wait => {
                    p.wait = p.wait.saturating_sub(1);
                    p.ph = Self::next_phase(p);
                }
                Ph::Err1 => p.ph = Ph::Err2,
                _ => {}
            }
        }
        // the drive of the coming cycle
        let bus = self.cfg.cfg.data_bytes;
        let mut s = AhbS { hrdata: if self.cfg.junk { (0..bus).map(|_| self.rng.next_u64() as u8).collect() } else { vec![0; bus] }, ..Default::default() };
        if let Some(p) = self.pend.clone() {
            match p.ph {
                Ph::Wait => {
                    s.hready = false;
                    self.stats.wait_states += 1;
                }
                Ph::Err1 => {
                    s.hready = false;
                    s.hresp = true;
                    s.hrdata = vec![0; bus];
                }
                Ph::Err2 => {
                    s.hresp = true;
                    s.hrdata = vec![0; bus];
                }
                Ph::Ok => {
                    if !p.write {
                        s.hrdata = self.read_data(&p);
                    }
                    s.hexokay = self.exokay(&p);
                }
            }
            if self.cfg.cfg.user_data_bits > 0 && p.ph == Ph::Ok {
                s.hruser = self.rng.next_u64() & (u64::MAX >> (64 - self.cfg.cfg.user_data_bits.min(64)));
            }
            if self.cfg.cfg.user_resp_bits > 0 && p.ph == Ph::Ok {
                s.hbuser = self.rng.next_u64() & (u64::MAX >> (64 - self.cfg.cfg.user_resp_bits.min(64)));
            }
        }
        self.sig = s;
    }

    fn next_phase(p: &Pend) -> Ph {
        if p.wait > 0 {
            Ph::Wait
        } else if p.err {
            Ph::Err1
        } else {
            Ph::Ok
        }
    }
}
