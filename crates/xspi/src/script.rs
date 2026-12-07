// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scripted controller traffic with a scoreboard mirror: the scripts of the end-to-end runs (Rust controller against the SV target
//! reference, and against the Rust device) and of the model tests. A script is a list of steps; each read step carries its expected bytes.

use crate::controller::Xfer;
use crate::proto::*;
use crate::{MS, Ps, Rng, US};
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub enum Expect {
    None,
    Bytes(Vec<u8>),
    /// The bytes are the SFDP structure of the device: signature, structure rules, CRC.
    Sfdp(usize),
    /// Status poll: bit 0 (WIP) must clear.
    Ready,
    /// Profile 2.0 status word: bit 7 of the low byte (device ready) must be set.
    ReadyP2,
}

#[derive(Clone, Debug)]
pub enum Step {
    X(Xfer, Expect, &'static str),
    Idle(Ps),
}

/// Label of the Profile 2.0 status poll of the write-with-latency script (`retry` reads it).
const WL_STATUS: &str = "p2 status wl";

pub struct Script {
    pub steps: VecDeque<Step>,
    cfg: ProtoCfg,
    mirror: Vec<u8>,
}

fn pages(size: usize, rng: &mut Rng, len: usize) -> usize {
    let page = 256usize;
    let base = (rng.below((size / page) as u64) as usize) * page;
    base + (rng.below((page - len) as u64 / 2) as usize) * 2
}

impl Script {
    fn new(cfg: ProtoCfg, size: usize) -> Script {
        Script { steps: VecDeque::new(), cfg, mirror: vec![0xFF; size] }
    }
    fn x(&mut self, op: Op, addr: u64, out: &[u8], nin: usize, e: Expect, why: &'static str) {
        self.steps.push_back(Step::X(Xfer::op(&self.cfg, op, addr, out, nin), e, why));
    }
    fn wait_ready(&mut self) {
        self.steps.push_back(Step::X(Xfer::op(&self.cfg, Op::Rdsr, 0, &[], 2), Expect::Ready, "poll"));
    }
    fn program(&mut self, addr: usize, data: &[u8]) {
        self.x(Op::Wren, 0, &[], 0, Expect::None, "wren");
        self.x(Op::Program, addr as u64, data, 0, Expect::None, "program");
        let page = addr & !0xFF;
        for (i, &b) in data.iter().enumerate() {
            self.mirror[page + ((addr - page + i) & 0xFF)] &= b;
        }
        self.wait_ready();
    }
    fn erase(&mut self, op: Op, addr: usize, size: usize) {
        self.x(Op::Wren, 0, &[], 0, Expect::None, "wren");
        self.x(op, addr as u64, &[], 0, Expect::None, "erase");
        let a = addr & !(size - 1);
        self.mirror[a..a + size].fill(0xFF);
        self.wait_ready();
    }
    fn read(&mut self, op: Op, addr: usize, n: usize) {
        let want: Vec<u8> = (0..n).map(|i| self.mirror[(addr + i) % self.mirror.len()]).collect();
        self.x(op, addr as u64, &[], n, Expect::Bytes(want), "read");
    }

