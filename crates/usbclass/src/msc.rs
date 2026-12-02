// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB Mass Storage Class, Bulk-Only Transport (BOT 1.0, `usbmassbulk_10.txt`) with the SCSI command subset of [`crate::scsi`]:
//! descriptor builders and validators, the CBW / CSW codec, the BOT checker (CBW / CSW fields, Reset Recovery, the thirteen cases,
//! the SCSI data formats), a device-side BOT function with a RAM disk and the host-side driver with its thirteen-case session.
//!
//! The checker works on the transfers observed ([`Ev`]), not on what the driver intended: the data stage ends at a short transfer, a
//! stall or the announced length, and what follows on the Bulk-In endpoint is the CSW.

use crate::Ps;
use crate::bytes::B;
use crate::mon::ClassCheck;
use crate::rules::{Rule, Vs};
use crate::scsi::{self, Disk, Intent, op};
use crate::walk::{Cfg, Iface};
use crate::xfer::{Ev, R, Rate, XErr};
use periph::Violation;
use std::collections::BTreeMap;
use usb::desc::Setup;

pub const CLS_MSC: u8 = 0x08;
pub const SUB_SCSI: u8 = 0x06;
pub const PROTO_BOT: u8 = 0x50;
pub const PROTO_UAS: u8 = 0x62;
pub const CBW_SIG: u32 = 0x4342_5355;
pub const CSW_SIG: u32 = 0x5342_5355;
pub const REQ_GET_MAX_LUN: u8 = 0xFE;
pub const REQ_RESET: u8 = 0xFF;

/// A Command Block Wrapper (BOT 5.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cbw {
    pub tag: u32,
    pub dtl: u32,
    pub flags: u8,
    pub lun: u8,
    pub cb_len: u8,
    pub cb: [u8; 16],
}

impl Cbw {
    pub fn new(tag: u32, dtl: u32, dir_in: bool, lun: u8, cdb: &[u8]) -> Cbw {
        let mut cb = [0u8; 16];
        for (d, s) in cb.iter_mut().zip(cdb.iter()) {
            *d = *s;
        }
        Cbw { tag, dtl, flags: if dir_in { 0x80 } else { 0 }, lun, cb_len: cdb.len() as u8, cb }
    }
    pub fn bytes(&self) -> Vec<u8> {
        let mut v = CBW_SIG.to_le_bytes().to_vec();
        v.extend_from_slice(&self.tag.to_le_bytes());
        v.extend_from_slice(&self.dtl.to_le_bytes());
        v.extend_from_slice(&[self.flags, self.lun, self.cb_len]);
        v.extend_from_slice(&self.cb);
        v
    }
    /// A valid CBW (31 bytes, signature) or `None`.
    pub fn parse(d: &[u8]) -> Option<Cbw> {
        let b = B(d);
        if d.len() != 31 || b.u32(0) != CBW_SIG {
            return None;
        }
        let mut cb = [0u8; 16];
        for (i, x) in cb.iter_mut().enumerate() {
            *x = b.u8(15 + i);
        }
        Some(Cbw { tag: b.u32(4), dtl: b.u32(8), flags: b.u8(12), lun: b.u8(13), cb_len: b.u8(14), cb })
    }
    pub fn dir_in(&self) -> bool {
        self.flags & 0x80 != 0
    }
    /// The significant bytes of the command block.
    pub fn cdb(&self) -> Vec<u8> {
        let n = usize::from(self.cb_len & 0x1F).min(16);
        self.cb.get(..n).unwrap_or(&self.cb).to_vec()
    }
}

/// A Command Status Wrapper (BOT 5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Csw {
    pub tag: u32,
    pub residue: u32,
    pub status: u8,
}

