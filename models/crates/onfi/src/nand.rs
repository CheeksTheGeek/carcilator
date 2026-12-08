// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The command layer of the target (ONFI 5.2 Section 5 / 6, Table 6-1): array, page registers, status, features, parameter page,
//! busy times. It sees cycles (`cmd`, `addr`, `din`, `dout`), not pins; the data-interface layers in [`crate::device`] feed it.
//!
//! In scope (single LUN, two planes): Reset FFh / Synchronous Reset FCh / Reset LUN FAh, Read ID 90h, Read Parameter Page ECh,
//! Get / Set Features EEh / EFh, Read Status 70h / Enhanced 78h, Read 00h-30h, Multi-plane read 00h-32h, Copyback read 00h-35h,
//! Read Cache 31h / 3Fh, Change Read Column 05h-E0h / 06h-E0h, Page Program 80h-10h, Multi-plane 80h-11h, Cache program 80h-15h,
//! Change Write Column / Row 85h, Copyback program 85h-10h / 85h-11h, Block Erase 60h-D0h / D1h, ODT 1Bh / 1Ch (accepted, no
//! effect), ZQ calibration D9h / F9h. Not modelled: Volume Select, ODT Configure, training commands, DCC, LUN-level commands
//! D4h / D5h, Read Unique ID, NV-LPDDR4, SCA (README "Gaps").

use crate::cfg::Cfg;
use crate::spec::Iface;
use crate::{NS, Ps};
use std::collections::HashMap;

pub const SR_FAIL: u8 = 0x01;
pub const SR_FAILC: u8 = 0x02;
pub const SR_ARDY: u8 = 0x20;
pub const SR_RDY: u8 = 0x40;
pub const SR_WP: u8 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Read,
    Prog,
    Erase,
    Other,
}

/// One busy window: R/B_n (SR[6]) is low in `[fall, rise)`, the array is busy until `arr` (>= rise for cache operations).
#[derive(Clone, Copy, Debug)]
pub struct BusyWin {
    pub fall: Ps,
    pub rise: Ps,
    pub arr: Ps,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Idle,
    ReadAddr(u8),
    ReadCmd2,
    ColAddr(u8, bool),
    ColE0,
    ProgAddr(u8),
    ProgData,
    EraseAddr(u8),
    EraseD0,
    IdAddr,
    ParamAddr,
    FeatAddr(bool),
    FeatData(u8),
    StatEnh(u8),
    /// ZQ Calibration Long (F9h) / Short (D9h): the LUN address cycle is next
    ZqAddr(u8),
    /// ODT Configure (E2h): the LUN address cycle, then M0 M1 Rtt1 Rtt2
    OdtAddr,
    OdtData(u8),
    /// Training commands (6.31.4): the opcode and the address cycles still to come (62h: LUN + 3 pattern cycles; 63h, 64h, 18h: LUN)
    TrainAddr(u8, u8),
    /// Write DQ Training (Tx side) data input after 63h
    TxData,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Out {
    None,
    Page,
    Id,
    Param,
    Status,
    Feat,
    /// Read DQ Training pattern, Write DQ Training (Tx) read-back, DCC command pattern
    Train,
}

pub struct Nand {
    pub cfg: Cfg,
    mem: HashMap<(u32, u32), Vec<u8>>,
    preg: [Vec<u8>; 2],
    st: St,
    ab: Vec<u8>,
    plane: usize,
    col: usize,
    out: Out,
    last_out: Out,
    outpos: usize,
    id_addr: u8,
    feat_addr: u8,
    feat_buf: [u8; 4],
    feat: HashMap<u8, [u8; 4]>,
    /// ODT Configure settings M0 M1 Rtt1 Rtt2 (ONFI 5.2 6.25): retained across every reset, default 0000h (termination disabled)
    odt: [u8; 4],
    /// Read DQ Training pattern / Write Tx training registers / the DCC command's data (6.31.4)
    train_buf: Vec<u8>,
    tx_buf: [u8; 128],
    tx_pos: usize,
    pub busy: Option<BusyWin>,
    sr: u8,
    pending_iface: Option<(Iface, u32)>,
    mp_prog: Vec<(usize, u32)>,
    mp_erase: Vec<u32>,
    mp_read: Vec<(usize, u32)>,
    cur_row: u32,
    prog_pending: bool,
    pub iface: Iface,
    pub mode: u32,
    /// Time of the last command confirm that started a busy period (for the checker's tWB reference in the tests).
    pub wp_n: bool,
    pub t_feat: Ps,
}

pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u32 = 0x4F4E;
    for &b in data {
        for j in (0..8).rev() {
            let mut bit = crc & 0x8000;
            crc <<= 1;
            if (b >> j) & 1 != 0 {
                bit ^= 0x8000;
            }
            if bit != 0 {
                crc ^= 0x8005;
            }
        }
        crc &= 0xFFFF;
    }
    crc as u16
}

