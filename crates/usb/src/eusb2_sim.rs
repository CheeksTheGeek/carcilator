// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The device-side eUSB2 port (eUSPh / eUSPn: Port Reset detection, Port / Repeater Configuration acknowledge, control message and RAP
//! receiver with the V2.0 register file, L1 / L2 state, Remote Wake and Resume) as a tick model: the Rust twin of
//! `rtl/usb2x_ref/eusb2_port.sv`. One tick is a quarter of a FS UI (20.833 ns): the clock of a control message is 10 ticks (2.5 UI),
//! the start of control message 20, the eSE0 interval 20. A response drives with a delay of one tick after the clock edge (20.8 ns,
//! inside the 25 ns TD). Also the high-speed side (`HsDev`: HS repeater forwarding, HSx transmitter, isochronous IN transaction list)
//! of `rtl/usb2x_ref/eusb2_hs.sv`; one tick is half an HS UI (1.0417 ns).

/// Ticks of 0.45 ms (the XeSE1 receive minimum).
pub const XE_RX_TICKS: u32 = 21_600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortIn {
    /// the bench-driven level of eD+ / eD- (0 when the bench does not drive)
    pub dp: bool,
    pub dm: bool,
    pub native: bool,
    pub wake: bool,
}

impl PortIn {
    pub fn to_word(&self) -> u32 {
        u32::from(self.dp) | (u32::from(self.dm) << 1) | (u32::from(self.native) << 2) | (u32::from(self.wake) << 3)
    }
    pub fn from_word(w: u32) -> PortIn {
        PortIn { dp: w & 1 != 0, dm: w & 2 != 0, native: w & 4 != 0, wake: w & 8 != 0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortOut {
    pub dp_oe: bool,
    pub dp_d: bool,
    pub dm_oe: bool,
    pub dm_d: bool,
    /// 0 Default, 1 L0, 2 L1, 3 L2, 4 Wake, 5 Resume
    pub state: u8,
    pub cm_rx: bool,
    pub cm: u8,
    pub cm_ok: bool,
    pub xese: bool,
    pub rap_done: bool,
    pub rap_data: u8,
}

impl PortOut {
    pub fn to_word(&self) -> u32 {
        u32::from(self.dp_oe)
            | (u32::from(self.dp_d) << 1)
            | (u32::from(self.dm_oe) << 2)
            | (u32::from(self.dm_d) << 3)
            | (u32::from(self.state) << 4)
            | (u32::from(self.cm_rx) << 8)
            | (u32::from(self.cm) << 9)
            | (u32::from(self.cm_ok) << 13)
            | (u32::from(self.xese) << 14)
            | (u32::from(self.rap_done) << 15)
            | (u32::from(self.rap_data) << 16)
    }
    pub fn from_word(w: u32) -> PortOut {
        PortOut {
            dp_oe: w & 1 != 0,
            dp_d: w & 2 != 0,
            dm_oe: w & 4 != 0,
            dm_d: w & 8 != 0,
            state: ((w >> 4) & 0xF) as u8,
            cm_rx: w & 0x100 != 0,
            cm: ((w >> 9) & 0xF) as u8,
            cm_ok: w & 0x2000 != 0,
            xese: w & 0x4000 != 0,
            rap_done: w & 0x8000 != 0,
            rap_data: ((w >> 16) & 0xFF) as u8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rx {
    Idle,
    Gap,
    Clk,
}

pub const ST_DEFAULT: u8 = 0;
pub const ST_L0: u8 = 1;
pub const ST_L1: u8 = 2;
pub const ST_L2: u8 = 3;
pub const ST_WAKE: u8 = 4;
pub const ST_RESUME: u8 = 5;

/// Faults: 1 ACK to a CM with wrong parity (EUSB-6), 2 NACK to a good CM.Reset (EUSB-6), 3 the ACK of CM.Reset one clock late (EUSB-6), 4 the ACK 62 ns
/// after the clock edge (EUSB-3), 5 RAP read turnaround of 2 clocks (EUSB-20), 6 RAP read returns the wrong data (EUSB-22), 7 the
/// read-only register 0 is writable (EUSB-22), 8 Port Reset clears the Data Rate register (EUSB-22), 9 SOWake of 1X after CM.L2 (EUSB-14),
/// 11 the turnaround is 65 clocks (EUSB-20).
#[derive(Clone, Debug)]
pub struct EusbPort {
    pub fault: u8,
    p_dp: bool,
    p_dm: bool,
    se1: u32,
    st: u8,
    configured: bool,
    rx: Rx,
    scm8: bool,
    kc: u32,
    bits: u64,
    idle_cnt: u32,
    ack_en: bool,
    rap: bool,
    op: u8,
    addr: u8,
    rd: u8,
    turn: u32,
    ackdly: i32,
    cfg_cnt: u32,
    cfg_line: bool,
    cfg_ack: bool,
    rel_cnt: u32,
    wk_cnt: u32,
    wk_len: u32,
    wk_k: bool,
    strobe: u32,
    strobe_seen: bool,
    regs: [u8; 64],
    dp_oe: bool,
    dp_d: bool,
    dm_oe: bool,
    dm_d: bool,
}

impl EusbPort {
    pub fn new(fault: u8) -> EusbPort {
        let mut regs = [0u8; 64];
        regs[0] = 0x34;
        regs[1] = 0x12;
        regs[2] = 0x78;
        regs[3] = 0x56;
        regs[4] = 0x22;
        EusbPort {
            fault,
            p_dp: false,
            p_dm: false,
            se1: 0,
            st: ST_DEFAULT,
            configured: false,
            rx: Rx::Idle,
            scm8: false,
            kc: 0,
            bits: 0,
            idle_cnt: 0,
            ack_en: false,
            rap: false,
            op: 0,
            addr: 0,
            rd: 0,
            turn: 4,
            ackdly: -1,
            cfg_cnt: 0,
            cfg_line: false,
            cfg_ack: false,
            rel_cnt: 0,
            wk_cnt: 0,
            wk_len: 0,
            wk_k: false,
            strobe: 0,
            strobe_seen: false,
            regs,
            dp_oe: false,
            dp_d: false,
            dm_oe: false,
            dm_d: false,
        }
    }

    fn bit(&self, k: u32) -> bool {
        k < 64 && (self.bits >> k) & 1 == 1
    }

    pub fn tick(&mut self, i: &PortIn) -> PortOut {
        let f = self.fault;
        let mut o = PortOut::default();
        let rise = i.dp && !self.p_dp;
        let fall = !i.dp && self.p_dp;
        // the start of an eSE1 / its end
        if i.dp && i.dm {
            self.se1 += 1;
        } else {
            if self.p_dp && self.p_dm && self.se1 > 0 {
                let w = self.se1;
                if w >= XE_RX_TICKS {
                    o.xese = true;
                    self.st = ST_DEFAULT;
                    self.configured = false;
                    self.rx = Rx::Idle;
                    self.cfg_ack = false;
                    self.cfg_cnt = 0;
                    self.dp_oe = false;
                    self.dm_oe = false;
                    for a in 4..64 {
                        let keep = a == 7 || a == 8 || a == 9 || a == 10 || (a == 4 && f != 8);
                        if !keep {
                            self.regs[a] = 0;
                        }
                    }
                    if f == 8 {
                        self.regs[4] = 0;
                    }
                } else if !i.dp && i.dm && matches!(self.st, ST_L1 | ST_L2 | ST_WAKE) {
                    // SOResume
                    self.st = ST_RESUME;
                    self.dp_oe = false;
                    self.dm_oe = false;
                    self.strobe_seen = false;
                } else if !i.dp && !i.dm && w < 400 {
                    self.rx = Rx::Gap;
                    self.scm8 = w >= 64;
                    self.kc = 0;
                    self.bits = 0;
                    self.rap = false;
                    self.ack_en = false;
                    self.idle_cnt = 0;
                }
            }
            self.se1 = 0;
        }
        // configuration (Default, no control message under way)
        if self.st == ST_DEFAULT && self.rx == Rx::Idle {
            if !self.cfg_ack {
                if i.dp && !i.dm {
                    self.cfg_cnt += 1;
                    self.cfg_line = false;
                } else if i.dm && !i.dp {
                    self.cfg_cnt += 1;
                    self.cfg_line = true;
                } else {
                    self.cfg_cnt = 0;
                }
                if self.cfg_cnt >= 2 {
                    self.cfg_ack = true;
                    self.rel_cnt = 0;
                    if self.cfg_line {
                        self.dp_oe = true;
                        self.dp_d = true;
                    } else {
                        self.dm_oe = true;
                        self.dm_d = true;
                    }
                }
            } else {
                let low = if self.cfg_line { !i.dm } else { !i.dp };
                if low {
                    self.rel_cnt += 1;
                    if self.rel_cnt >= 4 {
                        self.dp_oe = false;
                        self.dm_oe = false;
                        self.cfg_ack = false;
                        self.cfg_cnt = 0;
                        self.configured = true;
                        self.st = ST_L0;
                    }
                } else {
                    self.rel_cnt = 0;
                }
            }
        }
        // control message / RAP receiver
        if self.rx != Rx::Idle {
            if self.rx == Rx::Gap && rise {
                self.rx = Rx::Clk;
            }
            if self.rx == Rx::Clk {
                if rise {
                    let c = self.kc;
                    self.kc += 1;
                    self.idle_cnt = 0;
                    if c == 7 {
                        self.ackdly = if f == 4 { 3 } else if f == 3 && (self.bits & 0xF) == 2 { -1 } else { 0 };
                    }
                    if c == 8 {
                        if f == 3 && (self.bits & 0xF) == 2 && self.ack_en {
                            self.dm_oe = true;
                            self.dm_d = true;
                        } else if self.ack_en {
                            self.dm_oe = true;
                            self.dm_d = false;
                        } else {
                            self.dm_oe = false;
                        }
                    }
                    if c == 9 {
                        self.dm_oe = false;
                    }
                    if self.rap && self.op == 1 {
                        let s = 18 + self.turn;
                        if c == s {
                            self.dm_oe = true;
                            self.dm_d = true;
                        } else if c > s && c <= s + 8 {
                            self.dm_oe = true;
                            self.dm_d = (self.rd >> (c - s - 1)) & 1 == 1;
                        } else if c == s + 9 {
                            self.dm_oe = true;
                            self.dm_d = false;
                        } else if c == s + 10 {
                            self.dm_oe = false;
                        }
                    }
                } else if fall {
                    let c = self.kc - 1;
                    if c < 64 {
                        self.bits = (self.bits & !(1 << c)) | (u64::from(i.dm) << c);
                    }
                    if c == 4 {
                        let cm = (self.bits & 0xF) as u8;
                        let par = self.bit(4);
                        let ok = (cm.count_ones() + u32::from(par)) % 2 == 1;
                        self.ack_en = match f {
                            1 => true,
                            2 => cm != 2 && ok,
                            _ => ok,
                        };
                        self.rap = cm == 15 && self.ack_en;
                    }
                    if c == 17 && self.rap {
                        self.op = (self.bits >> 10 & 3) as u8;
                        self.addr = (self.bits >> 12 & 0x3F) as u8;
                        self.turn = match f {
                            5 => 2,
                            11 => 65,
                            _ => 4,
                        };
                        self.rd = self.regs[usize::from(self.addr)] ^ if f == 6 { 1 } else { 0 };
                    }
                    if c == 25 && self.rap && self.op != 1 {
                        let d = (self.bits >> 18 & 0xFF) as u8;
                        let a = usize::from(self.addr);
                        let ro = a < 4 && f != 7;
                        if !ro {
                            match self.op {
                                0 => self.regs[a] = d,
                                2 => self.regs[a] &= !d,
                                _ => self.regs[a] |= d,
                            }
                        }
                        o.rap_done = true;
                        o.rap_data = self.regs[a];
                    }
                    if c == 9 {
                        let cm = (self.bits & 0xF) as u8;
                        o.cm_rx = true;
                        o.cm = cm;
                        o.cm_ok = self.ack_en;
                        if !self.rap && self.ack_en {
                            match cm {
                                0 if self.configured && !i.native && self.st == ST_L0 => self.st = ST_L1,
                                1 if self.configured && !i.native && matches!(self.st, ST_L0 | ST_L1) => self.st = ST_L2,
                                2 => self.st = if self.configured { ST_L0 } else { ST_DEFAULT },
                                _ => {}
                            }
                        }
                    }
                } else if !i.dp {
                    self.idle_cnt += 1;
                    if self.idle_cnt >= 12 {
                        self.rx = Rx::Idle;
                    }
                }
            }
            // the delayed acknowledge
            if self.ackdly == 0 {
                if self.ack_en {
                    self.dm_oe = true;
                    self.dm_d = true;
                }
                self.ackdly = -1;
            } else if self.ackdly > 0 {
                self.ackdly -= 1;
            }
        }
        // Remote Wake from L1 / L2 and Resume
        match self.st {
            ST_L1 | ST_L2 | ST_L0 if i.wake && (i.native || self.st != ST_L0) => {
                self.wk_cnt = 0;
                self.wk_len = if i.native { 0 } else if self.st == ST_L2 && f != 9 { 160 } else { 20 };
                self.st = ST_WAKE;
                self.wk_k = false;
                if self.wk_len > 0 {
                    self.dp_oe = true;
                    self.dp_d = true;
                    self.dm_oe = true;
                    self.dm_d = true;
                } else {
                    self.dm_oe = true;
                    self.dm_d = true;
                    self.dp_oe = true;
                    self.dp_d = false;
                    self.wk_k = true;
                }
            }
            ST_WAKE => {
                if i.dp || i.dm {
                    self.dp_oe = false;
                    self.dm_oe = false;
                    self.st = ST_RESUME;
                    self.strobe_seen = false;
                } else if !self.wk_k {
                    self.wk_cnt += 1;
                    if self.wk_cnt >= self.wk_len {
                        self.dp_d = false;
                        self.wk_k = true;
                    }
                }
            }
            ST_RESUME => {
                if rise && !i.dm {
                    self.strobe_seen = true;
                    self.strobe = 0;
                }
                if self.strobe_seen && i.dp {
                    self.strobe += 1;
                }
                if self.strobe_seen && fall {
                    self.st = ST_L0;
                    self.strobe_seen = false;
                }
            }
            _ => {}
        }
        self.p_dp = i.dp;
        self.p_dm = i.dm;
        o.dp_oe = self.dp_oe;
        o.dp_d = self.dp_d;
        o.dm_oe = self.dm_oe;
        o.dm_d = self.dm_d;
        o.state = self.st;
        o
    }
}
