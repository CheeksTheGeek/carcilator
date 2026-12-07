// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host-side Bulk-Only Transport driver and the mass storage session: the flow of BOT 5.3 / 6.7 (CBW, data stage, CSW, clearing
//! of STALLs, Reset Recovery), the SCSI start-up and data commands, and the thirteen cases of BOT 6.7.

use crate::bytes::{B, Prng};
use crate::msc::{BotPorts, Cbw, Csw, REQ_GET_MAX_LUN, REQ_RESET, bot_ports};
use crate::scsi;
use crate::walk::Cfg;
use crate::xfer::{Pipe, XErr, class_if_in, class_if_out};

/// The outcome of one command.
#[derive(Clone, Debug, Default)]
pub struct Done {
    /// The CSW (None: the command was abandoned for Reset Recovery).
    pub csw: Option<Csw>,
    pub data_in: Vec<u8>,
}

/// Host defects of the driver (negative runs; the numbers are `+UC_HFAULT` of the foreign module).
pub mod hf {
    /// bmCBWFlags bit 0 set (BOT-1).
    pub const CBW_FLAGS: u32 = 1;
    /// bCBWCBLength 0 (BOT-2).
    pub const CB_LENGTH: u32 = 2;
    /// bCBWLUN 5 although only LUN 0 exists (BOT-3).
    pub const LUN: u32 = 3;
    /// A second CBW before the CSW of the first (BOT-4).
    pub const QUEUE: u32 = 4;
    /// A CBW with a wrong signature (BOT-5).
    pub const SIGNATURE: u32 = 5;
    /// No Reset Recovery after a Phase Error (BOT-6).
    pub const NO_RECOVERY: u32 = 6;
    /// The Bulk-In halt is not cleared after a STALL (BOT-7).
    pub const NO_CLEAR: u32 = 7;
    /// Data-Out longer than dCBWDataTransferLength (BOT-8).
    pub const LONG_OUT: u32 = 8;
    /// Get Max LUN with wLength 2 (BOT-9).
    pub const MAXLUN_LEN: u32 = 9;
    /// A command block length that does not fit the operation code (SCSI-6).
    pub const CDB_LEN: u32 = 10;
}

pub struct Bot {
    pub p: BotPorts,
    pub tag: u32,
    pub lun: u8,
    pub max_lun: u8,
    pub hfault: u32,
    pub recoveries: u32,
    pub stalls: u32,
}

impl Bot {
    pub fn new(p: BotPorts, seed: u64, hfault: u32) -> Bot {
        Bot { p, tag: 0x1000_0000 ^ (seed as u32).wrapping_mul(0x9E37_79B1), lun: 0, max_lun: 0, hfault, recoveries: 0, stalls: 0 }
    }

    pub async fn get_max_lun<P: Pipe>(&mut self, p: &mut P) -> Result<u8, String> {
        let len = if self.hfault == hf::MAXLUN_LEN { 2 } else { 1 };
        match p.control(class_if_in(REQ_GET_MAX_LUN, 0, u16::from(self.p.iface), len), &[]).await {
            Ok(d) => {
                self.max_lun = B(&d).u8(0);
                Ok(self.max_lun)
            }
            Err(XErr::Stall) => Ok(0),
            Err(e) => Err(format!("Get Max LUN: {e:?}")),
        }
    }

    /// Reset Recovery (BOT 5.3.4): the reset, then the halts of Bulk-In and Bulk-Out.
    pub async fn recover<P: Pipe>(&mut self, p: &mut P) -> Result<(), String> {
        self.recoveries += 1;
        p.control(class_if_out(REQ_RESET, 0, u16::from(self.p.iface), 0), &[]).await.map_err(|e| format!("Bulk-Only Mass Storage Reset: {e:?}"))?;
        p.clear_halt(0x80 | self.p.in_ep).await.map_err(|e| format!("clear Bulk-In halt: {e:?}"))?;
        p.clear_halt(self.p.out_ep).await.map_err(|e| format!("clear Bulk-Out halt: {e:?}"))?;
        Ok(())
    }