impl Nand {
    pub fn new(cfg: Cfg) -> Nand {
        let pt = cfg.geo.page_total();
        let iface = cfg.power_up;
        Nand {
            cfg,
            mem: HashMap::new(),
            preg: [vec![0xFF; pt], vec![0xFF; pt]],
            st: St::Idle,
            ab: Vec::new(),
            plane: 0,
            col: 0,
            out: Out::None,
            last_out: Out::None,
            outpos: 0,
            id_addr: 0,
            feat_addr: 0,
            feat_buf: [0; 4],
            // power-on defaults of the features with one (6.31.5: channel ODT 50 Ohm = 0110b; 6.31.6: internal VrefQ 35 % of VccQ = 46h)
            feat: HashMap::from([(0x20u8, [0, 0, 0x01, 0]), (0x22u8, [0x06, 0, 0, 0]), (0x23u8, [0x46, 0, 0, 0])]),
            odt: [0; 4],
            train_buf: Vec::new(),
            tx_buf: [0; 128],
            tx_pos: 0,
            busy: None,
            sr: SR_RDY | SR_ARDY | SR_WP,
            pending_iface: None,
            mp_prog: Vec::new(),
            mp_erase: Vec::new(),
            mp_read: Vec::new(),
            cur_row: 0,
            prog_pending: false,
            iface,
            mode: 0,
            wp_n: true,
            t_feat: 1_000_000,
        }
    }

    pub fn param_page(&self) -> Vec<u8> {
        let g = &self.cfg.geo;
        let mut p = vec![0u8; 256];
        p[0..4].copy_from_slice(b"ONFI");
        p[4] = 0x00;
        p[5] = 0x70; // revision bits 12..14 = ONFI 5.0, 5.1, 5.2 (5.2 ECN 003: bit 14 = 1 for 5.2 devices)
        p[8] = 0x1F; // optional commands: program cache, read cache, read cache commands, get/set features, status enhanced
        p[9] = 0x07;
        let pad = |dst: &mut [u8], s: &str| {
            for (i, d) in dst.iter_mut().enumerate() {
                *d = s.as_bytes().get(i).copied().unwrap_or(b' ');
            }
        };
        pad(&mut p[32..44], "CARCMODELS");
        pad(&mut p[44..64], "ONFI-REF-NAND");
        p[64] = 0xC0;
        p[80..84].copy_from_slice(&(g.page_bytes as u32).to_le_bytes());
        p[84..86].copy_from_slice(&(g.spare_bytes as u16).to_le_bytes());
        p[92..96].copy_from_slice(&g.pages_per_block.to_le_bytes());
        p[96..100].copy_from_slice(&g.blocks_per_lun.to_le_bytes());
        p[100] = 1;
        p[101] = 0x23;
        p[102] = 1;
        p[103..105].copy_from_slice(&20u16.to_le_bytes());
        p[105..107].copy_from_slice(&10_000u16.to_le_bytes());
        p[110] = 1;
        p[112] = 1;
        p[113] = 1; // one plane address bit: two planes
        p[114] = 0x04;
        p[129..131].copy_from_slice(&self.cfg.supported_sdr.to_le_bytes());
        p[141] = self.cfg.supported_nvddr;
        p[142] = (self.cfg.supported_nvddr2 & 0xFF) as u8;
        p[162] = ((self.cfg.supported_nvddr2 >> 8) & 0x7) as u8;
        p[151] = 0x01;
        let crc = crc16(&p[0..254]);
        p[254..256].copy_from_slice(&crc.to_le_bytes());
        p
    }

