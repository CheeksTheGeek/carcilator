// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A CXL port (host root port / Downstream Port, or device / Upstream Port) at the Flex Bus link interface: link training, ARB/MUX, the CXL.cachemem link layer of the
//! negotiated flit mode and a CXL.io transaction stream. The same model is the host side of the Carcilator runs and the device side of the back-to-back tests.

use crate::armux::*;
use crate::flex::*;
use crate::flit256::{self, BODY};
use crate::flit68::{self, pid};
use crate::ll::{Ll, LlCfg};
use crate::mon::*;
use pcie_flit::tlp::FmTlp;
use periph::Ps;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum St {
    Train,
    /// Configuration.Idle reached: waiting at 2.5 GT/s.
    Idle(u32),
    /// Speed change.
    Speed(u32),
    Sds,
    Data,
    /// Negotiation ended without CXL mode.
    NoCxl,
    Detect,
}

/// Events for the monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PEv {
    ConfigIdle,
    L0(u16),
    LinkUp,
    Mode(Mode),
    Vlsm(Dir, u8, Vlsm),
    Detect,
}

#[derive(Clone)]
pub struct PortCfg {
    pub role: Dir,
    pub caps: u32,
    pub ctx: Ctx,
    /// Idle beats before the Downstream Port starts training.
    pub start_delay: u32,
    /// Beats at 2.5 GT/s in L0 and in the speed change (defined here).
    pub l0_beats: u32,
    pub speed_beats: u32,
    pub ll: LlCfg,
    pub rx_credits: [u32; 12],
    pub faults: crate::flex::FlexFaults,
    /// Link IDE for CXL.cachemem in 68B Flit mode (both ends must enable it): `Some(mode)`.
    pub ide: Option<crate::ide::IdeMode>,
}

impl PortCfg {
    pub fn new(role: Dir, caps: u32, ctx: Ctx) -> PortCfg {
        PortCfg { role, caps, ctx, start_delay: 8, l0_beats: 64, speed_beats: 32, ll: LlCfg::new(role), rx_credits: [16; 12], faults: FlexFaults::default(), ide: None }
    }
}

/// Fault knobs of the endpoints the port creates when the flit mode is known (set before the link comes up).
#[derive(Clone, Debug, Default)]
pub struct PortFaults {
    pub ide: crate::ide::IdeTxFaults,
    /// Not a fault: ask for a key refresh (IDE.Start with a new key) after this many cachemem frames were sent.
    pub ide_refresh_after: Option<u64>,
    pub am: crate::armux::AmFaults,
    pub ll: crate::ll::LlFaults,
    pub l2: crate::flit256::L2Faults,
    pub dll: crate::iodll::DllFaults,
    pub retry: crate::retry256::RetryFaults,
    /// The second byte of the Protocol ID of a CXL.cachemem frame differs from the first (FL12).
    pub proto_id_half: bool,
    /// A bit of the first CRC byte of every 256B flit is wrong (the FEC covers the wrong CRC): XF13.
    pub crc256_bit: bool,
    /// The FEC of every 256B flit has a wrong bit: XF14.
    pub fec256_bit: bool,
    /// The CRC of a 256B flit is inverted: legal containment (6.2.3.2), a clean run with the containment counter positive.
    pub crc256_invert: bool,
    /// Testbench ordering knob (not a fault): after the link layer is ready (SDS sent) this port transmits nothing for this many ps, so a peer that speaks first wins the
    /// race deterministically (CXL-AM4 on the wire).
    pub hold_ps: u64,
}

