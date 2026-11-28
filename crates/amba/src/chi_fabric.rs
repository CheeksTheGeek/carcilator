// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHI at the pins: the RN-I of [`crate::chi_sys`] brought out to a real link (REQ / RSP / DAT flits under L-credits, `LINKACTIVE`
//! handshakes, `LCRDV` pulses), so RTL can be the Request Node.
//!
//! * [`ChiFabric`]: the rest of the system (RN-F caches, HN-F directory with Request Retry, SN-F memory, the golden / single-writer
//!   scoreboard of `chi_sys`) behind the pins of one RN-I interface, plus the pin monitor ([`PinMon`]) that turns what crosses the pins
//!   into [`crate::chi`] checker events (flits, `LCRDV` pulses, `LINKACTIVE` changes) and the sequencing of the whole run: link bring-up,
//!   traffic, drain, link shutdown with credit return, `finish()`. A stuck system (a lost `CompAck` leaves a transaction open for ever) ends
//!   by the model's own stall detector, not by the testbench.
//! * [`ChiRni`]: a pin-level Request Node (ReadOnce, WriteUniquePtl / Full, ReadNoSnp, WriteNoSnpFull, Request Retry, credits, link
//!   shutdown) that is the Rust twin of `rtl/amba_ref/chi_rni.sv`.
//!
//! The pin values passed to `clock` are those of the cycle that ends at the edge (the contract of `types.rs`); what a model drives is
//! registered (`out`). Flits cross as [`crate::chi::Flit`]; the glue packs them with [`crate::chi_pin`].

use std::collections::{HashMap, VecDeque};

use crate::chi::op::*;
use crate::chi::*;
use crate::chi_sys::*;
use crate::types::Rng;

type Line = [u64; 8];

pub const N_CH: usize = 4;

/// One channel of one direction: `FLITPEND`, `FLITV`, the flit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChanOut {
    pub pend: bool,
    pub v: bool,
    pub flit: Flit,
}

/// What the RN-I drives (index = [`Ch`]; only REQ / RSP / DAT are used).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RniOut {
    pub tx: [ChanOut; N_CH],
    /// `RXRSPLCRDV` / `RXDATLCRDV`: credits the RN-I gives the Home.
    pub rx_lcrdv: [bool; N_CH],
    pub txlinkactivereq: bool,
    pub rxlinkactiveack: bool,
    pub txsactive: bool,
}

/// What the fabric (the Home side) drives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FabOut {
    /// `RXRSPFLIT*` / `RXDATFLIT*` of the RN-I.
    pub rx: [ChanOut; N_CH],
    /// `TXREQLCRDV` / `TXRSPLCRDV` / `TXDATLCRDV`: credits the Home gives the RN-I.
    pub tx_lcrdv: [bool; N_CH],
    /// The Home's transmit request towards the RN-I (`RXLINKACTIVEREQ` of the RN-I).
    pub rxlinkactivereq: bool,
    /// The Home's acknowledge of the RN-I's transmit request (`TXLINKACTIVEACK` of the RN-I).
    pub txlinkactiveack: bool,
    pub rxsactive: bool,
}

/// Pin values -> checker events for the one link RN-I (A) <-> Home (B); direction `AtoB` carries REQ.
#[derive(Clone, Debug, Default)]
pub struct PinMon {
    state: [(bool, bool); 2],
    pub flits: u64,
    pub credits: u64,
}

