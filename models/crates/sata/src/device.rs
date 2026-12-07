// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Serial ATA device: the device transport (10.7) and command layer (clause 11) over the Link layer, with an ATA command subset.
//!
//! The SATA text defines the FPDMA QUEUED opcodes (60h, 61h, 63h, 64h, 65h) and the SET FEATURES values of Tables 102 / 103; every other ATA
//! opcode below is "defined here" from ACS-3 (not on disk). The subset: IDENTIFY DEVICE, READ / WRITE SECTORS EXT (PIO), READ / WRITE DMA EXT,
//! READ / WRITE FPDMA QUEUED, FLUSH CACHE EXT, SET FEATURES (SATA features), EXECUTE DEVICE DIAGNOSTIC, READ LOG EXT (NCQ error log), NOP and, for an
//! ATAPI device, PACKET with INQUIRY / TEST UNIT READY / READ CAPACITY / READ (10) and IDENTIFY PACKET DEVICE.

use crate::fis::*;
use crate::link::*;
use crate::oob::Speed;
use std::collections::VecDeque;

/// ATA opcodes. `defined here`: ACS-3 values; the FPDMA ones are in Figures 336, 339, 340, 342 of the SATA text.
pub mod op {
    pub const NOP: u8 = 0x00;
    pub const DEVICE_RESET: u8 = 0x08;
    pub const READ_SECTORS_EXT: u8 = 0x24;
    pub const READ_DMA_EXT: u8 = 0x25;
    pub const READ_LOG_EXT: u8 = 0x2F;
    pub const WRITE_SECTORS_EXT: u8 = 0x34;
    pub const WRITE_DMA_EXT: u8 = 0x35;
    pub const READ_LOG_DMA_EXT: u8 = 0x47;
    pub const READ_FPDMA: u8 = 0x60;
    pub const WRITE_FPDMA: u8 = 0x61;
    pub const NCQ_NON_DATA: u8 = 0x63;
    pub const SEND_FPDMA: u8 = 0x64;
    pub const RECEIVE_FPDMA: u8 = 0x65;
    pub const EXEC_DIAG: u8 = 0x90;
    pub const PACKET: u8 = 0xA0;
    pub const IDENTIFY_PACKET: u8 = 0xA1;
    pub const FLUSH_CACHE_EXT: u8 = 0xEA;
    pub const IDENTIFY: u8 = 0xEC;
    pub const SET_FEATURES: u8 = 0xEF;
}

/// The Device Control register SRST bit (software reset), nIEN.
pub const CTL_SRST: u8 = 0x04;
pub const CTL_NIEN: u8 = 0x02;
/// Error register bits.
pub const ERR_ABRT: u8 = 0x04;
pub const ERR_ICRC: u8 = 0x80;
pub const ERR_IDNF: u8 = 0x10;
/// Sector size and the DRQ block of the PIO commands (one sector).
pub const SECTOR: usize = 512;
/// The Data FIS payload limit in Dwords and so in sectors (2 048 Dwords = 16 sectors).
pub const MAX_FIS_SECTORS: usize = DATA_MAX_DWORDS * 4 / SECTOR;

/// SATA features enabled by SET FEATURES (Table 103).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features {
    pub nz_offset: bool,
    pub auto_activate: bool,
    pub dipm: bool,
    pub in_order: bool,
    pub async_notify: bool,
    pub ssp: bool,
    pub daps: bool,
    pub hw_feature_ctl: bool,
    pub devsleep: bool,
}

/// Device configuration.
#[derive(Clone, Copy, Debug)]
pub struct DevCfg {
    pub sectors: u64,
    /// An ATAPI device (PACKET command feature set): signature 14EBh, 2 048 byte sectors.
    pub packet: bool,
    /// Queue depth (IDENTIFY word 75 + 1), 0: no NCQ.
    pub depth: u8,
    pub max_speed: Speed,
    pub seed: u32,
    /// The device supports receipt of power management requests (word 76 bit 9) and Device Sleep (word 78 bit 8).
    pub pm: bool,
    pub devsleep: bool,
    /// DevSleep_to_ReducedPwrState is supported (IDENTIFY word 77 bit 7, 13.7.9.2.23).
    pub devsleep_reduced: bool,
    /// Complete queued commands in a random order and batch status returns.
    pub reorder: bool,
    /// Dwords the device needs before it answers a command and before it starts the data phase of a queued one (a slow device).
    pub latency: u32,
    pub link: LinkCfg,
}

impl DevCfg {
    pub fn new() -> DevCfg {
        DevCfg { sectors: 8192, packet: false, depth: 32, max_speed: Speed::G3, seed: 1, pm: true, devsleep: true, devsleep_reduced: false, reorder: true, latency: 0, link: LinkCfg::new(false) }
    }
}

