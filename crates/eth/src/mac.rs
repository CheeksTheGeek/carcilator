// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The MAC frame checker (IEEE 802.3-2022 Clause 3, 4.4.2, Clause 31, Annexes 31A / 31B / 31D). It works on [`WireFrame`] records that the xMII monitors
//! (`mii`, `gmii`, `xgmii`) assemble from the pins, so the same rules run on every interface. Half-duplex operation (CSMA/CD: collisions, carrier
//! extension, bursting, backoff) is OUT OF SCOPE (4.2.3.2.1 deference and 4.2.3.2.3 collision handling are not modelled); only the full-duplex frame
//! rules are.

use crate::frame::{self, Frame, OP_PAUSE, OP_PFC, PAUSE_DA, TYPE_MAC_CONTROL};
use crate::mutation::lim;
use crate::rules::{Log, MacRule};
use periph::Ps;

/// One frame as observed at an xMII: the octets with their times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireFrame {
    /// Time of the first preamble octet (for XGMII the octet replaced by the Start character).
    pub t_first: Ps,
    /// Time of the SFD octet.
    pub t_sfd: Ps,
    /// IEEE 1588 message timestamp point: the first octet after the SFD (1588-2019 7.3.4.1).
    pub t_ts: Ps,
    /// End of the last octet of the frame (the time at which the gap to the next frame starts).
    pub t_end: Ps,
    /// Preamble octets before the SFD (an XGMII Start character counts as 0x55).
    pub pre: Vec<u8>,
    pub sfd: u8,
    /// DA .. FCS.
    pub body: Vec<u8>,
    /// The PHY / RS flagged an error inside the frame (TX_ER, RX_ER, XGMII Error): the frame is invalid, not a violation of the sender.
    pub err: bool,
}

impl WireFrame {
    /// A well-formed frame at time `t0` (octet time `oct_ps`), for tests.
    pub fn from_frame(f: &Frame, t0: Ps, oct_ps: Ps) -> WireFrame {
        let body = f.octets();
        let n = (frame::PREAMBLE_LEN + 1 + body.len()) as u64;
        WireFrame {
            t_first: t0,
            t_sfd: t0 + 7 * oct_ps,
            t_ts: t0 + 8 * oct_ps,
            t_end: t0 + n * oct_ps,
            pre: vec![frame::PREAMBLE; frame::PREAMBLE_LEN],
            sfd: frame::SFD,
            body,
            err: false,
        }
    }
}

/// Maximum frame size the MAC is configured for (3.2.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaxSize {
    Basic,
    QTagged,
    Envelope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Tx,
    Rx,
}

#[derive(Clone, Debug)]
pub struct MacCfg {
    pub max: MaxSize,
    /// Time of one bit at the data rate (100 ps at 10 Gb/s, 1000 ps at 1 Gb/s, 10000 ps at 100 Mb/s).
    pub bit_ps: Ps,
    /// Minimum gap in bit times (interPacketGap = 96); `None` switches the gap rule off.
    pub ipg_bits: Option<u64>,
    /// Require exactly 7 preamble octets (a transmit side); a receive side may see fewer (22.2.3.2.2).
    pub exact_preamble: bool,
    /// Reaction time to PAUSE / PFC in pause quanta (defined here, default 1).
    pub react_quanta: u64,
}

impl MacCfg {
    pub fn new(bit_ps: Ps) -> MacCfg {
        MacCfg { max: MaxSize::Basic, bit_ps, ipg_bits: Some(96), exact_preamble: true, react_quanta: 1 }
    }
    pub fn quantum_ps(&self) -> Ps {
        512 * self.bit_ps
    }
}

/// The MAC checker for one port: frames the port transmits ([`Dir::Tx`]) and frames it receives ([`Dir::Rx`]). The receive frames drive the PAUSE / PFC
/// timers that the transmit frames are held against.
pub struct MacChecker {
    pub tx: MacCfg,
    pub rx: MacCfg,
    pub log: Log<MacRule>,
    last_end: [Option<Ps>; 2],
    /// End of the PAUSE inhibit window and the time at which it was set.
    pause: Option<(Ps, Ps)>,
    pfc: [Option<(Ps, Ps)>; 8],
    pub frames: [u64; 2],
}

