// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UHS-II link and transaction layer (UHS-II Simplified Addendum 1.02) at the link symbol interface: the symbol stream of one Lane per
//! direction (D0 host to device, D1 device to host), framed packets (SOP, header, payload, CRC16, EOP), CCMD / DCMD / RES / DATA / MSG packet
//! formats, PHY wakeup (EIDL, STB.L, SYN), device initialisation by CCMD (ENUMERATE, CFG_REG access), flow control MSGs (FCREQ / FCRDY / STAT),
//! data bursts and GO_DORMANT_STATE.
//!
//! The addendum's symbol tables (Table 5-1, 5-2), the 8b/10b encoding and the framing figures are NOT in the Simplified Addendum (sections 5.2.2,
//! 5.2.6, 5.2.7, 4.4 and 4.5 are "a blank in the Simplified Addendum", checked on the rendered pages: `docs/ref/sdx/uhs2-figures.md`): the code points
//! of the link symbols below and the CRC16 polynomial (CCITT, as the SD bus) are "defined here" (`docs/ref/sdx/README.md`); 8b/10b coding and the
//! electrical layer (chapter 4) are not modelled. The register address map, the CFG_REG map, the native command table and the DLSM arcs ARE tables /
//! figures of the Addendum and live in [`crate::uhs2_tab`].

use crate::fault::UFault;
use periph::Ps;
use std::collections::VecDeque;

/// One symbol time (defined here: 25 ns, 40 Msymbol/s, i.e. 400 Mbit/s of 8b/10b coded Lane at the bottom of range A).
pub const SYM_PS: Ps = 25_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sym {
    /// Link symbol (K code) instead of a data byte.
    pub k: bool,
    pub d: u8,
}

impl Sym {
    pub const EIDL: Sym = Sym { k: true, d: 0x00 };
    pub const STBL: Sym = Sym { k: true, d: 0x01 };
    pub const STBH: Sym = Sym { k: true, d: 0x02 };
    pub const SYN: Sym = Sym { k: true, d: 0x03 };
    pub const LIDL: Sym = Sym { k: true, d: 0x04 };
    pub const SOP: Sym = Sym { k: true, d: 0x05 };
    pub const EOP: Sym = Sym { k: true, d: 0x06 };
    pub fn data(d: u8) -> Sym {
        Sym { k: false, d }
    }
}

pub fn crc16(b: &[u8]) -> u16 {
    periph::sd::crc::crc16(b)
}

/// SOP, bytes, CRC16, EOP.
pub fn frame(bytes: &[u8], bad_crc: bool) -> Vec<Sym> {
    let mut v = vec![Sym::SOP];
    v.extend(bytes.iter().map(|&b| Sym::data(b)));
    let c = crc16(bytes) ^ u16::from(bad_crc);
    v.push(Sym::data((c >> 8) as u8));
    v.push(Sym::data(c as u8));
    v.push(Sym::EOP);
    v
}

// ------------------------------------------------------------------------------------------------------------------ packets

pub const TYP_CCMD: u8 = 0;
pub const TYP_DCMD: u8 = 1;
pub const TYP_RES: u8 = 2;
pub const TYP_DATA: u8 = 3;
pub const TYP_MSG: u8 = 7;

pub fn hdr(np: bool, typ: u8, did: u8, sid: u8) -> [u8; 2] {
    [u8::from(np) << 7 | (typ & 7) << 4 | (did & 15), (sid & 15) << 4]
}

/// IOADR of the registers: Table 6-1 (I/O Address Space Map, PDF page 56): CFG_REG 000h .. 0FFh, CMD_REG 200h .. 2FFh (round 1 had CMD_BASE = 100h
/// "defined here", which is INT_REG in Table 6-1: corrected). The CMD_REG offsets are Table 6-20.
pub const CFG_BASE: u16 = crate::uhs2_tab::CFG_BASE;
pub const CMD_BASE: u16 = crate::uhs2_tab::CMD_BASE;
pub const CMD_FULL_RESET: u16 = CMD_BASE;
pub const CMD_GO_DORMANT: u16 = CMD_BASE + 1;
pub const CMD_DEVICE_INIT: u16 = CMD_BASE + 2;
pub const CMD_ENUMERATE: u16 = CMD_BASE + 3;
pub const CMD_TRANS_ABORT: u16 = CMD_BASE + 4;

