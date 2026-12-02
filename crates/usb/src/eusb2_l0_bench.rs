// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The tick bench of the eUSB2 LS / FS L0 rules (mode 10, tick = a twelfth of a FS UI: 6944.44 ps) and the Rust twin [`L0Dev`] of
//! `rtl/usb2x_ref/eusb2_l0.sv`: three independent blocks on one word pair:
//!
//! * block A, the digital ping of an eUSPn (host pins `a[1:0]` = eD+ / eD-, the ping on eD- is `b[0]`),
//! * block B, the repeater mapping of D+ / D- (`a[3:2]`) to eD+ / eD- (`b[1]`, `b[2]`) with the crossover SE0 glitches and the EOP of 1 - 2 UI
//!   and the active eSE0 drive after it (`b[3]`),
//! * block C, the glitch filtering receiver (`a[5:4]` = eD+ / eD-) that declares EOP (`b[4]`) and reports data bits (`b[5]`).
//!
//! Plusargs of mode 10: `+L0_SCEN=n` (1 pings, 2 a silent disconnect, 3 the ping at the end of a Resume, 4 the repeater mapping, 5 the receiver),
//! `+SEED=n`, `+HFAULT=1` (the host does not declare the missing ping).

use crate::Ps;
use crate::bench::{Args, TickBench, Viol, viol};
use crate::eusb2::{EuEv, EuCfg, EusbChecker};
use crate::eusb2_l0::*;
use crate::rev::Rev;

pub const L0_TICK_PS: Ps = 6944;

/// The time of tick `n`: n * 62500 / 9 ps (a twelfth of the FS UI).
pub fn tt(n: u64) -> Ps {
    n * 62_500 / 9
}

/// The twin of the RTL: one clock edge per call (`a` the input word, the return value the output word registered by the edge).
pub struct L0Dev {
    pub fault: u8,
    // block A
    pe_prev: bool,
    a_st: u8,
    ping: bool,
    end_cnt: i32,
    st_cnt: i32,
    // block B
    se0_cnt: u32,
    se0_prev: bool,
    ep: bool,
    in_eop: bool,
    eop_age: u32,
    drv: u32,
    // block C
    rp_prev: bool,
    rm_prev: bool,
    rx_cnt: u32,
    in_rx_eop: bool,
    pend: bool,
    o_eop: bool,
    o_bit: bool,
}

impl L0Dev {
    pub fn new(fault: u8) -> L0Dev {
        L0Dev { fault, pe_prev: false, a_st: 0, ping: false, end_cnt: -1, st_cnt: -1, se0_cnt: 0, se0_prev: false, ep: false, in_eop: false, eop_age: 0, drv: 0, rp_prev: false, rm_prev: false, rx_cnt: 0, in_rx_eop: false, pend: false, o_eop: false, o_bit: false }
    }

