// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per ACE checker rule. Each scenario is a legal trace (`mutate = false`: zero violations) plus exactly one
//! mutation (`mutate = true`: must trigger the named rule). The catalogue gate compares `docs/ref/ace/rules.md` with the `Rule` enum
//! in both directions and prints its match counts.

#![allow(clippy::type_complexity)]

use amba::ace::*;
use amba::types::{FIXED, INCR};

const A: u64 = 0x1000;
const B: u64 = 0x2000;

/// managers: 0, 1 = ACE, 2 = ACE-Lite, 3 = ACE5-Lite. 16-byte bus, 64-byte lines.
struct Tb {
    ck: Checker,
    c: u64,
}

fn cfg(barriers: bool) -> AceCfg {
    let mut c = AceCfg::new(vec![Class::Ace, Class::Ace, Class::Lite, Class::Ace5Lite], 16, 64);
    c.barriers = barriers;
    c
}

fn areq(mgr: usize, kind: Kind, addr: u64, id: u32) -> AReq {
    let write = kind.is_write();
    let (bar0, snoop) = if write { encode_write(kind) } else { encode_read(kind) };
    let domain = if matches!(kind, Kind::ReadNoSnoop | Kind::WriteNoSnoop) { 0 } else { 2 };
    let barrier = kind.is_barrier();
    AReq {
        mgr,
        write,
        id,
        addr: if barrier { 0 } else { addr },
        len: if barrier { 0 } else { 3 },
        size: 4,
        burst: INCR,
        lock: false,
        cache: if barrier { 0b0010 } else { 0b1111 },
        prot: 0,
        domain,
        bar: u8::from(bar0),
        snoop,
        unique: kind == Kind::WriteEvict,
    }
}

impl Tb {
    fn new() -> Tb {
        Tb::with(cfg(true))
    }
    fn with(c: AceCfg) -> Tb {
        Tb { ck: Checker::new(c), c: 0 }
    }
    fn ev(&mut self, e: Ev) {
        self.c += 1;
        self.ck.event(self.c, e);
    }
    /// An event in the same cycle as the previous one.
    fn same(&mut self, e: Ev) {
        self.ck.event(self.c, e);
    }
    fn req(&mut self, r: AReq) {
        self.ev(Ev::Req(r));
    }
    /// A complete read: request, R beats with `rresp`, `RACK`.
    fn rd(&mut self, mgr: usize, kind: Kind, addr: u64, id: u32, rresp: u8) {
        self.rd_open(mgr, kind, addr, id, rresp);
        if self.ck.cfg().classes[mgr] == Class::Ace {
            self.ev(Ev::Rack { mgr });
        }
    }
    /// A read up to and including its last R beat.
    fn rd_open(&mut self, mgr: usize, kind: Kind, addr: u64, id: u32, rresp: u8) {
        self.req(areq(mgr, kind, addr, id));
        let n = if kind.single_beat() { 1 } else { 4 };
        for b in 0..n {
            self.ev(Ev::R { mgr, id, last: b == n - 1, resp: rresp });
        }
    }
    fn wr(&mut self, mgr: usize, kind: Kind, addr: u64, id: u32) {
        self.req(areq(mgr, kind, addr, id));
        self.ev(Ev::B { mgr, id, resp: 0 });
        if self.ck.cfg().classes[mgr] == Class::Ace {
            self.ev(Ev::Wack { mgr });
        }
    }
    /// A snoop with its response and (when `DataTransfer`) four data beats.
    fn snoop(&mut self, mgr: usize, kind: Kind, addr: u64, crresp: u8) {
        self.ev(Ev::Ac { mgr, addr, snoop: encode_snoop(kind) });
        self.ev(Ev::Cr { mgr, resp: crresp });
        if crresp & 1 != 0 {
            for b in 0..4 {
                self.ev(Ev::Cd { mgr, last: b == 3 });
            }
        }
    }
    fn barrier_pair(&mut self, mgr: usize, id: u32) {
        self.req(areq(mgr, Kind::ReadBarrier, 0, id));
        self.req(areq(mgr, Kind::WriteBarrier, 0, id));
        self.ev(Ev::R { mgr, id, last: true, resp: 0 });
        self.ev(Ev::B { mgr, id, resp: 0 });
        if self.ck.cfg().classes[mgr] == Class::Ace {
            self.ev(Ev::Rack { mgr });
            self.ev(Ev::Wack { mgr });
        }
    }
    fn trans(&mut self, mgr: usize, addr: u64, from: St, to: St, why: Why) {
        self.ev(Ev::Trans { mgr, addr, from, to, why });
    }
    fn done(mut self) -> Checker {
        self.ck.finish();
        self.ck
    }
}

