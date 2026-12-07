// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL.cachemem component registers of a device (CXL 4.0 8.2.4): the capability array, the CXL HDM Decoder Capability structure with its decoders, the commit flow, HPA
//! to DPA conversion with interleaving, and the memory device registers with a basic mailbox (8.2.9). `HdmChecker` judges the register accesses and the decode results.

use crate::report::Reporter;
use crate::rules::Rule;
use crate::mutation::th;
use periph::Ps;

/// Offsets inside the 64 KB component register block of the model (BAR0 + 0).
pub const CACHEMEM_BASE: u16 = 0x1000;
pub const CAP_ARRAY: u16 = 0x1000;
pub const CXL_CAP_STRUCT: u16 = 0x1020;
pub const HDM_BASE: u16 = 0x1200;
/// Offsets in the memory device register block (BAR0 + 0x10000).
pub const DEVREG_BASE: u32 = 0x1_0000;
pub const MBOX_BASE: u32 = DEVREG_BASE + 0x100;
pub const MBOX_PAYLOAD: u32 = MBOX_BASE + 0x20;
pub const MBOX_PAYLOAD_SIZE: usize = 256;

pub const CAP_ID_CXL: u16 = 1;
pub const CAP_ID_RAS: u16 = 2;
pub const CAP_ID_HDM: u16 = 5;

/// Fault knobs of the register model.
#[derive(Clone, Copy, Debug, Default)]
pub struct HdmFaults {
    pub decoder_count_12: bool,
    pub no_hdm_capability: bool,
    pub commit_ignores_checks: bool,
    pub commit_late: bool,
    pub lock_ignored: bool,
    pub commit_out_of_order: bool,
    pub zero_size_decodes: bool,
    pub wrong_dpa: bool,
    pub iw_any: bool,
    pub rsvd_bits_writable: bool,
    pub miss_returns_zero: bool,
    pub miss_write_no_ndr: bool,
    pub enable_ignored: bool,
    pub nxm_cap_clear: bool,
    pub bad_array_header: bool,
    pub bad_mailbox_type: bool,
    pub wrong_trt: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Dec {
    base: u64,
    size: u64,
    ctrl: u32,
    skip: u64,
    commit_at: Option<Ps>,
}

pub const C_IG: u32 = 0xF;
pub const C_IW_SHIFT: u32 = 4;
pub const C_LOC: u32 = 1 << 8;
pub const C_COMMIT: u32 = 1 << 9;
pub const C_COMMITTED: u32 = 1 << 10;
pub const C_ERR: u32 = 1 << 11;
pub const C_TRT: u32 = 1 << 12;
pub const C_BI: u32 = 1 << 13;
pub const C_ISP_SHIFT: u32 = 24;

/// Interleave ways of an IW encoding (`None`: reserved).
pub fn ways_of(iw: u32) -> Option<u64> {
    Some(match iw {
        0 => 1,
        1 => 2,
        2 => 4,
        3 => 8,
        4 => 16,
        8 => 3,
        9 => 6,
        10 => 12,
        _ => return None,
    })
}

/// Result of decoding an HPA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decode {
    Dpa(u64),
    Miss,
}

/// HPA to DPA (8.2.4.20.13, Device Decode Logic): the device removes the interleave bits (IW bits at position IG + 8, a divide by 3 for 3 / 6 / 12 way) from every HPA a
/// committed decoder positively decodes; it does not check which way the chunk belongs to (that is routing done upstream). `skip` is the DPA base of the decoder (defined here:
/// the model takes the DPA Skip register as the accumulated DPABase). `isp` is accepted for the callers' symmetry and unused.
pub fn hpa_to_dpa(hpa: u64, base: u64, ig: u32, ways: u64, isp: u64, skip: u64) -> Option<u64> {
    let _ = isp;
    let off = hpa - base;
    let gran = 256u64 << ig;
    let chunk = off / gran;
    Some(skip + (chunk / ways) * gran + off % gran)
}

