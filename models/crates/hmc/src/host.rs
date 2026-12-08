// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A host: tag allocation (11-bit tags, "must not be used in another request packet until a response tag with the same tag number is returned"), token handling through the
//! link end, and a seeded request stream of reads, writes, posted writes, atomics and MODE accesses. The checker (`chk`) judges the responses; the host only does the book-keeping.

use crate::addr::{Density, MaxBlock};
use crate::cmd::{self, Kind};
use crate::link::{Ev, LinkCfg, LinkEnd};
use crate::mem::{REG_SCRATCH, mode_adrs};
use crate::pkt::{Flit, Packet, Rev};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct HostCfg {
    pub rev: Rev,
    pub link: LinkCfg,
    pub cub: u8,
    pub seed: u64,
    /// number of requests to issue
    pub total: usize,
    /// maximum outstanding non-posted requests
    pub window: usize,
    /// request sizes in bytes (multiples of 16 up to 256, or 128 for rev 1.1)
    pub sizes: Vec<usize>,
    pub density: Density,
    pub block: MaxBlock,
    /// number of distinct 16-byte blocks the stream touches (a small pool makes reads hit written data)
    pub pool: usize,
    pub atomics: bool,
    pub mode: bool,
    pub posted: bool,
    /// when not empty, the stream uses exactly these commands (by Table 23 symbol), each in turn at random: one E2E run per command class
    pub only: Vec<&'static str>,
    /// source link ID put in the request tails
    pub slid: u8,
}

impl HostCfg {
    pub fn new(rev: Rev) -> HostCfg {
        HostCfg {
            rev,
            link: LinkCfg::new(rev),
            cub: 1,
            seed: 1,
            total: 200,
            window: 16,
            sizes: vec![16, 32, 48, 64, 80, 96, 112, 128],
            density: Density::G4,
            block: MaxBlock::B64,
            pool: 48,
            atomics: true,
            mode: true,
            posted: true,
            only: Vec::new(),
            slid: 0,
        }
    }
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n.max(1)
    }
}

pub struct Host {
    pub cfg: HostCfg,
    pub link: LinkEnd,
    /// the transmitting logical sub-block of the host (downstream lanes)
    pub phy: crate::phy::Tx,
    rng: Rng,
    pub outstanding: HashMap<u16, Packet>,
    next_tag: u16,
    pub issued: usize,
    pub completed: usize,
    pub errors: usize,
    pub mode_out: bool,
    /// no new request is issued (quiescing before a sleep); `allow` requests are issued although `hold` is set
    pub hold: bool,
    pub allow: u32,
    /// bit n set: a request with CMD n has been issued
    pub issued_codes: u128,
    pool: Vec<u64>,
    gap: u32,
    started: bool,
}

const ATOMICS: &[&str] = &[
    "2ADD8", "ADD16", "P_2ADD8", "P_ADD16", "2ADDS8R", "ADDS16R", "INC8", "P_INC8", "XOR16", "OR16", "NOR16", "AND16", "NAND16", "CASGT8", "CASLT8", "CASGT16", "CASLT16", "CASEQ8",
    "CASZERO16", "EQ16", "EQ8", "BWR", "P_BWR", "BWR8R", "SWAP16",
];

impl Host {
    /// The line bits of one beat the host sends (`k`: 0 idle, 1 PRBS, 2 TS1, 3 FLIT).
    pub fn line(&mut self, k: u8, f: Flit) -> Flit {
        self.phy.beat(k, f)
    }

    pub fn new(cfg: HostCfg) -> Host {
        let mut rng = Rng(cfg.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let bits = match cfg.density {
            Density::G4 => 32,
            Density::G8 => 33,
        };
        let pool = (0..cfg.pool).map(|_| (rng.next() & ((1u64 << bits) - 1)) & !15).collect();
        let link = LinkEnd::new(cfg.link.clone());
        Host { phy: crate::phy::Tx::new(cfg.rev), cfg, link, rng, outstanding: HashMap::new(), next_tag: 0, issued: 0, completed: 0, errors: 0, mode_out: false, hold: false, allow: 0, issued_codes: 0, pool, gap: 0, started: false }
    }

    fn tag(&mut self) -> u16 {
        let modulo: u16 = if self.cfg.rev == Rev::V2_1 { 2048 } else { 512 };
        loop {
            let t = self.next_tag;
            self.next_tag = (self.next_tag + 1) % modulo;
            if !self.outstanding.contains_key(&t) {
                return t;
            }
        }
    }

    fn addr(&mut self) -> u64 {
        let a = self.pool[self.rng.below(self.pool.len())];
        // a random 16-byte start inside the block keeps wrap-around in play
        a ^ ((self.rng.next() & 0xF0) & !15 & (self.cfg.block.bytes() - 1))
    }

    fn payload(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.rng.next() as u8).collect()
    }

