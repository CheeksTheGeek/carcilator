// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host software: a driver written the way system software follows JESD223 clause 7 (controller enable, UIC link startup, list setup,
//! building UTP transfer requests and task management requests, interrupt aggregation) and issuing the UPIUs of JESD220 through it.
//! [`DrvFault`] breaks exactly one rule of the host side of the catalogue.

use crate::chk::Rail;
use crate::desc::BLOCK;
use crate::hci::{hcsb, isb, ocs, reg, uic, NUTRS};
use crate::scsi::{self, op};
use crate::upiu::{self, qf, qop, tc, Upiu};
use periph::Ps;

/// What the driver sees of the system: the register file, host memory, time, the interrupt line and the reset / supply pins.
pub trait HostEnv {
    fn now(&self) -> Ps;
    fn r32(&mut self, off: u32) -> u32;
    fn w32(&mut self, off: u32, v: u32);
    fn mw(&mut self, addr: u64, data: &[u8]);
    fn mr(&mut self, addr: u64, len: usize) -> Vec<u8>;
    fn mw32(&mut self, addr: u64, v: u32) {
        self.mw(addr, &v.to_le_bytes());
    }
    fn mr32(&mut self, addr: u64) -> u32 {
        let b = self.mr(addr, 4);
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
    fn wait(&mut self, ps: Ps);
    fn irq(&mut self) -> bool;
    fn rst_n(&mut self, level: bool);
    /// Start a supply ramp: it crosses 300 mV now and reaches its minimum operating value `ramp_ps` later.
    fn rail(&mut self, rail: Rail, ramp_ps: Ps);
    /// The following UPIUs / resets are sent on purpose to see how the device answers (see `LinkChk::negative`).
    fn negative(&mut self, on: bool);
    /// Test hooks of the host controller (see `Hci::hold_data_out`).
    fn inject(&mut self, _i: Inject) {}
    /// Mark a deliberate misbehaviour of the host controller itself (HCI faults) - no effect on the driver.
    fn note(&mut self, _s: &str) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inject {
    HoldDataOut(bool),
    DataOutMismatch,
}

/// Defects of the host software. Each one breaks exactly one rule of the catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DrvFault {
    #[default]
    None,
    /// U1: a NOP slot carries a UPIU with the reserved transaction code 07h
    BadTxnCode,
    /// U2: HD set in a NOP OUT
    HdSet,
    /// U4: Total EHS Length 1 in a QUERY REQUEST UPIU
    EhsOnQuery,
    /// U5: a reserved byte of a COMMAND UPIU set
    ReservedSet,
    /// U6: a second request with the Task Tag of an outstanding one
    TagReuse,
    /// U11: Command Set Type 2h
    BadCmdSetType,
    /// C1: Flags.R and Flags.W of a READ
    RwBoth,
    /// C2: Data Segment Length 4 in a COMMAND UPIU
    CmdDsl,
    /// C3: Expected Data Transfer Length 8 bytes short
    EdtlWrong,
    /// C4: a READ without Flags.R
    NoReadFlag,
    /// C5: task attribute ACA
    AttrAca,
    /// Q1: Query Function 02h
    BadQueryFunc,
    /// Q2: Standard Read Request with Set Flag
    QueryOpMismatch,
    /// Q5: a second query rung before the first answered
    ConcurrentQuery,
    /// P3: a READ to a logical unit in UFS-Sleep
    CmdInSleep,
    /// M1: Task Management Function 10h
    TmBadFunction,
    /// M2: Input Parameter 1 differs from the LUN
    TmParamMismatch,
    /// T3: RST_n low for 500 ns
    RstShort,
    /// T4: two RST_n pulses with 500 ns high between them
    RstClose,
    /// T5: VCC ramp of 36 ms
    VccSlow,
    /// T6: VCCQ2 ramp of 26 ms
    Vccq2Slow,
    /// T7: VCCQ ramp of 21 ms
    VccqSlow,
    /// H1: IE written before HCE read 1
    WriteBeforeHce,
    /// H2: UICCMD written while UCRDY is 0
    UicWhileBusy,
    /// H3: UTRLRSR set before UTRLRDY
    RunStopEarly,
    /// H4: UTRLDBR rung while UTRLRSR is 0
    DoorbellStopped,
    /// H5: UTRLBA with bit 9 set
    ListBaseMisaligned,
    /// H6: UCDBA with bit 6 set
    UcdbaMisaligned,
    /// H7: UTRD command type 0h
    CtZero,
    /// H8: UTRD OCS 0h at the doorbell
    OcsNotInit,
    /// H9: DD 10b with an empty PRDT
    DirectionMismatch,
    /// H10: PRDT byte count not a multiple of 4
    PrdtOdd,
    /// H11: Response UPIU offset of an odd number of Dwords
    RuoOdd,
    /// H12: UTRIACR parameters written with a request outstanding
    IaWhileBusy,
    /// H14: AHIT written with the reserved timer scale 110b
    Ah8Reserved,
    /// H15: a submission queue is enabled before its completion queue
    McqEnableOrder,
    /// H16: a submission queue tail pointer that is not a multiple of an entry
    McqTailMisaligned,
    /// H17: Config.QT written with a request outstanding
    McqQtBusy,
    /// H13: the doorbell of a busy slot rung again
    DoorbellBusySlot,
}

impl DrvFault {
    pub const ALL: &'static [DrvFault] = &[
        DrvFault::BadTxnCode,
        DrvFault::HdSet,
        DrvFault::EhsOnQuery,
        DrvFault::ReservedSet,
        DrvFault::TagReuse,
        DrvFault::BadCmdSetType,
        DrvFault::RwBoth,
        DrvFault::CmdDsl,
        DrvFault::EdtlWrong,
        DrvFault::NoReadFlag,
        DrvFault::AttrAca,
        DrvFault::BadQueryFunc,
        DrvFault::QueryOpMismatch,
        DrvFault::ConcurrentQuery,
        DrvFault::CmdInSleep,
        DrvFault::TmBadFunction,
        DrvFault::TmParamMismatch,
        DrvFault::RstShort,
        DrvFault::RstClose,
        DrvFault::VccSlow,
        DrvFault::Vccq2Slow,
        DrvFault::VccqSlow,
        DrvFault::WriteBeforeHce,
        DrvFault::UicWhileBusy,
        DrvFault::RunStopEarly,
        DrvFault::DoorbellStopped,
        DrvFault::ListBaseMisaligned,
        DrvFault::UcdbaMisaligned,
        DrvFault::CtZero,
        DrvFault::OcsNotInit,
        DrvFault::DirectionMismatch,
        DrvFault::PrdtOdd,
        DrvFault::RuoOdd,
        DrvFault::IaWhileBusy,
        DrvFault::Ah8Reserved,
        DrvFault::McqEnableOrder,
        DrvFault::McqTailMisaligned,
        DrvFault::McqQtBusy,
        DrvFault::DoorbellBusySlot,
    ];
}

