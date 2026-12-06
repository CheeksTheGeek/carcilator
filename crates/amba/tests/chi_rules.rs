// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per CHI checker rule. Each scenario is a legal trace (`mutate = false`: zero violations) plus exactly one
//! mutation (`mutate = true`: must trigger the named rule). The catalogue gate compares `docs/ref/chi/rules.md` with the `Rule` enum
//! in both directions and prints its match counts.

#![allow(clippy::type_complexity)]

mod dvm_ref;

use amba::chi::op::*;
use amba::chi::*;

const RN: u16 = 1;
const RN2: u16 = 2;
const HN: u16 = 10;
const SN: u16 = 20;
const A: u64 = 0x1000;
const B: u64 = 0x2000;
const FULL: u64 = 0xFFFF_FFFF;

/// Link 0: RN (A side) to HN (B side), REQ flows A to B; link 1: HN to SN; link 2: RN2 to HN (the snooped RN-F of a Direct Cache Transfer).
struct Tb {
    ck: Checker,
    c: u64,
}

fn req_dir() -> Dir {
    Dir::AtoB
}

impl Tb {
    /// Links in RUN with no credits.
    fn up() -> Tb {
        let mut t = Tb::raw();
        for l in 0..3 {
            for d in [Dir::AtoB, Dir::BtoA] {
                t.ev(Ev::Active { link: l, dir: d, req: true, ack: false });
                t.ev(Ev::Active { link: l, dir: d, req: true, ack: true });
            }
        }
        t
    }
    fn raw() -> Tb {
        Tb { ck: Checker::new(ChiCfg::new(vec![LinkCfg { req_dir: req_dir(), sn_link: false }, LinkCfg { req_dir: req_dir(), sn_link: true }, LinkCfg { req_dir: req_dir(), sn_link: false }], 32)), c: 0 }
    }
    fn ev(&mut self, e: Ev) {
        self.c += 1;
        self.ck.event(self.c, e);
    }
    fn same(&mut self, e: Ev) {
        self.ck.event(self.c, e);
    }
    /// A flit on link 0 with its own fresh L-credit.
    fn send(&mut self, dir: Dir, f: Flit) {
        self.ev(Ev::Lcrd { link: 0, dir, ch: f.ch });
        self.ev(Ev::Flit { link: 0, dir, flit: f });
    }
    /// A flit on link `link` with its own fresh L-credit.
    fn on_link(&mut self, link: usize, dir: Dir, f: Flit) {
        self.ev(Ev::Lcrd { link, dir, ch: f.ch });
        self.ev(Ev::Flit { link, dir, flit: f });
    }
    fn put_hn(&mut self, f: Flit) {
        self.send(Dir::AtoB, f);
    }
    fn put_rn(&mut self, f: Flit) {
        self.send(Dir::BtoA, f);
    }
    fn state(&mut self, node: u16, addr: u64, from: St, to: St, why: Why) {
        self.ev(Ev::State { node, addr, from, to, why });
    }
    fn done(mut self) -> Checker {
        self.ck.finish();
        self.ck
    }

    // ----- flows ------------------------------------------------------------------------------------------------------------
    fn read(&mut self, f: Flit, dbid: u16, resp: u8) {
        let (src, txn, ack) = (f.src, f.txn, f.exp_ack);
        self.put_hn(f);
        self.data(src, txn, dbid, COMP_DATA, resp, [0, 2]);
        if ack {
            self.put_hn(Flit { ch: Ch::Rsp, src, tgt: HN, txn: dbid, opcode: COMP_ACK, ..Default::default() });
        }
    }
    fn data(&mut self, tgt: u16, txn: u16, dbid: u16, opcode: u8, resp: u8, ids: [u8; 2]) {
        for id in ids {
            self.put_rn(Flit { ch: Ch::Dat, src: HN, tgt, txn, opcode, resp, dbid, home_nid: HN, data_id: id, ..Default::default() });
        }
    }
    fn dataless(&mut self, f: Flit, dbid: u16, resp: u8) {
        let (src, txn, ack) = (f.src, f.txn, f.exp_ack);
        self.put_hn(f);
        self.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: src, txn, opcode: COMP, resp, dbid, ..Default::default() });
        if ack {
            self.put_hn(Flit { ch: Ch::Rsp, src, tgt: HN, txn: dbid, opcode: COMP_ACK, ..Default::default() });
        }
    }
    fn wdata(&mut self, src: u16, dbid: u16, opcode: u8, resp: u8, be: u64) {
        for id in [0u8, 2] {
            self.put_hn(Flit { ch: Ch::Dat, src, tgt: HN, txn: dbid, opcode, resp, data_id: id, be, ..Default::default() });
        }
    }
    fn write_cb(&mut self, f: Flit, dbid: u16, resp: u8) {
        let (src, txn) = (f.src, f.txn);
        self.put_hn(f);
        self.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: src, txn, opcode: COMP_DBID_RESP, dbid, ..Default::default() });
        self.wdata(src, dbid, COPY_BACK_WR_DATA, resp, FULL);
    }
    fn snoop(&mut self, txn: u16, opc: u8, addr: u64, resp_opc: u8, resp: u8) {
        self.put_rn(Flit { ch: Ch::Snp, src: HN, tgt: RN, txn, opcode: opc, addr, ..Default::default() });
        self.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn, opcode: resp_opc, resp, ..Default::default() });
    }
}

/// A well formed request of the given opcode.
fn rq(opc: u8, src: u16, txn: u16, addr: u64) -> Flit {
    let nosnp = matches!(opc, READ_NO_SNP | WRITE_NO_SNP_FULL | WRITE_NO_SNP_PTL);
    let need_ack = matches!(opc, READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | CLEAN_UNIQUE | MAKE_UNIQUE);
    Flit {
        ch: Ch::Req,
        src,
        tgt: HN,
        txn,
        opcode: opc,
        addr,
        size: if matches!(opc, WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL) { 5 } else { 6 },
        allow_retry: true,
        mem_attr: 0b0101,
        snp_attr: !nosnp,
        exp_ack: need_ack,
        ..Default::default()
    }
}

