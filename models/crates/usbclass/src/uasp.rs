// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB Attached SCSI Protocol (UASP 1.0, `UASP_Rev_1.0.txt`; compliance assertions `usbcts/UASP-ComplianceTestSpec-v0.9b.txt`; UASP
//! bootability `UASP_Bootability_Rev_1.0.txt`): the Pipe Usage descriptors and stream endpoints, the information unit (IU) codec, the
//! checker (IU formats, tags and stream IDs, IU order, task management, sense), a UAS device function with a RAM disk (the BOT interface
//! as alternate setting 0 and the UAS interface as alternate setting 1, so a host can fall back) and the host driver.
//!
//! The IU field layouts are those of the UAS standard, which is not part of the specification set: they are "defined here" and the
//! behaviour rules cite the UASP compliance assertions (4.31 .. 4.52, DS_01 .. DS_11) that state them.

use crate::Ps;
use crate::bytes::{B, Prng};
use crate::cdc::{ep_desc, iface_desc, ss_companion};
use crate::dev::{Ctl, DevInfo, Function, In, Out};
use crate::mon::ClassCheck;
use crate::msc::{CLS_MSC, PROTO_BOT, PROTO_UAS, SUB_SCSI};
use crate::rules::{Rule, Vs};
use crate::scsi::{self, Disk};
use crate::walk::Cfg;
use crate::xfer::{Ev, Pipe, Rate, XErr};
use periph::Violation;
use std::collections::{BTreeMap, VecDeque};
use usb::desc::Setup;

pub const IU_COMMAND: u8 = 0x01;
pub const IU_SENSE: u8 = 0x03;
pub const IU_RESPONSE: u8 = 0x04;
pub const IU_TM: u8 = 0x05;
pub const IU_READ_READY: u8 = 0x06;
pub const IU_WRITE_READY: u8 = 0x07;

pub const PIPE_CMD: u8 = 1;
pub const PIPE_STATUS: u8 = 2;
pub const PIPE_DATA_IN: u8 = 3;
pub const PIPE_DATA_OUT: u8 = 4;

pub const RESP_COMPLETE: u8 = 0x00;
pub const RESP_INVALID_IU: u8 = 0x02;
pub const RESP_NOT_SUPPORTED: u8 = 0x04;
pub const RESP_SUCCEEDED: u8 = 0x08;
pub const RESP_OVERLAPPED: u8 = 0x0A;

/// Task management functions (defined here).
pub const TM_FUNCTIONS: [u8; 9] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x40, 0x80, 0x81, 0x82];

fn hdr(id: u8, tag: u16) -> Vec<u8> {
    vec![id, 0, (tag >> 8) as u8, tag as u8]
}

pub fn command_iu(tag: u16, lun: u8, cdb: &[u8]) -> Vec<u8> {
    let mut v = hdr(IU_COMMAND, tag);
    let extra = cdb.len().saturating_sub(16).div_ceil(4);
    v.extend_from_slice(&[0, 0, (extra as u8) << 2, 0]);
    v.extend_from_slice(&[0, lun, 0, 0, 0, 0, 0, 0]);
    let mut c = cdb.to_vec();
    c.resize(16 + 4 * extra, 0);
    v.extend(c);
    v
}

pub fn sense_iu(tag: u16, status: u8, sense: &[u8]) -> Vec<u8> {
    let mut v = hdr(IU_SENSE, tag);
    v.extend_from_slice(&[0, 0, status, 0, 0, 0, 0, 0, 0, 0, (sense.len() >> 8) as u8, sense.len() as u8]);
    v.extend_from_slice(sense);
    v
}

pub fn response_iu(tag: u16, code: u8) -> Vec<u8> {
    let mut v = hdr(IU_RESPONSE, tag);
    v.extend_from_slice(&[0, 0, 0, code]);
    v
}

pub fn tm_iu(tag: u16, func: u8, lun: u8, task_tag: u16) -> Vec<u8> {
    let mut v = hdr(IU_TM, tag);
    v.extend_from_slice(&[func, 0, (task_tag >> 8) as u8, task_tag as u8, 0, lun, 0, 0, 0, 0, 0, 0]);
    v
}

pub fn ready_iu(id: u8, tag: u16) -> Vec<u8> {
    hdr(id, tag)
}