pub struct Port {
    pub pf: PortFaults,
    /// Link IDE for CXL.cachemem in 68B Flit mode (`ide`): the mode, or none.
    pub ide_mode: Option<crate::ide::IdeMode>,
    pub role: Dir,
    pub cfg_caps: u32,
    pub flex: FlexPort,
    pub st: St,
    delay: u32,
    cfg_l0: u32,
    cfg_speed: u32,
    txq: VecDeque<(u8, Vec<u32>)>,
    cur: Option<(u8, Vec<u32>, usize)>,
    framer: Framer,
    rep: crate::report::Reporter,
    rx_ts: Option<ModTs>,
    rx_sds: bool,
    pub mode: Option<Mode>,
    pub am: ArbMux,
    pub ll68: Ll,
    pub ll256: flit256::Ll256,
    pub io_tx: VecDeque<Vec<u8>>,
    pub io_rx: VecDeque<Vec<u8>>,
    /// CXL.io in 68B Flit mode: the PCIe non-Flit-Mode data link layer (`iodll`); `io_rx` / `send_tlp` use the Flex Bus flit-mode TLP encoding in both modes.
    pub dll: crate::iodll::Dll,
    /// The retry mechanism of the 256B flits (flit sequence numbers, Ack / Nak flits, replay): `retry256`.
    pub retry: crate::retry256::Retry256,
    prior_payload: bool,
    link_up_t: Ps,
    owed_rx: usize,
    null_sent: bool,
    sent_cxl_flit: bool,
    cm_frames: u64,
    idle_ev_pending: bool,
    ev_hold: Vec<PEv>,
    last_v: [Vlsm; 2],
    pub ev: Vec<PEv>,
    pub now: Ps,
    pub flits_rx: u64,
    pub crc_errors: u64,
    /// 256B flits the receiver accepted after the FEC corrected a byte.
    pub fec_fixed: u64,
    /// 256B flits dropped (CRC bad after FEC).
    pub flits_dropped: u64,
    pub speed_x10: u16,
}

impl Port {
    pub fn new(cfg: PortCfg) -> Port {
        let mut flex = FlexPort::new(cfg.role, cfg.caps, cfg.ctx);
        flex.faults = cfg.faults;
        let mut ll = cfg.ll.clone();
        ll.tx_dir = cfg.role;
        Port {
            pf: PortFaults::default(),
            ide_mode: cfg.ide,
            role: cfg.role,
            cfg_caps: cfg.caps,
            flex,
            st: St::Train,
            delay: if cfg.role == Dir::Dn { cfg.start_delay } else { 0 },
            cfg_l0: cfg.l0_beats,
            cfg_speed: cfg.speed_beats,
            txq: VecDeque::new(),
            cur: None,
            framer: Framer::new(),
            rep: crate::report::Reporter::new(),
            rx_ts: None,
            rx_sds: false,
            mode: None,
            am: ArbMux::new(cfg.role, false),
            ll68: Ll::new(ll),
            ll256: flit256::Ll256::new(cfg.role, false, cfg.rx_credits),
            io_tx: VecDeque::new(),
            io_rx: VecDeque::new(),
            dll: crate::iodll::Dll::new(),
            retry: crate::retry256::Retry256::new(),
            prior_payload: false,
            link_up_t: 0,
            owed_rx: 0,
            null_sent: false,
            sent_cxl_flit: false,
            cm_frames: 0,
            idle_ev_pending: false,
            ev_hold: vec![],
            last_v: [Vlsm::Reset; 2],
            ev: vec![],
            now: 0,
            flits_rx: 0,
            crc_errors: 0,
            fec_fixed: 0,
            flits_dropped: 0,
            speed_x10: 25,
        }
    }

    pub fn f256(&self) -> bool {
        self.mode.is_some_and(|m| m.flit.is_256())
    }

    pub fn in_data(&self) -> bool {
        self.st == St::Data
    }

    /// One clock: the beat received, returns the beat transmitted.
    pub fn beat(&mut self, rx: Beat, now: Ps) -> Beat {
        self.now = now;
        self.am.now = now;
        if let Some((kind, words)) = self.framer.beat(&mut self.rep, self.role.other(), if rx.v { rx.k } else { 0 }, rx.s, rx.d) {
            self.rx_block(kind, words);
        }
        self.sched();
        // a continuing / new block
        if self.cur.is_none() {
            if let Some((k, w)) = self.txq.pop_front() {
                self.cur = Some((k, w, 0));
            }
        }
        let out = if let Some((k, w, i)) = self.cur.as_mut() {
            let b = Beat { v: true, k: *k, s: *i == 0, d: w[*i] };
            *i += 1;
            if *i == w.len() {
                self.cur = None;
            }
            b
        } else {
            Beat::IDLE
        };
        // vLSM state changes for the monitor
        for i in 0..2 {
            if self.am.v[i] != self.last_v[i] {
                self.last_v[i] = self.am.v[i];
                // a state change is reported once the blocks that led to it have left the port
                self.ev_hold.push(PEv::Vlsm(self.role, if i == 0 { INST_IO } else { INST_CACHEMEM }, self.am.v[i]));
            }
        }
        if self.cur.is_none() && self.txq.is_empty() {
            let h = std::mem::take(&mut self.ev_hold);
            self.ev.extend(h);
        }
        out
    }