#[derive(Clone, Debug)]
pub struct CompRegs {
    pub f: HdmFaults,
    pub n_dec: usize,
    dec: Vec<Dec>,
    global: u32,
    /// 256B flit capable: MemData-NXM Capable is set.
    pub f256: bool,
    /// Supported Coherency Models (00 unknown, 01 device coherent, 10 host-only, 11 both).
    pub coherency: u32,
    pub now: Ps,
    pub commit_delay: Ps,
    /// DVSEC range 1 for decoding without HDM decoders.
    pub legacy: Option<(u64, u64)>,
    // memory device registers
    mbox_ctrl: u32,
    mbox_cmd: u64,
    mbox_status: u64,
    mbox_payload: Vec<u8>,
    pub capacity: u64,
}

impl CompRegs {
    pub fn new(n_dec: usize, f: HdmFaults) -> CompRegs {
        CompRegs { f, n_dec, dec: vec![Dec::default(); 16], global: 0, f256: true, coherency: 3, now: 0, commit_delay: 1_000_000, legacy: None, mbox_ctrl: 0, mbox_cmd: 0, mbox_status: 0, mbox_payload: vec![0; MBOX_PAYLOAD_SIZE], capacity: 0x1000_0000 }
    }

    fn count_enc(&self) -> u32 {
        if self.f.decoder_count_12 {
            return 6;
        }
        match self.n_dec {
            1 => 0,
            2 => 1,
            4 => 2,
            6 => 3,
            8 => 4,
            _ => 5,
        }
    }

    fn cap_reg(&self) -> u32 {
        let mut v = self.count_enc() | 1 << 8 | 1 << 9 | 1 << 10 | 1 << 11 | 1 << 12;
        if self.f256 && !self.f.nxm_cap_clear {
            v |= 1 << 20;
        }
        v | self.coherency << 21
    }

    fn array_entries(&self) -> Vec<(u16, u16)> {
        let mut v = vec![(CAP_ID_CXL, CXL_CAP_STRUCT), (CAP_ID_RAS, 0x1100)];
        if !self.f.no_hdm_capability {
            v.push((CAP_ID_HDM, HDM_BASE));
        }
        v
    }

    /// Read a 32-bit register of the component register block (`off` from the start of the 64 KB block).
    pub fn read32(&self, off: u16) -> u32 {
        if off == CAP_ARRAY {
            let n = self.array_entries().len() as u32;
            let id = if self.f.bad_array_header { 2 } else { CAP_ID_CXL as u32 };
            return id | 1 << 16 | 1 << 20 | n << 24;
        }
        if off > CAP_ARRAY && off < CAP_ARRAY + 4 + 4 * self.array_entries().len() as u16 {
            let (id, ptr) = self.array_entries()[((off - CAP_ARRAY) / 4 - 1) as usize];
            return id as u32 | 1 << 16 | ((ptr - CACHEMEM_BASE) as u32) << 20;
        }
        if off >= HDM_BASE && off < HDM_BASE + 0x10 + 0x20 * self.n_dec as u16 && !self.f.no_hdm_capability {
            let r = off - HDM_BASE;
            return match r {
                0 => self.cap_reg(),
                4 => self.global,
                0x10.. => {
                    let n = ((r - 0x10) / 0x20) as usize;
                    let d = &self.dec[n];
                    match (r - 0x10) % 0x20 {
                        0x00 => (d.base as u32) & if self.f.rsvd_bits_writable { 0xFFFF_FFFF } else { 0xF000_0000 },
                        0x04 => (d.base >> 32) as u32,
                        0x08 => (d.size as u32) & if self.f.rsvd_bits_writable { 0xFFFF_FFFF } else { 0xF000_0000 },
                        0x0C => (d.size >> 32) as u32,
                        0x10 => d.ctrl,
                        0x14 => d.skip as u32,
                        0x18 => (d.skip >> 32) as u32,
                        _ => 0,
                    }
                }
                _ => 0,
            };
        }
        0
    }

