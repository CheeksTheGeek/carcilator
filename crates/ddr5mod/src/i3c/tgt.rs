// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sideband target engine: START / STOP / SCL edge detection, address match (own address, the 0x7E broadcast), I2C-mode bytes
//! (open drain, ACK), I3C Basic SDR bytes (push-pull, T bit parity, PEC), the CCCs of JESD403-1C Table 2 (the device sees them through
//! `SbDev::ccc`, DEVCTRL / SETBUSCON are handled here), error status for GETSTATUS and the in-band interrupt.

use super::{Drv, Pins, code};
use crate::mutation::lim;
use crate::sb::{SbDev, ccc, crc8, t_bit};
use super::Ps;

/// Device defects of the engine (each breaks exactly one `I3cRule`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TgtFault {
    /// D1: the SDA outputs follow the SCL fall 20 ns late (> tDOUT max 12 ns).
    LateOut,
    /// D2: a NACK of the own address is driven push-pull high.
    AckPushPull,
    /// D3: the device keeps driving push-pull for a bit after the controller took the bus back (one extra bit past the T bit).
    HoldBus,
    /// D4: T = 0 on every read byte (the burst appears to end after each byte).
    TAlwaysZero,
    /// D5: the read PEC byte is wrong.
    BadPec,
    /// D6: a write with a parity / PEC error is applied.
    ApplyBad,
    /// D7: GETSTATUS never reports the PEC / parity error.
    NoStatus,
    /// D8: the IBI starts with the first payload byte instead of the MDB 0x00 (or ignores ENEC).
    BadMdb,
    /// D9: the timed reset does not clear the state.
    NoTimedReset,
}

impl TgtFault {
    pub const ALL: &'static [(TgtFault, &'static str, super::I3cRule)] = &[
        (TgtFault::LateOut, "late_out", super::I3cRule::D1),
        (TgtFault::AckPushPull, "ack_pp", super::I3cRule::D2),
        (TgtFault::HoldBus, "hold_bus", super::I3cRule::D3),
        (TgtFault::TAlwaysZero, "t_zero", super::I3cRule::D4),
        (TgtFault::BadPec, "bad_pec", super::I3cRule::D5),
        (TgtFault::ApplyBad, "apply_bad", super::I3cRule::D6),
        (TgtFault::NoStatus, "no_status", super::I3cRule::D7),
        (TgtFault::BadMdb, "bad_mdb", super::I3cRule::D8),
        (TgtFault::NoTimedReset, "no_reset", super::I3cRule::D9),
    ];
    pub fn by_name(n: &str) -> Option<TgtFault> {
        Self::ALL.iter().find(|f| f.1 == n).map(|f| f.0)
    }
}

/// tTIMEOUT maximum: SCL low for this long resets the device (JESD403-1C 3.3.1).
pub fn ttimeout_ps() -> Ps {
    lim("ttimeout_max_ps", 50_000_000_000)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Idle,
    /// the address byte (8 clocks) then its ACK clock
    Addr,
    AddrAck,
    /// controller-written bytes (I2C: ACK clock; SDR: T bit)
    Wr,
    /// device-driven bytes
    Rd,
    /// not addressed / NACKed / error: wait for STOP or repeated START
    Skip,
    /// in-band interrupt: the address (arbitration), the ACK clock, the data bytes
    IbiAddr,
    IbiAck,
    IbiData,
}