    fn param_stream(&self) -> Vec<u8> {
        let p = self.param_page();
        let mut v = Vec::new();
        for _ in 0..3 {
            v.extend_from_slice(&p);
        }
        v
    }

    fn row_split(&self, row: u32) -> (u32, u32) {
        let ppb = self.cfg.geo.pages_per_block;
        (row / ppb, row % ppb)
    }

    fn row_of(&self, a: &[u8]) -> u32 {
        a[0] as u32 | (a[1] as u32) << 8 | (a[2] as u32) << 16
    }

    fn load_page(&mut self, plane: usize, row: u32) {
        let (blk, pg) = self.row_split(row);
        let pt = self.cfg.geo.page_total();
        let v = self.mem.get(&(blk, pg)).cloned().unwrap_or_else(|| vec![0xFF; pt]);
        self.preg[plane] = v;
    }

    pub fn rb_n(&self, t: Ps) -> bool {
        match self.busy {
            Some(b) => !(t >= b.fall && t < b.rise),
            None => true,
        }
    }

    pub fn status(&self, t: Ps) -> u8 {
        let mut s = self.sr & !(SR_RDY | SR_ARDY);
        match self.busy {
            Some(b) => {
                if t >= b.rise || t < b.fall {
                    s |= SR_RDY;
                }
                if t >= b.arr || t < b.fall {
                    s |= SR_ARDY;
                }
            }
            None => s |= SR_RDY | SR_ARDY,
        }
        if self.wp_n {
            s |= SR_WP;
        } else {
            s &= !SR_WP;
        }
        s
    }

    /// The first time after `t` at which R/B_n changes (for `wake`).
    pub fn next_edge(&self, t: Ps) -> Option<Ps> {
        let b = self.busy?;
        [b.fall, b.rise, b.arr].into_iter().filter(|&x| x > t).min()
    }

    pub fn is_busy(&self, t: Ps) -> bool {
        self.busy.is_some_and(|b| t >= b.fall && t < b.arr.max(b.rise)) && !self.rb_n(t) || self.busy.is_some_and(|b| t >= b.fall && t < b.arr)
    }

    /// The pending interface / timing mode a Set Features of address 01h selected, applied when CE_n falls next (Section 4.5).
    pub fn take_pending_iface(&mut self) -> Option<(Iface, u32)> {
        self.pending_iface.take()
    }

    fn start_busy(&mut self, t: Ps, rb_len: Ps, arr_len: Ps, kind: Kind, wb: Ps) {
        let fall = t + wb;
        self.busy = Some(BusyWin { fall, rise: fall + rb_len, arr: fall + arr_len.max(rb_len), kind });
    }