impl Csw {
    pub fn bytes(&self) -> Vec<u8> {
        let mut v = CSW_SIG.to_le_bytes().to_vec();
        v.extend_from_slice(&self.tag.to_le_bytes());
        v.extend_from_slice(&self.residue.to_le_bytes());
        v.push(self.status);
        v
    }
    pub fn parse(d: &[u8]) -> Option<Csw> {
        let b = B(d);
        if d.len() != 13 || b.u32(0) != CSW_SIG {
            return None;
        }
        Some(Csw { tag: b.u32(4), residue: b.u32(8), status: b.u8(12) })
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// descriptors
// ---------------------------------------------------------------------------------------------------------------------------------

/// What the descriptor rules need besides the configuration.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ctx {
    pub rate: Option<Rate>,
    /// iSerialNumber of the device descriptor (None: no device descriptor seen).
    pub serial: Option<u8>,
    /// bMaxPacketSize0 of the device descriptor (0: none seen).
    pub mps0: u8,
}

/// The mass storage interfaces of a configuration (alternate setting 0).
pub fn msc_ifaces(cfg: &Cfg) -> Vec<&Iface> {
    cfg.ifaces.iter().filter(|f| f.class == CLS_MSC).collect()
}

fn mps_ok(rate: Option<Rate>, mps: u16) -> bool {
    match rate {
        Some(Rate::Ls) | Some(Rate::Fs) => matches!(mps, 8 | 16 | 32 | 64),
        Some(Rate::Hs) => mps == 512,
        Some(Rate::Ss) => mps == 1024,
        None => matches!(mps, 8 | 16 | 32 | 64 | 512 | 1024),
    }
}

pub fn validate(cfg: &Cfg, cx: &Ctx, vs: &mut Vs) {
    for f in msc_ifaces(cfg) {
        if !(1..=6).contains(&f.sub) {
            vs.viol(Rule::MscIface, format!("interface {}: bInterfaceSubClass {:#x}", f.num, f.sub));
        }
        if !matches!(f.proto, 0x00 | 0x01 | PROTO_BOT | PROTO_UAS) {
            vs.viol(Rule::MscIface, format!("interface {}: bInterfaceProtocol {:#x}", f.num, f.proto));
        }
        if f.proto != PROTO_BOT && f.proto != PROTO_UAS {
            continue;
        }
        if f.proto == PROTO_BOT {
            if f.eps.len() < 2 {
                vs.viol(Rule::MscEndpoints, format!("interface {}: {} endpoints", f.num, f.eps.len()));
            }
            if !f.eps.iter().any(|e| e.ty() == 2 && e.is_in()) {
                vs.viol(Rule::MscEndpoints, format!("interface {}: no bulk IN endpoint", f.num));
            }
            if !f.eps.iter().any(|e| e.ty() == 2 && !e.is_in()) {
                vs.viol(Rule::MscEndpoints, format!("interface {}: no bulk OUT endpoint", f.num));
            }
        }
        for e in f.eps.iter().filter(|e| e.ty() == 2) {
            if e.interval != 0 {
                vs.viol(Rule::MscEndpoints, format!("interface {}: bulk endpoint {:#x} bInterval {}", f.num, e.addr, e.interval));
            }
            if !mps_ok(cx.rate, e.mps) {
                vs.viol(Rule::MscPacketSize, format!("interface {}: bulk endpoint {:#x} wMaxPacketSize {} at {:?}", f.num, e.addr, e.mps, cx.rate));
            }
        }
        if f.proto == PROTO_BOT && cx.serial == Some(0) {
            vs.viol(Rule::MscSerial, "the device descriptor has no serial number string".into());
        }
    }
}

/// The bulk-only interface and its endpoints as the driver and the checker use them.
#[derive(Clone, Debug)]
pub struct BotPorts {
    pub iface: u8,
    pub alt: u8,
    pub in_ep: u8,
    pub out_ep: u8,
    pub mps: usize,
}

pub fn bot_ports(cfg: &Cfg) -> Option<BotPorts> {
    let f = cfg.ifaces.iter().find(|f| f.class == CLS_MSC && f.proto == PROTO_BOT && f.alt == 0)?;
    let i = f.eps.iter().find(|e| e.ty() == 2 && e.is_in())?;
    let o = f.eps.iter().find(|e| e.ty() == 2 && !e.is_in())?;
    Some(BotPorts { iface: f.num, alt: f.alt, in_ep: i.number(), out_ep: o.number(), mps: usize::from(i.mps & 0x7FF) })
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the BOT checker
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Data,
    Status,
}

#[derive(Clone, Debug)]
struct Cmd {
    cbw: Cbw,
    cdb: Vec<u8>,
    phase: Ph,
    moved: u32,
    data_in: Vec<u8>,
    data_out: Vec<u8>,
    /// The Data-In transfer ended short of dCBWDataTransferLength.
    short_in: bool,
    /// The Bulk-In endpoint STALLed after the data stage.
    stall_seen: bool,
}

/// Reset Recovery progress: `Need(0)` waits for the Bulk-Only Mass Storage Reset, `Need(1)` for the clear of the Bulk-In halt,
/// `Need(2)` for the clear of the Bulk-Out halt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rec {
    Done,
    Need(u8),
}

