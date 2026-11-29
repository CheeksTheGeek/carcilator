// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! [`ChiRni`]: a pin-level I/O Request Node (ReadOnce, WriteUniquePtl / Full, ReadNoSnp, WriteNoSnpFull, Request Retry, L-credits, link
//! shutdown) on the link layer of [`crate::chi_link`], the Rust twin of `rtl/amba_ref/chi_rni.sv`. It plugs into the nodes of
//! [`crate::chi_nodes`] exactly as the RTL does: `LinkOut` pins out, `LinkIn` pins in.

use crate::chi::op::*;
use crate::chi::*;
use crate::chi_link::*;
use crate::chi_sys::{BASE, HN};
use crate::types::Rng;

type Line = [u64; 8];

#[derive(Clone, Debug)]
pub struct RniCfg {
    pub id: u16,
    pub n_lines: usize,
    /// Lines `own_lo..n_lines` and the two non-snoopable lines above them are written by this node only (and read back and compared).
    pub own_lo: usize,
    pub n_ops: u64,
    pub seed: u64,
    pub issue_pct: u32,
    /// 1: once, after 20 operations, a request flit is sent without an L-credit (LNK-1 at the pins).
    pub fault: u8,
    /// Byte 0 of word 2 of every payload written carries unknown bits (they must read back unchanged).
    pub xdata: bool,
}

#[derive(Clone, Debug)]
struct ROp {
    op: u8,
    line: usize,
    txn: u16,
    flit: Flit,
    store: Option<(u8, Line)>,
    dbid: Option<u16>,
    dbid_src: u16,
    comp: bool,
    wdata_sent: bool,
    beats: u8,
    data: Line,
    xd: Line,
    retry: Option<u8>,
}

pub struct ChiRni {
    cfg: RniCfg,
    rng: Rng,
    pub out: LinkOut,
    ep: Ep,
    cyc: u64,
    op: Option<ROp>,
    txn_ctr: u16,
    grants: [u32; 16],
    exp: Vec<Line>,
    exp_x: Vec<Line>,
    token: u64,
    pub ops_done: u64,
    pub checked: u64,
    pub errors: Vec<String>,
    deact: bool,
    fault_done: bool,
}

impl ChiRni {
    pub fn new(cfg: RniCfg) -> Self {
        let exp = (0..cfg.n_lines + 2)
            .map(|l| {
                let mut v = [0u64; 8];
                for (w, x) in v.iter_mut().enumerate() {
                    *x = 0x1000_0000 + (l * 8 + w) as u64;
                }
                v
            })
            .collect();
        let token = 0x7000_0000 + (u64::from(cfg.id) << 36);
        let cfg_fault = cfg.fault;
        let n_total = cfg.n_lines + 2;
        ChiRni {
            rng: Rng::new(cfg.seed),
            cfg,
            out: LinkOut::default(),
            ep: {
                let mut e = Ep::new(&[Ch::Req, Ch::Rsp, Ch::Dat], &[Ch::Rsp, Ch::Dat], 2);
                if cfg_fault == 1 {
                    e.fault = Some(EpFault::NoCredit(Ch::Req));
                }
                e
            },
            cyc: 0,
            op: None,
            txn_ctr: 0,
            grants: [0; 16],
            exp_x: vec![[0; 8]; n_total],
            exp,
            token,
            ops_done: 0,
            checked: 0,
            errors: Vec::new(),
            deact: false,
            fault_done: false,
        }
    }

    pub fn done(&self) -> bool {
        self.ops_done >= self.cfg.n_ops && self.op.is_none()
    }

    fn own(&self, line: usize) -> bool {
        line >= self.cfg.own_lo
    }

    fn rand_mask(&mut self) -> u8 {
        loop {
            let m = self.rng.below(256) as u8 & self.rng.below(256) as u8;
            if m != 0 && m != 0xFF {
                return m;
            }
        }
    }

    fn tokens(&mut self, mask: u8) -> Line {
        let mut v = [0u64; 8];
        for (w, x) in v.iter_mut().enumerate() {
            if mask >> w & 1 != 0 {
                self.token += 1;
                *x = self.token;
            }
        }
        v
    }

    fn mkreq(&self, op: u8, line: usize, txn: u16) -> Flit {
        let nosnp = matches!(op, READ_NO_SNP | WRITE_NO_SNP_FULL);
        Flit {
            ch: Ch::Req,
            src: self.cfg.id,
            tgt: HN,
            txn,
            opcode: op,
            addr: BASE + (line * 64) as u64,
            size: if op == WRITE_UNIQUE_PTL { 5 } else { 6 },
            allow_retry: true,
            mem_attr: 0b0101,
            snp_attr: !nosnp,
            ..Flit::default()
        }
    }