    fn locked(&self, n: usize) -> bool {
        let d = &self.dec[n];
        d.ctrl & C_LOC != 0 && d.ctrl & C_COMMITTED != 0 && !self.f.lock_ignored
    }

    pub fn write32(&mut self, off: u16, v: u32) {
        if off < HDM_BASE || off >= HDM_BASE + 0x10 + 0x20 * self.n_dec as u16 || self.f.no_hdm_capability {
            return;
        }
        let r = off - HDM_BASE;
        if r == 4 {
            self.global = v & 3;
            return;
        }
        if r < 0x10 {
            return;
        }
        let n = ((r - 0x10) / 0x20) as usize;
        let reg = (r - 0x10) % 0x20;
        let locked = self.locked(n);
        let now = self.now;
        let rsvd = if self.f.rsvd_bits_writable { 0xFFFF_FFFF } else { 0xF000_0000 };
        let d = &mut self.dec[n];
        match reg {
            0x00 if !locked => d.base = (d.base & !0xFFFF_FFFF) | (v & rsvd) as u64,
            0x04 if !locked => d.base = (d.base & 0xFFFF_FFFF) | (v as u64) << 32,
            0x08 if !locked => d.size = (d.size & !0xFFFF_FFFF) | (v & rsvd) as u64,
            0x0C if !locked => d.size = (d.size & 0xFFFF_FFFF) | (v as u64) << 32,
            0x10 => {
                let was = d.ctrl & C_COMMIT != 0;
                let keep = d.ctrl & (C_COMMITTED | C_ERR);
                if !locked {
                    let mut w = v & !(C_COMMITTED | C_ERR);
                    // Target Range Type is read only on a device with a single supported coherency model
                    if !self.f.wrong_trt {
                        match self.coherency {
                            1 => w &= !C_TRT,
                            2 => w |= C_TRT,
                            _ => {}
                        }
                    }
                    d.ctrl = w | keep;
                } else {
                    // only the Commit bit can change (and it stays set under Lock On Commit)
                    d.ctrl |= C_COMMIT;
                }
                if v & C_COMMIT != 0 && !was {
                    d.commit_at = Some(now);
                    d.ctrl &= !(C_COMMITTED | C_ERR);
                } else if v & C_COMMIT == 0 && !locked {
                    d.ctrl &= !(C_COMMITTED | C_ERR);
                    d.commit_at = None;
                }
            }
            0x14 if !locked => d.skip = (d.skip & !0xFFFF_FFFF) | v as u64,
            0x18 if !locked => d.skip = (d.skip & 0xFFFF_FFFF) | (v as u64) << 32,
            _ => {}
        }
    }

    /// Time passes: pending commits complete.
    pub fn tick(&mut self, now: Ps) {
        self.now = now;
        let delay = if self.f.commit_late { 12_000_000_000 } else { self.commit_delay };
        for n in 0..self.n_dec {
            let Some(t) = self.dec[n].commit_at else { continue };
            if now < t + delay {
                continue;
            }
            self.dec[n].commit_at = None;
            let ok = self.commit_checks(n);
            let d = &mut self.dec[n];
            if ok {
                d.ctrl |= C_COMMITTED;
            } else {
                d.ctrl |= C_ERR;
            }
        }
    }

    fn commit_checks(&self, n: usize) -> bool {
        let d = &self.dec[n];
        let iw = (d.ctrl >> C_IW_SHIFT) & 0xF;
        let ig = d.ctrl & C_IG;
        if (ways_of(iw).is_none() || ig > 6) && !self.f.iw_any {
            return false;
        }
        if self.f.commit_ignores_checks {
            return true;
        }
        if d.ctrl & C_LOC != 0 {
            if n > 0 {
                let p = &self.dec[n - 1];
                if d.base < p.base + p.size {
                    return false;
                }
                if p.ctrl & C_COMMITTED == 0 && !self.f.commit_out_of_order {
                    return false;
                }
            }
            if d.base.checked_add(d.size).is_none() {
                return false;
            }
            if iw >= 8 && d.size % 3 != 0 {
                return false;
            }
        }
        true
    }

