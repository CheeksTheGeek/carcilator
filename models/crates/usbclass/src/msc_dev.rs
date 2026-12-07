// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The device-side Bulk-Only Transport function: a SCSI RAM disk behind CBW / data / CSW, with the thirteen cases of BOT 6.7 decided
//! from the command's intent ([`crate::scsi::intent`]) against the host's direction and length, Phase Error, the short Data-In
//! STALL, the invalid-CBW state that waits for Reset Recovery, and one switch per deliberate defect.

use crate::dev::{Ctl, DevInfo, Function, In, Out};
use crate::msc::{CLS_MSC, Cbw, Csw, PROTO_BOT, REQ_GET_MAX_LUN, REQ_RESET, SUB_SCSI};
use crate::scsi::{self, Disk, Intent, op};
use crate::xfer::Rate;
use usb::desc::Setup;

use crate::cdc::{ep_desc, iface_desc, ss_companion};

/// Deliberate defects of the BOT function.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BotFault {
    #[default]
    None,
    /// CSW signature wrong (BOT-10).
    CswSignature,
    /// dCSWTag is not the CBW's (BOT-11).
    CswTag,
    /// bCSWStatus 3 (BOT-12).
    CswStatus3,
    /// dCSWDataResidue larger than dCBWDataTransferLength (BOT-13).
    ResidueTooBig,
    /// Residue 0 although the Data-In was short (BOT-14).
    ResidueLie,
    /// Passed instead of Phase Error when the host expects no data but the command moves some (BOT-15).
    NoPhaseError,
    /// Residue 0 in case (5): Hi > Di (BOT-16, together with BOT-14 when the residue claims more data than moved: this defect keeps
    /// the claim consistent by padding the Data-In to dCBWDataTransferLength).
    PadWithoutResidue,
    /// No STALL after a short Data-In (BOT-17).
    NoShortStall,
    /// Data-In longer than dCBWDataTransferLength (BOT-18).
    Overrun,
    /// An invalid CBW does not stall Bulk-In (BOT-19).
    NoInvalidStall,
    /// Get Max LUN returns no data (BOT-20).
    MaxLunEmpty,
    /// Get Max LUN returns 16 (BOT-20).
    MaxLunTooBig,
    /// The Bulk-Only Mass Storage Reset STALLs (BOT-20).
    ResetStalls,
    /// A valid CBW is STALLed after a reset (BOT-21).
    StallAfterReset,
    /// READ CAPACITY(10) reports a different last LBA than READ CAPACITY(16) (SCSI-2).
    CapacityMismatch,
    /// INQUIRY data of 35 bytes (SCSI-1).
    ShortInquiry,
    /// REQUEST SENSE returns NO SENSE after a failed command (SCSI-4).
    SenseNoKey,
    /// A WRITE is stored as garbage (SCSI-5).
    LostWrite,
    /// REQUEST SENSE data with a wrong additional length (SCSI-3).
    BadSenseLength,
}

/// How a Data-Out stage ends.
#[derive(Clone, Debug)]
enum Fin {
    /// Execute the command with the data received (cases 11, 12).
    Run,
    /// Send this CSW once the data is in (cases 9, 10, 13: the data is accepted up to dCBWDataTransferLength and discarded).
    Csw(Csw),
}

#[derive(Clone, Debug)]
enum St {
    Idle,
    /// Data-Out in progress: the host sends `cbw.dtl` bytes, `got` so far.
    DataOut { cbw: Cbw, got: Vec<u8>, fin: Fin },
    /// Data-In staged (`buf`), CSW to follow.
    DataIn { buf: Vec<u8>, csw: Csw },
    /// The CSW is next on Bulk-In.
    Status(Csw),
    /// Waiting for Reset Recovery (a CBW that was not valid).
    Stuck,
}

pub struct BotFn {
    pub disk: Disk,
    pub fault: BotFault,
    pub max_lun: u8,
    st: St,
    stall_in_next: bool,
    after_reset: bool,
    pub cmds: u64,
    pub phase_errors: u64,
    /// dCBWDataTransferLength of the command in progress (the host's request, for the packet-level model).
    dtl: u32,
}

impl BotFn {
    pub fn new(salt: u64) -> BotFn {
        BotFn { disk: Disk::new(salt), fault: BotFault::None, max_lun: 0, st: St::Idle, stall_in_next: false, after_reset: false, cmds: 0, phase_errors: 0, dtl: 0 }
    }

