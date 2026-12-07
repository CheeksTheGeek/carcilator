// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UHS-II link rule checker ([`UhsChecker`]): `SDX-L1 .. SDX-L17` over the two symbol streams (D0 host to device, D1 device to host).

use crate::mutation::{lim, rule_off};
use crate::rules::Rule;
use crate::uhs2::*;
use crate::uhs2_tab::{self, Cat, Dlsm};
use periph::{Ps, Violation};

#[derive(Default)]
struct Dir {
    rx: FrameRx,
    /// The first MSG of a pair: bytes and the time of its EOP.
    dup: Option<(Vec<u8>, Ps)>,
    /// Second MSG of a pair expected: bytes of the first.
    second: Option<Vec<u8>>,
    prev: Option<Sym>,
    eidl_since: Option<Ps>,
    quiet: bool,
    reported_quiet: bool,
}

pub struct UhsChecker {
    pub v: Vec<Violation<Rule>>,
    h: Dir,
    d: Dir,
    cmd: Option<Vec<u8>>,
    expect_sid: u8,
    fcrdy_dev: bool,
    fcrdy_host: bool,
    dormant_acc: bool,
    first_wake: bool,
    /// The data link state machine as seen on the lanes (Figure 5-15).
    pub dlsm: Dlsm,
    cc: bool,
    /// The Generic Capabilities / Preset reads seen: (IOADR, PLEN) -> payload.
    reads: Vec<((u16, u8), Vec<u8>)>,
    last_read: Option<(u16, u8)>,
}

impl Default for UhsChecker {
    fn default() -> UhsChecker {
        UhsChecker::new()
    }
}

impl UhsChecker {
    pub fn new() -> UhsChecker {
        UhsChecker {
            v: Vec::new(),
            h: Dir::default(),
            d: Dir::default(),
            cmd: None,
            expect_sid: 15,
            fcrdy_dev: false,
            fcrdy_host: false,
            dormant_acc: false,
            first_wake: true,
            dlsm: Dlsm::Dormant,
            cc: false,
            reads: Vec::new(),
            last_read: None,
        }
    }