pub struct Tgt<D: SbDev> {
    pub dev: D,
    pub fault: Option<TgtFault>,
    /// output delay after the SCL fall (tDOUT / tHD:DAT of this device)
    pub dout: Ps,
    prev: Pins,
    sda_pins: bool,
    ph: Ph,
    clk: u8,
    sh: u8,
    cur: Drv,
    pend: Vec<(Ps, Drv)>,
    // frame state
    addr_byte: u8,
    sdr: bool,
    rd: bool,
    ack_next: Option<bool>,
    ccc_code: Option<u8>,
    ccc_direct_pending: Option<u8>,
    ccc_payload: Vec<u8>,
    ccc_resp: Vec<u8>,
    ccc_get: bool,
    wbuf: Vec<u8>,
    frame: Vec<u8>,
    ignore: bool,
    // read state
    tx: u8,
    tx_n: usize,
    tx_t: bool,
    pec_sent: bool,
    ctl_ack: bool,
    // status
    pub prot_err: bool,
    pub pec_err: bool,
    pec_flag: bool,
    par_dis: bool,
    low_since: Option<Ps>,
    reset_done: bool,
    // ibi
    ibi_data: Vec<u8>,
    ibi_idx: usize,
    ibi_arb_lost: bool,
    ibi_sent: bool,
    idle_since: Ps,
    /// (time, kind) of every IBI started, for the scoreboards
    pub ibis: Vec<(Ps, Vec<u8>)>,
}

fn sdr_bytes_to_ack(frame: &[u8]) -> u8 {
    crc8(frame)
}

impl<D: SbDev> Tgt<D> {
    pub fn new(dev: D) -> Tgt<D> {
        Tgt {
            dev,
            fault: None,
            dout: 5_000,
            prev: Pins::IDLE,
            sda_pins: true,
            ph: Ph::Idle,
            clk: 0,
            sh: 0,
            cur: Drv::Z,
            pend: Vec::new(),
            addr_byte: 0,
            sdr: false,
            rd: false,
            ack_next: None,
            ccc_code: None,
            ccc_direct_pending: None,
            ccc_payload: Vec::new(),
            ccc_resp: Vec::new(),
            ccc_get: false,
            wbuf: Vec::new(),
            frame: Vec::new(),
            ignore: false,
            tx: 0,
            tx_n: 0,
            tx_t: true,
            pec_sent: false,
            ctl_ack: false,
            prot_err: false,
            pec_err: false,
            pec_flag: false,
            par_dis: false,
            low_since: None,
            reset_done: false,
            ibi_data: Vec::new(),
            ibi_idx: 0,
            ibi_arb_lost: false,
            ibi_sent: false,
            idle_since: 0,
            ibis: Vec::new(),
        }
    }

    /// The pin-driven model inputs of the device (see `SbDev::stim`).
    pub fn stim(&mut self, t: Ps, v: u64) {
        self.dev.stim(t as u64, v);
    }
    pub fn pins(&self, t: Ps) -> u64 {
        self.dev.pins(t as u64)
    }
    pub fn take_findings(&mut self) -> Vec<(&'static str, Ps, String)> {
        self.dev.take_findings().into_iter().map(|(r, t, m)| (r, t as Ps, m)).collect()
    }

    pub fn pec_on(&self) -> bool {
        self.dev.pec_en().unwrap_or(self.pec_flag)
    }
    fn par_off(&self) -> bool {
        self.par_dis
    }

    fn out_delay(&self) -> Ps {
        if self.fault == Some(TgtFault::LateOut) { 20_000 } else { self.dout }
    }

    /// Schedule a drive change `dout` after the SCL fall that just happened.
    fn drive(&mut self, t: Ps, d: Drv) {
        let at = t + self.out_delay();
        self.pend.push((at, d));
    }

    fn apply_pending(&mut self, t: Ps) {
        if self.pend.is_empty() {
            return;
        }
        let mut keep = Vec::new();
        for (at, d) in std::mem::take(&mut self.pend) {
            if at <= t {
                self.cur = d;
            } else {
                keep.push((at, d));
            }
        }
        self.pend = keep;
    }

    /// Time of the next scheduled drive change (the shell needs an evaluation then).
    pub fn next_event(&self) -> Option<Ps> {
        self.pend.iter().map(|p| p.0).min()
    }

    fn bits_od(&self) -> bool {
        // data bits are open drain in I2C mode
        !self.sdr
    }

    fn data_drv(&self, bit: bool) -> Drv {
        if self.bits_od() { Drv::od(bit) } else { Drv::pp(bit) }
    }