pub fn ccmd(did: u8, sid: u8, write: bool, plen: u8, ioadr: u16, payload: &[u8]) -> Vec<u8> {
    let h = hdr(true, TYP_CCMD, did, sid);
    let mut v = vec![h[0], h[1], u8::from(write) << 7 | (plen & 3) << 4 | ((ioadr >> 8) & 15) as u8, ioadr as u8];
    v.extend_from_slice(payload);
    v
}

pub fn dcmd(did: u8, sid: u8, write: bool, dadr: u32, tlen: u32) -> Vec<u8> {
    let h = hdr(true, TYP_DCMD, did, sid);
    // TMODE: FD (DM = 0), length specified (LM = 1), block mode (TLUM = 0), DAM = 0
    let mut v = vec![h[0], h[1], u8::from(write) << 7 | 0b0100 << 3, 0];
    v.extend_from_slice(&dadr.to_be_bytes());
    v.extend_from_slice(&tlen.to_be_bytes());
    v
}

/// RES (NACK = 0): echo back bytes 2 (bits 6:0) and 3 of the command.
pub fn res(did: u8, sid: u8, cmd: &[u8], payload: &[u8]) -> Vec<u8> {
    let h = hdr(true, TYP_RES, did, sid);
    let mut v = vec![h[0], h[1], cmd[2] & 0x7f, cmd[3]];
    v.extend_from_slice(payload);
    v
}

pub fn nack(did: u8, sid: u8, ecode: u8) -> Vec<u8> {
    let h = hdr(true, TYP_RES, did, sid);
    vec![h[0], h[1], 0x80 | (ecode & 7) << 4, 0]
}

pub fn data_pkt(did: u8, sid: u8, payload: &[u8]) -> Vec<u8> {
    let h = hdr(true, TYP_DATA, did, sid);
    let mut v = vec![h[0], h[1]];
    v.extend_from_slice(payload);
    v
}

pub const IDX_FCREQ: u8 = 0;
pub const IDX_FCRDY: u8 = 1;
pub const IDX_STAT: u8 = 2;

pub fn msg(did: u8, sid: u8, ctg: u8, idx: u8, code: u8) -> Vec<u8> {
    let h = hdr(true, TYP_MSG, did, sid);
    vec![h[0], h[1], (ctg & 7) << 5 | (idx & 15), code]
}

/// The MSG as sent: the same packet twice, no gap.
pub fn msg_frames(bytes: &[u8], once: bool) -> Vec<Sym> {
    let mut v = frame(bytes, false);
    if !once {
        v.extend(frame(bytes, false));
    }
    v
}

