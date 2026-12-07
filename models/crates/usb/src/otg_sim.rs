// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The OTG B-device controller (SRP, HNP, ADP probing) as a tick model: the Rust twin of `rtl/usb2x_ref/otg_b.sv`. One tick is 100 us.
//! Interface "defined here": the bench plays the A-device and the bus; the controller sees VBUS (session valid), SE0, the A-device's
//! D+ pull-up, the bus idle state, the application's requests and the ADP measurement, and drives its D+ pull-up, an ADP probe pulse,
//! the SRP / HNP failure pulses, the bus reset it asserts as a host, and a data-line sample pulse.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OtgIn {
    pub vbus: bool,
    pub se0: bool,
    pub dp_high: bool,
    pub idle: bool,
    pub hnp_en: bool,
    pub req_srp: bool,
    pub req_host: bool,
    /// the B-device must not connect (a dead device behind the connector)
    pub no_connect: bool,
    /// ADP measurement (nF) of the probe the controller made in the previous tick
    pub cap_nf: u32,
}

impl OtgIn {
    pub fn to_word(&self) -> u32 {
        u32::from(self.vbus) | (u32::from(self.se0) << 1) | (u32::from(self.dp_high) << 2) | (u32::from(self.idle) << 3) | (u32::from(self.hnp_en) << 4) | (u32::from(self.req_srp) << 5) | (u32::from(self.req_host) << 6) | (u32::from(self.no_connect) << 7) | (self.cap_nf.min(0xFFFF) << 16)
    }
    pub fn from_word(w: u32) -> OtgIn {
        OtgIn { vbus: w & 1 != 0, se0: w & 2 != 0, dp_high: w & 4 != 0, idle: w & 8 != 0, hnp_en: w & 0x10 != 0, req_srp: w & 0x20 != 0, req_host: w & 0x40 != 0, no_connect: w & 0x80 != 0, cap_nf: w >> 16 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OtgOut {
    pub bpull: bool,
    pub probe: bool,
    pub srp_fail: bool,
    pub breset: bool,
    pub sample: bool,
    pub hnp_fail: bool,
    pub connected: bool,
}

impl OtgOut {
    pub fn to_word(&self) -> u32 {
        u32::from(self.bpull) | (u32::from(self.probe) << 1) | (u32::from(self.srp_fail) << 2) | (u32::from(self.breset) << 3) | (u32::from(self.sample) << 4) | (u32::from(self.hnp_fail) << 5) | (u32::from(self.connected) << 6)
    }
    pub fn from_word(w: u32) -> OtgOut {
        OtgOut { bpull: w & 1 != 0, probe: w & 2 != 0, srp_fail: w & 4 != 0, breset: w & 8 != 0, sample: w & 0x10 != 0, hnp_fail: w & 0x20 != 0, connected: w & 0x40 != 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Idle,
    Pulse,
    SrpWait,
    Svld,
    Periph,
    HnpOff,
    RstWait,
    Rst,
    Host,
    Back,
}

/// 1 s in ticks.
pub const SEC_T: u64 = 10_000;

/// Faults: 1 SRP without the initial conditions (OTG-1), 2 SRP pulse of 12 ms (OTG-2), 3 SRP declared failed after 4.5 s (OTG-3),
/// 4 connect 1.2 s after VBUS valid (OTG-4), 5 HNP request after 2 ms of idle (OTG-8), 6 HNP request after 200 ms (OTG-8), 7 data line
/// sampled at once (OTG-11), 8 bus reset 200 ms after the A-device's pull-up (OTG-12), 9 HNP declared failed after 100 ms (OTG-14),
/// 10 ADP probes every 1.7 s (OTG-15), 11 SRP on an ADP change of 150 nF (OTG-16), 12 no SRP on an ADP change (OTG-16).
#[derive(Clone, Debug)]
pub struct OtgDevice {
    pub fault: u8,
    st: St,
    cnt: u64,
    ssend: u64,
    se0: u64,
    adp_cnt: u64,
    caps: Vec<u32>,
    probe_pending: bool,
    adp_req: bool,
    hnp_idle: u64,
    dp_cnt: u64,
}

impl OtgDevice {
    pub fn new(fault: u8) -> OtgDevice {
        OtgDevice { fault, st: St::Idle, cnt: 0, ssend: 0, se0: 0, adp_cnt: 0, caps: Vec::new(), probe_pending: false, adp_req: false, hnp_idle: 0, dp_cnt: 0 }
    }

    pub fn tick(&mut self, i: &OtgIn) -> OtgOut {
        let f = self.fault;
        let mut o = OtgOut { connected: matches!(self.st, St::Periph | St::HnpOff | St::RstWait | St::Rst | St::Host | St::Back), ..OtgOut::default() };
        // Moore outputs
        o.bpull = matches!(self.st, St::Pulse | St::Periph | St::Back);
        o.breset = self.st == St::Rst;
        if self.st == St::Back && self.cnt < 5 {
            o.bpull = false;
        }
        self.ssend = if i.vbus { 0 } else { self.ssend + 1 };
        self.se0 = if i.se0 { self.se0 + 1 } else { 0 };
        match self.st {
            St::Idle => {
                if i.vbus {
                    self.st = St::Svld;
                    self.cnt = 0;
                } else {
                    // ADP probing while no session: every 2.0 s (1.7 s with the fault)
                    self.adp_cnt += 1;
                    if self.probe_pending {
                        self.probe_pending = false;
                        self.caps.push(i.cap_nf);
                        let n = self.caps.len();
                        if n >= 3 {
                            let d = self.caps[n - 1].abs_diff(self.caps[n - 3]);
                            let thr = if f == 11 { 100 } else { 500 };
                            if d > thr && f != 12 {
                                self.adp_req = true;
                            }
                        }
                    }
                    if self.adp_cnt >= if f == 10 { 17_000 } else { 20_000 } {
                        self.adp_cnt = 0;
                        o.probe = true;
                        self.probe_pending = true;
                    }
                    let cond = f == 1 || (self.ssend >= 15_500 && self.se0 >= 10_500);
                    if (i.req_srp || self.adp_req) && cond {
                        self.st = St::Pulse;
                        self.cnt = 0;
                        self.adp_req = false;
                    }
                }
            }
            St::Pulse => {
                self.cnt += 1;
                if self.cnt >= if f == 2 { 120 } else { 70 } {
                    self.st = St::SrpWait;
                    self.cnt = 0;
                }
            }
            St::SrpWait => {
                self.cnt += 1;
                if i.vbus {
                    self.st = St::Svld;
                    self.cnt = 0;
                } else if self.cnt >= if f == 3 { 45_000 } else { 55_000 } {
                    o.srp_fail = true;
                    self.st = St::Idle;
                    self.cnt = 0;
                }
            }
            St::Svld => {
                self.cnt += 1;
                if !i.vbus {
                    self.st = St::Idle;
                } else if !i.no_connect && self.cnt >= if f == 4 { 12_000 } else { 50 } {
                    self.st = St::Periph;
                    self.cnt = 0;
                }
            }
            St::Periph => {
                if !i.vbus {
                    self.st = St::Idle;
                } else {
                    self.hnp_idle = if i.hnp_en && i.idle && i.req_host { self.hnp_idle + 1 } else { 0 };
                    let at = match f {
                        5 => 20,
                        6 => 2_000,
                        _ => 100,
                    };
                    if self.hnp_idle >= at {
                        self.st = St::HnpOff;
                        self.cnt = 0;
                        self.dp_cnt = 0;
                        self.hnp_idle = 0;
                    }
                }
            }
            St::HnpOff => {
                if self.cnt == if f == 7 { 0 } else { 1 } {
                    o.sample = true;
                }
                self.cnt += 1;
                if i.dp_high && self.cnt >= 2 {
                    self.dp_cnt += 1;
                    if self.dp_cnt >= 1 {
                        self.st = St::RstWait;
                        self.cnt = 0;
                    }
                } else if !i.dp_high && self.cnt >= if f == 9 { 1_000 } else { 1_600 } {
                    o.hnp_fail = true;
                    self.st = St::Periph;
                    self.cnt = 0;
                }
            }
            St::RstWait => {
                self.cnt += 1;
                if self.cnt >= if f == 8 { 2_000 } else { 100 } {
                    self.st = St::Rst;
                    self.cnt = 0;
                }
            }
            St::Rst => {
                self.cnt += 1;
                if self.cnt >= 200 {
                    self.st = St::Host;
                    self.cnt = 0;
                }
            }
            St::Host => {
                self.cnt += 1;
                if self.cnt >= 500 {
                    self.st = St::Back;
                    self.cnt = 0;
                }
            }
            St::Back => {
                self.cnt += 1;
                if !i.dp_high && self.cnt >= 5 {
                    self.st = St::Periph;
                    self.cnt = 0;
                }
            }
        }
        o
    }
}