    fn rx_block(&mut self, kind: BlockKind, words: Vec<u32>) {
        match kind {
            BlockKind::Os => {
                let ts = ModTs::from_words([words[0], words[1], words[2], words[3]]);
                if ts.sym[0] == COM {
                    self.rx_ts = Some(ts);
                } else if ts.sym[0] == SDS_SYM0 {
                    self.rx_sds = true;
                }
            }
            BlockKind::F68 => {
                let mut f = [0u8; 68];
                for (i, w) in words.iter().enumerate() {
                    f[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
                }
                self.rx68(f);
            }
            BlockKind::F256 => {
                let lopt = self.mode.is_some_and(|m| m.flit == FlitMode::Lopt256);
                let (rx, b) = crate::phy256::unwire(&crate::phy256::from_words(&words), lopt);
                match rx {
                    crate::phy256::Rx::Good => {
                        self.rx256_retry(Some(b))
                    }
                    crate::phy256::Rx::Fixed(_) => {
                        self.fec_fixed += 1;
                        self.rx256_retry(Some(b));
                    }
                    crate::phy256::Rx::Bad => {
                        // the flit is not valid (CRC bad after the FEC): a Nak flit asks for a replay (`retry256`)
                        self.crc_errors += 1;
                        self.flits_dropped += 1;
                        self.rx256_retry(None);
                    }
                }
            }
        }
    }

    /// A 256B flit (or `None`: not valid) went through the retry layer: payload flits in sequence are delivered.
    fn rx256_retry(&mut self, b: Option<[u8; BODY]>) {
        if !self.rx_sds || self.mode.is_none() {
            if let Some(b) = b {
                self.rx256(b);
            }
            return;
        }
        let v = self.retry.rx(b.as_ref());
        if let (crate::retry256::RxVerdict::Deliver, Some(b)) = (v, b) {
            self.rx256(b);
        }
    }

    fn rx68(&mut self, f: [u8; 68]) {
        if !self.rx_sds || self.mode.is_none() {
            return;
        }
        self.flits_rx += 1;
        let p = f[0] as u16 | (f[1] as u16) << 8;
        let mut flit = [0u8; 66];
        flit.copy_from_slice(&f[2..]);
        match p {
            pid::ALMP => {
                let mut c = [[0u8; 4]; 4];
                for k in 0..4 {
                    c[k].copy_from_slice(&f[2 + 4 * k..6 + 4 * k]);
                }
                if c.iter().all(|x| *x == c[0]) {
                    if let Ok(a) = Almp::decode(c[0]) {
                        self.am.seen_nonphy = true;
                        self.am.rx_almp(a);
                    }
                }
            }
            pid::IO | pid::IO_EDS => {
                let mut p64 = [0u8; 64];
                p64.copy_from_slice(&flit[..64]);
                let now = self.now;
                self.dll.rx_flit(&p64, now);
                while let Some(t) = self.dll.tlp_rx.pop_front() {
                    if let Some(fm) = crate::iodll::nf_decode(&t) {
                        if let Ok(b) = fm.encode() {
                            self.io_rx.push_back(b);
                        }
                    }
                }
            }
            pid::CACHEMEM | pid::CACHEMEM_EDS => {
                if flit68::crc_ok(&flit) {
                    self.ll68.rx_flit(Some(&flit));
                } else {
                    self.crc_errors += 1;
                    self.ll68.rx_flit(None);
                }
            }
            _ => {}
        }
    }

    fn rx256(&mut self, b: [u8; BODY]) {
        if !self.rx_sds || self.mode.is_none() {
            return;
        }
        self.flits_rx += 1;
        let d = self.role.other();
        let lopt = self.mode.is_some_and(|m| m.flit == FlitMode::Lopt256);
        match b[0] >> 6 {
            3 => {
                let mut a = [0u8; 4];
                a.copy_from_slice(&b[2..6]);
                if let Ok(al) = Almp::decode(a) {
                    self.am.seen_nonphy = true;
                    self.am.rx_almp(al);
                }
            }
            2 => {
                let (fl, owed) = flit256::Flit::decode(&b, d, lopt, self.owed_rx);
                self.owed_rx = owed;
                self.ll256.rx_flit(&fl);
            }
            1 => {
                // CXL.io: TLPs from byte 2 of the 236-byte TLP area (a Latency-Optimized flit sends 232 of them: logical bytes 140 to 143 are not on the wire, so the TLPs are
                // packed in the two regions 2..140 and 144..238 and none straddles the gap)
                let regions: &[(usize, usize)] = if lopt { &[(2, 140), (144, 238)] } else { &[(2, 238)] };
                for &(lo, hi) in regions {
                    let area = &b[lo..hi];
                    let mut i = 0;
                    while i + 4 <= area.len() {
                        let dw0 = [area[i], area[i + 1], area[i + 2], area[i + 3]];
                        let n = pcie_flit::typetab::tlp_len_dw(dw0) * 4;
                        if dw0[0] == 0 {
                            i += 4;
                            continue;
                        }
                        if i + n > area.len() {
                            break;
                        }
                        self.io_rx.push_back(area[i..i + n].to_vec());
                        i += n;
                    }
                }
            }
            _ => {}
        }
    }

    /// Queue a 256B flit: CRC and FEC are added here (6.2.3.1).
    fn enqueue_256(&mut self, body: &[u8; BODY]) {
        let mut b = *body;
        if flit256::Hdr::unpack(&b[..2]).ty != flit256::FlitType::Nop {
            b = self.retry.stamp(b);
        }
        self.enqueue_256_raw(&b);
    }

    /// Queue a flit as it is (replays and Ack / Nak flits): CRC and FEC are added here.
    fn enqueue_256_raw(&mut self, body: &[u8; BODY]) {
        let lopt = self.mode.is_some_and(|m| m.flit == FlitMode::Lopt256);
        let dm = crate::phy256::Damage { crc_bit: self.pf.crc256_bit, crc_invert: self.pf.crc256_invert, odd: false, fec_bit: self.pf.fec256_bit };
        let w = crate::phy256::wire_x(body, lopt, dm);
        self.enqueue(3, crate::phy256::words(&w));
    }

    fn enqueue(&mut self, kind: u8, words: Vec<u32>) {
        self.txq.push_back((kind, words));
    }

    fn enqueue_68(&mut self, p: u16, flit: &[u8; 66]) {
        let mut f = flit68::frame(p, flit);
        if self.pf.proto_id_half && p == flit68::pid::CACHEMEM {
            f[1] ^= 0x10;
        }
        let w: Vec<u32> = flit68::words(&f).to_vec();
        self.enqueue(2, w);
    }

    fn sched(&mut self) {
        if !self.txq.is_empty() || self.cur.is_some() {
            return;
        }
        match self.st {
            St::Train => {
                if self.delay > 0 {
                    self.delay -= 1;
                    return;
                }
                let rx = self.rx_ts.take();
                let tx = self.flex.step(rx.as_ref());
                if let Some(ts) = tx {
                    self.enqueue(1, ts.words().to_vec());
                }
                match self.flex.phase {
                    Phase::Done => {
                        // Configuration.Idle is reported once the last TS2 block has left the port
                        self.idle_ev_pending = self.role == Dir::Dn;
                        let o = self.flex.outcome;
                        match o {
                            Some(Outcome::Cxl(m)) => {
                                self.mode = Some(m);
                                self.init_link(m);
                                self.ev.push(PEv::Mode(m));
                                self.st = St::Idle(self.cfg_l0);
                                self.ev.push(PEv::L0(25));
                            }
                            _ if self.role == Dir::Up => {
                                // the Upstream Port learns the mode from the Downstream Port's TS2
                                let en = self.flex.enables.unwrap_or(0);
                                if en & bits::PCIE != 0 && en & (bits::IO) == 0 {
                                    self.st = St::NoCxl;
                                } else {
                                    let m = self.mode_from_enables(en);
                                    self.mode = Some(m);
                                    self.init_link(m);
                                    self.ev.push(PEv::Mode(m));
                                    self.st = St::Idle(self.cfg_l0);
                                    self.ev.push(PEv::L0(25));
                                }
                            }
                            _ => self.st = St::NoCxl,
                        }
                    }
                    Phase::Detect => {
                        self.st = St::Detect;
                        self.ev.push(PEv::Detect);
                    }
                    _ => {}
                }
            }
            St::Idle(n) => {
                if self.idle_ev_pending {
                    self.idle_ev_pending = false;
                    self.ev.push(PEv::ConfigIdle);
                }
                if n == 0 {
                    self.st = St::Speed(self.cfg_speed);
                } else {
                    self.st = St::Idle(n - 1);
                    // keep sending TS2 / idle: nothing
                }
            }
            St::Speed(n) => {
                if n == 0 {
                    let target = self.flex.ctx.speed_x10;
                    self.speed_x10 = target;
                    self.ev.push(PEv::L0(target));
                    self.st = St::Sds;
                } else {
                    self.st = St::Speed(n - 1);
                }
            }
            St::Sds => {
                self.enqueue(1, sds_words().to_vec());
                self.link_up_t = self.now;
                self.st = St::Data;
                self.am.link_ready = true;
                self.am.now = self.now;
                self.ev.push(PEv::LinkUp);
            }
            St::Data => self.sched_data(),
            _ => {}
        }
    }

    /// Create the ARB/MUX and the link layers of the negotiated mode (the Upstream Port may receive flits right after the Downstream Port's SDS).
    fn init_link(&mut self, m: Mode) {
        let f256 = m.flit.is_256();
        self.am = ArbMux::new(self.role, f256);
        self.am.faults = self.pf.am;
        self.am.ll_request(0, Want::Active);
        if m.mem || m.cache {
            self.am.ll_request(1, Want::Active);
        }
        if f256 {
            self.ll256 = flit256::Ll256::new(self.role, m.flit == FlitMode::Lopt256, [16u32; 12]);
            self.ll256.faults = self.pf.l2.clone();
            self.retry = crate::retry256::Retry256::new();
            self.retry.f = self.pf.retry.clone();
        } else {
            let mut c = self.ll68.cfg.clone();
            c.cache = m.cache;
            c.mem = m.mem;
            self.ll68 = Ll::new(c);
            self.ll68.faults = self.pf.ll.clone();
            if let Some(mode) = self.ide_mode {
                let mut tx = crate::ide::IdeTx::new(mode, self.role.idx());
                tx.f = self.pf.ide.clone();
                self.ll68.ide_tx = Some(tx);
                self.ll68.ide_rx = Some(crate::ide::IdeRx::new(mode, self.role.other().idx()));
            }
            self.dll = crate::iodll::Dll::new();
            self.dll.f = self.pf.dll.clone();
        }
    }

    /// The rx side needs the enables only (the UP knows the DP's decision from the TS2 enables).
    fn mode_from_enables(&self, en: u32) -> Mode {
        let flit = if en & bits::CXL68 != 0 || !self.flex.ctx.pcie_flit { FlitMode::F68 } else if en & bits::PBR != 0 { FlitMode::Pbr256 } else if en & bits::LOPT != 0 { FlitMode::Lopt256 } else { FlitMode::Std256 };
        Mode { io: en & bits::IO != 0, mem: en & bits::MEM != 0, cache: en & bits::CACHE != 0, flit, vh: en & bits::CXL68 != 0 || self.flex.ctx.pcie_flit, mld: en & bits::MLD != 0, shb: en & bits::SHB != 0 }
    }

    fn sched_data(&mut self) {
        if self.pf.hold_ps > 0 && self.now < self.link_up_t + self.pf.hold_ps {
            return;
        }
        let m = self.mode.expect("mode");
        let f256 = m.flit.is_256();
        if f256 {
            self.retry.tick();
            // replays first, then a due Nak / Ack; the Prior Flit Type bit of every flit on the wire describes the flit before it on the wire
            if let Some(mut b) = self.retry.next_replay() {
                let mut h = flit256::Hdr::unpack(&b[..2]);
                h.prior_payload = self.prior_payload;
                b[..2].copy_from_slice(&h.pack());
                self.prior_payload = true;
                self.enqueue_256_raw(&b);
                return;
            }
            if let Some(b) = self.retry.next_ctl(false, self.prior_payload) {
                self.prior_payload = false;
                self.enqueue_256_raw(&b);
                return;
            }
            if !self.retry.can_send_new() {
                return;
            }
        }
        if let Some(a) = self.am.tx_almp() {
            if f256 {
                let mut b = a.flit256();
                b[0] |= (self.prior_payload as u8) << 5;
                self.prior_payload = true;
                self.enqueue_256(&b);
            } else {
                self.enqueue_68(pid::ALMP, &a.flit68());
            }
            return;
        }
        let cm = m.mem || m.cache;
        if cm && self.am.can_send(1) {
            if f256 {
                if self.ll256.has_work() {
                    let mut f = self.ll256.tx_flit();
                    f.hdr.prior_payload = self.prior_payload;
                    self.prior_payload = true;
                    let body = f.encode(self.role, m.flit == FlitMode::Lopt256);
                    self.enqueue_256(&body);
                    return;
                }
            } else if let Some(t) = self.ll68.tx_next() {
                self.sent_cxl_flit = true;
                self.cm_frames += 1;
                if self.pf.ide_refresh_after == Some(self.cm_frames) {
                    self.ll68.ide_refresh_req = true;
                }
                self.enqueue_68(pid::CACHEMEM, &t.bytes);
                return;
            }
        }
        if !f256 && m.io && self.am.can_send(0) {
            self.dll.start();
            if self.dll.has_work(self.now) {
                let now = self.now;
                let mut fl = [0u8; 66];
                fl[..64].copy_from_slice(&self.dll.tx_flit(now));
                self.enqueue_68(pid::IO, &fl);
                return;
            }
        }
        if f256 && self.am.can_send(0) && !self.io_tx.is_empty() {
            let mut body = [0u8; BODY];
            let mut h = flit256::Hdr::new(flit256::FlitType::IoPayload);
            h.prior_payload = self.prior_payload;
            self.prior_payload = true;
            body[..2].copy_from_slice(&h.pack());
            let lopt = m.flit == FlitMode::Lopt256;
            let regions: &[(usize, usize)] = if lopt { &[(2, 140), (144, 238)] } else { &[(2, 238)] };
            for &(lo, hi) in regions {
                let mut at = lo;
                while let Some(t) = self.io_tx.front() {
                    if at + t.len() > hi {
                        break;
                    }
                    body[at..at + t.len()].copy_from_slice(t);
                    at += t.len();
                    self.io_tx.pop_front();
                }
            }
            self.enqueue_256(&body);
            return;
        }
        if f256 {
            if let Some(b) = self.retry.next_ctl(true, self.prior_payload) {
                self.prior_payload = false;
                self.enqueue_256_raw(&b);
                return;
            }
        }
        if !f256 && self.role == Dir::Dn && !self.null_sent {
            self.null_sent = true;
            self.enqueue_68(pid::NULL, &[0u8; 66]);
        }
    }

    /// Queue a TLP (FM encoding) for CXL.io.
    pub fn send_tlp(&mut self, t: &FmTlp) {
        if self.mode.is_some_and(|m| !m.flit.is_256()) {
            self.dll.send(crate::iodll::nf_encode(t).expect("TLP type of the 68B CXL.io path"));
        } else {
            self.io_tx.push_back(t.encode().expect("tlp"));
        }
    }

    pub fn recv_tlp(&mut self) -> Option<FmTlp> {
        let b = self.io_rx.pop_front()?;
        FmTlp::decode(&b).ok().map(|x| x.0)
    }
}

/// A host and a device port back to back with the monitor attached.
pub struct PortPair {
    pub dn: Port,
    pub up: Port,
    pub mon: Monitor,
    wire_dn: Beat,
    wire_up: Beat,
    pub t: Ps,
    pub period: Ps,
    /// Corrupt the n-th (0 based) 68B frame / 256B flit each end sends (index 0: the Downstream Port, 1: the Upstream Port): one bit of beat 5 is flipped on the wire.
    pub corrupt: [std::collections::HashSet<u64>; 2],
    /// Like `corrupt` for 256B flits but UNCORRECTABLE: beat 5 and beat 8 each lose a bit (two byte errors in one ECC group: the CRC fails after the FEC).
    pub corrupt_hard: [std::collections::HashSet<u64>; 2],
    frames: [u64; 2],
    beat_ix: [usize; 2],
    flip: [bool; 2],
    hard: [bool; 2],
}

impl PortPair {
    pub fn new(dn: PortCfg, up: PortCfg) -> PortPair {
        let mut mon = Monitor::new(dn.ctx, dn.caps);
        if let Some(m) = dn.ide {
            mon.enable_ide(m);
        }
        PortPair { dn: Port::new(dn), up: Port::new(up), mon, wire_dn: Beat::IDLE, wire_up: Beat::IDLE, t: 0, period: 1000, corrupt: Default::default(), corrupt_hard: Default::default(), frames: [0; 2], beat_ix: [0; 2], flip: [false; 2], hard: [false; 2] }
    }