    fn viol(&mut self, rule: Rule, t: Ps, msg: String) {
        if !rule_off(rule.id()) {
            self.v.push(Violation { rule, t, msg });
        }
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// One symbol slot: the host's symbol on D0 and the device's on D1.
    pub fn slot(&mut self, t: Ps, hs: Sym, ds: Sym) {
        self.lane(t, hs, true);
        self.lane(t, ds, false);
    }

    fn lane(&mut self, t: Ps, s: Sym, host: bool) {
        let d = if host { &mut self.h } else { &mut self.d };
        let prev = d.prev.replace(s);
        let eidl_since = d.eidl_since;
        // EIDL tracking (the first EIDL starts at power up, time 0)
        if s == Sym::EIDL && prev != Some(Sym::EIDL) {
            d.eidl_since = Some(if prev.is_none() { 0 } else { t });
        }
        let mut pending: Vec<(Rule, String)> = Vec::new();
        if host && s == Sym::STBL {
            let need = if self.first_wake { lim("eidl_pu", 100_000_000_000 + 200_000_000) } else { lim("eidl", 200_000_000) };
            if let Some(e) = eidl_since.filter(|_| prev == Some(Sym::EIDL))
                && t - e < need {
                    pending.push((Rule::EidlLength, format!("EIDL for {} ps before STB.L (need {need} ps)", t - e)));
                }
            self.first_wake = false;
            self.d.quiet = false;
            if self.dlsm == Dlsm::Dormant {
                self.dlsm = Dlsm::Wakeup;
            }
        }
        if !host && s == Sym::LIDL && self.dlsm == Dlsm::Wakeup {
            self.dlsm = if self.cc { Dlsm::Active } else { Dlsm::Config };
        }
        if !host {
            if s == Sym::STBH {
                self.d.quiet = true;
                self.d.reported_quiet = false;
            } else if self.d.quiet && !self.d.reported_quiet && s != Sym::EIDL && self.dormant_acc {
                self.d.reported_quiet = true;
                pending.push((Rule::DormantQuiet, "the device sent a symbol after STB.H in the dormant state".into()));
            }
        }
        // MSG duplication: the second packet starts right after the EOP of the first
        let d = if host { &mut self.h } else { &mut self.d };
        let mut dup_miss = false;
        if let Some((_, t1)) = &d.dup
            && t == *t1 + SYM_PS && s != Sym::SOP {
                dup_miss = true;
            }
        if dup_miss {
            d.dup = None;
            d.second = None;
            pending.push((Rule::MsgDup, "a MSG is not followed by its duplicate".into()));
        }
        let ev = d.rx.feed(t, s);
        for (r, m) in pending {
            self.viol(r, t, m);
        }
        match ev {
            Some(Rx::Bad { t, msg }) => self.viol(Rule::Framing, t, msg.to_string()),
            Some(Rx::Frame { bytes, crc_ok, t0, t1 }) => {
                if !crc_ok {
                    self.viol(Rule::FrameCrc, t1, "CRC16 of a frame does not match".into());
                } else {
                    self.packet(host, &bytes, t0, t1);
                }
            }
            None => {}
        }
    }

    fn packet(&mut self, host: bool, b: &[u8], t0: Ps, t1: Ps) {
        let (np, typ, did, sid, rsvd) = (b[0] >> 7 != 0, (b[0] >> 4) & 7, b[0] & 15, b[1] >> 4, b[1] & 8);
        if !matches!(typ, 0..=3 | 7) || rsvd != 0 || (typ == TYP_MSG && !np) {
            self.viol(Rule::HeaderFields, t1, format!("header {:02x}{:02x}", b[0], b[1]));
        }
        if sid == did && matches!(typ, TYP_DCMD | TYP_RES | TYP_DATA | TYP_MSG) {
            self.viol(Rule::Broadcast, t1, format!("packet type {typ} with SID = DID = {sid}"));
        }
        if !host && sid != self.expect_sid {
            self.viol(Rule::EnumNodeId, t1, format!("device packet with SID {sid}, expected {}", self.expect_sid));
        }
        // a MSG pair
        let d = if host { &mut self.h } else { &mut self.d };
        if let Some(first) = d.second.take() {
            d.dup = None;
            if typ != TYP_MSG || b != first.as_slice() {
                self.viol(Rule::MsgDup, t0, "the second MSG differs from the first".into());
            }
            return;
        }
        match typ {
            TYP_CCMD if b.len() >= 4 => {
                let (write, plen) = (b[2] >> 7 != 0, (b[2] >> 4) & 3);
                let want = if write { [0usize, 4, 8, 16][plen as usize] } else { 0 };
                if b.len() - 4 != want || b[2] & 0x40 != 0 {
                    self.viol(Rule::CcmdLen, t1, format!("CCMD with PLEN {plen}, write {write}, payload {} bytes", b.len() - 4));
                }
                let ioadr = (u16::from(b[2] & 15) << 8) | u16::from(b[3]);
                if host && write && let Some(n) = uhs2_tab::native(ioadr) {
                    if plen != n.plen {
                        self.viol(Rule::CmdPlen, t1, format!("{} with PLEN {plen}b, Table 6-20 has {}b", n.name, n.plen));
                    }
                    let bcast = did == sid;
                    if (n.cat == Cat::Broadcast && !bcast) || (n.cat == Cat::P2p && bcast) {
                        self.viol(Rule::CmdCategory, t1, format!("{} sent as {}", n.name, if bcast { "broadcast" } else { "P2P" }));
                    }
                }
                self.last_read = if host && !write { Some((ioadr, plen)) } else { None };
                if write && ioadr == CMD_ENUMERATE && b.len() >= 5 {
                    self.expect_sid = b[4] & 15;
                }
                if write && ioadr == CMD_GO_DORMANT {
                    self.dormant_acc = false;
                }
                self.cmd = Some(b.to_vec());
            }
            TYP_DCMD if b.len() >= 4 => {
                self.fcrdy_dev = false;
                self.fcrdy_host = false;
                self.cmd = Some(b.to_vec());
            }
            TYP_RES if b.len() >= 4 => self.res(b, t1),
            TYP_DATA => {
                let ok = if host { self.fcrdy_dev } else { self.fcrdy_host };
                if !ok {
                    self.viol(Rule::DataFlow, t0, format!("DATA from the {} before the receiver's FCRDY", if host { "host" } else { "device" }));
                }
            }
            TYP_MSG => {
                let (ctg, idx, code) = (b[2] >> 5, b[2] & 15, b[3]);
                let code_mask = if idx == IDX_STAT { 0x7e } else { 0x7f };
                if b.len() != 4 || ctg != 0 || b[2] & 0x10 != 0 || idx > 2 || (idx <= 2 && code & code_mask != 0) {
                    self.viol(Rule::MsgFormat, t1, format!("MSG {:02x?}", b));
                }
                let d = if host { &mut self.h } else { &mut self.d };
                match d.dup.take() {
                    Some(_) => {}
                    None => {
                        d.dup = Some((b.to_vec(), t1));
                        d.second = Some(b.to_vec());
                    }
                }
                if idx == IDX_FCRDY {
                    if host { self.fcrdy_host = true } else { self.fcrdy_dev = true }
                }
                if idx == IDX_STAT && !host {
                    self.fcrdy_dev = false;
                }
            }
            _ => {}
        }
    }

    /// The command a RES answers, as (write, IOADR, PLEN).
    fn cmd_of(&self) -> Option<(bool, u16, u8)> {
        let c = self.cmd.as_ref()?;
        ((c[0] >> 4) & 7 == TYP_CCMD && c.len() >= 4).then(|| (c[2] >> 7 != 0, (u16::from(c[2] & 15) << 8) | u16::from(c[3]), (c[2] >> 4) & 3))
    }

    fn res(&mut self, b: &[u8], t1: Ps) {
        let nack = b[2] >> 7 != 0;
        if let Some((true, a, _)) = self.cmd_of() {
            // DEVICE_INIT: RES in Config, NACK in any other state (6.2.6)
            if a == CMD_DEVICE_INIT && nack == (self.dlsm == Dlsm::Config) {
                self.viol(Rule::InitState, t1, format!("DEVICE_INIT in {:?} was answered with {}", self.dlsm, if nack { "a NACK" } else { "a RES" }));
            }
            // a write to a Capabilities / Preset register: RES (NACK = 0)
            if nack && uhs2_tab::cfg_reg(a).is_some_and(|r| !r.writable) && uhs2_tab::cfg_reg(a).is_some_and(|r| r.name.contains("Capabilities") || r.name == "Preset") {
                self.viol(Rule::RoRegWrite, t1, format!("a write to IOADR {a:03x} (RO) was answered with a NACK"));
            }
            // Config Completion (Generic Settings bit 63) acknowledged: Config -> Active
            if !nack && (a == 0x008 || a == 0x009) {
                let c = self.cmd.clone().unwrap_or_default();
                let first = if a == 0x008 && c.len() >= 8 { Some(c[8]) } else if a == 0x009 && c.len() >= 5 { Some(c[4]) } else { None };
                if let Some(f) = first {
                    self.cc = f & 0x80 != 0;
                    if self.cc && self.dlsm == Dlsm::Config {
                        self.dlsm = Dlsm::Active;
                    }
                }
            }
        }
        // a read of a Capabilities / Preset register returns what an earlier read returned (the RO writes in between changed nothing)
        if !nack && let Some((a, plen)) = self.last_read.take()
            && uhs2_tab::cfg_reg(a).is_some_and(|r| r.name.contains("Capabilities") || r.name == "Preset")
        {
            let pl = b[4..].to_vec();
            match self.reads.iter().find(|(k, _)| *k == (a, plen)) {
                Some((_, first)) if *first != pl => self.viol(Rule::RoRegWrite, t1, format!("IOADR {a:03x} read {pl:02x?} after {first:02x?}")),
                Some(_) => {}
                None => self.reads.push(((a, plen), pl)),
            }
        }
        if b[2] >> 7 != 0 {
            let ecode = (b[2] >> 4) & 7;
            if b.len() != 4 || !(1..=3).contains(&ecode) || b[2] & 0x0f != 0 || b[3] != 0 {
                self.viol(Rule::NackEcode, t1, format!("RES NACK {:02x?}", b));
            }
            return;
        }
        let Some(c) = self.cmd.clone() else { return };
        let want = if (c[0] >> 4) & 7 == TYP_CCMD && c[2] >> 7 == 0 { [0usize, 4, 8, 16][((c[2] >> 4) & 3) as usize] } else { 0 };
        if b[2] != c[2] & 0x7f || b[3] != c[3] || b.len() - 4 != want {
            self.viol(Rule::ResFormat, t1, format!("RES {:02x?} for CMD {:02x?}", &b[..4.min(b.len())], &c[..4]));
        }
        if (c[0] >> 4) & 7 == TYP_CCMD {
            let ioadr = (u16::from(c[2] & 15) << 8) | u16::from(c[3]);
            if c[2] >> 7 != 0 && ioadr == CMD_GO_DORMANT {
                self.dormant_acc = true;
                if uhs2_tab::arc_allowed(self.dlsm, Dlsm::Dormant) {
                    self.dlsm = Dlsm::Dormant;
                }
            }
        }
    }
}
