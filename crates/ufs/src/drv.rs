// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host software: a driver written the way system software follows JESD223 clause 7 (controller enable, UIC link startup, list setup,
//! building UTP transfer requests and task management requests, interrupt aggregation) and issuing the UPIUs of JESD220 through it.
//! [`DrvFault`] breaks exactly one rule of the host side of the catalogue.

use crate::chk::Rail;
use crate::desc::BLOCK;
use crate::hci::{hcsb, isb, ocs, reg, uic, NUTRS};
use crate::mem::Mem;
use crate::scsi::{self, op};
use crate::upiu::{self, qf, qop, tc, Upiu};
use periph::Ps;

/// What the driver sees of the system: the register file, host memory, time, the interrupt line and the reset / supply pins.
pub trait HostEnv {
    fn now(&self) -> Ps;
    fn r32(&mut self, off: u32) -> u32;
    fn w32(&mut self, off: u32, v: u32);
    fn mem(&mut self) -> &mut Mem;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DrvFault {
    #[default]
    None,
}

impl DrvFault {
    pub const ALL: &'static [DrvFault] = &[];
}

pub const UTRL: u64 = 0x1_0000;
pub const UTMRL: u64 = 0x1_1000;
pub const UCD: u64 = 0x2_0000;
pub const UCD_SZ: u64 = 0x1000;
pub const DBUF: u64 = 0x100_0000;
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
    pub negatives: u64,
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
}

impl<E: HostEnv> Drv<E> {
    pub fn new(e: E, seed: u64) -> Drv<E> {
        Drv { e, fault: DrvFault::None, st: Stats::default(), rng: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1, irq_mode: false, tag: 0, scatter: true, ia: false, block_lat: 0, regular: false }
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
        self.e.rail(Rail::Vcc, 10_000_000_000);
        self.e.rail(Rail::Vccq2, 10_000_000_000);
        self.e.rail(Rail::Vccq, 10_000_000_000);
        self.e.wait(12_000_000_000);
    }

    /// Hardware reset: RST_n low for `low_ps`, then high (7.1.2, Table 7.1).
    pub fn hw_reset(&mut self, low_ps: Ps) {
        self.st.resets += 1;
        self.e.rst_n(false);
        self.e.wait(low_ps);
        self.e.rst_n(true);
    }