    pub fn tick(&mut self, a: u32) -> u32 {
        let f = self.fault;
        let (hp, _hm) = (a & 1 != 0, a & 2 != 0);
        let (dp, dm) = (a & 4 != 0, a & 8 != 0);
        let (rp, rm) = (a & 0x10 != 0, a & 0x20 != 0);
        // ---- block A: the ping of eUSPn
        let rise = hp && !self.pe_prev;
        let fall = !hp && self.pe_prev;
        self.pe_prev = hp;
        if rise {
            if self.a_st == 2 {
                self.a_st = 3;
                if f != 5 {
                    // the second rising edge: the ping ends after 3 more ticks (fault 4: 25 ticks later; fault 3 ended it already)
                    self.end_cnt = match f {
                        4 => 25,
                        3 => -1,
                        _ => 3,
                    };
                }
            } else {
                self.a_st = 1;
                if f == 2 {
                    self.ping = true; // fault 2: it starts with the first rising edge, before the first falling edge
                }
            }
        }
        if fall {
            if self.a_st == 1 {
                self.a_st = 2;
                if f != 5 && f != 2 {
                    if f == 1 {
                        self.st_cnt = 3; // fault 1: three ticks late
                    } else {
                        self.ping = true;
                        if f == 3 {
                            self.end_cnt = 3; // fault 3: it ends three ticks later, before the second rising edge
                        }
                    }
                }
            } else if self.a_st == 3 {
                self.a_st = 0;
            }
        }
        if self.st_cnt >= 0 {
            if self.st_cnt == 0 {
                self.ping = true;
                self.st_cnt = -1;
            } else {
                self.st_cnt -= 1;
            }
        }
        if self.end_cnt >= 0 {
            if self.end_cnt == 0 {
                self.ping = false;
                self.end_cnt = -1;
            } else {
                self.end_cnt -= 1;
            }
        }
        // ---- block B: the repeater mapping
        let se0 = !dp && !dm;
        if se0 {
            self.se0_cnt = if self.se0_prev { self.se0_cnt + 1 } else { 1 };
        } else {
            self.se0_cnt = 0;
        }
        let o_ep;
        if se0 && !self.se0_prev {
            self.ep = true;
            self.in_eop = false;
            self.eop_age = 0;
        }
        if self.ep {
            self.eop_age += 1;
            if se0 && self.se0_cnt >= 3 {
                self.in_eop = true;
            }
            let min = if f == 6 { 6 } else { 12 };
            let max = if f == 7 { 36 } else { 24 };
            let release = if f == 7 && self.in_eop {
                self.eop_age > 36
            } else if self.in_eop {
                (!se0 && self.eop_age > min) || self.eop_age > max
            } else {
                !se0
            };
            if release {
                self.ep = false;
                self.drv = 4;
                self.in_eop = false;
            }
            // a pulse that is an EOP is held for its minimum even if the SE0 ended earlier
            if f == 6 && self.in_eop && self.eop_age >= 6 {
                self.ep = false;
                self.drv = 4;
                self.in_eop = false;
            }
        }
        o_ep = self.ep;
        let em = !dp && dm;
        let mut drv_out = false;
        if !self.ep && self.drv > 0 {
            drv_out = true;
            self.drv -= 1;
        }
        self.se0_prev = se0;
        // ---- block C: the receiver
        let mut o_eop = false;
        let mut o_bit = false;
        let toggle = rm != self.rm_prev;
        if rp {
            self.rx_cnt += 1;
            let thr = if f == 8 { 1 } else if f == 9 { 40 } else { 3 };
            if self.rx_cnt == thr {
                o_eop = true;
                self.in_rx_eop = true;
                if f != 10 {
                    self.pend = false;
                }
            }
            if toggle {
                if self.in_rx_eop && f != 10 {
                    // ignored
                } else if f == 10 && self.in_rx_eop {
                    o_bit = true;
                } else {
                    self.pend = true;
                }
            }
        } else {
            if self.rp_prev && self.pend && !self.in_rx_eop {
                o_bit = true;
            }
            self.pend = false;
            self.rx_cnt = 0;
            self.in_rx_eop = false;
            if toggle && !self.rp_prev {
                o_bit = true;
            }
        }
        self.rp_prev = rp;
        self.rm_prev = rm;
        self.o_eop = o_eop;
        self.o_bit = o_bit;
        u32::from(self.ping) | (u32::from(o_ep) << 1) | (u32::from(em) << 2) | (u32::from(drv_out) << 3) | (u32::from(o_eop) << 4) | (u32::from(o_bit) << 5)
    }
}

/// The per-tick waveform of a scenario: what the bench drives.
struct Wave {
    /// the word `a` per tick
    a: Vec<u32>,
    /// the host / device pins the checker sees besides the DUT's (scenarios 1 - 3)
    host: Vec<(bool, bool)>,
    dev: Vec<(bool, bool)>,
    /// markers: (tick, event)
    marks: Vec<(u64, MarkKind)>,
    present_from: Vec<bool>,
}

#[derive(Clone, Copy, Debug)]
enum MarkKind {
    Tx(bool),
    Device(bool),
    Declared,
}