    fn make_request(&mut self) -> Packet {
        let rev2 = self.cfg.rev == Rev::V2_1;
        let r = self.rng.below(100);
        let sizes: Vec<usize> = self.cfg.sizes.iter().copied().filter(|s| rev2 || *s <= 128).collect();
        let mut p;
        if !self.cfg.only.is_empty() {
            let mut name = self.cfg.only[self.rng.below(self.cfg.only.len())];
            // one MODE access at a time (a second one is answered with an input-overrun error): a RD16 stands in while one is out
            if name.starts_with("MD_") && self.mode_out {
                name = "RD16";
            }
            let info = cmd::by_name(name);
            p = Packet::new(self.cfg.rev, info.code);
            if name.starts_with("MD_") {
                let start = self.rng.below(24) as u32;
                let size = 1 + self.rng.below((32 - start) as usize) as u32;
                p.set_adrs(mode_adrs(REG_SCRATCH, start, size));
                if name == "MD_WR" {
                    let v = self.rng.next() as u32;
                    p.data[..4].copy_from_slice(&v.to_le_bytes());
                }
            } else {
                p.set_adrs(self.addr());
                if !p.data.is_empty() {
                    p.data = self.payload(p.data.len());
                    if info.atomic && name.contains("BWR") && self.rng.below(2) == 0 {
                        p.data[8..16].copy_from_slice(&0u64.to_le_bytes());
                    }
                }
            }
        } else if self.cfg.mode && !self.mode_out && r < 4 {
            let wr = self.rng.below(2) == 0;
            p = Packet::new(self.cfg.rev, cmd::by_name(if wr { "MD_WR" } else { "MD_RD" }).code);
            let start = self.rng.below(24) as u32;
            let size = 1 + self.rng.below((32 - start) as usize) as u32;
            p.set_adrs(mode_adrs(if self.rng.below(8) == 0 { 0x777 } else { REG_SCRATCH }, start, size));
            if wr {
                let v = self.rng.next() as u32;
                p.data[..4].copy_from_slice(&v.to_le_bytes());
            }
        } else if self.cfg.atomics && r < 30 {
            let cands: Vec<&str> = ATOMICS.iter().copied().filter(|n| (rev2 || cmd::by_name(n).since == 1) && (self.cfg.posted || !n.starts_with("P_"))).collect();
            let name = cands[self.rng.below(cands.len())];
            p = Packet::new(self.cfg.rev, cmd::by_name(name).code);
            p.set_adrs(self.addr());
            if p.data.len() >= 16 {
                p.data = self.payload(16);
                if name.contains("BWR") && self.rng.below(2) == 0 {
                    p.data[8..16].copy_from_slice(&0u64.to_le_bytes());
                }
            }
        } else {
            let sz = sizes[self.rng.below(sizes.len())];
            let kind = self.rng.below(100);
            let (nm, wr) = if kind < 45 {
                (format!("RD{sz}"), false)
            } else if kind < 80 || !self.cfg.posted {
                (format!("WR{sz}"), true)
            } else {
                (format!("P_WR{sz}"), true)
            };
            p = Packet::new(self.cfg.rev, cmd::by_name(&nm).code);
            p.set_adrs(self.addr());
            if wr {
                p.data = self.payload(sz);
                if rev2 && self.rng.below(16) == 0 {
                    p.set_pb(true);
                }
            }
        }
        p.set_cub(self.cfg.cub);
        if rev2 {
            p.set_req_slid(self.cfg.slid);
        }
        let posted = cmd::by_code(p.cmd()).is_some_and(|c| c.posted);
        p.set_tag(if posted { self.rng.below(2048) as u16 & if rev2 { 0x7FF } else { 0x1FF } } else { self.tag() });
        p
    }

    pub fn done(&self) -> bool {
        self.issued >= self.cfg.total && self.outstanding.is_empty()
    }

    /// Book-keeping of one response: an ERROR response counts as an error; any other closes the request of its tag, and a MODE request (not the response type: a defective
    /// cube may answer a write with a MODE WRITE response) frees the single MODE slot.
    pub fn on_response(&mut self, p: &Packet) {
        if p.cmd() == cmd::ERROR {
            self.errors += 1;
        } else if let Some(req) = self.outstanding.remove(&p.tag()) {
            self.completed += 1;
            if cmd::by_code(req.cmd()).is_some_and(|c| c.name.starts_with("MD_")) {
                self.mode_out = false;
            }
        }
    }

    /// One clock: `rx` arrived; returns the FLIT to send.
    pub fn step(&mut self, rx: Flit) -> Flit {
        for e in self.link.rx(rx) {
            match e {
                Ev::Rx(p) => {
                    self.link.release(p.flits() as u32);
                    self.on_response(&p);
                }
                Ev::RxPoisoned(p) => self.link.release(p.flits() as u32),
                _ => {}
            }
        }
        // transaction layer initialization: the initial TRETs go out first ("After the TRET packets are transmitted ... the requester can now start sending")
        if !self.started && self.link.pending_tokens() == 0 && self.link.tokens > 0 {
            self.started = true;
        }
        if !self.started {
        } else if self.gap > 0 {
            self.gap -= 1;
        } else if self.issued < self.cfg.total && (!self.hold || self.allow > 0) && self.outstanding.len() < self.cfg.window && self.link.queued() < 3 && self.link.tokens > 0 {
            if self.hold {
                self.allow -= 1;
            }
            let p = self.make_request();
            let info = cmd::by_code(p.cmd()).unwrap();
            debug_assert_eq!(info.kind, Kind::Request);
            if !info.posted {
                if info.resp == cmd::Resp::MdRd || info.resp == cmd::Resp::MdWr {
                    self.mode_out = true;
                }
                self.outstanding.insert(p.tag(), p.clone());
            }
            self.issued += 1;
            self.issued_codes |= 1u128 << (p.cmd() & 127);
            self.link.send(p);
            self.gap = self.rng.below(4) as u32;
        }
        self.link.tx()
    }
}