/// Defects a device can be told to show (fault injection; one per rule of the checker, see `faults.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DevFaults {
    pub reg_reserved: bool,
    pub reg_pm_port: bool,
    pub reg_bad_len: bool,
    pub pio_setup_wrong_count: bool,
    pub pio_in_no_irq: bool,
    pub pio_in_bad_estatus: bool,
    pub dma_in_no_irq: bool,
    pub nondata_no_irq: bool,
    pub ncq_irq_clear: bool,
    pub ncq_setup_bad_buf: bool,
    pub ncq_setup_irq: bool,
    /// The DMA Setup of a queued read has the Auto-Activate bit set (13.6.2.2).
    pub ncq_read_auto: bool,
    /// The DMA Setup of a queued read has a DMA Transfer Count of 0 (13.6.2.2).
    pub ncq_read_zero_count: bool,
    pub ncq_no_clear_bsy: bool,
    pub sdb_stray_act: bool,
    pub dma_setup_bad_offset: bool,
    pub auto_act_unasked: bool,
    pub data_too_long: bool,
    pub sig_wrong: bool,
    pub bad_crc_status: bool,
    pub id_bad_word76: bool,
    pub id_bad_word75: bool,
    pub id_bad_word222: bool,
    pub id_bad_word88: bool,
    pub id_bad_word93: bool,
    pub id_word79_extra: bool,
    /// IDENTIFY word 79 bit 8 stays clear although Device Sleep was enabled (D9).
    pub id_ds_word79_clear: bool,
    /// SET FEATURES (Device Sleep) completes without error although the feature is not supported (D10).
    pub ds_enable_unsupported_ok: bool,
    pub id_bad_speed: bool,
    pub unknown_fis: bool,
    pub wrong_dir_fis: bool,
    pub sdb_reserved: bool,
    pub dma_act_missing: bool,
    pub data_without_context: bool,
    pub nz_offset_unasked: bool,
    pub dma_out_no_irq: bool,
    /// The PIO Setup of a data-out block carries I = 1 on the first block (and 0 on the others), against DPIOO1 (C3).
    pub pio_out_first_irq: bool,
    /// The device sends its signature as soon as SRST is asserted, before the FIS that clears SRST arrives (C11).
    pub sig_before_clear: bool,
    /// The PIO Setup that follows PACKET announces a Transfer Count of 8 instead of 12 or 16 (C13).
    pub packet_count_wrong: bool,
}

#[derive(Clone, Debug)]
enum Phase {
    Idle,
    PioOut { lba: u64, left: u32, first: bool },
    DmaOut { lba: u64, left: u32 },
    /// A native queued write waits for the Data FIS of tag `tag`.
    NcqWrite { tag: u8, left_bytes: u32 },
    /// After a queued error: waiting for the host to read the Queued Error Log (DFPDMAQ13).
    WaitForClear,
    PacketCmd { stage: u8 },
}

#[derive(Clone, Copy, Debug)]
struct Ncq {
    tag: u8,
    write: bool,
    lba: u64,
    count: u32,
}

/// A device.
pub struct Device {
    pub link: Link,
    pub cfg: DevCfg,
    pub faults: DevFaults,
    pub store: Vec<u8>,
    pub feat: Features,
    phase: Phase,
    out: VecDeque<Vec<u32>>,
    inflight: bool,
    regs: RegH2D,
    pub nien: bool,
    queue: Vec<Ncq>,
    /// Tags completed whose status has not been returned.
    done: u32,
    /// Tags outstanding (SActive as the device knows it).
    active: u32,
    ncq_err_tag: Option<u8>,
    rng: u32,
    /// The Dwords of a Data FIS being received are in `link` events; the CRC-bad flag of the last data FIS.
    icrc: bool,
    sig_pending: bool,
    pub stats: DevStats,
    ident: [u16; 256],
    /// Negotiated speed as IDENTIFY word 77 reports it.
    pub speed: Speed,
    pkt_sense: u8,
    srst: bool,
    steps: u64,
    hold_until: u64,
    ncq_hold_until: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DevStats {
    pub commands: u64,
    pub ncq_commands: u64,
    pub pio_in: u64,
    pub pio_out: u64,
    pub dma_in: u64,
    pub dma_out: u64,
    pub non_data: u64,
    pub aborted: u64,
    pub resets: u64,
    pub sdbs: u64,
    pub packets: u64,
}

impl Device {
    pub fn new(cfg: DevCfg) -> Device {
        let bytes = if cfg.packet { 2048 } else { SECTOR };
        let mut store = vec![0u8; cfg.sectors as usize * bytes];
        // a deterministic pattern so a read of a never written sector has defined content
        for (i, b) in store.iter_mut().enumerate() {
            *b = (i as u32).wrapping_mul(2654435761).rotate_left(7) as u8;
        }
        let mut d = Device {
            link: Link::new(cfg.link),
            cfg,
            faults: DevFaults::default(),
            store,
            feat: Features::default(),
            phase: Phase::Idle,
            out: VecDeque::new(),
            inflight: false,
            regs: RegH2D::default(),
            nien: false,
            queue: vec![],
            done: 0,
            active: 0,
            ncq_err_tag: None,
            rng: cfg.seed | 1,
            icrc: false,
            sig_pending: true,
            stats: DevStats::default(),
            ident: [0; 256],
            speed: Speed::G1,
            pkt_sense: 0,
            srst: false,
            steps: 0,
            hold_until: 0,
            ncq_hold_until: 0,
        };
        d.build_identify();
        d
    }