    /// The configuration body: one interface, bulk OUT 1, bulk IN 1, SCSI transparent command set, Bulk-Only protocol.
    pub fn body_for(rate: Rate) -> Vec<u8> {
        let m = crate::cdc::bulk_mps(rate);
        let mut v = iface_desc(0, 0, 2, CLS_MSC, SUB_SCSI, PROTO_BOT);
        v.extend(ep_desc(0x81, 2, m, 0));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 0));
        }
        v.extend(ep_desc(0x01, 2, m, 0));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 0));
        }
        v
    }

    fn csw(&self, cbw: &Cbw, residue: u32, status: u8) -> Csw {
        let mut w = Csw { tag: cbw.tag, residue, status };
        match self.fault {
            BotFault::CswTag => w.tag ^= 0x100,
            BotFault::CswStatus3 => w.status = 3,
            BotFault::ResidueTooBig => w.residue = cbw.dtl.wrapping_add(1),
            _ => {}
        }
        w
    }

    fn csw_bytes(&self, w: &Csw) -> Vec<u8> {
        let mut b = w.bytes();
        if self.fault == BotFault::CswSignature {
            b.splice(0..1, [0x54]);
        }
        b
    }

    /// Execute `cbw`'s command (with the Data-Out `out`) and stage its result: Data-In, then the CSW.
    fn execute(&mut self, cbw: &Cbw, out: &[u8]) {
        let cdb = cbw.cdb();
        let dtl = cbw.dtl as usize;
        let it = scsi::intent(&cdb, self.disk.bs as usize);
        let first = cdb.first().copied().unwrap_or(0);
        let junk;
        let out = if self.fault == BotFault::LostWrite && first == op::WRITE10 {
            junk = vec![0x55u8; out.len()];
            &junk[..]
        } else {
            out
        };
        let mut ex = if self.fault == BotFault::CapacityMismatch && first == op::READ_CAPACITY10 {
            self.disk.rc10_off_by_one = true;
            let e = self.disk.run(&cdb, &[]);
            self.disk.rc10_off_by_one = false;
            e
        } else {
            self.disk.run(&cdb, out)
        };
        if self.fault == BotFault::ShortInquiry && first == op::INQUIRY {
            ex.data_in.truncate(35);
        }
        if self.fault == BotFault::SenseNoKey && first == op::REQUEST_SENSE {
            if let Some(k) = ex.data_in.get_mut(2) {
                *k = 0;
            }
        }
        if self.fault == BotFault::BadSenseLength && first == op::REQUEST_SENSE {
            if let Some(k) = ex.data_in.get_mut(7) {
                *k = 9;
            }
        }
        let host_in = dtl > 0 && cbw.dir_in();
        let status = ex.status;
        let mut buf = ex.data_in;
        let sent = if host_in { buf.len().min(dtl) } else { 0 };
        if host_in {
            if self.fault == BotFault::Overrun {
                buf.resize(dtl + 1, 0xA5);
            } else if self.fault == BotFault::PadWithoutResidue && sent < dtl {
                buf.resize(dtl, 0);
            } else {
                buf.truncate(dtl);
            }
        } else {
            buf.clear();
        }
        let processed = match it {
            Intent::Out(n) if !host_in => n.min(dtl),
            _ => sent,
        };
        let processed = if status == 1 { 0 } else { processed };
        let mut residue = (dtl - processed) as u32;
        if (self.fault == BotFault::ResidueLie || self.fault == BotFault::PadWithoutResidue) && host_in && sent < dtl && status == 0 {
            residue = 0;
        }
        let w = self.csw(cbw, residue, status);
        if host_in {
            self.stall_in_next = sent < dtl && (self.fault != BotFault::NoShortStall || sent == 0) && self.fault != BotFault::PadWithoutResidue;
        }
        self.st = if host_in && !buf.is_empty() { St::DataIn { buf, csw: w } } else { St::Status(w) };
    }

    /// A valid CBW arrived.
    fn accept(&mut self, cbw: Cbw) {
        self.cmds += 1;
        let cdb = cbw.cdb();
        let it = scsi::intent(&cdb, self.disk.bs as usize);
        let dtl = cbw.dtl as usize;
        let host_in = dtl > 0 && cbw.dir_in();
        let host_out = dtl > 0 && !cbw.dir_in();
        let (want_in, want_out) = match it {
            Intent::None => (0, 0),
            Intent::In(n) | Intent::InMax(n) => (n, 0),
            Intent::Out(n) => (0, n),
        };
        let exact_in = matches!(it, Intent::In(_));
        let disagree = (dtl == 0 && (want_in > 0 || want_out > 0)) || (host_in && (want_out > 0 || (exact_in && want_in > dtl))) || (host_out && (want_in > 0 || want_out > dtl));
        self.stall_in_next = false;
        if disagree {
            // Phase Error (6.6.3): Data-Out is accepted up to dCBWDataTransferLength and discarded, Data-In is cut short with a STALL
            self.phase_errors += 1;
            let status = if self.fault == BotFault::NoPhaseError && dtl == 0 { 0 } else { 2 };
            let w = self.csw(&cbw, cbw.dtl, status);
            if host_out {
                self.st = St::DataOut { cbw, got: Vec::new(), fin: Fin::Csw(w) };
            } else {
                self.stall_in_next = host_in && self.fault != BotFault::NoShortStall;
                self.st = St::Status(w);
            }
            return;
        }
        if host_out && want_out == 0 {
            // Ho > Dn (case 9): the data is accepted and discarded, the command runs without it
            let ex = self.disk.run(&cdb, &[]);
            let w = self.csw(&cbw, cbw.dtl, ex.status);
            self.st = St::DataOut { cbw, got: Vec::new(), fin: Fin::Csw(w) };
            return;
        }
        if host_out {
            self.st = St::DataOut { cbw, got: Vec::new(), fin: Fin::Run };
            return;
        }
        self.execute(&cbw, &[]);
    }
}