    /// 1S start-up, switch to `target` (8D-8D-8D or 4S-4D-4D), then `n` random operations and the feature steps.
    pub fn p1(seed: u64, n: u32, target: Mode, size: usize, sfdp_len: usize) -> Script {
        let mut rng = Rng::new(seed);
        let mut s = Script::new(ProtoCfg::new(Mode::S1), size);
        s.x(Op::ReadId, 0, &[], 3, Expect::Bytes(vec![0xEF, 0x40, 0x14]), "id");
        s.x(Op::ReadSfdp, 0, &[], sfdp_len, Expect::Sfdp(sfdp_len), "sfdp 1S");
        s.erase(Op::Erase4, 0, 4096);
        let d: Vec<u8> = (0..16).map(|_| rng.byte()).collect();
        s.program(0x10, &d);
        s.read(Op::ReadZero, 0, 64);
        s.read(Op::ReadFast1s, 8, 32);
        // switch protocol: Write Enable, then Write Configuration Register 2 (72h) address 0 data 2 (8D) / 3 (4S) (JESD216H 6.4.22)
        s.x(Op::Wren, 0, &[], 0, Expect::None, "wren");
        s.x(Op::WriteCfg2, 0, &[if target == Mode::D8 { 2 } else { 3 }], 0, Expect::None, "enter 8D/4S");
        s.cfg = ProtoCfg::new(target);
        s.x(Op::ReadSfdp, 0, &[], sfdp_len, Expect::Sfdp(sfdp_len), "sfdp DDR");
        s.read(Op::ReadFast, 0, 64);
        for _ in 0..n {
            match rng.below(4) {
                0 => {
                    let sector = (rng.below((size / 4096) as u64) as usize) * 4096;
                    s.erase(Op::Erase4, sector + rng.below(4096) as usize, 4096);
                    s.read(Op::ReadFast, sector, 32);
                }
                1 | 2 => {
                    let len = 2 * (1 + rng.below(16) as usize);
                    let a = pages(size, &mut rng, len);
                    let data: Vec<u8> = (0..len).map(|_| rng.byte()).collect();
                    s.program(a, &data);
                    s.read(Op::ReadFast, a, len + 8);
                }
                _ => {
                    let a = 2 * rng.below((size / 2 - 64) as u64) as usize;
                    s.read(Op::ReadFast, a, 2 * (1 + rng.below(24) as usize));
                }
            }
        }
        // wrapped read: Setup Read Wrap (32 bytes), Read Fast Wrapped inside the group
        s.x(Op::SetupWrap, 0, &[0x02, 0x02], 0, Expect::None, "setup wrap");
        let a = 0x100 + 0x14;
        let want: Vec<u8> = (0..40).map(|i| s.mirror[0x100 + (((a - 0x100) + i) & 31)]).collect();
        s.x(Op::ReadFastWrapped, a as u64, &[], 40, Expect::Bytes(want), "wrapped");
        // dummy cycles reconfiguration (volatile register 1 = 20)
        s.x(Op::Wren, 0, &[], 0, Expect::None, "wren");
        s.x(Op::WriteVreg, 1, &[20], 0, Expect::None, "latency 20");
        s.cfg.dummy = 20;
        s.read(Op::ReadFast, 0x40, 16);
        // suspend an erase, read, resume
        s.x(Op::Wren, 0, &[], 0, Expect::None, "wren");
        s.x(Op::Erase64, 0x10000, &[], 0, Expect::None, "erase 64K");
        s.mirror[0x10000..0x20000].fill(0xFF);
        s.steps.push_back(Step::Idle(2 * US));
        s.x(Op::Suspend, 0, &[], 0, Expect::None, "suspend");
        s.steps.push_back(Step::Idle(40 * US));
        s.x(Op::Rdfsr, 0, &[], 2, Expect::Bytes(vec![0xC0, 0xC0]), "flag status: erase suspended, ready");
        s.read(Op::ReadFast, 0x100, 16);
        s.x(Op::Resume, 0, &[], 0, Expect::None, "resume");
        s.steps.push_back(Step::Idle(2 * US));
        s.wait_ready();
        s.read(Op::ReadFast, 0x10000, 32);
        // reset: Reset Enable + Reset (66h 99h) returns to the boot mode
        s.x(Op::ResetEnable, 0, &[], 0, Expect::None, "reset enable");
        s.x(Op::ResetDefault, 0, &[], 0, Expect::None, "reset");
        s.steps.push_back(Step::Idle(MS / 100));
        s.cfg = ProtoCfg::new(Mode::S1);
        s.x(Op::ReadId, 0, &[], 3, Expect::Bytes(vec![0xEF, 0x40, 0x14]), "id after reset");
        // deep power down in 1S
        s.x(Op::DpdEnter, 0, &[], 0, Expect::None, "dpd");
        s.steps.push_back(Step::Idle(5 * US));
        s.x(Op::DpdExit, 0, &[], 0, Expect::None, "dpd exit");
        s.steps.push_back(Step::Idle(40 * US));
        s.x(Op::ReadId, 0, &[], 3, Expect::Bytes(vec![0xEF, 0x40, 0x14]), "id after dpd");
        s
    }