    /// The number of 68B frames / 256B flits end `i` (0: Downstream Port, 1: Upstream Port) has put on the wire.
    pub fn frames_sent(&self, i: usize) -> u64 {
        self.frames[i]
    }

    /// One clock.
    pub fn step(&mut self) {
        self.t += self.period;
        let mut a = self.dn.beat(self.wire_up, self.t);
        let mut b = self.up.beat(self.wire_dn, self.t);
        let (ra, rb) = (a, b);
        let mut corrupted = [false; 2];
        for (i, x) in [&mut a, &mut b].into_iter().enumerate() {
            if x.v {
                if x.s {
                    self.beat_ix[i] = 0;
                    self.hard[i] = x.k == 3 && self.corrupt_hard[i].contains(&self.frames[i]);
                    self.flip[i] = (x.k == 2 || x.k == 3) && self.corrupt[i].contains(&self.frames[i]) || self.hard[i];
                    if x.k == 2 || x.k == 3 {
                        self.frames[i] += 1;
                    }
                }
                if self.flip[i] && self.beat_ix[i] == 5 || self.hard[i] && self.beat_ix[i] == 8 {
                    x.d ^= 1 << 7;
                }
                self.beat_ix[i] += 1;
            }
            corrupted[i] = if x.k == 3 { self.hard[i] } else { self.flip[i] };
        }
        if self.mon.beat(Dir::Dn, ra, self.t) {
            self.mon.delivered(Dir::Dn, corrupted[0], self.t);
        }
        if self.mon.beat(Dir::Up, rb, self.t) {
            self.mon.delivered(Dir::Up, corrupted[1], self.t);
        }
        self.wire_dn = a;
        self.wire_up = b;
        self.mon.tick(self.t);
        for p in [&mut self.dn, &mut self.up] {
            for e in std::mem::take(&mut p.ev) {
                match e {
                    PEv::ConfigIdle => self.mon.config_idle(self.t),
                    PEv::L0(s) => self.mon.l0(s, self.t),
                    PEv::LinkUp => self.mon.link_up(self.t),
                    PEv::Mode(m) => {
                        if p.role == Dir::Dn {
                            self.mon.set_mode(m);
                        }
                    }
                    PEv::Vlsm(d, inst, s) => self.mon.am.feed(AmEv::State(d, inst, s)),
                    PEv::Detect => self.mon.flex.feed(FlexEv::Detect),
                }
            }
        }
    }