    pub fn committed(&self, n: usize) -> bool {
        self.dec[n].ctrl & C_COMMITTED != 0
    }

    /// The registers of decoder `n` as programmed: Base, Size, Control and the 64 bits at offsets 14h / 18h (DPA Skip of a device, Target Port Identifier List of a switch:
    /// byte i is the Port Number of interleave way i).
    pub fn dec_view(&self, n: usize) -> (u64, u64, u32, u64) {
        let d = &self.dec[n];
        (d.base, d.size, d.ctrl, d.skip)
    }

    /// Decode an HPA the way the device does: with the HDM decoders when HDM Decoder Enable is set, else with the DVSEC range.
    pub fn decode(&self, hpa: u64) -> (Decode, bool) {
        let enable = self.global & 2 != 0 && !self.f.enable_ignored;
        if !enable {
            return match self.legacy {
                Some((b, s)) if hpa >= b && hpa < b + s => (Decode::Dpa(hpa - b), false),
                _ => (Decode::Miss, false),
            };
        }
        for n in 0..self.n_dec {
            let d = &self.dec[n];
            if d.ctrl & C_COMMITTED == 0 {
                continue;
            }
            let iw = (d.ctrl >> C_IW_SHIFT) & 0xF;
            let ways = ways_of(iw).unwrap_or(1);
            let ig = d.ctrl & C_IG;
            let isp = ((d.ctrl >> C_ISP_SHIFT) & 0xF) as u64;
            if d.size == 0 {
                if self.f.zero_size_decodes && hpa == d.base {
                    return (Decode::Dpa(0), true);
                }
                continue;
            }
            if hpa >= d.base && hpa < d.base + d.size {
                return match hpa_to_dpa(hpa, d.base, ig, ways, isp, d.skip) {
                    Some(dpa) => (Decode::Dpa(if self.f.wrong_dpa { dpa ^ 0x40 } else { dpa }), true),
                    None => (Decode::Miss, true),
                };
            }
        }
        (Decode::Miss, true)
    }

    pub fn poison_on_error(&self) -> bool {
        self.global & 1 != 0
    }

    // ---- memory device registers + mailbox
    pub fn dev_read32(&self, off: u32) -> u32 {
        let o = off - DEVREG_BASE;
        match o {
            // device capabilities array header (id 0001h device status, 0002h primary mailbox, 4000h memory device)
            0x00 => 0x0000_0001 | 1 << 16,
            0x100 => {
                // mailbox capabilities: payload size 2^8, type 001b
                let ty = if self.f.bad_mailbox_type { 0 } else { 1 };
                8 | ty << 19
            }
            0x104 => self.mbox_ctrl,
            0x108 => self.mbox_cmd as u32,
            0x10C => (self.mbox_cmd >> 32) as u32,
            0x110 => self.mbox_status as u32,
            0x114 => (self.mbox_status >> 32) as u32,
            o if (0x120..0x120 + MBOX_PAYLOAD_SIZE as u32).contains(&o) => {
                let i = (o - 0x120) as usize;
                u32::from_le_bytes([self.mbox_payload[i], self.mbox_payload[i + 1], self.mbox_payload[i + 2], self.mbox_payload[i + 3]])
            }
            _ => 0,
        }
    }

    pub fn dev_write32(&mut self, off: u32, v: u32) {
        let o = off - DEVREG_BASE;
        match o {
            0x104 => {
                self.mbox_ctrl = v & 1;
                if v & 1 != 0 {
                    self.run_command();
                    self.mbox_ctrl &= !1; // the doorbell is cleared when the command completes
                }
            }
            0x108 => self.mbox_cmd = (self.mbox_cmd & !0xFFFF_FFFF) | v as u64,
            0x10C => self.mbox_cmd = (self.mbox_cmd & 0xFFFF_FFFF) | (v as u64) << 32,
            o if (0x120..0x120 + MBOX_PAYLOAD_SIZE as u32).contains(&o) => {
                let i = (o - 0x120) as usize;
                self.mbox_payload[i..i + 4].copy_from_slice(&v.to_le_bytes());
            }
            _ => {}
        }
    }