type Scenario = fn(bool) -> Checker;

fn rd_why(kind: Kind, is_shared: bool, pass_dirty: bool) -> Why {
    Why::Read { kind, is_shared, pass_dirty }
}

fn scenarios() -> Vec<(Rule, Scenario)> {
    use Rule::*;
    let mut v: Vec<(Rule, Scenario)> = Vec::new();
    v.push((ReadCombReserved, |m| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::ReadShared, A, 1);
        if m {
            r.snoop = 0b0100;
        }
        t.req(r);
        for b in 0..4 {
            t.ev(Ev::R { mgr: 0, id: 1, last: b == 3, resp: 0 });
        }
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((WriteCombReserved, |m| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::WriteNoSnoop, A, 1);
        if m {
            r.snoop = 0b110;
        }
        t.req(r);
        t.ev(Ev::B { mgr: 0, id: 1, resp: 0 });
        t.ev(Ev::Wack { mgr: 0 });
        t.done()
    }));
    v.push((DomainVsMemType, |m| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::ReadNoSnoop, A, 1);
        r.cache = 0;
        r.domain = if m { 0 } else { 3 };
        t.req(r);
        t.ev(Ev::R { mgr: 0, id: 1, last: false, resp: 0 });
        for _ in 0..3 {
            t.ev(Ev::R { mgr: 0, id: 1, last: false, resp: 0 });
        }
        t.ev(Ev::R { mgr: 0, id: 1, last: true, resp: 0 });
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((LineShape, |m| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::ReadShared, A, 1);
        if m {
            r.len = 2;
        }
        t.req(r);
        for b in 0..4 {
            t.ev(Ev::R { mgr: 0, id: 1, last: b == 3, resp: 0 });
        }
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((LineAttrs, |m| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::ReadUnique, A, 1);
        r.lock = m;
        t.req(r);
        for b in 0..4 {
            t.ev(Ev::R { mgr: 0, id: 1, last: b == 3, resp: 0 });
        }
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((OnceUniqueAttrs, |m| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::ReadOnce, A, 1);
        if m {
            r.burst = FIXED;
        }
        t.req(r);
        for b in 0..4 {
            t.ev(Ev::R { mgr: 0, id: 1, last: b == 3, resp: 0 });
        }
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((WbWithinLine, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadUnique, A, 1, 0);
        let mut r = areq(0, Kind::WriteBack, A, 2);
        if m {
            r.burst = FIXED;
        }
        t.req(r);
        t.ev(Ev::B { mgr: 0, id: 2, resp: 0 });
        t.ev(Ev::Wack { mgr: 0 });
        t.done()
    }));
    v.push((BarrierFields, |m| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::ReadBarrier, 0, 1);
        if m {
            r.addr = 0x40;
        }
        t.req(r);
        t.req(areq(0, Kind::WriteBarrier, 0, 1));
        t.ev(Ev::R { mgr: 0, id: 1, last: true, resp: 0 });
        t.ev(Ev::B { mgr: 0, id: 1, resp: 0 });
        t.ev(Ev::Rack { mgr: 0 });
        t.ev(Ev::Wack { mgr: 0 });
        t.done()
    }));
    v.push((AwUniqueValue, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadClean, A, 1, 0);
        let mut r = areq(0, Kind::WriteEvict, A, 2);
        r.unique = !m;
        t.req(r);
        t.ev(Ev::B { mgr: 0, id: 2, resp: 0 });
        t.ev(Ev::Wack { mgr: 0 });
        t.done()
    }));
    v.push((LiteTxnSubset, |m| {
        let mut t = Tb::new();
        t.rd(2, if m { Kind::ReadShared } else { Kind::ReadOnce }, A, 1, 0);
        t.done()
    }));
    v.push((LiteRespBits, |m| {
        let mut t = Tb::new();
        t.req(areq(2, Kind::ReadOnce, A, 1));
        for b in 0..4 {
            t.ev(Ev::R { mgr: 2, id: 1, last: b == 3, resp: if m { 0x8 } else { 0 } });
        }
        t.done()
    }));
    v.push((RespCombo, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadUnique, A, 1, if m { 0x8 } else { 0 });
        t.done()
    }));
    v.push((RespBurstConst, |m| {
        let mut t = Tb::new();
        t.req(areq(0, Kind::ReadShared, A, 1));
        for (b, r) in [0u8, 0, 0, if m { 0x8 } else { 0 }].into_iter().enumerate() {
            t.ev(Ev::R { mgr: 0, id: 1, last: b == 3, resp: r });
        }
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((NoDataSingleBeat, |m| {
        let mut t = Tb::new();
        t.req(areq(0, Kind::CleanShared, A, 1));
        t.ev(Ev::R { mgr: 0, id: 1, last: !m, resp: 0 });
        t.ev(Ev::R { mgr: 0, id: 1, last: true, resp: 0 });
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((ExokayKind, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadUnique, A, 1, if m { 1 } else { 0 });
        t.done()
    }));
    // Exclusive accesses (H D9): EXOKAY needs ARLOCK; the PoS exclusive monitor passes an Exclusive Store of a registered Manager
    v.push((ExokayNeedsLock, |m| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::ReadShared, A, 1);
        r.lock = !m;
        t.req(r);
        for b in 0..4 {
            t.ev(Ev::R { mgr: 0, id: 1, last: b == 3, resp: 1 });
        }
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((PosMonitor, |m| {
        let mut t = Tb::new();
        let lock = |mut r: AReq| {
            r.lock = true;
            r
        };
        if !m {
            // the Exclusive Load registers Manager 0
            t.req(lock(areq(0, Kind::ReadClean, A, 1)));
            for b in 0..4 {
                t.ev(Ev::R { mgr: 0, id: 1, last: b == 3, resp: 1 | 8 });
            }
            t.ev(Ev::Rack { mgr: 0 });
        }
        t.req(lock(areq(0, Kind::CleanUnique, A, 2)));
        t.ev(Ev::R { mgr: 0, id: 2, last: true, resp: 1 });
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((RackTiming, |m| {
        let mut t = Tb::new();
        t.rd_open(0, Kind::ReadShared, A, 1, 0);
        if m {
            t.same(Ev::Rack { mgr: 0 });
        } else {
            t.ev(Ev::Rack { mgr: 0 });
        }
        t.done()
    }));
    v.push((WackTiming, |m| {
        let mut t = Tb::new();
        t.req(areq(0, Kind::WriteNoSnoop, A, 1));
        t.ev(Ev::B { mgr: 0, id: 1, resp: 0 });
        if m {
            t.same(Ev::Wack { mgr: 0 });
        } else {
            t.ev(Ev::Wack { mgr: 0 });
        }
        t.done()
    }));
    v.push((AckUnexpected, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadShared, A, 1, 0);
        if m {
            t.ev(Ev::Rack { mgr: 0 });
        }
        t.done()
    }));
    v.push((AckMissing, |m| {
        let mut t = Tb::new();
        if m {
            t.rd_open(0, Kind::ReadShared, A, 1, 0);
        } else {
            t.rd(0, Kind::ReadShared, A, 1, 0);
        }
        t.done()
    }));
    v.push((AcReserved, |m| {
        let mut t = Tb::new();
        t.ev(Ev::Ac { mgr: 0, addr: A, snoop: if m { 0b0100 } else { 0 } });
        t.ev(Ev::Cr { mgr: 0, resp: 0 });
        t.done()
    }));
    v.push((SnoopBeforeAck, |m| {
        let mut t = Tb::new();
        t.rd_open(0, Kind::ReadShared, A, 1, 0);
        if !m {
            t.ev(Ev::Rack { mgr: 0 });
        }
        t.snoop(0, Kind::ReadOnce, A, 0);
        if m {
            t.ev(Ev::Rack { mgr: 0 });
        }
        t.done()
    }));
    v.push((ResponseBeforeCr, |m| {
        let mut t = Tb::new();
        t.req(areq(0, Kind::ReadShared, A, 1));
        t.ev(Ev::Ac { mgr: 0, addr: A, snoop: 0 });
        if !m {
            t.ev(Ev::Cr { mgr: 0, resp: 0 });
        }
        for b in 0..4 {
            t.ev(Ev::R { mgr: 0, id: 1, last: b == 3, resp: 0 });
        }
        if m {
            t.ev(Ev::Cr { mgr: 0, resp: 0 });
        }
        t.ev(Ev::Rack { mgr: 0 });
        t.done()
    }));
    v.push((CrUnexpected, |m| {
        let mut t = Tb::new();
        if !m {
            t.ev(Ev::Ac { mgr: 0, addr: A, snoop: 0 });
        }
        t.ev(Ev::Cr { mgr: 0, resp: 0 });
        t.done()
    }));
    v.push((CrCombo, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadUnique, A, 1, 4);
        t.snoop(0, Kind::ReadUnique, A, if m { 0x4 } else { 0x5 });
        t.done()
    }));
    v.push((CdMismatch, |m| {
        let mut t = Tb::new();
        if m {
            t.snoop(0, Kind::ReadOnce, A, 0);
            t.ev(Ev::Cd { mgr: 0, last: true });
        } else {
            t.snoop(0, Kind::ReadOnce, A, 0);
        }
        t.done()
    }));
    v.push((CdBeats, |m| {
        let mut t = Tb::new();
        t.ev(Ev::Ac { mgr: 0, addr: A, snoop: 0 });
        t.ev(Ev::Cr { mgr: 0, resp: 1 });
        for b in 0..4 {
            t.ev(Ev::Cd { mgr: 0, last: if m { b == 2 } else { b == 3 } });
        }
        t.done()
    }));
    v.push((DirtyNoData, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadUnique, A, 1, 4); // certainly Dirty: UD or SD
        t.snoop(0, Kind::ReadShared, A, if m { 0x8 } else { 0xD });
        t.done()
    }));
    v.push((WasUniqueBad, |m| {
        let mut t = Tb::new();
        t.rd(0, if m { Kind::ReadShared } else { Kind::ReadClean }, A, 1, if m { 8 } else { 0 });
        t.snoop(0, Kind::ReadOnce, A, 0x10);
        t.done()
    }));
    v.push((WbFromClean, |m| {
        let mut t = Tb::new();
        t.rd(0, if m { Kind::ReadShared } else { Kind::ReadUnique }, A, 1, if m { 8 } else { 0 });
        t.wr(0, Kind::WriteBack, A, 2);
        t.done()
    }));
    v.push((EvictStart, |m| {
        let mut t = Tb::new();
        t.rd(0, if m { Kind::ReadShared } else { Kind::ReadClean }, A, 1, if m { 8 } else { 0 });
        t.wr(0, Kind::WriteEvict, A, 2);
        t.done()
    }));
    v.push((CmoStart, |m| {
        let mut t = Tb::new();
        if m {
            t.rd(0, Kind::ReadShared, A, 1, 8);
        }
        t.rd(0, Kind::CleanInvalid, A, 2, 0);
        t.done()
    }));
    v.push((WriteUniqueStart, |m| {
        let mut t = Tb::new();
        if m {
            t.rd(0, Kind::ReadUnique, A, 1, 4);
        }
        t.wr(0, Kind::WriteUnique, A, 2);
        t.done()
    }));
    v.push((RespVsState, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadShared, A, 1, 8);
        t.snoop(0, Kind::ReadShared, A, if m { 0xD } else { 0x9 });
        t.done()
    }));
    v.push((ReadEndState, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadShared, A, 1, 8);
        t.trans(0, A, St::I, if m { St::UC } else { St::SC }, rd_why(Kind::ReadShared, true, false));
        t.done()
    }));
    v.push((SnoopEndState, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadClean, A, 1, 0);
        t.trans(0, A, St::I, St::UC, rd_why(Kind::ReadClean, false, false));
        t.snoop(0, Kind::ReadShared, A, 0x9);
        t.trans(0, A, St::UC, if m { St::UD } else { St::SC }, Why::Snoop { kind: Kind::ReadShared, resp: 0x9 });
        t.done()
    }));
    v.push((WriteEndState, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadUnique, A, 1, 4);
        t.trans(0, A, St::I, St::UD, rd_why(Kind::ReadUnique, false, true));
        t.wr(0, Kind::WriteBack, A, 2);
        t.trans(0, A, St::UD, if m { St::UC } else { St::I }, Why::Write { kind: Kind::WriteBack, shareable: true });
        t.done()
    }));
    v.push((ReportMismatch, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadClean, A, 1, 0);
        t.trans(0, A, if m { St::SC } else { St::I }, St::UC, rd_why(Kind::ReadClean, false, false));
        t.done()
    }));
    v.push((UniqueNotExclusive, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadClean, A, 1, 0);
        t.trans(0, A, St::I, St::UC, rd_why(Kind::ReadClean, false, false));
        t.rd(1, Kind::ReadShared, if m { A } else { B }, 2, 8);
        t.trans(1, if m { A } else { B }, St::I, St::SC, rd_why(Kind::ReadShared, true, false));
        t.done()
    }));
    v.push((TwoDirtyOwners, |m| {
        let mut t = Tb::new();
        t.rd(0, Kind::ReadShared, A, 1, 4);
        t.trans(0, A, St::I, St::UD, rd_why(Kind::ReadShared, false, true));
        let a2 = if m { A } else { B };
        t.rd(1, Kind::ReadShared, a2, 2, 0xC);
        t.trans(1, a2, St::I, St::SD, rd_why(Kind::ReadShared, true, true));
        t.done()
    }));
    v.push((LocalTransition, |m| {
        let mut t = Tb::new();
        t.rd(0, if m { Kind::ReadShared } else { Kind::ReadClean }, A, 1, if m { 8 } else { 0 });
        let first = if m { St::SC } else { St::UC };
        t.trans(0, A, St::I, first, rd_why(if m { Kind::ReadShared } else { Kind::ReadClean }, m, false));
        t.trans(0, A, first, St::UD, Why::Store);
        t.done()
    }));
    v.push((PairOrder, |m| {
        let mut t = Tb::new();
        t.req(areq(0, Kind::ReadBarrier, 0, 1));
        t.req(areq(0, Kind::ReadBarrier, 0, 2));
        t.req(areq(0, Kind::WriteBarrier, 0, if m { 2 } else { 1 }));
        t.req(areq(0, Kind::WriteBarrier, 0, if m { 1 } else { 2 }));
        for id in [1, 2] {
            t.ev(Ev::R { mgr: 0, id, last: true, resp: 0 });
            t.ev(Ev::B { mgr: 0, id, resp: 0 });
            t.ev(Ev::Rack { mgr: 0 });
            t.ev(Ev::Wack { mgr: 0 });
        }
        t.done()
    }));
    v.push((PairFields, |m| {
        let mut t = Tb::new();
        t.req(areq(0, Kind::ReadBarrier, 0, 1));
        let mut w = areq(0, Kind::WriteBarrier, 0, 1);
        if m {
            w.domain = 1;
        }
        t.req(w);
        t.ev(Ev::R { mgr: 0, id: 1, last: true, resp: 0 });
        t.ev(Ev::B { mgr: 0, id: 1, resp: 0 });
        t.ev(Ev::Rack { mgr: 0 });
        t.ev(Ev::Wack { mgr: 0 });
        t.done()
    }));
    v.push((IdReuse, |m| {
        let mut t = Tb::new();
        t.req(areq(0, Kind::ReadShared, A, 5));
        t.req(areq(0, Kind::ReadBarrier, 0, if m { 5 } else { 6 }));
        t.req(areq(0, Kind::WriteBarrier, 0, if m { 5 } else { 6 }));
        for b in 0..4 {
            t.ev(Ev::R { mgr: 0, id: 5, last: b == 3, resp: 0 });
        }
        t.ev(Ev::Rack { mgr: 0 });
        t.ev(Ev::R { mgr: 0, id: if m { 5 } else { 6 }, last: true, resp: 0 });
        t.ev(Ev::B { mgr: 0, id: if m { 5 } else { 6 }, resp: 0 });
        t.ev(Ev::Rack { mgr: 0 });
        t.ev(Ev::Wack { mgr: 0 });
        t.done()
    }));
    v.push((InnerDeprecated, |m| {
        let mut t = Tb::new();
        let mut r = areq(3, Kind::ReadOnce, A, 1);
        r.domain = if m { 1 } else { 2 };
        t.req(r);
        for b in 0..4 {
            t.ev(Ev::R { mgr: 3, id: 1, last: b == 3, resp: 0 });
        }
        t.done()
    }));
    v.push((BarrierNotSupported, |m| {
        let mut t = Tb::with(cfg(false));
        if m {
            t.barrier_pair(3, 1);
        } else {
            t.rd(3, Kind::ReadOnce, A, 1, 0);
        }
        t.done()
    }));
    v.push((StashShape, |m| {
        let mut t = Tb::new();
        let mut r = areq(3, Kind::StashOnceShared, A, 1);
        if m {
            r.cache = 0b0001; // Device: AWCACHE[1] = 0
            r.domain = 3;
        }
        t.req(r);
        t.ev(Ev::B { mgr: 3, id: 1, resp: 0 });
        t.done()
    }));
    v.push((UnknownCtl, |m| {
        let mut t = Tb::new();
        if m {
            t.ev(Ev::Unknown { mgr: 0, what: "p0 arvalid".into() });
        }
        t.done()
    }));
    v.push((OutstandingAtEnd, |m| {
        let mut t = Tb::new();
        if m {
            t.req(areq(0, Kind::ReadShared, A, 1));
        } else {
            t.rd(0, Kind::ReadShared, A, 1, 0);
        }
        t.done()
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

/// Parse a rules.md: (checked rows as (ID, Name), not-checkable rows as (ID, shortest cell length)).
pub fn parse_catalogue(path: &str) -> (Vec<(String, String)>, Vec<(String, usize)>) {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut rows = Vec::new();
    let mut nc = Vec::new();
    for line in text.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() < 5 {
            continue;
        }
        let id = cells[1];
        let is_id = id.split_once('-').is_some_and(|(p, n)| !p.is_empty() && p.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) && n.parse::<u32>().is_ok());
        if !is_id {
            continue;
        }
        if id.starts_with("NC-") {
            nc.push((id.to_string(), cells[2].len().min(cells[4].len())));
        } else {
            rows.push((id.to_string(), cells[2].to_string()));
        }
    }
    (rows, nc)
}

#[test]
fn catalogue_matches_checker() {
    let (rows, nc) = parse_catalogue(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/ace/rules.md"));
    let mut a = rows.clone();
    let mut b: Vec<(String, String)> = Rule::all().map(|r| (r.id().to_string(), format!("{r:?}"))).collect();
    a.sort();
    b.sort();
    assert_eq!(a, b, "docs/ref/ace/rules.md and the ace::Rule enum disagree (id, name)");
    assert!(!rows.is_empty() && nc.len() >= 8);
    for (id, len) in &nc {
        assert!(*len >= 8, "{id}: a not-checkable row needs its statement and the reason");
    }
    eprintln!("ace catalogue: {} checked rules matched against {} Rule variants, {} not-checkable rows", rows.len(), Rule::all().count(), nc.len());
}