pub struct BotCheck {
    vs: Vs,
    p: BotPorts,
    serial: u8,
    max_lun: u8,
    bs: usize,
    rc10: Option<(u64, u32)>,
    cmd: Option<Cmd>,
    rec: Rec,
    invalid: bool,
    halted_in: bool,
    halted_out: bool,
    expect_sense: bool,
    shadow: BTreeMap<u64, Vec<u8>>,
    /// The Bulk-Only alternate setting is the one selected (a UAS alternate setting of the same interface uses the same endpoints).
    active: bool,
}

impl BotCheck {
    pub fn new(p: BotPorts, serial: u8) -> BotCheck {
        BotCheck { vs: Vs::default(), p, serial, max_lun: 0, bs: 512, rc10: None, cmd: None, rec: Rec::Done, invalid: false, halted_in: false, halted_out: false, expect_sense: false, shadow: BTreeMap::new(), active: true }
    }

    fn recover(&mut self) {
        self.rec = Rec::Need(0);
    }

    fn ctl(&mut self, s: &Setup, res: &R<Vec<u8>>) {
        if s.bm_request_type == 0x80 && s.b_request == 6 && s.w_value >> 8 == 3 && self.serial != 0 && s.w_value as u8 == self.serial {
            if let Ok(d) = res {
                self.serial_string(d);
            }
        }
        if s.bm_request_type & 0x7F != 0x21 || s.w_index as u8 != self.p.iface {
            return;
        }
        let ok = res.is_ok();
        match s.b_request {
            REQ_RESET => {
                if s.bm_request_type != 0x21 || s.w_value != 0 || s.w_length != 0 {
                    self.vs.viol(Rule::BotClassRequest, format!("Bulk-Only Mass Storage Reset with bmRequestType {:#x} wValue {} wLength {}", s.bm_request_type, s.w_value, s.w_length));
                    if ok {
                        self.vs.viol(Rule::BotClassStall, "a Bulk-Only Mass Storage Reset with wrong parameters was accepted".into());
                    }
                    return;
                }
                if !ok {
                    self.vs.viol(Rule::BotClassStall, "the Bulk-Only Mass Storage Reset was not accepted".into());
                    return;
                }
                self.cmd = None;
                if self.rec == Rec::Need(0) {
                    self.rec = Rec::Need(1);
                }
            }
            REQ_GET_MAX_LUN => {
                let good = s.bm_request_type == 0xA1 && s.w_value == 0 && s.w_length == 1;
                if !good {
                    self.vs.viol(Rule::BotClassRequest, format!("Get Max LUN with bmRequestType {:#x} wValue {} wLength {}", s.bm_request_type, s.w_value, s.w_length));
                    if ok {
                        self.vs.viol(Rule::BotClassStall, "a Get Max LUN with wrong parameters was accepted".into());
                    }
                    return;
                }
                match res {
                    Ok(d) => {
                        if d.len() != 1 {
                            self.vs.viol(Rule::BotClassStall, format!("Get Max LUN returned {} bytes", d.len()));
                        }
                        let m = B(d).u8(0);
                        if m > 15 {
                            self.vs.viol(Rule::BotClassStall, format!("Get Max LUN returned {m}"));
                        }
                        self.max_lun = m.min(15);
                    }
                    Err(_) => self.max_lun = 0,
                }
            }
            r => {
                if ok {
                    self.vs.viol(Rule::BotClassStall, format!("class request {r:#x} was accepted by a Bulk-Only interface"));
                }
            }
        }
    }