impl Wave {
    fn new(n: usize) -> Wave {
        Wave { a: vec![0; n], host: vec![(false, false); n], dev: vec![(false, false); n], marks: Vec::new(), present_from: vec![true; n] }
    }
    fn fill(&mut self, from: usize, to: usize, host: (bool, bool)) {
        for t in from..to.min(self.a.len()) {
            self.host[t] = host;
            self.a[t] = (self.a[t] & !3) | u32::from(host.0) | (u32::from(host.1) << 1);
        }
    }
    fn fill_dev(&mut self, from: usize, to: usize, p: (bool, bool)) {
        for t in from..to.min(self.dev.len()) {
            self.dev[t] = p;
        }
    }
    /// A data pattern on eD- (the data line) of `uis` unit intervals of 12 ticks from `t`: K J K J ... (host).
    fn data_host(&mut self, t: usize, uis: usize) -> usize {
        for k in 0..uis {
            self.fill(t + 12 * k, t + 12 * k + 12, (false, k % 2 == 0));
        }
        t + 12 * uis
    }
    /// The three-phase EOP on the EOP line with phases of `ph` ticks (the data line low); returns the time after it.
    fn eop_host(&mut self, t: usize, ph: usize) -> usize {
        self.fill(t, t + ph, (true, false));
        self.fill(t + ph, t + 2 * ph, (false, false));
        self.fill(t + 2 * ph, t + 3 * ph, (true, false));
        self.fill(t + 3 * ph, t + 3 * ph + 1, (false, false));
        t + 3 * ph
    }
    fn data_dev(&mut self, t: usize, uis: usize) -> usize {
        for k in 0..uis {
            self.fill_dev(t + 12 * k, t + 12 * k + 12, (false, k % 2 == 0));
        }
        t + 12 * uis
    }
    fn eop_dev(&mut self, t: usize) -> usize {
        self.fill_dev(t, t + 12, (true, false));
        self.fill_dev(t + 12, t + 24, (false, false));
        self.fill_dev(t + 24, t + 36, (true, false));
        self.fill_dev(t + 36, t + 37, (false, false));
        t + 36
    }
}

pub struct L0Bench {
    scen: u8,
    hf: u64,
    n: u64,
    len: u64,
    wave: Wave,
    eff: Vec<u32>,
    done_at: Option<u64>,
    expect_bits: u32,
    got_bits: u32,
    rep_eops: u32,
}

fn scen1(w: &mut Wave) {
    let mut t = 40;
    for k in 0..4 {
        w.marks.push((t as u64, MarkKind::Tx(true)));
        t = w.data_host(t, 16 + 2 * k);
        t = w.eop_host(t, 12);
        t += 70;
        // a packet from the device: no ping owed after it
        w.marks.push((t as u64, MarkKind::Tx(false)));
        t = w.data_dev(t, 14);
        t = w.eop_dev(t);
        t += 70;
    }
}

fn scen2(w: &mut Wave, hf: u64) {
    let mut t = 40;
    for _ in 0..2 {
        w.marks.push((t as u64, MarkKind::Tx(true)));
        t = w.data_host(t, 16);
        t = w.eop_host(t, 12);
        t += 70;
    }
    // the device disconnects silently: its ping stays away
    w.marks.push((t as u64, MarkKind::Device(false)));
    for k in t..w.present_from.len() {
        w.present_from[k] = false;
    }
    w.marks.push((t as u64, MarkKind::Tx(true)));
    t = w.data_host(t, 16);
    t = w.eop_host(t, 12);
    t += 60;
    if hf != 1 {
        w.marks.push((t as u64, MarkKind::Declared));
    }
    t += 20;
    w.marks.push((t as u64, MarkKind::Tx(true)));
    t = w.data_host(t, 12);
    t = w.eop_host(t, 12);
    t += 40;
    w.marks.push((t as u64, MarkKind::Declared));
}

fn scen3(w: &mut Wave) {
    let mut t = 40;
    for _ in 0..2 {
        // Resume K (eD- high) for 40 UI, then the EOResume: an EOP with LS timing (three phases of 96 ticks)
        w.marks.push((t as u64, MarkKind::Tx(true)));
        w.fill(t, t + 480, (false, true));
        t += 480;
        t = w.eop_host(t, 96);
        t += 200;
    }
}

