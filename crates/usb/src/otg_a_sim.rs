// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Rust twin of `rtl/usb2x_ref/otg_a.sv`: an OTG A-device (USB 2.0 and USB 3.0 state diagrams of the OTG and EH 3.0 supplement) with its
//! timers, the B-connect debouncer and the Role Swap Protocol actions, one clock edge per [`ADevice::tick`] (tick = 1 us).
//!
//! The input bits ([`crate::otg_a::i`]) are written one per tick through the word `a` (bit 7 write enable, bit 6 value, bits 5:0 index):
//! a write at the edge n changes the register seen by the transition at the edge n + 1. The output word is [`crate::otg_a::Dut`].
//!
//! Faults (the RTL's `fault` has the same numbers; each is caught by exactly one rule):
//!  1 a_suspend with a_bus_req goes to a_wait_bcon (OTG-20), 2 a3_ds_host ignores a3_port_cfg_error (OTG-21), 3 a3_us_rsp with a warm reset
//!  and NTF_HOST_REL goes to a3_us_disconnected (OTG-22), 4 a_bus_drop does not end the SuperSpeed state (OTG-23), 5 conn_stat in
//!  a3_ds_training (OTG-24), 6 a_wait_vrise_tmr of 90 ms (OTG-25), 7 short debounce of 2 us (OTG-26), 8 long debounce of 99 ms (OTG-26),
//!  9 SET_FEATURE (NTF_HOST_REL) 2.1 s after the notification (OTG-27), 10 SET_FEATURE enabling RSP 2.1 s after the configuration (OTG-27),
//!  11 CONFIRM 120 ms after the SET_FEATURE (OTG-27), 12 warm reset 120 ms after the CONFIRM (OTG-27), 13 bus reset 31 s after the
//!  connect (OTG-27), 14 a_bidl_adis_tmr of 210 ms (OTG-25).

use crate::Ps;
use crate::otg_a::*;

/// The delays of the device's own actions (ticks).
const CFG_DELAY: u64 = 500_000;
const SF_DELAY: u64 = 5_000;
const CONF_DELAY: u64 = 5_000;
const REL_DELAY: u64 = 5_000;
const BRST_DELAY: u64 = 20_000;

pub struct ADevice {
    pub fault: u8,
    inr: u64,
    s2: S2,
    s3: S3,
    c2: u64,
    c3: u64,
    c_bcon: u64,
    act_prev: bool,
    c_rec: u64,
    b_conn: bool,
    db: u64,
    req: bool,
    rsp_en: bool,
    cfg_cnt: Option<u64>,
    released: bool,
    rel_cnt: u64,
    tm: u16,
    hnp_cap: bool,
    sf: Option<u64>,
    conf: Option<u64>,
    brst: Option<u64>,
    lock_long: bool,
    armed: bool,
    pu_late: bool,
    pu_prev: bool,
    cfg_prev: bool,
    init_prev: bool,
    rel_prev: bool,
    out: Dut,
}

fn bitw(a: u32) -> Option<(u32, bool)> {
    if a & 0x80 != 0 { Some((a & 0x3F, a & 0x40 != 0)) } else { None }
}

/// The word that writes input `n` = `v`.
pub fn write_word(n: u32, v: bool) -> u32 {
    0x80 | (u32::from(v) << 6) | n
}

impl ADevice {
    pub fn new(fault: u8) -> ADevice {
        let mut d = ADevice {
            fault,
            inr: 0,
            s2: S2::AIdle,
            s3: S3::None,
            c2: 0,
            c3: 0,
            c_bcon: 0,
            act_prev: false,
            c_rec: 0,
            b_conn: false,
            db: 0,
            req: false,
            rsp_en: false,
            cfg_cnt: None,
            released: false,
            rel_cnt: 0,
            tm: 0,
            hnp_cap: false,
            sf: None,
            conf: None,
            brst: None,
            lock_long: false,
            armed: false,
            pu_late: false,
            pu_prev: false,
            cfg_prev: false,
            init_prev: false,
            rel_prev: false,
            out: Dut { s2: S2::AIdle, s3: S3::None, dv: false, cs: false, ss: false, lc: false, ls: false, b_conn: false, req: false, rsp_en: false, tm: 0, ev_sf_rel: false, ev_ntf_conf: false, ev_wreset: false, ev_busreset: false },
        };
        d.out = d.pack(false, false, false, false);
        d
    }

