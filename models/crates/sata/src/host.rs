// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Serial ATA host at the transport interface (10.6, clause 12): the Shadow Register Block, SActive, first-party DMA and PIO engines over the
//! Link layer. AHCI 1.3.1 is not on disk, so there is no AHCI register model: commands are issued through [`Host::issue`] and complete into
//! [`Host::done`].

use crate::code::Dword;
use crate::device::{op, CTL_SRST, SECTOR};
use crate::fis::*;
use crate::link::*;
use std::collections::VecDeque;

/// A command the host issues.
#[derive(Clone, Debug)]
pub enum Cmd {
    Identify,
    ReadPio { lba: u64, n: u32 },
    WritePio { lba: u64, data: Vec<u8> },
    ReadDma { lba: u64, n: u32, addr: u64 },
    WriteDma { lba: u64, n: u32, addr: u64 },
    ReadNcq { tag: u8, lba: u64, n: u32, addr: u64 },
    WriteNcq { tag: u8, lba: u64, n: u32, addr: u64 },
    Flush,
    SetFeatures { feat: u8, code: u8 },
    SoftReset,
    ExecDiag,
    /// READ LOG EXT, log 10h (the NCQ Command Error log)
    ReadLogNcq,
    /// Any FIS (defects and tests): sent as it is, with no command context.
    Fis(Vec<u32>),
    /// An ATAPI PACKET command with a command packet and the expected data bytes.
    Packet { cdb: [u8; 12], len: u32 },
    /// Any command FIS (a defect or a command outside the subset).
    Raw(RegH2D),
}

/// A finished command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub tag: Option<u8>,
    pub status: u8,
    pub error: u8,
    pub data: Vec<u8>,
    pub signature: Option<(u16, u64)>,
}

/// The Shadow Register Block (as far as the FIS carries it).
#[derive(Clone, Copy, Debug, Default)]
pub struct Shadow {
    pub status: u8,
    pub error: u8,
    pub lba: u64,
    pub count: u16,
    pub device: u8,
}

/// Defects a host can be told to show (fault injection).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostFaults {
    pub cmd_while_busy: bool,
    pub ncq_dup_tag: bool,
    pub ncq_tag_over: bool,
    pub fis_in_fpdma: bool,
    pub cmd_before_log: bool,
    pub pm_before_sig: bool,
    pub reg_reserved: bool,
    pub unknown_fis: bool,
    pub wrong_dir_fis: bool,
    pub data_too_long: bool,
    pub pio_wrong_len: bool,
    pub bist_bad: bool,
    pub vendor_long: bool,
    pub setfeat_bad_code: bool,
}

#[derive(Clone, Debug)]
enum Ctx {
    None,
    /// Waiting for the device's data / status of a non-queued command.
    Active,
}

#[derive(Clone, Debug)]
struct NcqSlot {
    addr: u64,
}