    fn serial_string(&mut self, d: &[u8]) {
        let n = d.len().saturating_sub(2) / 2;
        if n < 12 {
            self.vs.viol(Rule::MscSerial, format!("serial number of {n} characters"));
        }
        for i in 0..n {
            let c = B(d).u16(2 + 2 * i);
            if !(0x30..=0x39).contains(&c) && !(0x41..=0x46).contains(&c) {
                self.vs.viol(Rule::MscSerial, format!("serial number character {c:#06x}"));
                break;
            }
        }
    }

    fn cbw(&mut self, c: &Cbw) {
        if c.flags & 0x7F != 0 {
            self.vs.viol(Rule::BotCbwFlags, format!("bmCBWFlags {:#x}", c.flags));
        }
        if c.lun >> 4 != 0 {
            self.vs.viol(Rule::BotCbwFlags, format!("bCBWLUN {:#x}", c.lun));
        }
        if c.cb_len & 0xE0 != 0 {
            self.vs.viol(Rule::BotCbwFlags, format!("bCBWCBLength {:#x}", c.cb_len));
        }
        let n = c.cb_len & 0x1F;
        if n == 0 {
            self.vs.viol(Rule::BotCbLength, "bCBWCBLength 0".into());
        } else if n > 16 {
            self.vs.viol(Rule::BotCbLength, format!("bCBWCBLength {n}"));
        } else if scsi::cdb_len(c.cb[0]).is_some_and(|l| l != usize::from(n)) {
            self.vs.viol(Rule::ScsiCdbLength, format!("operation code {:#x} with bCBWCBLength {n}", c.cb[0]));
        }
        if c.lun & 0xF > self.max_lun {
            self.vs.viol(Rule::BotLun, format!("bCBWLUN {} but the highest LUN is {}", c.lun & 0xF, self.max_lun));
        }
    }

    fn bulk_out(&mut self, data: &[u8], res: &R<()>) {
        let cbw = Cbw::parse(data);
        if let Some(c) = &cbw {
            if self.halted_out {
                self.vs.viol(Rule::BotClearStall, "CBW on a Bulk-Out endpoint whose halt was not cleared".into());
            }
            if let Rec::Need(_) = self.rec {
                self.vs.viol(Rule::BotRecovery, "CBW before Reset Recovery completed".into());
            }
            if self.cmd.is_some() {
                self.vs.viol(Rule::BotQueue, "CBW while the previous command has no CSW yet".into());
            }
            self.cbw(c);
            match res {
                Ok(()) => {
                    let cdb = c.cdb();
                    let ph = if c.dtl == 0 { Ph::Status } else { Ph::Data };
                    self.cmd = Some(Cmd { cbw: c.clone(), cdb, phase: ph, moved: 0, data_in: Vec::new(), data_out: Vec::new(), short_in: false, stall_seen: false });
                }
                Err(XErr::Stall) => {
                    if !self.invalid && self.rec == Rec::Done {
                        self.vs.viol(Rule::BotAccept, "a valid CBW was answered with STALL".into());
                    }
                    self.halted_out = true;
                    self.recover();
                }
                Err(_) => {}
            }
            return;
        }
        let Some(c) = self.cmd.as_mut() else {
            // a transfer in the command slot that is not a CBW
            self.vs.viol(Rule::BotCbwValid, format!("command transport of {} bytes is not a CBW", data.len()));
            self.invalid = true;
            self.recover();
            if *res == Err(XErr::Stall) {
                self.halted_out = true;
            }
            return;
        };
        if c.phase != Ph::Data {
            return;
        }
        c.moved = c.moved.saturating_add(data.len() as u32);
        c.data_out.extend_from_slice(data);
        if c.moved > c.cbw.dtl {
            self.vs.viol(Rule::BotDataLength, format!("{} bytes of Data-Out for dCBWDataTransferLength {}", c.moved, c.cbw.dtl));
        }
        if *res == Err(XErr::Stall) {
            self.halted_out = true;
            c.phase = Ph::Status;
        } else if c.moved >= c.cbw.dtl {
            c.phase = Ph::Status;
        }
    }