    /// `t`: the time the confirming cycle was latched; `wb`: the device's tWB.
    pub fn cmd(&mut self, t: Ps, op: u8, wb: Ps) {
        let busy = self.busy.is_some_and(|b| t < b.rise.max(b.fall));
        let allowed = matches!(op, 0x70 | 0x78 | 0xFF | 0xFC | 0xFA);
        let cache_ok = self.busy.is_some_and(|b| t >= b.rise && t < b.arr);
        if busy && !allowed {
            return;
        }
        if cache_ok && !allowed && !matches!(op, 0x00 | 0x31 | 0x3F | 0x80 | 0x85 | 0x05 | 0x06 | 0xE0 | 0x10 | 0x15 | 0x11) {
            return;
        }
        let b = self.cfg.busy.clone();
        match (self.st, op) {
            (_, 0xFF | 0xFC | 0xFA) => self.do_reset(t, wb, op),
            (_, 0x70) => {
                self.last_out = if self.out != Out::Status { self.out } else { self.last_out };
                self.out = Out::Status;
                self.st = if self.st == St::StatEnh(0) { St::Idle } else { self.st };
            }
            (_, 0x78) => {
                self.last_out = if self.out != Out::Status { self.out } else { self.last_out };
                self.st = St::StatEnh(3);
                self.ab.clear();
            }
            (_, 0x00) if !matches!(self.st, St::ProgData) => {
                self.st = St::ReadAddr(5);
                self.ab.clear();
                self.out = Out::None;
            }
            (St::Idle, 0x05) => {
                self.st = St::ColAddr(2, false);
                self.ab.clear();
            }
            (St::Idle, 0x06) => {
                self.st = St::ColAddr(5, true);
                self.ab.clear();
            }
            (St::ColE0, 0xE0) => {
                self.st = St::Idle;
                self.out = Out::Page;
                self.outpos = self.col;
            }
            (St::ReadCmd2, 0x30 | 0x31 | 0x32 | 0x35) => {
                let row = self.row_of(&self.ab[2..5].to_vec());
                let col = self.ab[0] as usize | (self.ab[1] as usize) << 8;
                let (blk, _) = self.row_split(row);
                let plane = (blk & 1) as usize;
                self.st = St::Idle;
                self.col = col;
                self.plane = plane;
                self.cur_row = row;
                self.out = Out::None;
                match op {
                    0x32 => {
                        self.mp_read.push((plane, row));
                        self.start_busy(t, b.t_plrbsy, b.t_plrbsy, Kind::Read, wb);
                    }
                    0x35 => {
                        self.load_page(plane, row);
                        self.start_busy(t, b.t_r, b.t_r, Kind::Read, wb);
                    }
                    _ => {
                        for (p, r) in std::mem::take(&mut self.mp_read) {
                            self.load_page(p, r);
                        }
                        self.load_page(plane, row);
                        self.out = Out::Page;
                        self.outpos = col;
                        self.start_busy(t, b.t_r, b.t_r, Kind::Read, wb);
                        if op == 0x31 {
                            // read cache random: the addressed page is read, ready after tRCBSY
                            self.start_busy(t, b.t_rcbsy, b.t_r, Kind::Read, wb);
                        }
                    }
                }
            }
            (St::Idle, 0x31) => {
                // read cache sequential: next page of the block
                let row = self.cur_row + 1;
                self.cur_row = row;
                let (blk, _) = self.row_split(row);
                let plane = (blk & 1) as usize;
                self.plane = plane;
                self.load_page(plane, row);
                self.out = Out::Page;
                self.outpos = 0;
                self.start_busy(t, b.t_rcbsy, b.t_r, Kind::Read, wb);
            }
            (St::Idle, 0x3F) => {
                self.out = Out::Page;
                self.outpos = 0;
                self.start_busy(t, b.t_rcbsy, b.t_rcbsy, Kind::Read, wb);
            }
            (St::Idle, 0x80) | (St::Idle, 0x85) => {
                if op == 0x80 {
                    let pt = self.cfg.geo.page_total();
                    self.preg[0] = vec![0xFF; pt];
                    self.preg[1] = vec![0xFF; pt];
                    self.mp_prog.retain(|_| true);
                }
                self.st = St::ProgAddr(if op == 0x80 { 5 } else { 5 });
                self.ab.clear();
            }
            (St::ProgData | St::ProgAddr(0), 0x85) => {
                self.st = St::ProgAddr(2);
                self.ab.clear();
            }
            (St::ProgData, 0x10 | 0x11 | 0x15) => {
                self.st = St::Idle;
                let plane = self.plane;
                let row = self.cur_row;
                self.mp_prog.push((plane, row));
                self.prog_pending = false;
                match op {
                    0x11 => self.start_busy(t, b.t_plpbsy, b.t_plpbsy, Kind::Prog, wb),
                    _ => {
                        let items = std::mem::take(&mut self.mp_prog);
                        for (p, r) in items {
                            self.commit_prog(p, r);
                        }
                        if op == 0x15 {
                            self.start_busy(t, b.t_pcbsy, b.t_prog, Kind::Prog, wb);
                        } else {
                            self.start_busy(t, b.t_prog, b.t_prog, Kind::Prog, wb);
                        }
                    }
                }
            }
            (St::Idle, 0x60) => {
                self.st = St::EraseAddr(3);
                self.ab.clear();
            }
            (St::EraseD0, 0xD0 | 0xD1) => {
                self.st = St::Idle;
                let row = self.row_of(&self.ab[..3].to_vec());
                self.mp_erase.push(row);
                if op == 0xD1 {
                    self.start_busy(t, b.t_plebsy, b.t_plebsy, Kind::Erase, wb);
                } else {
                    for r in std::mem::take(&mut self.mp_erase) {
                        let (blk, _) = self.row_split(r);
                        self.mem.retain(|k, _| k.0 != blk);
                    }
                    self.start_busy(t, b.t_bers, b.t_bers, Kind::Erase, wb);
                }
            }
            (St::Idle, 0x90) => {
                self.st = St::IdAddr;
            }
            (St::Idle, 0xEC) => {
                self.st = St::ParamAddr;
            }
            (St::Idle, 0xEE) => self.st = St::FeatAddr(false),
            (St::Idle, 0xEF) => self.st = St::FeatAddr(true),
            (_, 0x1B | 0x1C) => {}
            // ZQ calibration: the command, then one row address cycle with the LUN address; the calibration busy starts there (6.27, 6.28)
            (St::Idle, 0xD9 | 0xF9) => self.st = St::ZqAddr(op),
            (St::Idle, 0xE2) => self.st = St::OdtAddr,
            // training commands (6.31.4): Read DQ Training 62h, Write DQ Training Tx 63h / read-back 64h, DCC training by command 18h
            (St::Idle | St::TxData, 0x62) => {
                self.st = St::TrainAddr(0x62, 4);
                self.ab.clear();
            }
            (St::Idle | St::TxData, 0x63 | 0x64 | 0x18) => {
                self.st = St::TrainAddr(op, 1);
                self.ab.clear();
            }
            _ => {
                // not a command of this state: ignored (the checker reports protocol errors; the target stays alive)
                if !matches!(self.st, St::ProgData) {
                    self.st = St::Idle;
                }
            }
        }
    }