/// A ReadShared of RN answered by Direct Memory Transfer (the Subordinate sends the data to the Requester, the Home routes it). `bad`: 0 clean,
/// 1 `ReturnTxnID` names no request (DMT-1), 2 the Subordinate's data carries a wrong SrcID (DMT-2), 3 the CompAck goes to the data's SrcID (DMT-3).
fn dmt_flow(bad: u8) -> Checker {
    let mut t = Tb::up();
    t.put_hn(rq(READ_SHARED, RN, 5, A));
    let ret_txn = if bad == 1 { 6 } else { 5 };
    if bad == 4 {
        // the request is an Exclusive read: its data must not come directly (E.b 6.3.1)
        t = Tb::up();
        let mut f = rq(READ_SHARED, RN, 5, A);
        f.excl = true;
        t.put_hn(f);
    }
    t.on_link(1, Dir::AtoB, Flit { ch: Ch::Req, src: HN, tgt: SN, txn: 100, opcode: READ_NO_SNP, addr: A, size: 6, allow_retry: true, mem_attr: 0b0101, ret_nid: RN, ret_txn, ..Default::default() });
    for id in [0u8, 2] {
        let src = if bad == 2 { SN + 1 } else { SN };
        t.on_link(1, Dir::BtoA, Flit { ch: Ch::Dat, src, tgt: RN, txn: ret_txn, opcode: COMP_DATA, resp: 0b010, dbid: 100, home_nid: HN, data_id: id, ..Default::default() });
    }
    for id in [0u8, 2] {
        t.put_rn(Flit { ch: Ch::Dat, src: SN, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0b010, dbid: 100, home_nid: HN, data_id: id, ..Default::default() });
    }
    t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: if bad == 3 { SN } else { HN }, txn: 100, opcode: COMP_ACK, ..Default::default() });
    t.done()
}

/// RN's ReadShared answered by Direct Cache Transfer: the Home snoops RN2 with SnpSharedFwd, RN2 sends CompData to RN and SnpResp_SC_Fwded_SC to the Home.
/// `bad`: 0 clean, 1 the snoop's FwdTxnID names no read (DCT-1), 2 the forwarded data has a wrong HomeNID (DCT-2), 3 FwdState disagrees with the data (DCT-3).
fn dct_flow(bad: u8, data_first: bool) -> Checker {
    let mut t = Tb::up();
    t.put_hn(rq(READ_SHARED, RN, 5, A));
    let fwd_txn = if bad == 1 { 6 } else { 5 };
    t.on_link(2, Dir::BtoA, Flit { ch: Ch::Snp, src: HN, txn: 30, opcode: SNP_SHARED_FWD, addr: A, fwd_nid: RN, fwd_txn, ..Default::default() });
    let home_nid = if bad == 2 { HN + 1 } else { HN };
    let fwd_state = if bad == 3 { 0b010 } else { 0b001 };
    let (fwd_data, resp) = (
        |t: &mut Tb, home_nid: u16| {
            for id in [0u8, 2] {
                t.on_link(2, Dir::AtoB, Flit { ch: Ch::Dat, src: RN2, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0b001, dbid: 30, home_nid, data_id: id, ..Default::default() });
            }
        },
        |t: &mut Tb, fwd_state: u8| t.on_link(2, Dir::AtoB, Flit { ch: Ch::Rsp, src: RN2, tgt: HN, txn: 30, opcode: SNP_RESP_FWDED, resp: 0b001, fwd_state, ..Default::default() }),
    );
    if data_first {
        fwd_data(&mut t, home_nid);
        resp(&mut t, fwd_state);
    } else {
        resp(&mut t, fwd_state);
        fwd_data(&mut t, home_nid);
    }
    for id in [0u8, 2] {
        t.put_rn(Flit { ch: Ch::Dat, src: RN2, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0b001, dbid: 30, home_nid, data_id: id, ..Default::default() });
    }
    t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: home_nid, txn: 30, opcode: COMP_ACK, ..Default::default() });
    t.done()
}

/// An RN-I WriteUniqueFull completed by Direct Write-data Transfer (DoDWT = 1): the Subordinate hands the Requester a DBIDResp, the Requester's data goes to the
/// Subordinate, the Subordinate answers the Home with Comp. `bad`: 0 clean, 1 the Subordinate answers with CompDBIDResp (DWT-1), 2 the data goes to the Home (DWT-2).
fn dwt_flow(bad: u8) -> Checker {
    let mut t = Tb::up();
    let mut f = rq(WRITE_UNIQUE_FULL, RN, 5, A);
    f.exp_ack = false;
    t.put_hn(f);
    t.on_link(1, Dir::AtoB, Flit { ch: Ch::Req, src: HN, tgt: SN, txn: 100, opcode: WRITE_NO_SNP_FULL, addr: A, size: 6, allow_retry: true, mem_attr: 0b0101, snp_attr: true, ret_nid: RN, ret_txn: 5, ..Default::default() });
    let opcode = if bad == 1 { COMP_DBID_RESP } else { DBID_RESP };
    let dbidresp = Flit { ch: Ch::Rsp, src: SN, tgt: RN, txn: 5, opcode, dbid: 3, ..Default::default() };
    t.on_link(1, Dir::BtoA, dbidresp.clone());
    t.put_rn(dbidresp);
    for id in [0u8, 2] {
        let d = Flit { ch: Ch::Dat, src: RN, tgt: if bad == 2 { HN } else { SN }, txn: 3, opcode: NON_COPY_BACK_WR_DATA, data_id: id, be: FULL, ..Default::default() };
        t.put_hn(d.clone());
        t.on_link(1, Dir::AtoB, d);
    }
    t.on_link(1, Dir::BtoA, Flit { ch: Ch::Rsp, src: SN, tgt: HN, txn: 100, opcode: COMP, dbid: 3, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 5, opcode: COMP, dbid: 3, ..Default::default() });
    t.done()
}

/// An Exclusive ReadShared answered by the Home. `bad`: 0 clean (Exclusive Okay), 1 the request has no Excl but the data says Exclusive Okay (EXC-1).
fn excl_flow(bad: u8) -> Checker {
    let mut t = Tb::up();
    let mut f = rq(READ_SHARED, RN, 5, A);
    f.excl = bad == 0;
    t.put_hn(f);
    for id in [0u8, 2] {
        t.put_rn(Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0b010, dbid: 7, home_nid: HN, data_id: id, resp_err: 1, ..Default::default() });
    }
    t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn: 7, opcode: COMP_ACK, ..Default::default() });
    t.done()
}

/// An AtomicLoad (ADD, 8 bytes at +8) completed by the Home. `bad`: 0 clean, 1 misaligned address (ATM-1), 2 CompData with a cached state (ATM-2), 3 byte enables outside
/// the window of the operand (ATM-3).
fn atomic_flow(bad: u8) -> Checker {
    let mut t = Tb::up();
    let addr = A + if bad == 1 { 9 } else { 8 };
    t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, txn: 5, opcode: ATOMIC_LOAD_ADD, addr, size: 3, allow_retry: true, mem_attr: 0b0101, snp_attr: true, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 5, opcode: DBID_RESP, dbid: 3, ..Default::default() });
    let be = if bad == 3 { 0x1_FF00u64 } else { 0xFF00 };
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 3, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be, ..Default::default() });
    let resp = if bad == 2 { 0b010 } else { 0 };
    t.put_rn(Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 5, opcode: COMP_DATA, resp, dbid: 3, home_nid: HN, data_id: 0, be: 0xFF00, ..Default::default() });
    t.done()
}

