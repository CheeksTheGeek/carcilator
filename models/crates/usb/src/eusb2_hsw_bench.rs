// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The tick bench of the eUSB2 native HS waveforms (mode 11, tick = half an HS UI: 1041.67 ps) and the Rust twin [`HswDev`] of
//! `rtl/usb2x_ref/eusb2_hsw.sv`, an eUSPn HS device: it enters HS on the EOReset strobe, decodes the packets of the host from the differential
//! levels (NRZI, SYNC, PID), answers a micro-SOF with an analog ping and a DATA0 with an ACK handshake packet.
//!
//! Word `a` (bench to RTL): `[1:0]` host level (0 idle, 1 J, 2 K, 3 eSE0 driven), `[2]` eD+ (single-ended: the strobe). Word `b`: `[1:0]` the
//! level the device drives (same codes). Plusargs of mode 11: `+HSW_SCEN=1` (entry, a micro-SOF with its ping, a token and data packet with the
//! ACK, a silent disconnect), `+SEED=n`, `+HFAULT=n` (1 strobe of 0.4 us, 2 a micro-SOF with the classic 40 UI EOP, 3 the missing ping is not
//! declared).

use crate::Ps;
use crate::bench::{Args, TickBench, Viol, viol};
use crate::eusb2::Sym;
use crate::eusb2_hsw::*;
use crate::pkt::{Packet, Pid};

pub const HSW_TICK_PS: Ps = 1042;

/// The time of tick `n`: n * 3125 / 3 ps (half an HS UI).
pub fn tth(n: u64) -> Ps {
    n * 3_125 / 3
}

/// The symbols of the handshake packet the device sends: SYNC of `sync_ui`, the PID byte `pid`, an EOP of `eop_ui` (K = true).
pub fn ack_syms(sync_ui: usize, pid: u8, eop_ui: usize) -> Vec<bool> {
    let s = encode(&[pid], sync_ui, eop_ui);
    s.into_iter().map(|x| x == Sym::K).collect()
}

/// The twin: one clock edge per call.
pub struct HswDev {
    pub fault: u8,
    hs: bool,
    strobe_cnt: u32,
    p_eplus: bool,
    cur: u8,
    run: u32,
    idx: u32,
    prev: bool,
    last_sym: u8,
    trail: u32,
    pid: u8,
    wait: i32,
    act: u8,
    // the response being driven
    tx: Vec<bool>,
    tx_i: usize,
    tx_ticks: u32,
    ping_left: u32,
    se0_left: u32,
    out: u8,
    resp_kind: u8,
}

impl HswDev {
    pub fn new(fault: u8) -> HswDev {
        HswDev { fault, hs: false, strobe_cnt: 0, p_eplus: false, cur: 0, run: 0, idx: 0, prev: true, last_sym: 0, trail: 0, pid: 0, wait: -1, act: 0, tx: Vec::new(), tx_i: 0, tx_ticks: 0, ping_left: 0, se0_left: 0, out: 0, resp_kind: 0 }
    }

    fn feed(&mut self, sym: u8) {
        // sym: 1 J, 2 K
        let k = sym == 2;
        if self.idx >= 32 && self.idx < 40 {
            let bit = k == self.prev;
            if bit {
                self.pid |= 1 << (self.idx - 32);
            }
        }
        if self.idx == 31 {
            // the last SYNC symbol
        }
        if sym == self.last_sym {
            self.trail += 1;
        } else {
            self.trail = 1;
            self.last_sym = sym;
        }
        self.prev = k;
        self.idx += 1;
    }