    /// The command subset of the SystemVerilog target reference (rtl/xspi_ref/xspi_target_ref.sv): 1S ID / SFDP / erase / program / reads,
    /// the switch to 8D-8D-8D, random erase / program / Read Fast, Enter default protocol mode.
    pub fn p1_core(seed: u64, n: u32, size: usize, sfdp_len: usize) -> Script {
        let mut rng = Rng::new(seed);
        let mut s = Script::new(ProtoCfg::new(Mode::S1), size);
        s.x(Op::ReadId, 0, &[], 3, Expect::Bytes(vec![0xEF, 0x40, 0x14]), "id");
        s.x(Op::ReadSfdp, 0, &[], sfdp_len, Expect::Sfdp(sfdp_len), "sfdp 1S");
        s.erase(Op::Erase4, 0, 4096);
        let d: Vec<u8> = (0..16).map(|_| rng.byte()).collect();
        s.program(0x10, &d);
        s.read(Op::ReadZero, 0, 64);
        s.read(Op::ReadFast1s, 8, 32);
        s.x(Op::Wren, 0, &[], 0, Expect::None, "wren");
        s.x(Op::WriteCfg2, 0, &[2], 0, Expect::None, "enter 8D");
        s.cfg = ProtoCfg::new(Mode::D8);
        s.x(Op::ReadSfdp, 0, &[], sfdp_len, Expect::Sfdp(sfdp_len), "sfdp 8D");
        s.read(Op::ReadFast, 0, 64);
        for _ in 0..n {
            match rng.below(4) {
                0 => {
                    let sector = (rng.below((size / 4096) as u64) as usize) * 4096;
                    s.erase(Op::Erase4, sector + rng.below(4096) as usize, 4096);
                    s.read(Op::ReadFast, sector, 32);
                }
                1 | 2 => {
                    let len = 2 * (1 + rng.below(16) as usize);
                    let a = pages(size, &mut rng, len);
                    let data: Vec<u8> = (0..len).map(|_| rng.byte()).collect();
                    s.program(a, &data);
                    s.read(Op::ReadFast, a, len + 8);
                }
                _ => {
                    let a = 2 * rng.below((size / 2 - 64) as u64) as usize;
                    s.read(Op::ReadFast, a, 2 * (1 + rng.below(24) as usize));
                }
            }
        }
        s.x(Op::EnterDefault, 0, &[], 0, Expect::None, "enter default");
        s.cfg = ProtoCfg::new(Mode::S1);
        s.x(Op::ReadId, 0, &[], 3, Expect::Bytes(vec![0xEF, 0x40, 0x14]), "id after FFh");
        s
    }

    /// Profile 2.0: register ID, AMD-style sector erase / word program, linear and wrapped reads, SFDP, Enter Default Protocol Mode.
    pub fn p2(seed: u64, n: u32, size: usize, sfdp_len: usize, lat: u32) -> Script {
        Script::p2_with(seed, n, size, sfdp_len, lat, false)
    }

    /// The Profile 2.0 script for a target whose writes carry the initial latency (JESD251D 6.10.3.3, Figures 17 / 18): every write has `lat`
    /// latency cycles (the target stops driving DS, the controller drives it as the byte write mask during the data), and the word programs
    /// mask a random byte (DS HIGH: the byte is not written).
    pub fn p2_wl(seed: u64, n: u32, size: usize, sfdp_len: usize, lat: u32) -> Script {
        Script::p2_with(seed, n, size, sfdp_len, lat, true)
    }