    pub fn cbw(&mut self, cdb: &[u8], dir_in: bool, dtl: u32) -> Cbw {
        self.tag = self.tag.wrapping_add(1);
        let mut c = Cbw::new(self.tag, dtl, dir_in, self.lun, cdb);
        match self.hfault {
            hf::CBW_FLAGS => c.flags |= 1,
            hf::CB_LENGTH => c.cb_len = 0,
            hf::LUN => c.lun = 5,
            hf::CDB_LEN => c.cb_len = (cdb.len() + 2).min(16) as u8,
            _ => {}
        }
        c
    }

    /// One command with the host flow of BOT 5.3 / 6.7: CBW, data stage, CSW; STALLs are cleared, a Phase Error, a CSW that is not
    /// valid or a STALLed CBW end in Reset Recovery.
    pub async fn run<P: Pipe>(&mut self, p: &mut P, cdb: &[u8], dir_in: bool, dtl: u32, out: &[u8]) -> Result<Done, String> {
        let cbw = self.cbw(cdb, dir_in, dtl);
        match p.bulk_out(self.p.out_ep, 0, &cbw.bytes(), false).await {
            Ok(()) => {}
            Err(XErr::Stall) => {
                self.recover(p).await?;
                return Ok(Done::default());
            }
            Err(e) => return Err(format!("CBW: {e:?}")),
        }
        let mut done = Done::default();
        if dtl > 0 {
            if dir_in {
                match p.bulk_in(self.p.in_ep, 0, dtl as usize).await {
                    Ok(d) => done.data_in = d,
                    Err(XErr::Stall) => {
                        self.stalls += 1;
                        if self.hfault != hf::NO_CLEAR {
                            p.clear_halt(0x80 | self.p.in_ep).await.map_err(|e| format!("clear halt: {e:?}"))?;
                        }
                    }
                    Err(e) => return Err(format!("Data-In: {e:?}")),
                }
            } else {
                match p.bulk_out(self.p.out_ep, 0, out, false).await {
                    Ok(()) => {}
                    Err(XErr::Stall) => {
                        self.stalls += 1;
                        p.clear_halt(self.p.out_ep).await.map_err(|e| format!("clear halt: {e:?}"))?;
                    }
                    Err(e) => return Err(format!("Data-Out: {e:?}")),
                }
            }
        }
        let mut raw: Option<Vec<u8>> = None;
        for _ in 0..3 {
            match p.bulk_in(self.p.in_ep, 0, 13).await {
                Ok(d) => {
                    raw = Some(d);
                    break;
                }
                Err(XErr::Stall) => {
                    self.stalls += 1;
                    p.clear_halt(0x80 | self.p.in_ep).await.map_err(|e| format!("clear halt: {e:?}"))?;
                }
                Err(XErr::Nak) => p.wait(1_000_000_000).await,
                Err(e) => return Err(format!("CSW: {e:?}")),
            }
        }
        let Some(raw) = raw else {
            self.recover(p).await?;
            return Err("no CSW".into());
        };
        match Csw::parse(&raw) {
            Some(w) if w.tag == cbw.tag && w.status <= 1 => done.csw = Some(w),
            Some(w) if w.tag == cbw.tag && w.status == 2 => {
                done.csw = Some(w);
                if self.hfault != hf::NO_RECOVERY {
                    self.recover(p).await?;
                }
            }
            _ => {
                self.recover(p).await?;
            }
        }
        Ok(done)
    }

    async fn simple<P: Pipe>(&mut self, p: &mut P, cdb: &[u8], len: u32) -> Result<Done, String> {
        self.run(p, cdb, true, len, &[]).await
    }
}

/// Options of the session.
#[derive(Clone, Debug, Default)]
pub struct MscRun {
    pub seed: u64,
    pub hfault: u32,
    /// Skip the thirteen cases (a device without them).
    pub no_cases: bool,
    /// Skip READ CAPACITY(16) and the 16-byte READ / WRITE (a device that does not implement them).
    pub no_16: bool,
}

