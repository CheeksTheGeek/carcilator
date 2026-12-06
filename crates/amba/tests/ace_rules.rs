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

/// A DVM request of `mgr`: Modifiable Non-cacheable, one beat, the payload in the address (H D13.2.3).
fn dvm_req(mgr: usize, kind: Kind, addr: u64, id: u32, cache: u8) -> AReq {
    let mut r = areq(mgr, kind, addr, id);
    r.addr = addr;
    r.len = 0;
    r.cache = cache;
    r
}

const SYNC: u64 = (1 << 15) | (4 << 12);

/// Manager 0 sends a DVM Sync, manager 1 receives it on AC, answers, manager 0 gets the R response, manager 1 issues its DVM Complete and manager 0 gets the DVM Complete on AC.
/// `bad`: 0 clean, 1 the Sync has a cacheable ARCACHE (DVM-1), 3 the AC carries another payload (DVM-3), 4 R before the CR (DVM-4), 5 the DVM Complete reaches the initiator
/// before the recipient's (DVM-5).
fn dvm_flow(bad: u8) -> Checker {
    let mut t = Tb::new();
    t.req(dvm_req(0, Kind::DvmMessage, SYNC, 5, if bad == 1 { 0b1111 } else { 0b0010 }));
    t.ev(Ev::Ac { mgr: 1, addr: if bad == 3 { SYNC | 0x40 } else { SYNC }, snoop: 0b1111 });
    if bad != 4 {
        t.ev(Ev::Cr { mgr: 1, resp: 0 });
    }
    t.ev(Ev::R { mgr: 0, id: 5, last: true, resp: 0 });
    t.ev(Ev::Rack { mgr: 0 });
    if bad == 4 {
        t.ev(Ev::Cr { mgr: 1, resp: 0 });
    }
    if bad == 5 {
        t.ev(Ev::Ac { mgr: 0, addr: 0, snoop: 0b1110 });
        t.ev(Ev::Cr { mgr: 0, resp: 0 });
    }
    t.req(dvm_req(1, Kind::DvmComplete, 0, 9, 0b0010));
    t.ev(Ev::R { mgr: 1, id: 9, last: true, resp: 0 });
    t.ev(Ev::Rack { mgr: 1 });
    if bad != 5 {
        t.ev(Ev::Ac { mgr: 0, addr: 0, snoop: 0b1110 });
        t.ev(Ev::Cr { mgr: 0, resp: 0 });
    }
    t.done()
}