    /// The evaluation: levels of the bus (`scl`, `sda` resolved) at time `t`; returns the SDA drive.
    pub fn eval(&mut self, t: Ps, p: Pins) -> Drv {
        self.apply_pending(t);
        let prev = self.prev;
        // timed reset
        if !p.scl {
            if self.low_since.is_none() {
                self.low_since = Some(t);
            }
            if let Some(s) = self.low_since
                && t - s >= ttimeout_ps()
                && !self.reset_done
            {
                self.reset_done = true;
                self.timed_reset(t);
            }
        } else {
            self.low_since = None;
            self.reset_done = false;
        }
        if prev.scl && p.scl && prev.sda != p.sda {
            if !p.sda {
                self.on_start(t);
            } else {
                self.on_stop(t);
            }
        } else if !prev.scl && p.scl {
            self.on_rise(t, p.sda);
        } else if prev.scl && !p.scl {
            self.on_fall(t, p.sda);
        }
        self.prev = p;
        self.sda_pins = p.sda;
        self.maybe_ibi(t, p);
        self.cur
    }

    fn timed_reset(&mut self, t: Ps) {
        if self.fault == Some(TgtFault::NoTimedReset) {
            return;
        }
        self.dev.bus_reset(t as u64);
        self.pec_flag = false;
        self.par_dis = false;
        self.prot_err = false;
        self.pec_err = false;
        self.ph = Ph::Idle;
        self.cur = Drv::Z;
        self.pend.clear();
    }

    // ---------------------------------------------------------------- framing
    fn finish_frame(&mut self, t: Ps, stop: bool) {
        // PEC check of a controller write and the deferred byte writes
        if !self.wbuf.is_empty() || self.ccc_code.is_some() {
            if let Some(c) = self.ccc_code {
                // a broadcast CCC runs at STOP / Sr; a direct CCC in its directed frame (not in the 7E frame, not a GET)
                if !self.ccc_get && (c < 0x80 || self.addr_byte != 0xFC) {
                    self.finish_ccc_write(t, c, stop);
                }
            } else if self.sdr && !self.rd && self.pec_on() {
                let n = self.wbuf.len();
                let ok = n >= 1 && self.wbuf[n - 1] == crc8(&self.frame_for_pec(n - 1));
                if ok {
                    let data: Vec<u8> = self.wbuf[..n - 1].to_vec();
                    for b in data {
                        self.dev.wr(t as u64, b);
                    }
                } else {
                    self.pec_err = true;
                    if self.fault == Some(TgtFault::ApplyBad) {
                        let data: Vec<u8> = self.wbuf[..n.saturating_sub(1)].to_vec();
                        for b in data {
                            self.dev.wr(t as u64, b);
                        }
                    }
                }
            }
        }
        self.wbuf.clear();
        self.frame.clear();
        self.ccc_code = None;
    }

    /// The bytes covered by the PEC of the current frame: the address byte and the first `n` written bytes.
    fn frame_for_pec(&self, n: usize) -> Vec<u8> {
        let mut v = vec![self.addr_byte];
        v.extend_from_slice(&self.wbuf[..n]);
        v
    }

    fn finish_ccc_write(&mut self, t: Ps, c: u8, stop: bool) {
        let mut payload = std::mem::take(&mut self.ccc_payload);
        let no_pec = matches!(c, ccc::SETAASA | ccc::SETHID | code::SETBUSCON);
        let direct = c >= 0x80;
        if self.pec_on() && !no_pec {
            // the last byte is the PEC: CRC-8 over (direct: the address byte) + the code + the payload without the PEC
            let pec = payload.pop();
            let mut cover = Vec::new();
            if direct {
                cover.push(self.addr_byte);
            } else {
                cover.push(c);
            }
            cover.extend_from_slice(&payload);
            let ok = pec == Some(crc8(&cover));
            if !ok {
                self.pec_err = true;
                if self.fault != Some(TgtFault::ApplyBad) {
                    return;
                }
            }
        }
        let _ = stop;
        self.run_ccc(t, c, &payload);
    }