    // ---------------------------------------------------------------------------------------------------------------- controller bring-up (7.1.1)
    pub fn init_hc(&mut self) -> Result<(), String> {
        self.w(reg::HCE, 1);
        if !self.poll_until(reg::HCE, 1, 1, 100_000_000, 200_000) {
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
        let mem_clear = |m: &mut Mem| {
            m.write(UTRL, &[0u8; 1024]);
            m.write(UTMRL, &[0u8; 640]);
        };
        mem_clear(self.e.mem());
        self.w(reg::UTMRLBA, UTMRL as u32);
        self.w(reg::UTMRLBAU, (UTMRL >> 32) as u32);
        self.w(reg::UTRLBA, UTRL as u32);
        self.w(reg::UTRLBAU, (UTRL >> 32) as u32);
        self.w(reg::UTMRLRSR, 1);
        self.w(reg::UTRLRSR, 1);
    }

    /// Interrupt aggregation: enable with a counter threshold and a timeout (5.3.11).
    pub fn set_ia(&mut self, thr: u32, val: u32) {
        self.w(reg::UTRIACR, 1 << 31 | 1 << 24 | 1 << 16 | thr << 8 | val);
        self.ia = true;
    }

    pub fn full_init(&mut self) -> Result<(), String> {
        self.init_hc()?;
        self.link_startup()?;
        self.setup_lists();
        Ok(())
    }

    // ---------------------------------------------------------------------------------------------------------------- transfer requests (7.2.1)
    fn next_tag(&mut self) -> u8 {
        self.tag = (self.tag + 1) & 0x1f;
        self.tag
    }

    fn free_slot(&mut self) -> Option<u32> {
        let db = self.r(reg::UTRLDBR);
        (0..NUTRS).find(|s| db >> s & 1 == 0)
    }

    /// Build the UTRD and UCD of one request in `slot`: `cmd_upiu` is the request, `dd` the data direction, `buf_len` the data bytes (PRDT).
    fn build(&mut self, slot: u32, req: &Upiu, dd: u32, buf_len: u32, interrupt: bool) {
        let ucd = UCD + UCD_SZ * u64::from(slot);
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
        let m = self.e.mem();
        m.write(ucd, &vec![0u8; UCD_SZ as usize]);
        m.write(ucd, &req.to_bytes());
        for (i, (a, l)) in prdt.iter().enumerate() {
            let b = ucd + u64::from(PRDTO) * 4 + 16 * i as u64;
            m.w32(b, *a as u32);
            m.w32(b + 4, (*a >> 32) as u32);
            m.w32(b + 8, 0);
            m.w32(b + 12, l - 1);
        }
        let d = UTRL + 32 * u64::from(slot);
        m.w32(d, 1 << 28 | dd << 25 | u32::from(interrupt) << 24);
        m.w32(d + 4, 0);
        m.w32(d + 8, u32::from(ocs::INVALID));
        m.w32(d + 12, 0);
        m.w32(d + 16, ucd as u32);
        m.w32(d + 20, (ucd >> 32) as u32);
        m.w32(d + 24, RUO << 16 | RUL);
        m.w32(d + 28, PRDTO << 16 | prdt.len() as u32);
    }

    fn data_buf(&mut self, slot: u32, len: u32) -> Vec<(u64, u32)> {
        let ucd = UCD + UCD_SZ * u64::from(slot);
        let n = self.e.mem().r32(UTRL + 32 * u64::from(slot) + 28) & 0xffff;
        let _ = len;
        (0..n)
            .map(|i| {
                let b = ucd + u64::from(PRDTO) * 4 + 16 * u64::from(i);
                let m = self.e.mem();
                (u64::from(m.r32(b + 4)) << 32 | u64::from(m.r32(b)), m.r32(b + 12) + 1)
            })
            .collect()
    }

    pub fn fill(&mut self, slot: u32, data: &[u8]) {
        let prdt = self.data_buf(slot, data.len() as u32);
        let mut o = 0usize;
        for (a, l) in prdt {
            let n = (l as usize).min(data.len() - o);
            self.e.mem().write(a, &data[o..o + n]);
            o += n;
        }
    }

    pub fn gather(&mut self, slot: u32, len: usize) -> Vec<u8> {
        let prdt = self.data_buf(slot, len as u32);
        let mut v = Vec::new();
        for (a, l) in prdt {
            let n = (l as usize).min(len - v.len());
            v.extend(self.e.mem().vec(a, n));
        }
        v
    }

    /// Ring the doorbell of `slot` and wait until it completes; returns the OCS and the stored Response UPIU.
    fn submit(&mut self, slot: u32, limit: Ps) -> Result<(u8, Option<Upiu>), String> {
        self.w(reg::UTRLDBR, 1 << slot);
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
        let ocs_v = (self.e.mem().r32(d + 8) & 0xff) as u8;
        let ucd = UCD + UCD_SZ * u64::from(slot);
        let hdr = self.e.mem().vec(ucd + u64::from(RUO) * 4, upiu::HDR);
        let resp = Upiu::parse(&hdr).and_then(|h| {
            let total = upiu::HDR + h.ehs_len as usize * 32 + upiu::pad4(h.dsl as usize);
            Upiu::parse(&self.e.mem().vec(ucd + u64::from(RUO) * 4, total.min(RUL as usize * 4)))
        });
        Ok((ocs_v, resp.filter(|r| r.b0 != 0 || r.tag != 0 || r.code() != 0 || ocs_v != ocs::SUCCESS)))
    }

    pub fn nop(&mut self) -> Result<CmdResult, String> {
        self.st.nops += 1;
        let slot = self.free_slot().ok_or("no free slot")?;
        let tag = self.next_tag();
        let u = Upiu::nop_out(tag);
        self.build(slot, &u, 0, 0, true);
        let (o, r) = self.submit(slot, 1_000_000_000)?;
        Ok(CmdResult { ocs: o, resp: r, data: Vec::new() })
    }

    pub fn query_upiu(&mut self, u: Upiu) -> Result<CmdResult, String> {
        self.st.queries += 1;
        let slot = self.free_slot().ok_or("no free slot")?;
        let mut u = u;
        u.tag = self.next_tag();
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
        let u = Upiu::command(tag, lun, r, w, len, cdb);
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
        let n = res.resp.as_ref().filter(|x| x.flag_u()).map_or(len, |x| len - x.residual());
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
        let u = Upiu::tm_req(0x40 + slot as u8, lun, func, u32::from(lun), u32::from(tag), 0);
        let b = UTMRL + 80 * u64::from(slot);
        let m = self.e.mem();
        m.write(b, &[0u8; 80]);
        m.w32(b, 1 << 24);
        m.w32(b + 8, u32::from(ocs::INVALID));
        m.write(b + 16, &u.to_bytes());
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
        let m = self.e.mem();
        let o = (m.r32(b + 8) & 0xff) as u8;
        let resp = Upiu::parse(&m.vec(b + 48, 32));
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