impl PinMon {
    /// The events of one cycle, in causal order: `LINKACTIVE` changes, `LCRDV` pulses, flits.
    pub fn events(&mut self, link: usize, rni: &RniOut, fab: &FabOut) -> Vec<Ev> {
        let mut ev = Vec::new();
        for (d, now) in [(Dir::AtoB, (rni.txlinkactivereq, fab.txlinkactiveack)), (Dir::BtoA, (fab.rxlinkactivereq, rni.rxlinkactiveack))] {
            if self.state[d as usize] != now {
                self.state[d as usize] = now;
                ev.push(Ev::Active { link, dir: d, req: now.0, ack: now.1 });
            }
        }
        for c in Ch::ALL {
            let i = c as usize;
            if fab.tx_lcrdv[i] {
                ev.push(Ev::Lcrd { link, dir: Dir::AtoB, ch: c });
                self.credits += 1;
            }
            if rni.rx_lcrdv[i] {
                ev.push(Ev::Lcrd { link, dir: Dir::BtoA, ch: c });
                self.credits += 1;
            }
        }
        for c in Ch::ALL {
            let i = c as usize;
            if rni.tx[i].v {
                ev.push(Ev::Flit { link, dir: Dir::AtoB, flit: rni.tx[i].flit.clone() });
                self.flits += 1;
            }
            if fab.rx[i].v {
                ev.push(Ev::Flit { link, dir: Dir::BtoA, flit: fab.rx[i].flit.clone() });
                self.flits += 1;
            }
        }
        ev
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fp {
    Run,
    Drain,
    Deact,
    Done,
}

#[derive(Clone, Debug)]
pub struct FabCfg {
    pub sys: ChiSysCfg,
    /// RN-F operations to run (the RN-I's are counted by itself).
    pub ops: u64,
    /// Cycles without progress after which the system is declared stalled.
    pub stall: u64,
}

pub struct ChiFabric {
    cfg: FabCfg,
    pub sys: ChiSystem,
    pub out: FabOut,
    mon: PinMon,
    link: usize,
    phase: Fp,
    cyc: u64,
    up: bool,
    a_up: bool,
    drain: u64,
    last_ops: u64,
    quiet_for: u64,
    idle: u64,
    pub stalled: Option<String>,
    reads: HashMap<u16, (u8, Line)>,
    started: bool,
    finished: bool,
    pub rni_flits: u64,
}

impl ChiFabric {
    pub fn new(mut cfg: FabCfg) -> Self {
        cfg.sys.rni = true;
        cfg.sys.ext_rni = true;
        let link = cfg.sys.n_rnf;
        ChiFabric {
            sys: ChiSystem::new(cfg.sys.clone()),
            cfg,
            out: FabOut::default(),
            mon: PinMon::default(),
            link,
            phase: Fp::Run,
            cyc: 0,
            up: false,
            a_up: false,
            drain: 0,
            last_ops: 0,
            quiet_for: 0,
            idle: 0,
            stalled: None,
            reads: HashMap::new(),
            started: false,
            finished: false,
            rni_flits: 0,
        }
    }

    pub fn done(&self) -> bool {
        self.finished
    }

    /// A one-line state description (debugging aid).
    pub fn describe(&self) -> String {
        format!("phase {:?} up {} a_up {} drain {} quiet_for {} idle {} sys:\n{}", self.phase, self.up, self.a_up, self.drain, self.quiet_for, self.idle, self.sys.dump())
    }

    /// Scoreboard errors plus checker violations.
    pub fn violations(&self) -> usize {
        self.sys.ck.violations.len() + self.sys.errors.len()
    }

    /// One clock edge. `rni` = the RN-I's pins of the cycle that ended; `rtl_done` = the RN-I finished all its operations.
    pub fn clock(&mut self, reset_n: bool, rni: &RniOut, rtl_done: bool) {
        if !reset_n {
            let cfg = self.cfg.clone();
            *self = ChiFabric::new(cfg);
            return;
        }
        self.cyc += 1;
        if !self.started {
            self.started = true;
            self.sys.activate_internal();
        }
        // pin events of the cycle that ended, stamped like the model's own events of this cycle
        let t = self.sys.now + 1;
        let evs = self.mon.events(self.link, rni, &self.out);
        for e in evs {
            self.sys.ck.event(t, e);
        }
        for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
            let i = c as usize;
            if rni.tx[i].v {
                self.rni_flits += 1;
                self.sys.ext_flit_in(rni.tx[i].flit.clone());
            }
        }
        for c in [Ch::Rsp, Ch::Dat] {
            if rni.rx_lcrdv[c as usize] {
                self.sys.ext_credit(c);
            }
        }
        // what the RN-I read: check the data of a completed read against the golden snapshot
        {
            let f = &self.out.rx[Ch::Dat as usize];
            if f.v && f.flit.opcode == COMP_DATA {
                let e = self.reads.entry(f.flit.txn).or_insert((0, [0; 8]));
                let half = usize::from(f.flit.data_id >> 1) * 4;
                e.1[half..half + 4].copy_from_slice(&f.flit.data);
                e.0 |= 1 << (f.flit.data_id >> 1);
                if e.0 == 0b11 {
                    let (txn, data) = (f.flit.txn, e.1);
                    self.reads.remove(&txn);
                    self.sys.ext_check_read(txn, &data);
                }
            }
        }
        // ----- the link handshakes at the Home end
        let mut o = FabOut { rxlinkactivereq: self.out.rxlinkactivereq, txlinkactiveack: self.out.txlinkactiveack, ..FabOut::default() };
        if self.cyc >= 4 && self.phase != Fp::Done {
            if !self.out.rxlinkactivereq && self.phase != Fp::Deact {
                o.rxlinkactivereq = true;
            }
            if rni.txlinkactivereq && !self.out.txlinkactiveack && !self.a_up {
                o.txlinkactiveack = true;
            }
            if rni.txlinkactivereq && self.out.txlinkactiveack {
                self.a_up = true;
            }
            if !rni.txlinkactivereq && self.a_up && self.out.txlinkactiveack {
                o.txlinkactiveack = false;
            }
        }
        if !self.up && self.out.rxlinkactivereq && rni.rxlinkactiveack && self.out.txlinkactiveack && rni.txlinkactivereq {
            self.up = true;
            self.sys.ext_run();
        }
        // ----- the system
        if self.cfg.sys.fault.is_some() && self.sys.now == 2000 {
            self.sys.arm_faults();
        }
        self.sys.step();
        match self.phase {
            Fp::Run => {
                let progress = self.sys.stats.ops + self.rni_flits;
                if progress != self.last_ops {
                    self.last_ops = progress;
                    self.idle = 0;
                } else {
                    self.idle += 1;
                }
                if self.idle > self.cfg.stall && self.stalled.is_none() {
                    self.stalled = Some(format!("no operation completed for {} cycles (RN-F ops {})", self.idle, self.sys.stats.ops));
                    self.phase = Fp::Done;
                } else if self.sys.stats.ops >= self.cfg.ops && rtl_done {
                    self.sys.set_quiesce(true);
                    self.phase = Fp::Drain;
                }
            }
            Fp::Drain => {
                self.drain += 1;
                if self.sys.quiet() {
                    self.quiet_for += 1;
                } else {
                    self.quiet_for = 0;
                }
                if self.quiet_for > 50 {
                    self.phase = Fp::Deact;
                } else if self.drain > 30_000 {
                    self.stalled = Some("the system did not go idle after the traffic stopped".into());
                    self.phase = Fp::Done;
                }
            }
            Fp::Deact => {
                if self.sys.ext_return_credits() && self.out.rxlinkactivereq {
                    o.rxlinkactivereq = false;
                }
                let stop = !rni.txlinkactivereq && !self.out.txlinkactiveack && !self.out.rxlinkactivereq && !rni.rxlinkactiveack;
                if stop && self.cyc > 8 {
                    self.sys.ext_stop();
                    self.sys.deactivate_internal();
                    self.phase = Fp::Done;
                }
            }
            Fp::Done => {}
        }
        if self.phase == Fp::Done && !self.finished {
            self.finished = true;
            self.sys.ck.finish();
        }
        // ----- drive
        let lc = self.sys.ext_lcrd();
        let fl = self.sys.ext_flit_out();
        for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
            o.tx_lcrdv[c as usize] = lc[c as usize];
        }
        for c in [Ch::Rsp, Ch::Dat] {
            if let Some(f) = fl[c as usize].clone() {
                o.rx[c as usize] = ChanOut { pend: true, v: true, flit: f };
            }
        }
        self.out = o;
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the pin-level RN-I (twin of rtl/amba_ref/chi_rni.sv)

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
    retry: Option<u8>,
}

pub struct ChiRni {
    cfg: RniCfg,
    rng: Rng,
    pub out: RniOut,
    cr: [u32; N_CH],
    q: [VecDeque<Flit>; N_CH],
    pending_lcrd: [u32; N_CH],
    tx_run: bool,
    rx_run: bool,
    cyc: u64,
    op: Option<ROp>,
    txn_ctr: u16,
    grants: [u32; 16],
    exp: Vec<Line>,
    token: u64,
    pub ops_done: u64,
    pub checked: u64,
    pub errors: Vec<String>,
    deact: bool,
    fault_done: bool,
    out_fault_budget: u32,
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
        ChiRni {
            rng: Rng::new(cfg.seed),
            cfg,
            out: RniOut::default(),
            cr: [0; N_CH],
            q: Default::default(),
            pending_lcrd: [0; N_CH],
            tx_run: false,
            rx_run: false,
            cyc: 0,
            op: None,
            txn_ctr: 0,
            grants: [0; 16],
            exp,
            token,
            ops_done: 0,
            checked: 0,
            errors: Vec::new(),
            deact: false,
            fault_done: false,
            out_fault_budget: 0,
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
        self.q[Ch::Req as usize].push_back(flit.clone());
        self.op = Some(ROp { op, line, txn, flit, store, dbid: None, dbid_src: HN, comp: false, wdata_sent: false, beats: 0, data: [0; 8], retry: None });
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
                self.exp[line][w] = vals[w];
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
            self.q[Ch::Dat as usize].push_back(Flit { ch: Ch::Dat, src: self.cfg.id, tgt, txn: dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: d, be, data, ..Flit::default() });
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
                    let s = o.dbid_src;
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
        o.beats |= 1 << (f.data_id >> 1);
        if o.beats == 0b11 {
            let (line, data, op) = (o.line, o.data, o.op);
            if self.own(line) || line >= self.cfg.n_lines {
                self.checked += 1;
                if data != self.exp[line] {
                    self.errors.push(format!("rn-i {op:#x} read of own line {line}: {data:x?}, expected {:x?}", self.exp[line]));
                }
            }
            self.op = None;
            self.ops_done += 1;
        }
    }

