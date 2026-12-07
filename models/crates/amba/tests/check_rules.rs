// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per checker rule. Each scenario is a legal trace (`mutate = false`: must give zero violations) plus exactly one
//! mutation (`mutate = true`: must trigger the named rule). The coverage gate at the bottom fails if a `Rule` has no scenario, if a
//! catalogue row (`docs/ref/axi/rules.md`) has no `Rule` or the reverse, or if a "not passively checkable" row has no reason.

#![allow(clippy::type_complexity, clippy::field_reassign_with_default)]

use amba::addr;
use amba::check::{Checker, Rule};
use amba::*;

struct Tb {
    ck: Checker,
    m: MgrSig,
    s: SubSig,
    x: Xf,
}

fn rq(id: u32, addr: u64, len: u8, size: u8, burst: u8) -> Req {
    Req { id, addr, len, size, burst, ..Default::default() }
}

impl Tb {
    /// Reset for two cycles, then one idle cycle.
    fn new(cfg: Cfg) -> Tb {
        let mut t = Tb { ck: Checker::new(cfg), m: MgrSig::default(), s: SubSig::default(), x: Xf::default() };
        t.ck.sample(false, &t.m, &t.s, &t.x);
        t.ck.sample(false, &t.m, &t.s, &t.x);
        t.tick();
        t
    }
    fn tick(&mut self) {
        self.ck.sample(true, &self.m, &self.s, &self.x);
    }
    fn idle(&mut self, n: u32) {
        for _ in 0..n {
            self.tick();
        }
    }
    /// A handshake on AW, then back to idle.
    fn aw(&mut self, r: &Req) {
        self.m.awvalid = true;
        self.m.aw = r.clone();
        self.s.awready = true;
        self.tick();
        self.m.awvalid = false;
        self.s.awready = false;
    }
    fn ar(&mut self, r: &Req) {
        self.m.arvalid = true;
        self.m.ar = r.clone();
        self.s.arready = true;
        self.tick();
        self.m.arvalid = false;
        self.s.arready = false;
    }
    fn w(&mut self, b: &WBeat) {
        self.m.wvalid = true;
        self.m.w = b.clone();
        self.s.wready = true;
        self.tick();
        self.m.wvalid = false;
        self.s.wready = false;
    }
    fn b(&mut self, id: u32, resp: u8) {
        self.b_full(BResp { id, resp, ..Default::default() });
    }
    fn b_full(&mut self, b: BResp) {
        self.s.bvalid = true;
        self.s.b = b;
        self.m.bready = true;
        self.tick();
        self.s.bvalid = false;
        self.m.bready = false;
    }
    fn r(&mut self, beat: &RBeat) {
        self.s.rvalid = true;
        self.s.r = beat.clone();
        self.m.rready = true;
        self.tick();
        self.s.rvalid = false;
        self.m.rready = false;
    }
    fn bus(&self) -> usize {
        self.ck.cfg().data_bytes
    }
    /// Legal write data beats for `r` (full strobes on the active lanes, WID in AXI3).
    fn wbeats(&self, r: &Req) -> Vec<WBeat> {
        let bus = self.bus();
        let atomic = self.ck.cfg().atomics && addr::decode_atop(r.atop).is_atomic();
        let lanes = if atomic { addr::atomic_w_lanes(r, bus) } else { addr::req_lanes(r, bus) };
        let n = lanes.len();
        lanes
            .into_iter()
            .enumerate()
            .map(|(i, (lo, hi))| {
                let mut data = vec![0u8; bus];
                (lo..=hi).for_each(|l| data[l] = (l as u8) ^ 0x5a);
                WBeat { id: if self.ck.cfg().proto == Proto::Axi3 { r.id } else { 0 }, data, strb: addr::lane_mask(lo, hi), last: i + 1 == n, user: 0 }
            })
            .collect()
    }
    fn rbeats(&self, r: &Req) -> Vec<RBeat> {
        let n = r.beats() as usize;
        (0..n).map(|i| RBeat { id: r.id, data: vec![0; self.bus()], resp: OKAY, last: i + 1 == n, user: 0, idunq: r.idunq }).collect()
    }
    fn wburst(&mut self, r: &Req) {
        for b in self.wbeats(r) {
            self.w(&b);
        }
    }
    fn rburst(&mut self, r: &Req) {
        for b in self.rbeats(r) {
            self.r(&b);
        }
    }
    /// A full legal write: AW, data, B.
    fn write(&mut self, r: &Req) {
        self.aw(r);
        self.wburst(r);
        self.b_full(BResp { id: r.id, resp: OKAY, idunq: r.idunq, ..Default::default() });
    }
    fn read(&mut self, r: &Req) {
        self.ar(r);
        self.rburst(r);
    }
    /// A full legal atomic: AW, data, R beats (Load/Swap/Compare), B.
    fn atomic(&mut self, r: &Req) {
        let a = addr::decode_atop(r.atop);
        self.aw(r);
        self.wburst(r);
        let n = addr::atomic_read_beats(a, r) as usize;
        for i in 0..n {
            self.r(&RBeat { id: r.id, data: vec![0; self.bus()], resp: OKAY, last: i + 1 == n, user: 0, idunq: r.idunq });
        }
        self.b(r.id, OKAY);
    }
}