    pub fn tick(&mut self, a: u32) -> u32 {
        let f = self.fault;
        let lvl = (a & 3) as u8;
        let ep = a & 4 != 0;
        // ---- the entry strobe on eD+
        if ep {
            self.strobe_cnt += 1;
        } else {
            if self.p_eplus && self.strobe_cnt >= 10 {
                self.hs = true;
            }
            self.strobe_cnt = 0;
        }
        self.p_eplus = ep;
        // ---- the run of the host's level
        if lvl != self.cur {
            if self.cur == 1 || self.cur == 2 {
                if self.hs {
                    let n = self.run / 2;
                    for _ in 0..n {
                        self.feed(self.cur);
                    }
                }
                if lvl != 1 && lvl != 2 {
                    // the burst ends: the PID decides the answer
                    if self.hs && self.idx >= 41 {
                        match self.pid {
                            0xA5 => {
                                self.wait = match f {
                                    4 => 10,
                                    6 => 70,
                                    _ => 30,
                                };
                                self.resp_kind = 1;
                            }
                            0xC3 => {
                                self.wait = 40;
                                self.resp_kind = 2;
                            }
                            _ => {}
                        }
                    }
                    self.idx = 0;
                    self.pid = 0;
                    self.trail = 0;
                    self.last_sym = 0;
                }
            }
            self.cur = lvl;
            self.run = 1;
        } else {
            self.run += 1;
        }
        // ---- the response
        let mut out = 0u8;
        if self.wait >= 0 {
            if self.wait == 0 {
                self.wait = -1;
                if self.resp_kind == 1 && f != 7 {
                    self.ping_left = if f == 5 { 12 } else { 16 };
                } else if self.resp_kind == 2 {
                    let (sync, pid, eop) = match f {
                        1 => (24, 0xD2, 8),
                        2 => (32, 0x52, 8),
                        3 => (32, 0xD2, 7),
                        _ => (32, 0xD2, 8),
                    };
                    self.tx = ack_syms(sync, pid, eop);
                    self.tx_i = 0;
                    self.tx_ticks = 0;
                }
            } else {
                self.wait -= 1;
            }
        }
        if self.ping_left > 0 {
            out = 2;
            self.ping_left -= 1;
            if self.ping_left == 0 {
                self.se0_left = if f == 8 { 12 } else { 4 };
            }
        } else if self.tx_i < self.tx.len() {
            out = if self.tx[self.tx_i] { 2 } else { 1 };
            self.tx_ticks += 1;
            if self.tx_ticks == 2 {
                self.tx_ticks = 0;
                self.tx_i += 1;
                if self.tx_i == self.tx.len() {
                    self.se0_left = if f == 8 { 12 } else { 4 };
                }
            }
        } else if self.se0_left > 0 {
            out = 3;
            self.se0_left -= 1;
        }
        let _ = self.act;
        self.out = out;
        u32::from(out)
    }
}

pub struct HswBench {
    hf: u64,
    n: u64,
    len: u64,
    a: Vec<u32>,
    marks: Vec<(u64, MK)>,
    eff: Vec<u32>,
    present_until: Option<u64>,
    done_at: Option<u64>,
    expect_acks: u32,
    /// packets, micro-SOFs, analog pings, ACKs, declarations seen by the checker
    stats: [u32; 5],
}

#[derive(Clone, Copy, Debug)]
enum MK {
    Tx(bool),
    Device(bool),
    Declared,
    Strobe,
}

/// Put `syms` on the wire from tick `t` (two ticks per UI), then the eSE0 drive of `se0` ticks; returns the end tick.
fn put(a: &mut [u32], t: usize, syms: &[Sym], se0: usize) -> usize {
    let mut x = t;
    for s in syms {
        let l = if *s == Sym::J { 1 } else { 2 };
        a[x] = (a[x] & !3) | l;
        a[x + 1] = (a[x + 1] & !3) | l;
        x += 2;
    }
    for k in 0..se0 {
        a[x + k] = (a[x + k] & !3) | 3;
    }
    x + se0
}

impl HswBench {
    pub fn new(args: &dyn Args) -> HswBench {
        let hf = args.num("HFAULT").unwrap_or(0);
        let len = 4_200usize;
        let mut a = vec![0u32; len + 16];
        let mut marks: Vec<(u64, MK)> = Vec::new();
        // the HS entry: the EOReset strobe on eD+ (1 us, or 0.4 us)
        let strobe = if hf == 1 { 384 } else { 960 };
        marks.push((100, MK::Strobe));
        for k in 0..strobe {
            a[100 + k] |= 4;
        }
        let mut t = 100 + strobe + 200;
        let sof = |n: u16| Packet::Sof { frame: n }.to_bytes();
        // a micro-SOF and its ping
        for n in 0..2u16 {
            marks.push((t as u64, MK::Tx(true)));
            let eop = if hf == 2 && n == 0 { 40 } else { 8 };
            t = put(&mut a, t, &encode(&sof(100 + n), 32, eop), 4);
            t += 160;
        }
        // an OUT token and its DATA0: the device answers the data packet with an ACK
        marks.push((t as u64, MK::Tx(true)));
        t = put(&mut a, t, &encode(&Packet::token(Pid::Out, 5, 1).to_bytes(), 32, 8), 4);
        t += 40;
        marks.push((t as u64, MK::Tx(true)));
        t = put(&mut a, t, &encode(&Packet::data(Pid::Data0, &[0x11, 0x22, 0x33, 0x44]).to_bytes(), 32, 8), 4);
        t += 260;
        // another micro-SOF with its ping, then the device disconnects silently
        marks.push((t as u64, MK::Tx(true)));
        t = put(&mut a, t, &encode(&sof(102), 32, 8), 4);
        t += 160;
        marks.push((t as u64, MK::Device(false)));
        let gone = t as u64;
        marks.push((t as u64, MK::Tx(true)));
        t = put(&mut a, t, &encode(&sof(103), 32, 8), 4);
        t += 100;
        if hf != 3 {
            marks.push((t as u64, MK::Declared));
        }
        t += 40;
        marks.push((t as u64, MK::Tx(true)));
        t = put(&mut a, t, &encode(&sof(104), 32, 8), 4);
        t += 100;
        marks.push((t as u64, MK::Declared));
        t += 100;
        let _ = t;
        HswBench { hf, n: 0, len: len as u64, a, marks, eff: vec![0; len + 16], present_until: Some(gone), done_at: None, expect_acks: 1, stats: [0; 5] }
    }
}