fn expect_good(what: &str, d: &Done) -> Result<(), String> {
    match d.csw {
        Some(w) if w.status == 0 => Ok(()),
        other => Err(format!("{what}: CSW {other:?}")),
    }
}

/// One of the thirteen cases of BOT 6.7.
pub struct Case {
    pub n: u32,
    pub dir_in: bool,
    pub dtl: u32,
    pub cdb: Vec<u8>,
    pub out: Vec<u8>,
    pub status: u8,
    pub residue: Option<u32>,
}

/// The thirteen cases (host direction, dCBWDataTransferLength, command, Data-Out, expected status and residue) for block size `bs`.
pub fn thirteen_cases(bs: u32) -> Vec<Case> {
    let blk = bs as usize;
    let w1 = scsi::cdb_rw10(true, 8, 1);
    let w2 = scsi::cdb_rw10(true, 8, 2);
    let r1 = scsi::cdb_rw10(false, 8, 1);
    let tur = scsi::cdb_tur();
    let inq = scsi::cdb_inquiry(36);
    let pat = |n: usize| -> Vec<u8> { (0..n).map(|i| (i as u8).wrapping_mul(13).wrapping_add(7)).collect() };
    let c = |n, dir_in, dtl, cdb: &Vec<u8>, out: Vec<u8>, status, residue| Case { n, dir_in, dtl, cdb: cdb.clone(), out, status, residue };
    vec![
        c(1, false, 0, &tur, vec![], 0, Some(0)),
        c(2, true, 0, &inq, vec![], 2, None),
        c(3, false, 0, &w1, vec![], 2, None),
        c(4, true, 36, &tur, vec![], 0, Some(36)),
        c(5, true, 64, &inq, vec![], 0, Some(28)),
        c(6, true, 36, &inq, vec![], 0, Some(0)),
        c(7, true, 100, &r1, vec![], 2, None),
        c(8, true, bs, &w1, vec![], 2, None),
        c(9, false, 64, &tur, pat(64), 0, Some(64)),
        c(10, false, bs, &r1, pat(blk), 2, None),
        c(11, false, 2 * bs, &w1, pat(2 * blk), 0, Some(bs)),
        c(12, false, bs, &w1, pat(blk), 0, Some(0)),
        c(13, false, bs, &w2, pat(blk), 2, None),
    ]
}