    fn run_command(&mut self) {
        let opcode = (self.mbox_cmd & 0xFFFF) as u16;
        let ret: u64 = match opcode {
            // Identify Memory Device: total capacity in multiples of 256 MB at byte 16
            0x4000 => {
                for b in self.mbox_payload.iter_mut() {
                    *b = 0;
                }
                self.mbox_payload[..16].copy_from_slice(b"CXL-REF-FW-0001\0");
                let units = self.capacity / (256 << 20);
                self.mbox_payload[16..24].copy_from_slice(&units.to_le_bytes());
                self.mbox_payload[24..32].copy_from_slice(&units.to_le_bytes());
                self.mbox_cmd = (self.mbox_cmd & 0xFFFF) | 0x43 << 16;
                0
            }
            _ => 3, // Unsupported
        };
        self.mbox_status = ret << 32;
    }
}

// ------------------------------------------------------------------------------------------------------------------------------
// checker
// ------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum HdmEv {
    Rd(u16, u32),
    Wr(u16, u32),
    /// A CXL.mem access decoded by the device: the HPA, the DPA it used (`None`: not decoded), whether it used the HDM decoders, and for a miss the response it gave:
    /// (data all ones, poisoned, NDR sent).
    Access { hpa: u64, write: bool, dpa: Option<u64>, via_hdm: bool, miss_resp: Option<(bool, bool, bool)> },
    /// A memory device register read.
    DevRd(u32, u32),
    /// A message of this kind crossed the link to / from the device.
    Proto(crate::msg::Kind),
    /// Walk of the capability array finished: is the device a Type 3?
    ArrayDone { type3: bool },
}

#[derive(Clone, Debug, Default)]
struct DecShadow {
    base: u64,
    size: u64,
    skip: u64,
    ctrl: u32,
    commit_wr_at: Option<Ps>,
    judged: bool,
    locked_snapshot: Option<(u64, u64, u32)>,
}

pub struct HdmChecker {
    pub r: Reporter,
    /// 1, 2 or 3; 0 = not judged.
    pub dev_type: u8,
    pub f256: bool,
    pub coherency: u32,
    dec: Vec<DecShadow>,
    global: u32,
    n_dec: usize,
    array: Vec<(u16, u16)>,
    array_n: Option<u32>,
    hdm_base: Option<u16>,
}

impl HdmChecker {
    pub fn new() -> HdmChecker {
        HdmChecker { r: Reporter::new(), dev_type: 0, f256: true, coherency: 3, dec: vec![DecShadow::default(); 16], global: 0, n_dec: 0, array: vec![], array_n: None, hdm_base: None }
    }

    fn ensure(&mut self, n: usize) {
        if n >= self.dec.len() {
            self.dec.resize(n + 1, DecShadow::default());
        }
    }

    pub fn feed(&mut self, ev: HdmEv) {
        match ev {
            HdmEv::Rd(off, v) => self.rd(off, v),
            HdmEv::Wr(off, v) => self.wr(off, v),
            HdmEv::Access { hpa, write, dpa, via_hdm, miss_resp } => self.access(hpa, write, dpa, via_hdm, miss_resp),
            HdmEv::DevRd(off, v) => {
                if off - DEVREG_BASE == 0x100 {
                    let ty = (v >> 19) & 7;
                    self.r.chk(Rule::MailboxType, ty == 1, || format!("Mailbox Capabilities Type {ty} on a memory device"));
                }
            }
            HdmEv::Proto(k) => {
                use crate::msg::Kind::*;
                let cache = matches!(k, D2hReq | D2hRsp | D2hDh | H2dReq | H2dRsp | H2dDh);
                let mem = matches!(k, M2sReq | M2sRwd | S2mNdr | S2mDrs | M2sBirsp | S2mBisnp);
                let bad = (self.dev_type == 1 && mem) || (self.dev_type == 3 && cache);
                self.r.chk(Rule::DevTypeProtocols, !bad, || format!("{k:?} on a Type {} device", self.dev_type));
            }
            HdmEv::ArrayDone { type3 } => {
                let hdm = self.array.iter().any(|(id, _)| *id == CAP_ID_HDM);
                if self.dev_type != 0 {
                    self.r.chk(Rule::DevTypeHdm, hdm == (self.dev_type != 1), || format!("Type {} device with HDM capability present = {hdm}", self.dev_type));
                }
                if type3 && self.dev_type == 0 {
                    self.r.chk(Rule::Type3HasHdm, hdm, || "a Type 3 device without a CXL HDM Decoder Capability structure".into());
                }
            }
        }
    }