    fn start(&mut self, op: u8, line: usize, store: Option<(u8, Line)>) {
        let txn = self.txn_ctr;
        self.txn_ctr = (txn + 1) & 0x3FF;
        let mut flit = self.mkreq(op, line, txn);
        if let (WRITE_UNIQUE_PTL, Some((mask, _))) = (op, store) {
            // E.b 2.10.4: DataID = Addr[5:4] of the packet; the upper half of the line is addressed at +0x20
            flit.addr += if mask & 0xF0 != 0 { 0x20 } else { 0 };
        }
        self.ep.send(flit.clone());
        self.op = Some(ROp { op, line, txn, flit, store, dbid: None, dbid_src: HN, comp: false, wdata_sent: false, beats: 0, data: [0; 8], xd: [0; 8], retry: None });
    }

    fn issue(&mut self) {
        let n = self.cfg.n_lines;
        let own = self.cfg.own_lo;
        let r = self.rng.below(100);
        let own_line = |s: &mut Self| own + s.rng.below((n - own) as u64) as usize;
        if r < 35 {
            let line = self.rng.below(n as u64) as usize;
            self.start(READ_ONCE, line, None);
        } else if r < 55 {
            let line = own_line(self);
            let half = if self.rng.pct(50) { 0x0F } else { 0xF0 };
            let mask = self.rand_mask() & half;
            let mask = if mask == 0 { half & 0x11 } else { mask };
            let vals = self.tokens(mask);
            self.exp_write(line, mask, &vals);
            self.start(WRITE_UNIQUE_PTL, line, Some((mask, vals)));
        } else if r < 75 {
            let line = own_line(self);
            let vals = self.tokens(0xFF);
            self.exp_write(line, 0xFF, &vals);
            self.start(WRITE_UNIQUE_FULL, line, Some((0xFF, vals)));
        } else if r < 88 {
            let line = n + self.rng.below(2) as usize;
            self.start(READ_NO_SNP, line, None);
        } else {
            let line = n + self.rng.below(2) as usize;
            let vals = self.tokens(0xFF);
            self.exp_write(line, 0xFF, &vals);
            self.start(WRITE_NO_SNP_FULL, line, Some((0xFF, vals)));
        }
    }

    fn exp_write(&mut self, line: usize, mask: u8, vals: &Line) {
        for w in 0..8 {
            if mask >> w & 1 != 0 {
                self.exp[line][w] = if self.cfg.xdata && w == 2 { vals[w] & !0xFF } else { vals[w] };
                self.exp_x[line][w] = if self.cfg.xdata && w == 2 { 0xFF } else { 0 };
            }
        }
    }

    fn data_flits(&mut self, dbid: u16, tgt: u16) {
        let o = self.op.as_ref().unwrap();
        let (mask, vals) = o.store.unwrap();
        let mut payload = [0u64; 8];
        for w in 0..8 {
            if mask >> w & 1 != 0 {
                payload[w] = vals[w];
            }
        }
        let ids: Vec<(u8, u64)> = if o.op == WRITE_UNIQUE_PTL {
            let upper = mask & 0xF0 != 0;
            let be_words = if upper { mask >> 4 } else { mask & 0xF };
            let mut be = 0u64;
            for w in 0..4 {
                if be_words >> w & 1 != 0 {
                    be |= 0xFFu64 << (w * 8);
                }
            }
            vec![(if upper { 2 } else { 0 }, be)]
        } else {
            vec![(0, 0xFFFF_FFFF), (2, 0xFFFF_FFFF)]
        };
        for (d, be) in ids {
            let h = usize::from(d >> 1) * 4;
            let mut data = [0u64; 4];
            data.copy_from_slice(&payload[h..h + 4]);
            let mut xd = [0u64; 4];
            if self.cfg.xdata && h == 0 && mask >> 2 & 1 != 0 {
                xd[2] = 0xFF;
            }
            if xd[2] != 0 {
                data[2] &= !0xFF;
            }
            self.ep.send(Flit { ch: Ch::Dat, src: self.cfg.id, tgt, txn: dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: d, be, data, xd, ..Flit::default() });
        }
        self.op.as_mut().unwrap().wdata_sent = true;
    }