    fn bulk_in(&mut self, max: usize, res: &R<Vec<u8>>) {
        if self.halted_in {
            self.vs.viol(Rule::BotClearStall, "Bulk-In transfer on an endpoint whose halt was not cleared".into());
        }
        if self.invalid {
            if *res == Err(XErr::Stall) {
                self.halted_in = true;
            } else {
                self.vs.viol(Rule::BotInvalidStall, "Bulk-In was not STALLed after a CBW that is not valid".into());
            }
            return;
        }
        let Some(c) = self.cmd.as_mut() else {
            if *res == Err(XErr::Stall) {
                self.halted_in = true;
            }
            return;
        };
        if c.phase == Ph::Data && c.cbw.dir_in() {
            match res {
                Ok(d) => {
                    if c.moved.saturating_add(d.len() as u32) > c.cbw.dtl {
                        self.vs.viol(Rule::BotOverrun, format!("{} bytes of Data-In for dCBWDataTransferLength {}", c.moved.saturating_add(d.len() as u32), c.cbw.dtl));
                    }
                    c.moved = c.moved.saturating_add(d.len() as u32);
                    c.data_in.extend_from_slice(d);
                    if d.len() < max || c.moved >= c.cbw.dtl {
                        c.phase = Ph::Status;
                        c.short_in = c.moved < c.cbw.dtl;
                    }
                }
                Err(XErr::Stall) => {
                    self.halted_in = true;
                    c.phase = Ph::Status;
                    c.stall_seen = true;
                    c.short_in = c.moved < c.cbw.dtl;
                }
                Err(XErr::Proto(_)) => self.vs.viol(Rule::BotOverrun, format!("Data-In longer than the {max} bytes asked for")),
                Err(_) => {}
            }
            return;
        }
        match res {
            Ok(d) => {
                if c.short_in && !c.stall_seen {
                    self.vs.viol(Rule::BotShortStall, format!("Data-In of {} bytes for {} was not followed by a STALL", c.moved, c.cbw.dtl));
                }
                let c = c.clone();
                self.csw(&c, d);
            }
            Err(XErr::Stall) => {
                c.stall_seen = true;
                self.halted_in = true;
            }
            Err(_) => {}
        }
    }

    fn csw(&mut self, c: &Cmd, d: &[u8]) {
        self.cmd = None;
        let Some(w) = Csw::parse(d) else {
            self.vs.viol(Rule::BotCswValid, format!("CSW of {} bytes, signature {:#x}", d.len(), B(d).u32(0)));
            self.recover();
            return;
        };
        if w.tag != c.cbw.tag {
            self.vs.viol(Rule::BotCswTag, format!("dCSWTag {:#x} for dCBWTag {:#x}", w.tag, c.cbw.tag));
        }
        if w.status > 2 {
            self.vs.viol(Rule::BotCswStatus, format!("bCSWStatus {}", w.status));
            self.recover();
            return;
        }
        if w.status == 2 {
            self.recover();
            return;
        }
        let dtl = c.cbw.dtl;
        if w.residue > dtl {
            self.vs.viol(Rule::BotResidueRange, format!("dCSWDataResidue {} for dCBWDataTransferLength {dtl}", w.residue));
            return;
        }
        let claims_too_much = dtl - w.residue > c.moved;
        if claims_too_much {
            self.vs.viol(Rule::BotResidueData, format!("residue {} claims {} bytes processed, {} moved", w.residue, dtl - w.residue, c.moved));
        }
        self.cases(c, &w, !claims_too_much);
        if w.status == 1 {
            self.expect_sense = c.cdb.first() != Some(&op::REQUEST_SENSE);
        } else {
            self.scsi_data(c);
        }
    }