    fn pack(&self, sf: bool, conf: bool, wr: bool, br: bool) -> Dut {
        let (dv, cs, ss, lc, ls) = outputs(self.s2, self.s3);
        let mut cs = cs.unwrap_or(false);
        if self.fault == 5 && self.s3 == S3::DsTraining {
            cs = true;
        }
        Dut { s2: self.s2, s3: self.s3, dv, cs, ss, lc, ls, b_conn: self.b_conn, req: self.req, rsp_en: self.rsp_en, tm: self.tm, ev_sf_rel: sf, ev_ntf_conf: conf, ev_wreset: wr, ev_busreset: br }
    }

    /// The output registered by the last edge.
    pub fn out(&self) -> Dut {
        self.out
    }

    /// The register file as the device holds it (what the next transition uses).
    pub fn inputs(&self) -> u64 {
        self.inr
    }

    fn timer_ticks(&self, flag: u16) -> u64 {
        let inp = self.inr;
        let poll = match (bit(inp, i::POLL_SUB1), bit(inp, i::POLL_SUB0)) {
            (false, false) => T_POLL_LFPS,
            (false, true) => T_POLL_ACTIVE,
            _ => T_POLL_IDLE,
        };
        let rec = match (bit(inp, i::REC_SUB1), bit(inp, i::REC_SUB0)) {
            (false, false) => T_REC_ACTIVE,
            (false, true) => T_REC_CONFIG,
            _ => T_REC_IDLE,
        };
        let ps: Ps = match flag {
            tm::POLL => poll,
            tm::RXDET => 150 * MS,
            tm::REC => rec,
            tm::CNF => 175 * MS,
            tm::ACK => 2_750 * MS,
            tm::WRST => 175 * MS,
            tm::VRISE => if self.fault == 6 { 90 * MS } else { T_A_VBUS_RISE },
            tm::VFALL => T_SSEND_LKG,
            tm::BCON => 1_200 * MS,
            tm::AIDL => 250 * MS,
            _ => if self.fault == 14 { 210 * MS } else { 170 * MS },
        };
        ticks(ps)
    }