    fn rd(&mut self, off: u16, v: u32) {
        if off == CAP_ARRAY {
            let id = v & 0xFFFF;
            let ver = (v >> 16) & 15;
            let n = v >> 24;
            self.array_n = Some(n);
            self.array.clear();
            self.r.chk(Rule::CapArrayHeader, id == CAP_ID_CXL as u32 && ver >= 1, || format!("capability array header {v:#010x}"));
            return;
        }
        if off > CAP_ARRAY && off < CAP_ARRAY + 0x20 {
            let k = (off - CAP_ARRAY) / 4;
            let id = (v & 0xFFFF) as u16;
            let ptr = (v >> 20) as u16 + CACHEMEM_BASE;
            self.array.push((id, ptr));
            if id == CAP_ID_HDM {
                self.hdm_base = Some(ptr);
            }
            if let Some(n) = self.array_n
                && k as u32 == n
            {
                // one entry more than Array_Size says it has: the header disagrees with the entries that follow
            }
            return;
        }
        let Some(h) = self.hdm_base else { return };
        if off < h || off >= h + 0x10 + 0x20 * 16 {
            return;
        }
        let r = off - h;
        if r == 0 {
            let cnt = v & 0xF;
            self.n_dec = match cnt {
                0 => 1,
                1 => 2,
                2 => 4,
                3 => 6,
                4 => 8,
                5 => 10,
                _ => 16,
            };
            self.r.chk(Rule::DecoderCountLimit, cnt <= 5, || format!("Decoder Count encoding {cnt:#x} on a device (more than 10 decoders)"));
            if self.f256 {
                self.r.chk(Rule::NxmCapable, v & (1 << 20) != 0, || "MemData-NXM Capable is 0 on a 256B Flit mode capable device".into());
            }
            self.coherency = (v >> 21) & 3;
            return;
        }
        if r == 4 {
            self.global = v;
            return;
        }
        if r < 0x10 {
            return;
        }
        let n = ((r - 0x10) / 0x20) as usize;
        self.ensure(n);
        let reg = (r - 0x10) % 0x20;
        match reg {
            0x00 | 0x08 => {
                self.r.chk(Rule::HdmRsvdBits, v & 0x0FFF_FFFF == 0, || format!("decoder {n} Base/Size Low {v:#010x} has reserved bits set"));
                let sh = &mut self.dec[n];
                if reg == 0 { sh.base = (sh.base & !0xFFFF_FFFF) | v as u64 } else { sh.size = (sh.size & !0xFFFF_FFFF) | v as u64 }
            }
            0x04 => self.dec[n].base = (self.dec[n].base & 0xFFFF_FFFF) | (v as u64) << 32,
            0x0C => self.dec[n].size = (self.dec[n].size & 0xFFFF_FFFF) | (v as u64) << 32,
            0x14 => self.dec[n].skip = (self.dec[n].skip & !0xFFFF_FFFF) | v as u64,
            0x18 => self.dec[n].skip = (self.dec[n].skip & 0xFFFF_FFFF) | (v as u64) << 32,
            0x10 => self.ctrl_read(n, v),
            _ => {}
        }
    }