fn idx(d: Dir) -> usize {
    usize::from(d == Dir::Rx)
}

impl MacChecker {
    pub fn new(tx: MacCfg, rx: MacCfg) -> MacChecker {
        MacChecker { tx, rx, log: Log::default(), last_end: [None; 2], pause: None, pfc: [None; 8], frames: [0; 2] }
    }

    /// One checker for a single direction.
    pub fn one(cfg: MacCfg) -> MacChecker {
        MacChecker::new(cfg.clone(), cfg)
    }

    pub fn frame(&mut self, f: &WireFrame, dir: Dir) {
        let cfg = if dir == Dir::Tx { self.tx.clone() } else { self.rx.clone() };
        self.frames[idx(dir)] += 1;
        let t = f.t_first;
        // interpacket gap, 4.4.2 Table 4-2 (measured end of one frame to start of the next preamble at the observation plane)
        if let (Some(bits), Some(prev)) = (cfg.ipg_bits, self.last_end[idx(dir)]) {
            let min = lim("M9.bits", bits as i64) as u64 * cfg.bit_ps;
            let gap = f.t_first.saturating_sub(prev);
            if f.t_first < prev || gap < min {
                self.log.report(MacRule::Ipg, t, format!("gap {} ps from the previous frame, interPacketGap is {} ps", f.t_first as i64 - prev as i64, min));
            }
        }
        self.last_end[idx(dir)] = Some(f.t_end);
        let want_pre = lim("M1.len", frame::PREAMBLE_LEN as i64) as usize;
        if f.pre.iter().any(|&b| b != frame::PREAMBLE) || (cfg.exact_preamble && f.pre.len() != want_pre) {
            self.log.report(MacRule::Preamble, t, format!("preamble {:02x?}, expected {} x 55", f.pre, want_pre));
        }
        if f.sfd != frame::SFD {
            self.log.report(MacRule::Sfd, t, format!("SFD octet {:02x}, expected d5", f.sfd));
        }
        if f.err {
            return;
        }
        let n = f.body.len();
        let tags = frame::parse(&f.body).map(|p| p.tags.len()).unwrap_or(0);
        if n < lim("M3.min", frame::MIN_FRAME as i64) as usize {
            self.log.report(MacRule::MinSize, t, format!("frame of {n} octets, minFrameSize is {}", frame::MIN_FRAME));
        }
        let max = match cfg.max {
            MaxSize::Basic => lim("M4.basic", frame::MAX_BASIC as i64),
            MaxSize::QTagged if tags > 0 => lim("M4.qtagged", frame::MAX_QTAGGED as i64),
            MaxSize::QTagged => lim("M4.basic", frame::MAX_BASIC as i64),
            MaxSize::Envelope => lim("M4.envelope", frame::MAX_ENVELOPE as i64),
        } as usize;
        if n > max {
            self.log.report(MacRule::MaxSize, t, format!("frame of {n} octets exceeds the {max} octet limit ({:?}, {tags} tags)", cfg.max));
        }
        if !crate::crc::fcs_ok(&f.body) {
            self.log.report(MacRule::Fcs, t, "FCS does not match the frame".into());
        }
        let Ok(p) = frame::parse(&f.body) else { return };
        self.fields(f, &p, &cfg, dir);
    }

    fn fields(&mut self, f: &WireFrame, p: &frame::Parsed, cfg: &MacCfg, dir: Dir) {
        let t = f.t_first;
        let lt = p.ltype;
        if lt > lim("M6.max_len", i64::from(frame::MAX_LENGTH_FIELD)) as u16 && lt < frame::MIN_TYPE {
            self.log.report(MacRule::LengthTypeReserved, t, format!("Length/Type {lt}"));
        } else if lt <= frame::MAX_LENGTH_FIELD {
            if p.data.len() < lt as usize {
                self.log.report(MacRule::LengthField, t, format!("Length {lt} but only {} client data octets", p.data.len()));
            } else {
                let want = (14 + 4 * p.tags.len() + lt as usize + 4).max(frame::MIN_FRAME);
                if p.len != want {
                    self.log.report(MacRule::PadSize, t, format!("frame of {} octets for Length {lt}, expected {want}", p.len));
                }
            }
        }
        for (i, tg) in p.tags.iter().enumerate() {
            if tg.vid == 0xFFF {
                self.log.report(MacRule::VlanVid, t, "VLAN tag with VID 0xFFF".into());
            }
            if tg.tpid == frame::TPID_C && p.tags.get(i + 1).is_some_and(|n| n.tpid == frame::TPID_S) {
                self.log.report(MacRule::VlanNest, t, "S-tag inside a C-tag".into());
            }
        }
        if lt == TYPE_MAC_CONTROL {
            self.control(f, p, cfg, dir);
        } else if dir == Dir::Tx {
            self.obey(f, p, cfg);
        }
    }