/// The tag is valid when it is not 0 and not in FFF0h..FFFFh (UASP CTS 4.33).
pub fn tag_valid(t: u16) -> bool {
    t != 0 && t < 0xFFF0
}

// ---------------------------------------------------------------------------------------------------------------------------------
// descriptors
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct UaspPorts {
    pub iface: u8,
    pub alt: u8,
    pub cmd: u8,
    pub status: u8,
    pub data_in: u8,
    pub data_out: u8,
    pub max_streams: u8,
}

/// The UAS interface (alternate setting with protocol 62h) and its four pipes.
pub fn uasp_ports(cfg: &Cfg) -> Option<UaspPorts> {
    let f = cfg.ifaces.iter().find(|f| f.class == CLS_MSC && f.sub == SUB_SCSI && f.proto == PROTO_UAS)?;
    let mut p = UaspPorts { iface: f.num, alt: f.alt, ..Default::default() };
    for e in &f.eps {
        let id = e.extra_of(0x24).next().map_or(0, |d| B(d).u8(2));
        match id {
            PIPE_CMD => p.cmd = e.number(),
            PIPE_STATUS => {
                p.status = e.number();
                p.max_streams = e.companion().map_or(0, |c| B(c).u8(3) & 0x1F);
            }
            PIPE_DATA_IN => p.data_in = e.number(),
            PIPE_DATA_OUT => p.data_out = e.number(),
            _ => {}
        }
    }
    (p.cmd != 0 && p.status != 0 && p.data_in != 0 && p.data_out != 0).then_some(p)
}