/// Writes collected while a descriptor is built (the memory is behind the environment).
#[derive(Default)]
struct MemBuf(Vec<(u64, Vec<u8>)>);

impl MemBuf {
    fn write(&mut self, a: u64, d: &[u8]) {
        self.0.push((a, d.to_vec()));
    }
    fn w32(&mut self, a: u64, v: u32) {
        self.0.push((a, v.to_le_bytes().to_vec()));
    }
}

/// Multi-circular queue memory: submission queue y at SQ_BASE + 0x1000 y, completion queue y at CQ_BASE + 0x1000 y, 8 entries each.
pub const SQ_BASE: u64 = HI + 0x30_0000;
pub const CQ_BASE: u64 = HI + 0x31_0000;
pub const MQ_SIZE: u32 = 63;

/// Every host memory structure lives above 4 GiB so that the upper address registers (UTRLBAU, UTMRLBAU, the UCDBA / PRDT / queue upper words, UFSHCI
/// 5.4.2, 6.1, 6.4, 5.9.4) are exercised: a zero upper word would hide a wrong shift or a dropped half.
pub const HI: u64 = 0x5_0000_0000;
pub const UTRL: u64 = HI + 0x1_0000;
pub const UTMRL: u64 = HI + 0x1_1000;
pub const UCD: u64 = HI + 0x2_0000;
pub const UCD_SZ: u64 = 0x1000;
pub const DBUF: u64 = HI + 0x100_0000;
pub const DBUF_SZ: u64 = 0x4_0000;
pub const RUO: u32 = 0x80;
pub const RUL: u32 = 0x80;
pub const PRDTO: u32 = 0x100;

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub nops: u64,
    pub queries: u64,
    pub commands: u64,
    pub reads: u64,
    pub writes: u64,
    pub tms: u64,
    pub resets: u64,
    pub irqs: u64,
    pub ia_irqs: u64,
    pub sg_entries: u64,
    pub uic: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CmdResult {
    pub ocs: u8,
    pub resp: Option<Upiu>,
    pub data: Vec<u8>,
}

impl CmdResult {
    pub fn status(&self) -> Option<u8> {
        self.resp.as_ref().filter(|r| r.code() == tc::RESPONSE).map(|r| r.status())
    }
    pub fn sense_key(&self) -> Option<u8> {
        self.resp.as_ref().and_then(|r| r.sense().and_then(|(_, s)| s.get(2).map(|k| k & 0xf)))
    }
    pub fn good(&self) -> bool {
        self.ocs == ocs::SUCCESS && self.status() == Some(upiu::ST_GOOD)
    }
}

pub struct Drv<E: HostEnv> {
    pub e: E,
    pub fault: DrvFault,
    pub st: Stats,
    rng: u64,
    pub irq_mode: bool,
    pub tag: u8,
    pub scatter: bool,
    pub ia: bool,
    pub block_lat: Ps,
    /// build Regular Commands (UTRD.I = 0) so that completions count towards interrupt aggregation
    pub regular: bool,
    pub regular_nop: bool,
    /// Command Set Type to put into the next COMMAND UPIUs (a deliberately invalid value, see `LinkChk::negative`)
    pub cst: u8,
    /// 1 ms supply ramps (the Carcilator runs; the ramp rules use the specification times)
    pub fast_power: bool,
    /// EHS to put into the next COMMAND UPIU (an Advanced RPMB request, JESD220 12.4.5)
    pub ehs: Option<Vec<u8>>,
    /// multi-circular queue mode: the tail written per submission queue, the head read per completion queue, the next command slot, the CQ of each SQ
    pub mq_tail: [u32; 2],
    pub mq_head: [u32; 2],
    pub mq_slot: u32,
    pub mq_cq: [usize; 2],
}

impl<E: HostEnv> Drv<E> {
    pub fn new(e: E, seed: u64) -> Drv<E> {
        Drv { e, fault: DrvFault::None, st: Stats::default(), rng: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1, irq_mode: false, tag: 0, scatter: true, ia: false, block_lat: 0, regular: false, regular_nop: false, cst: 0, fast_power: false, ehs: None, mq_tail: [0; 2], mq_head: [0; 2], mq_slot: 0, mq_cq: [0, 1] }
    }

