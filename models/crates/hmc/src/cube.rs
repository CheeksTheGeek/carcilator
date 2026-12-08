// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A single cube: link slave and master (`LinkEnd`), request decode and execution (address map, memory, atomics, MODE registers) and the response generation of
//! HMC 2.1 "Transaction Layer" / "Request Commands" / "Response Commands". Requests execute in arrival order; the response of a request leaves `latency` clocks later
//! (`+ vault % 4` clocks so that responses of different vaults can overtake each other: "responses can generally be returned in a different order").

use crate::addr::{Density, Map, MaxBlock};
use crate::atomic;
use crate::cmd::{self, Kind, Resp, errstat};
use crate::link::{Ev, LinkCfg, LinkEnd};
use crate::mem::{self, Mem, Regs};
use crate::pkt::{Flit, Packet, Rev};
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct CubeCfg {
    pub rev: Rev,
    pub cube_id: u8,
    pub density: Density,
    pub block: MaxBlock,
    pub latency: u64,
    pub link: LinkCfg,
    /// link number placed in link-specific ERRSTAT codes
    pub link_no: u8,
}

impl CubeCfg {
    pub fn new(rev: Rev) -> CubeCfg {
        CubeCfg { rev, cube_id: 1, density: Density::G4, block: MaxBlock::B64, latency: 12, link: LinkCfg::new(rev), link_no: 0 }
    }
}

pub struct Cube {
    pub cfg: CubeCfg,
    pub link: LinkEnd,
    /// the transmitting logical sub-block of the cube (upstream lanes)
    pub phy: crate::phy::Tx,
    pub mem: Mem,
    pub regs: Regs,
    pending: VecDeque<(u64, Packet)>,
    cycle: u64,
    mode_busy: bool,
    pub executed: u64,
    /// the vault / bank of the last executed request (observation for the address check)
    pub last_vault: u8,
    pub last_bank: u8,
    /// fault injection: drop the response with this index (0-based, counting every response the cube queues)
    pub fault_drop: Option<usize>,
    queued: usize,
}

impl Cube {
    /// The line bits of one beat the cube sends (`k`: 0 idle, 1 PRBS, 2 TS1, 3 FLIT).
    pub fn line(&mut self, k: u8, f: Flit) -> Flit {
        self.phy.beat(k, f)
    }

    pub fn new(cfg: CubeCfg) -> Cube {
        let mut regs = Regs::new(cfg.cube_id);
        // the Address Configuration register comes up with the configured maximum block size and density (the model's `cfg` must not be ignored by `map()`)
        regs.addr_cfg = (match cfg.block {
            MaxBlock::B32 => 0,
            MaxBlock::B64 => 1,
            MaxBlock::B128 => 2,
            MaxBlock::B256 => 3,
        }) | if cfg.density == Density::G8 { 4 } else { 0 };
        let link = LinkEnd::new(cfg.link.clone());
        Cube { phy: crate::phy::Tx::new(cfg.rev), cfg, link, mem: Mem::default(), regs, pending: VecDeque::new(), cycle: 0, mode_busy: false, executed: 0, last_vault: 0, last_bank: 0, fault_drop: None, queued: 0 }
    }

    /// The address map selected by the Address Configuration register.
    pub fn map(&self) -> Map {
        let c = self.regs.addr_cfg;
        let block = match c & 3 {
            0 => MaxBlock::B32,
            1 => MaxBlock::B64,
            2 => MaxBlock::B128,
            _ => MaxBlock::B256,
        };
        let density = if c & 4 != 0 { Density::G8 } else { self.cfg.density };
        let user = if c & 8 != 0 { Some((((c >> 8) & 31), ((c >> 16) & 31))) } else { None };
        Map { density, block, user }
    }

    fn response(&self, req: &Packet, code: u8) -> Packet {
        let mut r = Packet::new(self.cfg.rev, code);
        r.set_tag(req.tag());
        r.set_cub(self.cfg.cube_id);
        if self.cfg.rev == Rev::V2_1 {
            r.set_rsp_slid(req.req_slid());
        }
        r
    }