type Scenario = fn(bool) -> Checker;

fn a4() -> Cfg {
    Cfg::axi4(8)
}

fn ex(r: Req) -> Req {
    Req { lock: 1, ..r }
}

fn swap(id: u32, addr: u64) -> Req {
    Req { atop: 0x30, ..rq(id, addr, 0, 3, INCR) }
}

fn scenarios() -> Vec<(Rule, Scenario)> {
    use Rule::*;
    let mut v: Vec<(Rule, Scenario)> = Vec::new();
    v.push((ValidLowInReset, |m| {
        let mut ck = Checker::new(a4());
        let mut mm = MgrSig::default();
        mm.awvalid = m;
        ck.sample(false, &mm, &SubSig::default(), &Xf::default());
        ck
    }));
    v.push((ValidAfterResetEdge, |m| {
        let mut ck = Checker::new(a4());
        ck.sample(false, &MgrSig::default(), &SubSig::default(), &Xf::default());
        let mut s = SubSig::default();
        s.rvalid = m;
        ck.sample(true, &MgrSig::default(), &s, &Xf::default());
        ck
    }));
    v.push((ValidDrop, |m| {
        let mut t = Tb::new(a4());
        t.m.awvalid = true;
        t.m.aw = rq(1, 0x100, 0, 3, INCR);
        t.tick();
        if !m {
            t.s.awready = true;
        } else {
            t.m.awvalid = false;
        }
        t.tick();
        t.ck
    }));
    v.push((PayloadStable, |m| {
        let mut t = Tb::new(a4());
        t.m.awvalid = true;
        t.m.aw = rq(1, 0x100, 0, 3, INCR);
        t.tick();
        if m {
            t.m.aw.addr = 0x108;
        }
        t.s.awready = true;
        t.tick();
        t.ck
    }));
    v.push((XValid, |m| {
        let mut t = Tb::new(a4());
        t.x.b.valid = m;
        t.tick();
        t.ck
    }));
    v.push((XReady, |m| {
        let mut t = Tb::new(a4());
        t.m.arvalid = true;
        t.m.ar = rq(1, 0, 0, 3, INCR);
        t.x.ar.ready = m;
        t.tick();
        t.s.arready = true;
        t.x.ar.ready = false;
        t.tick();
        t.ck
    }));
    v.push((XPayload, |m| {
        let mut t = Tb::new(a4());
        t.m.arvalid = true;
        t.m.ar = rq(1, 0, 0, 3, INCR);
        t.x.ar.ctl = m;
        t.s.arready = true;
        t.tick();
        t.ck
    }));
    v.push((XData, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0, 0, 3, INCR);
        t.aw(&r);
        t.x.w.data = m;
        t.m.wvalid = true;
        t.m.w = t.wbeats(&r).remove(0);
        t.s.wready = true;
        t.tick();
        t.ck
    }));
    v.push((BurstReserved, |m| {
        let mut t = Tb::new(a4());
        t.ar(&rq(1, 0x100, 0, 3, if m { 3 } else { INCR }));
        t.ck
    }));
    v.push((SizeExceedsBus, |m| {
        let mut t = Tb::new(a4());
        t.ar(&rq(1, 0x100, 0, if m { 4 } else { 3 }, INCR));
        t.ck
    }));
    v.push((WrapLen, |m| {
        let mut t = Tb::new(a4());
        t.ar(&rq(1, 0x1000, if m { 2 } else { 3 }, 3, WRAP));
        t.ck
    }));
    v.push((WrapAlign, |m| {
        let mut t = Tb::new(a4());
        t.ar(&rq(1, if m { 0x1004 } else { 0x1008 }, 3, 3, WRAP));
        t.ck
    }));
    v.push((Axi3LenField, |m| {
        let mut t = Tb::new(Cfg::axi3(8));
        t.ar(&rq(1, 0x100, if m { 0x10 } else { 0x0f }, 3, INCR));
        t.ck
    }));
    v.push((FixedLen, |m| {
        let mut t = Tb::new(a4());
        t.ar(&rq(1, 0x100, if m { 16 } else { 15 }, 3, FIXED));
        t.ck
    }));
    v.push((Cross4K, |m| {
        let mut t = Tb::new(a4());
        t.ar(&rq(1, if m { 0xff8 } else { 0xff0 }, 1, 3, INCR));
        t.ck
    }));
    v.push((Axi3LockReserved, |m| {
        let mut t = Tb::new(Cfg::axi3(8));
        t.ar(&Req { lock: if m { 3 } else { 0 }, ..rq(1, 0x100, 0, 3, INCR) });
        t.ck
    }));
    v.push((CacheReserved, |m| {
        let mut t = Tb::new(a4());
        t.ar(&Req { cache: if m { 4 } else { 2 }, ..rq(1, 0x100, 0, 3, INCR) });
        t.ck
    }));
    v.push((CacheAxi3Alloc, |m| {
        let mut t = Tb::new(Cfg::axi3(8));
        t.ar(&Req { cache: if m { 4 } else { 6 }, ..rq(1, 0x100, 0, 3, INCR) });
        t.ck
    }));
    v.push((RegionPer4K, |m| {
        let mut t = Tb::new(a4());
        t.read(&Req { region: 1, ..rq(1, 0x1000, 0, 3, INCR) });
        t.read(&Req { region: if m { 2 } else { 1 }, ..rq(1, 0x1010, 0, 3, INCR) });
        t.ck
    }));
    v.push((ExclAlign, |m| {
        let mut t = Tb::new(a4());
        t.ar(&Req { lock: 1, ..rq(1, if m { 0x1004 } else { 0x1008 }, 0, 3, INCR) });
        t.ck
    }));
    v.push((ExclPow2, |m| {
        let mut t = Tb::new(a4());
        t.ar(&Req { lock: 1, ..rq(1, 0x1000, if m { 2 } else { 1 }, 3, INCR) });
        t.ck
    }));
    v.push((ExclMax128, |m| {
        let mut t = Tb::new(a4());
        t.ar(&Req { lock: 1, ..rq(1, 0x1000, if m { 31 } else { 15 }, 3, INCR) });
        t.ck
    }));
    v.push((ExclLen16, |m| {
        let mut t = Tb::new(a4());
        // 128 bytes either way; 32 beats of 4 bytes has too many beats, 16 of 8 does not
        t.ar(&Req { lock: 1, ..if m { rq(1, 0x1000, 31, 2, INCR) } else { rq(1, 0x1000, 15, 3, INCR) } });
        t.ck
    }));
    v.push((ExclWriteBeforeReadDone, |m| {
        let mut t = Tb::new(a4());
        let r = ex(rq(1, 0x1000, 0, 3, INCR));
        t.ar(&r);
        if !m {
            t.r(&RBeat { id: 1, data: vec![0; 8], resp: EXOKAY, last: true, ..Default::default() });
        }
        t.aw(&r);
        t.ck
    }));
    v.push((BExokayNonExcl, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x1000, 0, 3, INCR);
        t.aw(&r);
        t.wburst(&r);
        t.b(1, if m { EXOKAY } else { OKAY });
        t.ck
    }));
    v.push((RExokayNonExcl, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x1000, 0, 3, INCR);
        t.ar(&r);
        t.r(&RBeat { id: 1, data: vec![0; 8], resp: if m { EXOKAY } else { OKAY }, last: true, ..Default::default() });
        t.ck
    }));
    v.push((RExclMix, |m| {
        let mut t = Tb::new(a4());
        let r = ex(rq(1, 0x1000, 1, 3, INCR));
        t.ar(&r);
        t.r(&RBeat { id: 1, data: vec![0; 8], resp: EXOKAY, last: false, ..Default::default() });
        t.r(&RBeat { id: 1, data: vec![0; 8], resp: if m { OKAY } else { EXOKAY }, last: true, ..Default::default() });
        t.ck
    }));
    v.push((LockedIdMismatch, |m| {
        let mut t = Tb::new(Cfg::axi3(8));
        t.ar(&Req { lock: 2, ..rq(1, 0x100, 0, 3, INCR) });
        t.ar(&Req { lock: 0, ..rq(if m { 2 } else { 1 }, 0x100, 0, 3, INCR) });
        t.ck
    }));
    v.push((LockedStartOutstanding, |m| {
        let mut t = Tb::new(Cfg::axi3(8));
        if m {
            t.ar(&rq(2, 0x200, 0, 3, INCR));
        }
        t.ar(&Req { lock: 2, ..rq(1, 0x100, 0, 3, INCR) });
        t.ck
    }));
    v.push((WlastMismatch, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x100, 1, 3, INCR);
        t.aw(&r);
        let mut bs = t.wbeats(&r);
        if m {
            bs[0].last = true;
        }
        for b in bs {
            t.w(&b);
        }
        t.ck
    }));
    v.push((WstrbLanes, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x1000, 0, 2, INCR);
        t.aw(&r);
        let mut b = t.wbeats(&r).remove(0);
        if m {
            b.strb = 0xff;
        }
        t.w(&b);
        t.ck
    }));
    v.push((WidMismatch, |m| {
        let mut t = Tb::new(Cfg::axi3(8));
        let r = rq(1, 0x100, 0, 3, INCR);
        t.aw(&r);
        let mut b = t.wbeats(&r).remove(0);
        if m {
            b.id = 2;
        }
        t.w(&b);
        t.ck
    }));
    v.push((WriteInterleave, |m| {
        let mut cfg = Cfg::axi3(8);
        cfg.write_interleave_depth = 2;
        let mut t = Tb::new(cfg);
        let rs: Vec<Req> = (1..=3).map(|i| rq(i, 0x100 * u64::from(i), 1, 3, INCR)).collect();
        for r in &rs {
            t.aw(r);
        }
        let bs: Vec<Vec<WBeat>> = rs.iter().map(|r| t.wbeats(r)).collect();
        // legal at depth 2: 1a 2a 1b 3a 2b 3b; illegal: 1a 2a 3a ...
        let order: [(usize, usize); 6] = if m { [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)] } else { [(0, 0), (1, 0), (0, 1), (2, 0), (1, 1), (2, 1)] };
        for (i, k) in order {
            t.w(&bs[i][k]);
        }
        t.ck
    }));
    v.push((WriteDataNoAddr, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x100, 0, 3, INCR);
        if m {
            let b = t.wbeats(&r).remove(0);
            t.w(&b);
        } else {
            t.write(&r);
        }
        t.ck.finish();
        t.ck
    }));
    v.push((BBeforeWlast, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x100, 1, 3, INCR);
        t.aw(&r);
        let bs = t.wbeats(&r);
        t.w(&bs[0]);
        if !m {
            t.w(&bs[1]);
        }
        t.b(1, OKAY);
        t.ck
    }));
    v.push((BBeforeAw, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x100, 0, 3, INCR);
        let b = t.wbeats(&r).remove(0);
        t.w(&b);
        if m {
            t.b(1, OKAY);
            t.aw(&r);
        } else {
            t.aw(&r);
            t.b(1, OKAY);
        }
        t.ck
    }));
    v.push((BUnexpected, |m| {
        let mut t = Tb::new(a4());
        if m {
            t.b(3, OKAY);
        } else {
            t.write(&rq(3, 0x100, 0, 3, INCR));
        }
        t.ck
    }));
    v.push((RUnexpected, |m| {
        let mut t = Tb::new(a4());
        if m {
            t.r(&RBeat { id: 2, data: vec![0; 8], last: true, ..Default::default() });
        } else {
            t.read(&rq(2, 0x100, 0, 3, INCR));
        }
        t.ck
    }));
    v.push((RLastMismatch, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x100, 1, 3, INCR);
        t.ar(&r);
        let mut bs = t.rbeats(&r);
        if m {
            bs[0].last = true;
        }
        for b in bs {
            t.r(&b);
        }
        t.ck
    }));
    v.push((RBeforeAr, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x100, 0, 3, INCR);
        if m {
            // the data is valid at the very edge the address is accepted
            t.m.arvalid = true;
            t.m.ar = r.clone();
            t.s.arready = true;
            t.s.rvalid = true;
            t.s.r = RBeat { id: 1, data: vec![0; 8], last: true, ..Default::default() };
            t.m.rready = true;
            t.tick();
        } else {
            t.read(&r);
        }
        t.ck
    }));
    v.push((RInterleaveDisabled, |m| {
        let mut cfg = Cfg::axi5(8);
        cfg.read_interleave = false;
        let mut t = Tb::new(cfg);
        let (r1, r2) = (rq(1, 0x100, 1, 3, INCR), rq(2, 0x200, 1, 3, INCR));
        t.ar(&r1);
        t.ar(&r2);
        let (b1, b2) = (t.rbeats(&r1), t.rbeats(&r2));
        t.r(&b1[0]);
        if m {
            t.r(&b2[0]);
            t.r(&b1[1]);
            t.r(&b2[1]);
        } else {
            t.r(&b1[1]);
            t.r(&b2[0]);
            t.r(&b2[1]);
        }
        t.ck
    }));
    // ---- atomics (AXI5)
    v.push((AtopReserved, |m| {
        let mut t = Tb::new(Cfg::axi5(8));
        t.aw(&Req { atop: if m { 0x32 } else { 0 }, ..rq(5, 0x1000, 0, 3, INCR) });
        t.ck
    }));
    v.push((AtopSize, |m| {
        let mut t = Tb::new(Cfg::axi5(16));
        // a 16-byte AtomicStore is too large; an 8-byte one is fine
        t.aw(&Req { atop: 0x10, ..rq(5, 0x1000, 0, if m { 4 } else { 3 }, INCR) });
        t.ck
    }));
    v.push((AtopAlign, |m| {
        let mut t = Tb::new(Cfg::axi5(8));
        t.aw(&Req { atop: 0x30, ..rq(5, if m { 0x1004 } else { 0x1008 }, 0, 3, INCR) });
        t.ck
    }));
    v.push((AtopBurst, |m| {
        let mut t = Tb::new(Cfg::axi5(8));
        // compare of 8 bytes at a lower-half address must be INCR
        t.aw(&Req { atop: 0x31, ..rq(5, 0x1000, 0, 3, if m { WRAP } else { INCR }) });
        t.ck
    }));
    v.push((AtopLenSize, |m| {
        let mut t = Tb::new(Cfg::axi5(8));
        // 16-byte compare: 4 beats of 4 bytes (narrow, illegal) vs 2 beats of 8
        t.aw(&Req { atop: 0x31, ..if m { rq(5, 0x1000, 3, 2, INCR) } else { rq(5, 0x1000, 1, 3, INCR) } });
        t.ck
    }));
    v.push((AtopStrb, |m| {
        let mut t = Tb::new(Cfg::axi5(8));
        let r = swap(5, 0x1000);
        t.aw(&r);
        let mut b = t.wbeats(&r).remove(0);
        if m {
            b.strb = 0x7f;
        }
        t.w(&b);
        t.ck
    }));
    v.push((AtopIdNonAtomic, |m| {
        let mut t = Tb::new(Cfg::axi5(8));
        t.ar(&rq(5, 0x2000, 0, 3, INCR));
        t.aw(&swap(if m { 5 } else { 6 }, 0x1000));
        t.ck
    }));
    v.push((AtopIdDup, |m| {
        let mut t = Tb::new(Cfg::axi5(8));
        t.aw(&swap(5, 0x1000));
        t.aw(&swap(if m { 5 } else { 6 }, 0x1008));
        t.ck
    }));
    v.push((AtopLock, |m| {
        let mut t = Tb::new(Cfg::axi5(8));
        t.aw(&Req { lock: u8::from(m), ..swap(5, 0x1000) });
        t.ck
    }));
    v.push((AtopReadBeats, |m| {
        let mut t = Tb::new(Cfg::axi5(8));
        let r = swap(5, 0x1000);
        t.aw(&r);
        t.wburst(&r);
        t.r(&RBeat { id: 5, data: vec![0; 8], last: !m, ..Default::default() });
        t.ck
    }));
    // ---- unique ID
    v.push((UnqOutstanding, |m| {
        let mut c = Cfg::axi5(8);
        c.unique_id = true;
        let mut t = Tb::new(c);
        t.ar(&rq(1, 0x100, 0, 3, INCR));
        t.ar(&Req { idunq: m, ..rq(1, 0x200, 0, 3, INCR) });
        t.ck
    }));
    v.push((UnqReuse, |m| {
        let mut c = Cfg::axi5(8);
        c.unique_id = true;
        let mut t = Tb::new(c);
        t.ar(&Req { idunq: true, ..rq(1, 0x100, 0, 3, INCR) });
        t.ar(&rq(if m { 1 } else { 2 }, 0x200, 0, 3, INCR));
        t.ck
    }));
    v.push((UnqRespMismatch, |m| {
        let mut c = Cfg::axi5(8);
        c.unique_id = true;
        let mut t = Tb::new(c);
        let r = Req { idunq: true, ..rq(1, 0x100, 0, 3, INCR) };
        t.ar(&r);
        t.r(&RBeat { id: 1, data: vec![0; 8], last: true, idunq: !m, ..Default::default() });
        t.ck
    }));
    // ---- Lite
    v.push((LiteLen, |m| {
        let mut t = Tb::new(Cfg::lite(4));
        t.ar(&rq(0, 0x100, u8::from(m), 2, INCR));
        t.ck
    }));
    v.push((LiteSize, |m| {
        let mut t = Tb::new(Cfg::lite(4));
        t.ar(&rq(0, 0x100, 0, if m { 1 } else { 2 }, INCR));
        t.ck
    }));
    v.push((LiteLock, |m| {
        let mut t = Tb::new(Cfg::lite(4));
        t.ar(&Req { lock: u8::from(m), ..rq(0, 0x100, 0, 2, INCR) });
        t.ck
    }));
    v.push((LiteCache, |m| {
        let mut t = Tb::new(Cfg::lite(4));
        t.ar(&Req { cache: if m { 2 } else { 0 }, ..rq(0, 0x100, 0, 2, INCR) });
        t.ck
    }));
    v.push((LiteExokay, |m| {
        let mut t = Tb::new(Cfg::lite(4));
        t.ar(&rq(0, 0x100, 0, 2, INCR));
        t.r(&RBeat { id: 0, data: vec![0; 4], resp: if m { EXOKAY } else { OKAY }, last: true, ..Default::default() });
        t.ck
    }));
    v.push((LiteId, |m| {
        let mut t = Tb::new(Cfg::lite(4));
        t.ar(&rq(0, 0x100, 0, 2, INCR));
        t.ar(&rq(u32::from(m), 0x104, 0, 2, INCR));
        t.ck
    }));
    v.push((LiteWidth, |m| {
        let mut ck = Checker::new(Cfg::lite(if m { 16 } else { 4 }));
        ck.sample(false, &MgrSig::default(), &SubSig::default(), &Xf::default());
        ck
    }));
    v.push((Timeout, |m| {
        let mut cfg = a4();
        cfg.timeout = 10;
        let mut t = Tb::new(cfg);
        t.m.arvalid = true;
        t.m.ar = rq(1, 0x100, 0, 3, INCR);
        t.idle(if m { 12 } else { 5 });
        t.s.arready = true;
        t.tick();
        t.ck
    }));
    v.push((OutstandingAtEnd, |m| {
        let mut t = Tb::new(a4());
        let r = rq(1, 0x100, 0, 3, INCR);
        if m {
            t.ar(&r);
        } else {
            t.read(&r);
        }
        t.ck.finish();
        t.ck
    }));
    v
}