/// Scenario 4: D+ / D- of a FS packet with crossover SE0 slivers of `g` ticks at the transitions, then EOPs of `eop` ticks.
fn scen4(w: &mut Wave, seed: u64) {
    let mut t = 40;
    let gl = [1usize, 2, 1, 2, 2, 1];
    for (p, g) in gl.iter().enumerate() {
        for k in 0..18 {
            // K = (D+ 0, D- 1), J = (D+ 1, D- 0); an SE0 sliver of g ticks opens each interval
            let (dp, dm) = if k % 2 == 0 { (false, true) } else { (true, false) };
            for x in 0..12 {
                let sliver = x < *g && k > 0;
                let d = if sliver { (false, false) } else { (dp, dm) };
                w.a[t + 12 * k + x] = (w.a[t + 12 * k + x] & !0xC) | (u32::from(d.0) << 2) | (u32::from(d.1) << 3);
            }
        }
        t += 12 * 18;
        // the EOP: SE0 of 2 UI (or 1.5 UI, 3 ticks short) then J
        let se0 = if (p as u64 + seed) % 2 == 0 { 24 } else { 18 };
        for x in 0..se0 {
            w.a[t + x] &= !0xC;
        }
        for x in se0..se0 + 24 {
            w.a[t + x] = (w.a[t + x] & !0xC) | 4;
        }
        t += se0 + 24 + 30;
    }
    // idle: J
    for x in t..t + 20 {
        w.a[x] = (w.a[x] & !0xC) | 4;
    }
}

/// Scenario 5: the receiver: data on eD- with crossover glitches on eD+ (1 and 2 ticks) and EOPs of 12 and 24 ticks with eD- toggling inside.
/// Returns the number of data bits (toggles outside the EOPs) the receiver must report.
fn scen5(w: &mut Wave) -> u32 {
    let mut t = 40;
    let mut bits = 0;
    let mut dm = false;
    let set = |w: &mut Wave, at: usize, ep: bool, em: bool| {
        w.a[at] = (w.a[at] & !0x30) | (u32::from(ep) << 4) | (u32::from(em) << 5);
    };
    for p in 0..5usize {
        // data toggles every 12 ticks; every other transition carries a glitch pulse of 1 or 2 ticks on eD+
        for k in 0..16usize {
            let at = t + 12 * k;
            dm = !dm;
            bits += 1;
            let g = if k % 3 == 1 { 1 + (k + p) % 2 } else { 0 };
            for x in 0..12 {
                set(w, at + x, x < g, dm);
            }
        }
        t += 12 * 16;
        // the EOP: eD+ high 12 (or 24) ticks, eD- toggling inside
        let len = if p % 2 == 0 { 12 } else { 24 };
        for x in 0..len {
            let tog = x == 3 || x == 7;
            if tog {
                dm = !dm;
            }
            set(w, t + x, true, dm);
        }
        t += len;
        for x in 0..40 {
            set(w, t + x, false, dm);
        }
        t += 40;
    }
    bits
}

impl L0Bench {
    pub fn new(a: &dyn Args) -> L0Bench {
        let hf = a.num("HFAULT").unwrap_or(0);
        let seeded = a.num("SEED").is_some();
        let mut rng = periph::Rng::new(a.num("SEED").unwrap_or(1));
        let scen = a.num("L0_SCEN").unwrap_or(if seeded { 1 + rng.next_u64() % 5 } else { 1 }) as u8;
        let len = 4_000usize;
        let mut w = Wave::new(len);
        let mut expect_bits = 0;
        match scen {
            1 => scen1(&mut w),
            2 => scen2(&mut w, hf),
            3 => scen3(&mut w),
            4 => scen4(&mut w, rng.next_u64() % 2),
            _ => expect_bits = scen5(&mut w),
        }
        L0Bench { scen, hf, n: 0, len: len as u64, wave: w, eff: vec![0; len + 8], done_at: None, expect_bits, got_bits: 0, rep_eops: 0 }
    }
}