    /// A one-line state summary for failure messages.
    pub fn debug_state(&self) -> String {
        format!("phase {:?} queue {:?} active {:08x} done {:08x} out {} inflight {} link {:?}", self.phase, self.queue, self.active, self.done, self.out.len(), self.inflight, self.link.st)
    }

    fn rand(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    fn sector_bytes(&self) -> usize {
        if self.cfg.packet { 2048 } else { SECTOR }
    }

    /// The IDENTIFY (PACKET) DEVICE data of this device (13.2).
    pub fn build_identify(&mut self) {
        let mut w = [0u16; 256];
        let speed_bits: u16 = match self.cfg.max_speed {
            Speed::G1 => 0b0010,
            Speed::G2 => 0b0110,
            Speed::G3 => 0b1110,
        };
        let f = &self.faults;
        w[0] = if self.cfg.packet { 0x8580 } else { 0x0040 };
        if !self.cfg.packet {
            let n = self.cfg.sectors;
            w[60] = n as u16;
            w[61] = (n >> 16) as u16;
            w[83] = 1 << 10;
            w[100] = n as u16;
            w[101] = (n >> 16) as u16;
            w[102] = (n >> 32) as u16;
            w[103] = (n >> 48) as u16;
        }
        w[49] = 1 << 8 | 1 << 9;
        w[75] = if f.id_bad_word75 { 32 } else if self.cfg.depth > 0 { u16::from(self.cfg.depth) - 1 } else { 0 };
        w[76] = speed_bits | if self.cfg.depth > 0 { 1 << 8 } else { 0 } | if self.cfg.pm { 1 << 9 } else { 0 };
        if f.id_bad_word76 {
            w[76] |= 1;
        }
        w[77] = (self.speed as u16) << 1 | if self.cfg.devsleep_reduced { 1 << 7 } else { 0 };
        if f.id_bad_speed {
            w[77] = ((self.speed as u16) % 3 + 1) << 1;
        }
        w[78] = 1 << 1 | 1 << 2 | if self.cfg.pm { 1 << 3 } else { 0 } | 1 << 4 | if self.cfg.devsleep { 1 << 8 } else { 0 };
        let e = &self.feat;
        w[79] = u16::from(e.nz_offset) << 1 | u16::from(e.auto_activate) << 2 | u16::from(e.dipm) << 3 | u16::from(e.in_order) << 4 | u16::from(e.devsleep) << 8;
        if f.id_ds_word79_clear {
            w[79] &= !(1 << 8);
        }
        if f.id_word79_extra {
            w[79] |= 1 << 6;
        }
        w[88] = if f.id_bad_word88 { 0x001F } else { 0x003F };
        w[93] = if f.id_bad_word93 { 1 } else { 0 };
        w[222] = if f.id_bad_word222 { 0x2000 } else { 0x1000 | 0x0020 };
        self.ident = w;
    }

    /// The IDENTIFY words as Dwords.
    fn ident_dwords(&self) -> Vec<u32> {
        (0..128).map(|i| u32::from(self.ident[2 * i]) | u32::from(self.ident[2 * i + 1]) << 16).collect()
    }

    /// Hardware reset (COMRESET) or SRST: back to the power-on state, signature to be sent.
    /// The Device Sleep feature is enabled (SET FEATURES 10h Count 09h; IDENTIFY word 79 bit 8).
    pub fn devsleep_enabled(&self) -> bool {
        self.feat.devsleep
    }

    pub fn reset(&mut self) {
        self.phase = Phase::Idle;
        self.out.clear();
        self.queue.clear();
        self.done = 0;
        self.active = 0;
        self.ncq_err_tag = None;
        // the Device Sleep setting is a software setting that is preserved across COMRESET (13.5.1, SSP enabled by default); only a power on reset disables it (13.3.10)
        let ds = self.feat.devsleep;
        self.feat = Features::default();
        self.feat.devsleep = ds;
        self.sig_pending = true;
        self.stats.resets += 1;
        self.build_identify();
    }

    fn send(&mut self, f: Fis) {
        let mut w = f.dwords();
        let fl = self.faults;
        match &f {
            Fis::RegD2H(_) if fl.reg_reserved => w[4] = 1,
            Fis::RegD2H(_) if fl.reg_bad_len => {
                w.pop();
            }
            Fis::RegD2H(_) if fl.reg_pm_port => w[0] |= 3 << 8,
            Fis::Sdb(_) if fl.sdb_reserved => w[0] |= 0x0080_0000,
            _ => {}
        }
        self.out.push_back(w);
    }

    fn regd2h(&mut self, status: u8, error: u8, i: bool) {
        let r = self.regs;
        let fis = RegD2H { pm: 0, i, status, error, lba: r.lba, device: r.device, count: r.count };
        self.send(Fis::RegD2H(fis));
    }

    fn abort(&mut self) {
        self.stats.aborted += 1;
        self.phase = Phase::Idle;
        self.regd2h(st::DRDY | st::DSC | st::ERR, ERR_ABRT, true);
    }

    /// Drive one Dword slot.
    pub fn step(&mut self, rx: crate::code::Dword, phyrdy: bool) -> crate::code::Dword {
        self.steps += 1;
        let tx = self.link.step(rx, phyrdy);
        while let Some(ev) = self.link.events.pop_front() {
            match ev {
                LinkEvent::RxFrame { fis, crc_ok } => self.on_frame(fis, crc_ok),
                LinkEvent::TxDone { .. } => self.inflight = false,
                LinkEvent::TxFailed => {
                    self.inflight = false;
                    self.stats.aborted += 1;
                }
                LinkEvent::NoComm => {
                    self.inflight = false;
                }
                _ => {}
            }
        }
        self.pump();
        tx
    }

    fn pump(&mut self) {
        if self.sig_pending && !self.inflight && !self.link.tx_busy() && self.link.st == L::Idle {
            self.sig_pending = false;
            self.signature();
        }
        if matches!(self.phase, Phase::Idle) && self.out.is_empty() && !self.inflight && !self.link.tx_busy() && self.steps >= self.ncq_hold_until {
            self.ncq_schedule();
        }
        if !self.inflight && self.link.st == L::Idle && !self.link.tx_busy() && self.steps >= self.hold_until {
            if let Some(f) = self.out.pop_front() {
                if self.link.send_frame(f) {
                    self.inflight = true;
                }
            }
        }
    }

    fn signature(&mut self) {
        // 11.2 Figures 307, 308: Count 01h, LBA(7:0) 01h, LBA(15:8)/(23:16) 00h/00h (14h/EBh with PACKET), Error 01h, Status 00h
        let (mid, hi): (u8, u8) = if self.cfg.packet { (0x14, 0xEB) } else { (0, 0) };
        let (mut cnt, mut lba) = (1u16, 1u64 | u64::from(mid) << 8 | u64::from(hi) << 16);
        if self.faults.sig_wrong {
            cnt = 2;
            lba = 0;
        }
        let fis = RegD2H { pm: 0, i: false, status: 0, error: 1, lba, device: 0, count: cnt };
        self.send(Fis::RegD2H(fis));
    }

    fn on_frame(&mut self, fis: Vec<u32>, crc_ok: bool) {
        if !crc_ok {
            // 10.5.3: the Data FIS CRC error is reflected in the command status
            self.icrc = true;
            if matches!(self.phase, Phase::PioOut { .. } | Phase::DmaOut { .. } | Phase::NcqWrite { .. }) {
                self.phase = Phase::Idle;
                let status = if self.faults.bad_crc_status { st::DRDY | st::DSC } else { st::DRDY | st::DSC | st::ERR };
                self.regd2h(status, ERR_ABRT | ERR_ICRC, true);
            }
            return;
        }
        let Some(f) = Fis::parse(&fis) else {
            self.link.verdict(Verdict::Unrecognized);
            return;
        };
        if check(&fis, Dir::H2D).iter().any(|x| *x != Issue::ReservedNonZero) {
            self.link.verdict(Verdict::Unrecognized);
            return;
        }
        self.link.verdict(Verdict::Good);
        match f {
            Fis::RegH2D(r) => self.on_reg(r),
            Fis::Data { data, .. } => self.on_data(data),
            Fis::DmaSetup(_) | Fis::Bist(_) => {}
            _ => {}
        }
    }

    fn on_reg(&mut self, r: RegH2D) {
        if !r.c {
            // Device Control register write: SRST (13.1.2, 11.4)
            let srst = r.control & CTL_SRST != 0;
            self.nien = r.control & CTL_NIEN != 0;
            if srst {
                self.reset();
                self.sig_pending = self.faults.sig_before_clear;
                self.srst = true;
            } else if self.srst {
                self.srst = false;
                self.sig_pending = true;
            }
            self.regs.control = r.control;
            return;
        }
        self.regs = r;
        self.stats.commands += 1;
        if matches!(r.command, op::READ_FPDMA | op::WRITE_FPDMA) {
            // a queued command is acknowledged at once; the latency delays its data phase
            self.ncq_hold_until = self.steps + u64::from(self.cfg.latency);
        } else {
            self.hold_until = self.steps + u64::from(self.cfg.latency);
        }
        let tag = (r.count & 0xFF) as u8 >> 3;
        let queued = matches!(r.command, op::READ_FPDMA | op::WRITE_FPDMA | op::NCQ_NON_DATA | op::SEND_FPDMA | op::RECEIVE_FPDMA);
        if !queued && !self.queue.is_empty() && !matches!(self.phase, Phase::WaitForClear) {
            // intermixing is not allowed while queued commands are outstanding (13.6.3): the queue is dropped
            self.queue.clear();
            self.active = 0;
            self.abort();
            return;
        }
        let n = if r.count == 0 { 65536 } else { u32::from(r.count) };
        let packet = self.cfg.packet;
        match r.command {
            op::IDENTIFY if !packet => {
                self.stats.pio_in += 1;
                self.build_identify();
                let d = self.ident_dwords();
                self.pio_in_blocks(vec![d], r.lba);
            }
            op::IDENTIFY_PACKET if packet => {
                self.stats.pio_in += 1;
                self.build_identify();
                let d = self.ident_dwords();
                self.pio_in_blocks(vec![d], r.lba);
            }
            op::READ_SECTORS_EXT if !packet => {
                if r.lba + u64::from(n) > self.cfg.sectors {
                    self.abort();
                    return;
                }
                self.stats.pio_in += 1;
                let blocks = (0..n).map(|i| self.sector_dwords(r.lba + u64::from(i))).collect();
                self.pio_in_blocks(blocks, r.lba);
            }
            op::WRITE_SECTORS_EXT if !packet => {
                if r.lba + u64::from(n) > self.cfg.sectors {
                    self.abort();
                    return;
                }
                self.stats.pio_out += 1;
                self.phase = Phase::PioOut { lba: r.lba, left: n, first: true };
                self.pio_out_setup();
            }
            op::READ_DMA_EXT if !packet => {
                if r.lba + u64::from(n) > self.cfg.sectors {
                    self.abort();
                    return;
                }
                self.stats.dma_in += 1;
                let mut left = n;
                let mut lba = r.lba;
                while left > 0 {
                    let k = (left as usize).min(MAX_FIS_SECTORS) as u32;
                    let mut data = vec![];
                    for i in 0..k {
                        data.extend(self.sector_dwords(lba + u64::from(i)));
                    }
                    self.send_data(data);
                    left -= k;
                    lba += u64::from(k);
                }
                let irq = !self.faults.dma_in_no_irq;
                self.regd2h(st::DRDY | st::DSC, 0, irq);
                if self.faults.data_without_context {
                    self.send(Fis::Data { pm: 0, data: vec![0; 16] });
                }
            }
            op::WRITE_DMA_EXT if !packet => {
                if r.lba + u64::from(n) > self.cfg.sectors {
                    self.abort();
                    return;
                }
                self.stats.dma_out += 1;
                self.phase = Phase::DmaOut { lba: r.lba, left: n };
                if !self.faults.dma_act_missing {
                    self.send(Fis::DmaActivate { pm: 0 });
                }
            }
            op::FLUSH_CACHE_EXT => {
                self.stats.non_data += 1;
                if self.faults.unknown_fis {
                    self.out.push_back(vec![0xA6, 0, 0, 0, 0]);
                }
                if self.faults.wrong_dir_fis {
                    self.out.push_back(Fis::RegH2D(RegH2D { c: true, command: 0xEA, ..Default::default() }).dwords());
                }
                let irq = !self.faults.nondata_no_irq;
                self.regd2h(st::DRDY | st::DSC, 0, irq);
            }
            op::EXEC_DIAG => {
                self.stats.non_data += 1;
                self.regs.count = 1;
                self.regs.lba = if packet { 0xEB_1401 } else { 1 };
                self.regd2h(st::DRDY | st::DSC, 1, true);
            }
            op::SET_FEATURES => {
                self.stats.non_data += 1;
                if !self.set_features(r) {
                    self.abort();
                } else {
                    self.regd2h(st::DRDY | st::DSC, 0, true);
                }
            }
            op::READ_LOG_EXT => self.read_log(r),
            op::READ_FPDMA | op::WRITE_FPDMA if self.cfg.depth > 0 && !packet => {
                if u32::from(tag) >= u32::from(self.cfg.depth) || self.active >> tag & 1 == 1 {
                    // a malformed command (13.6.4.3.1): DFPDMAQ12 BrokenHost
                    self.send_broken_host();
                    return;
                }
                self.stats.ncq_commands += 1;
                let sectors = u32::from(r.features) | 0; // Sector Count(15:0) is carried in Features(15:0)
                let sectors = if sectors == 0 { 65536 } else { sectors };
                self.queue.push(Ncq { tag, write: r.command == op::WRITE_FPDMA, lba: r.lba, count: sectors });
                self.active |= 1 << tag;
                // DFPDMAQ2: ClearInterfaceBsy
                if !self.faults.ncq_no_clear_bsy {
                    self.regd2h(st::DRDY | st::DSC, 0, self.faults.ncq_irq_clear);
                }
            }
            op::PACKET if packet => {
                self.stats.packets += 1;
                self.phase = Phase::PacketCmd { stage: 0 };
                // PIO Setup for the 12-byte command packet (PIO data-out, D = 0)
                let ps = PioSetup { pm: 0, i: false, d: false, status: st::DRDY | st::DRQ, error: 0, lba: r.lba, device: r.device, count: r.count, e_status: st::DRDY | st::BSY, transfer_count: if self.faults.packet_count_wrong { 8 } else { 12 } };
                self.send(Fis::PioSetup(ps));
            }
            _ => {
                self.abort();
            }
        }
    }

    fn pio_in_blocks(&mut self, blocks: Vec<Vec<u32>>, lba: u64) {
        let n = blocks.len();
        for (i, b) in blocks.into_iter().enumerate() {
            let last = i + 1 == n;
            let bytes = (b.len() * 4) as u16;
            let mut e = if last { st::DRDY | st::DSC } else { st::DRDY | st::DSC | st::BSY };
            if self.faults.pio_in_bad_estatus {
                e = st::DRDY | st::DSC | st::DRQ;
            }
            let ps = PioSetup {
                pm: 0,
                i: !self.faults.pio_in_no_irq,
                d: true,
                status: st::DRDY | st::DSC | st::DRQ,
                error: 0,
                lba,
                device: self.regs.device,
                count: self.regs.count,
                e_status: e,
                transfer_count: if self.faults.pio_setup_wrong_count { bytes - 4 } else { bytes },
            };
            self.send(Fis::PioSetup(ps));
            self.send_data(b);
        }
    }

    fn pio_out_setup(&mut self) {
        if let Phase::PioOut { first, .. } = self.phase {
            let ps = PioSetup { pm: 0, i: if self.faults.pio_out_first_irq { first } else { !first }, d: false, status: st::DRDY | st::DSC | st::DRQ, error: 0, lba: self.regs.lba, device: self.regs.device, count: self.regs.count, e_status: st::DRDY | st::DSC | st::BSY, transfer_count: SECTOR as u16 };
            self.send(Fis::PioSetup(ps));
        }
    }

    fn send_data(&mut self, data: Vec<u32>) {
        let mut data = data;
        if self.faults.data_too_long {
            data.resize(DATA_MAX_DWORDS + 1, 0);
        }
        self.send(Fis::Data { pm: 0, data });
        if self.faults.data_without_context {
            // nothing: the fault is the missing PIO Setup, see on_reg
        }
    }

    fn sector_dwords(&self, lba: u64) -> Vec<u32> {
        let b = self.sector_bytes();
        let o = lba as usize * b;
        self.store[o..o + b].chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
    }

    fn write_sector(&mut self, lba: u64, d: &[u32]) {
        let b = self.sector_bytes();
        let o = lba as usize * b;
        for (i, w) in d.iter().enumerate() {
            self.store[o + 4 * i..o + 4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
    }

    fn set_features(&mut self, r: RegH2D) -> bool {
        let on = match r.features & 0xFF {
            0x10 => true,
            0x90 => false,
            _ => return false,
        };
        match r.count & 0xFF {
            0x01 => self.feat.nz_offset = on,
            0x02 => self.feat.auto_activate = on,
            0x03 => self.feat.dipm = on,
            0x04 => self.feat.in_order = on,
            0x05 => self.feat.async_notify = on,
            0x06 => self.feat.ssp = on,
            0x07 => self.feat.daps = on,
            0x08 => self.feat.hw_feature_ctl = on,
            0x09 => {
                // 13.3.10: command aborted when Device Sleep is not supported
                if !self.cfg.devsleep && !self.faults.ds_enable_unsupported_ok {
                    return false;
                }
                self.feat.devsleep = on && self.cfg.devsleep;
            }
            _ => return false,
        }
        true
    }

    fn read_log(&mut self, r: RegH2D) {
        // READ LOG EXT, log address 10h: the NCQ Command Error log (DFPDMAQ13 -> DFPDMAQ14)
        let log = (r.lba & 0xFF) as u8;
        let mut page = vec![0u32; 128];
        if log == 0x10 {
            if let Some(t) = self.ncq_err_tag.take() {
                page[0] = u32::from(t & 31);
            } else {
                page[0] = 0x80;
            }
        }
        self.stats.pio_in += 1;
        if matches!(self.phase, Phase::WaitForClear) {
            self.phase = Phase::Idle;
            self.queue.clear();
            self.active = 0;
            self.done = 0;
        }
        self.pio_in_blocks(vec![page], r.lba);
    }

    fn send_broken_host(&mut self) {
        self.queue.clear();
        self.active = 0;
        self.phase = Phase::WaitForClear;
        self.regd2h(st::DRDY | st::DSC | st::ERR, 0x04, true);
    }

    fn on_data(&mut self, data: Vec<u32>) {
        match self.phase.clone() {
            Phase::PioOut { lba, left, first } => {
                if data.len() * 4 < SECTOR {
                    self.abort();
                    return;
                }
                self.write_sector(lba, &data[..128]);
                let left = left - 1;
                if left == 0 {
                    self.phase = Phase::Idle;
                    self.regd2h(st::DRDY | st::DSC, 0, true);
                } else {
                    self.phase = Phase::PioOut { lba: lba + 1, left, first: false };
                    let _ = first;
                    self.pio_out_setup();
                }
            }
            Phase::DmaOut { lba, left } => {
                let k = (data.len() * 4 / SECTOR) as u32;
                for i in 0..k {
                    self.write_sector(lba + u64::from(i), &data[i as usize * 128..(i as usize + 1) * 128]);
                }
                let left = left.saturating_sub(k);
                if left == 0 {
                    self.phase = Phase::Idle;
                    let irq = !self.faults.dma_out_no_irq;
                    self.regd2h(st::DRDY | st::DSC, 0, irq);
                } else {
                    self.phase = Phase::DmaOut { lba: lba + u64::from(k), left };
                    self.send(Fis::DmaActivate { pm: 0 });
                }
            }
            Phase::NcqWrite { tag, left_bytes } => {
                let n = (data.len() * 4) as u32;
                if let Some(q) = self.queue.iter().find(|q| q.tag == tag).copied() {
                    let done_bytes = q.count * SECTOR as u32 - left_bytes;
                    let first_sector = q.lba + u64::from(done_bytes / SECTOR as u32);
                    for i in 0..(n as usize / SECTOR) {
                        self.write_sector(first_sector + i as u64, &data[i * 128..(i + 1) * 128]);
                    }
                }
                let left = left_bytes.saturating_sub(n);
                if left == 0 {
                    self.phase = Phase::Idle;
                    self.ncq_complete(tag);
                } else {
                    self.phase = Phase::NcqWrite { tag, left_bytes: left };
                    self.send(Fis::DmaActivate { pm: 0 });
                }
            }
            Phase::PacketCmd { stage: 0 } => self.packet(data),
            _ => {}
        }
    }

    fn ncq_complete(&mut self, tag: u8) {
        self.queue.retain(|q| q.tag != tag);
        self.done |= 1 << tag;
        self.active &= !(1 << tag);
        self.stats.sdbs += 0;
        // batch status returns: when more commands wait and the dice say so, wait for them
        let more = !self.queue.is_empty();
        if more && self.cfg.reorder && self.rand() & 3 == 0 {
            return;
        }
        self.send_sdb();
    }

    fn send_sdb(&mut self) {
        if self.done == 0 && !self.faults.sdb_stray_act {
            return;
        }
        let mut act = self.done;
        if self.faults.sdb_stray_act {
            act |= 1 << 31 & !self.active & !self.done;
        }
        self.done = 0;
        self.stats.sdbs += 1;
        self.send(Fis::Sdb(Sdb { pm: 0, n: false, i: true, status_hi: 0, status_lo: 0, error: 0, act }));
    }

    fn ncq_schedule(&mut self) {
        if self.queue.is_empty() {
            if self.done != 0 {
                self.send_sdb();
            }
            return;
        }
        let k = if self.cfg.reorder { (self.rand() as usize) % self.queue.len() } else { 0 };
        let q = self.queue[k];
        if q.lba + u64::from(q.count) > self.cfg.sectors {
            // DFPDMAQ11: an unrecoverable error: SDB with ERR, ACT of the completed commands only
            self.ncq_err_tag = Some(q.tag);
            self.queue.clear();
            self.active = 0;
            let act = self.done;
            self.done = 0;
            self.phase = Phase::WaitForClear;
            self.send(Fis::Sdb(Sdb { pm: 0, n: false, i: true, status_hi: 0, status_lo: st::ERR & 7, error: ERR_ABRT, act }));
            return;
        }
        let bytes = q.count * SECTOR as u32;
        let buf = if self.faults.ncq_setup_bad_buf { u64::from(q.tag) + 1 } else { u64::from(q.tag) };
        let offset = if self.faults.dma_setup_bad_offset { 2 } else if self.faults.nz_offset_unasked { 4096 } else { 0 };
        let auto = self.feat.auto_activate || self.faults.auto_act_unasked;
        if q.write {
            let ds = DmaSetup { pm: 0, a: auto, i: self.faults.ncq_setup_irq, d: false, buf_id: buf, offset, count: bytes };
            self.send(Fis::DmaSetup(ds));
            if !auto {
                self.send(Fis::DmaActivate { pm: 0 });
            }
            self.phase = Phase::NcqWrite { tag: q.tag, left_bytes: bytes };
            // the Data FIS of a write is limited to 2 048 Dwords: the transfer count is fed in pieces
        } else {
            let ds = DmaSetup { pm: 0, a: self.faults.ncq_read_auto, i: self.faults.ncq_setup_irq, d: true, buf_id: buf, offset, count: if self.faults.ncq_read_zero_count { 0 } else { bytes } };
            self.send(Fis::DmaSetup(ds));
            // a transfer count of 0 announces no data (the defect)
            let mut left = if self.faults.ncq_read_zero_count { 0 } else { q.count };
            let mut lba = q.lba;
            while left > 0 {
                let k = (left as usize).min(MAX_FIS_SECTORS) as u32;
                let mut data = vec![];
                for i in 0..k {
                    data.extend(self.sector_dwords(lba + u64::from(i)));
                }
                self.send_data(data);
                left -= k;
                lba += u64::from(k);
            }
            self.queue.retain(|x| x.tag != q.tag);
            self.done |= 1 << q.tag;
            self.active &= !(1 << q.tag);
            if self.queue.is_empty() || !self.cfg.reorder || self.rand() & 3 != 0 {
                self.send_sdb();
            }
        }
        if q.write {
            // the queue entry stays until the data arrived
        }
    }

    /// ATAPI command packet execution (11.12): a SCSI-style packet with `INQUIRY`, `TEST UNIT READY`, `READ CAPACITY(10)` and `READ(10)`.
    fn packet(&mut self, data: Vec<u32>) {
        let mut cdb = [0u8; 12];
        for (i, w) in data.iter().take(3).enumerate() {
            cdb[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        self.phase = Phase::Idle;
        let r = self.regs;
        match cdb[0] {
            0x00 => {
                self.regd2h(st::DRDY | st::DSC, 0, true);
            }
            0x12 => {
                let mut inq = vec![0u8; 36];
                inq[0] = 5;
                inq[4] = 31;
                inq[8..16].copy_from_slice(b"CARCMODL");
                inq[16..32].copy_from_slice(b"SATA ATAPI MODEL");
                self.packet_in(inq, r);
            }
            0x25 => {
                let last = (self.cfg.sectors - 1) as u32;
                let mut v = last.to_be_bytes().to_vec();
                v.extend_from_slice(&2048u32.to_be_bytes());
                self.packet_in(v, r);
            }
            0x28 => {
                let lba = u32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]]) as u64;
                let n = u64::from(u16::from_be_bytes([cdb[7], cdb[8]]));
                if lba + n > self.cfg.sectors || n == 0 {
                    self.pkt_sense = 0x05;
                    self.regd2h(st::DRDY | st::DSC | st::ERR, 0x50, true);
                } else {
                    let o = lba as usize * 2048;
                    let v = self.store[o..o + n as usize * 2048].to_vec();
                    self.packet_in(v, r);
                }
            }
            _ => {
                self.pkt_sense = 0x05;
                self.regd2h(st::DRDY | st::DSC | st::ERR, 0x50, true);
            }
        }
    }

    fn packet_in(&mut self, bytes: Vec<u8>, r: RegH2D) {
        let _ = r;
        let mut v = bytes;
        while v.len() % 4 != 0 {
            v.push(0);
        }
        let dw: Vec<u32> = v.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        for chunk in dw.chunks(DATA_MAX_DWORDS) {
            let ps = PioSetup { pm: 0, i: true, d: true, status: st::DRDY | st::DSC | st::DRQ, error: 0, lba: self.regs.lba, device: self.regs.device, count: self.regs.count, e_status: st::DRDY | st::DSC, transfer_count: (chunk.len() * 4) as u16 };
            self.send(Fis::PioSetup(ps));
            self.send_data(chunk.to_vec());
        }
        self.regd2h(st::DRDY | st::DSC, 0, true);
    }
}