    /// The thirteen cases (BOT 6.7) for a CSW with status 00h or 01h. A command that failed (01h) is not judged against its intent:
    /// the device may fail the command before it moves data.
    fn cases(&mut self, c: &Cmd, w: &Csw, check_residue: bool) {
        let dtl = c.cbw.dtl;
        let it = scsi::intent(&c.cdb, self.bs);
        let (want_in, want_out, exact): (usize, usize, bool) = match it {
            Intent::None => (0, 0, true),
            Intent::In(n) => (n, 0, true),
            Intent::InMax(n) => (n, 0, false),
            Intent::Out(n) => (0, n, true),
        };
        let dev_in = want_in > 0;
        let dev_out = want_out > 0;
        let host_in = dtl > 0 && c.cbw.dir_in();
        let host_out = dtl > 0 && !c.cbw.dir_in();
        let disagree = (dtl == 0 && (dev_in || dev_out))
            || (host_in && (dev_out || want_in > dtl as usize && exact))
            || (host_out && (dev_in || want_out > dtl as usize));
        if disagree {
            if w.status == 0 {
                self.vs.viol(Rule::BotPhaseError, format!("host expectation (dtl {dtl}, in {host_in}) disagrees with the command ({it:?}) but the status is Passed"));
            }
            return;
        }
        if w.status == 1 {
            return;
        }
        let moved_by_device = if host_in { want_in.min(dtl as usize) } else { want_out.min(dtl as usize) };
        if check_residue && exact && w.residue as usize != dtl as usize - moved_by_device {
            self.vs.viol(Rule::BotCaseResidue, format!("residue {} for dtl {dtl} and {moved_by_device} bytes moved", w.residue));
        }
    }