    fn run_ccc(&mut self, t: Ps, c: u8, payload: &[u8]) {
        match c {
            code::DEVCTRL => self.devctrl(payload),
            code::SETBUSCON => {}
            ccc::RSTDAA => {
                self.dev.ccc(t as u64, c, payload);
                self.pec_flag = false;
                self.par_dis = false;
                self.dev.devctrl(false, false);
            }
            _ => {
                self.dev.ccc(t as u64, c, payload);
            }
        }
    }

    /// DEVCTRL (JESD403-1C 3.5.2.8, Tables 17~20): header byte {AddrMask[2:0], StartOffset[1:0], PEC_BL / 0, RegMod}, DevID byte, payload.
    fn devctrl(&mut self, p: &[u8]) {
        if p.len() < 2 {
            return;
        }
        let (h, id) = (p[0], p[1] >> 1);
        let own = self.dev.addr7().unwrap_or(0xff);
        let hit = match h >> 5 {
            0b111 => true,
            0b000 => id == own,
            0b011 => id >> 3 == own >> 3,
            _ => false,
        };
        if !hit || h & 1 == 1 {
            return;
        }
        let start = usize::from((h >> 3) & 3);
        for (k, &b) in p[2..].iter().enumerate() {
            match start + k {
                0 => {
                    self.pec_flag = b & 0x80 != 0;
                    self.par_dis = b & 0x40 != 0;
                    self.dev.devctrl(self.pec_flag, self.par_dis);
                }
                1 if b & 0x08 != 0 => {
                    self.prot_err = false;
                    self.pec_err = false;
                }
                _ => {}
            }
        }
    }

    fn on_start(&mut self, t: Ps) {
        let rep = self.ph != Ph::Idle;
        if self.fault == Some(TgtFault::HoldBus) && self.cur.high_pp() {
            // defect: the device is slow to let go of the bus (released one output delay after the START)
            self.pend.clear();
            self.drive(t, Drv::Z);
        } else {
            self.cur = Drv::Z;
            self.pend.clear();
        }
        if rep {
            self.finish_frame(t, false);
            if self.rd && self.sdr && self.ph == Ph::Rd {
                // a read ended by the controller
            }
        }
        self.begin_addr();
    }

    fn begin_addr(&mut self) {
        self.ph = Ph::Addr;
        self.clk = 0;
        self.sh = 0;
        self.ignore = false;
        self.ack_next = None;
        self.wbuf.clear();
        self.frame.clear();
        self.pec_sent = false;
        self.ccc_get = false;
    }

    fn on_stop(&mut self, t: Ps) {
        if self.ph != Ph::Idle {
            self.finish_frame(t, true);
            self.dev.stop(t as u64);
        }
        self.ccc_direct_pending = None;
        self.ccc_payload.clear();
        self.ph = Ph::Idle;
        self.cur = Drv::Z;
        self.pend.clear();
        self.idle_since = t;
        self.ibi_sent = false;
    }