    fn err_response(&self, code: u8, st: u8, tag: u16) -> Packet {
        let mut r = Packet::new(self.cfg.rev, code);
        r.set_tag(tag);
        r.set_cub(self.cfg.cube_id);
        r.set_errstat(st);
        r
    }

    fn queue(&mut self, vault: u8, r: Packet) {
        self.queued += 1;
        if self.fault_drop == Some(self.queued - 1) {
            return;
        }
        self.pending.push_back((self.cycle + self.cfg.latency + (vault % 4) as u64, r));
    }

    /// Execute one request packet (the link slave forwarded it).
    fn handle(&mut self, p: Packet) {
        let info = cmd::by_code(p.cmd()).filter(|c| c.kind == Kind::Request && c.since <= if self.cfg.rev == Rev::V1_1 { 1 } else { 2 });
        let map = self.map();
        let dec = map.decode(p.adrs());
        self.last_vault = dec.vault;
        self.last_bank = dec.bank;
        self.executed += 1;
        let Some(info) = info else {
            // invalid command: a write response with ERRSTAT 0x30 carrying the request's tag
            let mut r = self.response(&p, cmd::WR_RS);
            r.set_errstat(errstat::INVALID_CMD);
            self.queue(dec.vault, r);
            return;
        };
        if p.flits() != info.lng as usize || p.lng() != info.lng {
            let mut r = self.response(&p, cmd::WR_RS);
            r.set_errstat(errstat::INVALID_LENGTH);
            self.queue(dec.vault, r);
            return;
        }
        if p.cub() != self.cfg.cube_id {
            let mut r = self.response(&p, cmd::WR_RS);
            r.set_errstat(errstat::NONEXISTENT_CUBE);
            self.queue(dec.vault, r);
            return;
        }
        let is_mode = p.cmd() == cmd::by_name("MD_RD").code || p.cmd() == cmd::by_name("MD_WR").code;
        if is_mode {
            if self.mode_busy {
                // "has issued a MODE CMD before the previous MODE CMD has returned a response": input buffer overrun, fatal
                let r = self.err_response(cmd::ERROR, errstat::INPUT_OVERRUN + self.cfg.link_no, self.cfg.cube_id as u16);
                self.queue(dec.vault, r);
                return;
            }
            self.mode_busy = true;
            let (reg, start, size) = mem::mode_fields(p.adrs());
            if p.cmd() == cmd::by_name("MD_RD").code {
                let mut r = self.response(&p, cmd::MD_RD_RS);
                r.data = vec![0; 16];
                if Regs::exists(reg) {
                    let m = if size >= 32 { u32::MAX } else { (1u32 << size) - 1 };
                    let v = (self.regs.read(reg) >> start) & m;
                    r.data[..4].copy_from_slice(&v.to_le_bytes());
                }
                self.queue(dec.vault, r);
            } else {
                let v = u32::from_le_bytes(p.data[..4].try_into().unwrap());
                if Regs::exists(reg) {
                    self.regs.write(reg, start, size, v);
                    self.apply_link_regs();
                }
                let r = self.response(&p, cmd::MD_WR_RS);
                self.queue(dec.vault, r);
            }
            return;
        }
        let bytes = info.data as usize;
        let name = info.name;
        if info.atomic {
            let blk = map.blocks(p.adrs() & !15, 16)[0];
            let (m, poisoned) = self.mem.read(blk);
            if poisoned {
                // "The atomic operation will not be executed, and the ERRSTAT will indicate poisoned data"
                self.finish_atomic(&p, info.resp, None, errstat::POISONED_DATA, dec.vault);
                return;
            }
            let o = atomic::execute(name, m, &p.data, p.adrs());
            if o.writes {
                self.mem.write(blk, o.block);
            }
            self.finish_atomic(&p, info.resp, Some(o), 0, dec.vault);
            return;
        }
        let blocks = map.blocks(p.adrs(), bytes);
        match info.resp {
            Resp::Rd => {
                let mut data = Vec::with_capacity(bytes);
                let mut pois = false;
                for b in &blocks {
                    let (d, pz) = self.mem.read(*b);
                    pois |= pz;
                    data.extend_from_slice(&d);
                }
                let mut r = self.response(&p, cmd::RD_RS);
                r.data = data;
                r.set_lng(1 + (bytes / 16) as u8);
                if pois {
                    r.set_errstat(errstat::POISONED_DATA);
                }
                self.queue(dec.vault, r);
            }
            Resp::Wr | Resp::None => {
                // writes (posted or not)
                for (i, b) in blocks.iter().enumerate() {
                    if p.pb() && i % 2 == 0 {
                        self.mem.poison(*b);
                    } else {
                        self.mem.write(*b, p.data[16 * i..16 * i + 16].try_into().unwrap());
                    }
                }
                if info.resp == Resp::Wr {
                    let r = self.response(&p, cmd::WR_RS);
                    self.queue(dec.vault, r);
                }
            }
            _ => unreachable!("mode commands are handled above"),
        }
    }