const ATOMIC_LOAD_ADD: u8 = 0x30;

/// A DVMOp(Sync) of RN with its payload, broadcast by the Miscellaneous Node to RN2 (link 2) as two SnpDVMOp parts, answered, completed. `bad`: 0 clean, 1 Addr[3] set (DVM-1),
/// 2 part 2 carries another payload (DVM-2), 3 RN2 answers after part 1 (DVM-3), 4 the Sync is sent while an earlier DVMOp has no Comp (DVM-4), 5 Comp before the SnpResp (DVM-5).
fn dvm_flow(bad: u8) -> Checker {
    let mut t = Tb::up();
    t.ck.set_dvm_links(0b100);
    let payload: u64 = 0x1234_5678_9AB0;
    let mut addr: u64 = 0x4_0000_0000 | (4 << 11) | (0x15 << 4);
    if bad == 1 {
        addr |= 8;
    }
    let dvm = |txn: u16, addr: u64| Flit { ch: Ch::Req, src: RN, tgt: HN, txn, opcode: DVM_OP, addr, size: 3, allow_retry: true, snp_attr: true, ..Default::default() };
    if bad == 4 {
        t.put_hn(dvm(0x401, 0x4_0000_0000 | (0x12 << 4)));
    }
    t.put_hn(dvm(0x400, addr));
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 0x400, opcode: DBID_RESP, dbid: 0x800, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 0x800, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be: 0xFF, data: [payload, 0, 0, 0], ..Default::default() });
    // E.b 8.2.2 Table 8-8: the two parts are what the request address and the payload make of them
    let want = dvm_ref::parts(addr, payload, 48);
    let part = |k: usize| Flit { ch: Ch::Snp, src: HN, txn: 40, opcode: SNP_DVM_OP, addr: want[k].0, fwd_nid: want[k].1, fwd_txn: want[k].2.into(), ..Default::default() };
    let p1 = part(0);
    let p2 = Flit { addr: if bad == 2 { want[1].0 ^ (1 << 20) } else { want[1].0 }, ..part(1) };
    let resp = Flit { ch: Ch::Rsp, src: RN2, tgt: HN, txn: 40, opcode: SNP_RESP, ..Default::default() };
    t.on_link(2, Dir::BtoA, p1);
    if bad == 3 {
        t.on_link(2, Dir::AtoB, resp.clone());
    }
    t.on_link(2, Dir::BtoA, p2);
    if bad != 3 && bad != 5 {
        t.on_link(2, Dir::AtoB, resp.clone());
    }
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 0x400, opcode: COMP, dbid: 0x800, ..Default::default() });
    if bad == 5 {
        t.on_link(2, Dir::AtoB, resp);
    }
    t.done()
}

fn lflit(ch: Ch) -> Flit {
    Flit { ch, opcode: 0, ..Default::default() }
}

type Scenario = fn(bool) -> Checker;