    // ---------------------------------------------------------------- bits
    fn on_rise(&mut self, t: Ps, sda: bool) {
        self.clk += 1;
        match self.ph {
            Ph::Addr => {
                if self.clk <= 8 {
                    self.sh = self.sh << 1 | u8::from(sda);
                }
                if self.clk == 8 {
                    self.address_done(t);
                }
            }
            Ph::Wr => {
                if self.clk <= 8 {
                    self.sh = self.sh << 1 | u8::from(sda);
                } else if self.clk == 9 && self.sdr {
                    self.sdr_byte_in(t, sda);
                }
            }
            Ph::Rd => {
                if self.clk == 9 {
                    if self.sdr {
                        // T = 1 (continue): release SDA at the rise of the T bit; T = 0 is held low through the clock
                        if self.tx_t && self.fault != Some(TgtFault::HoldBus) {
                            self.cur = Drv::Z;
                            self.pend.clear();
                        }
                    } else {
                        self.ctl_ack = !sda;
                    }
                }
            }
            Ph::IbiAddr => {
                if self.clk <= 8 {
                    // arbitration: a device that sent 1 and reads 0 lost
                    let want = (self.ibi_addr_byte() >> (8 - self.clk)) & 1 == 1;
                    if want && !sda {
                        self.ibi_arb_lost = true;
                        self.cur = Drv::Z;
                    }
                }
            }
            Ph::IbiData => {
                // T = 1 (more data): released at the rise; T = 0 (the last byte) is held low through the clock
                if self.clk == 9 && self.tx_t {
                    self.cur = Drv::Z;
                    self.pend.clear();
                }
            }
            Ph::IbiAck | Ph::Skip | Ph::Idle | Ph::AddrAck => {
                if self.ph == Ph::IbiAck && self.clk == 9 {
                    self.ctl_ack = !sda;
                }
            }
        }
    }

    fn address_done(&mut self, t: Ps) {
        let b = self.sh;
        let a7 = b >> 1;
        let rd = b & 1 == 1;
        self.addr_byte = b;
        self.rd = rd;
        self.frame.clear();
        self.wbuf.clear();
        let own = self.dev.addr7() == Some(a7);
        let mut ack = false;
        self.sdr = false;
        if a7 == 0x7E && !rd {
            self.sdr = true;
            self.ccc_code = None;
            self.ccc_payload.clear();
            self.ccc_get = false;
            self.ph = Ph::AddrAck;
            self.ack_next = Some(true);
            return;
        }
        if own {
            if let Some(code) = self.ccc_direct_pending {
                // a direct CCC: GET (read) returns the response, SET (write) carries the payload
                ack = true;
                self.sdr = true;
                self.ccc_code = Some(code);
                self.ccc_get = rd;
                if rd {
                    self.ccc_resp = self.ccc_response(t, code);
                    self.tx_n = 0;
                }
            } else {
                ack = self.dev.select(t as u64, rd);
                self.sdr = self.dev.i3c();
            }
        }
        self.ack_next = Some(ack);
        self.ph = Ph::AddrAck;
    }

    fn ccc_response(&mut self, t: Ps, code: u8) -> Vec<u8> {
        let mut v = self.dev.ccc(t as u64, code, &[]);
        if code == ccc::GETSTATUS {
            if v.len() < 2 {
                v = vec![0, 0];
            }
            if self.fault != Some(TgtFault::NoStatus) {
                if self.pec_err {
                    v[0] |= 0x80;
                }
                if self.prot_err {
                    v[1] |= 0x20;
                }
            }
        }
        v
    }