    fn finish_atomic(&mut self, p: &Packet, resp: Resp, o: Option<atomic::Outcome>, st: u8, vault: u8) {
        match resp {
            Resp::None => {
                if st != 0 {
                    // a posted atomic that fails reports with an unsolicited error response
                    let r = self.err_response(cmd::ERROR, st, self.cfg.cube_id as u16);
                    self.queue(vault, r);
                }
            }
            Resp::Wr => {
                let mut r = self.response(p, cmd::WR_RS);
                r.set_errstat(st);
                r.set_af(o.as_ref().is_some_and(|o| o.af));
                self.queue(vault, r);
            }
            _ => {
                let mut r = self.response(p, cmd::RD_RS);
                r.data = o.as_ref().map(|o| o.resp.clone()).unwrap_or_else(|| vec![0; 16]);
                if r.data.is_empty() {
                    r.data = vec![0; 16];
                }
                r.set_lng(2);
                r.set_errstat(st);
                r.set_af(o.as_ref().is_some_and(|o| o.af));
                self.queue(vault, r);
            }
        }
    }

    /// Execute a request immediately (no latency) and return its response, if any: the functional reference of the checker (`chk`).
    pub fn execute_golden(&mut self, p: Packet) -> Option<Packet> {
        if p.is_response() || p.is_flow() {
            let mut r = Packet::new(self.cfg.rev, cmd::WR_RS);
            r.set_tag(p.tag());
            r.set_cub(self.cfg.cube_id);
            r.set_errstat(errstat::INVALID_CMD);
            return Some(r);
        }
        self.handle(p);
        self.mode_busy = false;
        self.pending.drain(..).next().map(|(_, r)| r)
    }

    fn apply_link_regs(&mut self) {
        let v = self.regs.link_retry;
        self.link.cfg.irtry_tx = (v & 31).max(1);
        self.link.cfg.irtry_rx = ((v >> 8) & 31).max(1);
    }