fn scenarios() -> Vec<(Rule, Scenario)> {
    use Rule::*;
    let mut v: Vec<(Rule, Scenario)> = Vec::new();
    // ----- link layer ----------------------------------------------------------------------------------------------------------
    v.push((NoCredit, |m| {
        let mut t = Tb::up();
        if !m {
            t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
        }
        t.ev(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Req) });
        t.done()
    }));
    v.push((CreditOverflow, |m| {
        let mut t = Tb::up();
        let n = if m { 16 } else { 15 };
        for _ in 0..n {
            t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Dat });
        }
        for _ in 0..n {
            t.ev(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Dat) });
        }
        t.done()
    }));
    v.push((CreditSameCycle, |m| {
        let mut t = Tb::up();
        t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Rsp });
        if m {
            t.same(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Rsp) });
        } else {
            t.ev(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Rsp) });
        }
        t.done()
    }));
    v.push((FlitInactive, |m| {
        let mut t = if m { Tb::raw() } else { Tb::up() };
        t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
        t.ev(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Req) });
        t.done()
    }));
    v.push((CreditInactive, |m| {
        let mut t = Tb::raw();
        t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: true, ack: false });
        if m {
            t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
            t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: true, ack: true });
            t.ev(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Req) });
        } else {
            t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: true, ack: true });
            t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
            t.ev(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Req) });
        }
        t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: false, ack: true });
        t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: false, ack: false });
        t.done()
    }));
    v.push((CreditLeak, |m| {
        let mut t = Tb::up();
        for _ in 0..2 {
            t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
        }
        t.ev(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Req) });
        t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: false, ack: true });
        if !m {
            t.ev(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Req) });
        }
        t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: false, ack: false });
        t.done()
    }));
    v.push((LinkStateSeq, |m| {
        let mut t = Tb::raw();
        if !m {
            t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: true, ack: false });
        }
        t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: true, ack: true });
        t.done()
    }));
    // ----- opcodes and request fields -------------------------------------------------------------------------------------------
    v.push((ReservedOpcode, |m| {
        let mut t = Tb::up();
        t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, opcode: if m { 0x06 } else { PREFETCH_TGT }, size: 6, ..Default::default() });
        t.done()
    }));
    v.push((ReqSize, |m| {
        let mut t = Tb::up();
        let mut f = rq(READ_SHARED, RN, 1, A);
        if m {
            f.size = 5;
        }
        t.read(f, 7, 0b001);
        t.done()
    }));
    v.push((ReqAttrs, |m| {
        let mut t = Tb::up();
        let mut f = rq(READ_SHARED, RN, 1, A);
        f.exp_ack = !m;
        t.read(f, 7, 0b001);
        t.done()
    }));
    v.push((AllowRetryFirst, |m| {
        let mut t = Tb::up();
        let mut f = rq(READ_SHARED, RN, 1, A);
        f.allow_retry = !m;
        t.read(f, 7, 0b001);
        t.done()
    }));
    v.push((ResendBeforeCredit, |m| {
        let mut t = Tb::up();
        t.put_hn(rq(READ_ONCE, RN, 1, A));
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: RETRY_ACK, pcrd: 3, ..Default::default() });
        if !m {
            t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, opcode: PCRD_GRANT, pcrd: 3, ..Default::default() });
        }
        let mut r = rq(READ_ONCE, RN, 2, A);
        r.allow_retry = false;
        r.pcrd = 3;
        t.read(r, 7, 0b000);
        t.done()
    }));
    v.push((ResendFields, |m| {
        let mut t = Tb::up();
        t.put_hn(rq(READ_ONCE, RN, 1, A));
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: RETRY_ACK, pcrd: 3, ..Default::default() });
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, opcode: PCRD_GRANT, pcrd: 3, ..Default::default() });
        let mut r = rq(READ_ONCE, RN, 2, A);
        r.allow_retry = false;
        r.pcrd = if m { 2 } else { 3 };
        t.read(r, 7, 0b000);
        t.done()
    }));
    v.push((TxnIdBusy, |m| {
        let mut t = Tb::up();
        t.put_hn(rq(READ_ONCE, RN, 1, A));
        t.put_hn(rq(READ_ONCE, RN, if m { 1 } else { 2 }, B));
        let (a, b) = (1u16, if m { 1u16 } else { 2 });
        for (txn, dbid) in [(a, 7u16), (b, 8)] {
            t.data(RN, txn, dbid, COMP_DATA, 0, [0, 2]);
        }
        t.done()
    }));
    v.push((MaxOutstanding, |m| {
        let mut t = Tb::up();
        let n: u16 = if m { 1025 } else { 1024 };
        for i in 0..n {
            t.put_hn(rq(READ_ONCE, RN, i, A));
        }
        for i in 0..n {
            t.data(RN, i, i, COMP_DATA, 0, [0, 2]);
        }
        t.done()
    }));
    v.push((PCrdReturnNoCredit, |m| {
        let mut t = Tb::up();
        if !m {
            t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, opcode: PCRD_GRANT, pcrd: 2, ..Default::default() });
        }
        t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, opcode: PCRD_RETURN, pcrd: 2, ..Default::default() });
        t.done()
    }));
    v.push((StartState, |m| {
        let mut t = Tb::up();
        let why = Why::Req { opc: READ_SHARED, resp: 0b001 };
        t.state(RN, if m { A } else { B }, St::I, St::SC, why);
        t.read(rq(READ_SHARED, RN, 1, A), 7, 0b001);
        t.state(RN, A, if m { St::SC } else { St::I }, St::SC, why);
        t.done()
    }));
    // ----- responses --------------------------------------------------------------------------------------------------------------
    v.push((UnexpectedResp, |m| {
        let mut t = Tb::up();
        t.read(rq(READ_ONCE, RN, 1, A), 7, 0);
        if m {
            t.data(RN, 9, 9, COMP_DATA, 0, [0, 2]);
        }
        t.done()
    }));
    v.push((RespNotForReq, |m| {
        let mut t = Tb::up();
        if m {
            t.put_hn(rq(READ_SHARED, RN, 1, A));
            t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP, dbid: 7, ..Default::default() });
        } else {
            t.read(rq(READ_SHARED, RN, 1, A), 7, 0b001);
        }
        t.done()
    }));
    v.push((DuplicateResp, |m| {
        let mut t = Tb::up();
        t.put_hn(rq(CLEAN_UNIQUE, RN, 1, A));
        for _ in 0..if m { 2 } else { 1 } {
            t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP, resp: 0b010, dbid: 7, ..Default::default() });
        }
        t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn: 7, opcode: COMP_ACK, ..Default::default() });
        t.done()
    }));
    v.push((ReadRespState, |m| {
        let mut t = Tb::up();
        t.read(rq(READ_CLEAN, RN, 1, A), 7, if m { 0b110 } else { 0b010 });
        t.done()
    }));
    v.push((DatalessRespState, |m| {
        let mut t = Tb::up();
        t.dataless(rq(MAKE_UNIQUE, RN, 1, A), 7, if m { 0b010 } else { 0b110 });
        t.done()
    }));
    v.push((CompAckMissing, |m| {
        let mut t = Tb::up();
        let f = rq(READ_SHARED, RN, 1, A);
        if m {
            t.put_hn(f);
            t.data(RN, 1, 7, COMP_DATA, 0b001, [0, 2]);
        } else {
            t.read(f, 7, 0b001);
        }
        t.done()
    }));
    v.push((CompAckUnexpected, |m| {
        let mut t = Tb::up();
        let f = rq(WRITE_UNIQUE_FULL, RN, 1, A);
        t.put_hn(f);
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP_DBID_RESP, dbid: 5, ..Default::default() });
        t.wdata(RN, 5, if m { NCB_WR_DATA_COMP_ACK } else { NON_COPY_BACK_WR_DATA }, 0, FULL);
        t.done()
    }));
    v.push((CopyBackCombined, |m| {
        let mut t = Tb::up();
        t.put_hn(rq(WRITE_BACK_FULL, RN, 1, A));
        if m {
            t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: DBID_RESP, dbid: 5, ..Default::default() });
        } else {
            t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP_DBID_RESP, dbid: 5, ..Default::default() });
            t.wdata(RN, 5, COPY_BACK_WR_DATA, 0b110, FULL);
        }
        t.done()
    }));
    v.push((WriteDataId, |m| {
        let mut t = Tb::up();
        t.put_hn(rq(WRITE_UNIQUE_FULL, RN, 1, A));
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP_DBID_RESP, dbid: 5, ..Default::default() });
        t.wdata(RN, if m { 6 } else { 5 }, NON_COPY_BACK_WR_DATA, 0, FULL);
        t.done()
    }));
    v.push((DbidUnique, |m| {
        let mut t = Tb::up();
        t.put_hn(rq(WRITE_UNIQUE_FULL, RN, 1, A));
        t.put_hn(rq(WRITE_UNIQUE_FULL, RN, 2, B));
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP_DBID_RESP, dbid: 5, ..Default::default() });
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 2, opcode: COMP_DBID_RESP, dbid: if m { 5 } else { 6 }, ..Default::default() });
        t.wdata(RN, 5, NON_COPY_BACK_WR_DATA, 0, FULL);
        if !m {
            t.wdata(RN, 6, NON_COPY_BACK_WR_DATA, 0, FULL);
        }
        t.done()
    }));
    v.push((CompDbidSame, |m| {
        let mut t = Tb::up();
        t.put_hn(rq(WRITE_UNIQUE_FULL, RN, 1, A));
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP, dbid: 5, ..Default::default() });
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: DBID_RESP, dbid: if m { 6 } else { 5 }, ..Default::default() });
        t.wdata(RN, if m { 6 } else { 5 }, NON_COPY_BACK_WR_DATA, 0, FULL);
        t.done()
    }));
    v.push((WriteDataState, |m| {
        let mut t = Tb::up();
        t.write_cb(rq(WRITE_BACK_FULL, RN, 1, A), 5, if m { 0b011 } else { 0b110 });
        t.done()
    }));
    v.push((FlitPend, |m| {
        let mut t = Tb::up();
        t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
        t.ev(Ev::Pend { link: 0, dir: Dir::AtoB, ch: Ch::Req });
        if m {
            // FLITPEND of another channel only, then the request flit one cycle later than its own FLITPEND
            t.ev(Ev::Pend { link: 0, dir: Dir::AtoB, ch: Ch::Rsp });
        }
        t.ev(Ev::Flit { link: 0, dir: Dir::AtoB, flit: lflit(Ch::Req) });
        t.done()
    }));
    v.push((UnknownCtl, |m| {
        let mut t = Tb::up();
        if m {
            t.ev(Ev::Unknown { link: 0, what: "txreqflitv".into() });
        }
        t.done()
    }));
    v.push((ByteEnables, |m| {
        let mut t = Tb::up();
        t.put_hn(rq(WRITE_UNIQUE_FULL, RN, 1, A));
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP_DBID_RESP, dbid: 5, ..Default::default() });
        t.wdata(RN, 5, NON_COPY_BACK_WR_DATA, 0, if m { 0xFFFF } else { FULL });
        t.done()
    }));
    v.push((DataBeats, |m| {
        let mut t = Tb::up();
        let f = rq(READ_ONCE, RN, 1, A);
        t.put_hn(f);
        t.data(RN, 1, 7, COMP_DATA, 0, if m { [0, 0] } else { [0, 2] });
        if m {
            t.data(RN, 1, 7, COMP_DATA, 0, [2, 2]);
        }
        t.done()
    }));
    // ----- snoops ----------------------------------------------------------------------------------------------------------------
    v.push((SnpRespUnexpected, |m| {
        let mut t = Tb::up();
        if m {
            t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn: 3, opcode: SNP_RESP, ..Default::default() });
        } else {
            t.snoop(3, SNP_UNIQUE, A, SNP_RESP, 0);
        }
        t.done()
    }));
    v.push((SnpRespKind, |m| {
        let mut t = Tb::up();
        t.snoop(3, SNP_UNIQUE, A, SNP_RESP, if m { 0b001 } else { 0 });
        t.done()
    }));
    v.push((SnpTransition, |m| {
        let mut t = Tb::up();
        t.state(RN, A, St::I, St::UC, Why::Req { opc: READ_CLEAN, resp: 0b010 });
        t.snoop(3, SNP_UNIQUE, A, SNP_RESP, 0);
        t.state(RN, A, St::UC, if m { St::SC } else { St::I }, Why::Snoop { opc: SNP_UNIQUE, dat: false, resp: 0, dngsd: false });
        t.done()
    }));
    v.push((SnpTxnIdBusy, |m| {
        let mut t = Tb::up();
        t.put_rn(Flit { ch: Ch::Snp, src: HN, tgt: RN, txn: 3, opcode: SNP_UNIQUE, addr: A, ..Default::default() });
        t.put_rn(Flit { ch: Ch::Snp, src: HN, tgt: RN, txn: if m { 3 } else { 4 }, opcode: SNP_UNIQUE, addr: B, ..Default::default() });
        t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn: 3, opcode: SNP_RESP, ..Default::default() });
        if !m {
            t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn: 4, opcode: SNP_RESP, ..Default::default() });
        }
        t.done()
    }));
    // ----- state reports ---------------------------------------------------------------------------------------------------------
    v.push((UniqueNotExclusive, |m| {
        let mut t = Tb::up();
        t.state(RN, A, St::I, St::UC, Why::Req { opc: READ_UNIQUE, resp: 0b010 });
        t.state(RN2, if m { A } else { B }, St::I, St::SC, Why::Req { opc: READ_SHARED, resp: 0b001 });
        t.done()
    }));
    v.push((TwoDirtyOwners, |m| {
        let mut t = Tb::up();
        t.state(RN, A, St::I, St::SD, Why::Req { opc: READ_SHARED, resp: 0b111 });
        t.state(RN2, if m { A } else { B }, St::I, St::SD, Why::Req { opc: READ_SHARED, resp: 0b111 });
        t.done()
    }));
    v.push((ReqEndState, |m| {
        let mut t = Tb::up();
        t.state(RN, A, St::I, if m { St::UD } else { St::UC }, Why::Req { opc: READ_CLEAN, resp: 0b010 });
        t.done()
    }));
    v.push((OutstandingAtEnd, |m| {
        let mut t = Tb::up();
        if m {
            t.put_hn(rq(READ_ONCE, RN, 1, A));
        } else {
            t.read(rq(READ_ONCE, RN, 1, A), 7, 0);
        }
        t.done()
    }));
    // ----- direct memory transfer ----------------------------------------------------------------------------------------------
    v.push((RetFields, |m| dmt_flow(u8::from(m))));
    v.push((DirectIds, |m| dmt_flow(if m { 2 } else { 0 })));
    v.push((CompAckTarget, |m| dmt_flow(if m { 3 } else { 0 })));
    // ----- DVM -----------------------------------------------------------------------------------------------------------------
    v.push((DvmReq, |m| dvm_flow(u8::from(m))));
    v.push((DvmSnoop, |m| dvm_flow(if m { 2 } else { 0 })));
    v.push((DvmSnoopResp, |m| dvm_flow(if m { 3 } else { 0 })));
    v.push((DvmSyncOrder, |m| dvm_flow(if m { 4 } else { 0 })));
    v.push((DvmCompOrder, |m| dvm_flow(if m { 5 } else { 0 })));
    // ----- atomics ------------------------------------------------------------------------------------------------------------
    v.push((AtomicReq, |m| atomic_flow(u8::from(m))));
    v.push((AtomicResp, |m| atomic_flow(if m { 2 } else { 0 })));
    v.push((AtomicData, |m| atomic_flow(if m { 3 } else { 0 })));
    // ----- exclusive accesses ----------------------------------------------------------------------------------------------------
    v.push((ExclOkay, |m| excl_flow(u8::from(m))));
    v.push((ExclDirect, |m| dmt_flow(if m { 4 } else { 0 })));
    // ----- direct write-data transfer -------------------------------------------------------------------------------------------
    v.push((DwtResponses, |m| dwt_flow(u8::from(m))));
    v.push((WriteDataTarget, |m| dwt_flow(if m { 2 } else { 0 })));
    // ----- direct cache transfer -------------------------------------------------------------------------------------------------
    v.push((FwdSnoopFields, |m| dct_flow(u8::from(m), true)));
    v.push((FwdDataIds, |m| dct_flow(if m { 2 } else { 0 }, false)));
    v.push((FwdRespRow, |m| dct_flow(if m { 3 } else { 0 }, true)));
    v
}