    pub fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    pub fn run_until(&mut self, max: usize, f: impl Fn(&PortPair) -> bool) -> bool {
        for _ in 0..max {
            if f(self) {
                return true;
            }
            self.step();
        }
        f(self)
    }

    pub fn link_active(&self) -> bool {
        self.dn.st == St::Data && self.up.st == St::Data && self.dn.am.v[0] == Vlsm::Active && self.up.am.v[0] == Vlsm::Active
    }
}

/// The host side of a Carcilator run: one Downstream Port and the monitor of both directions. The device's beats come from the RTL.
pub struct HostSide {
    pub port: Port,
    pub mon: Monitor,
    /// Corrupt the n-th (0 based) 68B frame / 256B flit the device sends (one bit of beat 5 is flipped before the port sees it; the monitor sees the original).
    pub corrupt_up: std::collections::HashSet<u64>,
    /// Corrupt the n-th cachemem frame the host sends (the monitor is told the device's CRC check fails; the device RTL receives the corrupted beat).
    pub corrupt_dn: std::collections::HashSet<u64>,
    /// Uncorrectable corruption of 256B flits (see `PortPair::corrupt_hard`): the n-th flit the device / the host sends.
    pub corrupt_hard_up: std::collections::HashSet<u64>,
    pub corrupt_hard_dn: std::collections::HashSet<u64>,
    up_hard: bool,
    dn_hard: bool,
    up_frames: u64,
    dn_frames: u64,
    up_beat: usize,
    dn_beat: usize,
    up_flip: bool,
    dn_flip: bool,
    up_kind: u8,
    trace_n: u64,
    dn_kind: u8,
}

impl HostSide {
    pub fn new(cfg: PortCfg) -> HostSide {
        let mut mon = Monitor::new(cfg.ctx, cfg.caps);
        if let Some(m) = cfg.ide {
            mon.enable_ide(m);
        }
        HostSide { port: Port::new(cfg), mon, corrupt_up: Default::default(), corrupt_dn: Default::default(), corrupt_hard_up: Default::default(), corrupt_hard_dn: Default::default(), up_hard: false, dn_hard: false, up_frames: 0, dn_frames: 0, up_beat: 0, dn_beat: 0, up_flip: false, dn_flip: false, up_kind: 0, dn_kind: 0, trace_n: 0 }
    }