#[test]
fn every_rule_has_a_clean_trace_and_a_triggering_mutation() {
    let sc = scenarios();
    for (rule, f) in &sc {
        let clean = f(false);
        assert!(clean.violations.is_empty(), "{rule:?}: the unmutated trace is not clean: {}", clean.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" | "));
        let dirty = f(true);
        assert!(dirty.fired(*rule), "{rule:?} ({}): mutation did not trigger it; got {:?}", rule.id(), dirty.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
}

#[test]
fn scenario_table_covers_every_rule_exactly_once() {
    let sc = scenarios();
    let mut seen = std::collections::HashSet::new();
    for (r, _) in &sc {
        assert!(seen.insert(*r), "{r:?} has two scenarios");
    }
    for r in Rule::all() {
        assert!(seen.contains(&r), "{r:?} has no negative scenario");
    }
    assert_eq!(seen.len(), Rule::all().count());
}

#[test]
fn rule_ids_are_unique_and_cited() {
    let mut ids = std::collections::HashSet::new();
    for r in Rule::all() {
        assert!(ids.insert(r.id()), "duplicate id {}", r.id());
        assert!(!r.cite().is_empty() && r.id() != "?");
    }
}

#[test]
fn catalogue_matches_checker_and_stream_rules() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/axi/rules.md");
    let text = std::fs::read_to_string(path).expect("docs/ref/axi/rules.md");
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut nc: Vec<(String, usize)> = Vec::new();
    for line in text.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() < 5 {
            continue;
        }
        let id = cells[1];
        let is_id = id.split_once('-').is_some_and(|(p, n)| !p.is_empty() && p.chars().all(|c| c.is_ascii_uppercase()) && n.parse::<u32>().is_ok());
        if !is_id {
            continue;
        }
        if id.starts_with("NC-") {
            nc.push((id.to_string(), cells[2].len().min(cells[4].len())));
        } else {
            rows.push((id.to_string(), cells[2].to_string()));
        }
    }
    let mut code: Vec<(String, String)> = Rule::all().map(|r| (r.id().to_string(), format!("{r:?}"))).collect();
    code.extend(amba::stream::StreamRule::all().map(|r| (r.id().to_string(), format!("{r:?}"))));
    let mut a = rows.clone();
    let mut b = code.clone();
    a.sort();
    b.sort();
    assert_eq!(a, b, "docs/ref/axi/rules.md and the Rule enums disagree (id, name)");
    assert!(nc.len() >= 10);
    for (id, len) in &nc {
        assert!(*len >= 8, "{id}: a not-checkable row needs its statement and the reason");
    }
    eprintln!("catalogue: {} checked rules ({} AXI, {} stream), {} not passively checkable", rows.len(), Rule::all().count(), amba::stream::StreamRule::all().count(), nc.len());
}