/// DCT-1, the other halves: a non-forwarding snoop has no FwdNID, SnpUniqueFwd has RetToSrc 0, a request gets one Forwarding snoop (E.b 4.3, 4.8.3).
#[test]
fn forwarding_snoop_fields_have_more_than_one_way_to_be_wrong() {
    let snoop = |op: u8, nid: u16, rts: bool| {
        let mut t = Tb::up();
        t.put_hn(rq(READ_UNIQUE, RN, 5, A));
        t.on_link(2, Dir::BtoA, Flit { ch: Ch::Snp, src: HN, txn: 30, opcode: op, addr: A, fwd_nid: nid, fwd_txn: if nid != 0 { 5 } else { 0 }, ret_to_src: rts, ..Default::default() });
        t
    };
    assert!(!snoop(SNP_UNIQUE_FWD, RN, false).ck.fired(Rule::FwdSnoopFields));
    assert!(!snoop(SNP_UNIQUE, 0, true).ck.fired(Rule::FwdSnoopFields));
    assert!(snoop(SNP_UNIQUE_FWD, RN, true).ck.fired(Rule::FwdSnoopFields), "RetToSrc on SnpUniqueFwd");
    assert!(snoop(SNP_UNIQUE, RN, false).ck.fired(Rule::FwdSnoopFields), "FwdNID on a non-forwarding snoop");
    let mut t = snoop(SNP_SHARED_FWD, RN, false);
    t.on_link(2, Dir::BtoA, Flit { ch: Ch::Snp, src: HN, txn: 31, opcode: SNP_SHARED_FWD, addr: A, fwd_nid: RN, fwd_txn: 5, ..Default::default() });
    assert!(t.ck.fired(Rule::FwdSnoopFields), "two Forwarding snoops for one read");
    // a forwarded response to a snoop that does not forward
    let mut t = snoop(SNP_UNIQUE, 0, false);
    t.on_link(2, Dir::AtoB, Flit { ch: Ch::Rsp, src: RN2, tgt: HN, txn: 30, opcode: SNP_RESP_FWDED, fwd_state: 0b010, ..Default::default() });
    assert!(t.ck.fired(Rule::FwdRespRow));
    // a row of Table 4-31 that does not exist (data to the Home with SD and FwdState UC)
    assert!(!amba::chi::fwd_row_ok(SNP_SHARED_FWD, true, 0b011, 0b010));
    assert!(amba::chi::fwd_row_ok(SNP_SHARED_FWD, true, 0b101, 0b001));
    assert!(dct_flow(0, true).violations.is_empty() && dct_flow(0, false).violations.is_empty());
}