    fn commit_prog(&mut self, plane: usize, row: u32) {
        let (blk, pg) = self.row_split(row);
        let pt = self.cfg.geo.page_total();
        let cur = self.mem.entry((blk, pg)).or_insert_with(|| vec![0xFF; pt]);
        for (d, s) in cur.iter_mut().zip(self.preg[plane].iter()) {
            *d &= *s;
        }
    }

    fn do_reset(&mut self, t: Ps, wb: Ps, op: u8) {
        let ty = self.busy.filter(|b| t < b.arr).map(|b| b.kind);
        let rst = crate::spec::trst_max(self.iface, self.mode);
        let late = if self.cfg.fault == crate::cfg::DevFault::TrstLate { self.cfg.fault_ps } else { 0 };
        let dur = match ty {
            Some(Kind::Read) => rst[0] + late,
            Some(Kind::Prog) => rst[1] + late,
            Some(Kind::Erase) => rst[2] + late,
            _ => self.cfg.busy.t_rst_idle,
        };
        self.st = St::Idle;
        self.out = Out::None;
        self.mp_prog.clear();
        self.mp_erase.clear();
        self.mp_read.clear();
        self.sr = SR_WP;
        if op == 0xFF {
            // Reset FFh: SDR / timing mode 0 afterwards, unless the NV-DDR3 interface is active (Section 6.31.1)
            if self.iface != Iface::NvDdr3 {
                self.pending_iface = Some((Iface::Sdr, 0));
                self.feat.remove(&0x01);
            }
        }
        let was_low = if self.rb_n(t) { None } else { self.busy.map(|b| b.fall) };
        self.start_busy(t, dur, dur, Kind::Other, wb);
        if let (Some(f), Some(b)) = (was_low, self.busy.as_mut()) {
            // R/B_n is already low: it stays low through the reset (no glitch); tRST is counted from the latest legal fall
            b.fall = f;
        }
    }