    /// One clock: the beat the device sent; returns the beat for the device (after any corruption).
    pub fn step(&mut self, rx_raw: Beat, now: Ps) -> Beat {
        // device -> host: frame accounting and corruption of the 68B cachemem frames
        let mut rx = rx_raw;
        if rx_raw.v {
            if rx_raw.s {
                if std::env::var("CXL_TRACE").ok().and_then(|v| v.parse::<u64>().ok()).is_some_and(|n| self.trace_n < n) {
                    self.trace_n += 1;
                    eprintln!("TR t={now} UP k={} d={:08x}", rx_raw.k, rx_raw.d);
                }
                self.up_beat = 0;
                self.up_kind = rx_raw.k;
                self.up_hard = rx_raw.k == 3 && self.corrupt_hard_up.contains(&self.up_frames);
                self.up_flip = (rx_raw.k == 2 || rx_raw.k == 3) && self.corrupt_up.contains(&self.up_frames) || self.up_hard;
                if rx_raw.k == 2 || rx_raw.k == 3 {
                    self.up_frames += 1;
                }
            }
            if self.up_flip && self.up_beat == 5 || self.up_hard && self.up_beat == 8 {
                rx.d ^= 1 << 7;
            }
            self.up_beat += 1;
        }
        let mut tx = self.port.beat(rx, now);
        let raw_tx = tx;
        if tx.v {
            if tx.s {
                if std::env::var("CXL_TRACE").ok().and_then(|v| v.parse::<u64>().ok()).is_some_and(|n| self.trace_n < n) {
                    self.trace_n += 1;
                    eprintln!("TR t={now} DN k={} d={:08x}", tx.k, tx.d);
                }
                self.dn_beat = 0;
                self.dn_kind = tx.k;
                self.dn_hard = tx.k == 3 && self.corrupt_hard_dn.contains(&self.dn_frames);
                self.dn_flip = (tx.k == 2 || tx.k == 3) && self.corrupt_dn.contains(&self.dn_frames) || self.dn_hard;
                if tx.k == 2 || tx.k == 3 {
                    self.dn_frames += 1;
                }
            }
            if self.trace_n >= 30 && self.trace_n < 36 && tx.k == 2 && self.dn_beat < 17 {
                eprintln!("TB t={now} DN beat{} d={:08x}", self.dn_beat, tx.d);
            }
            if self.dn_flip && self.dn_beat == 5 || self.dn_hard && self.dn_beat == 8 {
                tx.d ^= 1 << 7;
            }
            self.dn_beat += 1;
        }
        let (txd, rxd) = if self.port.role == Dir::Dn { (Dir::Dn, Dir::Up) } else { (Dir::Up, Dir::Dn) };
        if self.mon.beat(txd, raw_tx, now) {
            let corrupted = if self.dn_kind == 3 { self.dn_hard } else { self.dn_flip };
            self.mon.delivered(txd, corrupted, now);
        }
        if self.mon.beat(rxd, rx_raw, now) {
            let corrupted = if self.up_kind == 3 { self.up_hard } else { self.up_flip && self.up_kind == 2 };
            self.mon.delivered(rxd, corrupted, now);
        }
        self.mon.tick(now);
        for e in std::mem::take(&mut self.port.ev) {
            match e {
                PEv::ConfigIdle => self.mon.config_idle(now),
                PEv::L0(s) => self.mon.l0(s, now),
                PEv::LinkUp => self.mon.link_up(now),
                PEv::Mode(m) => self.mon.set_mode(m),
                PEv::Vlsm(d, inst, s) => self.mon.am.feed(AmEv::State(d, inst, s)),
                PEv::Detect => self.mon.flex.feed(FlexEv::Detect),
            }
        }
        tx
    }
}