    fn p2_with(seed: u64, n: u32, size: usize, sfdp_len: usize, lat: u32, wl: bool) -> Script {
        let mut rng = Rng::new(seed);
        let mut s = Script::new(ProtoCfg::new(Mode::S1), size);
        s.x(Op::ReadId, 0, &[], 3, Expect::Bytes(vec![0xEF, 0x40, 0x14]), "id");
        s.x(Op::ReadSfdp, 0, &[], sfdp_len, Expect::Sfdp(sfdp_len), "sfdp 1S");
        s.x(Op::Wren, 0, &[], 0, Expect::None, "wren");
        s.x(Op::WriteCfg2, 0, &[2], 0, Expect::None, "enter 8D");
        s.cfg = ProtoCfg::new(Mode::D8);
        let l = lat;
        let wl_lat = if wl { l } else { 0 };
        let wrm = |s: &mut Script, a: u64, v: u16, mask: [bool; 2]| {
            let mut x = Xfer::p2(0x3F, a, wl_lat, &[(v >> 8) as u8, v as u8], 0);
            if wl {
                x.ds_mask = Some(mask.to_vec());
            }
            s.steps.push_back(Step::X(x, Expect::None, "p2 write"));
        };
        let wr = |s: &mut Script, a: u64, v: u16| wrm(s, a, v, [false, false]);
        let sr_ready = |s: &mut Script| {
            wr(s, 0x555, 0x70);
            s.steps.push_back(Step::X(Xfer::p2(0xBF, 0, l, &[], 2), Expect::ReadyP2, if wl { WL_STATUS } else { "p2 status" }));
        };
        s.steps.push_back(Step::X(Xfer::p2(0xFF, 0, l, &[], 4), Expect::Bytes(vec![0xEF, 0x20, 0x00, 0x14]), "p2 ID registers"));
        // sector erase: 555/AA 2AA/55 555/80 555/AA 2AA/55 SA/30
        for (a, v) in [(0x555, 0xAA), (0x2AA, 0x55), (0x555, 0x80), (0x555, 0xAA), (0x2AA, 0x55)] {
            wr(&mut s, a, v);
        }
        wr(&mut s, 0, 0x30);
        sr_ready(&mut s);
        for _ in 0..n {
            let wa = rng.below((size / 2 - 8) as u64);
            let v = (rng.next_u64() & 0xFFFF) as u16;
            for (a, d) in [(0x555, 0xAA), (0x2AA, 0x55), (0x555, 0xA0)] {
                wr(&mut s, a, d);
            }
            let mask = if wl { [rng.below(3) == 0, rng.below(3) == 0] } else { [false, false] };
            wrm(&mut s, wa, v, mask);
            let a = wa as usize * 2;
            let old = (s.mirror[a] as u16) << 8 | s.mirror[a + 1] as u16;
            let mut new = old & v;
            if mask[0] {
                new = (new & 0x00FF) | (old & 0xFF00);
            }
            if mask[1] {
                new = (new & 0xFF00) | (old & 0x00FF);
            }
            s.mirror[a] = (new >> 8) as u8;
            s.mirror[a + 1] = new as u8;
            sr_ready(&mut s);
            let want = vec![s.mirror[a], s.mirror[a + 1], s.mirror[(a + 2) % size], s.mirror[(a + 3) % size]];
            s.steps.push_back(Step::X(Xfer::p2(0xBF, wa, l, &[], 4), Expect::Bytes(want), "p2 read memory linear"));
        }
        // wrapped read: 8 words per group (CR0 default)
        let wa = 0x13u64;
        let want: Vec<u8> = (0..20u64).map(|i| { let w = (wa & !7) | ((wa + i / 2) & 7); s.mirror[(w * 2 + i % 2) as usize] }).collect();
        s.steps.push_back(Step::X(Xfer::p2(0x9F, wa, l, &[], 20), Expect::Bytes(want), "p2 read memory wrapped"));
        // SFDP: 555/0090 then the read extension
        wr(&mut s, 0x555, 0x90);
        s.steps.push_back(Step::X(Xfer::p2(0xBF, 0, l, &[], sfdp_len & !1), Expect::Sfdp(sfdp_len & !1), "p2 sfdp"));
        // Enter Default Protocol Mode: register space writes 555/AA, 2AA/55, 555/F5
        for (a, v) in [(0x555, 0xAAu16), (0x2AA, 0x55), (0x555, 0xF5)] {
            let mut x = Xfer::p2(0x7F, a, wl_lat, &[(v >> 8) as u8, v as u8], 0);
            if wl {
                x.ds_mask = Some(vec![false, false]);
            }
            s.steps.push_back(Step::X(x, Expect::None, "p2 enter default"));
        }
        s.cfg = ProtoCfg::new(Mode::S1);
        s.steps.push_back(Step::Idle(MS / 100));
        s.x(Op::ReadId, 0, &[], 3, Expect::Bytes(vec![0xEF, 0x40, 0x14]), "id in 1S after enter default");
        s
    }
}

/// Judge the bytes of a read step. `Ok(false)` for a status poll that is still busy (retry), `Err` for a mismatch.
pub fn judge(e: &Expect, rd: &[u8], sfdp: &[u8]) -> Result<bool, String> {
    match e {
        Expect::None => Ok(true),
        Expect::Bytes(b) => {
            if rd == b.as_slice() { Ok(true) } else { Err(format!("read {rd:02x?} expected {b:02x?}")) }
        }
        Expect::Sfdp(n) => {
            if rd.len() == *n && rd == &sfdp[..*n] && crate::sfdp::validate(rd).is_empty() { Ok(true) } else { Err(format!("SFDP mismatch ({} bytes): {:02x?}", rd.len(), &rd[..rd.len().min(16)])) }
        }
        Expect::Ready => match rd.first() {
            Some(s) => Ok(s & 1 == 0),
            None => Err("status read returned nothing".into()),
        },
        Expect::ReadyP2 => match rd.get(1) {
            Some(s) => Ok(s & 0x80 != 0),
            None => Err("status read returned nothing".into()),
        },
    }
}

/// Run a script on a rig; returns the number of steps executed.
pub fn run_on_rig(rig: &mut crate::bench::Rig, mut s: Script) -> Result<usize, String> {
    let sfdp = rig.dev.sfdp_bytes().to_vec();
    let mut n = 0;
    while let Some(st) = s.steps.pop_front() {
        match st {
            Step::Idle(d) => rig.idle_until(rig.t + d),
            Step::X(x, e, why) => {
                let rd = rig.run(&x);
                n += 1;
                match judge(&e, &rd, &sfdp) {
                    Ok(true) => {}
                    Ok(false) => {
                        rig.idle_until(rig.t + 200 * US);
                        for st in retry(Step::X(x, e, why)).into_iter().rev() {
                            s.steps.push_front(st);
                        }
                    }
                    Err(m) => return Err(format!("step {n} ({why}): {m}")),
                }
            }
        }
    }
    Ok(n)
}

/// The steps that repeat a status poll that was still busy: a Profile 2.0 status read needs its Status Register Enable again.
pub fn retry(st: Step) -> Vec<Step> {
    match &st {
        Step::X(x, Expect::ReadyP2, why) => {
            // a write-with-latency target needs the latency (and the DS mask) on the Status Register Enable write too
            let wl = *why == WL_STATUS;
            let lat = x.phases.iter().find_map(|p| if let crate::controller::Phase::Dummy(n) = p { Some(*n) } else { None }).unwrap_or(0);
            let mut sren = Xfer::p2(0x3F, 0x555, if wl { lat } else { 0 }, &[0x00, 0x70], 0);
            if wl {
                sren.ds_mask = Some(vec![false, false]);
            }
            vec![Step::X(sren, Expect::None, "sren"), st]
        }
        _ => vec![st],
    }
}