    pub fn addr(&mut self, _t: Ps, b: u8) {
        match self.st {
            St::ReadAddr(n) if n > 0 => {
                self.ab.push(b);
                self.st = if n == 1 { St::ReadCmd2 } else { St::ReadAddr(n - 1) };
            }
            St::ColAddr(n, enh) => {
                self.ab.push(b);
                if n == 1 {
                    self.col = self.ab[0] as usize | (self.ab[1] as usize) << 8;
                    if enh {
                        let row = self.row_of(&self.ab[2..5].to_vec());
                        let (blk, _) = self.row_split(row);
                        self.plane = (blk & 1) as usize;
                    }
                    self.st = St::ColE0;
                } else {
                    self.st = St::ColAddr(n - 1, enh);
                }
            }
            St::ProgAddr(n) if n > 0 => {
                self.ab.push(b);
                if n == 1 {
                    self.col = self.ab[0] as usize | (self.ab[1] as usize) << 8;
                    if self.ab.len() >= 5 {
                        let row = self.row_of(&self.ab[2..5].to_vec());
                        let (blk, _) = self.row_split(row);
                        self.plane = (blk & 1) as usize;
                        self.cur_row = row;
                    }
                    self.st = St::ProgData;
                } else {
                    self.st = St::ProgAddr(n - 1);
                }
            }
            St::EraseAddr(n) => {
                self.ab.push(b);
                self.st = if n == 1 { St::EraseD0 } else { St::EraseAddr(n - 1) };
            }
            St::IdAddr => {
                self.id_addr = b;
                self.st = St::Idle;
                self.out = Out::Id;
                self.outpos = 0;
            }
            St::ParamAddr => {
                self.st = St::Idle;
                self.out = Out::Param;
                self.outpos = 0;
                // tR of the first parameter page read: 200 us (busy started by the confirming cycle: here the address cycle)
                let t = _t;
                let d = self.cfg.busy.t_r_param;
                self.start_busy(t, d, d, Kind::Read, 100 * NS);
            }
            St::FeatAddr(set) => {
                self.feat_addr = b;
                if set {
                    self.st = St::FeatData(0);
                } else {
                    self.st = St::Idle;
                    self.out = Out::Feat;
                    self.outpos = 0;
                    self.feat_buf = *self.feat.get(&b).unwrap_or(&[0; 4]);
                    let d = self.t_feat + if self.cfg.fault == crate::cfg::DevFault::TfeatLate { self.cfg.fault_ps } else { 0 };
                    self.start_busy(_t, d, d, Kind::Other, 100 * NS);
                }
            }
            St::ZqAddr(op) => {
                // tZQCS 0.4 us, tZQCL 1 us (Table 4-67)
                let d = (if op == 0xD9 { 400 * NS } else { 1000 * NS }) + if self.cfg.fault == crate::cfg::DevFault::TzqLate { self.cfg.fault_ps } else { 0 };
                self.st = St::Idle;
                self.start_busy(_t, d, d, Kind::Other, 100 * NS);
            }
            St::OdtAddr => self.st = St::OdtData(0),
            St::TrainAddr(op, n) => {
                self.ab.push(b);
                if n > 1 {
                    self.st = St::TrainAddr(op, n - 1);
                    return;
                }
                self.st = St::Idle;
                match op {
                    0x62 => {
                        // the pattern: DQx repeats `first` then `second` (each LSB first), inverted where bit x of the mask is 1 (Figure 6-51)
                        let (mask, d1, d2) = (self.ab[1], self.ab[2], self.ab[3]);
                        self.train_buf = (0..16)
                            .map(|k| {
                                (0..8).fold(0u8, |acc, x| {
                                    let bit = if k < 8 { (d1 >> k) & 1 } else { (d2 >> (k - 8)) & 1 };
                                    acc | ((bit ^ ((mask >> x) & 1)) << x)
                                })
                            })
                            .collect();
                        self.out = Out::Train;
                        self.outpos = 0;
                    }
                    0x63 => self.st = St::TxData,
                    0x64 => {
                        self.train_buf = self.tx_buf[..16].to_vec();
                        self.out = Out::Train;
                        self.outpos = 0;
                    }
                    _ => {
                        // DCC training by command: a vendor data pattern (defined here: alternating 55h / AAh), toggled for a page
                        self.train_buf = vec![0x55, 0xAA];
                        self.out = Out::Train;
                        self.outpos = 0;
                    }
                }
                if op == 0x63 {
                    self.tx_pos = 0;
                }
            }
            St::StatEnh(n) => {
                self.ab.push(b);
                if n == 1 {
                    self.st = St::Idle;
                    self.out = Out::Status;
                } else {
                    self.st = St::StatEnh(n - 1);
                }
            }
            _ => {}
        }
    }

