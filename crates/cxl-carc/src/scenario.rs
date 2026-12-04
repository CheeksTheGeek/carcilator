// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenario programs of the Carcilator runs (`PROG`), for both roles of the Rust port. The host role (Downstream Port) drives, the device role answers.
//!   0  bring the link up (training, SDS, ARB/MUX Active) and hold it for a while
//!   1  CXL.mem reads: the host reads `N_READS` lines, the device answers with data derived from the address, the host checks every byte
//!   2  stack: CXL.io enumeration and HDM programming over TLPs, CXL.mem writes and reads through the decoder, CXL.cache flows (see `stack.rs`)

use crate::stack::Stack;
use cxl::flex::Dir;
use cxl::msg::*;
use cxl::port::*;
use periph::Ps;

pub const N_READS: u16 = 48;

pub struct Scenario {
    pub prog: u32,
    #[allow(dead_code)]
    pub seed: u64,
    active_since: Option<Ps>,
    started: Option<Ps>,
    done: bool,
    ok: bool,
    sent: u16,
    got: u16,
    bad: u32,
    stack: Option<Stack>,
}

pub fn line_of(addr: u64) -> [u8; 64] {
    let mut d = [0u8; 64];
    for (i, b) in d.iter_mut().enumerate() {
        *b = (addr >> 6).wrapping_mul(0x9E).wrapping_add(i as u64 * 7) as u8;
    }
    d
}

impl Scenario {
    pub fn new(prog: u32, seed: u64) -> Scenario {
        Scenario { prog, seed, active_since: None, started: None, done: false, ok: false, sent: 0, got: 0, bad: 0, stack: match prog { 2 => Some(Stack::new(seed)), 3 => Some(Stack::new_static(seed)), _ => None } }
    }

    pub fn set_devtype(&mut self, t: u8) {
        if let Some(s) = self.stack.as_mut() {
            s.faults.devtype = t;
        }
    }

    /// Arm a fault knob of the stack program (`io_*`, `dv_*`, `cm_*`, `ca_*`).
    pub fn arm(&mut self, name: &str) -> bool {
        match self.stack.as_mut() {
            Some(s) => s.faults.arm(name),
            None => false,
        }
    }

    pub fn finished(&self) -> bool {
        self.done
    }

    pub fn ok(&self) -> bool {
        self.ok
    }

    pub fn status(&self, h: &HostSide) -> String {
        format!("state {:?} vLSM {:?} sent {} got {} bad {}{}", h.port.st, h.port.am.v, self.sent, self.got, self.bad, self.stack.as_ref().map(|s| format!(" stack: {}", s.status())).unwrap_or_default())
    }

    pub fn counters(&self, h: &HostSide) -> String {
        let mut s = format!("flits_dn={} flits_up={} almps_dn={} almps_up={} reads={} bad={} fec_fixed={} dropped={} viral_peer={}", h.mon.flits[0], h.mon.flits[1], h.mon.almps[0], h.mon.almps[1], self.got, self.bad, h.port.fec_fixed, h.port.flits_dropped, h.port.ll68.peer_viral as u8);
        s.push_str(&format!(" dll={:?} dll_tx={} dll_rx={} dll_replays={} dll_bad={} dll_naks={}", h.port.dll.st, h.port.dll.n_tlp_tx, h.port.dll.n_tlp_rx, h.port.dll.n_replays, h.port.dll.n_bad, h.port.dll.n_naks_tx));
        if let Some(st) = &self.stack {
            s.push(' ');
            s.push_str(&st.counters());
        }
        s
    }

    fn send(h: &mut HostSide, m: Msg, d: Option<[u8; 64]>) {
        if h.port.f256() { h.port.ll256.send(m, d) } else { h.port.ll68.send(m, d) }
    }

    fn recv(h: &mut HostSide) -> Option<(Msg, Option<[u8; 64]>)> {
        if h.port.f256() { h.port.ll256.recv() } else { h.port.ll68.recv() }
    }

    pub fn step(&mut self, h: &mut HostSide, now: Ps) {
        if self.started.is_none() {
            self.started = Some(now);
        }
        let active = h.port.st == St::Data && h.port.am.v == [cxl::armux::Vlsm::Active; 2];
        if active && self.active_since.is_none() {
            self.active_since = Some(now);
        }
        let host = h.port.role == Dir::Dn;
        let ready = self.active_since.is_some_and(|t| now >= t + 3_000_000);
        match self.prog {
            1 if ready => {
                if host {
                    if self.sent < N_READS && h.port.am.can_send(1) {
                        let mut m = Msg::new(Kind::M2sReq);
                        m.op = cxl::tl::opc::MEM_RD;
                        m.mf = cxl::tl::opc::MF_NOOP;
                        m.snp = cxl::tl::opc::SNPT_CUR;
                        m.id = self.sent;
                        m.addr = 0x10_0000 + 64 * (self.sent as u64 + (self.seed % 17) * 100);
                        Self::send(h, m, None);
                        self.sent += 1;
                    }
                    while let Some((m, d)) = Self::recv(h) {
                        if m.kind == Kind::S2mDrs && d == Some(line_of(0x10_0000 + 64 * (m.id as u64 + (self.seed % 17) * 100))) {
                            self.got += 1;
                        } else {
                            self.bad += 1;
                        }
                    }
                    if self.got + self.bad as u16 >= N_READS && h.port.ll68.tx_idle() {
                        self.done = true;
                        self.ok = self.bad == 0;
                    }
                } else {
                    while let Some((m, _)) = Self::recv(h) {
                        if m.kind == Kind::M2sReq {
                            let mut r = Msg::new(Kind::S2mDrs);
                            r.id = m.id;
                            Self::send(h, r, Some(line_of(m.addr)));
                        }
                    }
                }
            }
            2 | 3 if ready => {
                if let Some(st) = self.stack.as_mut() {
                    st.step(h, now);
                    if st.done() {
                        self.done = true;
                        self.ok = st.ok();
                    }
                }
            }
            0 if self.active_since.is_some_and(|t| now >= t + 2_000_000) => {
                self.done = true;
                self.ok = true;
            }
            _ => {}
        }
        if !host {
            // the device instance never ends the run
            self.done = false;
        }
    }
}