/// A mass storage session: Get Max LUN, the start-up commands, capacity, sense, mode sense, random write / read-back rounds, a read
/// beyond the end (Command Failed, then REQUEST SENSE), and the thirteen cases of BOT 6.7.
pub async fn msc_session<P: Pipe>(p: &mut P, o: &MscRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let ports = bot_ports(&cfg).ok_or("no Bulk-Only mass storage interface in the configuration")?;
    let mut bot = Bot::new(ports, o.seed, o.hfault);
    let mut rng = Prng::new(o.seed);
    let lun = bot.get_max_lun(p).await?;
    if o.hfault == hf::QUEUE {
        // two commands without the CSW of the first
        let c1 = bot.cbw(&scsi::cdb_tur(), false, 0);
        p.bulk_out(bot.p.out_ep, 0, &c1.bytes(), false).await.map_err(|e| format!("CBW: {e:?}"))?;
        let c2 = bot.cbw(&scsi::cdb_tur(), false, 0);
        let _ = p.bulk_out(bot.p.out_ep, 0, &c2.bytes(), false).await;
        bot.recover(p).await?;
    }
    if o.hfault == hf::SIGNATURE {
        let mut c = bot.cbw(&scsi::cdb_tur(), false, 0).bytes();
        c.splice(0..1, [0x54]);
        let _ = p.bulk_out(bot.p.out_ep, 0, &c, false).await;
        let _ = p.bulk_in(bot.p.in_ep, 0, 13).await;
        bot.recover(p).await?;
    }
    // start-up
    let mut ready = false;
    for _ in 0..4 {
        let d = bot.run(p, &scsi::cdb_tur(), false, 0, &[]).await?;
        if d.csw.is_some_and(|w| w.status == 0) {
            ready = true;
            break;
        }
    }
    if !ready {
        return Err("the unit never became ready".into());
    }
    let inq = bot.simple(p, &scsi::cdb_inquiry(36), 36).await?;
    expect_good("INQUIRY", &inq)?;
    let rc = bot.simple(p, &scsi::cdb_read_capacity10(), 8).await?;
    expect_good("READ CAPACITY(10)", &rc)?;
    let last = u64::from(scsi::be32(&B(&rc.data_in), 0));
    let bs = scsi::be32(&B(&rc.data_in), 4);
    if bs < 512 || !bs.is_power_of_two() || last < 64 {
        return Err(format!("READ CAPACITY(10) returned {:02x?}", rc.data_in));
    }
    let blocks = last + 1;
    bot.simple(p, &scsi::cdb_request_sense(18), 18).await?;
    bot.simple(p, &scsi::cdb_mode_sense6(4), 4).await?;
    if !o.no_16 {
        let r16 = bot.simple(p, &scsi::cdb_read_capacity16(32), 32).await?;
        if r16.csw.is_some_and(|w| w.status == 0) && r16.data_in.len() != 32 {
            return Err(format!("READ CAPACITY(16) returned {} bytes", r16.data_in.len()));
        }
    }
    // data: write, read back
    let (mut wr, mut rd) = (0u64, 0u64);
    for k in 0..3 {
        let n = rng.range(1, 4) as u32;
        let lba = rng.range(16, blocks - u64::from(n) - 1);
        let data = rng.bytes((n * bs) as usize);
        let use16 = !o.no_16 && k == 2;
        let (wc, rcdb) = if use16 { (scsi::cdb_rw16(true, lba, n), scsi::cdb_rw16(false, lba, n)) } else { (scsi::cdb_rw10(true, lba as u32, n as u16), scsi::cdb_rw10(false, lba as u32, n as u16)) };
        let w = bot.run(p, &wc, false, n * bs, &data).await?;
        expect_good("WRITE", &w)?;
        wr += u64::from(n);
        let r = bot.run(p, &rcdb, true, n * bs, &[]).await?;
        expect_good("READ", &r)?;
        rd += u64::from(n);
        if r.data_in != data {
            return Err(format!("READ of {n} blocks at {lba} returned different data"));
        }
    }
    // a command that fails: READ beyond the end, then the sense data
    let bad = bot.run(p, &scsi::cdb_rw10(false, blocks as u32, 1), true, bs, &[]).await?;
    let failed = bad.csw.is_some_and(|w| w.status == 1);
    let sense = bot.simple(p, &scsi::cdb_request_sense(18), 18).await?;
    let key = B(&sense.data_in).u8(2) & 0xF;
    // the thirteen cases
    let (mut seen, mut pe) = (0u32, 0u32);
    if !o.no_cases {
        for c in thirteen_cases(bs) {
            let d = bot.run(p, &c.cdb, c.dir_in, c.dtl, &c.out).await?;
            let w = d.csw.ok_or(format!("case {}: no CSW", c.n))?;
            if w.status != c.status || c.residue.is_some_and(|r| r != w.residue) {
                return Err(format!("case {}: status {} residue {} (expected {}, {:?})", c.n, w.status, w.residue, c.status, c.residue));
            }
            pe += u32::from(w.status == 2);
            seen += 1;
        }
    }
    if o.hfault == hf::LONG_OUT {
        let data = rng.bytes((2 * bs) as usize);
        let _ = bot.run(p, &scsi::cdb_rw10(true, 8, 1), false, bs, &data).await;
    }
    let end = bot.run(p, &scsi::cdb_tur(), false, 0, &[]).await?;
    expect_good("final TEST UNIT READY", &end)?;
    Ok(format!("msc blocks_w={wr} blocks_r={rd} cases={seen} pe={pe} recoveries={} stalls={} lun={lun} failed={} key={key}", bot.recoveries, bot.stalls, u8::from(failed)))
}