pub fn validate(cfg: &Cfg, vs: &mut Vs) {
    for f in cfg.ifaces.iter().filter(|f| f.class == CLS_MSC && f.proto == PROTO_UAS) {
        if f.sub != SUB_SCSI {
            vs.viol(Rule::UaspIface, format!("interface {} alt {}: subclass {:#x}, not 06h", f.num, f.alt, f.sub));
        }
        if f.eps.len() != 4 {
            vs.viol(Rule::UaspIface, format!("interface {} alt {}: {} endpoints, 4 pipes expected", f.num, f.alt, f.eps.len()));
        }
        if f.alt == 0 {
            vs.viol(Rule::UaspIface, format!("interface {}: the UAS interface is alternate setting 0 (UASP bootability: the BOT interface comes first)", f.num));
        }
        for id in 1..=4u8 {
            let eps: Vec<_> = f.eps.iter().filter(|e| e.extra_of(0x24).any(|d| B(d).u8(2) == id)).collect();
            if eps.len() != 1 {
                vs.viol(Rule::UaspPipes, format!("interface {}: {} endpoints with Pipe Usage descriptor {id} (exactly one expected)", f.num, eps.len()));
                continue;
            }
            let Some(e) = eps.first() else { continue };
            let (want_in, name) = match id {
                PIPE_CMD => (false, "command"),
                PIPE_STATUS => (true, "status"),
                PIPE_DATA_IN => (true, "data-in"),
                _ => (false, "data-out"),
            };
            if e.ty() != 2 || e.is_in() != want_in {
                vs.viol(Rule::UaspPipes, format!("interface {}: the {name} pipe is endpoint {:#x} of type {}", f.num, e.addr, e.ty()));
            }
            if e.extra_of(0x24).any(|d| d.len() != 4) {
                vs.viol(Rule::UaspPipes, format!("interface {}: Pipe Usage descriptor of the {name} pipe is not 4 bytes", f.num));
            }
            if e.mps & 0x7FF != 0 && (e.companion().is_some() || e.mps >= 1024) {
                // SuperSpeed: the data and status pipes use streams, the command pipe does not
                let ms = e.companion().map_or(0, |c| B(c).u8(3) & 0x1F);
                if (id == PIPE_CMD && ms != 0) || (id != PIPE_CMD && ms == 0) {
                    vs.viol(Rule::UaspStreams, format!("interface {}: the {name} pipe has MaxStreams {ms}", f.num));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the checker
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Cmd {
    dir_in: Option<bool>,
    ready: bool,
    data: usize,
    tm: bool,
}

pub struct UaspCheck {
    vs: Vs,
    p: UaspPorts,
    ss: bool,
    active: bool,
    cmds: BTreeMap<u16, Cmd>,
}

impl UaspCheck {
    pub fn new(p: UaspPorts, ss: bool) -> UaspCheck {
        UaspCheck { vs: Vs::default(), p, ss, active: false, cmds: BTreeMap::new() }
    }

    fn command(&mut self, d: &[u8]) {
        let b = B(d);
        if b.u8(0) == IU_TM {
            self.tm(d);
            return;
        }
        let extra = usize::from(b.u8(6) >> 2) * 4;
        if b.u8(0) != IU_COMMAND || d.len() != 32 + extra || b.u8(1) != 0 {
            self.vs.viol(Rule::UaspIu, format!("COMMAND IU of {} bytes with ID {:#x}", d.len(), b.u8(0)));
            return;
        }
        let tag = (u16::from(b.u8(2)) << 8) | u16::from(b.u8(3));
        if !tag_valid(tag) {
            self.vs.viol(Rule::UaspTag, format!("COMMAND IU tag {tag:#x}"));
        }
        if self.cmds.contains_key(&tag) {
            self.vs.viol(Rule::UaspOverlap, format!("COMMAND IU reuses outstanding tag {tag}"));
        }
        let cdb = d.get(16..).unwrap_or(&[]);
        let it = scsi::intent(cdb, 512);
        let dir_in = match it {
            scsi::Intent::None => None,
            scsi::Intent::In(_) | scsi::Intent::InMax(_) => Some(true),
            scsi::Intent::Out(_) => Some(false),
        };
        self.cmds.insert(tag, Cmd { dir_in, ready: false, data: 0, tm: false });
    }

    fn tm(&mut self, d: &[u8]) {
        let b = B(d);
        let tag = (u16::from(b.u8(2)) << 8) | u16::from(b.u8(3));
        if d.len() != 16 || b.u8(1) != 0 {
            self.vs.viol(Rule::UaspIu, format!("TASK MANAGEMENT IU of {} bytes", d.len()));
        }
        if !tag_valid(tag) {
            self.vs.viol(Rule::UaspTag, format!("TASK MANAGEMENT IU tag {tag:#x}"));
        }
        self.cmds.insert(tag, Cmd { dir_in: None, ready: false, data: 0, tm: true });
    }

    fn status_iu(&mut self, sid: u16, d: &[u8]) {
        let b = B(d);
        let id = b.u8(0);
        let tag = (u16::from(b.u8(2)) << 8) | u16::from(b.u8(3));
        let exact = match id {
            IU_READ_READY | IU_WRITE_READY => Some(4),
            IU_RESPONSE => Some(8),
            _ => None,
        };
        let bad_len = match id {
            IU_SENSE => d.len() < 16 || d.len() != 16 + usize::from(b.u16(14).swap_bytes()),
            _ => exact != Some(d.len()),
        };
        if !matches!(id, IU_SENSE | IU_RESPONSE | IU_READ_READY | IU_WRITE_READY) || bad_len || b.u8(1) != 0 {
            self.vs.viol(Rule::UaspIu, format!("status pipe IU {id:#x} of {} bytes", d.len()));
            return;
        }
        if self.ss && sid != tag {
            self.vs.viol(Rule::UaspTag, format!("IU with tag {tag} on stream {sid} (SuperSpeed: the stream ID is the tag)"));
        }
        let Some(c) = self.cmds.get_mut(&tag) else {
            self.vs.viol(Rule::UaspTag, format!("IU {id:#x} for tag {tag}, which is not outstanding"));
            return;
        };
        match id {
            IU_READ_READY => {
                if c.dir_in != Some(true) {
                    self.vs.viol(Rule::UaspOrder, format!("READ READY for tag {tag}, whose command moves no Data-In"));
                }
                c.ready = true;
            }
            IU_WRITE_READY => {
                if c.dir_in != Some(false) {
                    self.vs.viol(Rule::UaspOrder, format!("WRITE READY for tag {tag}, whose command moves no Data-Out"));
                }
                c.ready = true;
            }
            IU_SENSE => {
                if c.tm {
                    self.vs.viol(Rule::UaspTm, format!("SENSE IU for the task management tag {tag}"));
                }
                if c.dir_in.is_some() && !c.ready && b.u8(6) == 0 {
                    self.vs.viol(Rule::UaspOrder, format!("SENSE IU for tag {tag} before its READY IU"));
                }
                if b.u8(6) > 0x28 || matches!(b.u8(6), 1 | 3..=7) || (b.u8(6) == 2 && d.len() == 16) {
                    self.vs.viol(Rule::UaspSense, format!("SENSE IU status {:#x} with {} sense bytes", b.u8(6), d.len() - 16));
                }
                self.cmds.remove(&tag);
            }
            IU_RESPONSE => {
                let code = b.u8(7);
                if !c.tm && code != RESP_INVALID_IU && code != RESP_OVERLAPPED {
                    self.vs.viol(Rule::UaspTm, format!("RESPONSE IU code {code:#x} for the command tag {tag}"));
                }
                if c.tm && !matches!(code, RESP_COMPLETE | RESP_SUCCEEDED | RESP_NOT_SUPPORTED | RESP_INVALID_IU) {
                    self.vs.viol(Rule::UaspTm, format!("RESPONSE IU code {code:#x} for a task management function"));
                }
                self.cmds.remove(&tag);
            }
            _ => {}
        }
    }

    fn data(&mut self, sid: u16, n: usize, dir_in: bool) {
        if self.ss && sid == 0 {
            self.vs.viol(Rule::UaspTag, "data transfer on stream 0 (No Stream)".into());
            return;
        }
        let tags: Vec<u16> = if self.ss { vec![sid] } else { self.cmds.iter().filter(|(_, c)| c.dir_in == Some(dir_in)).map(|(t, _)| *t).collect() };
        let Some(t) = tags.first().copied() else {
            self.vs.viol(Rule::UaspOrder, "data transfer without an outstanding command".into());
            return;
        };
        let Some(c) = self.cmds.get_mut(&t) else {
            self.vs.viol(Rule::UaspTag, format!("data on stream {sid}, which is not an outstanding tag"));
            return;
        };
        if !c.ready {
            self.vs.viol(Rule::UaspOrder, format!("data for tag {t} before its READY IU"));
        }
        c.data += n;
    }
}

impl ClassCheck for UaspCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::SetIf { iface, alt, res: Ok(()) } if *iface == self.p.iface => self.active = *alt == self.p.alt,
            Ev::BulkOut { ep, data, .. } if self.active && *ep & 0xF == self.p.cmd => self.command(data),
            Ev::BulkIn { ep, sid, res: Ok(d), .. } if self.active && *ep & 0xF == self.p.status => self.status_iu(*sid, d),
            Ev::BulkIn { ep, sid, res: Ok(d), .. } if self.active && *ep & 0xF == self.p.data_in => self.data(*sid, d.len(), true),
            Ev::BulkOut { ep, sid, data, res: Ok(()), .. } if self.active && *ep & 0xF == self.p.data_out => self.data(*sid, data.len(), false),
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the device function
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UaspFault {
    #[default]
    None,
    /// SENSE IU with another tag than the command (UASP-5).
    WrongTag,
    /// SENSE IU one byte too short (UASP-4).
    ShortSense,
    /// SENSE IU without the READ READY IU before the data (UASP-6).
    SenseBeforeData,
    /// A RESPONSE IU with an undefined code for a task management function (UASP-7).
    BadTmResponse,
    /// SENSE IU with status 01h (UASP-8).
    BadStatus,
}

struct Pending {
    cdb: Vec<u8>,
    want_out: usize,
    got: Vec<u8>,
}

pub struct UaspFn {
    pub disk: Disk,
    pub fault: UaspFault,
    pub alt: u8,
    ss: bool,
    status: VecDeque<(u16, Vec<u8>)>,
    data_in: BTreeMap<u16, Vec<u8>>,
    sense_after: BTreeMap<u16, Vec<u8>>,
    pending: BTreeMap<u16, Pending>,
    pub cmds: u64,
}

impl UaspFn {
    pub fn new(salt: u64, ss: bool) -> UaspFn {
        UaspFn { disk: Disk::new(salt), fault: UaspFault::None, alt: 0, ss, status: VecDeque::new(), data_in: BTreeMap::new(), sense_after: BTreeMap::new(), pending: BTreeMap::new(), cmds: 0 }
    }

    pub fn body_for(rate: Rate) -> Vec<u8> {
        let m = crate::cdc::bulk_mps(rate);
        let ss = rate == Rate::Ss;
        let mut v = iface_desc(0, 0, 2, CLS_MSC, SUB_SCSI, PROTO_BOT);
        v.extend(ep_desc(0x81, 2, m, 0));
        if ss {
            v.extend(ss_companion(0, 0, 0));
        }
        v.extend(ep_desc(0x01, 2, m, 0));
        if ss {
            v.extend(ss_companion(0, 0, 0));
        }
        v.extend(iface_desc(0, 1, 4, CLS_MSC, SUB_SCSI, PROTO_UAS));
        for (addr, id, streams) in [(0x01u8, PIPE_CMD, 0u8), (0x82, PIPE_STATUS, 4), (0x83, PIPE_DATA_IN, 4), (0x02, PIPE_DATA_OUT, 4)] {
            v.extend(ep_desc(addr, 2, m, 0));
            if ss {
                v.extend(ss_companion(15, streams, 0));
            }
            v.extend([4, 0x24, id, 0]);
        }
        v
    }

    fn sid(&self, tag: u16) -> u16 {
        if self.ss { tag } else { 0 }
    }

    fn finish_cmd(&mut self, tag: u16, cdb: &[u8], out: &[u8]) {
        let ex = self.disk.run(cdb, out);
        let want_in = matches!(scsi::intent(cdb, self.disk.bs as usize), scsi::Intent::In(_) | scsi::Intent::InMax(_));
        let mut sense = Vec::new();
        let mut status = 0u8;
        if ex.status != 0 {
            status = 2;
            let mut r = Disk::new(0);
            let _ = &mut r;
            sense = vec![0x70, 0, 5, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0x21, 0, 0, 0, 0, 0];
        }
        let stag = if self.fault == UaspFault::WrongTag { tag ^ 0x100 } else { tag };
        let mut s = sense_iu(stag, if self.fault == UaspFault::BadStatus { 1 } else { status }, &sense);
        if self.fault == UaspFault::ShortSense {
            s.pop();
        }
        if want_in && !ex.data_in.is_empty() {
            if self.fault == UaspFault::SenseBeforeData {
                self.status.push_back((self.sid(tag), s));
            } else {
                self.status.push_back((self.sid(tag), ready_iu(IU_READ_READY, tag)));
                self.sense_after.insert(tag, s);
            }
            self.data_in.insert(tag, ex.data_in);
        } else {
            self.status.push_back((self.sid(tag), s));
        }
    }
}

impl Function for UaspFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(0, 0, 0)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        (UaspFn::body_for(rate), 1)
    }
    fn class_ctl(&mut self, s: &Setup, _out: &[u8]) -> Ctl {
        if s.bm_request_type == 0xA1 && s.b_request == 0xFE && s.w_length == 1 {
            return Ctl::Data(vec![0]);
        }
        if s.bm_request_type == 0x21 && s.b_request == 0xFF {
            return Ctl::Data(Vec::new());
        }
        Ctl::Stall
    }
    fn set_alt(&mut self, iface: u8, alt: u8) -> bool {
        if iface != 0 || alt > 1 {
            return false;
        }
        self.alt = alt;
        self.status.clear();
        self.data_in.clear();
        self.pending.clear();
        true
    }
    fn bulk_out(&mut self, ep: u8, sid: u16, data: &[u8]) -> Out {
        if self.alt != 1 {
            return Out::Stall;
        }
        match ep & 0xF {
            1 => {
                let b = B(data);
                let tag = (u16::from(b.u8(2)) << 8) | u16::from(b.u8(3));
                match b.u8(0) {
                    IU_COMMAND if data.len() >= 32 => {
                        if self.pending.contains_key(&tag) || self.data_in.contains_key(&tag) {
                            self.status.push_back((self.sid(tag), response_iu(tag, RESP_OVERLAPPED)));
                            return Out::Ack;
                        }
                        self.cmds += 1;
                        let cdb: Vec<u8> = data.get(16..).unwrap_or(&[]).to_vec();
                        let cdb: Vec<u8> = cdb.into_iter().take(scsi::cdb_len(B(data).u8(16)).unwrap_or(16)).collect();
                        match scsi::intent(&cdb, self.disk.bs as usize) {
                            scsi::Intent::Out(n) => {
                                self.pending.insert(tag, Pending { cdb, want_out: n, got: Vec::new() });
                                self.status.push_back((self.sid(tag), ready_iu(IU_WRITE_READY, tag)));
                            }
                            _ => self.finish_cmd(tag, &cdb, &[]),
                        }
                    }
                    IU_TM if data.len() == 16 => {
                        let f = b.u8(4);
                        let code = if self.fault == UaspFault::BadTmResponse {
                            0x77
                        } else if TM_FUNCTIONS.contains(&f) {
                            RESP_COMPLETE
                        } else {
                            RESP_NOT_SUPPORTED
                        };
                        self.status.push_back((self.sid(tag), response_iu(tag, code)));
                    }
                    _ => self.status.push_back((self.sid(tag), response_iu(tag, RESP_INVALID_IU))),
                }
                Out::Ack
            }
            2 => {
                let tag = if self.ss { sid } else { self.pending.keys().next().copied().unwrap_or(0) };
                if let Some(mut p) = self.pending.remove(&tag) {
                    p.got.extend_from_slice(data);
                    if p.got.len() >= p.want_out {
                        let (cdb, got) = (p.cdb, p.got);
                        self.finish_cmd(tag, &cdb, &got);
                    } else {
                        self.pending.insert(tag, p);
                    }
                    return Out::Ack;
                }
                Out::Stall
            }
            _ => Out::Stall,
        }
    }
    fn bulk_in(&mut self, ep: u8, sid: u16, max: usize) -> In {
        if self.alt != 1 {
            return In::Stall;
        }
        match ep & 0xF {
            2 => {
                let k = if self.ss { self.status.iter().position(|(s, _)| *s == sid) } else if self.status.is_empty() { None } else { Some(0) };
                let Some(k) = k else { return In::Nak };
                let Some((_, iu)) = self.status.remove(k) else { return In::Nak };
                In::Data(iu)
            }
            3 => {
                let tag = if self.ss { sid } else { self.data_in.keys().next().copied().unwrap_or(0) };
                let Some(buf) = self.data_in.get_mut(&tag) else { return In::Nak };
                let n = max.min(buf.len());
                let out: Vec<u8> = buf.drain(..n).collect();
                if buf.is_empty() {
                    self.data_in.remove(&tag);
                    if let Some(s) = self.sense_after.remove(&tag) {
                        self.status.push_back((self.sid(tag), s));
                    }
                }
                In::Data(out)
            }
            _ => In::Stall,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the host driver
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct UaspRun {
    pub seed: u64,
    /// Host defect: 1 a tag of 0 (UASP-5), 2 a COMMAND IU one byte too long (UASP-4), 3 the same tag for two commands outstanding
    /// (UASP-9), 4 a TASK MANAGEMENT IU of 15 bytes (UASP-4).
    pub hfault: u32,
}

/// Run a command over the four pipes; returns (Data-In, SENSE IU status).
pub async fn uasp_cmd<P: Pipe>(p: &mut P, ports: &UaspPorts, tag: u16, cdb: &[u8], dtl: usize, out: &[u8], ss: bool) -> Result<(Vec<u8>, u8), String> {
    let sid = if ss { tag } else { 0 };
    p.bulk_out(ports.cmd, 0, &command_iu(tag, 0, cdb), false).await.map_err(|e| format!("COMMAND IU: {e:?}"))?;
    let mut data = Vec::new();
    for _ in 0..16 {
        let iu = loop {
            match p.bulk_in(ports.status, sid, 512).await {
                Ok(d) => break d,
                Err(XErr::Nak) => p.wait(1_000_000_000).await,
                Err(e) => return Err(format!("status pipe: {e:?}")),
            }
        };
        let b = B(&iu);
        match b.u8(0) {
            IU_READ_READY => {
                data = p.bulk_in(ports.data_in, sid, dtl).await.map_err(|e| format!("data-in: {e:?}"))?;
            }
            IU_WRITE_READY => {
                p.bulk_out(ports.data_out, sid, out, false).await.map_err(|e| format!("data-out: {e:?}"))?;
            }
            IU_SENSE => return Ok((data, b.u8(6))),
            IU_RESPONSE => return Err(format!("RESPONSE IU code {:#x}", b.u8(7))),
            x => return Err(format!("unexpected IU {x:#x}")),
        }
    }
    Err("no SENSE IU".into())
}

/// A UAS session: select the UAS alternate setting, commands without data, with Data-In and Data-Out, several tags in flight on
/// SuperSpeed, a task management function, the sense of a failed command.
pub async fn uasp_session<P: Pipe>(p: &mut P, o: &UaspRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let ports = uasp_ports(&cfg).ok_or("no UAS interface")?;
    let ss = p.rate() == Rate::Ss;
    p.set_interface(ports.iface, ports.alt).await.map_err(|e| format!("SET_INTERFACE: {e:?}"))?;
    let mut rng = Prng::new(o.seed);
    let mut tag = 0x100u16 + (rng.below(0x400) as u16);
    let next = |t: &mut u16| {
        *t += 1;
        *t
    };
    let t0 = if o.hfault == 1 { 0 } else { next(&mut tag) };
    let (_, st) = uasp_cmd(p, &ports, t0, &scsi::cdb_tur(), 0, &[], ss).await?;
    if st != 0 {
        return Err(format!("TEST UNIT READY status {st}"));
    }
    let t = next(&mut tag);
    let (inq, _) = uasp_cmd(p, &ports, t, &scsi::cdb_inquiry(36), 36, &[], ss).await?;
    if inq.len() != 36 {
        return Err(format!("INQUIRY returned {} bytes", inq.len()));
    }
    let n = rng.range(1, 4) as u32;
    let lba = rng.range(8, 200) as u32;
    let data = rng.bytes(512 * n as usize);
    let t = next(&mut tag);
    uasp_cmd(p, &ports, t, &scsi::cdb_rw10(true, lba, n as u16), 0, &data, ss).await?;
    let t = next(&mut tag);
    let (back, _) = uasp_cmd(p, &ports, t, &scsi::cdb_rw10(false, lba, n as u16), 512 * n as usize, &[], ss).await?;
    if back != data {
        return Err("READ returned different data".into());
    }
    // a failing command: SENSE IU with CHECK CONDITION
    let t = next(&mut tag);
    let (_, st) = uasp_cmd(p, &ports, t, &scsi::cdb_rw10(false, 0x00FF_FFF0, 1), 0, &[], ss).await?;
    if st != 2 {
        return Err(format!("READ beyond the end ended with status {st}"));
    }
    if o.hfault == 2 {
        let mut c = command_iu(next(&mut tag), 0, &scsi::cdb_tur());
        c.push(0);
        let _ = p.bulk_out(ports.cmd, 0, &c, false).await;
    }
    if o.hfault == 4 {
        let mut m = tm_iu(next(&mut tag), 0x08, 0, 0);
        m.pop();
        let _ = p.bulk_out(ports.cmd, 0, &m, false).await;
    }
    if o.hfault == 3 {
        let t = next(&mut tag);
        let _ = p.bulk_out(ports.cmd, 0, &command_iu(t, 0, &scsi::cdb_tur()), false).await;
        let _ = p.bulk_out(ports.cmd, 0, &command_iu(t, 0, &scsi::cdb_tur()), false).await;
    }
    // task management: a defined function completes, an undefined one is not supported
    let mut tms = 0;
    for f in [0x08u8, 0x03] {
        let t = next(&mut tag);
        p.bulk_out(ports.cmd, 0, &tm_iu(t, f, 0, 0), false).await.map_err(|e| format!("TM IU: {e:?}"))?;
        loop {
            match p.bulk_in(ports.status, if ss { t } else { 0 }, 64).await {
                Ok(d) => {
                    let want = if f == 0x08 { RESP_COMPLETE } else { RESP_NOT_SUPPORTED };
                    if B(&d).u8(0) != IU_RESPONSE || B(&d).u8(7) != want {
                        return Err(format!("task management function {f:#x}: {d:02x?}"));
                    }
                    tms += 1;
                    break;
                }
                Err(XErr::Nak) => p.wait(1_000_000_000).await,
                Err(e) => return Err(format!("TM response: {e:?}")),
            }
        }
    }
    p.set_interface(ports.iface, 0).await.map_err(|e| format!("SET_INTERFACE 0: {e:?}"))?;
    Ok(format!("uasp cmds=5 tm={tms} blocks={n} ss={}", u8::from(ss)))
}
