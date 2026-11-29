// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Avalon-MM Agent model: a word memory with random `waitrequest` (also decoupled from commands, also during idle cycles, forced when the
//! pending-response budget is spent, with room for `waitrequestAllowance` further commands), bursts (the Agent captures address and
//! burstcount only on the first beat), pipelined reads with latency spread and gaps in `readdatavalid`, fixed-latency reads, write
//! responses, `response` codes from error windows. Commands are executed when accepted (in order, hazard free); only the responses are
//! delayed.
//!
//! Registered outputs: [`Agent::sig`] is the drive of the current cycle. The shortest response is two cycles after the command's first
//! cycle with `waitrequest` LOW (accepted at edge e, driven for cycle e + 1, seen by the Host at edge e + 1).

use std::collections::VecDeque;

use amba::mem::Memory;
use amba::types::Rng;

use super::host::{ErrWin, err_resp};
use super::*;

#[derive(Clone, Debug)]
pub struct AgentCfg {
    pub cfg: AvmCfg,
    pub seed: u64,
    /// percent of cycles with `waitrequest` HIGH regardless of load (when `waitrequest` exists)
    pub wait_pct: u32,
    /// response latency spread in cycles from acceptance (in addition to the minimum)
    pub lat: (u32, u32),
    /// percent: `readdatavalid` held low in a cycle where a beat is ready (gaps inside a burst)
    pub gap_pct: u32,
    pub err: Vec<ErrWin>,
}

impl AgentCfg {
    pub fn new(cfg: AvmCfg) -> Self {
        AgentCfg { cfg, seed: 1, wait_pct: 30, lat: (0, 3), gap_pct: 20, err: Vec::new() }
    }
}

#[derive(Clone, Debug)]
enum Rsp {
    Rd { data: Vec<u8>, resp: u8 },
    Wr { resp: u8 },
}

struct Pending {
    ready_at: u64,
    r: Rsp,
    /// the last response of its command
    last: bool,
}

struct WBurst {
    /// word address of the first beat
    addr: u64,
    total: u32,
    done: u32,
    resp: u8,
}

pub struct Agent {
    pub sig: AvS,
    pub cfg: AgentCfg,
    pub mem: Memory,
    rng: Rng,
    cycle: u64,
    run: u32,
    wb: Option<WBurst>,
    rsp: VecDeque<Pending>,
    /// read / write commands whose last response has not been sent
    pend_cmds: u32,
    /// fixed latency: (drive at edge, data, resp)
    fixed: VecDeque<(u64, Vec<u8>, u8)>,
}

impl Agent {
    pub fn new(cfg: AgentCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        let dummy = vec![0u8; cfg.cfg.data_bytes];
        Agent { sig: AvS { readdata: dummy, ..Default::default() }, cfg, mem: Memory::new(), rng, cycle: 0, run: 0, wb: None, rsp: VecDeque::new(), pend_cmds: 0, fixed: VecDeque::new() }
    }

    pub fn idle(&self) -> bool {
        self.rsp.is_empty() && self.fixed.is_empty() && self.wb.is_none()
    }

    fn word(&self, addr: u64) -> Vec<u8> {
        let nb = self.cfg.cfg.data_bytes as u64;
        (0..nb).map(|l| self.mem.read_byte(addr * nb + l)).collect()
    }

    fn garbage(&mut self) -> Vec<u8> {
        (0..self.cfg.cfg.data_bytes).map(|_| self.rng.next_u64() as u8).collect()
    }

    fn lat(&mut self) -> u64 {
        let (lo, hi) = self.cfg.lat;
        self.rng.range(u64::from(lo), u64::from(hi.max(lo)))
    }