    pub fn din(&mut self, t: Ps, b: u8, wb: Ps) {
        match self.st {
            St::ProgData => {
                let pt = self.cfg.geo.page_total();
                if self.col < pt {
                    self.preg[self.plane][self.col] = b;
                }
                self.col += 1;
            }
            St::TxData => {
                // Write DQ Training (Tx side): the pre-defined size is 16 bytes (FA 20h B2 = 01h), later bytes are lost
                if self.tx_pos < 128 {
                    self.tx_buf[self.tx_pos] = b;
                }
                self.tx_pos += 1;
            }
            St::OdtData(n) => {
                self.odt[n as usize] = b;
                self.st = if n == 3 { St::Idle } else { St::OdtData(n + 1) };
            }
            St::FeatData(n) => {
                self.feat_buf[n as usize] = b;
                if n == 3 {
                    self.st = St::Idle;
                    if self.feat_addr == 0x20 {
                        // FA 20h B2: Write Training Tx data size and Read Training pattern length are read only
                        self.feat_buf[2] = self.feat.get(&0x20).map_or(0x01, |v| v[2]);
                    }
                    self.feat.insert(self.feat_addr, self.feat_buf);
                    if self.feat_addr == 0x01 {
                        let p1 = self.feat_buf[0];
                        let mode = (p1 & 0x0F) as u32 | (((p1 >> 7) & 1) as u32) << 4;
                        let iface = match (p1 >> 4) & 3 {
                            0 => Iface::Sdr,
                            1 => Iface::NvDdr,
                            2 => Iface::NvDdr2,
                            _ => Iface::NvDdr3,
                        };
                        self.pending_iface = Some((iface, mode));
                    }
                    let d = self.t_feat + if self.cfg.fault == crate::cfg::DevFault::TfeatLate { self.cfg.fault_ps } else { 0 };
                    self.start_busy(t, d, d, Kind::Other, wb);
                } else {
                    self.st = St::FeatData(n + 1);
                }
            }
            _ => {}
        }
    }

    /// Can the target take data input now (the cycle classification of the PHY needs this)?
    pub fn expects_din(&self) -> bool {
        matches!(self.st, St::ProgData | St::FeatData(_) | St::OdtData(_) | St::TxData)
    }

    /// Set Features data phase (each byte is sent twice in the DDR interfaces).
    pub fn in_feat_data(&self) -> bool {
        matches!(self.st, St::FeatData(_) | St::OdtData(_))
    }

    /// Does the current data output repeat every byte twice in the DDR interfaces (Read ID, Read Status, Get Features)?
    pub fn out_dup(&self) -> bool {
        matches!(self.out, Out::Id | Out::Status | Out::Feat)
    }

    pub fn out_active(&self) -> bool {
        self.out != Out::None || matches!(self.st, St::ReadAddr(5))
    }

    /// Next output byte.
    pub fn dout(&mut self, t: Ps) -> u8 {
        if self.out == Out::None && self.st == St::ReadAddr(5) {
            self.out = self.last_out; // Read Status returned to read mode by 00h
            self.st = St::Idle;
        }
        let i = self.outpos;
        match self.out {
            Out::Status => self.status(t),
            Out::Page => {
                self.outpos += 1;
                self.preg[self.plane].get(i).copied().unwrap_or(0xFF)
            }
            Out::Id => {
                self.outpos += 1;
                let v: [u8; 5] = if self.id_addr == 0x20 { [b'O', b'N', b'F', b'I', 0] } else { [0xC0, 0xDE, 0x00, 0x26, 0x00] };
                v.get(i).copied().unwrap_or(0)
            }
            Out::Param => {
                self.outpos += 1;
                let s = self.param_stream();
                s.get(i).copied().unwrap_or(0xFF)
            }
            Out::Feat => {
                self.outpos += 1;
                self.feat_buf.get(i).copied().unwrap_or(0)
            }
            Out::Train => {
                self.outpos += 1;
                // the pattern wraps when the host toggles RE_n for more than its length
                self.train_buf.get(i % self.train_buf.len().max(1)).copied().unwrap_or(0xFF)
            }
            Out::None => 0xFF,
        }
    }

    /// The ODT Configure settings (M0, M1, Rtt1, Rtt2).
    pub fn odt_cfg(&self) -> [u8; 4] {
        self.odt
    }

    /// The stored value of a feature address (the four parameters P1..P4), `None` if it was never set and has no default.
    pub fn feature(&self, fa: u8) -> Option<[u8; 4]> {
        self.feat.get(&fa).copied()
    }

    pub fn array_row(&self, block: u32, page: u32) -> Option<&Vec<u8>> {
        self.mem.get(&(block, page))
    }
}