impl TickBench for HswBench {
    fn tick(&mut self, _now: Ps, b: u32) -> u32 {
        let n = self.n;
        self.n += 1;
        if n >= 2 {
            self.eff[(n - 1) as usize] = b;
        }
        if n + 4 >= self.len && self.done_at.is_none() {
            self.done_at = Some(n);
        }
        self.a.get(n as usize).copied().unwrap_or(0)
    }
    fn done(&self) -> bool {
        self.done_at.is_some()
    }
    fn finish(&mut self) -> Vec<Viol> {
        let nn = self.len as usize;
        let mut c = HswChecker::new();
        let mut ev: Vec<(Ps, u8, HsEv)> = Vec::new();
        let mut last = HsLvl::Idle;
        let mut last_se = (false, false);
        let mut dev_burst = false;
        for m in 0..nn {
            let t = tth(m as u64);
            let host = (self.a[m] & 3) as u8;
            let dut = if self.present_until.is_some_and(|g| m as u64 >= g) { 0 } else { (self.eff[m] & 3) as u8 };
            let l = if host != 0 { host } else { dut };
            let lvl = match l {
                1 => HsLvl::J,
                2 => HsLvl::K,
                3 => HsLvl::Se0Drv,
                _ => HsLvl::Idle,
            };
            if lvl != last || m == 0 {
                // a device burst starts when the device drives J / K out of idle
                if host == 0 && (dut == 1 || dut == 2) && !dev_burst {
                    ev.push((t, 0, HsEv::Tx { t, host: false }));
                    dev_burst = true;
                }
                if dut == 0 || dut == 3 {
                    dev_burst = false;
                }
                ev.push((t, 1, HsEv::Pin { t, lvl }));
                last = lvl;
            }
            let se = (self.a[m] & 4 != 0, false);
            if se != last_se {
                ev.push((t, 1, HsEv::SePin { t, dp: se.0, dm: se.1 }));
                last_se = se;
            }
        }
        for (k, mk) in &self.marks {
            let t = tth(*k);
            let e = match mk {
                MK::Tx(h) => HsEv::Tx { t, host: *h },
                MK::Device(p) => HsEv::Device { t, present: *p },
                MK::Declared => HsEv::Declared { t },
                MK::Strobe => HsEv::Strobe { t },
            };
            ev.push((t, 0, e));
        }
        ev.sort_by_key(|x| (x.0, x.1));
        for (_, _, e) in &ev {
            c.ev(e);
        }
        c.finish(tth(self.len));
        let acks = c.parsed.iter().filter(|p| matches!(p, Packet::Handshake(Pid::Ack))).count() as u32;
        self.stats = [c.packets, c.sofs, c.pings, acks, c.declares];
        let _ = self.hf;
        let mut out: Vec<Viol> = c.violations().iter().map(viol).collect();
        out.extend(c.eusb().violations().iter().map(viol));
        self.done_at = self.done_at.or(Some(0));
        out
    }
    fn outcome(&self) -> Result<String, String> {
        let s = self.stats;
        if s[3] != self.expect_acks {
            return Err(format!("{} ACK packets decoded, {} expected", s[3], self.expect_acks));
        }
        Ok(format!("mode=eusb2hsw scen=1 packets={} sofs={} pings={} acks={} declares={}", s[0], s[1], s[2], s[3], s[4]))
    }
}