/// DMT-1, the other half: `ReturnNID` / `ReturnTxnID` are zero in a Requester's request and in every Home to Subordinate request that does
/// not use them (E.b 2.5.3, 2.5.4).
#[test]
fn return_fields_are_zero_where_inapplicable() {
    let mut t = Tb::up();
    let mut f = rq(READ_SHARED, RN, 5, A);
    f.ret_nid = SN;
    t.put_hn(f);
    assert!(t.ck.fired(Rule::RetFields));
    let mut t = Tb::up();
    let mut f = rq(READ_ONCE, RN, 5, A);
    f.ret_txn = 3;
    t.on_link(1, Dir::AtoB, Flit { src: HN, tgt: SN, ..f });
    assert!(t.ck.fired(Rule::RetFields), "ReadOnce is not a request that uses ReturnNID");
    assert!(dmt_flow(0).violations.is_empty());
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
    (rows, nc)
}

#[test]
fn catalogue_matches_checker() {
    let (rows, nc) = parse_catalogue(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/chi/rules.md"));
    let mut a = rows.clone();
    let mut b: Vec<(String, String)> = Rule::all().map(|r| (r.id().to_string(), format!("{r:?}"))).collect();
    a.sort();
    b.sort();
    assert_eq!(a, b, "docs/ref/chi/rules.md and the chi::Rule enum disagree (id, name)");
    assert!(!rows.is_empty() && nc.len() >= 8);
    for (id, len) in &nc {
        assert!(*len >= 8, "{id}: a not-checkable row needs its statement and the reason");
    }
    eprintln!("chi catalogue: {} checked rules matched against {} Rule variants, {} not-checkable rows", rows.len(), Rule::all().count(), nc.len());
}

/// WriteUniquePtl packetization (E.b 2.10.3 / 2.10.4): the single packet's DataID is Addr[5:4] of its lowest byte and the byte enables
/// stay inside the Size window of Addr. The upper half of a line is a 32-byte write addressed at +0x20, not DataID 2 at the line base.
fn ptl(addr: u64, size: u8, id: u8, be: u64) -> Checker {
    let mut t = Tb::up();
    let mut f = rq(WRITE_UNIQUE_PTL, RN, 1, addr);
    f.size = size;
    t.put_hn(f);
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP_DBID_RESP, dbid: 5, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 5, opcode: NON_COPY_BACK_WR_DATA, data_id: id, be, ..Default::default() });
    t.done()
}

#[test]
fn write_unique_ptl_packetization_follows_addr_and_size() {
    for (addr, size, id, be) in [(A, 5, 0, FULL), (A + 0x20, 5, 2, FULL), (A + 0x20, 5, 2, 0xFF), (A + 0x10, 4, 0, 0xFFFF_0000), (A + 0x30, 4, 2, 0xFFFF_0000)] {
        let ck = ptl(addr, size, id, be);
        assert!(ck.violations.is_empty(), "{addr:#x} size {size} id {id} be {be:#x}: {:?}", ck.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
    // the old form: the upper half at the line base with DataID 2 (DataID is not Addr[5:4])
    assert!(ptl(A, 5, 2, FULL).fired(Rule::DataBeats));
    // DataID 0 for an address in the upper half
    assert!(ptl(A + 0x20, 5, 0, FULL).fired(Rule::DataBeats));
    // byte enables of another 16-byte container of the line
    assert!(ptl(A + 0x10, 4, 0, FULL).fired(Rule::ByteEnables));
    assert!(ptl(A, 4, 0, 0xFFFF_0000).fired(Rule::ByteEnables));
}

// ---- report-site tests: a rule reported from several places must be caught at each of them (site-level mutation run, tools/mutate/run.sh);
// each asserts the text of the site's own report.

fn said(ck: &Checker, rule: Rule, text: &str) -> bool {
    ck.violations.iter().any(|v| v.rule == rule && v.msg.contains(text))
}

#[test]
fn site_first_attempt_with_a_pcrdtype() {
    let mut t = Tb::up();
    let mut f = rq(READ_ONCE, RN, 1, A);
    f.pcrd = 3;
    t.put_hn(f);
    assert!(said(&t.ck, Rule::AllowRetryFirst, "first attempt with PCrdType 3"), "{:?}", t.ck.violations);
}

#[test]
fn site_resend_before_retryack() {
    let mut t = Tb::up();
    t.put_hn(rq(READ_ONCE, RN, 1, A));
    let mut f = rq(READ_ONCE, RN, 2, A);
    f.allow_retry = false;
    t.put_hn(f);
    assert!(said(&t.ck, Rule::ResendBeforeCredit, "resent before its RetryAck"), "{:?}", t.ck.violations);
}

#[test]
fn site_retryack_for_a_request_with_allowretry_low() {
    let mut t = Tb::up();
    let mut f = rq(READ_ONCE, RN, 1, A);
    f.allow_retry = false;
    t.put_hn(f);
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: RETRY_ACK, pcrd: 1, ..Default::default() });
    assert!(said(&t.ck, Rule::RespNotForReq, "RetryAck for"), "{:?}", t.ck.violations);
}

