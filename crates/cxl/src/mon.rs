// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Flex Bus link interface monitor: watches the beats of both directions, assembles blocks, and feeds every checker of this crate (Flex Bus training, 68B link layer,
//! ARB/MUX, 256B flits).
//!
//! The link interface (defined here: the specification defines no pin interface between the Flex Bus logical PHY and the link) carries one 32-bit beat per clock per
//! direction: `v` (valid), `k` (block kind: 1 ordered set block of 4 beats, 2 68B frame of 17 beats, 3 256B flit of 64 beats (body, CRC, FEC)), `s` (first beat of a block), `d`.

use crate::armux::*;
use crate::chk256::*;
use crate::flex::*;
use crate::flit68::pid;
use crate::llchk::*;
use crate::report::Reporter;
use crate::tl::{TlCfg, TlChecker};
use crate::rules::Rule;
use periph::Ps;

/// One beat of the link interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Beat {
    pub v: bool,
    pub k: u8,
    pub s: bool,
    pub d: u32,
}

impl Beat {
    pub const IDLE: Beat = Beat { v: false, k: 0, s: false, d: 0 };
}

pub const SDS_SYM0: u8 = 0xE1;
pub const RECOVERY_SYM0: u8 = 0xFE;

/// Words of the Start of Data Stream ordered set (E1h and fifteen 55h, PCIe 128b/130b SDS).
pub fn sds_words() -> [u32; 4] {
    let mut s = [0x55u8; 16];
    s[0] = SDS_SYM0;
    ModTs { sym: s }.words()
}

pub struct Monitor {
    pub flex: FlexChecker,
    pub ll: LlChecker,
    pub am: ArbMuxChecker,
    pub x2: Chk256,
    pub tl: TlChecker,
    /// The CXL.io data link layer of the 68B flits (CXL-DL1 .. DL10).
    pub dll: crate::dllchk::DllChecker,
    /// The 256B flit retry mechanism (CXL-XF15 .. XF19).
    pub rt: crate::chkretry::RetryChecker,
    /// CXL.io configuration / register checkers, fed by the software side of a run ().
    pub io: crate::iochk::IoChecker,
    pub hdm: crate::hdm::HdmChecker,
    pub framing: Reporter,
    framer: [Framer; 2],
    /// Negotiated mode once Phase 2 is seen.
    pub mode: Option<Mode>,
    pub speed_x10: u16,
    pub f256: bool,
    pub lopt: bool,
    cxl_data: [bool; 2],
    blk_start: [Ps; 2],
    last: [Option<(BlockKind, Vec<u32>)>; 2],
    pub flits: [u64; 2],
    pub almps: [u64; 2],
}

impl Monitor {
    pub fn new(ctx: Ctx, dp_caps: u32) -> Monitor {
        Monitor {
            flex: FlexChecker::new(ctx, dp_caps),
            ll: LlChecker::new(LlChkCfg::default()),
            am: ArbMuxChecker::new(false),
            x2: Chk256::new(false),
            tl: TlChecker::new(TlCfg::default()),
            dll: crate::dllchk::DllChecker::new(),
            rt: crate::chkretry::RetryChecker::new(),
            io: crate::iochk::IoChecker::new(),
            hdm: crate::hdm::HdmChecker::new(),
            framing: Reporter::new(),
            framer: [Framer::new(), Framer::new()],
            mode: None,
            speed_x10: 25,
            f256: false,
            lopt: false,
            cxl_data: [false; 2],
            blk_start: [0; 2],
            last: [None, None],
            flits: [0; 2],
            almps: [0; 2],
        }
    }

    /// Link IDE is enabled on the link: mirrors with the test keys decrypt the cachemem flits for the link layer checker and judge CXL-ID1 .. ID4.
    pub fn enable_ide(&mut self, mode: crate::ide::IdeMode) {
        self.ll.ide = [Some(crate::ide::IdeRx::new(mode, 0)), Some(crate::ide::IdeRx::new(mode, 1))];
    }

    /// The set of rule IDs reported by any checker.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = vec![];
        for r in [&self.flex.r, &self.ll.r, &self.am.r, &self.x2.r, &self.tl.r, &self.dll.r, &self.rt.r, &self.io.r, &self.hdm.r, &self.framing] {
            v.extend(r.ids());
        }
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn violations(&self) -> Vec<(Rule, Ps, String)> {
        let mut v = vec![];
        for r in [&self.flex.r, &self.ll.r, &self.am.r, &self.x2.r, &self.tl.r, &self.dll.r, &self.rt.r, &self.io.r, &self.hdm.r, &self.framing] {
            for x in &r.v {
                v.push((x.rule, x.t, x.msg.clone()));
            }
        }
        v
    }

