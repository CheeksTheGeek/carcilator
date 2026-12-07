// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HSIC peripheral link controller as a tick model (a Moore machine): the Rust twin of `rtl/usb2x_ref/hsic_dev.sv`. One tick is a bit
//! time (2083 ps, the `hsic_ns` configuration) or a microsecond (`hsic_ms`). Interface "defined here": the bus as resolved by the
//! testbench (STROBE, DATA, AUX), the application's remote-wake request; the controller drives STROBE / DATA with an output enable and
//! reports `connected`, `suspended` and `rx_active`.
//!
//! Timing counts derive from the tick: a strobe period is 4167 ps (`tpp` ticks, at least one), CONNECT and the IDLE hold last two strobe
//! periods plus a tick of margin, suspend 3.1 ms of IDLE, remote wake after 5.1 ms of IDLE with a K of 10 ms.

use crate::Ps;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HsIn {
    pub bus_s: bool,
    pub bus_d: bool,
    pub aux: bool,
    pub wake_req: bool,
}

impl HsIn {
    pub fn from_word(w: u32) -> HsIn {
        HsIn { bus_s: w & 0x100 != 0, bus_d: w & 0x200 != 0, aux: w & 0x800 != 0, wake_req: w & 0x1000 != 0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HsOut {
    pub oe: bool,
    pub s: bool,
    pub d: bool,
    pub connected: bool,
    pub suspended: bool,
    pub rx_active: bool,
    /// the driver's edges are slow (a weak driver: 700 ps from 30 % to 70 % instead of 500 ps), the defect of fault 8
    pub slow: bool,
}

impl HsOut {
    pub fn to_word(&self) -> u32 {
        u32::from(self.oe) | (u32::from(self.s) << 1) | (u32::from(self.d) << 2) | (u32::from(self.connected) << 3) | (u32::from(self.suspended) << 4) | (u32::from(self.rx_active) << 5) | (u32::from(self.slow) << 6)
    }
    pub fn from_word(w: u32) -> HsOut {
        HsOut { oe: w & 1 != 0, s: w & 2 != 0, d: w & 4 != 0, connected: w & 8 != 0, suspended: w & 0x10 != 0, rx_active: w & 0x20 != 0, slow: w & 0x40 != 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Pwr,
    Conn,
    Hold,
    Up,
    TxWait,
    Tx,
    Wake,
}

/// The packet the controller answers with: 41 bits (odd).
pub const REPLY_BITS: u64 = 41;

#[derive(Clone, Debug)]
pub struct HsicDevice {
    pub fault: u8,
    st: St,
    tpp: u64,
    conn_t: u64,
    hold_t: u64,
    susp_t: u64,
    wake_idle_t: u64,
    wake_t: u64,
    resp_t: u64,
    cnt: u64,
    idle_cnt: u64,
    prev_idle: bool,
    rx_active: bool,
    rx_idle: u64,
    low_cnt: u64,
    need_aux: bool,
    susp: bool,
    pwr_cnt: u64,
    prev_aux: bool,
    aux_low_seen: bool,
}

impl HsicDevice {
    /// `tick_ps`: 2083 (bit time) or 1_000_000 (a microsecond).
    pub fn new(tick_ps: Ps, fault: u8) -> HsicDevice {
        let t = |ps: Ps| ps.div_ceil(tick_ps).max(1);
        let ms = |m: Ps| (m * 1_000_000_000).div_ceil(tick_ps);
        let margin = u64::from(tick_ps < 100_000);
        HsicDevice {
            fault,
            st: St::Pwr,
            tpp: t(4167) + 6,
            conn_t: if fault == 1 { 1 } else { t(8334) + margin },
            hold_t: if fault == 3 { 3 } else { t(8334) + margin },
            susp_t: if fault == 7 { ms(2) } else { ms(3) + ms(1) / 10 },
            wake_idle_t: if fault == 5 { ms(4) } else { ms(5) + ms(1) / 10 },
            wake_t: if fault == 4 { ms(1) / 2 } else { ms(10) },
            resp_t: 4,
            cnt: 0,
            idle_cnt: 0,
            prev_idle: false,
            rx_active: false,
            rx_idle: 0,
            low_cnt: 0,
            need_aux: false,
            susp: false,
            pwr_cnt: 0,
            prev_aux: false,
            aux_low_seen: false,
        }
    }

    /// DATA of bit `j` of the reply.
    pub fn pattern(j: u64) -> bool {
        (j / 3) % 2 == 1 || j.is_multiple_of(2)
    }

    pub fn tick(&mut self, i: &HsIn) -> HsOut {
        let idle = i.bus_s && !i.bus_d;
        self.idle_cnt = if idle { self.idle_cnt + 1 } else { 0 };
        // the Moore output of the state the tick starts in
        let mut o = HsOut { connected: matches!(self.st, St::Up | St::TxWait | St::Tx | St::Wake), suspended: self.susp, rx_active: self.rx_active, slow: self.fault == 8, ..HsOut::default() };
        match self.st {
            St::Conn => (o.oe, o.s, o.d) = (true, false, true),
            St::Hold => (o.oe, o.s, o.d) = (true, true, false),
            St::Wake => (o.oe, o.s, o.d) = (true, false, true),
            St::Tx => {
                let j = self.cnt;
                o.oe = true;
                if j == 0 {
                    (o.s, o.d) = (false, false);
                } else if j <= REPLY_BITS {
                    (o.s, o.d) = (j % 2 == 1, Self::pattern(j));
                } else {
                    // IDLE; the fault keeps DATA high for three ticks first
                    (o.s, o.d) = (true, self.fault == 6 && j - REPLY_BITS <= 3);
                }
            }
            _ => {}
        }
        // the next state
        let aux_edge = i.aux && !self.prev_aux;
        let _ = aux_edge;
        match self.st {
            St::Pwr => {
                self.pwr_cnt += 1;
                if !i.aux {
                    self.aux_low_seen = true;
                }
                let go = (self.idle_cnt >= self.tpp && (!self.need_aux || (i.aux && self.aux_low_seen))) || (self.fault == 2 && self.pwr_cnt >= 4 && !self.need_aux);
                if go {
                    self.st = St::Conn;
                    self.cnt = 0;
                }
            }
            St::Conn => {
                self.cnt += 1;
                if self.cnt >= self.conn_t {
                    self.st = St::Hold;
                    self.cnt = 0;
                }
            }
            St::Hold => {
                self.cnt += 1;
                if self.cnt >= self.hold_t {
                    self.st = St::Up;
                    self.cnt = 0;
                    self.prev_idle = true;
                    self.rx_active = false;
                }
            }
            St::Up => {
                if i.aux && !self.prev_aux {
                    self.st = St::Pwr;
                    self.need_aux = true;
                    self.aux_low_seen = false;
                    self.pwr_cnt = 0;
                    self.rx_active = false;
                    self.susp = false;
                } else {
                    // packet receive: IDLE followed by STROBE low with DATA low; a long (0,0) is RESET
                    if !self.rx_active && self.prev_idle && !i.bus_s && !i.bus_d {
                        self.rx_active = true;
                        self.rx_idle = 0;
                        self.low_cnt = 1;
                    } else if self.rx_active {
                        self.low_cnt = if !i.bus_s && !i.bus_d { self.low_cnt + 1 } else { 0 };
                        self.rx_idle = if idle { self.rx_idle + 1 } else { 0 };
                        if self.low_cnt >= 3 {
                            self.rx_active = false;
                        } else if self.rx_idle >= self.tpp {
                            self.rx_active = false;
                            self.st = St::TxWait;
                            self.cnt = 0;
                        }
                    }
                    if idle && self.idle_cnt >= self.susp_t {
                        self.susp = true;
                    } else if !idle {
                        self.susp = false;
                    }
                    if self.st == St::Up && i.wake_req && self.susp && self.idle_cnt >= self.wake_idle_t {
                        self.st = St::Wake;
                        self.cnt = 0;
                    }
                }
                self.prev_idle = idle;
            }
            St::TxWait => {
                self.cnt += 1;
                if self.cnt >= self.resp_t {
                    self.st = St::Tx;
                    self.cnt = 0;
                }
            }
            St::Tx => {
                self.cnt += 1;
                let tail = if self.fault == 6 { 8 } else { self.hold_t };
                if self.cnt > REPLY_BITS + tail {
                    self.st = St::Up;
                    self.cnt = 0;
                    self.prev_idle = true;
                }
            }
            St::Wake => {
                self.cnt += 1;
                if self.cnt >= self.wake_t {
                    self.st = St::Hold;
                    self.cnt = 0;
                    self.susp = false;
                }
            }
        }
        self.prev_aux = i.aux;
        o
    }
}