#[test]
fn site_read_receipt_for_a_write() {
    let mut t = Tb::up();
    t.put_hn(rq(WRITE_NO_SNP_FULL, RN, 1, A));
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: READ_RECEIPT, ..Default::default() });
    assert!(said(&t.ck, Rule::RespNotForReq, "ReadReceipt for"), "{:?}", t.ck.violations);
}

#[test]
fn site_compdata_for_a_write() {
    let mut t = Tb::up();
    t.put_hn(rq(WRITE_NO_SNP_FULL, RN, 1, A));
    t.data(RN, 1, 7, COMP_DATA, 0, [0, 2]);
    assert!(said(&t.ck, Rule::RespNotForReq, "opcode 0x4 for"), "{:?}", t.ck.violations);
}

#[test]
fn site_response_opcode_that_no_request_class_takes() {
    let mut t = Tb::up();
    t.put_hn(rq(READ_ONCE, RN, 1, A));
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP_ACK, ..Default::default() });
    assert!(said(&t.ck, Rule::RespNotForReq, "Rsp opcode 0x2 for"), "{:?}", t.ck.violations);
}

#[test]
fn site_rsp_opcode_sent_by_a_requester() {
    let mut t = Tb::up();
    t.put_hn(rq(READ_ONCE, RN, 1, A));
    t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn: 1, opcode: COMP, ..Default::default() });
    assert!(said(&t.ck, Rule::RespNotForReq, "RSP opcode 0x4 sent by a Requester"), "{:?}", t.ck.violations);
}

#[test]
fn site_dat_opcode_sent_by_a_requester() {
    let mut t = Tb::up();
    t.put_hn(rq(READ_SHARED, RN, 1, A));
    t.data(RN, 1, 7, COMP_DATA, 0b001, [0, 2]);
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 7, opcode: DATA_SEP_RESP, ..Default::default() });
    assert!(said(&t.ck, Rule::RespNotForReq, "DAT opcode 0xb sent by a Requester"), "{:?}", t.ck.violations);
}

#[test]
fn site_write_data_opcode_not_for_the_request() {
    let mut t = Tb::up();
    t.put_hn(rq(WRITE_NO_SNP_FULL, RN, 1, A));
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: COMP_DBID_RESP, dbid: 3, ..Default::default() });
    t.wdata(RN, 3, COPY_BACK_WR_DATA, 0, FULL);
    assert!(said(&t.ck, Rule::RespNotForReq, "write data opcode"), "{:?}", t.ck.violations);
}

#[test]
fn site_write_data_sent_twice() {
    let mut t = Tb::up();
    t.put_hn(rq(WRITE_NO_SNP_FULL, RN, 1, A));
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: DBID_RESP, dbid: 3, ..Default::default() });
    t.wdata(RN, 3, NON_COPY_BACK_WR_DATA, 0, FULL);
    t.wdata(RN, 3, NON_COPY_BACK_WR_DATA, 0, FULL);
    assert!(said(&t.ck, Rule::WriteDataId, "sent twice"), "{:?}", t.ck.violations);
}

#[test]
fn site_compack_with_expcompack_low_and_twice() {
    let mut t = Tb::up();
    t.put_hn(rq(WRITE_NO_SNP_FULL, RN, 1, A));
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: DBID_RESP, dbid: 3, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn: 3, opcode: COMP_ACK, ..Default::default() });
    assert!(said(&t.ck, Rule::CompAckUnexpected, "with ExpCompAck=0"), "{:?}", t.ck.violations);
    let mut t = Tb::up();
    t.put_hn(rq(READ_SHARED, RN, 1, A));
    t.put_rn(Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 1, opcode: COMP_DATA, resp: 0b001, dbid: 7, home_nid: HN, data_id: 0, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn: 7, opcode: COMP_ACK, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Rsp, src: RN, tgt: HN, txn: 7, opcode: COMP_ACK, ..Default::default() });
    assert!(said(&t.ck, Rule::DuplicateResp, "second CompAck"), "{:?}", t.ck.violations);
}

#[test]
fn site_data_beats_change_resp() {
    let mut t = Tb::up();
    t.put_hn(rq(READ_SHARED, RN, 1, A));
    for (id, resp) in [(0u8, 0b001u8), (2, 0b010)] {
        t.put_rn(Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 1, opcode: COMP_DATA, resp, dbid: 7, home_nid: HN, data_id: id, ..Default::default() });
    }
    assert!(said(&t.ck, Rule::DataBeats, "Resp changes between beats"), "{:?}", t.ck.violations);
}

#[test]
fn site_dbid_live_twice() {
    let mut t = Tb::up();
    t.put_hn(rq(READ_SHARED, RN, 1, A));
    t.put_hn(rq(READ_SHARED, RN, 2, B));
    t.data(RN, 1, 7, COMP_DATA, 0b001, [0, 2]);
    t.data(RN, 2, 7, COMP_DATA, 0b001, [0, 2]);
    assert!(said(&t.ck, Rule::DbidUnique, "already live"), "{:?}", t.ck.violations);
}

#[test]
fn site_dvm_payload_beat() {
    let mut t = Tb::up();
    t.ck.set_dvm_links(0b100);
    t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, txn: 0x400, opcode: DVM_OP, addr: 0x4_0000_0000 | (0x12 << 4), size: 3, allow_retry: true, snp_attr: true, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 0x400, opcode: DBID_RESP, dbid: 0x800, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 0x800, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be: 0xFFFF, ..Default::default() });
    assert!(said(&t.ck, Rule::DvmReq, "payload DataID 0 BE 0xffff"), "{:?}", t.ck.violations);
}

#[test]
fn site_atomic_completed_with_comp() {
    let mut t = Tb::up();
    t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, txn: 5, opcode: ATOMIC_LOAD_ADD, addr: A + 8, size: 3, allow_retry: true, mem_attr: 0b0101, snp_attr: true, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 5, opcode: COMP, dbid: 3, ..Default::default() });
    assert!(said(&t.ck, Rule::AtomicResp, "completed with Comp"), "{:?}", t.ck.violations);
}

#[test]
fn site_atomic_return_fields_name_a_node_that_is_not_the_home() {
    let mut t = Tb::up();
    t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, txn: 5, opcode: ATOMIC_LOAD_ADD, addr: A + 8, size: 3, allow_retry: true, mem_attr: 0b0101, snp_attr: true, ..Default::default() });
    t.on_link(1, Dir::AtoB, Flit { ch: Ch::Req, src: HN, tgt: SN, txn: 100, opcode: ATOMIC_LOAD_ADD, addr: A + 8, size: 3, allow_retry: true, mem_attr: 0b0101, snp_attr: true, ret_nid: 99, ret_txn: 5, ..Default::default() });
    assert!(said(&t.ck, Rule::RetFields, "must be the Home's own SrcID / TxnID"), "{:?}", t.ck.violations);
}