    fn ctrl_read(&mut self, n: usize, v: u32) {
        let now = self.r.now;
        let iw = (v >> C_IW_SHIFT) & 0xF;
        let ig = v & C_IG;
        let legal = ways_of(iw).is_some() && ig <= 6;
        let committed = v & C_COMMITTED != 0;
        let err = v & C_ERR != 0;
        let loc = v & C_LOC != 0;
        // DV4: neither Committed nor Error Not Committed 10 ms after the Commit write
        if let Some(t) = self.dec[n].commit_wr_at
            && !committed
            && !err
        {
            let lim = th("CXL-DV4", 0, 10_000_000_000) as Ps;
            self.r.chk(Rule::CommitTime, now <= t + lim, || format!("decoder {n}: no Committed / Error Not Committed {} ps after the Commit write", now - t));
        }
        if committed || err {
            let sh = self.dec[n].clone();
            self.dec[n].commit_wr_at = None;
            // DV9: illegal encodings never commit
            if !legal {
                self.r.chk(Rule::LegalInterleave, !committed, || format!("decoder {n} with IW {iw} IG {ig} committed"));
            } else {
                // DV3 / DV6: the consistency checks of Lock On Commit
                if loc && !sh.judged {
                    let mut why: Option<&str> = None;
                    let prev_committed = n == 0 || self.dec[n - 1].ctrl & C_COMMITTED != 0;
                    let prev_end = if n > 0 { self.dec[n - 1].base + self.dec[n - 1].size } else { 0 };
                    let mut order_fail = false;
                    let mut other_fail = false;
                    if n > 0 && !prev_committed {
                        order_fail = true;
                        why = Some("the previous decoder is not committed");
                    }
                    if n > 0 && sh.base < prev_end {
                        other_fail = true;
                        why = Some("base below the limit of the previous decoder");
                    }
                    if sh.base.checked_add(sh.size).is_none() {
                        other_fail = true;
                        why = Some("base + size wraps around");
                    }
                    if iw >= 8 && sh.size % 3 != 0 {
                        other_fail = true;
                        why = Some("size of a 3-6-12 way decoder is not a multiple of 3");
                    }
                    let should_fail = order_fail || other_fail;
                    if order_fail && committed {
                        self.r.fail(Rule::CommitOrder, || format!("decoder {n} committed while decoder {} is not", n - 1));
                    } else if other_fail && committed {
                        self.r.fail(Rule::CommitChecks, || format!("decoder {n} committed although {}", why.unwrap_or("a check fails")));
                    } else if !should_fail && err {
                        self.r.fail(Rule::CommitChecks, || format!("decoder {n} reports Error Not Committed although every check passes"));
                    }
                }
                // DV17: Target Range Type vs the coherency model
                if committed {
                    let trt = v & C_TRT != 0;
                    let bad = (self.coherency == 1 && trt) || (self.coherency == 2 && !trt);
                    self.r.chk(Rule::TargetRangeType, !bad, || format!("decoder {n}: Target Range Type {} with Supported Coherency Models {}", trt as u8, self.coherency));
                }
            }
            self.dec[n].judged = true;
            // DV5: lock snapshot
            if committed && loc {
                match self.dec[n].locked_snapshot {
                    None => self.dec[n].locked_snapshot = Some((sh.base, sh.size, v)),
                    Some((b, s, c)) => {
                        self.r.chk(Rule::LockOnCommit, b == sh.base && s == sh.size && c & !C_COMMIT == v & !C_COMMIT, || format!("decoder {n}: a locked field changed"));
                    }
                }
            }
        }
        self.dec[n].ctrl = v;
    }