/// A host.
pub struct Host {
    pub link: Link,
    pub mem: Vec<u8>,
    pub shadow: Shadow,
    pub sactive: u32,
    pub done: VecDeque<Done>,
    pub faults: HostFaults,
    /// SET FEATURES 02h: the host told the device it may auto-activate (the host side of 13.3.3).
    pub auto_act_enabled: bool,
    pub depth: u8,
    pending: VecDeque<Cmd>,
    out: VecDeque<Vec<u32>>,
    inflight: bool,
    ctx: Ctx,
    cur: Option<Cmd>,
    pio_in: Option<(u32, Vec<u8>)>,
    pio_out: VecDeque<Vec<u8>>,
    pio_ctl: Vec<u8>,
    dma_write: Option<(u64, u32)>,
    dma_read: Option<(u64, u32)>,
    ncq: [Option<NcqSlot>; 32],
    /// First-party DMA data phase in progress: nothing else is sent (10.5.9.5).
    fpdma_phase: Option<(u8, bool)>,
    fpdma_left: u32,
    fpdma_off: u64,
    ncq_error: bool,
    sig_seen: bool,
    pub signature: Option<(u16, u64)>,
    pub events: Vec<String>,
    pub stats: HostStats,
    srst_stage: u8,
    log_pending: bool,
    pm_req: Option<bool>,
    pio_expect_estatus: Option<u8>,
    bypass: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HostStats {
    pub issued: u64,
    pub completed: u64,
    pub ncq_completed: u64,
    pub crc_errors: u64,
    pub discarded: u64,
    pub ncq_errors: u64,
    /// The most queued commands that were outstanding at once.
    pub ncq_max: u32,
}

impl Host {
    pub fn new(link: LinkCfg) -> Host {
        Host {
            link: Link::new(link),
            mem: vec![0; 4 << 20],
            shadow: Shadow::default(),
            sactive: 0,
            done: VecDeque::new(),
            faults: HostFaults::default(),
            auto_act_enabled: false,
            depth: 32,
            pending: VecDeque::new(),
            out: VecDeque::new(),
            inflight: false,
            ctx: Ctx::None,
            cur: None,
            pio_in: None,
            pio_out: VecDeque::new(),
            pio_ctl: vec![],
            dma_write: None,
            dma_read: None,
            ncq: Default::default(),
            fpdma_phase: None,
            fpdma_left: 0,
            fpdma_off: 0,
            ncq_error: false,
            sig_seen: false,
            signature: None,
            events: vec![],
            stats: HostStats::default(),
            srst_stage: 0,
            log_pending: false,
            pm_req: None,
            pio_expect_estatus: None,
            bypass: false,
        }
    }

    /// Queue a command. Non-queued commands run one at a time; queued ones are issued whenever BSY is clear.
    pub fn issue(&mut self, c: Cmd) {
        self.pending.push_back(c);
    }

    /// Ask for Partial (`false`) / Slumber (`true`).
    pub fn request_pm(&mut self, slumber: bool) {
        self.pm_req = Some(slumber);
    }

    /// The device signature has been received since the last reset.
    pub fn sig_seen(&self) -> bool {
        self.sig_seen
    }

    /// A one-line state summary for failure messages.
    pub fn debug_state(&self) -> String {
        format!("pending {} out {} inflight {} cur {} sactive {:08x} fpdma {:?} left {} ncq_err {} link {:?} status {:02x}", self.pending.len(), self.out.len(), self.inflight, self.cur.is_some(), self.sactive, self.fpdma_phase, self.fpdma_left, self.ncq_error, self.link.st, self.shadow.status)
    }

    pub fn idle(&self) -> bool {
        self.pending.is_empty() && self.cur.is_none() && self.sactive == 0 && self.out.is_empty() && !self.inflight
    }

    /// The host was reset (COMRESET sent): the signature is awaited again.
    pub fn comreset(&mut self) {
        self.sig_seen = false;
        self.signature = None;
        self.shadow.status = st::BSY;
        self.cur = None;
        self.ctx = Ctx::None;
        self.sactive = 0;
        self.ncq = Default::default();
        self.fpdma_phase = None;
        self.out.clear();
        self.pio_in = None;
        self.dma_read = None;
        self.dma_write = None;
    }

    fn busy(&self) -> bool {
        self.shadow.status & (st::BSY | st::DRQ) != 0
    }

    fn send(&mut self, mut w: Vec<u32>) {
        let f = self.faults;
        match w[0] as u8 {
            T_REG_H2D if f.reg_reserved => w[0] |= 0x1000,
            _ => {}
        }
        self.out.push_back(w);
    }

    fn reg(&mut self, r: RegH2D) {
        self.send(Fis::RegH2D(r).dwords());
    }

    fn cmd_fis(&self, command: u8) -> RegH2D {
        RegH2D { c: true, command, device: 0x40, ..Default::default() }
    }