    pub fn rnd(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    pub fn r(&mut self, off: u32) -> u32 {
        self.e.r32(off)
    }
    pub fn w(&mut self, off: u32, v: u32) {
        self.e.w32(off, v)
    }

    fn poll_until(&mut self, off: u32, mask: u32, want: u32, limit: Ps, step: Ps) -> bool {
        let t0 = self.e.now();
        loop {
            if self.r(off) & mask == want {
                return true;
            }
            if self.e.now() - t0 > limit {
                return false;
            }
            self.e.wait(step);
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- power and reset
    /// Power-up: the three rails ramp within their limits (6.3 Table 6.5), then RST_n is released (7.1.2).
    pub fn power_up(&mut self) {
        let ms = 1_000_000_000;
        let base = if self.fast_power { ms } else { 10 * ms };
        let vcc = if self.fault == DrvFault::VccSlow { 36 * ms } else { base };
        let vccq2 = if self.fault == DrvFault::Vccq2Slow { 26 * ms } else { base };
        let vccq = if self.fault == DrvFault::VccqSlow { 21 * ms } else { base };
        self.e.rail(Rail::Vcc, vcc);
        self.e.rail(Rail::Vccq2, vccq2);
        self.e.rail(Rail::Vccq, vccq);
        self.e.wait(if self.fast_power { 2 * ms } else { 40 * ms });
    }

    /// Hardware reset: RST_n low for `low_ps`, then high (7.1.2, Table 7.1).
    pub fn hw_reset(&mut self, low_ps: Ps) {
        self.st.resets += 1;
        let low_ps = if self.fault == DrvFault::RstShort && low_ps >= 1_000_000 { 500_000 } else { low_ps };
        self.e.rst_n(false);
        self.e.wait(low_ps);
        self.e.rst_n(true);
        if self.fault == DrvFault::RstClose && low_ps >= 1_000_000 {
            self.e.wait(500_000);
            self.e.rst_n(false);
            self.e.wait(low_ps);
            self.e.rst_n(true);
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- controller bring-up (7.1.1)
    pub fn init_hc(&mut self) -> Result<(), String> {
        self.w(reg::HCE, 1);
        if self.fault == DrvFault::WriteBeforeHce {
            self.w(reg::IE, 0);
        }
        if !self.poll_until(reg::HCE, 1, 1, 2_000_000_000, 200_000) {
            return Err("HCE did not come up".into());
        }
        self.w(reg::IE, isb::UCCS | isb::UTRCS | isb::UTMRCS | isb::UTPES | isb::UE);
        Ok(())
    }

    pub fn uic_cmd(&mut self, cmd: u8, a1: u32, a2: u32, a3: u32) -> Result<(u32, u32), String> {
        self.st.uic += 1;
        if !self.poll_until(reg::HCS, hcsb::UCRDY, hcsb::UCRDY, 10_000_000, 500_000) {
            return Err("UIC not ready".into());
        }
        self.w(reg::UCMDARG1, a1);
        self.w(reg::UCMDARG2, a2);
        self.w(reg::UCMDARG3, a3);
        self.w(reg::UICCMD, u32::from(cmd));
        if self.fault == DrvFault::UicWhileBusy {
            self.w(reg::UICCMD, u32::from(cmd));
        }
        if !self.poll_until(reg::IS, isb::UCCS, isb::UCCS, 1_000_000_000, 1_000_000) {
            return Err(format!("UIC command {cmd:02x} did not complete"));
        }
        self.w(reg::IS, isb::UCCS);
        Ok((self.r(reg::UCMDARG2), self.r(reg::UCMDARG3)))
    }

    pub fn link_startup(&mut self) -> Result<(), String> {
        let (a2, _) = self.uic_cmd(uic::DME_LINKSTARTUP, 0, 0, 0)?;
        if a2 & 0xff != 0 || self.r(reg::HCS) & hcsb::DP == 0 {
            return Err("link startup failed".into());
        }
        Ok(())
    }

    pub fn setup_lists(&mut self) {
        self.e.mw(UTRL, &[0u8; 1024]);
        self.e.mw(UTMRL, &[0u8; 640]);
        self.w(reg::UTMRLBA, UTMRL as u32);
        self.w(reg::UTMRLBAU, (UTMRL >> 32) as u32);
        let misalign = if self.fault == DrvFault::ListBaseMisaligned { 0x200 } else { 0 };
        self.w(reg::UTRLBA, UTRL as u32 | misalign);
        self.w(reg::UTRLBAU, (UTRL >> 32) as u32);
        self.w(reg::UTMRLRSR, 1);
        if self.fault == DrvFault::DoorbellStopped {
            self.w(reg::UTRLDBR, 1);
        }
        self.w(reg::UTRLRSR, 1);
    }

    /// Interrupt aggregation: enable with a counter threshold and a timeout (5.3.11).
    /// Auto-hibernate idle timer (5.2.7): AH8ITV `itv` x the scale `ts` (0 = 1 us .. 5 = 100 ms); `itv` 0 disables.
    pub fn set_ah8(&mut self, itv: u32, ts: u32) {
        let ts = if self.fault == DrvFault::Ah8Reserved { 6 } else { ts };
        self.w(reg::AHIT, ts << 10 | itv);
    }

    pub fn set_ia(&mut self, thr: u32, val: u32) {
        if self.fault == DrvFault::IaWhileBusy {
            if let Some(slot) = self.free_slot() {
                let tag = self.next_tag();
                self.build(slot, &Upiu::nop_out(tag), 0, 0, true);
                self.w(reg::UTRLDBR, 1 << slot);
                self.w(reg::UTRIACR, 1 << 31 | 1 << 24 | 1 << 16 | thr << 8 | val);
                let _ = self.finish(slot, 1_000_000_000);
                self.ia = true;
                return;
            }
        }
        self.w(reg::UTRIACR, 1 << 31 | 1 << 24 | 1 << 16 | thr << 8 | val);
        self.ia = true;
    }

    pub fn full_init(&mut self) -> Result<(), String> {
        self.init_hc()?;
        if self.fault == DrvFault::RunStopEarly {
            self.w(reg::UTRLRSR, 1);
        }
        self.link_startup()?;
        self.setup_lists();
        Ok(())
    }

    // ---------------------------------------------------------------------------------------------------------------- transfer requests (7.2.1)
    pub fn next_tag(&mut self) -> u8 {
        self.tag = (self.tag + 1) & 0x1f;
        self.tag
    }

    pub fn free_slot(&mut self) -> Option<u32> {
        let db = self.r(reg::UTRLDBR);
        (0..NUTRS).find(|s| db >> s & 1 == 0)
    }

    /// Build the UTRD and UCD of one request in `slot`: `cmd_upiu` is the request, `dd` the data direction, `buf_len` the data bytes (PRDT).
    pub fn build(&mut self, slot: u32, req: &Upiu, dd: u32, buf_len: u32, interrupt: bool) {
        let ucd = UCD + UCD_SZ * u64::from(slot);
        let fault = self.fault;
        let mut prdt: Vec<(u64, u32)> = Vec::new();
        if dd != 0 {
            let base = DBUF + DBUF_SZ * u64::from(slot);
            let mut left = buf_len;
            let mut off = 0u64;
            while left > 0 {
                let chunk = if self.scatter { (4096 * (1 + (self.rnd() % 3) as u32)).min(left) } else { left };
                // a scattered buffer: chunks are placed at a stride so that they are not contiguous
                prdt.push((base + off * if self.scatter { 2 } else { 1 }, chunk.div_ceil(4) * 4));
                off += u64::from(chunk);
                left -= chunk;
            }
            self.st.sg_entries += prdt.len() as u64;
        }
        let mut m = MemBuf::default();
        m.write(ucd, &vec![0u8; UCD_SZ as usize]);
        m.write(ucd, &req.to_bytes());
        for (i, (a, l)) in prdt.iter().enumerate() {
            let b = ucd + u64::from(PRDTO) * 4 + 16 * i as u64;
            m.w32(b, *a as u32);
            m.w32(b + 4, (*a >> 32) as u32);
            m.w32(b + 8, 0);
            m.w32(b + 12, if fault == DrvFault::PrdtOdd && i == 0 { l - 2 } else { l - 1 });
        }
        let d = UTRL + 32 * u64::from(slot);
        let ct = if fault == DrvFault::CtZero { 0 } else { 1 };
        let dd = if fault == DrvFault::DirectionMismatch && dd == 0 { 2 } else { dd };
        m.w32(d, ct << 28 | dd << 25 | u32::from(interrupt) << 24);
        m.w32(d + 4, 0);
        m.w32(d + 8, if fault == DrvFault::OcsNotInit { 0 } else { u32::from(ocs::INVALID) });
        m.w32(d + 12, 0);
        m.w32(d + 16, (ucd as u32) | if fault == DrvFault::UcdbaMisaligned { 0x40 } else { 0 });
        m.w32(d + 20, (ucd >> 32) as u32);
        let ruo = if fault == DrvFault::RuoOdd { RUO + 1 } else { RUO };
        m.w32(d + 24, ruo << 16 | RUL);
        m.w32(d + 28, PRDTO << 16 | prdt.len() as u32);
        for (a, b) in m.0 {
            self.e.mw(a, &b);
        }
    }

    fn data_buf(&mut self, slot: u32, len: u32) -> Vec<(u64, u32)> {
        let ucd = UCD + UCD_SZ * u64::from(slot);
        let n = self.e.mr32(UTRL + 32 * u64::from(slot) + 28) & 0xffff;
        let _ = len;
        (0..n)
            .map(|i| {
                let b = ucd + u64::from(PRDTO) * 4 + 16 * u64::from(i);
                (u64::from(self.e.mr32(b + 4)) << 32 | u64::from(self.e.mr32(b)), self.e.mr32(b + 12) + 1)
            })
            .collect()
    }

    pub fn fill(&mut self, slot: u32, data: &[u8]) {
        let prdt = self.data_buf(slot, data.len() as u32);
        let mut o = 0usize;
        for (a, l) in prdt {
            let n = (l as usize).min(data.len() - o);
            self.e.mw(a, &data[o..o + n]);
            o += n;
        }
    }

    pub fn gather(&mut self, slot: u32, len: usize) -> Vec<u8> {
        let prdt = self.data_buf(slot, len as u32);
        let mut v = Vec::new();
        for (a, l) in prdt {
            let n = (l as usize).min(len - v.len());
            v.extend(self.e.mr(a, n));
        }
        v
    }

    /// Ring the doorbell of `slot` and wait until it completes; returns the OCS and the stored Response UPIU.
    fn submit(&mut self, slot: u32, limit: Ps) -> Result<(u8, Option<Upiu>), String> {
        self.w(reg::UTRLDBR, 1 << slot);
        if self.fault == DrvFault::DoorbellBusySlot {
            self.w(reg::UTRLDBR, 1 << slot);
        }
        self.finish(slot, limit)
    }

    fn finish(&mut self, slot: u32, limit: Ps) -> Result<(u8, Option<Upiu>), String> {
        let t0 = self.e.now();
        loop {
            if self.irq_mode && !self.regular {
                if self.e.irq() {
                    self.st.irqs += 1;
                    let is = self.r(reg::IS);
                    if is & isb::UTRCS != 0 {
                        self.w(reg::IS, isb::UTRCS);
                        if self.ia {
                            self.w(reg::UTRIACR, 1 << 31 | 1 << 16);
                            self.st.ia_irqs += 1;
                        }
                    }
                    if is & isb::UTPES != 0 {
                        return Err("UTP error".into());
                    }
                }
            }
            let db = self.r(reg::UTRLDBR);
            if db >> slot & 1 == 0 {
                break;
            }
            if self.e.now() - t0 > limit {
                return Err(format!("request in slot {slot} did not complete"));
            }
            self.e.wait(1_000_000);
        }
        let cnr = self.r(reg::UTRLCNR);
        if cnr >> slot & 1 != 0 {
            self.w(reg::UTRLCNR, 1 << slot);
        }
        let d = UTRL + 32 * u64::from(slot);
        let ocs_v = (self.e.mr32(d + 8) & 0xff) as u8;
        let ucd = UCD + UCD_SZ * u64::from(slot);
        let hdr = self.e.mr(ucd + u64::from(RUO) * 4, upiu::HDR);
        let resp = Upiu::parse(&hdr).and_then(|h| {
            let total = upiu::HDR + h.ehs_len as usize * 32 + upiu::pad4(h.dsl as usize);
            Upiu::parse(&self.e.mr(ucd + u64::from(RUO) * 4, total.min(RUL as usize * 4)))
        });
        Ok((ocs_v, resp.filter(|r| r.b0 != 0 || r.tag != 0 || r.code() != 0 || ocs_v != ocs::SUCCESS)))
    }

    /// A UPIU with a Transaction Type the device must reject (10.7.10), sent on purpose.
    pub fn bad_upiu(&mut self, b0: u8) -> Result<CmdResult, String> {
        let slot = self.free_slot().ok_or("no free slot")?;
        let tag = self.next_tag();
        let mut u = Upiu::nop_out(tag);
        u.b0 = b0;
        self.build(slot, &u, 0, 0, true);
        let (o, r) = self.submit(slot, 1_000_000_000)?;
        Ok(CmdResult { ocs: o, resp: r, data: Vec::new() })
    }

    pub fn nop(&mut self) -> Result<CmdResult, String> {
        self.st.nops += 1;
        let slot = self.free_slot().ok_or("no free slot")?;
        let tag = self.next_tag();
        let mut u = Upiu::nop_out(tag);
        match self.fault {
            DrvFault::BadTxnCode => u.b0 = 0x07,
            DrvFault::HdSet => u.b0 |= 0x80,
            _ => {}
        }
        self.build(slot, &u, 0, 0, !self.regular_nop);
        if self.regular_nop {
            self.regular_nop = false;
        }
        let (o, r) = self.submit(slot, 1_000_000_000)?;
        Ok(CmdResult { ocs: o, resp: r, data: Vec::new() })
    }

    pub fn query_upiu(&mut self, u: Upiu) -> Result<CmdResult, String> {
        self.st.queries += 1;
        let slot = self.free_slot().ok_or("no free slot")?;
        let mut u = u;
        u.tag = self.next_tag();
        match self.fault {
            DrvFault::EhsOnQuery => {
                u.ehs_len = 1;
                u.ehs = vec![0; 32];
            }
            DrvFault::BadQueryFunc => u.b5 = 0x02,
            DrvFault::QueryOpMismatch if u.q_op() == qop::SET_FLAG && u.q_func() == qf::WRITE => u.b5 = qf::READ,
            _ => {}
        }
        if self.fault == DrvFault::ConcurrentQuery && u.q_op() == qop::READ_ATTR {
            self.fault = DrvFault::None;
            let s2 = self.free_slot_after(&[slot]).ok_or("no free slot")?;
            let mut u2 = u.clone();
            u2.tag = self.next_tag();
            self.build(slot, &u, 0, 0, true);
            self.build(s2, &u2, 0, 0, true);
            self.w(reg::UTRLDBR, 1 << slot | 1 << s2);
            let (o, r) = self.finish(slot, 1_000_000_000)?;
            self.finish(s2, 1_000_000_000)?;
            self.fault = DrvFault::ConcurrentQuery;
            return Ok(CmdResult { ocs: o, resp: r, data: Vec::new() });
        }
        self.build(slot, &u, 0, 0, true);
        let (o, r) = self.submit(slot, 1_000_000_000)?;
        Ok(CmdResult { ocs: o, resp: r, data: Vec::new() })
    }

    pub fn q_read_flag(&mut self, idn: u8) -> Result<Option<(u8, bool)>, String> {
        let r = self.query_upiu(Upiu::query_req(0, qf::READ, qop::READ_FLAG, idn, 0, 0))?;
        Ok(r.resp.map(|x| (x.q_resp(), x.tsf[11] & 1 != 0)))
    }
    pub fn q_flag_op(&mut self, op_: u8, idn: u8) -> Result<u8, String> {
        let r = self.query_upiu(Upiu::query_req(0, qf::WRITE, op_, idn, 0, 0))?;
        Ok(r.resp.map_or(0xee, |x| x.q_resp()))
    }
    pub fn q_read_attr(&mut self, idn: u8) -> Result<(u8, u64), String> {
        let r = self.query_upiu(Upiu::query_req(0, qf::READ, qop::READ_ATTR, idn, 0, 0))?;
        Ok(r.resp.map_or((0xee, 0), |x| (x.q_resp(), x.q_value())))
    }
    pub fn q_write_attr(&mut self, idn: u8, v: u64) -> Result<u8, String> {
        let mut u = Upiu::query_req(0, qf::WRITE, qop::WRITE_ATTR, idn, 0, 0);
        u.set_q_value(v);
        let r = self.query_upiu(u)?;
        Ok(r.resp.map_or(0xee, |x| x.q_resp()))
    }
    pub fn q_read_desc(&mut self, idn: u8, idx: u8, len: u16) -> Result<(u8, Vec<u8>), String> {
        let mut u = Upiu::query_req(0, qf::READ, qop::READ_DESC, idn, idx, 0);
        u.set_q_length(len);
        let r = self.query_upiu(u)?;
        Ok(r.resp.map_or((0xee, vec![]), |x| (x.q_resp(), x.data.clone())))
    }

    /// A SCSI command: `data_out` for a write; `alloc` = the data bytes expected from the device for a read.
    pub fn scsi(&mut self, lun: u8, cdb: &[u8], data_out: Option<&[u8]>, data_in_len: u32) -> Result<CmdResult, String> {
        self.st.commands += 1;
        let slot = self.free_slot().ok_or("no free slot")?;
        let tag = self.next_tag();
        let (r, w, len) = match data_out {
            Some(d) => (false, true, d.len() as u32),
            None => (data_in_len > 0, false, data_in_len),
        };
        let mut u = Upiu::command(tag, lun, r, w, len, cdb);
        let is_rw = scsi::is_read(cdb[0]) || scsi::is_write(cdb[0]);
        match self.fault {
            DrvFault::ReservedSet => u.b5 = 1,
            DrvFault::BadCmdSetType => u.b4 |= 2,
            DrvFault::RwBoth if scsi::is_read(cdb[0]) => u.flags |= 0x20,
            DrvFault::CmdDsl => {
                u.dsl = 4;
                u.data = vec![0; 4];
            }
            DrvFault::EdtlWrong if is_rw && len > 0 => u.tsf[0..4].copy_from_slice(&(len + BLOCK).to_be_bytes()),
            DrvFault::NoReadFlag if scsi::is_read(cdb[0]) => u.flags &= !0x40,
            DrvFault::AttrAca => u.flags |= 3,
            _ => {}
        }
        u.b4 |= self.cst;
        if let Some(e) = self.ehs.take() {
            u.ehs_len = (e.len() / 32) as u8;
            u.ehs = e;
        }
        if self.fault == DrvFault::TagReuse && cdb[0] == scsi::op::INQUIRY {
            self.fault = DrvFault::None;
            let s2 = self.free_slot_after(&[slot]).ok_or("no free slot")?;
            self.build(slot, &u, 2, len, true);
            self.build(s2, &u, 2, len, true);
            self.w(reg::UTRLDBR, 1 << slot | 1 << s2);
            let (o, resp) = self.finish(slot, 2_000_000_000)?;
            self.finish(s2, 2_000_000_000)?;
            self.fault = DrvFault::TagReuse;
            return Ok(CmdResult { ocs: o, resp, data: Vec::new() });
        }
        let dd = if w { 1 } else if r { 2 } else { 0 };
        self.build(slot, &u, dd, len, !self.regular);
        if let Some(d) = data_out {
            self.fill(slot, d);
            self.st.writes += 1;
        } else if r {
            self.st.reads += 1;
        }
        let (o, resp) = self.submit(slot, 2_000_000_000)?;
        let data = if r && o == ocs::SUCCESS { self.gather(slot, len as usize) } else { Vec::new() };
        let res = CmdResult { ocs: o, resp, data };
        // the data actually delivered is `len - residual`
        let n = res.resp.as_ref().filter(|x| x.flag_u()).map_or(len, |x| len.saturating_sub(x.residual()));
        Ok(CmdResult { data: res.data[..(n as usize).min(res.data.len())].to_vec(), ..res })
    }

    /// Start a write without waiting: returns (slot, tag).
    pub fn write_start(&mut self, lun: u8, lba: u32, data: &[u8]) -> Result<(u32, u8), String> {
        self.st.commands += 1;
        self.st.writes += 1;
        let slot = self.free_slot().ok_or("no free slot")?;
        let tag = self.next_tag();
        let u = Upiu::command(tag, lun, false, true, data.len() as u32, &scsi::write10(lba, (data.len() as u32 / BLOCK) as u16));
        self.build(slot, &u, 1, data.len() as u32, true);
        self.fill(slot, data);
        self.w(reg::UTRLDBR, 1 << slot);
        Ok((slot, tag))
    }

    /// Several reads rung with one doorbell write (7.2.1 step 13): returns the slots in order.
    pub fn read_batch(&mut self, lun: u8, lbas: &[u32], n: u16) -> Result<Vec<CmdResult>, String> {
        let mut slots = Vec::new();
        for &lba in lbas {
            self.st.commands += 1;
            self.st.reads += 1;
            let slot = self.free_slot_after(&slots).ok_or("no free slot")?;
            let tag = self.next_tag();
            let u = Upiu::command(tag, lun, true, false, u32::from(n) * BLOCK, &scsi::read10(lba, n));
            self.build(slot, &u, 2, u32::from(n) * BLOCK, !self.regular);
            slots.push(slot);
        }
        let mask = slots.iter().fold(0u32, |m, s| m | 1 << s);
        self.w(reg::UTRLDBR, mask);
        let mut out = Vec::new();
        for &s in &slots {
            let (o, resp) = self.finish(s, 2_000_000_000)?;
            let data = if o == ocs::SUCCESS { self.gather(s, u32::from(n) as usize * BLOCK as usize) } else { Vec::new() };
            out.push(CmdResult { ocs: o, resp, data });
        }
        Ok(out)
    }

    fn free_slot_after(&mut self, used: &[u32]) -> Option<u32> {
        let db = self.r(reg::UTRLDBR);
        (0..NUTRS).find(|s| db >> s & 1 == 0 && !used.contains(s))
    }

    pub fn read_blocks(&mut self, lun: u8, lba: u32, n: u16) -> Result<CmdResult, String> {
        self.scsi(lun, &scsi::read10(lba, n), None, u32::from(n) * BLOCK)
    }
    pub fn write_blocks(&mut self, lun: u8, lba: u32, data: &[u8]) -> Result<CmdResult, String> {
        self.scsi(lun, &scsi::write10(lba, (data.len() as u32 / BLOCK) as u16), Some(data), 0)
    }
    /// SECURITY PROTOCOL OUT to the RPMB well known logical unit: one request message of `frames` data frames.
    pub fn rpmb_out(&mut self, frames: &[crate::rpmb::Frame]) -> Result<CmdResult, String> {
        let data: Vec<u8> = frames.iter().flat_map(|f| f.iter().copied()).collect();
        self.scsi(crate::dev::WLUN_RPMB, &scsi::security(scsi::op::SECURITY_OUT, data.len() as u32), Some(&data), 0)
    }

    /// SECURITY PROTOCOL IN: the response message of `n` frames.
    pub fn rpmb_in(&mut self, n: usize) -> Result<Vec<crate::rpmb::Frame>, String> {
        let r = self.scsi(crate::dev::WLUN_RPMB, &scsi::security(scsi::op::SECURITY_IN, (n * crate::rpmb::FRAME) as u32), None, (n * crate::rpmb::FRAME) as u32)?;
        if !r.good() {
            return Err(format!("SECURITY PROTOCOL IN failed: status {:?}", r.status()));
        }
        Ok(r.data.chunks_exact(crate::rpmb::FRAME).map(|c| { let mut f = crate::rpmb::frame(); f.copy_from_slice(c); f }).collect())
    }

    /// A whole RPMB exchange: the request message, a result read request for the requests that need one, then the response message.
    pub fn rpmb_call(&mut self, req: &[crate::rpmb::Frame], resp_frames: usize) -> Result<Vec<crate::rpmb::Frame>, String> {
        let r = self.rpmb_out(req)?;
        if !r.good() {
            return Err(format!("SECURITY PROTOCOL OUT failed: status {:?}", r.status()));
        }
        let typ = crate::rpmb::get16(&req[0], crate::rpmb::OFF_TYPE);
        if matches!(typ, crate::rpmb::req::KEY | crate::rpmb::req::WRITE | crate::rpmb::req::SWP_WRITE) {
            let mut f = crate::rpmb::frame();
            crate::rpmb::set16(&mut f, crate::rpmb::OFF_TYPE, crate::rpmb::req::RESULT);
            let r = self.rpmb_out(&[f])?;
            if !r.good() {
                return Err("result read request failed".into());
            }
        }
        self.rpmb_in(resp_frames)
    }

    /// One RPMB exchange of Normal mode as a message: a single frame (a write of several blocks is not used here), signed with `key` when the request
    /// is an authenticated write type. The response frames are returned as a message.
    pub fn rpmb_normal(&mut self, key: &[u8; 32], m: &crate::rpmb::Msg) -> Result<crate::rpmb::Msg, String> {
        use crate::rpmb::{self, req};
        let mut f = rpmb::frame();
        rpmb::set16(&mut f, rpmb::OFF_TYPE, m.typ);
        f[rpmb::OFF_NONCE..rpmb::OFF_NONCE + 16].copy_from_slice(&m.nonce);
        rpmb::set32(&mut f, rpmb::OFF_COUNTER, m.counter);
        rpmb::set16(&mut f, rpmb::OFF_ADDR, m.addr);
        rpmb::set16(&mut f, rpmb::OFF_COUNT, m.count);
        let n = m.data.len().min(256);
        f[rpmb::OFF_DATA..rpmb::OFF_DATA + n].copy_from_slice(&m.data[..n]);
        if m.typ == req::KEY {
            f[rpmb::OFF_MAC..rpmb::OFF_MAC + 32].copy_from_slice(&m.mac);
        } else if matches!(m.typ, req::WRITE | req::SWP_WRITE | req::PURGE) {
            let mut mc = rpmb::mac(key, &[f]);
            if m.mac[0] != 0 {
                mc[5] ^= 0x10;
            }
            f[rpmb::OFF_MAC..rpmb::OFF_MAC + 32].copy_from_slice(&mc);
        }
        let want = if m.typ == req::READ { usize::from(m.count.max(1)) } else { 1 };
        let rsp = self.rpmb_call(&[f], want)?;
        let l = &rsp[rsp.len() - 1];
        Ok(rpmb::Msg {
            typ: rpmb::get16(&rsp[0], rpmb::OFF_TYPE),
            nonce: rsp[0][rpmb::OFF_NONCE..rpmb::OFF_NONCE + 16].try_into().unwrap(),
            counter: rpmb::get32(&rsp[0], rpmb::OFF_COUNTER),
            addr: rpmb::get16(&rsp[0], rpmb::OFF_ADDR),
            count: rpmb::get16(&rsp[0], rpmb::OFF_COUNT),
            result: rpmb::get16(&rsp[0], rpmb::OFF_RESULT),
            mac: l[rpmb::OFF_MAC..rpmb::OFF_MAC + 32].try_into().unwrap(),
            data: rsp.iter().flat_map(|x| x[rpmb::OFF_DATA..rpmb::OFF_DATA + 256].iter().copied()).collect(),
        })
    }

    /// One Advanced RPMB exchange (12.4.5, 12.4.7.4): the request in the EHS of a SECURITY PROTOCOL OUT / IN, data in the DATA OUT / DATA IN
    /// UPIUs, the response in the EHS of the RESPONSE UPIU. `key` signs the request types that carry a MAC (`m.mac[0] != 0` spoils it).
    pub fn rpmb_adv(&mut self, key: &[u8; 32], m: &crate::rpmb::Msg) -> Result<crate::rpmb::Msg, String> {
        use crate::rpmb::{self, req};
        let mut q = m.clone();
        if matches!(q.typ, req::WRITE | req::SWP_WRITE | req::PURGE) {
            let spoil = q.mac[0] != 0;
            q.mac = rpmb::adv_mac(key, &q.data, &q.meta());
            if spoil {
                q.mac[5] ^= 0x10;
            }
        }
        let out = matches!(q.typ, req::KEY | req::WRITE | req::SWP_WRITE | req::PURGE);
        let blocks = if q.typ == req::READ { usize::from(q.count.max(1)) } else { 1 };
        let alloc = match q.typ {
            req::COUNTER => 0,
            req::READ => blocks * rpmb::ADV_BLOCK,
            _ => rpmb::ADV_BLOCK,
        };
        self.ehs = Some(rpmb::adv_ehs(&q));
        let r = if out {
            let n = q.data.len();
            self.scsi(crate::dev::WLUN_RPMB, &scsi::security(scsi::op::SECURITY_OUT, n as u32), if n > 0 { Some(&q.data) } else { None }, 0)?
        } else {
            self.scsi(crate::dev::WLUN_RPMB, &scsi::security(scsi::op::SECURITY_IN, alloc as u32), None, alloc as u32)?
        };
        if !r.good() {
            return Err(format!("Advanced RPMB command failed: status {:?}", r.status()));
        }
        let resp = r.resp.ok_or("no RESPONSE UPIU")?;
        rpmb::adv_from_ehs(&resp.ehs, r.data).ok_or_else(|| "the RESPONSE UPIU carries no Advanced RPMB EHS".to_string())
    }

    /// An RPMB message in the mode of the device.
    pub fn rpmb_msg(&mut self, adv: bool, key: &[u8; 32], m: &crate::rpmb::Msg) -> Result<crate::rpmb::Msg, String> {
        if adv { self.rpmb_adv(key, m) } else { self.rpmb_normal(key, m) }
    }

    // ---------------------------------------------------------------------------------------------------------------- multi-circular queues (JESD223 4.4.5)
    /// Switch to multi-circular queue mode and configure two queue pairs: MCQConfig (MaxActiveCommand `mac`, arbitration `arb`), the completion
    /// queues first, then the submission queues (priority `pl[y]`, completion queue `cqid[y]`).
    pub fn mcq_setup(&mut self, mac: u32, arb: u32, pl: [u32; 2], cqid: [usize; 2]) -> Result<(), String> {
        use crate::mcq::{q, MCQCFG, QCFG};
        self.w(reg::CONFIG, 1);
        want_reg(self.r(reg::CONFIG) & 1 == 1, "Config.QT did not stick")?;
        self.w(MCQCFG, mac << 8 | arb);
        for y in 0..2u32 {
            let (sq, cq) = (SQ_BASE + 0x1000 * u64::from(y), CQ_BASE + 0x1000 * u64::from(y));
            self.e.mw(sq, &[0u8; 256]);
            self.e.mw(cq, &[0u8; 256]);
            let b = QCFG + 0x40 * y;
            self.w(b + q::SQLBA, sq as u32);
            self.w(b + q::SQUBA, (sq >> 32) as u32);
            self.w(b + q::CQLBA, cq as u32);
            self.w(b + q::CQUBA, (cq >> 32) as u32);
        }
        self.mq_tail = [0; 2];
        self.mq_head = [0; 2];
        self.mq_cq = cqid;
        let en_cq = |d: &mut Self| {
            for y in 0..2u32 {
                d.w(QCFG + 0x40 * y + q::CQATTR, 1 << 31 | MQ_SIZE);
            }
        };
        let en_sq = |d: &mut Self| {
            for y in 0..2u32 {
                d.w(QCFG + 0x40 * y + q::SQATTR, 1 << 31 | pl[y as usize] << 28 | (cqid[y as usize] as u32) << 16 | MQ_SIZE);
            }
        };
        if self.fault == DrvFault::McqEnableOrder {
            en_sq(self);
            en_cq(self);
        } else {
            en_cq(self);
            en_sq(self);
        }
        Ok(())
    }

    /// Leave multi-circular queue mode: disable the queues, back to the legacy single doorbell mode.
    pub fn mcq_teardown(&mut self) -> Result<(), String> {
        use crate::mcq::{q, QCFG};
        for y in 0..2u32 {
            self.w(QCFG + 0x40 * y + q::SQATTR, 0);
        }
        for y in 0..2u32 {
            self.w(QCFG + 0x40 * y + q::CQATTR, 0);
        }
        self.w(reg::CONFIG, 0);
        want_reg(self.r(reg::CONFIG) & 1 == 0, "Config.QT did not clear")
    }

    /// Build a command in the next slot and put its UTRD into submission queue `sq` (the tail is written by [`Drv::mcq_ring`]); the slot.
    pub fn mcq_enqueue(&mut self, sq: usize, req: &Upiu, dd: u32, buf_len: u32, data_out: Option<&[u8]>) -> u32 {
        let slot = self.mq_slot % 8;
        self.mq_slot += 1;
        self.build(slot, req, dd, buf_len, true);
        if let Some(d) = data_out {
            self.fill(slot, d);
        }
        let utrd = self.e.mr(UTRL + 32 * u64::from(slot), 32);
        self.e.mw(SQ_BASE + 0x1000 * sq as u64 + u64::from(self.mq_tail[sq]), &utrd);
        self.mq_tail[sq] = (self.mq_tail[sq] + 32) % ((MQ_SIZE + 1) * 4);
        slot
    }

    /// Write the tail pointer of submission queue `sq` (rings the doorbell of the queue).
    pub fn mcq_ring(&mut self, sq: usize) {
        let off = crate::mcq::sqdao(sq) + 4;
        let v = if self.fault == DrvFault::McqTailMisaligned { self.mq_tail[sq] + 4 } else { self.mq_tail[sq] };
        self.w(off, v);
    }

    /// Wait for `n` completion queue entries of completion queue `cq` and release them (CQHP, CQIS).
    pub fn mcq_reap(&mut self, cq: usize, n: usize) -> Result<Vec<[u32; 8]>, String> {
        let mut out = Vec::new();
        let t0 = self.e.now();
        while out.len() < n {
            let tp = self.r(crate::mcq::cqdao(cq) + 4);
            if tp != self.mq_head[cq] {
                let b = CQ_BASE + 0x1000 * cq as u64 + u64::from(self.mq_head[cq]);
                let mut e = [0u32; 8];
                for (k, w) in e.iter_mut().enumerate() {
                    *w = self.e.mr32(b + 4 * k as u64);
                }
                out.push(e);
                self.mq_head[cq] = (self.mq_head[cq] + 32) % ((MQ_SIZE + 1) * 4);
                self.w(crate::mcq::cqdao(cq), self.mq_head[cq]);
                self.w(crate::mcq::cqisao(cq), 1);
            } else if self.e.now() - t0 > 2_000_000_000 {
                return Err(format!("completion queue {cq}: {} of {n} entries", out.len()));
            } else {
                self.e.wait(1_000_000);
            }
        }
        Ok(out)
    }

    /// The Response UPIU of the command in `slot` and its read data.
    pub fn mcq_result(&mut self, slot: u32, data_len: usize) -> (Option<Upiu>, Vec<u8>) {
        let ucd = UCD + UCD_SZ * u64::from(slot);
        let hdr = self.e.mr(ucd + u64::from(RUO) * 4, upiu::HDR);
        let resp = Upiu::parse(&hdr).and_then(|h| {
            let total = upiu::HDR + h.ehs_len as usize * 32 + upiu::pad4(h.dsl as usize);
            Upiu::parse(&self.e.mr(ucd + u64::from(RUO) * 4, total.min(RUL as usize * 4)))
        });
        let data = if data_len > 0 { self.gather(slot, data_len) } else { Vec::new() };
        (resp, data)
    }

    pub fn tur(&mut self, lun: u8) -> Result<CmdResult, String> {
        self.scsi(lun, &scsi::tur(), None, 0)
    }
    pub fn inquiry(&mut self, lun: u8) -> Result<CmdResult, String> {
        self.scsi(lun, &scsi::inquiry(36), None, 36)
    }

    /// Task management request through the UTMRL (7.3).
    pub fn tm(&mut self, lun: u8, func: u8, tag: u8) -> Result<(u8, Option<Upiu>), String> {
        self.st.tms += 1;
        let db = self.r(reg::UTMRLDBR);
        let slot = (0..8u32).find(|s| db >> s & 1 == 0).ok_or("no free TM slot")?;
        let (func, p1) = match self.fault {
            DrvFault::TmBadFunction if self.st.tms == 1 => (0x10, u32::from(lun)),
            DrvFault::TmParamMismatch if self.st.tms == 1 => (func, u32::from(lun ^ 1)),
            _ => (func, u32::from(lun)),
        };
        let u = Upiu::tm_req(0x40 + slot as u8, lun, func, p1, u32::from(tag), 0);
        let b = UTMRL + 80 * u64::from(slot);
        self.e.mw(b, &[0u8; 80]);
        self.e.mw32(b, 1 << 24);
        self.e.mw32(b + 8, u32::from(ocs::INVALID));
        self.e.mw(b + 16, &u.to_bytes());
        self.w(reg::UTMRLDBR, 1 << slot);
        let t0 = self.e.now();
        loop {
            if self.r(reg::UTMRLDBR) >> slot & 1 == 0 {
                break;
            }
            if self.e.now() - t0 > 1_000_000_000 {
                return Err("task management request did not complete".into());
            }
            self.e.wait(1_000_000);
        }
        let is = self.r(reg::IS);
        if is & isb::UTMRCS != 0 {
            self.w(reg::IS, isb::UTMRCS);
        }
        let o = (self.e.mr32(b + 8) & 0xff) as u8;
        let resp = Upiu::parse(&self.e.mr(b + 48, 32));
        Ok((o, resp.filter(|r| r.code() == tc::TM_RESP)))
    }

    pub fn start_stop(&mut self, lun: u8, pc: u8, start: bool) -> Result<CmdResult, String> {
        self.scsi(lun, &scsi::start_stop(pc, start, false), None, 0)
    }

    /// Wait for the interrupt line with a deadline.
    pub fn wait_irq(&mut self, limit: Ps) -> bool {
        let t0 = self.e.now();
        while self.e.now() - t0 < limit {
            if self.e.irq() {
                return true;
            }
            self.e.wait(100_000);
        }
        false
    }

    /// Service the aggregated interrupt of Regular Commands: wait for IS.UTRCS, clear it and reset the counter and timer (7.2.3 steps 2, 4).
    pub fn ia_service(&mut self, limit: Ps) -> Result<(), String> {
        if !self.wait_irq(limit) {
            return Err("no aggregated interrupt".into());
        }
        self.st.irqs += 1;
        let is = self.r(reg::IS);
        if is & isb::UTRCS == 0 {
            return Err("interrupt without UTRCS".into());
        }
        self.w(reg::IS, isb::UTRCS);
        self.w(reg::UTRIACR, 1 << 31 | 1 << 16);
        self.st.ia_irqs += 1;
        Ok(())
    }

    pub fn clear_slot(&mut self, slot: u32) {
        self.w(reg::UTRLCLR, !(1 << slot));
    }
}

pub fn op_name(o: u8) -> &'static str {
    match o {
        op::READ10 => "READ(10)",
        op::WRITE10 => "WRITE(10)",
        _ => "SCSI",
    }
}

fn want_reg(c: bool, m: &str) -> Result<(), String> {
    if c { Ok(()) } else { Err(m.to_string()) }
}