    fn on_fall(&mut self, t: Ps, sda: bool) {
        match self.ph {
            Ph::AddrAck => {
                if self.clk == 8 {
                    // start of the ACK clock
                    if self.ack_next == Some(true) {
                        self.drive(t, Drv::LOW);
                    } else if self.fault == Some(TgtFault::AckPushPull) && self.dev.addr7() == Some(self.sh >> 1) {
                        // defect D2: the NACK of the own address is driven push-pull high instead of being left to the pull-up
                        // (after the controller has released SDA: no contention, within tHD:DAT)
                        self.pend.push((t + 150_000, Drv::HIGH));
                    }
                } else if self.clk == 9 {
                    self.drive(t, Drv::Z);
                    if self.ack_next == Some(true) {
                        self.clk = 0;
                        self.sh = 0;
                        if self.addr_byte == 0xFC && self.sdr && self.ccc_code.is_none() && !self.rd {
                            self.ph = Ph::Wr; // the CCC code byte
                        } else if self.rd {
                            self.ph = Ph::Rd;
                            self.tx_n = 0;
                            self.pec_sent = false;
                            self.next_read_byte(t);
                        } else {
                            self.ph = Ph::Wr;
                        }
                    } else {
                        self.ph = Ph::Skip;
                    }
                }
            }
            Ph::Wr => {
                if self.clk == 8 && !self.sdr {
                    // I2C ACK clock: acknowledge the byte
                    let b = self.sh;
                    let ack = self.dev.wr(t as u64, b);
                    if ack {
                        self.drive(t, Drv::LOW);
                    }
                } else if self.clk == 9 {
                    self.drive(t, Drv::Z);
                    self.clk = 0;
                    self.sh = 0;
                    if self.ignore {
                        self.ph = Ph::Skip;
                    }
                }
            }
            Ph::Rd => {
                if (1..=7).contains(&self.clk) {
                    let bit = (self.tx >> (7 - self.clk)) & 1 == 1;
                    self.drive(t, self.data_drv(bit));
                } else if self.clk == 8 {
                    if self.sdr {
                        let d = Drv::pp(self.tx_t);
                        self.drive(t, d);
                    } else {
                        self.drive(t, Drv::Z);
                    }
                } else if self.clk == 9 {
                    self.clk = 0;
                    if self.sdr {
                        // the controller ends an open read with a repeated START inside the T clock (handled by `on_start`)
                        if !self.tx_t || self.pec_sent {
                            self.ph = Ph::Skip;
                            self.drive(t, Drv::Z);
                        } else {
                            self.next_read_byte(t);
                        }
                    } else if self.ctl_ack {
                        self.next_read_byte(t);
                    } else {
                        self.ph = Ph::Skip;
                        self.drive(t, Drv::Z);
                    }
                }
            }
            Ph::IbiAddr => {
                if self.clk <= 7 && !self.ibi_arb_lost {
                    let bit = (self.ibi_addr_byte() >> (7 - self.clk)) & 1 == 1;
                    self.drive(t, Drv::od(bit));
                } else if self.clk == 8 {
                    self.drive(t, Drv::Z);
                    if self.ibi_arb_lost {
                        self.ph = Ph::Skip;
                    } else {
                        self.ph = Ph::IbiAck;
                    }
                }
            }
            Ph::IbiAck => {
                if self.clk == 9 {
                    self.clk = 0;
                    if self.ctl_ack {
                        self.ph = Ph::IbiData;
                        self.ibi_next(t);
                    } else {
                        self.ph = Ph::Skip;
                    }
                }
            }
            Ph::IbiData => {
                if (1..=7).contains(&self.clk) {
                    let bit = (self.tx >> (7 - self.clk)) & 1 == 1;
                    self.drive(t, Drv::pp(bit));
                } else if self.clk == 8 {
                    self.drive(t, Drv::pp(self.tx_t));
                } else if self.clk == 9 {
                    self.clk = 0;
                    self.drive(t, Drv::Z);
                    if self.tx_t && !sda {
                        self.ph = Ph::Skip;
                    } else if self.tx_t {
                        self.ibi_next(t);
                    } else {
                        self.ph = Ph::Skip;
                    }
                }
            }
            Ph::Addr | Ph::Skip | Ph::Idle => {}
        }
    }

    /// Load the next device-driven byte and drive its MSB (called at the fall that starts the byte).
    fn next_read_byte(&mut self, t: Ps) {
        let pec = self.pec_on();
        if self.ccc_get {
            let n = self.ccc_resp.len();
            if self.tx_n < n {
                self.tx = self.ccc_resp[self.tx_n];
                self.tx_n += 1;
                self.tx_t = pec || self.tx_n < n;
            } else {
                // PEC after the response (direct CCC: CRC-8 over the address byte, the code and the response bytes)
                let mut cover = vec![self.addr_byte];
                cover.extend_from_slice(&self.ccc_resp);
                self.tx = sdr_bytes_to_ack(&cover);
                if self.fault == Some(TgtFault::BadPec) {
                    self.tx ^= 0x5A;
                }
                self.tx_t = false;
                self.pec_sent = true;
            }
        } else if pec && self.tx_n >= self.dev.pec_read_len().max(1) {
            let mut cover = vec![self.addr_byte];
            cover.extend_from_slice(&self.frame);
            self.tx = crc8(&cover);
            if self.fault == Some(TgtFault::BadPec) {
                self.tx ^= 0x5A;
            }
            self.tx_t = false;
            self.pec_sent = true;
        } else {
            self.tx = self.dev.rd(t as u64);
            self.frame.push(self.tx);
            self.tx_n += 1;
            self.tx_t = true;
        }
        if self.fault == Some(TgtFault::TAlwaysZero) && self.sdr {
            self.tx_t = false;
        }
        let msb = self.tx & 0x80 != 0;
        self.drive(t, self.data_drv(msb));
    }