    /// Drive one Dword slot.
    pub fn step(&mut self, rx: Dword, phyrdy: bool) -> Dword {
        let tx = self.link.step(rx, phyrdy);
        while let Some(ev) = self.link.events.pop_front() {
            match ev {
                LinkEvent::RxFrame { fis, crc_ok } => self.on_frame(fis, crc_ok),
                LinkEvent::TxDone { .. } => self.inflight = false,
                LinkEvent::TxFailed | LinkEvent::NoComm => self.inflight = false,
                _ => {}
            }
        }
        self.pump();
        tx
    }

    fn pump(&mut self) {
        if self.link.st == L::Idle && !self.link.tx_busy() && !self.inflight {
            if let Some(s) = self.pm_req {
                if self.sig_seen || self.faults.pm_before_sig {
                    self.pm_req = None;
                    self.link.request_pm(s);
                    return;
                }
            }
            // a first-party DMA data phase is not interrupted by anything but data (10.5.9.5)
            let hold = self.fpdma_phase.is_some() && !self.bypass && self.out.front().map(|w| w[0] as u8 != T_DATA).unwrap_or(false);
            if !hold {
                if let Some(w) = self.out.pop_front() {
                    self.bypass = false;
                    if self.link.send_frame(w) {
                        self.inflight = true;
                    }
                    return;
                }
            }
            self.start_next();
        }
    }

    fn start_next(&mut self) {
        if !self.sig_seen || self.fpdma_phase.is_some() {
            return;
        }
        let Some(front) = self.pending.front().cloned() else { return };
        let queued = matches!(front, Cmd::ReadNcq { .. } | Cmd::WriteNcq { .. });
        if self.ncq_error && !matches!(front, Cmd::ReadLogNcq) && !self.faults.cmd_before_log {
            return;
        }
        if queued {
            if self.cur.is_some() || (self.busy() && !self.faults.cmd_while_busy) || self.log_pending {
                return;
            }
        } else if self.faults.cmd_while_busy {
            // a defective host does not wait for the device
        } else if self.cur.is_some() || self.sactive != 0 || (self.busy() && !matches!(front, Cmd::SoftReset)) {
            if !(matches!(front, Cmd::Raw(_))) {
                return;
            }
        }
        self.pending.pop_front();
        self.stats.issued += 1;
        match front {
            Cmd::Identify => self.start(op::IDENTIFY, 0, 0, 0),
            Cmd::ReadPio { lba, n } => {
                self.pio_in = Some((0, vec![]));
                self.start(op::READ_SECTORS_EXT, lba, n as u16, 0)
            }
            Cmd::WritePio { lba, data } => {
                self.pio_out = data.chunks(SECTOR).map(|c| c.to_vec()).collect();
                let n = self.pio_out.len() as u16;
                self.start(op::WRITE_SECTORS_EXT, lba, n, 0)
            }
            Cmd::ReadDma { lba, n, addr } => {
                self.dma_read = Some((addr, n * SECTOR as u32));
                self.start(op::READ_DMA_EXT, lba, n as u16, 0)
            }
            Cmd::WriteDma { lba, n, addr } => {
                self.dma_write = Some((addr, n * SECTOR as u32));
                self.start(op::WRITE_DMA_EXT, lba, n as u16, 0)
            }
            Cmd::Flush => self.start(op::FLUSH_CACHE_EXT, 0, 0, 0),
            Cmd::ExecDiag => self.start(op::EXEC_DIAG, 0, 0, 0),
            Cmd::SetFeatures { feat, code } => {
                let code = if self.faults.setfeat_bad_code { 0x0B } else { code };
                if feat == 0x10 && code == 2 {
                    self.auto_act_enabled = true;
                }
                if feat == 0x90 && code == 2 {
                    self.auto_act_enabled = false;
                }
                let mut r = self.cmd_fis(op::SET_FEATURES);
                r.features = u16::from(feat);
                r.count = u16::from(code);
                self.begin(r)
            }
            Cmd::ReadLogNcq => {
                self.log_pending = true;
                self.ncq_error = false;
                let mut r = self.cmd_fis(op::READ_LOG_EXT);
                r.lba = 0x10;
                r.count = 1;
                self.pio_in = Some((0, vec![]));
                self.begin(r)
            }
            Cmd::Packet { cdb, len } => {
                self.pio_ctl = cdb.to_vec();
                let _ = len;
                let r = self.cmd_fis(op::PACKET);
                self.begin(r)
            }
            Cmd::SoftReset => {
                self.srst_stage = 1;
                self.shadow.status = st::BSY;
                self.signature = None;
                self.sig_seen = false;
                let r = RegH2D { c: false, control: CTL_SRST, ..Default::default() };
                self.reg(r);
                let r2 = RegH2D { c: false, control: 0, ..Default::default() };
                self.reg(r2);
            }
            Cmd::Raw(r) => self.begin(r),
            Cmd::Fis(w) => self.send(w),
            Cmd::ReadNcq { mut tag, lba, n, addr } | Cmd::WriteNcq { mut tag, lba, n, addr } => {
                let read = matches!(front, Cmd::ReadNcq { .. });
                if self.faults.ncq_dup_tag {
                    if let Some(t) = (0..32u8).find(|t| self.sactive >> t & 1 == 1) {
                        tag = t;
                    }
                }
                if self.faults.ncq_tag_over {
                    tag = self.depth.min(31);
                }
                self.ncq[tag as usize & 31] = Some(NcqSlot { addr });
                self.sactive |= 1 << tag;
                self.stats.ncq_max = self.stats.ncq_max.max(self.sactive.count_ones());
                let mut r = self.cmd_fis(if read { op::READ_FPDMA } else { op::WRITE_FPDMA });
                r.features = n as u16;
                r.count = u16::from(tag) << 3;
                r.lba = lba;
                r.device = 0x40;
                self.shadow.status = st::BSY;
                self.reg(r);
            }
        }
    }