    fn set_now(&mut self, t: Ps) {
        self.flex.r.now = t;
        self.ll.r.now = t;
        self.am.r.now = t;
        self.x2.r.now = t;
        self.tl.r.now = t;
        self.dll.r.now = t;
        self.rt.r.now = t;
        self.io.r.now = t;
        self.hdm.r.now = t;
        self.framing.now = t;
    }

    /// The speed the link reached (units of 0.1 GT/s): called by the port model (the monitor cannot see the LTSSM).
    pub fn l0(&mut self, speed_x10: u16, now: Ps) {
        self.set_now(now);
        self.speed_x10 = speed_x10;
        self.flex.feed(FlexEv::L0(speed_x10));
    }

    pub fn link_up(&mut self, now: Ps) {
        self.set_now(now);
        self.flex.feed(FlexEv::LinkUp);
    }

    pub fn config_idle(&mut self, now: Ps) {
        self.set_now(now);
        self.flex.feed(FlexEv::ConfigIdle(Dir::Dn));
    }

    pub fn tick(&mut self, now: Ps) {
        self.set_now(now);
        self.am.feed(AmEv::Tick);
        self.dll.tick(now);
        self.rt.tick(now);
    }

    /// A beat transmitted by the port that sends in direction `d`.
    pub fn beat(&mut self, d: Dir, b: Beat, now: Ps) -> bool {
        self.set_now(now);
        if b.v && b.s {
            self.blk_start[d.idx()] = now;
        }
        let Some((kind, words)) = self.framer[d.idx()].beat(&mut self.framing, d, if b.v { b.k } else { 0 }, b.s, b.d) else { return false };
        self.last[d.idx()] = Some((kind, words.clone()));
        match kind {
            BlockKind::Os => {
                let ts = ModTs::from_words([words[0], words[1], words[2], words[3]]);
                if ts.sym[0] == COM {
                    self.flex.feed(FlexEv::Ts(d, ts));
                } else if ts.sym[0] == SDS_SYM0 {
                    self.flex.feed(FlexEv::OsBlock(d));
                    if !self.cxl_data[d.idx()] {
                        self.cxl_data[d.idx()] = true;
                        let speed = self.speed_x10;
                        self.flex.feed(FlexEv::CxlTraffic(d, speed));
                    }
                } else {
                    self.flex.feed(FlexEv::OsBlock(d));
                }
            }
            BlockKind::F68 => {
                let mut f = [0u8; 68];
                for (i, w) in words.iter().enumerate() {
                    f[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
                }
                self.flits[d.idx()] += 1;
                let almp = check_frame68(&mut self.framing, d, &f);
                let p = f[0] as u16 | (f[1] as u16) << 8;
                let mut flit = [0u8; 66];
                flit.copy_from_slice(&f[2..]);
                match p {
                    pid::ALMP => {
                        if let Some((bytes, ok)) = almp {
                            self.almps[d.idx()] += 1;
                            self.am.f256 = false;
                            self.am.feed(AmEv::Tx(d, bytes, ok));
                        }
                    }
                    pid::CACHEMEM | pid::CACHEMEM_EDS => {
                        self.am.feed(AmEv::Flit(d, INST_CACHEMEM));
                        self.flex.feed(FlexEv::Flit(d, false, self.speed_x10));
                        self.ll.tx_start = Some(self.blk_start[d.idx()]);
                        self.ll.feed(LlEv::Tx(d, flit));
                        self.ll.tx_start = None;
                        for (dd, m) in std::mem::take(&mut self.ll.msgs) {
                            self.hdm.feed(crate::hdm::HdmEv::Proto(m.kind));
                            self.tl.gpf_quiesce = self.io.gpf_p1_t.is_some();
                            self.tl.feed(dd, &m);
                        }
                    }
                    pid::IO | pid::IO_EDS => {
                        self.am.feed(AmEv::Flit(d, INST_IO));
                        self.flex.feed(FlexEv::Flit(d, true, self.speed_x10));
                        let mut p64 = [0u8; 64];
                        p64.copy_from_slice(&flit[..64]);
                        self.dll.tx(d, &p64, now);
                    }
                    _ => {}
                }
            }
            BlockKind::F256 => {
                let wire = crate::phy256::from_words(&words);
                let body = crate::phy256::body_of(&wire, self.lopt);
                self.flits[d.idx()] += 1;
                self.x2.feed(X2Ev::Wire(d, wire));
                self.rt.tx_start = Some(self.blk_start[d.idx()]);
                let replayed = self.rt.tx(d, &body, now);
                self.rt.tx_start = None;
                let ty = if replayed { 4 } else { body[0] >> 6 };
                match ty {
                    4 => self.x2.feed(X2Ev::Replay(d, body)),
                    0 => self.x2.feed(X2Ev::Flit(d, Src::Nop, body)),
                    1 => {
                        self.am.feed(AmEv::Flit(d, INST_IO));
                        self.flex.feed(FlexEv::Flit(d, true, self.speed_x10));
                        self.x2.feed(X2Ev::Flit(d, Src::Io, body));
                    }
                    2 => {
                        self.am.feed(AmEv::Flit(d, INST_CACHEMEM));
                        self.flex.feed(FlexEv::Flit(d, false, self.speed_x10));
                        self.x2.feed(X2Ev::Flit(d, Src::CacheMem, body));
                        for (dd, m) in std::mem::take(&mut self.x2.msgs) {
                            self.hdm.feed(crate::hdm::HdmEv::Proto(m.kind));
                            self.tl.gpf_quiesce = self.io.gpf_p1_t.is_some();
                            self.tl.feed(dd, &m);
                        }
                    }
                    _ => {
                        self.almps[d.idx()] += 1;
                        self.am.f256 = true;
                        self.x2.feed(X2Ev::Flit(d, Src::Almp, body));
                        let mut a = [0u8; 4];
                        a.copy_from_slice(&body[2..6]);
                        self.am.feed(AmEv::Tx(d, a, true));
                    }
                }
            }
        }
        true
    }

    /// The block that just completed in direction  was delivered to the receiver (: it failed the receiver's CRC check).
    pub fn delivered(&mut self, d: Dir, corrupted: bool, now: Ps) {
        self.set_now(now);
        let Some((kind, words)) = self.last[d.idx()].take() else { return };
        match kind {
            BlockKind::F68 => {
                let mut f = [0u8; 68];
                for (i, w) in words.iter().enumerate() {
                    f[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
                }
                let p = f[0] as u16 | (f[1] as u16) << 8;
                let mut flit = [0u8; 66];
                flit.copy_from_slice(&f[2..]);
                match p {
                    pid::CACHEMEM | pid::CACHEMEM_EDS => self.ll.feed(LlEv::Rx(d, if corrupted || !crate::flit68::crc_ok(&flit) { None } else { Some(flit) })),
                    pid::IO | pid::IO_EDS => {
                        // the channel flips bit 7 of beat 5 of a corrupted frame (`HostSide::step`): byte 20 of the frame, byte 18 of the flit payload
                        let mut p64 = [0u8; 64];
                        p64.copy_from_slice(&flit[..64]);
                        if corrupted {
                            p64[18] ^= 0x80;
                        }
                        self.dll.rx(d, &p64, now);
                    }
                    pid::ALMP if !corrupted => {
                        let mut a = [0u8; 4];
                        a.copy_from_slice(&f[2..6]);
                        self.am.feed(AmEv::Rx(d, a, true));
                    }
                    _ => {}
                }
            }
            BlockKind::F256 => {
                {
                    // the receiver's view of the flit: invalid (CRC bad after the FEC) when the transmitter sent a bad CRC or the channel made the corruption uncorrectable
                    let wire = crate::phy256::from_words(&words);
                    let (rx, body) = crate::phy256::unwire(&wire, self.lopt);
                    let valid = !corrupted && !matches!(rx, crate::phy256::Rx::Bad);
                    self.rt.rx(d, if valid { Some(&body) } else { None }, now);
                }
                if words[0] & 0xC0 == 0xC0 && !corrupted {
                    let a = (words[0] >> 16).to_le_bytes();
                    let mut x = [0u8; 4];
                    x[0] = a[0];
                    x[1] = a[1];
                    x[2] = words[1].to_le_bytes()[0];
                    x[3] = words[1].to_le_bytes()[1];
                    self.am.feed(AmEv::Rx(d, x, true));
                }
            }
            BlockKind::Os => {}
        }
    }

    pub fn set_mode(&mut self, m: Mode) {
        self.mode = Some(m);
        self.f256 = m.flit.is_256();
        self.lopt = m.flit == FlitMode::Lopt256;
        self.am.f256 = self.f256;
        self.tl.cfg.f256 = self.f256;
        self.x2 = Chk256::new(self.lopt);
        self.x2.r.now = self.flex.r.now;
        self.rt = crate::chkretry::RetryChecker::new();
    }
}