impl Function for BotFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(0, 0, 0)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        (BotFn::body_for(rate), 1)
    }
    fn class_ctl(&mut self, s: &Setup, _out: &[u8]) -> Ctl {
        if s.bm_request_type & 0x7F != 0x21 || s.w_index != 0 {
            return Ctl::Stall;
        }
        match s.b_request {
            REQ_RESET if s.bm_request_type == 0x21 && s.w_value == 0 && s.w_length == 0 => {
                if self.fault == BotFault::ResetStalls {
                    return Ctl::Stall;
                }
                self.st = St::Idle;
                self.stall_in_next = false;
                self.after_reset = true;
                Ctl::Data(Vec::new())
            }
            REQ_GET_MAX_LUN if s.bm_request_type == 0xA1 && s.w_value == 0 && s.w_length == 1 => {
                match self.fault {
                    BotFault::MaxLunEmpty => Ctl::Data(Vec::new()),
                    BotFault::MaxLunTooBig => Ctl::Data(vec![16]),
                    _ => Ctl::Data(vec![self.max_lun]),
                }
            }
            _ => Ctl::Stall,
        }
    }
    fn bulk_out(&mut self, ep: u8, _sid: u16, data: &[u8]) -> Out {
        if ep & 0xF != 1 {
            return Out::Stall;
        }
        match std::mem::replace(&mut self.st, St::Idle) {
            St::Idle | St::Status(_) | St::DataIn { .. } => match Cbw::parse(data) {
                Some(_) if self.after_reset && self.fault == BotFault::StallAfterReset => {
                    self.after_reset = false;
                    self.st = St::Stuck;
                    Out::Stall
                }
                Some(cbw) => {
                    self.after_reset = false;
                    self.dtl = cbw.dtl;
                    self.accept(cbw);
                    Out::Ack
                }
                None => {
                    self.st = St::Stuck;
                    Out::Ack
                }
            },
            St::Stuck => {
                self.st = St::Stuck;
                Out::Ack
            }
            St::DataOut { cbw, mut got, fin } => {
                got.extend_from_slice(data);
                if got.len() >= cbw.dtl as usize {
                    got.truncate(cbw.dtl as usize);
                    match fin {
                        Fin::Run => self.execute(&cbw, &got),
                        Fin::Csw(w) => self.st = St::Status(w),
                    }
                } else {
                    self.st = St::DataOut { cbw, got, fin };
                }
                Out::Ack
            }
        }
    }
    fn bulk_in(&mut self, ep: u8, _sid: u16, max: usize) -> In {
        if ep & 0xF != 1 {
            return In::Stall;
        }
        match std::mem::replace(&mut self.st, St::Idle) {
            St::Stuck => {
                self.st = St::Stuck;
                if self.fault == BotFault::NoInvalidStall { In::Nak } else { In::Stall }
            }
            St::Idle => In::Nak,
            St::DataOut { cbw, got, fin } => {
                self.st = St::DataOut { cbw, got, fin };
                In::Nak
            }
            St::DataIn { mut buf, csw } => {
                let n = if self.fault == BotFault::Overrun { buf.len() } else { max.min(buf.len()) };
                let rest = buf.split_off(n);
                self.st = if rest.is_empty() { St::Status(csw) } else { St::DataIn { buf: rest, csw } };
                In::Data(buf)
            }
            St::Status(w) => {
                if self.stall_in_next {
                    self.stall_in_next = false;
                    self.st = St::Status(w);
                    return In::Stall;
                }
                In::Data(self.csw_bytes(&w))
            }
        }
    }
    fn reset(&mut self) {
        self.st = St::Idle;
    }
    fn in_max_hint(&self, _ep: u8) -> Option<usize> {
        matches!(self.st, St::DataIn { .. }).then_some(self.dtl as usize)
    }
    fn out_len_hint(&self, _ep: u8) -> Option<usize> {
        match &self.st {
            St::DataOut { cbw, got, .. } => Some((cbw.dtl as usize).saturating_sub(got.len())),
            _ => None,
        }
    }
}