    fn control(&mut self, f: &WireFrame, p: &frame::Parsed, cfg: &MacCfg, dir: Dir) {
        let t = f.t_first;
        if p.len != lim("M10.len", frame::MIN_FRAME as i64) as usize {
            self.log.report(MacRule::ControlLen, t, format!("MAC Control frame of {} octets", p.len));
        }
        let Some(op) = p.data.get(0..2).map(|o| u16::from_be_bytes([o[0], o[1]])) else {
            self.log.report(MacRule::ControlOpcode, t, "MAC Control frame without an opcode".into());
            return;
        };
        let unicast_sa = p.sa[0] & 1 == 0;
        let zero_from = |a: usize| p.data.get(a..).is_some_and(|r| r.iter().all(|&b| b == 0));
        match op {
            OP_PAUSE => {
                if p.da != PAUSE_DA || !unicast_sa {
                    self.log.report(MacRule::PauseFormat, t, format!("PAUSE from {:02x?} to {:02x?}", p.sa, p.da));
                }
                if !zero_from(4) {
                    self.log.report(MacRule::ControlReserved, t, "PAUSE reserved field is not zero".into());
                }
                if dir == Dir::Rx && p.fcs_ok && !f.err {
                    let q = u64::from(p.data.get(2..4).map_or(0, |b| u16::from_be_bytes([b[0], b[1]])));
                    self.pause = if q == 0 { None } else { Some((f.t_end, f.t_end + q * cfg.quantum_ps())) };
                }
            }
            OP_PFC => {
                if p.da != PAUSE_DA || !unicast_sa || p.data.get(2).copied() != Some(0) {
                    self.log.report(MacRule::PfcFormat, t, format!("PFC from {:02x?} to {:02x?}, vector {:02x?}", p.sa, p.da, p.data.get(2..4)));
                }
                if !zero_from(20) {
                    self.log.report(MacRule::ControlReserved, t, "PFC reserved field is not zero".into());
                }
                if dir == Dir::Rx && p.fcs_ok && !f.err && p.data.len() >= 20 {
                    let en = p.data[3];
                    for n in 0..8 {
                        if en >> n & 1 == 1 {
                            let q = u64::from(u16::from_be_bytes([p.data[4 + 2 * n], p.data[5 + 2 * n]]));
                            self.pfc[n] = if q == 0 { None } else { Some((f.t_end, f.t_end + q * cfg.quantum_ps())) };
                        }
                    }
                }
            }
            _ => self.log.report(MacRule::ControlOpcode, t, format!("MAC Control opcode {op:04x}")),
        }
    }

    /// A transmitted data frame against the inhibit windows of the PAUSE / PFC frames received.
    fn obey(&mut self, f: &WireFrame, p: &frame::Parsed, cfg: &MacCfg) {
        let react = lim("M15.react_quanta", cfg.react_quanta as i64) as u64 * cfg.quantum_ps();
        let t = f.t_first;
        if let Some((set, end)) = self.pause
            && t >= set + react
            && t < end
        {
            self.log.report(MacRule::PauseObey, t, format!("data frame started {} ps into a PAUSE that lasts until {} ps", t - set, end));
        }
        let prio = p.tags.first().map_or(0, |tg| tg.pcp) as usize;
        if let Some((set, end)) = self.pfc[prio]
            && t >= set + react
            && t < end
        {
            self.log.report(MacRule::PfcObey, t, format!("priority {prio} data frame started {} ps into a PFC pause that lasts until {} ps", t - set, end));
        }
    }
}