/// A two-part DVM message of manager 0 (first part with ARADDR[0] set): the second part must follow with the same ID and nothing in between; `bad` 1: another read comes
/// between, 2: the second part has another ID (DVM-2).
fn dvm_two_part(bad: u8) -> Checker {
    let mut t = Tb::new();
    let first = (3 << 12) | 1;
    t.req(dvm_req(0, Kind::DvmMessage, first, 5, 0b0010));
    t.ev(Ev::Ac { mgr: 1, addr: first, snoop: 0b1111 });
    t.ev(Ev::Cr { mgr: 1, resp: 0 });
    t.ev(Ev::R { mgr: 0, id: 5, last: true, resp: 0 });
    t.ev(Ev::Rack { mgr: 0 });
    if bad == 1 {
        t.req(areq(0, Kind::ReadShared, A, 1));
        return t.done();
    }
    let id = if bad == 2 { 6 } else { 5 };
    t.req(dvm_req(0, Kind::DvmMessage, 0x1230, id, 0b0010));
    t.ev(Ev::Ac { mgr: 1, addr: 0x1230, snoop: 0b1111 });
    t.ev(Ev::Cr { mgr: 1, resp: 0 });
    t.ev(Ev::R { mgr: 0, id, last: true, resp: 0 });
    t.ev(Ev::Rack { mgr: 0 });
    t.done()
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
    // DVM (H D13)
    v.push((DvmFields, |m| dvm_flow(u8::from(m))));
    v.push((DvmTwoPart, |m| dvm_two_part(if m { 2 } else { 0 })));
    v.push((DvmDistribution, |m| dvm_flow(if m { 3 } else { 0 })));
    v.push((DvmCollect, |m| dvm_flow(if m { 4 } else { 0 })));
    v.push((DvmSyncComplete, |m| dvm_flow(if m { 5 } else { 0 })));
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

/// DVM-2, the other half: another transaction between the two parts of a DVM message.
#[test]
fn nothing_may_come_between_the_parts_of_a_dvm_message() {
    assert!(dvm_two_part(0).violations.is_empty());
    assert!(dvm_two_part(1).fired(Rule::DvmTwoPart));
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

// ---- report-site tests: a rule reported from several places must be caught at each of them (site-level mutation run, tools/mutate/run.sh);
// each asserts the text of the site's own report.

fn said(ck: &Checker, rule: Rule, text: &str) -> bool {
    ck.violations.iter().any(|v| v.rule == rule && v.msg.contains(text))
}

#[test]
fn site_write_clean_with_awunique() {
    let mut t = Tb::new();
    t.rd(0, Kind::ReadUnique, A, 1, 4);
    let mut r = areq(0, Kind::WriteClean, A, 2);
    r.unique = true;
    t.req(r);
    t.ev(Ev::B { mgr: 0, id: 2, resp: 0 });
    t.ev(Ev::Wack { mgr: 0 });
    let ck = t.done();
    assert!(said(&ck, Rule::AwUniqueValue, "WriteClean with AWUNIQUE"), "{:?}", ck.violations);
}

#[test]
fn site_snoop_data_before_a_cr_without_datatransfer() {
    let mut t = Tb::new();
    t.ev(Ev::Ac { mgr: 0, addr: A, snoop: encode_snoop(Kind::ReadOnce) });
    t.ev(Ev::Cd { mgr: 0, last: false });
    t.ev(Ev::Cr { mgr: 0, resp: 0 });
    assert!(said(&t.ck, Rule::CdMismatch, "snoop data sent but DataTransfer is LOW"), "{:?}", t.ck.violations);
}

#[test]
fn site_clean_shared_from_a_dirty_line() {
    let mut t = Tb::new();
    t.rd(0, Kind::ReadUnique, A, 1, 4);
    t.rd(0, Kind::CleanShared, A, 2, 0);
    let ck = t.done();
    assert!(said(&ck, Rule::CmoStart, "CleanShared from a Dirty line"), "{:?}", ck.violations);
}

#[test]
fn site_evict_from_a_line_that_cannot_be_clean_valid() {
    let mut t = Tb::new();
    t.wr(0, Kind::Evict, A, 1);
    let ck = t.done();
    assert!(said(&ck, Rule::EvictStart, "Evict line"), "{:?}", ck.violations);
}

#[test]
fn site_dvm_complete_on_ac_with_an_address() {
    let mut t = Tb::new();
    t.req(dvm_req(0, Kind::DvmMessage, SYNC, 5, 0b0010));
    t.ev(Ev::Ac { mgr: 1, addr: SYNC, snoop: 0b1111 });
    t.ev(Ev::Cr { mgr: 1, resp: 0 });
    t.ev(Ev::R { mgr: 0, id: 5, last: true, resp: 0 });
    t.ev(Ev::Rack { mgr: 0 });
    t.req(dvm_req(1, Kind::DvmComplete, 0, 9, 0b0010));
    t.ev(Ev::R { mgr: 1, id: 9, last: true, resp: 0 });
    t.ev(Ev::Rack { mgr: 1 });
    t.ev(Ev::Ac { mgr: 0, addr: 0x40, snoop: 0b1110 });
    t.ev(Ev::Cr { mgr: 0, resp: 0 });
    let ck = t.done();
    assert!(said(&ck, Rule::DvmFields, "DVM Complete on AC with ACADDR 0x40"), "{:?}", ck.violations);
}

#[test]
fn site_exokay_on_b_for_a_write_that_is_not_write_no_snoop() {
    let mut t = Tb::new();
    let mut r = areq(0, Kind::WriteUnique, A, 1);
    r.lock = true;
    t.req(r);
    t.ev(Ev::B { mgr: 0, id: 1, resp: 1 });
    t.ev(Ev::Wack { mgr: 0 });
    let ck = t.done();
    assert!(said(&ck, Rule::ExokayKind, "EXOKAY for WriteUnique"), "{:?}", ck.violations);
}

#[test]
fn site_exokay_on_b_without_awlock() {
    let mut t = Tb::new();
    t.req(areq(0, Kind::WriteNoSnoop, A, 1));
    t.ev(Ev::B { mgr: 0, id: 1, resp: 1 });
    t.ev(Ev::Wack { mgr: 0 });
    let ck = t.done();
    assert!(said(&ck, Rule::ExokayNeedsLock, "with AWLOCK deasserted"), "{:?}", ck.violations);
}

#[test]
fn site_snoop_response_fits_no_possible_state() {
    let mut t = Tb::new();
    t.rd(0, Kind::ReadUnique, A, 1, 0);
    t.trans(0, A, St::I, St::UC, rd_why(Kind::ReadUnique, false, false));
    t.snoop(0, Kind::ReadUnique, A, 0x9);
    let ck = t.done();
    assert!(said(&ck, Rule::RespVsState, "fits none of the possible states"), "{:?}", ck.violations);
}

#[test]
fn site_silent_drop_of_a_dirty_line() {
    let mut t = Tb::new();
    t.rd(0, Kind::ReadUnique, A, 1, 4);
    t.trans(0, A, St::I, St::UD, rd_why(Kind::ReadUnique, false, true));
    t.trans(0, A, St::UD, St::I, Why::Drop);
    let ck = t.done();
    assert!(said(&ck, Rule::LocalTransition, "silent drop"), "{:?}", ck.violations);
}

#[test]
fn site_rack_before_the_response_completed() {
    let mut t = Tb::new();
    t.req(areq(0, Kind::ReadShared, A, 1));
    t.ev(Ev::R { mgr: 0, id: 1, last: false, resp: 0 });
    t.ev(Ev::Rack { mgr: 0 });
    assert!(said(&t.ck, Rule::RackTiming, "RACK before the response completed"), "{:?}", t.ck.violations);
}

/// H D13.2.2 step 7 / E C12.3.2 step 7: the interconnect sends the DVM Complete to the initiator "when it has received a DVM Complete from each participating
/// component"; with no participating component (one ACE manager, the others ACE-Lite: they take no snoops) that is at once, and no AC handshake of a recipient records
/// the Sync: the checker must still know it from its request.
fn lone_sync(bad: u8) -> Checker {
    let mut c = AceCfg::new(vec![Class::Ace, Class::Lite, Class::Ace5Lite], 16, 64);
    c.barriers = true;
    let mut t = Tb::with(c);
    // bad 3: a non-Sync message (type 3) is no Sync to complete
    let msg = if bad == 3 { 3 << 12 } else { SYNC };
    t.req(dvm_req(0, Kind::DvmMessage, msg, 5, 0b0010));
    t.ev(Ev::R { mgr: 0, id: 5, last: true, resp: 0 });
    t.ev(Ev::Rack { mgr: 0 });
    // bad 2: the Complete goes to the ACE-Lite manager that initiated nothing, bad 4: a second Complete follows
    let to = if bad == 2 { 1 } else { 0 };
    if bad != 1 {
        t.ev(Ev::Ac { mgr: to, addr: 0, snoop: 0b1110 });
        t.ev(Ev::Cr { mgr: to, resp: 0 });
    }
    if bad == 4 {
        t.ev(Ev::Ac { mgr: 0, addr: 0, snoop: 0b1110 });
        t.ev(Ev::Cr { mgr: 0, resp: 0 });
    }
    t.done()
}

#[test]
fn a_sync_with_no_recipient_is_completed_to_its_initiator_at_once() {
    let ck = lone_sync(0);
    assert!(ck.violations.is_empty(), "{:?}", ck.violations);
    // two Syncs one after the other, each with its own Complete
    let mut c = AceCfg::new(vec![Class::Ace, Class::Lite], 16, 64);
    c.barriers = true;
    let mut t = Tb::with(c);
    for id in [5u32, 6] {
        t.req(dvm_req(0, Kind::DvmMessage, SYNC, id, 0b0010));
        t.ev(Ev::R { mgr: 0, id, last: true, resp: 0 });
        t.ev(Ev::Rack { mgr: 0 });
        t.ev(Ev::Ac { mgr: 0, addr: 0, snoop: 0b1110 });
        t.ev(Ev::Cr { mgr: 0, resp: 0 });
    }
    assert!(t.done().violations.is_empty());
}

#[test]
fn a_dvm_complete_on_ac_without_the_sync_it_completes_is_dvm_5() {
    // the Sync's Complete never sent is no violation of DVM-5 here (the run just ends); the three that are:
    // a Complete to a manager that initiated no Sync, a second Complete, a Complete for a message that is no Sync
    for bad in [2u8, 3, 4] {
        let ck = lone_sync(bad);
        assert!(said(&ck, Rule::DvmSyncComplete, "DVM Complete on AC for no DVM Sync"), "bad {bad}: {:?}", ck.violations);
        assert!(ck.violations.iter().all(|v| v.rule == Rule::DvmSyncComplete), "bad {bad}: DVM-5 alone: {:?}", ck.violations);
    }
    // no Sync at all
    let mut t = Tb::new();
    t.ev(Ev::Ac { mgr: 0, addr: 0, snoop: 0b1110 });
    assert!(said(&t.ck, Rule::DvmSyncComplete, "DVM Complete on AC for no DVM Sync"), "{:?}", t.ck.violations);
    // with recipients the old rule stands: the Complete to the initiator needs the recipients' Completes
    let ck = dvm_flow(5);
    assert!(said(&ck, Rule::DvmSyncComplete, "DVM Complete to the initiator with Completes"), "{:?}", ck.violations);
}

/// Two Syncs in flight (E C12.2: a component counts the Completes it owes and the Completes name no Sync): S_A of manager 2 (recipients 0, 1) and S_B of manager 1
/// (recipients 0, 2) reach manager 0 in the order S_A, S_B and the others as listed. The Completes of a manager are the Completes of its Syncs in the order they reached
/// it: manager 0's first Complete is S_A's, so S_B (initiator 1) is complete only after manager 0's second. `bad`: 0 the legal order, 1 the Complete of S_B's initiator
/// goes out after manager 0's first Complete only (the pre-fix interconnect: the Complete was attributed to the Sync answered first).
fn overlapping_syncs(bad: u8) -> Checker {
    let mut c = AceCfg::new(vec![Class::Ace, Class::Ace, Class::Ace], 16, 64);
    c.barriers = true;
    let mut t = Tb::with(c);
    let (sa, sb) = (SYNC | 0x40, SYNC | 0x80);
    t.req(dvm_req(2, Kind::DvmMessage, sa, 25, 0b0010));
    t.req(dvm_req(1, Kind::DvmMessage, sb, 10, 0b0010));
    for (m, a) in [(0usize, sa), (0, sb), (2, sb), (1, sa)] {
        t.ev(Ev::Ac { mgr: m, addr: a, snoop: 0b1111 });
        t.ev(Ev::Cr { mgr: m, resp: 0 });
    }
    for (m, id) in [(2usize, 25u32), (1, 10)] {
        t.ev(Ev::R { mgr: m, id, last: true, resp: 0 });
        t.ev(Ev::Rack { mgr: m });
    }
    let complete = |t: &mut Tb, m: usize, id: u32| {
        t.req(dvm_req(m, Kind::DvmComplete, 0, id, 0b0010));
        t.ev(Ev::R { mgr: m, id, last: true, resp: 0 });
        t.ev(Ev::Rack { mgr: m });
    };
    let to_initiator = |t: &mut Tb, m: usize| {
        t.ev(Ev::Ac { mgr: m, addr: 0, snoop: 0b1110 });
        t.ev(Ev::Cr { mgr: m, resp: 0 });
    };
    complete(&mut t, 1, 31); // S_A at manager 1 (the only Sync that reached it)
    complete(&mut t, 2, 32); // S_B at manager 2
    complete(&mut t, 0, 33); // the first Sync that reached manager 0: S_A
    to_initiator(&mut t, 2); // S_A: managers 0 and 1 have completed it
    if bad == 0 {
        complete(&mut t, 0, 34); // S_B at manager 0
    }
    to_initiator(&mut t, 1); // S_B
    if bad == 1 {
        complete(&mut t, 0, 34);
    }
    t.done()
}

#[test]
fn overlapping_syncs_are_completed_in_the_order_they_reached_each_manager() {
    let ck = overlapping_syncs(0);
    assert!(ck.violations.is_empty(), "{:?}", ck.violations);
    let ck = overlapping_syncs(1);
    assert!(said(&ck, Rule::DvmSyncComplete, "DVM Complete to the initiator with Completes 0b100 of recipients 0b101"), "{:?}", ck.violations);
    assert_eq!(ck.violations.iter().filter(|v| v.rule == Rule::DvmSyncComplete).count(), 1, "{:?}", ck.violations);
    assert!(ck.violations.iter().all(|v| v.rule == Rule::DvmSyncComplete), "DVM-5 alone: {:?}", ck.violations);
}

#[test]
fn site_dvm_complete_without_a_sync_before_its_ac_and_incomplete() {
    // no Sync at all
    let mut t = Tb::new();
    t.req(dvm_req(1, Kind::DvmComplete, 0, 9, 0b0010));
    assert!(said(&t.ck, Rule::DvmSyncComplete, "no DVM Sync to complete"), "{:?}", t.ck.violations);
    // three ACE managers: the Sync reached manager 1 only, manager 2 completes before its AC handshake
    let mut c = AceCfg::new(vec![Class::Ace, Class::Ace, Class::Ace], 16, 64);
    c.barriers = true;
    let mut t = Tb::with(c);
    t.req(dvm_req(0, Kind::DvmMessage, SYNC, 5, 0b0010));
    t.ev(Ev::Ac { mgr: 1, addr: SYNC, snoop: 0b1111 });
    t.ev(Ev::Cr { mgr: 1, resp: 0 });
    t.req(dvm_req(2, Kind::DvmComplete, 0, 9, 0b0010));
    assert!(said(&t.ck, Rule::DvmSyncComplete, "before the Sync's AC handshake"), "{:?}", t.ck.violations);
    // the Complete reaches the initiator before the recipients' Completes
    let ck = dvm_flow(5);
    assert!(said(&ck, Rule::DvmSyncComplete, "DVM Complete to the initiator with Completes"), "{:?}", ck.violations);
}

// ---- limits found by the limit mutants (tools/mutate/run.sh, `lit:` kind): the boundary itself, not one step inside it

#[test]
fn write_back_incr_may_have_16_beats_and_not_17() {
    let wb = |len: u8| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::WriteBack, A, 2);
        r.len = len;
        r.size = 0;
        t.req(r);
        t.ck
    };
    assert!(!wb(15).fired(Rule::WbWithinLine), "16 one-byte beats inside a line are legal");
    assert!(wb(16).fired(Rule::WbWithinLine), "17 beats are over the 16-beat limit");
}

#[test]
fn write_back_wrap_may_fill_the_line_and_not_more() {
    let wb = |len: u8| {
        let mut t = Tb::new();
        let mut r = areq(0, Kind::WriteBack, A, 2);
        r.burst = amba::types::WRAP;
        r.len = len;
        r.size = 4;
        t.req(r);
        t.ck
    };
    assert!(!wb(3).fired(Rule::WbWithinLine), "4 beats of 16 bytes fill a 64-byte line exactly");
    assert!(wb(7).fired(Rule::WbWithinLine), "8 beats of 16 bytes are two lines");
}