    fn start(&mut self, command: u8, lba: u64, n: u16, features: u16) {
        let mut r = self.cmd_fis(command);
        r.lba = lba;
        r.count = n;
        r.features = features;
        self.begin(r);
    }

    fn begin(&mut self, r: RegH2D) {
        self.shadow.status = st::BSY;
        self.shadow.error = 0;
        self.ctx = Ctx::Active;
        self.cur = Some(Cmd::Raw(r));
        self.reg(r);
    }

    fn finish(&mut self, status: u8, error: u8) {
        self.stats.completed += 1;
        self.cur = None;
        self.ctx = Ctx::None;
        self.log_pending = false;
        self.dma_read = None;
        self.dma_write = None;
        self.pio_out.clear();
        self.pio_ctl.clear();
        self.pio_expect_estatus = None;
        let data = self.pio_in.take().map(|x| x.1).unwrap_or_default();
        self.done.push_back(Done { tag: None, status, error, data, signature: None });
    }

    fn mem_write(&mut self, addr: u64, d: &[u8]) {
        let a = addr as usize;
        if a + d.len() <= self.mem.len() {
            self.mem[a..a + d.len()].copy_from_slice(d);
        }
    }

    fn mem_read(&self, addr: u64, n: usize) -> Vec<u8> {
        let a = addr as usize;
        self.mem[a..a + n].to_vec()
    }

    fn data_fis(&mut self, bytes: Vec<u8>) {
        let mut v = bytes;
        while v.len() % 4 != 0 {
            v.push(0);
        }
        let mut dw: Vec<u32> = v.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        if self.faults.data_too_long {
            dw.resize(DATA_MAX_DWORDS + 1, 0);
        }
        if self.faults.pio_wrong_len {
            dw.pop();
        }
        // a data frame goes before any command FIS that waits (10.5.9.5)
        let w = Fis::Data { pm: 0, data: dw }.dwords();
        self.out.push_front(w);
    }