    fn rsp(&mut self, f: &Flit) {
        match f.opcode {
            PCRD_GRANT => self.grants[usize::from(f.pcrd)] += 1,
            RETRY_ACK => {
                if let Some(o) = self.op.as_mut() {
                    o.retry = Some(f.pcrd);
                }
            }
            COMP | COMP_DBID_RESP | DBID_RESP => {
                let Some(o) = self.op.as_mut() else { return };
                if f.opcode != COMP {
                    o.dbid = Some(f.dbid);
                    o.dbid_src = f.src;
                }
                if f.opcode != DBID_RESP {
                    o.comp = true;
                }
                if matches!(o.op, WRITE_UNIQUE_PTL | WRITE_UNIQUE_FULL | WRITE_NO_SNP_FULL)
                    && !o.wdata_sent
                    && let Some(d) = o.dbid
                {
                    let mut s = o.dbid_src;
                    // fault 3: the write data of a Direct Write-data Transfer goes to the Home instead of the node that sent the DBIDResp (DWT-2)
                    if self.cfg.fault == 3 && !self.fault_done && self.ops_done >= 20 && s != HN {
                        self.fault_done = true;
                        s = HN;
                    }
                    self.data_flits(d, s);
                }
            }
            _ => {}
        }
    }

    fn dat(&mut self, f: &Flit) {
        if f.opcode != COMP_DATA {
            return;
        }
        let Some(o) = self.op.as_mut() else { return };
        let half = usize::from(f.data_id >> 1) * 4;
        o.data[half..half + 4].copy_from_slice(&f.data);
        o.xd[half..half + 4].copy_from_slice(&f.xd);
        o.beats |= 1 << (f.data_id >> 1);
        if o.beats == 0b11 {
            let (line, data, op, xd) = (o.line, o.data, o.op, o.xd);
            if self.own(line) || line >= self.cfg.n_lines {
                self.checked += 1;
                if data != self.exp[line] || xd != self.exp_x[line] {
                    self.errors.push(format!("rn-i {op:#x} read of own line {line}: {data:x?}, expected {:x?}", self.exp[line]));
                }
            }
            self.op = None;
            self.ops_done += 1;
        }
    }

    /// One clock edge: `inp` = the Home's pins of the cycle that ended.
    pub fn clock(&mut self, reset_n: bool, inp: &LinkIn) {
        if !reset_n {
            let cfg = self.cfg.clone();
            *self = ChiRni::new(cfg);
            return;
        }
        self.cyc += 1;
        self.ep.clock(inp, self.deact);
        // receive
        if let Some(f) = self.ep.pop(Ch::Rsp) {
            self.rsp(&f);
        }
        if let Some(f) = self.ep.pop(Ch::Dat) {
            self.dat(&f);
        }
        // operations
        if self.ep.up() && !self.deact {
            if let Some(op) = &self.op
                && let Some(p) = op.retry
                && self.grants[usize::from(p)] > 0
            {
                self.grants[usize::from(p)] -= 1;
                let txn = self.txn_ctr;
                self.txn_ctr = (txn + 1) & 0x3FF;
                let o = self.op.as_mut().unwrap();
                o.retry = None;
                o.txn = txn;
                o.flit.txn = txn;
                o.flit.allow_retry = false;
                o.flit.pcrd = p;
                let f = o.flit.clone();
                self.ep.send(f);
            }
            if let Some(op) = &self.op
                && matches!(op.op, WRITE_UNIQUE_PTL | WRITE_UNIQUE_FULL | WRITE_NO_SNP_FULL)
                && op.wdata_sent
                && op.comp
                && self.ep.drained(Ch::Dat)
            {
                self.op = None;
                self.ops_done += 1;
            }
            if self.op.is_none() && self.ops_done < self.cfg.n_ops && self.rng.pct(self.cfg.issue_pct) {
                self.issue();
            }
        }
        if self.cfg.fault == 1 && !self.fault_done && self.ep.up() && self.ops_done >= 20 && self.op.is_none() && self.ep.drained(Ch::Req) {
            // one request-channel flit more than the credits held: LNK-1 at the pins
            self.fault_done = true;
            self.ep.armed = true;
            for _ in 0..=self.ep.credits(Ch::Req) {
                self.ep.send(Flit { ch: Ch::Req, opcode: 0, ..Flit::default() });
            }
        }
        if self.done() && self.ep.up() && !self.deact && self.ep.tx_idle() && [Ch::Req, Ch::Rsp, Ch::Dat].iter().all(|c| self.ep.credits(*c) == CAP) {
            // shut the transmit direction down: the link layer returns every credit still held with link flits, then drops the request
            self.deact = true;
        }
        self.out = self.ep.out.clone();
    }
}