    fn wr(&mut self, off: u16, v: u32) {
        let Some(h) = self.hdm_base else { return };
        if off < h || off >= h + 0x10 + 0x20 * 16 {
            return;
        }
        let r = off - h;
        if r == 4 {
            self.global = v;
            return;
        }
        if r < 0x10 {
            return;
        }
        let n = ((r - 0x10) / 0x20) as usize;
        self.ensure(n);
        let reg = (r - 0x10) % 0x20;
        let now = self.r.now;
        let sh = &mut self.dec[n];
        match reg {
            0x00 => sh.base = (sh.base & !0xFFFF_FFFF) | (v & 0xF000_0000) as u64,
            0x04 => sh.base = (sh.base & 0xFFFF_FFFF) | (v as u64) << 32,
            0x08 => sh.size = (sh.size & !0xFFFF_FFFF) | (v & 0xF000_0000) as u64,
            0x0C => sh.size = (sh.size & 0xFFFF_FFFF) | (v as u64) << 32,
            0x14 => sh.skip = (sh.skip & !0xFFFF_FFFF) | v as u64,
            0x18 => sh.skip = (sh.skip & 0xFFFF_FFFF) | (v as u64) << 32,
            0x10 => {
                if v & C_COMMIT != 0 && sh.ctrl & C_COMMIT == 0 {
                    sh.commit_wr_at = Some(now);
                    sh.judged = false;
                    sh.locked_snapshot = None;
                }
                let keep = sh.ctrl & (C_COMMITTED | C_ERR);
                sh.ctrl = (v & !(C_COMMITTED | C_ERR)) | keep;
            }
            _ => {}
        }
    }

    fn access(&mut self, hpa: u64, write: bool, dpa: Option<u64>, via_hdm: bool, miss: Option<(bool, bool, bool)>) {
        let enable = self.global & 2 != 0;
        self.r.chk(Rule::HdmEnableSelects, via_hdm == enable, || format!("access decoded {} with HDM Decoder Enable = {}", if via_hdm { "with the HDM decoders" } else { "with the DVSEC ranges" }, enable as u8));
        if !via_hdm {
            return;
        }
        // expected decode from the shadow
        let mut expect: Option<u64> = None;
        let mut zero_hit = false;
        for n in 0..self.n_dec.min(self.dec.len()) {
            let d = &self.dec[n];
            if d.ctrl & C_COMMITTED == 0 {
                continue;
            }
            if d.size == 0 {
                if hpa == d.base {
                    zero_hit = true;
                }
                continue;
            }
            if hpa >= d.base && hpa < d.base + d.size {
                let iw = (d.ctrl >> C_IW_SHIFT) & 0xF;
                let isp = ((d.ctrl >> C_ISP_SHIFT) & 0xF) as u64;
                expect = hpa_to_dpa(hpa, d.base, d.ctrl & C_IG, ways_of(iw).unwrap_or(1), isp, d.skip);
                break;
            }
        }
        if dpa.is_some() && expect.is_none() && zero_hit {
            self.r.fail(Rule::ZeroSizeDecoder, || format!("HPA {hpa:#x} decoded by a committed decoder of size 0"));
            return;
        }
        // the DPA skip register is not shadowed: compare modulo the skip when the device reports one
        if let (Some(g), Some(e)) = (dpa, expect) {
            self.r.chk(Rule::HpaToDpa, g == e, || format!("HPA {hpa:#x}: the device used DPA {g:#x}, the decoder gives {e:#x}"));
        } else if dpa.is_some() != expect.is_some() {
            self.r.fail(Rule::HpaToDpa, || format!("HPA {hpa:#x}: the device {} but the decoders {}", if dpa.is_some() { "decoded it" } else { "did not decode it" }, if expect.is_some() { "map it" } else { "do not map it" }));
        }
        if dpa.is_none() {
            let poison_en = self.global & 1 != 0;
            if let Some((ones, poison, ndr)) = miss {
                if write {
                    self.r.chk(Rule::DecodeErrorWrite, ndr, || "a write to an undecoded address got no No Data Response".into());
                } else {
                    let ok = if poison_en { poison } else { ones && !poison };
                    self.r.chk(Rule::DecodeErrorRead, ok, || format!("read of undecoded {hpa:#x}: all ones {ones}, poison {poison}, Poison On Decode Error Enable {}", poison_en as u8));
                }
            }
        }
    }
}

impl Default for HdmChecker {
    fn default() -> Self {
        Self::new()
    }
}