#[test]
fn site_dwt_completion_with_compdbidresp() {
    // at the Subordinate link: the Home's WriteNoSnp with DoDWT = 1 answered by CompDBIDResp
    let mut t = Tb::up();
    let mut f = rq(WRITE_UNIQUE_FULL, RN, 5, A);
    f.exp_ack = false;
    t.put_hn(f);
    t.on_link(1, Dir::AtoB, Flit { ch: Ch::Req, src: HN, tgt: SN, txn: 100, opcode: WRITE_NO_SNP_FULL, addr: A, size: 6, allow_retry: true, mem_attr: 0b0101, snp_attr: true, ret_nid: RN, ret_txn: 5, ..Default::default() });
    t.on_link(1, Dir::BtoA, Flit { ch: Ch::Rsp, src: SN, tgt: HN, txn: 100, opcode: COMP_DBID_RESP, dbid: 3, ..Default::default() });
    assert!(said(&t.ck, Rule::DwtResponses, "with DoDWT = 1 answered by CompDBIDResp"), "{:?}", t.ck.violations);
    // at the Requester side: the same answer sent to the ReturnNID
    let ck = dwt_flow(1);
    assert!(said(&ck, Rule::DwtResponses, "to the ReturnNID"), "{:?}", ck.violations);
}

#[test]
fn site_exclusive_read_snooped_with_a_forwarding_snoop() {
    let mut t = Tb::up();
    let mut f = rq(READ_SHARED, RN, 5, A);
    f.excl = true;
    t.put_hn(f);
    t.on_link(2, Dir::BtoA, Flit { ch: Ch::Snp, src: HN, txn: 30, opcode: SNP_SHARED_FWD, addr: A, fwd_nid: RN, fwd_txn: 5, ..Default::default() });
    assert!(said(&t.ck, Rule::ExclDirect, "for an Exclusive read"), "{:?}", t.ck.violations);
}

#[test]
fn site_forwarded_data_names_no_snoop_or_a_non_forwarding_one() {
    let mut t = Tb::up();
    t.put_hn(rq(READ_SHARED, RN, 5, A));
    t.on_link(2, Dir::AtoB, Flit { ch: Ch::Dat, src: RN2, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0b001, dbid: 99, home_nid: HN, data_id: 0, ..Default::default() });
    assert!(said(&t.ck, Rule::FwdDataIds, "names no snoop"), "{:?}", t.ck.violations);
    let mut t = Tb::up();
    t.put_hn(rq(READ_SHARED, RN, 5, A));
    t.on_link(2, Dir::BtoA, Flit { ch: Ch::Snp, src: HN, txn: 30, opcode: SNP_SHARED, addr: A, ..Default::default() });
    t.on_link(2, Dir::AtoB, Flit { ch: Ch::Dat, src: RN2, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0b001, dbid: 30, home_nid: HN, data_id: 0, ..Default::default() });
    assert!(said(&t.ck, Rule::FwdDataIds, "not a Forwarding snoop"), "{:?}", t.ck.violations);
}

#[test]
fn site_forwarded_response_with_a_row_that_is_in_no_table() {
    let mut t = Tb::up();
    t.put_hn(rq(READ_SHARED, RN, 5, A));
    t.on_link(2, Dir::BtoA, Flit { ch: Ch::Snp, src: HN, txn: 30, opcode: SNP_SHARED_FWD, addr: A, fwd_nid: RN, fwd_txn: 5, ..Default::default() });
    t.on_link(2, Dir::AtoB, Flit { ch: Ch::Rsp, src: RN2, tgt: HN, txn: 30, opcode: SNP_RESP_FWDED, resp: 0b111, fwd_state: 0b111, ..Default::default() });
    assert!(said(&t.ck, Rule::FwdRespRow, "is no row of Tables"), "{:?}", t.ck.violations);
}

#[test]
fn site_outstanding_at_the_end_retries_snoops_credits() {
    // a RetryAck whose request is never resent
    let mut t = Tb::up();
    t.put_hn(rq(READ_ONCE, RN, 1, A));
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 1, opcode: RETRY_ACK, pcrd: 1, ..Default::default() });
    let ck = t.done();
    assert!(said(&ck, Rule::OutstandingAtEnd, "retried requests never resent"), "{:?}", ck.violations);
    // a snoop never answered
    let mut t = Tb::up();
    t.put_rn(Flit { ch: Ch::Snp, src: HN, tgt: RN, txn: 30, opcode: SNP_SHARED, addr: A, ..Default::default() });
    let ck = t.done();
    assert!(said(&ck, Rule::OutstandingAtEnd, "snoops never answered"), "{:?}", ck.violations);
    // a PCrdGrant never used
    let mut t = Tb::up();
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 0, opcode: PCRD_GRANT, pcrd: 1, ..Default::default() });
    let ck = t.done();
    assert!(said(&ck, Rule::OutstandingAtEnd, "PCrdGrant credits never used or returned"), "{:?}", ck.violations);
}

#[test]
fn site_credits_held_when_the_link_stops() {
    // a credit still held when the link reaches STOP
    let mut t = Tb::up();
    t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
    t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: false, ack: true });
    t.ev(Ev::Active { link: 0, dir: Dir::AtoB, req: false, ack: false });
    assert!(said(&t.ck, Rule::CreditLeak, "link reached STOP with credits held"), "{:?}", t.ck.violations);
    // a credit that arrives on a link that is not running stays held to the end
    let mut t = Tb::raw();
    t.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
    let ck = t.done();
    assert!(said(&ck, Rule::CreditLeak, "stopped link holds credits at the end"), "{:?}", ck.violations);
}

// ---- limits found by the limit mutants (tools/mutate/run.sh, `lit:` kind): the boundary itself, not one step inside it

#[test]
fn dvmop_type_5_is_reserved_and_type_4_is_the_last_defined() {
    let dvm = |ty: u64| {
        let mut t = Tb::up();
        t.ck.set_dvm_links(0b100);
        t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, txn: 0x400, opcode: DVM_OP, addr: 0x4_0000_0000 | (ty << 11), size: 3, allow_retry: true, snp_attr: true, ..Default::default() });
        t.ck
    };
    assert!(!said(&dvm(4), Rule::DvmReq, "is reserved"), "type 4 (Sync) is defined");
    assert!(said(&dvm(5), Rule::DvmReq, "DVMOp type 5 is reserved"), "type 5 is reserved");
}

#[test]
fn request_size_encoding_7_is_over_the_64_byte_maximum() {
    let rd = |size: u8| {
        let mut t = Tb::up();
        let mut f = rq(READ_NO_SNP, RN, 1, A);
        f.size = size;
        t.put_hn(f);
        t.ck
    };
    assert!(!said(&rd(6), Rule::ReqSize, "Size 6"), "Size 6 (64 bytes) is the maximum");
    assert!(said(&rd(7), Rule::ReqSize, "Size 7"), "Size 7 is reserved");
}