    /// One clock edge: `fab` = the Home's pins of the cycle that ended.
    pub fn clock(&mut self, reset_n: bool, fab: &FabOut) {
        if !reset_n {
            let cfg = self.cfg.clone();
            *self = ChiRni::new(cfg);
            return;
        }
        self.cyc += 1;
        // receive
        for c in [Ch::Rsp, Ch::Dat] {
            let ch = &fab.rx[c as usize];
            if ch.v {
                if ch.flit.opcode != 0 {
                    self.pending_lcrd[c as usize] += 1;
                }
                match c {
                    Ch::Rsp => self.rsp(&ch.flit.clone()),
                    _ => self.dat(&ch.flit.clone()),
                }
            }
        }
        for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
            if fab.tx_lcrdv[c as usize] {
                self.cr[c as usize] += 1;
            }
        }
        // the link
        let prev = self.out.clone();
        let mut o = RniOut { txlinkactivereq: prev.txlinkactivereq, rxlinkactiveack: prev.rxlinkactiveack, ..RniOut::default() };
        if self.cyc == 2 {
            o.txlinkactivereq = true;
        }
        if prev.txlinkactivereq && fab.txlinkactiveack {
            self.tx_run = true;
        }
        if fab.rxlinkactivereq && !prev.rxlinkactiveack && !self.rx_run {
            o.rxlinkactiveack = true;
        }
        if fab.rxlinkactivereq && prev.rxlinkactiveack && !self.rx_run {
            self.rx_run = true;
            self.pending_lcrd[Ch::Rsp as usize] = CAP;
            self.pending_lcrd[Ch::Dat as usize] = CAP;
        }
        if !fab.rxlinkactivereq && self.rx_run {
            o.rxlinkactiveack = false;
        }
        // operations
        if self.tx_run && !self.deact {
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
                self.q[Ch::Req as usize].push_back(f);
            }
            if let Some(op) = &self.op
                && matches!(op.op, WRITE_UNIQUE_PTL | WRITE_UNIQUE_FULL | WRITE_NO_SNP_FULL)
                && op.wdata_sent
                && op.comp
                && self.q[Ch::Dat as usize].is_empty()
            {
                self.op = None;
                self.ops_done += 1;
            }
            if self.op.is_none() && self.ops_done < self.cfg.n_ops && self.rx_run && self.rng.pct(self.cfg.issue_pct) {
                self.issue();
            }
        }
        if self.cfg.fault == 1 && !self.fault_done && self.tx_run && self.ops_done >= 20 && self.op.is_none() && self.q[Ch::Req as usize].is_empty() {
            // one request-channel link flit more than the credits held: LNK-1 at the pins (the node then has no credit left and stalls)
            self.fault_done = true;
            self.out_fault_budget = 1;
            for _ in 0..=self.cr[Ch::Req as usize] {
                self.q[Ch::Req as usize].push_back(Flit { ch: Ch::Req, opcode: 0, ..Flit::default() });
            }
        }
        if self.done() && self.tx_run && !self.deact && self.q.iter().all(VecDeque::is_empty) && [Ch::Req, Ch::Rsp, Ch::Dat].iter().all(|c| self.cr[*c as usize] == CAP) {
            // shut the transmit direction down: return every credit still held with link flits, then drop the request
            self.deact = true;
        }
        if self.deact {
            for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
                let i = c as usize;
                let want = self.cr[i] as usize;
                if self.q[i].len() < want {
                    self.q[i].push_back(Flit { ch: c, opcode: 0, ..Flit::default() });
                }
            }
        }
        // send: one flit per channel per cycle, with a credit (a credit received this cycle is usable from the next)
        for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
            let i = c as usize;
            let nocredit = c == Ch::Req && self.fault_done && self.cr[i] == 0 && !self.q[i].is_empty() && self.cfg.fault == 1 && self.out_fault_budget > 0;
            if self.tx_run && (self.cr[i] > 0 || nocredit) && !self.q[i].is_empty() {
                let f = self.q[i].pop_front().unwrap();
                if nocredit {
                    self.out_fault_budget -= 1;
                }
                self.cr[i] = self.cr[i].saturating_sub(1);
                o.tx[i] = ChanOut { pend: true, v: true, flit: f };
            }
        }
        if self.deact && self.cr == [0; N_CH] && self.q.iter().all(VecDeque::is_empty) && o.tx.iter().all(|c| !c.v) {
            o.txlinkactivereq = false;
        }
        for c in [Ch::Rsp, Ch::Dat] {
            let i = c as usize;
            if self.pending_lcrd[i] > 0 && self.rx_run {
                self.pending_lcrd[i] -= 1;
                o.rx_lcrdv[i] = true;
            }
        }
        self.out = o;
    }
}