    fn sdr_byte_in(&mut self, t: Ps, tbit: bool) {
        let b = self.sh;
        if self.addr_byte == 0xFC && self.ccc_code.is_none() && self.ph == Ph::Wr && self.ccc_direct_pending.is_none() {
            // the byte after 7E / W
        }
        // parity of a controller-written byte
        let bad = tbit != t_bit(b);
        if bad && !self.par_off() {
            if self.dev.parity_error(t as u64) || self.dev.i3c() == false {
                self.prot_err = true;
                if self.fault != Some(TgtFault::ApplyBad) {
                    self.ignore = true;
                    return;
                }
            }
        }
        if self.addr_byte == 0xFC && self.ccc_code.is_none() {
            // CCC code
            self.ccc_code = Some(b);
            self.ccc_payload.clear();
            if b >= 0x80 {
                self.ccc_direct_pending = Some(b);
            }
            return;
        }
        if self.ccc_code.is_some() {
            self.ccc_payload.push(b);
            return;
        }
        self.wbuf.push(b);
        if !self.pec_on() {
            let w = self.wbuf.pop().unwrap_or(0);
            self.dev.wr(t as u64, w);
        }
    }

    // ---------------------------------------------------------------- in-band interrupt
    fn ibi_addr_byte(&self) -> u8 {
        (self.dev.addr7().unwrap_or(0) << 1) | 1
    }

    fn ibi_next(&mut self, t: Ps) {
        let n = self.ibi_data.len();
        if self.ibi_idx < n {
            self.tx = self.ibi_data[self.ibi_idx];
            self.ibi_idx += 1;
            self.tx_t = self.ibi_idx < n;
        } else {
            self.tx = 0;
            self.tx_t = false;
        }
        let msb = self.tx & 0x80 != 0;
        self.drive(t, Drv::pp(msb));
    }

    /// A pending interrupt starts when the bus has been idle for tAVAL (1 us) after a STOP: the device pulls SDA low (START), then arbitrates
    /// with its address and read bit.
    fn maybe_ibi(&mut self, t: Ps, p: Pins) {
        if self.ph != Ph::Idle || !p.scl || !p.sda || self.ibi_sent {
            return;
        }
        let Some(pl) = self.dev.ibi_payload(t as u64) else { return };
        if !self.dev.i3c() {
            return;
        }
        if t < self.idle_since + lim("taval_ps", 1_000_000) {
            return;
        }
        let mut data = vec![0x00u8];
        if self.fault == Some(TgtFault::BadMdb) {
            // defect: the payload byte comes first and the MDB last
            data = pl.clone();
            data.push(0x00);
        } else {
            data.extend_from_slice(&pl);
        }
        self.ibi_data = data.clone();
        self.ibi_idx = 0;
        self.ibi_arb_lost = false;
        self.ibi_sent = true;
        self.ibis.push((t, data));
        // START request: SDA low while SCL is high; the controller then clocks the address
        self.cur = Drv::LOW;
        self.ph = Ph::IbiAddr;
        self.clk = 0;
        self.sh = 0;
        self.prev = Pins { scl: true, sda: false };
        // the address MSB is driven at the first SCL fall (below); SDA stays low until then (the START)
    }
}