    /// One clock edge: the transition uses the registers as they are, then the write of `a` is applied. Returns the output word registered by
    /// this edge.
    pub fn tick(&mut self, a: u32) -> u32 {
        let inp = self.inr;
        let f = |n: u32| bit(inp, n);
        let e = Eff { inp, b_conn: self.b_conn, req: self.req, rsp_en: self.rsp_en, tm: self.tm };
        let (mut n2, mut n3) = next(self.s2, self.s3, &e);
        if self.fault == 1 && self.s2 == S2::Suspend && n2 == S2::Host {
            n2 = S2::WaitBcon;
        }
        if self.fault == 2 && self.s3 == S3::DsHost && n3 == S3::DsError && f(i::A3_PORT_CFG_ERROR) {
            n3 = S3::DsHost;
        }
        if self.fault == 3 && self.s3 == S3::UsRsp && n3 == S3::UsSwapping {
            n3 = S3::UsDisconnected;
        }
        if self.fault == 4 && self.s3 != S3::None && self.s2 != S2::WaitVfall && n3 == S3::None && n2 == S2::WaitVfall {
            n3 = self.s3;
        }
        let (o2, o3) = (self.s2, self.s3);
        if n2 != o2 {
            self.c2 = 0;
            if n2 == S2::Suspend {
                self.hnp_cap = f(i::A_SET_B_HNP_EN);
            }
        } else {
            self.c2 += 1;
        }
        if n3 != o3 {
            self.c3 = 0;
            self.c_rec = 0;
        } else {
            self.c3 += 1;
        }
        let act = n3 != S3::None && n3 != S3::DsDisabled;
        if n2 != o2 || act != self.act_prev { self.c_bcon = 0 } else { self.c_bcon += 1 }
        self.act_prev = act;
        if f(i::LINK_RECOV) { self.c_rec += 1 } else { self.c_rec = 0 }
        self.s2 = n2;
        self.s3 = n3;
        // pulses of this edge
        let wr = n3 == S3::DsSwapping && o3 != S3::DsSwapping;
        let mut sf_p = false;
        let mut conf_p = false;
        let mut br_p = false;
        // RSP actions
        let cfg = f(i::CFG_SEL);
        if cfg && !self.cfg_prev {
            self.cfg_cnt = Some(0);
        }
        if let Some(c) = self.cfg_cnt {
            let d = if self.fault == 10 { 2_100_000 } else { CFG_DELAY };
            if c + 1 >= d {
                self.rsp_en = true;
                self.cfg_cnt = None;
            } else {
                self.cfg_cnt = Some(c + 1);
            }
        }
        if n3 == S3::None {
            self.rsp_en = false;
            self.cfg_cnt = None;
        }
        let init = f(i::B3_NTF_HOST_REQ_INIT);
        if init && !self.init_prev && o3 == S3::DsHost {
            self.sf = Some(0);
        }
        if let Some(c) = self.sf {
            let d = if self.fault == 9 { 2_100_000 } else { SF_DELAY };
            if c + 1 >= d {
                sf_p = true;
                self.sf = None;
            } else {
                self.sf = Some(c + 1);
            }
        }
        let rel = f(i::B3_NTF_HOST_REL);
        if rel && !self.rel_prev && o3 == S3::UsPeripheral {
            self.conf = Some(0);
        }
        if let Some(c) = self.conf {
            let d = if self.fault == 11 { 120_000 } else { CONF_DELAY };
            if c + 1 >= d {
                conf_p = true;
                self.conf = None;
            } else {
                self.conf = Some(c + 1);
            }
        }
        // the application releases a_bus_req after the CONFIRM
        if o3 == S3::DsRsp && f(i::NTF_CONFIRM) && !self.released {
            let d = if self.fault == 12 { 120_000 } else { REL_DELAY };
            self.rel_cnt += 1;
            if self.rel_cnt >= d {
                self.released = true;
            }
        }
        if n3 != S3::DsRsp && o3 != S3::DsRsp {
            self.released = false;
            self.rel_cnt = 0;
        }
        self.req = f(i::A_BUS_REQ) && !self.released;
        // the bus reset after the B-connect
        if n2 == S2::Host && o2 != S2::Host {
            self.brst = Some(0);
        }
        if let Some(c) = self.brst {
            let d = if self.fault == 13 { 31_000_000 } else { BRST_DELAY };
            if c + 1 >= d {
                br_p = true;
                self.brst = None;
            } else {
                self.brst = Some(c + 1);
            }
        }
        if n2 != S2::Host {
            self.brst = None;
        }
        // the B-connect debouncer
        let pu = f(i::BPU);
        if n2 == S2::WaitBcon && o2 != S2::WaitBcon {
            self.pu_late = false;
        }
        if pu && !self.pu_prev {
            self.pu_late = o2 == S2::WaitBcon && self.c2 > ticks(T_A_BCON_SDB_WIN);
        }
        if !pu {
            self.armed = false;
            self.db = 0;
            self.b_conn = false;
        } else {
            if !self.armed && o2 == S2::WaitBcon {
                self.armed = true;
                self.db = 0;
                self.lock_long = f(i::SRP_INIT) || self.pu_late;
            }
            if self.armed {
                self.db += 1;
            }
        }
        let nd = if self.lock_long {
            if self.fault == 8 { 99_000 } else { ticks(T_A_BCON_LDB) }
        } else if self.fault == 7 {
            2
        } else {
            3
        };
        if self.armed && self.db >= nd {
            self.b_conn = true;
        }
        self.pu_prev = pu;
        self.cfg_prev = cfg;
        self.init_prev = init;
        self.rel_prev = rel;
        // the timer flags of the new state (counts since its entry)
        let mut tmv = 0u16;
        let flags = [tm::VRISE, tm::VFALL, tm::BCON, tm::AIDL, tm::BIDL, tm::POLL, tm::RXDET, tm::REC, tm::CNF, tm::ACK, tm::WRST];
        for fl in flags {
            let runs = match fl {
                tm::VRISE => n2 == S2::WaitVrise,
                tm::VFALL => n2 == S2::WaitVfall,
                tm::BCON => n2 == S2::WaitBcon && !(n3 != S3::None && n3 != S3::DsDisabled),
                tm::AIDL => n2 == S2::Suspend && self.hnp_cap,
                tm::BIDL => n2 == S2::Peripheral,
                tm::POLL => matches!(n3, S3::DsTraining | S3::UsTraining | S3::DsResetting),
                tm::RXDET => n3 == S3::DsResetting,
                tm::REC => matches!(n3, S3::DsHost | S3::DsRsp | S3::UsPeripheral | S3::UsRsp) && f(i::LINK_RECOV),
                tm::CNF => n3 == S3::DsRsp,
                tm::ACK | tm::WRST => n3 == S3::UsRsp,
                _ => false,
            };
            let count = match fl {
                tm::BCON => self.c_bcon,
                tm::VRISE | tm::VFALL | tm::AIDL | tm::BIDL => self.c2,
                tm::REC => self.c_rec,
                _ => self.c3,
            };
            if runs && count >= self.timer_ticks(fl) {
                tmv |= fl;
            }
        }
        self.tm = tmv;
        // the register write
        if let Some((n, v)) = bitw(a) {
            if v {
                self.inr |= 1 << n;
            } else {
                self.inr &= !(1u64 << n);
            }
        }
        self.out = self.pack(sf_p, conf_p, wr, br_p);
        self.out.to_word()
    }
}