/// VALID drop and payload stability on all five channels, not just the one the table scenario uses.
#[test]
fn stability_rules_on_every_channel() {
    for chan in Chan::ALL {
        for (what, rule) in [("drop", Rule::ValidDrop), ("change", Rule::PayloadStable)] {
            let mut t = Tb::new(a4());
            let r = rq(1, 0x100, 0, 3, INCR);
            let beat = t.wbeats(&r).remove(0);
            // present on the channel without READY
            match chan {
                Chan::Aw => {
                    t.m.awvalid = true;
                    t.m.aw = r.clone();
                }
                Chan::W => {
                    t.m.wvalid = true;
                    t.m.w = beat.clone();
                }
                Chan::B => {
                    t.s.bvalid = true;
                    t.s.b = BResp { id: 1, ..Default::default() };
                }
                Chan::Ar => {
                    t.m.arvalid = true;
                    t.m.ar = r.clone();
                }
                Chan::R => {
                    t.s.rvalid = true;
                    t.s.r = RBeat { id: 1, data: vec![0; 8], last: true, ..Default::default() };
                }
            }
            t.tick();
            match (chan, what) {
                (Chan::Aw, "drop") => t.m.awvalid = false,
                (Chan::W, "drop") => t.m.wvalid = false,
                (Chan::B, "drop") => t.s.bvalid = false,
                (Chan::Ar, "drop") => t.m.arvalid = false,
                (Chan::R, "drop") => t.s.rvalid = false,
                (Chan::Aw, _) => t.m.aw.id = 2,
                (Chan::W, _) => t.m.w.data[0] ^= 1,
                (Chan::B, _) => t.s.b.resp = SLVERR,
                (Chan::Ar, _) => t.m.ar.len = 1,
                (Chan::R, _) => t.s.r.data[3] = 9,
            }
            t.tick();
            assert!(t.ck.fired(rule), "{chan:?} {what}: {rule:?} not reported: {:?}", t.ck.violations.iter().map(|v| v.rule).collect::<Vec<_>>());
            assert!(t.ck.violations.iter().any(|v| v.chan == Some(chan)), "{chan:?}: violation names the channel");
        }
    }
}