    pub fn clock(&mut self, reset_n: bool, m: &AvM) {
        let c = self.cfg.cfg.clone();
        if !reset_n {
            self.sig = AvS { waitrequest: c.waitrequest, readdata: vec![0; c.data_bytes], ..Default::default() };
            self.run = 0;
            self.wb = None;
            self.rsp.clear();
            self.fixed.clear();
            self.pend_cmds = 0;
            return;
        }
        self.cycle += 1;
        let now = self.cycle;
        // ---- the response of this cycle was seen by the Host
        if (self.sig.readdatavalid || self.sig.writeresponsevalid) && self.rsp.front().is_some_and(|p| p.ready_at <= now) {
            let p = self.rsp.pop_front().expect("rsp");
            if p.last {
                self.pend_cmds -= 1;
            }
        }
        // ---- the command of this edge
        let cmd = m.read || m.write;
        let wr = c.waitrequest && self.sig.waitrequest;
        if wr {
            if cmd {
                self.run += 1;
            }
        } else {
            self.run = 0;
        }
        let accepted = cmd && (!wr || (c.allowance > 0 && self.run <= c.allowance));
        if accepted {
            let min = u64::from(c.min_resp_latency);
            if m.write {
                let mut w = self.wb.take().unwrap_or_else(|| {
                    let bc = if c.burst_bits > 0 { m.burstcount.max(1) } else { 1 };
                    WBurst { addr: m.address, total: bc, done: 0, resp: err_resp(&self.cfg.err, m.address) }
                });
                let nb = c.data_bytes as u64;
                if w.resp == RESP_OKAY {
                    for l in 0..nb {
                        if !c.byteenable || m.byteenable >> l & 1 != 0 {
                            self.mem.write_byte(c.beat_addr(w.addr, w.total, u64::from(w.done)) * nb + l, m.writedata[l as usize]);
                        }
                    }
                }
                w.done += 1;
                if w.done < w.total {
                    self.wb = Some(w);
                } else if c.wrv {
                    let lat = self.lat();
                    self.rsp.push_back(Pending { ready_at: (now + lat).max(now + min.saturating_sub(1)), r: Rsp::Wr { resp: w.resp }, last: true });
                    self.pend_cmds += 1;
                }
            } else {
                let bc = if c.burst_bits > 0 { m.burstcount.max(1) } else { 1 };
                let resp = err_resp(&self.cfg.err, m.address);
                if c.rdv {
                    let t0 = (now + self.lat()).max(now + min.saturating_sub(1));
                    for i in 0..u64::from(bc) {
                        let data = if resp == RESP_OKAY { self.word(c.beat_addr(m.address, bc, i)) } else { self.garbage() };
                        self.rsp.push_back(Pending { ready_at: t0 + i, r: Rsp::Rd { data, resp }, last: i + 1 == u64::from(bc) });
                    }
                    self.pend_cmds += 1;
                } else {
                    let data = if resp == RESP_OKAY { self.word(m.address) } else { self.garbage() };
                    self.fixed.push_back((now + u64::from(c.read_latency) - 1, data, resp));
                }
            }
        }
        // ---- next drive
        let mut s = AvS { readdata: self.garbage(), ..Default::default() };
        if c.response {
            s.response = (self.rng.next_u64() & 3) as u8; // don't care without a valid
            if s.response == RESP_RESERVED {
                s.response = RESP_OKAY;
            }
        }
        if c.waitrequest {
            let limit = if c.rdv || c.wrv { c.max_pending_reads.max(1) } else { u32::MAX };
            let room_needed = c.allowance + 1;
            let forced = self.pend_cmds.saturating_add(room_needed) > limit && (c.rdv || c.wrv);
            s.waitrequest = forced || self.rng.pct(self.cfg.wait_pct);
        }
        if c.rdv || c.wrv {
            if let Some(p) = self.rsp.front() {
                let due = p.ready_at <= now;
                let gap = matches!(p.r, Rsp::Rd { .. }) && self.rng.pct(self.cfg.gap_pct);
                if due && !gap {
                    match &p.r {
                        Rsp::Rd { data, resp } => {
                            s.readdatavalid = true;
                            s.readdata = data.clone();
                            s.response = *resp;
                        }
                        Rsp::Wr { resp } => {
                            s.writeresponsevalid = true;
                            s.response = *resp;
                        }
                    }
                }
            }
        } else if let Some((_, d, r)) = self.fixed.pop_front_if(|f| f.0 <= now) {
            s.readdata = d;
            s.response = r;
        }
        self.sig = s;
    }
}