// ------------------------------------------------------------------------------------------------------------------ frame receiver

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rx {
    /// A complete frame: bytes without CRC, CRC good, first symbol time, EOP time.
    Frame { bytes: Vec<u8>, crc_ok: bool, t0: Ps, t1: Ps },
    /// A framing violation (a K symbol other than EOP inside a frame, a frame that is too short).
    Bad { t: Ps, msg: &'static str },
}

#[derive(Default)]
pub struct FrameRx {
    buf: Option<(Vec<u8>, Ps)>,
}

impl FrameRx {
    pub fn feed(&mut self, t: Ps, s: Sym) -> Option<Rx> {
        match (&mut self.buf, s) {
            (None, Sym::SOP) => {
                self.buf = Some((Vec::new(), t));
                None
            }
            (None, _) => None,
            (Some((b, _)), x) if !x.k => {
                b.push(x.d);
                None
            }
            (Some(_), Sym::EOP) => {
                let (b, t0) = self.buf.take().expect("buf");
                if b.len() < 4 {
                    return Some(Rx::Bad { t, msg: "frame shorter than header + CRC16" });
                }
                let (body, c) = b.split_at(b.len() - 2);
                let crc_ok = crc16(body) == u16::from(c[0]) << 8 | u16::from(c[1]);
                Some(Rx::Frame { bytes: body.to_vec(), crc_ok, t0, t1: t })
            }
            (Some(_), _) => {
                self.buf = None;
                Some(Rx::Bad { t, msg: "link symbol inside a frame" })
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------ device

pub const CAPS: [u8; 8] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
pub const BLOCK: usize = 64;

/// Per-symbol-slot clock of the time driven models: a slot boundary is crossed when `t / SYM_PS` advances; the receiver samples the symbol that
/// was on the line at the evaluation before the boundary.
#[derive(Default)]
pub struct SlotClock {
    idx: Option<u64>,
    prev: Option<Sym>,
    cur: Option<Sym>,
}

impl SlotClock {
    /// Feed an evaluation; returns the sample to process when a boundary was crossed.
    pub fn tick(&mut self, t: Ps, rx: Sym) -> Option<Sym> {
        let i = t / SYM_PS;
        let out = if self.idx.is_some_and(|x| x != i) { Some(self.cur.unwrap_or(Sym::EIDL)) } else { None };
        if self.idx != Some(i) {
            self.prev = self.cur;
            self.idx = Some(i);
        }
        self.cur = Some(rx);
        let _ = self.prev;
        out
    }
}

pub struct Uhs2Dev {
    pub fault: UFault,
    rx: FrameRx,
    tx: VecDeque<Sym>,
    active: bool,
    node: u8,
    dormant: bool,
    seen_stbl: bool,
    t_now: Ps,
    clk: SlotClock,
    cur_out: Sym,
    mem: Vec<u8>,
    burst: Option<(u32, bool)>,
    fired: bool,
    pub sent_dormant_frame: bool,
    /// The data link state machine (Figure 5-15).
    pub dlsm: crate::uhs2_tab::Dlsm,
    /// The Generic Capabilities register (read only: a write is acknowledged and ignored).
    caps: [u8; 8],
    /// Config Completion (Generic Settings register bit 63).
    cc: bool,
}

impl Uhs2Dev {
    pub fn new(fault: UFault) -> Uhs2Dev {
        Uhs2Dev {
            fault,
            rx: FrameRx::default(),
            tx: VecDeque::new(),
            active: false,
            node: 15,
            dormant: false,
            seen_stbl: false,
            t_now: 0,
            clk: SlotClock::default(),
            cur_out: Sym::EIDL,
            mem: (0..4096u32).map(|i| (i * 7 + 1) as u8).collect(),
            burst: None,
            fired: false,
            sent_dormant_frame: false,
            dlsm: crate::uhs2_tab::Dlsm::Dormant,
            caps: CAPS,
            cc: false,
        }
    }

    fn hit(&mut self, f: UFault) -> bool {
        self.fault == f && !std::mem::replace(&mut self.fired, true)
    }

    fn send(&mut self, v: Vec<Sym>) {
        self.tx.extend(v);
    }

    /// One evaluation: the host's symbol on D0 in, the device's symbol on D1 out.
    pub fn eval(&mut self, t: Ps, rx: Sym) -> Sym {
        self.t_now = t;
        if let Some(s) = self.clk.tick(t, rx) {
            self.slot(t, s);
        }
        self.cur_out
    }

    fn slot(&mut self, t: Ps, s: Sym) {
        if s == Sym::STBL && !self.seen_stbl {
            self.seen_stbl = true;
            self.dormant = false;
            self.tx.clear();
            // answer the wakeup: STB.L then SYN
            self.send(vec![Sym::STBL, Sym::SYN, Sym::SYN, Sym::SYN, Sym::SYN]);
            self.active = true;
            // PHY initialisation: Dormant -> Wakeup; Wakeup -> Config when the device's SYN burst is out (Figure 5-15, 3.5.1); a device whose
            // Config Completion is still 1 (Figure 6-15) goes straight to Active
            self.dlsm = crate::uhs2_tab::Dlsm::Wakeup;
        }
        if self.dlsm == crate::uhs2_tab::Dlsm::Wakeup && self.tx.is_empty() {
            self.dlsm = if self.cc { crate::uhs2_tab::Dlsm::Active } else { crate::uhs2_tab::Dlsm::Config };
        }
        if s == Sym::STBH {
            self.seen_stbl = false;
            self.active = false;
        }
        if s == Sym::EIDL {
            self.seen_stbl = false;
        }
        if let Some(Rx::Frame { bytes, crc_ok, .. }) = self.rx.feed(t, s)
            && crc_ok {
                self.on_frame(&bytes);
            }
        self.cur_out = match self.tx.pop_front() {
            Some(x) => x,
            None if self.active => Sym::LIDL,
            None => Sym::EIDL,
        };
        if self.dormant && !self.tx.is_empty() && self.cur_out != Sym::STBH && self.fault == UFault::DormantTraffic {
            self.sent_dormant_frame = true;
        }
    }

    fn sid(&self) -> u8 {
        if self.fault == UFault::EnumWrongSid { 15 } else { self.node }
    }

    fn on_frame(&mut self, b: &[u8]) {
        let (typ, did, sid) = ((b[0] >> 4) & 7, b[0] & 15, b[1] >> 4);
        if b[0] >> 7 == 0 {
            return;
        }
        match typ {
            TYP_CCMD if b.len() >= 4 => self.on_ccmd(b, did, sid),
            TYP_DCMD if b.len() >= 12 => self.on_dcmd(b, sid),
            TYP_DATA => {
                if let Some((n, true)) = self.burst {
                    let n = n.saturating_sub(1);
                    self.burst = Some((n, true));
                    if n == 0 {
                        let stat = msg(0, self.sid(), 0, IDX_STAT, 0);
                        self.send(msg_frames(&stat, self.fault == UFault::MsgNotDup));
                        self.burst = None;
                    }
                }
            }
            TYP_MSG if b.len() == 4 && (b[2] & 15) == IDX_FCRDY => {
                // the host is ready to receive: send the DATA burst of a read
                if let Some((n, false)) = self.burst {
                    for i in 0..n {
                        let off = (i as usize * BLOCK) % (self.mem.len() - BLOCK);
                        let p = data_pkt(0, self.sid(), &self.mem[off..off + BLOCK]);
                        self.send(frame(&p, false));
                    }
                    let stat = msg(0, self.sid(), 0, IDX_STAT, 0);
                    self.send(msg_frames(&stat, false));
                    self.burst = None;
                }
            }
            _ => {}
        }
    }

    fn on_ccmd(&mut self, b: &[u8], did: u8, sid: u8) {
        let (write, plen, ioadr) = (b[2] >> 7 != 0, (b[2] >> 4) & 3, (u16::from(b[2] & 15) << 8) | u16::from(b[3]));
        let bcast = did == sid;
        let me = if bcast { 0 } else { sid };
        let pl = &b[4..];
        match (write, ioadr) {
            (true, CMD_ENUMERATE) if pl.len() >= 4 => {
                self.node = pl[0] & 15;
                let r = res(0, self.sid(), b, &[]);
                self.send(frame(&r, false));
            }
            (true, CMD_DEVICE_INIT) => {
                // DEVICE_INIT is accepted in the Config state only (6.2.6): any other state treats it as an illegal command
                let ok = self.dlsm == crate::uhs2_tab::Dlsm::Config || self.hit(UFault::InitInActive);
                let r = if ok { res(me, self.sid(), b, &[]) } else { nack(me, self.sid(), 3) };
                self.send(frame(&r, false));
            }
            (true, a) if crate::uhs2_tab::cfg_reg(a).is_some_and(|c| !c.writable) && (a < 0x0e || (0x40..=0x41).contains(&a)) => {
                // a P2P write to a register whose Attrib is RO / HwInit: RES with NACK = 0, the value is not changed (6.2.9.2)
                if self.hit(UFault::RoWriteApplied) && pl.len() >= 8 {
                    self.caps.copy_from_slice(&pl[..8]);
                }
                let r = if self.fault == UFault::RoWriteNack { nack(me, self.sid(), 2) } else { res(me, self.sid(), b, &[]) };
                self.send(frame(&r, false));
            }
            (true, CMD_GO_DORMANT) => {
                let mut r = res(me, self.sid(), b, &[]);
                if self.hit(UFault::ResEchoWrong) {
                    r[3] ^= 0x01;
                }
                self.send(frame(&r, false));
                // the Lanes go through STB.H to EIDL
                self.send(vec![Sym::LIDL, Sym::STBH]);
                self.dormant = true;
                self.active = false;
                self.seen_stbl = false;
                self.dlsm = crate::uhs2_tab::Dlsm::Dormant;
                if self.fault == UFault::DormantTraffic {
                    self.send(frame(&res(me, self.sid(), b, &[]), false));
                }
            }
            (false, a) if a < 0x042 => {
                let off = ((a - CFG_BASE) as usize * 4) % 8;
                let n = [0usize, 4, 8, 16][plen as usize];
                let mut p: Vec<u8> = (0..n).map(|i| self.caps[(off + i) % 8]).collect();
                if plen == 0 {
                    p.clear();
                }
                let r = res(me, self.sid(), b, &p);
                self.send(frame(&r, false));
            }
            (true, a) if (0x008..0x00E).contains(&a) => {
                // Generic Settings (008h / 009h): bit 63 is Config Completion, the first payload byte of the DWORD at IOADR 009h is bits 63:56 (Figure 6-6)
                let first = if a == 0x008 && pl.len() >= 8 { Some(pl[4]) } else if a == 0x009 && !pl.is_empty() { Some(pl[0]) } else { None };
                if let Some(f) = first {
                    self.cc = f & 0x80 != 0;
                    if self.cc && self.dlsm == crate::uhs2_tab::Dlsm::Config {
                        self.dlsm = crate::uhs2_tab::Dlsm::Active;
                    }
                }
                let r = res(me, self.sid(), b, &[]);
                self.send(frame(&r, false));
            }
            (true, CMD_TRANS_ABORT) => {
                let r = res(me, self.sid(), b, &[]);
                self.send(frame(&r, false));
                self.burst = None;
            }
            _ => {
                let e = if self.hit(UFault::NackEcodeReserved) { 0 } else { 3 };
                let r = nack(me, self.sid(), e);
                self.send(frame(&r, false));
            }
        }
        let _ = (pl, plen);
    }

    fn on_dcmd(&mut self, b: &[u8], _sid: u8) {
        let write = b[2] >> 7 != 0;
        let tlen = u32::from_be_bytes([b[8], b[9], b[10], b[11]]);
        let r = res(0, self.sid(), b, &[]);
        self.send(frame(&r, false));
        if write {
            // flow control: ready to receive DATA
            self.burst = Some((tlen, true));
            let m = msg(0, self.sid(), if self.fault == UFault::MsgCtgReserved { 1 } else { 0 }, IDX_FCRDY, 0);
            self.send(msg_frames(&m, false));
        } else {
            // the device announces the burst (FCREQ); the host answers FCRDY
            self.burst = Some((tlen, false));
            let m = msg(0, self.sid(), 0, IDX_FCREQ, 0);
            self.send(msg_frames(&m, false));
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------ host

#[derive(Clone, Debug)]
pub enum Act {
    /// Lane idle (EIDL) for this long.
    Eidl(Ps),
    /// STB.L, SYN x n, then LIDL: the wakeup.
    Wake,
    /// Send symbols.
    Syms(Vec<Sym>),
    /// Frame (bytes, bad CRC).
    Frame(Vec<u8>, bool),
    /// Idle (LIDL) symbols while waiting for the device.
    Wait(u32),
}

pub struct Uhs2Host {
    pub fault: UFault,
    pub acts: VecDeque<Act>,
    q: VecDeque<Sym>,
    t_until: Ps,
    clk: SlotClock,
    rx: FrameRx,
    pub frames: Vec<Vec<u8>>,
    cur: Sym,
    pub done: bool,
    /// Time jump requested (ps) while the lane idles for a long EIDL.
    pub jump: Ps,
    active: bool,
    fcrdy_seen: bool,
}

impl Uhs2Host {
    pub fn new(fault: UFault) -> Uhs2Host {
        Uhs2Host::seeded(fault, 0)
    }

    /// A host whose waits between packets (and the later EIDL) are drawn from `seed` (0: the fixed script); see `crate::seed`.
    pub fn seeded(fault: UFault, seed: u64) -> Uhs2Host {
        let mut h = Uhs2Host {
            fault,
            acts: VecDeque::new(),
            q: VecDeque::new(),
            t_until: 0,
            clk: SlotClock::default(),
            rx: FrameRx::default(),
            frames: Vec::new(),
            cur: Sym::EIDL,
            done: false,
            jump: 0,
            active: false,
            fcrdy_seen: false,
        };
        h.script(seed);
        h
    }

    /// The scenario: power-up EIDL, wakeup, ENUMERATE, CFG_REG read and write, a write burst, a read burst, GO_DORMANT_STATE, EIDL, wakeup again,
    /// a CFG_REG read after the wakeup.
    fn script(&mut self, seed: u64) {
        let f = self.fault;
        let mut rng = crate::seed::Rng::new(seed);
        let mut jit = move |n: u32| if seed == 0 { n } else { n + rng.below(30) as u32 };
        let a = &mut self.acts;
        a.push_back(Act::Eidl(100_000_000_000 + 200_000_000));
        a.push_back(Act::Wake);
        a.push_back(Act::Wait(jit(40)));
        // Device Initialization (Figure 3-11): DEVICE_INIT in the Config state, then Enumeration
        let mut init_cmd = ccmd(0, 0, true, 1, CMD_DEVICE_INIT, &[0, 0, 0, 0]);
        if f == UFault::PlenWrong {
            init_cmd = ccmd(0, 0, true, 0, CMD_DEVICE_INIT, &[]);
        }
        a.push_back(Act::Frame(init_cmd, false));
        a.push_back(Act::Wait(jit(40)));
        let mut enumerate = ccmd(0, 0, true, 1, CMD_ENUMERATE, &[1, 15, 0, 0]);
        if f == UFault::P2pEnumerate {
            enumerate = ccmd(1, 0, true, 1, CMD_ENUMERATE, &[1, 15, 0, 0]);
        }
        if f == UFault::HdrTypReserved {
            enumerate[0] = (enumerate[0] & !0x70) | 4 << 4;
        }
        a.push_back(Act::Frame(enumerate, false));
        a.push_back(Act::Wait(jit(40)));
        // CFG_REG capabilities read: 8 bytes
        let mut rd = ccmd(1, 0, false, 2, CFG_BASE, &[]);
        if f == UFault::Broadcast {
            rd = dcmd(0, 0, false, 0, 1);
        }
        a.push_back(Act::Frame(rd.clone(), false));
        a.push_back(Act::Wait(jit(40)));
        // a write to the Generic Capabilities register (RO): RES with NACK = 0, the value is unchanged (read again)
        a.push_back(Act::Frame(ccmd(1, 0, true, 2, CFG_BASE, &[0xff; 8]), false));
        a.push_back(Act::Wait(jit(40)));
        a.push_back(Act::Frame(rd, false));
        a.push_back(Act::Wait(jit(40)));
        // CFG_REG settings write: 8 bytes
        let mut wr = ccmd(1, 0, true, 2, 0x008, &[1, 2, 3, 4, 5, 6, 7, 8]);
        if f == UFault::CcmdLenMismatch {
            wr = ccmd(1, 0, true, 1, 0x008, &[1, 2, 3, 4, 5, 6, 7, 8]);
        }
        a.push_back(Act::Frame(wr, false));
        a.push_back(Act::Wait(jit(40)));
        // Config Completion = 1 (bit 63 of the Generic Settings register): Config -> Active; a DEVICE_INIT now is an illegal command (NACK)
        a.push_back(Act::Frame(ccmd(1, 0, true, 2, 0x008, &[0, 0, 0, 0, 0x80, 0, 0, 0]), false));
        a.push_back(Act::Wait(jit(40)));
        a.push_back(Act::Frame(ccmd(0, 0, true, 1, CMD_DEVICE_INIT, &[0, 0, 0, 0]), false));
        a.push_back(Act::Wait(jit(40)));
        if f == UFault::BadCrc {
            a.push_back(Act::Frame(ccmd(1, 0, false, 1, CFG_BASE, &[]), true));
            a.push_back(Act::Wait(jit(40)));
        }
        if f == UFault::FramingInside {
            let mut v = frame(&ccmd(1, 0, false, 1, CFG_BASE, &[]), false);
            v.insert(3, Sym::LIDL);
            a.push_back(Act::Syms(v));
            a.push_back(Act::Wait(jit(40)));
        }
        // write burst: DCMD, wait for the device's FCRDY, DATA x 2
        a.push_back(Act::Frame(dcmd(1, 0, true, 0x100, 2), false));
        if f == UFault::DataBeforeFcrdy {
            a.push_back(Act::Frame(data_pkt(1, 0, &[0x5a; BLOCK]), false));
        }
        a.push_back(Act::Wait(jit(60)));
        a.push_back(Act::Frame(data_pkt(1, 0, &[0x11; BLOCK]), false));
        a.push_back(Act::Frame(data_pkt(1, 0, &[0x22; BLOCK]), false));
        a.push_back(Act::Wait(jit(60)));
        // read burst: DCMD, the device's FCREQ, our FCRDY, the device's DATA and STAT
        a.push_back(Act::Frame(dcmd(1, 0, false, 0x200, 2), false));
        a.push_back(Act::Wait(jit(60)));
        a.push_back(Act::Frame(msg(1, 0, 0, IDX_FCRDY, 0), false));
        a.push_back(Act::Frame(msg(1, 0, 0, IDX_FCRDY, 0), false));
        a.push_back(Act::Wait(jit(400)));
        // a command the device does not know: RES (NACK = 1)
        a.push_back(Act::Frame(ccmd(1, 0, true, 1, 0x2F0, &[0, 0, 0, 0]), false));
        a.push_back(Act::Wait(jit(60)));
        // dormant: GO_DORMANT_STATE (HBR = 0), EIDL, wakeup, CFG_REG read
        a.push_back(Act::Frame(ccmd(1, 0, true, 1, CMD_GO_DORMANT, &[0, 0, 0, 0]), false));
        a.push_back(Act::Wait(jit(60)));
        a.push_back(Act::Syms(vec![Sym::STBH]));
        let eidl = if f == UFault::EidlShort { 150_000_000 } else { 200_000_000 };
        a.push_back(Act::Eidl(eidl));
        a.push_back(Act::Wake);
        a.push_back(Act::Wait(jit(40)));
        a.push_back(Act::Frame(ccmd(1, 0, false, 2, CFG_BASE, &[]), false));
        a.push_back(Act::Wait(jit(80)));
    }

    pub fn eval(&mut self, t: Ps, rx: Sym) -> Sym {
        if let Some(s) = self.clk.tick(t, rx) {
            self.slot(t, s);
        }
        self.cur
    }

    fn slot(&mut self, t: Ps, s: Sym) {
        if let Some(Rx::Frame { bytes, crc_ok: true, .. }) = self.rx.feed(t, s) {
            self.frames.push(bytes);
        }
        self.cur = if let Some(x) = self.q.pop_front() {
            x
        } else if t < self.t_until {
            if self.active { Sym::LIDL } else { Sym::EIDL }
        } else {
            match self.acts.pop_front() {
                Some(Act::Eidl(ps)) => {
                    self.active = false;
                    self.t_until = t + ps;
                    self.jump = ps.saturating_sub(SYM_PS);
                    Sym::EIDL
                }
                Some(Act::Wake) => {
                    self.q.extend([Sym::SYN, Sym::SYN, Sym::SYN, Sym::SYN, Sym::SYN, Sym::SYN, Sym::SYN, Sym::SYN]);
                    self.active = true;
                    Sym::STBL
                }
                Some(Act::Syms(v)) => {
                    self.q.extend(v);
                    self.q.pop_front().unwrap_or(Sym::LIDL)
                }
                Some(Act::Frame(b, bad)) => {
                    self.q.extend(frame(&b, bad));
                    self.q.pop_front().unwrap_or(Sym::LIDL)
                }
                Some(Act::Wait(n)) => {
                    self.t_until = t + Ps::from(n) * SYM_PS;
                    if self.active { Sym::LIDL } else { Sym::EIDL }
                }
                None => {
                    self.done = true;
                    if self.active { Sym::LIDL } else { Sym::EIDL }
                }
            }
        };
        let _ = self.fcrdy_seen;
    }

    /// Scoreboard: the frames the device answered with.
    pub fn check(&self) -> Vec<String> {
        let mut e = Vec::new();
        let res_n = self.frames.iter().filter(|f| (f[0] >> 4) & 7 == TYP_RES).count();
        let datas = self.frames.iter().filter(|f| (f[0] >> 4) & 7 == TYP_DATA).count();
        if self.fault == UFault::None {
            // DEVICE_INIT, ENUMERATE, CFG read, RO write, CFG read, CFG write, Config Completion write, DEVICE_INIT in Active (NACK), DCMD write, DCMD read,
            // unknown command (NACK), GO_DORMANT, CFG read after the wakeup
            if res_n != 13 {
                e.push(format!("expected 13 RES, got {res_n}"));
            }
            let caps_reads: Vec<&Vec<u8>> = self.frames.iter().filter(|f| (f[0] >> 4) & 7 == TYP_RES && f.len() == 12).collect();
            if caps_reads.len() < 2 || caps_reads[0][4..] != caps_reads[1][4..] {
                e.push("Generic Capabilities changed by a write".into());
            }
            if datas != 2 {
                e.push(format!("expected 2 DATA from the read burst, got {datas}"));
            }
            let cfg = self.frames.iter().find(|f| (f[0] >> 4) & 7 == TYP_RES && f.len() == 12);
            if cfg.is_none_or(|f| f[4..] != CAPS) {
                e.push("CFG_REG capabilities payload".into());
            }
        }
        e
    }
}

/// The synchronous bench: host and device stepped one symbol slot at a time (time jumps skip the long idle times).
pub fn bench(host_fault: UFault, dev_fault: UFault, on_slot: impl FnMut(Ps, Sym, Sym)) -> (Vec<String>, Ps) {
    bench_seeded(host_fault, dev_fault, 0, on_slot)
}

/// [`bench`] with a seeded host script.
pub fn bench_seeded(host_fault: UFault, dev_fault: UFault, seed: u64, mut on_slot: impl FnMut(Ps, Sym, Sym)) -> (Vec<String>, Ps) {
    let mut h = Uhs2Host::seeded(host_fault, seed);
    let mut d = Uhs2Dev::new(dev_fault);
    let (mut hs, mut ds) = (Sym::EIDL, Sym::EIDL);
    let mut t: Ps = 0;
    for _ in 0..2_000_000 {
        let nh = h.eval(t, ds);
        let nd = d.eval(t, hs);
        hs = nh;
        ds = nd;
        on_slot(t, hs, ds);
        t += SYM_PS;
        if h.jump > 0 {
            t += h.jump;
            h.jump = 0;
        }
        if h.done {
            break;
        }
    }
    (h.check(), t)
}