/// Every legal atomic form (L Figure A6.2 and the Store/Load/Swap sizes) is accepted on 4, 8 and 16 byte buses.
#[test]
fn legal_atomics_all_forms_are_clean() {
    let mut n = 0;
    for bus in [4usize, 8, 16] {
        let mut t = Tb::new(Cfg::axi5(bus));
        let mut id = 1u32;
        let mut run = |t: &mut Tb, atop: u8, addr: u64, size: u8, len: u8, burst: u8| {
            let r = Req { id, atop, ..rq(id, addr, len, size, burst) };
            id += 1;
            t.atomic(&r);
        };
        for (atop, total) in [(0x10u8, 1u64), (0x13, 2), (0x24, 4), (0x2e, 8), (0x30, 8), (0x30, 4), (0x30, 1), (0x18, 8)] {
            if total as usize > bus {
                continue;
            }
            run(&mut t, atop, 0x1000 + total, total.trailing_zeros() as u8, 0, INCR);
            n += 1;
        }
        // compare: lower half INCR, upper half WRAP, single beat
        for total in [2u64, 4, 8, 16] {
            if total as usize > bus {
                continue;
            }
            let (sz, half) = (total.trailing_zeros() as u8, total / 2);
            run(&mut t, 0x31, 0x2000, sz, 0, INCR);
            run(&mut t, 0x31, 0x2000 + half, sz, 0, WRAP);
            n += 2;
        }
        // compare over two full-width beats (lower half INCR, upper half WRAP with length 2)
        let (sz, total) = (bus.trailing_zeros() as u8, 2 * bus as u64);
        run(&mut t, 0x31, 0x3000, sz, 1, INCR);
        run(&mut t, 0x31, 0x3000 + total / 2, sz, 1, WRAP);
        n += 2;
        assert!(t.ck.violations.is_empty(), "bus {bus}: {}", t.ck.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
        t.ck.finish();
        assert!(t.ck.violations.is_empty(), "bus {bus}: outstanding at the end");
    }
    assert!(n > 30);
}

/// The reset rule on every channel's VALID.
#[test]
fn valid_in_reset_on_every_channel() {
    for chan in Chan::ALL {
        let mut ck = Checker::new(a4());
        let (mut m, mut s) = (MgrSig::default(), SubSig::default());
        match chan {
            Chan::Aw => m.awvalid = true,
            Chan::W => m.wvalid = true,
            Chan::B => s.bvalid = true,
            Chan::Ar => m.arvalid = true,
            Chan::R => s.rvalid = true,
        }
        ck.sample(false, &m, &s, &Xf::default());
        assert!(ck.violations.iter().any(|v| v.rule == Rule::ValidLowInReset && v.chan == Some(chan)));
        ck.sample(true, &m, &s, &Xf::default());
        assert!(ck.violations.iter().any(|v| v.rule == Rule::ValidAfterResetEdge && v.chan == Some(chan)));
    }
}

/// B-2 is an AXI4/AXI5 rule (IHI0022 H A3.3.1: the write response also depends on the address handshake from AXI4 on).
/// An AXI3 subordinate may respond once the last write-data beat has been taken, before AW: the checker must not flag it.
#[test]
fn axi3_early_write_response_is_legal() {
    let r = rq(1, 0x100, 0, 3, INCR);
    // AXI3: B before AW is legal
    let mut t = Tb::new(Cfg::axi3(8));
    let b = t.wbeats(&r).remove(0);
    t.w(&b);
    t.b(1, OKAY);
    t.aw(&r);
    assert!(!t.ck.fired(Rule::BBeforeAw), "AXI3 early BVALID was flagged as B-2");
    // the same trace on AXI4 is a B-2 violation
    let mut t = Tb::new(a4());
    let b = t.wbeats(&r).remove(0);
    t.w(&b);
    t.b(1, OKAY);
    t.aw(&r);
    assert!(t.ck.fired(Rule::BBeforeAw), "AXI4 early BVALID was not flagged as B-2");
}

/// Report-site tests: a rule that is reported from several places must be caught at each of them (found by the site-level mutation run,
/// tools/mutate/run.sh: a site whose report is dropped must make a test fail). Each asserts the site's own message text.
fn said(ck: &Checker, rule: Rule, text: &str) -> bool {
    ck.violations.iter().any(|v| v.rule == rule && v.msg.contains(text))
}

#[test]
fn site_non_atomic_id_while_an_atomic_is_outstanding() {
    let mut t = Tb::new(Cfg::axi5(8));
    t.aw(&swap(5, 0x1000));
    t.ar(&rq(5, 0x2000, 0, 3, INCR));
    assert!(said(&t.ck, Rule::AtopIdNonAtomic, "non-atomic id 5 used by an outstanding atomic"), "{:?}", t.ck.violations);
}

#[test]
fn site_unique_id_response_mismatch_on_b() {
    let mut c = Cfg::axi5(8);
    c.unique_id = true;
    let mut t = Tb::new(c);
    let r = Req { idunq: true, ..rq(1, 0x100, 0, 3, INCR) };
    t.aw(&r);
    t.wburst(&r);
    t.b_full(BResp { id: 1, resp: OKAY, idunq: false, ..Default::default() });
    assert!(said(&t.ck, Rule::UnqRespMismatch, "BIDUNQ"), "{:?}", t.ck.violations);
}

#[test]
fn site_lite_exokay_on_b() {
    let mut t = Tb::new(Cfg::lite(4));
    let r = rq(0, 0x100, 0, 2, INCR);
    t.aw(&r);
    t.wburst(&r);
    t.b(0, EXOKAY);
    assert!(said(&t.ck, Rule::LiteExokay, "EXOKAY on a Lite interface"), "{:?}", t.ck.violations);
}

#[test]
fn site_axi5_lite_size_wider_than_the_bus() {
    let mut t = Tb::new(Cfg::new(Proto::Axi5Lite, 4));
    t.ar(&rq(0, 0x100, 0, 3, INCR));
    assert!(said(&t.ck, Rule::SizeExceedsBus, "wider than the bus"), "{:?}", t.ck.violations);
}

#[test]
fn site_quiet_timeout_with_a_transaction_outstanding() {
    let mut cfg = a4();
    cfg.timeout = 10;
    let mut t = Tb::new(cfg);
    t.ar(&rq(1, 0x100, 0, 3, INCR));
    t.idle(12);
    assert!(said(&t.ck, Rule::Timeout, "outstanding with no handshake for 10 cycles"), "{:?}", t.ck.violations);
    // exactly once (the check fires on the cycle the quiet counter reaches the limit, not after)
    assert_eq!(t.ck.violations.iter().filter(|v| v.rule == Rule::Timeout).count(), 1);
}

// ---- limits found by the limit mutants (tools/mutate/run.sh, `lit:` kind): the boundary itself, not one step inside it

#[test]
fn site_quiet_timeout_fires_on_exactly_the_configured_cycle() {
    let mut cfg = a4();
    cfg.timeout = 10;
    let mut t = Tb::new(cfg);
    t.ar(&rq(1, 0x100, 0, 3, INCR));
    t.idle(9);
    assert!(!t.ck.fired(Rule::Timeout), "{:?}", t.ck.violations);
    t.idle(1);
    assert!(said(&t.ck, Rule::Timeout, "no handshake for 10 cycles"), "{:?}", t.ck.violations);
}

#[test]
fn size_wider_than_a_one_byte_bus_is_flagged() {
    // the boundary of AxSIZE against the bus width is visible only where the bus is one byte (2 > 1, but not 2 > 2)
    let mut t = Tb::new(Cfg::axi4(1));
    t.ar(&rq(1, 0x100, 0, 0, INCR));
    assert!(!t.ck.fired(Rule::SizeExceedsBus), "{:?}", t.ck.violations);
    let mut t = Tb::new(Cfg::axi4(1));
    t.ar(&rq(1, 0x100, 0, 1, INCR));
    assert!(said(&t.ck, Rule::SizeExceedsBus, "2 bytes per beat on a 1-byte bus"), "{:?}", t.ck.violations);
}

#[test]
fn an_exclusive_access_of_129_bytes_exceeds_128() {
    // 129 one-byte beats: not a power of two, so only the exact limit (128) tells ExclMax128 from the sizes around it
    let mut t = Tb::new(a4());
    t.ar(&ex(rq(1, 0x1000, 128, 0, INCR)));
    assert!(said(&t.ck, Rule::ExclMax128, "exclusive access of 129 bytes"), "{:?}", t.ck.violations);
    let mut t = Tb::new(a4());
    t.ar(&ex(rq(1, 0x1000, 127, 0, INCR)));
    assert!(!t.ck.fired(Rule::ExclMax128), "{:?}", t.ck.violations);
}

#[test]
fn axi_region_is_constant_per_4k_page_not_per_2k() {
    let mut t = Tb::new(a4());
    t.ar(&Req { region: 1, ..rq(1, 0x1000, 0, 3, INCR) });
    t.ar(&Req { region: 2, ..rq(2, 0x1800, 0, 3, INCR) });
    assert!(said(&t.ck, Rule::RegionPer4K, "in 4 KB page"), "{:?}", t.ck.violations);
    let mut t = Tb::new(a4());
    t.ar(&Req { region: 1, ..rq(1, 0x1000, 0, 3, INCR) });
    t.ar(&Req { region: 2, ..rq(2, 0x2000, 0, 3, INCR) });
    assert!(!t.ck.fired(Rule::RegionPer4K), "{:?}", t.ck.violations);
}

#[test]
fn an_exclusive_access_may_have_16_beats_and_not_17() {
    let mut t = Tb::new(a4());
    t.ar(&ex(rq(1, 0x1000, 15, 0, INCR)));
    assert!(!t.ck.fired(Rule::ExclLen16), "{:?}", t.ck.violations);
    let mut t = Tb::new(a4());
    t.ar(&ex(rq(1, 0x1000, 16, 0, INCR)));
    assert!(said(&t.ck, Rule::ExclLen16, "exclusive access of 17 beats"), "{:?}", t.ck.violations);
}

#[test]
fn size_wider_than_a_one_byte_axi5_lite_bus_is_flagged() {
    let mut t = Tb::new(Cfg::new(Proto::Axi5Lite, 1));
    t.ar(&rq(0, 0x100, 0, 0, INCR));
    assert!(!t.ck.fired(Rule::SizeExceedsBus), "{:?}", t.ck.violations);
    let mut t = Tb::new(Cfg::new(Proto::Axi5Lite, 1));
    t.ar(&rq(0, 0x100, 0, 1, INCR));
    assert!(said(&t.ck, Rule::SizeExceedsBus, "wider than the bus"), "{:?}", t.ck.violations);
}

#[test]
fn valid_waiting_for_ready_times_out_on_exactly_the_configured_cycle() {
    let mut cfg = a4();
    cfg.timeout = 10;
    let mut t = Tb::new(cfg);
    t.m.arvalid = true;
    t.m.ar = rq(1, 0x100, 0, 3, INCR);
    t.idle(9);
    assert!(!t.ck.fired(Rule::Timeout), "{:?}", t.ck.violations);
    t.idle(1);
    assert!(said(&t.ck, Rule::Timeout, "VALID waited 10 cycles for READY"), "{:?}", t.ck.violations);
}