    fn on_frame(&mut self, fis: Vec<u32>, crc_ok: bool) {
        if !crc_ok {
            self.stats.crc_errors += 1;
            return;
        }
        let ok = Fis::parse(&fis).is_some() && check(&fis, Dir::D2H).iter().all(|x| *x == Issue::ReservedNonZero);
        if !ok {
            self.link.verdict(Verdict::Unrecognized);
            return;
        }
        self.link.verdict(Verdict::Good);
        let Some(f) = Fis::parse(&fis) else { return };
        match f {
            Fis::RegD2H(r) => {
                if !self.sig_seen {
                    // the device signature after COMRESET / SRST (11.2, 11.4)
                    self.sig_seen = true;
                    self.signature = Some((r.count, r.lba));
                    self.shadow = Shadow { status: r.status, error: r.error, lba: r.lba, count: r.count, device: r.device };
                    if self.srst_stage != 0 {
                        self.srst_stage = 0;
                        self.done.push_back(Done { tag: None, status: r.status, error: r.error, data: vec![], signature: Some((r.count, r.lba)) });
                    }
                    return;
                }
                if !self.busy() {
                    // 10.5.6.4: a Register FIS while BSY and DRQ are both clear is discarded
                    self.stats.discarded += 1;
                    return;
                }
                self.shadow = Shadow { status: r.status, error: r.error, lba: r.lba, count: r.count, device: r.device };
                if self.cur.is_some() && r.status & (st::BSY | st::DRQ) == 0 {
                    if let Some(Cmd::Raw(c)) = &self.cur {
                        let queued = matches!(c.command, op::READ_FPDMA | op::WRITE_FPDMA);
                        let _ = queued;
                    }
                    self.finish(r.status, r.error);
                } else if self.cur.is_none() && r.status & (st::BSY | st::DRQ) == 0 && self.sactive != 0 && r.status & st::ERR != 0 {
                    // DFPDMAQ12: the device refused the queue (broken host)
                    self.sactive = 0;
                    self.ncq = Default::default();
                    self.ncq_error = true;
                }
            }
            Fis::Sdb(s) => {
                let st_new = (s.status_hi << 4) | s.status_lo;
                self.shadow.status = (self.shadow.status & (st::BSY | st::DRQ | 0x80 | 0x08)) | (st_new & !(st::BSY | st::DRQ));
                self.shadow.error = s.error;
                let was = self.sactive;
                self.sactive &= !s.act;
                let completed = was & !self.sactive;
                for t in 0..32u8 {
                    if completed >> t & 1 == 1 {
                        self.stats.ncq_completed += 1;
                        self.ncq[t as usize] = None;
                        self.done.push_back(Done { tag: Some(t), status: self.shadow.status, error: 0, data: vec![], signature: None });
                    }
                }
                if s.status_lo & 1 == 1 || self.shadow.status & st::ERR != 0 {
                    // an NCQ error: the queue is dead until the log is read (DFPDMAQ11, HFPDMAQ7 / 8)
                    self.stats.ncq_errors += 1;
                    self.ncq_error = true;
                    self.sactive = 0;
                    self.ncq = Default::default();
                    self.fpdma_phase = None;
                    self.shadow.status &= !(st::ERR | st::BSY | st::DRQ);
                }
            }
            Fis::PioSetup(p) => {
                self.shadow.status = p.status;
                if p.d {
                    let n = u32::from(p.transfer_count);
                    self.pio_in.get_or_insert((0, vec![])).0 = n;
                    // the end status is applied when the data arrives (HT_PIOITrans)
                    self.pio_expect_estatus = Some(p.e_status);
                } else {
                    // host to device: send a Data FIS with the next DRQ block (HT_PIOOTrans)
                    if let Some(b) = self.pio_out.pop_front() {
                        self.data_fis(b);
                    } else if !self.pio_ctl.is_empty() {
                        // the command packet is sent as the Transfer Count of the PIO Setup says (12 or 16 bytes, 10.5.12.3, 11.12 DPKT1)
                        let mut cdb = std::mem::take(&mut self.pio_ctl);
                        cdb.resize(usize::from(p.transfer_count), 0);
                        self.data_fis(cdb);
                    }
                    self.shadow.status = p.e_status;
                }
            }
            Fis::Data { data, .. } => {
                let mut bytes: Vec<u8> = data.iter().flat_map(|w| w.to_le_bytes()).collect();
                if let Some((addr, left)) = self.dma_read {
                    let n = bytes.len().min(left as usize);
                    self.mem_write(addr, &bytes[..n]);
                    self.dma_read = Some((addr + n as u64, left - n as u32));
                } else if let Some((tag, true)) = self.fpdma_phase {
                    let slot = self.ncq[tag as usize].clone();
                    if slot.is_none() {
                        let n = bytes.len().min(self.fpdma_left as usize);
                        self.fpdma_left -= n as u32;
                        if self.fpdma_left == 0 {
                            self.fpdma_phase = None;
                        }
                    }
                    if let Some(sl) = slot {
                        let n = bytes.len().min(self.fpdma_left as usize);
                        self.mem_write(sl.addr + self.fpdma_off, &bytes[..n]);
                        self.fpdma_off += n as u64;
                        self.fpdma_left -= n as u32;
                        if self.fpdma_left == 0 {
                            self.fpdma_phase = None;
                        }
                    }
                } else if let Some((n, buf)) = self.pio_in.as_mut() {
                    bytes.truncate(*n as usize);
                    buf.extend_from_slice(&bytes);
                    if let Some(e) = self.pio_expect_estatus.take() {
                        self.shadow.status = e;
                        if e & (st::BSY | st::DRQ) == 0 {
                            self.finish(e, 0);
                        }
                    }
                }
            }
            Fis::DmaActivate { .. } => {
                if let Some((addr, left)) = self.dma_write {
                    let n = (left as usize).min(DATA_MAX_DWORDS * 4);
                    let b = self.mem_read(addr, n);
                    self.dma_write = Some((addr + n as u64, left - n as u32));
                    self.data_fis(b);
                } else if let Some((tag, false)) = self.fpdma_phase {
                    self.fpdma_send(tag);
                }
            }
            Fis::DmaSetup(d) => {
                // the frame being received wins over a command FIS that has not started: it is sent after the data phase
                if let Some(w) = self.link.retract() {
                    self.out.push_front(w);
                    self.inflight = false;
                }
                let tag = (d.buf_id & 31) as u8;
                if self.ncq[tag as usize].is_none() {
                    // a DMA Setup for a buffer the host does not know: the data phase is still not interrupted
                    self.fpdma_off = 0;
                    self.fpdma_left = d.count;
                    self.fpdma_phase = Some((tag, d.d));
                }
                if self.ncq[tag as usize].is_some() {
                    self.fpdma_off = u64::from(d.offset);
                    self.fpdma_left = d.count;
                    if d.d {
                        // device to host: the Data FIS arrive
                        self.fpdma_phase = Some((tag, true));
                    } else {
                        self.fpdma_phase = Some((tag, false));
                        if d.a {
                            self.fpdma_send(tag);
                        }
                    }
                }
                if self.faults.fis_in_fpdma && !d.d {
                    // a defective host sends a Device Control FIS before it sends the data
                    self.out.push_front(Fis::RegH2D(RegH2D { c: false, control: 0x02, ..Default::default() }).dwords());
                    self.bypass = true;
                }
            }
            Fis::Bist(_) | Fis::RegH2D(_) => {}
        }
    }

    fn fpdma_send(&mut self, tag: u8) {
        if let Some(sl) = self.ncq[tag as usize].clone() {
            let n = (self.fpdma_left as usize).min(DATA_MAX_DWORDS * 4);
            let b = self.mem_read(sl.addr + self.fpdma_off, n);
            self.fpdma_off += n as u64;
            self.fpdma_left -= n as u32;
            self.data_fis(b);
            if self.fpdma_left == 0 {
                // the device completes the command with an SDB; the data phase is over for the host
                self.fpdma_phase = None;
            }
        }
    }
}