    fn scsi_data(&mut self, c: &Cmd) {
        let b = B(&c.cdb);
        let d = &c.data_in;
        let host_in = c.cbw.dtl > 0 && c.cbw.dir_in();
        let dtl = c.cbw.dtl as usize;
        match b.u8(0) {
            op::INQUIRY if b.u8(1) & 1 == 0 && host_in => {
                let alloc = usize::from(b.u16(3).swap_bytes()).min(dtl);
                if alloc >= 36 {
                    if d.len() < 36 {
                        self.vs.viol(Rule::ScsiInquiry, format!("INQUIRY data of {} bytes", d.len()));
                    } else if usize::from(B(d).u8(4)) + 5 != d.len() {
                        self.vs.viol(Rule::ScsiInquiry, format!("INQUIRY additional length {} for {} bytes", B(d).u8(4), d.len()));
                    }
                }
            }
            op::READ_CAPACITY10 if host_in && dtl >= 8 => {
                if d.len() != 8 {
                    self.vs.viol(Rule::ScsiCapacity, format!("READ CAPACITY(10) returned {} bytes", d.len()));
                    return;
                }
                let bs = scsi::be32(&B(d), 4);
                if bs < 512 || !bs.is_power_of_two() {
                    self.vs.viol(Rule::ScsiCapacity, format!("block length {bs}"));
                    return;
                }
                self.bs = bs as usize;
                self.rc10 = Some((u64::from(scsi::be32(&B(d), 0)), bs));
            }
            op::SERVICE_ACTION_IN16 if b.u8(1) & 0x1F == 0x10 && host_in && dtl >= 12 => {
                if d.len() < 12 {
                    self.vs.viol(Rule::ScsiCapacity, format!("READ CAPACITY(16) returned {} bytes", d.len()));
                    return;
                }
                let (last, bs) = (scsi::be64(&B(d), 0), scsi::be32(&B(d), 8));
                if let Some((l10, b10)) = self.rc10
                    && (l10 != last.min(0xFFFF_FFFF) || b10 != bs)
                {
                    self.vs.viol(Rule::ScsiCapacity, format!("READ CAPACITY(16) {last}/{bs} disagrees with READ CAPACITY(10) {l10}/{b10}"));
                }
            }
            op::REQUEST_SENSE if host_in => {
                let alloc = usize::from(b.u8(4)).min(dtl);
                if alloc >= 18 && d.len() < 18 {
                    self.vs.viol(Rule::ScsiSense, format!("sense data of {} bytes", d.len()));
                } else if d.len() >= 8 && usize::from(B(d).u8(7)) + 8 != d.len() {
                    self.vs.viol(Rule::ScsiSense, format!("sense additional length {} for {} bytes", B(d).u8(7), d.len()));
                }
                if d.len() >= 8 && !matches!(B(d).u8(0) & 0x7F, 0x70 | 0x71) {
                    self.vs.viol(Rule::ScsiSense, format!("sense response code {:#x}", B(d).u8(0)));
                }
                if self.expect_sense && d.len() >= 3 && B(d).u8(2) & 0xF == 0 {
                    self.vs.viol(Rule::ScsiSenseKey, "REQUEST SENSE after a failed command reports NO SENSE".into());
                }
                self.expect_sense = false;
            }
            op::WRITE10 | op::WRITE16 if !host_in => {
                if let Some((l, n)) = Disk::span(&c.cdb) {
                    let bs = self.bs;
                    for i in 0..n.min(64) {
                        let s = i as usize * bs;
                        self.shadow.insert(l.saturating_add(i), c.data_out.get(s..s + bs).unwrap_or(&[]).to_vec());
                    }
                }
            }
            op::READ10 | op::READ16 if host_in => {
                if let Some((l, n)) = Disk::span(&c.cdb) {
                    let bs = self.bs;
                    for i in 0..n.min(64) {
                        let s = i as usize * bs;
                        if let Some(w) = self.shadow.get(&l.saturating_add(i))
                            && d.get(s..s + bs) != Some(w.as_slice())
                        {
                            self.vs.viol(Rule::ScsiData, format!("block {} read back differently from what was written", l.saturating_add(i)));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn clear(&mut self, ep: u8) {
        let is_in = ep & 0x80 != 0;
        if ep & 0xF != (if is_in { self.p.in_ep } else { self.p.out_ep }) {
            return;
        }
        if is_in {
            self.halted_in = false;
        } else {
            self.halted_out = false;
        }
        match (self.rec, is_in) {
            (Rec::Need(1), true) => self.rec = Rec::Need(2),
            (Rec::Need(2), false) => {
                self.rec = Rec::Done;
                self.invalid = false;
                self.cmd = None;
            }
            (Rec::Need(_), _) => {
                self.vs.viol(Rule::BotRecovery, "the halts were cleared out of order or before the Bulk-Only Mass Storage Reset".into());
            }
            (Rec::Done, _) => {}
        }
    }
}

impl ClassCheck for BotCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::SetIf { iface, alt, res: Ok(()) } if *iface == self.p.iface => {
                self.active = *alt == self.p.alt;
                self.cmd = None;
            }
            Ev::Ctl { s, res, .. } => self.ctl(s, res),
            Ev::BulkOut { ep, data, res, .. } if self.active && ep & 0xF == self.p.out_ep => self.bulk_out(data, res),
            Ev::BulkIn { ep, max, res, .. } if self.active && ep & 0xF == self.p.in_ep => self.bulk_in(*max, res),
            Ev::ClearHalt { ep, res: Ok(()) } => self.clear(*ep),
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