    /// One clock: `rx` is the FLIT that arrived; returns the FLIT to send.
    pub fn step(&mut self, rx: Flit) -> Flit {
        self.cycle += 1;
        for e in self.link.rx(rx) {
            match e {
                Ev::Rx(p) => {
                    self.link.release(p.flits() as u32);
                    if p.is_response() || p.is_flow() {
                        // a response command in a request packet: invalid command
                        let mut r = Packet::new(self.cfg.rev, cmd::WR_RS);
                        r.set_tag(p.tag());
                        r.set_cub(self.cfg.cube_id);
                        r.set_errstat(errstat::INVALID_CMD);
                        self.queue(0, r);
                    } else {
                        self.handle(p);
                    }
                }
                Ev::RxPoisoned(p) => self.link.release(p.flits() as u32),
                _ => {}
            }
        }
        // responses whose latency elapsed, earliest ready time first
        while let Some(i) = self.pending.iter().enumerate().filter(|(_, (t, _))| *t <= self.cycle).min_by_key(|(_, (t, _))| *t).map(|(i, _)| i) {
            let (_, r) = self.pending.remove(i).unwrap();
            if r.cmd() == cmd::MD_RD_RS || r.cmd() == cmd::MD_WR_RS {
                self.mode_busy = false;
            }
            self.link.send(r);
        }
        self.link.tx()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{REG_SCRATCH, mode_adrs};

    fn run(c: &mut Cube, h: &mut LinkEnd, reqs: Vec<Packet>, n: usize) -> Vec<Packet> {
        for r in reqs {
            h.send(r);
        }
        let mut got = vec![];
        let (mut wh, mut wc) = (0u128, 0u128);
        for _ in 0..n {
            let (rh, rc) = (wc, wh);
            for e in h.rx(rh) {
                if let Ev::Rx(p) = e {
                    h.release(p.flits() as u32);
                    got.push(p);
                }
            }
            wc = c.step(rc);
            wh = h.tx();
        }
        got
    }

    fn rq(name: &str, tag: u16, adrs: u64, data: Vec<u8>) -> Packet {
        let mut p = Packet::new(Rev::V2_1, cmd::by_name(name).code);
        p.set_tag(tag);
        p.set_adrs(adrs);
        p.set_cub(1);
        if !data.is_empty() {
            p.data = data;
        }
        p
    }

    fn setup() -> (Cube, LinkEnd) {
        let c = Cube::new(CubeCfg::new(Rev::V2_1));
        let h = LinkEnd::new(LinkCfg::new(Rev::V2_1));
        (c, h)
    }

    #[test]
    fn write_then_read_returns_the_data() {
        let (mut c, mut h) = setup();
        let d: Vec<u8> = (0..64).map(|i| i as u8 ^ 0x5A).collect();
        let g = run(&mut c, &mut h, vec![rq("WR64", 1, 0x4000, d.clone()), rq("RD64", 2, 0x4000, vec![])], 400);
        assert_eq!(g.len(), 2);
        let w = g.iter().find(|p| p.tag() == 1).unwrap();
        assert_eq!((w.cmd(), w.errstat(), w.lng()), (cmd::WR_RS, 0, 1));
        let r = g.iter().find(|p| p.tag() == 2).unwrap();
        assert_eq!((r.cmd(), r.lng()), (cmd::RD_RS, 5));
        assert_eq!(r.data, d);
        assert_eq!(r.cub(), 1);
    }

    #[test]
    fn invalid_command_length_and_cube_are_answered_with_errstat() {
        let (mut c, mut h) = setup();
        let mut bad_len = rq("RD16", 5, 0, vec![]);
        bad_len.data = vec![0; 16];
        bad_len.set_lng(2);
        let mut bad_cub = rq("RD16", 6, 0, vec![]);
        bad_cub.set_cub(6);
        let mut bad_cmd = Packet::new(Rev::V2_1, cmd::by_name("RD16").code);
        bad_cmd.set_cmd(0x20); // reserved
        bad_cmd.set_tag(7);
        bad_cmd.set_cub(1);
        let g = run(&mut c, &mut h, vec![bad_len, bad_cub, bad_cmd], 400);
        let st = |t: u16| g.iter().find(|p| p.tag() == t).map(|p| (p.cmd(), p.errstat()));
        assert_eq!(st(5), Some((cmd::WR_RS, errstat::INVALID_LENGTH)));
        assert_eq!(st(6), Some((cmd::WR_RS, errstat::NONEXISTENT_CUBE)));
        assert_eq!(st(7), Some((cmd::WR_RS, errstat::INVALID_CMD)));
    }

    #[test]
    fn mode_registers_and_nonexistent_registers() {
        let (mut c, mut h) = setup();
        let mut w = rq("MD_WR", 1, mode_adrs(REG_SCRATCH, 4, 8), vec![]);
        w.data[..4].copy_from_slice(&0xABu32.to_le_bytes());
        let r = rq("MD_RD", 2, mode_adrs(REG_SCRATCH, 0, 32), vec![]);
        let g = run(&mut c, &mut h, vec![w], 200);
        assert_eq!(g[0].cmd(), cmd::MD_WR_RS);
        let g = run(&mut c, &mut h, vec![r], 200);
        assert_eq!(g[0].cmd(), cmd::MD_RD_RS);
        assert_eq!(u32::from_le_bytes(g[0].data[..4].try_into().unwrap()), 0xAB0);
        let g = run(&mut c, &mut h, vec![rq("MD_RD", 3, mode_adrs(0x12345, 0, 32), vec![])], 200);
        assert_eq!((u32::from_le_bytes(g[0].data[..4].try_into().unwrap()), g[0].errstat(), g[0].dinv()), (0, 0, false));
    }

    #[test]
    fn poisoned_write_marks_alternate_blocks() {
        let (mut c, mut h) = setup();
        let mut w = rq("WR64", 1, 0x800, (0..64).collect());
        w.set_pb(true);
        let g = run(&mut c, &mut h, vec![w, rq("RD64", 2, 0x800, vec![])], 400);
        let r = g.iter().find(|p| p.tag() == 2).unwrap();
        assert_eq!(r.errstat(), errstat::POISONED_DATA);
        assert!(!r.dinv());
        assert_eq!(&r.data[16..32], &(16..32).collect::<Vec<u8>>()[..]);
        assert_eq!(&r.data[..16], &[0u8; 16]);
        // a later write clears the poison
        let g = run(&mut c, &mut h, vec![rq("WR16", 3, 0x800, vec![9; 16]), rq("RD16", 4, 0x800, vec![])], 400);
        assert_eq!(g.iter().find(|p| p.tag() == 4).unwrap().errstat(), 0);
    }

    #[test]
    fn atomic_responses_follow_table_23() {
        let (mut c, mut h) = setup();
        let mut pay = vec![0u8; 16];
        pay[..8].copy_from_slice(&5u64.to_le_bytes());
        let g = run(&mut c, &mut h, vec![rq("2ADDS8R", 1, 0x100, pay.clone()), rq("INC8", 2, 0x100, vec![]), rq("EQ16", 3, 0x100, vec![0; 16])], 500);
        let a = g.iter().find(|p| p.tag() == 1).unwrap();
        assert_eq!((a.cmd(), a.lng(), a.af()), (cmd::RD_RS, 2, false));
        let b = g.iter().find(|p| p.tag() == 2).unwrap();
        assert_eq!((b.cmd(), b.lng()), (cmd::WR_RS, 1));
        let e = g.iter().find(|p| p.tag() == 3).unwrap();
        assert_eq!(e.cmd(), cmd::WR_RS);
        // memory is 5 + 1 in the low half: EQ16 with zeros is false
        assert!(!e.af());
        let g = run(&mut c, &mut h, vec![rq("RD16", 4, 0x100, vec![])], 200);
        assert_eq!(u64::from_le_bytes(g[0].data[..8].try_into().unwrap()), 6);
    }

    #[test]
    fn posted_writes_have_no_response_and_responses_can_overtake() {
        let (mut c, mut h) = setup();
        let g = run(&mut c, &mut h, vec![rq("P_WR16", 1, 0x10, vec![3; 16])], 300);
        assert!(g.is_empty());
        // different vaults: tag 1 -> vault 3 (+3 clocks), tag 2 -> vault 0
        let m = c.map();
        let a3 = (3u64) << m.block.vault_lsb();
        let g = run(&mut c, &mut h, vec![rq("RD16", 1, a3, vec![]), rq("RD16", 2, 0, vec![])], 300);
        assert_eq!(g.iter().map(|p| p.tag()).collect::<Vec<_>>(), vec![2, 1]);
    }

    #[test]
    fn configured_block_and_density_select_the_map() {
        // HMC 2.1 Table 11 (8 GB, 128-byte maximum block): Vault[0] = ADRS[7], Bank[0] = ADRS[12], Bank[3] = ADRS[15]
        let mut cfg = CubeCfg::new(Rev::V2_1);
        cfg.density = Density::G8;
        cfg.block = MaxBlock::B128;
        let m = Cube::new(cfg).map();
        assert_eq!((m.density, m.block), (Density::G8, MaxBlock::B128));
        let d = m.decode((5u64 << 7) | (9u64 << 12));
        assert_eq!((d.vault, d.bank), (5, 9));
    }
}