impl TickBench for L0Bench {
    fn tick(&mut self, _now: Ps, b: u32) -> u32 {
        let n = self.n;
        self.n += 1;
        if n >= 2 {
            self.eff[(n - 1) as usize] = b;
        }
        if n + 4 >= self.len && self.done_at.is_none() {
            self.done_at = Some(n);
        }
        self.wave.a.get(n as usize).copied().unwrap_or(0)
    }
    fn done(&self) -> bool {
        self.done_at.is_some()
    }
    fn finish(&mut self) -> Vec<Viol> {
        let nn = self.len as usize;
        let eff = |m: usize| self.eff.get(m).copied().unwrap_or(0);
        let mut ev: Vec<(Ps, u8, L0Ev)> = Vec::new();
        let mut eu = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
        let mut c = match self.scen {
            1..=3 => L0Checker::new(L0Cfg::fs_native()),
            _ => L0Checker::new(L0Cfg { ls: false, native: false, judge_pulses: true, receiver: self.scen == 5 }),
        };
        let mut pin = (false, false);
        let mut prev_drv = false;
        let mut got_bits = 0;
        let mut rep_eops = 0;
        for m in 0..nn {
            let t = tt(m as u64);
            let (dp, dm) = match self.scen {
                1..=3 => {
                    let ping = eff(m) & 1 != 0 && self.wave.present_from[m];
                    (self.wave.host[m].0 || self.wave.dev[m].0, self.wave.host[m].1 || self.wave.dev[m].1 || ping)
                }
                4 => (eff(m) & 2 != 0, eff(m) & 4 != 0),
                _ => (self.wave.a[m] & 0x10 != 0, self.wave.a[m] & 0x20 != 0),
            };
            if (dp, dm) != pin || m == 0 {
                ev.push((t, 1, L0Ev::Pin { t, dp, dm }));
                pin = (dp, dm);
            }
            if self.scen == 4 {
                let d = eff(m) & 8 != 0;
                if d != prev_drv {
                    eu.ev(&EuEv::Se0Drive { t, on: d, hs: false });
                    prev_drv = d;
                }
            }
            if self.scen == 5 {
                if eff(m) & 0x10 != 0 {
                    ev.push((t, 2, L0Ev::EopDeclared { t }));
                }
                if eff(m) & 0x20 != 0 {
                    ev.push((t, 2, L0Ev::RxBit { t }));
                    got_bits += 1;
                }
            }
        }
        if self.scen == 4 {
            // count the EOPs the repeater produced
            let mut up = false;
            for m in 0..nn {
                let e = eff(m) & 2 != 0;
                if e && !up {
                    rep_eops += 1;
                }
                up = e;
            }
        }
        for (k, mk) in &self.wave.marks {
            let t = tt(*k);
            let e = match mk {
                MarkKind::Tx(h) => L0Ev::Tx { t, host: *h },
                MarkKind::Device(p) => L0Ev::Device { t, present: *p },
                MarkKind::Declared => L0Ev::Declared { t },
            };
            ev.push((t, 0, e));
        }
        ev.sort_by_key(|x| (x.0, x.1));
        for (_, _, e) in &ev {
            c.ev(e);
        }
        c.finish(tt(self.len));
        eu.finish(tt(self.len));
        self.got_bits = got_bits;
        self.rep_eops = rep_eops;
        let mut out: Vec<Viol> = c.violations().iter().map(viol).collect();
        out.extend(eu.violations().iter().map(viol));
        let _ = self.hf;
        out
    }
    fn outcome(&self) -> Result<String, String> {
        if self.scen == 5 && self.got_bits != self.expect_bits {
            return Err(format!("the receiver reported {} data bits, {} expected", self.got_bits, self.expect_bits));
        }
        Ok(format!("mode=eusb2l0 scen={} bits={} repeater_eops={}", self.scen, self.got_bits, self.rep_eops))
    }
}
