// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CHI protocol checker's legality tables (`chi.rs`) swept exhaustively over every opcode / state / response combination: spot rows restated from
//! IHI0050 E.b (Tables 4-4, 4-5, 4-10, 4-11, 4-16, 4-25, 4-26, 4-41 .. 4-44, 4-53, 4-54, 13-12) as independent predicates, and the whole sweep pinned.

mod dvm_ref;

use amba::chi::*;

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("chi_chk_logic.pins").into_iter().collect()
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn feed(&mut self, v: &dyn std::fmt::Debug) {
        for b in format!("{v:?}").bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        self.0 = (self.0 ^ 0xff).wrapping_mul(0x100_0000_01b3);
    }
}

fn pin(name: &str, got: u64) {
    if std::env::var("COH_PINS_PRINT").is_ok() {
        println!("PIN (\"{name}\", {got:#018x}),");
        return;
    }
    let want = pins().get(name).copied().unwrap_or_else(|| panic!("no pin for {name}: got {got:#018x}"));
    if got != want && std::env::var("COH_FAILFAST").is_ok() {
        eprintln!("digest of {name} is {got:#018x}, pinned {want:#018x}");
        std::process::exit(101);
    }
    assert!(got == want, "digest of {name} is {got:#018x}, pinned {want:#018x}");
}

const STATES: [St; 7] = [St::I, St::UC, St::UCE, St::UD, St::UDP, St::SC, St::SD];

#[test]
fn state_predicates_follow_e_b_4_1() {
    for s in STATES {
        assert_eq!(s.unique(), matches!(s, St::UC | St::UCE | St::UD | St::UDP), "{s:?}");
        assert_eq!(s.dirty(), matches!(s, St::UD | St::UDP | St::SD), "{s:?}");
        assert_eq!(s.valid(), s != St::I, "{s:?}");
    }
}

#[test]
fn opcode_classes_and_atomics_follow_table_13_12() {
    for opc in 0..=255u8 {
        let c = req_class(opc);
        if opc & 0x40 == 0 {
            let want = match opc {
                0x00 => Some(RClass::Ext),
                0x01 | 0x02 | 0x03 | 0x04 | 0x07 | 0x26 | 0x24 | 0x25 | 0x11 => Some(RClass::Read),
                0x08..=0x0D | 0x13 | 0x27 => Some(RClass::Dataless),
                0x05 => Some(RClass::PCrdReturn),
                0x28..=0x39 => Some(RClass::Atomic),
                0x14 => Some(RClass::Dvm),
                0x20..=0x23 => Some(RClass::Ext),
                0x15 | 0x17 | 0x1A | 0x1B => Some(RClass::WriteCb),
                0x18 | 0x19 | 0x1C | 0x1D => Some(RClass::WriteNcb),
                0x3A => Some(RClass::Prefetch),
                _ => None,
            };
            assert_eq!(c, want, "opcode {opc:#04x}");
        } else {
            let low = opc & 0x3F;
            let ext = [1u8, 2, 3, 4, 7, 8, 0xC, 0x10, 0x11, 0x12, 0x14, 0x16, 0x18, 0x19, 0x1A, 0x1C, 0x1E, 0x20, 0x21, 0x22, 0x24, 0x26].contains(&low);
            assert_eq!(c, ext.then_some(RClass::Ext), "opcode {opc:#04x}");
        }
        assert_eq!(is_atomic(opc), (0x28..=0x39).contains(&opc));
        assert_eq!(is_atomic_store(opc), (0x28..=0x2F).contains(&opc));
    }
    // E.b 2.10.5: the data window of an atomic of 1 << size bytes aligned to its size; AtomicCompare returns half
    assert_eq!(atomic_geom(0x38, 0x08, 3), (8, 8, (0, 8), (0, 8)));
    assert_eq!(atomic_geom(0x38, 0x24, 2), (4, 4, (1, 4), (1, 4)));
    assert_eq!(atomic_geom(0x38, 0x24 + 32, 2), (4, 4, (0, 4), (0, 4)));
    assert_eq!(atomic_geom(0x39, 0x10, 4), (8, 16, (0, 16), (0, 16)));
    assert_eq!(atomic_geom(0x39, 0x10, 0), (1, 1, (0, 16), (0, 16)));
    assert_eq!(atomic_geom(0x30, 0x1000 + 0x28, 3), (8, 8, (1, 8), (1, 8)));
    assert_eq!(atomic_geom(0x38, 0x00, 6).1, 32, "the window is at most the 32-byte data channel");
}

#[test]
fn requester_state_tables_follow_e_b_4_4_4_5_4_10_4_11_4_16() {
    use St::*;
    // Tables 4-4 / 4-10 / 4-16: the state a requester may be in when it sends each request
    for s in STATES {
        assert_eq!(start_ok(op::READ_NO_SNP, s), s == I);
        assert_eq!(start_ok(op::READ_ONCE, s), matches!(s, I | UCE));
        assert_eq!(start_ok(op::READ_SHARED, s), matches!(s, I | UCE));
        assert_eq!(start_ok(op::READ_NOT_SHARED_DIRTY, s), matches!(s, I | UCE));
        assert!(start_ok(op::READ_CLEAN, s) && start_ok(op::READ_UNIQUE, s));
        assert_eq!(start_ok(op::CLEAN_UNIQUE, s), s != UDP);
        assert_eq!(start_ok(op::MAKE_UNIQUE, s), matches!(s, UC | SD | SC | I | UCE));
        assert_eq!(start_ok(op::EVICT, s), s == I);
        assert_eq!(start_ok(op::CLEAN_SHARED, s), matches!(s, UC | SC | I));
        assert_eq!(start_ok(op::WRITE_BACK_FULL, s), matches!(s, UD | SD));
        assert_eq!(start_ok(op::WRITE_CLEAN_FULL, s), matches!(s, UD | SD));
        assert_eq!(start_ok(op::WRITE_BACK_PTL, s), s == UDP);
        assert_eq!(start_ok(op::WRITE_EVICT_FULL, s), s == UC);
        assert_eq!(start_ok(op::WRITE_UNIQUE_FULL, s), s == I);
        assert!(start_ok(0x3A, s));
    }
    // Tables 4-5 / 4-11 / 4-26: the state it may end in
    for s in STATES {
        assert_eq!(final_ok(op::READ_ONCE, s, 0), s == I);
        assert_eq!(final_ok(op::READ_CLEAN, s, 2), matches!(s, UC | SC));
        assert_eq!(final_ok(op::MAKE_UNIQUE, s, 6), s == UD);
        assert_eq!(final_ok(op::CLEAN_UNIQUE, s, 0), matches!(s, UD | UC | UCE));
        assert_eq!(final_ok(op::WRITE_BACK_FULL, s, 0), s == I);
        assert_eq!(final_ok(op::WRITE_CLEAN_FULL, s, 0), matches!(s, UC | SC | I));
        assert_eq!(final_ok(op::CLEAN_SHARED, s, 0), matches!(s, UC | SC | I));
        // Table 4-25: the Resp of a read's data fixes the final state
        for (resp, ok) in [(0b000u8, [I].as_slice()), (0b001, &[SC, I]), (0b010, &[UC, UCE, SC, I]), (0b110, &[UD, SD]), (0b111, &[SD]), (0b011, &[]), (0b100, &[]), (0b101, &[])] {
            let want_shared = matches!(s, UD | UC | SD | SC) && ok.contains(&s);
            assert_eq!(final_ok(op::READ_SHARED, s, resp), want_shared, "ReadShared end {s:?} resp {resp:#05b}");
            assert_eq!(final_ok(op::READ_UNIQUE, s, resp), matches!(s, UD | UC) && ok.contains(&s), "ReadUnique end {s:?} resp {resp:#05b}");
            assert_eq!(final_ok(op::READ_NOT_SHARED_DIRTY, s, resp), matches!(s, UD | UC | SC) && ok.contains(&s), "ReadNotSharedDirty end {s:?} resp {resp:#05b}");
        }
    }
}

#[test]
fn snoop_tables_follow_e_b_4_41_to_4_44_and_4_53_4_54() {
    use St::*;
    let snoops = [op::SNP_SHARED, op::SNP_CLEAN, op::SNP_ONCE, op::SNP_NOT_SHARED_DIRTY, op::SNP_UNIQUE, op::SNP_CLEAN_SHARED, op::SNP_CLEAN_INVALID, op::SNP_MAKE_INVALID, op::SNP_SHARED_FWD, op::SNP_CLEAN_FWD, op::SNP_ONCE_FWD, op::SNP_NOT_SHARED_DIRTY_FWD, op::SNP_UNIQUE_FWD, op::SNP_QUERY];
    // an Invalid line stays Invalid under every snoop, with no data and no PassDirty
    for opc in snoops {
        assert!(snoop_row_ok(opc, I, I, false, false, false), "{opc:#x}");
        assert!(!snoop_row_ok(opc, I, SC, false, false, false), "{opc:#x}");
    }
    // SnpUnique / SnpCleanInvalid / SnpMakeInvalid: every line ends Invalid; a dirty line returns its data with PassDirty (not for SnpMakeInvalid)
    for opc in [op::SNP_UNIQUE, op::SNP_CLEAN_INVALID, op::SNP_UNIQUE_FWD] {
        for from in STATES {
            for to in STATES {
                for dat in [false, true] {
                    for pd in [false, true] {
                        let want = to == I && (!from.dirty() || dat) && pd == from.dirty() && !(from == UDP && !dat);
                        assert_eq!(snoop_row_ok(opc, from, to, dat, pd, false), want || (from == I && to == I && !dat && !pd), "{opc:#x} {from:?}->{to:?} dat {dat} pd {pd}");
                    }
                }
            }
        }
    }
    for from in STATES {
        for to in STATES {
            for dat in [false, true] {
                // SnpMakeInvalid never returns data
                assert_eq!(snoop_row_ok(op::SNP_MAKE_INVALID, from, to, dat, false, false), to == I && !dat, "MakeInvalid {from:?}->{to:?} dat {dat}");
            }
        }
    }
    // SnpShared: a Unique-Clean line may end SC or I; a dirty line may stay SD unless DoNotGoToSD
    assert!(snoop_row_ok(op::SNP_SHARED, UC, SC, false, false, false));
    assert!(!snoop_row_ok(op::SNP_SHARED, UC, UC, false, false, false));
    assert!(snoop_row_ok(op::SNP_SHARED, UD, SD, true, false, false));
    assert!(!snoop_row_ok(op::SNP_SHARED, UD, SD, true, false, true));
    assert!(snoop_row_ok(op::SNP_SHARED, UD, SC, true, true, true));
    assert!(!snoop_row_ok(op::SNP_SHARED, UD, SC, false, false, false), "a dirty line must return its data");
    assert!(snoop_row_ok(op::SNP_ONCE, UD, UD, true, false, false));
    assert!(snoop_row_ok(op::SNP_ONCE, UC, UC, false, false, false));
    assert!(snoop_row_ok(op::SNP_CLEAN_SHARED, UD, UC, true, true, false));
    assert!(!snoop_row_ok(op::SNP_CLEAN_SHARED, UDP, UC, true, true, false));
    // Forwarding snoops (Tables 4-53 / 4-54): exactly one of {line kept dirty, PassDirty to the Home, PassDirty to the Requester} for a dirty line
    for from in STATES {
        for to in STATES {
            for pd_home in [false, true] {
                for pd_req in [false, true] {
                    for dat in [false, true] {
                        let base = snoop_row_ok(op::SNP_SHARED_FWD, from, to, true, from.dirty() && !to.dirty(), false);
                        let want = base && !(pd_home && !dat) && if from.dirty() { u8::from(to.dirty()) + u8::from(pd_home) + u8::from(pd_req) == 1 } else { !pd_home && !pd_req };
                        assert_eq!(snoop_row_ok_fwd(op::SNP_SHARED_FWD, from, to, dat, pd_home, pd_req, false), want);
                    }
                }
            }
        }
    }
    // Table 4-29 / 4-31: the Forwarding snoop responses
    for dat in [false, true] {
        for resp in 0..8u8 {
            for fwd in 0..8u8 {
                assert_eq!(fwd_row_ok(op::SNP_UNIQUE_FWD, dat, resp, fwd), !dat && resp == 0 && (fwd == 0b010 || fwd == 0b110), "SnpUniqueFwd dat {dat} resp {resp} fwd {fwd}");
                let shared = matches!((resp, fwd), (0 | 1 | 3, 1) | (0 | 1, 7)) || (dat && matches!((resp, fwd), (4 | 5, 1)));
                for opc in [op::SNP_SHARED_FWD, op::SNP_CLEAN_FWD, op::SNP_NOT_SHARED_DIRTY_FWD] {
                    assert_eq!(fwd_row_ok(opc, dat, resp, fwd), shared, "{opc:#x} dat {dat} resp {resp} fwd {fwd}");
                }
                assert!(fwd_row_ok(op::SNP_ONCE_FWD, dat, resp, fwd));
                // the upper bits are ignored: Resp and FwdState are 3 bits
                assert_eq!(fwd_row_ok(op::SNP_UNIQUE_FWD, dat, resp | 8, fwd | 8), fwd_row_ok(op::SNP_UNIQUE_FWD, dat, resp, fwd));
            }
        }
    }
}

#[test]
fn opcode_names_and_the_whole_sweep_are_pinned() {
    let mut h = Fnv::new();
    for opc in 0..=255u8 {
        h.feed(&(opc, req_class(opc), req_name(opc), is_atomic(opc), is_atomic_store(opc)));
        for addr in [0u64, 4, 8, 0x1c, 0x20, 0x28, 0x3f] {
            for size in 0..8u8 {
                h.feed(&atomic_geom(opc, addr, size));
            }
        }
        for s in STATES {
            h.feed(&(opc, s, start_ok(opc, s)));
            for resp in 0..8u8 {
                h.feed(&(opc, s, resp, final_ok(opc, s, resp)));
            }
            for to in STATES {
                for flags in 0..8u8 {
                    h.feed(&(opc, s, to, flags, snoop_row_ok(opc, s, to, flags & 1 != 0, flags & 2 != 0, flags & 4 != 0)));
                    for fwd in 0..4u8 {
                        h.feed(&snoop_row_ok_fwd(opc, s, to, flags & 1 != 0, flags & 2 != 0, fwd & 1 != 0, flags & 4 != 0));
                    }
                }
            }
        }
        for dat in [false, true] {
            for resp in 0..8u8 {
                for fwd in 0..8u8 {
                    h.feed(&fwd_row_ok(opc, dat, resp, fwd));
                }
            }
        }
        if opc % 16 == 15 {
            pin(&format!("sweep/{}", opc / 16), h.0);
        }
    }
    for r in Rule::all() {
        h.feed(&(r, r.id(), r.cite()));
    }
    pin("sweep", h.0);
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pct(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
}

fn cp(test: &str, n: u32, h: &Fnv) {
    pin(&format!("{test}/{n}"), h.0);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// flow sweeps: one transaction (request, responses, data, acknowledges, retries, snoops) per fresh checker, fields drawn from the interesting values of each

fn ck_two_links() -> Checker {
    let links = vec![LinkCfg { req_dir: Dir::AtoB, sn_link: false }, LinkCfg { req_dir: Dir::AtoB, sn_link: true }];
    let mut c = Checker::new(ChiCfg::new(links, 32));
    c.set_dvm_links(0b01);
    c
}

struct Flow {
    ck: Checker,
    cyc: u64,
    rng: Rng,
    link: usize,
    evs: Vec<(u64, Ev)>,
}

impl Flow {
    fn new(seed: u64) -> Flow {
        let mut f = Flow { ck: ck_two_links(), cyc: 0, rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1), link: 0, evs: Vec::new() };
        f.link = f.rng.below(2) as usize;
        for link in 0..2 {
            for dir in [Dir::AtoB, Dir::BtoA] {
                f.ev(Ev::Active { link, dir, req: true, ack: false });
                f.ev(Ev::Active { link, dir, req: true, ack: true });
            }
        }
        for link in 0..2 {
            for dir in [Dir::AtoB, Dir::BtoA] {
                for ch in Ch::ALL {
                    for _ in 0..5 {
                        f.ev(Ev::Lcrd { link, dir, ch });
                    }
                }
            }
        }
        f.cyc += 1;
        f
    }
    fn ev(&mut self, e: Ev) {
        self.ck.event(self.cyc, e.clone());
        self.evs.push((self.cyc, e));
    }
    fn flit(&mut self, dir: Dir, fl: Flit) {
        self.cyc += 1;
        let link = self.link;
        self.ev(Ev::Flit { link, dir, flit: fl });
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        self.rng.pick(v)
    }
}

const REQ_OPS: [u8; 33] = [0x01, 0x02, 0x03, 0x04, 0x05, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x14, 0x15, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x26, 0x28, 0x30, 0x38, 0x39, 0x11, 0x13, 0x27, 0x3A, 0x00, 0x20, 0x41];

fn one_flow(seed: u64) -> Flow {
    let mut f = Flow::new(seed);
    let node = f.pick(&[1u16, 2, 3]);
    let home = 0u16;
    let txn = f.pick(&[0x10u16, 0x11, 0x20, 0x3ff]);
    let op = f.pick(&REQ_OPS);
    let addr = f.pick(&[0x8000_0000u64, 0x8000_0040, 0x8000_0008, 0x8000_0020, 0x8000_0010, 0x8000_0001, 0x8000_0044, 0x8000_0038]);
    let class = req_class(op);
    let line_sized = !is_atomic(op) && !matches!(op, op::READ_NO_SNP | op::WRITE_UNIQUE_PTL | op::WRITE_NO_SNP_PTL | op::WRITE_BACK_PTL | 0x11);
    let mut size = if line_sized { 6 } else if is_atomic(op) { f.pick(&[0u8, 1, 2, 3, 4, 5]) } else if op == op::DVM_OP { 3 } else { f.pick(&[0u8, 1, 2, 3, 4, 5, 6]) };
    let snoopable = !matches!(op, op::READ_NO_SNP | op::WRITE_NO_SNP_PTL | op::WRITE_NO_SNP_FULL | op::CLEAN_SHARED | op::CLEAN_INVALID | op::MAKE_INVALID | 0x11 | 0x13 | 0x27) && !is_atomic(op);
    let mut mem_attr = if snoopable { f.pick(&[0b0101u8, 0b1101, 0b0101]) } else { f.pick(&[0b0000u8, 0b0010, 0b0100, 0b0110]) };
    if f.rng.pct(10) {
        size = f.rng.below(8) as u8;
    }
    if f.rng.pct(10) {
        mem_attr = f.rng.below(16) as u8;
    }
    let mut req = Flit {
        ch: Ch::Req,
        src: node,
        tgt: home,
        txn,
        opcode: op,
        addr: if op == op::DVM_OP { f.pick(&[0u64, 1 << 11, 4 << 11, 5 << 11, 8, 0x800]) } else { addr },
        size,
        allow_retry: f.rng.pct(70),
        order: f.pick(&[0u8, 0, 1, 2, 3]),
        mem_attr,
        snp_attr: snoopable && f.rng.pct(90) || f.rng.pct(10),
        exp_ack: f.rng.pct(40) && !is_atomic(op),
        excl: f.rng.pct(15),
        ..Default::default()
    };
    if f.ck.cfg().links[f.link].sn_link && f.rng.pct(50) {
        req.ret_nid = f.pick(&[node, 2, 0]);
        req.ret_txn = f.pick(&[txn, 0x30]);
    }
    if f.rng.pct(8) {
        req.pcrd = f.rng.below(4) as u8;
    }
    // cache state reports
    if f.rng.pct(50) {
        let from = f.pick(&[St::I, St::UC, St::UD, St::SC, St::SD, St::UCE, St::UDP]);
        let to = f.pick(&[St::I, St::UC, St::UD, St::SC, St::SD, St::UCE, St::UDP]);
        let node_s = node;
        f.cyc += 1;
        f.ev(Ev::State { node: node_s, addr: req.addr, from, to, why: Why::Store });
    }
    f.flit(Dir::AtoB, req.clone());
    let key_resp = |opcode: u8, resp: u8, dbid: u16| Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode, resp, dbid, ..Default::default() };
    // a retry first?
    if req.allow_retry && f.rng.pct(20) && !matches!(class, Some(RClass::PCrdReturn)) {
        let pcrd = f.pick(&[0u8, 1, 2, 3]);
        let mut ra = key_resp(op::RETRY_ACK, 0, 0);
        ra.pcrd = pcrd;
        f.flit(Dir::BtoA, ra);
        let mut g = key_resp(op::PCRD_GRANT, 0, 0);
        g.pcrd = pcrd;
        g.txn = 0;
        f.flit(Dir::BtoA, g);
        let mut again = req.clone();
        again.allow_retry = false;
        again.pcrd = if f.rng.pct(85) { pcrd } else { f.rng.below(4) as u8 };
        if f.rng.pct(10) {
            again.size ^= 1;
        }
        f.flit(Dir::AtoB, again);
    }
    let beats = f.pick(&[1u32, 2, 2, 2, 3]);
    let resp = f.pick(&[0u8, 1, 2, 6, 7, 3, 4, 5]);
    let be_full = 0xffff_ffffu64;
    match class {
        Some(RClass::Read) | Some(RClass::Atomic) => {
            if (class == Some(RClass::Atomic) && !is_atomic_store(op) || class == Some(RClass::Read))
                && f.rng.pct(20) {
                    f.flit(Dir::BtoA, key_resp(op::READ_RECEIPT, 0, 0));
                }
            if class == Some(RClass::Atomic) {
                let dop = if f.rng.pct(50) { op::DBID_RESP } else { op::COMP_DBID_RESP };
                f.flit(Dir::BtoA, key_resp(dop, 0, 0x40));
                for b in 0..beats {
                    f.flit(Dir::AtoB, Flit { ch: Ch::Dat, src: node, tgt: home, txn: 0x40, opcode: op::NON_COPY_BACK_WR_DATA, resp: 0, be: be_full, data_id: (b * 2) as u8, ..Default::default() });
                }
            }
            if class == Some(RClass::Read) || !is_atomic_store(op) {
                for b in 0..beats {
                    let mut d = Flit { ch: Ch::Dat, src: home, tgt: node, txn, opcode: op::COMP_DATA, resp, be: be_full, data_id: (b * 2) as u8, dbid: 0x44, home_nid: home, ..Default::default() };
                    if f.rng.pct(8) {
                        d.opcode = f.pick(&[op::DATA_SEP_RESP, op::SNP_RESP_DATA, op::COPY_BACK_WR_DATA]);
                    }
                    if f.rng.pct(10) {
                        d.resp_err = f.rng.below(4) as u8;
                    }
                    f.flit(Dir::BtoA, d);
                }
            }
            if req.exp_ack || f.rng.pct(10) {
                f.flit(Dir::AtoB, Flit { ch: Ch::Rsp, src: node, tgt: home, txn: 0x44, opcode: op::COMP_ACK, ..Default::default() });
            }
        }
        Some(RClass::Dataless) | Some(RClass::Ext) | Some(RClass::Prefetch) | Some(RClass::PCrdReturn) => {
            f.flit(Dir::BtoA, key_resp(op::COMP, resp, 0));
            if req.exp_ack || f.rng.pct(10) {
                f.flit(Dir::AtoB, Flit { ch: Ch::Rsp, src: node, tgt: home, txn: 0x44, opcode: op::COMP_ACK, ..Default::default() });
            }
        }
        Some(RClass::WriteCb) | Some(RClass::WriteNcb) | Some(RClass::Dvm) => {
            let comb = f.rng.pct(50);
            if comb {
                f.flit(Dir::BtoA, key_resp(op::COMP_DBID_RESP, resp, 0x50));
            } else {
                f.flit(Dir::BtoA, key_resp(op::DBID_RESP, resp, 0x50));
                f.flit(Dir::BtoA, key_resp(op::COMP, resp, 0));
            }
            let opc = if class == Some(RClass::WriteCb) { op::COPY_BACK_WR_DATA } else { op::NON_COPY_BACK_WR_DATA };
            for b in 0..beats {
                let be = if f.rng.pct(80) { be_full } else { 0xff };
                let mut d = Flit { ch: Ch::Dat, src: node, tgt: home, txn: 0x50, opcode: opc, resp, be, data_id: (b * 2) as u8, ..Default::default() };
                if f.rng.pct(8) {
                    d.opcode = f.pick(&[op::NON_COPY_BACK_WR_DATA, op::COPY_BACK_WR_DATA, op::WRITE_DATA_CANCEL]);
                }
                f.flit(Dir::AtoB, d);
            }
        }
        None => {}
    }
    f.cyc += 3;
    f.ck.finish();
    f
}

fn snoop_flow(seed: u64) -> Flow {
    let mut f = Flow::new(seed);
    let node = f.pick(&[1u16, 2]);
    let snp_ops = [0x01u8, 0x02, 0x03, 0x04, 0x07, 0x08, 0x09, 0x0A, 0x11, 0x12, 0x13, 0x14, 0x17, 0x0D, 0x10, 0x05, 0x06, 0x0B, 0x0C];
    let sop = f.pick(&snp_ops);
    let txn = f.pick(&[0x70u16, 0x71]);
    let addr = f.pick(&[0x8000_0000u64, 0x8000_0040, 0x8000_0008]);
    // optionally the request the snoop belongs to
    let mut fwd_nid = 0;
    let mut fwd_txn = 0;
    if f.rng.pct(50) {
        fwd_nid = 3;
        fwd_txn = 0x60;
        let r = Flit { ch: Ch::Req, src: 3, tgt: 0, txn: 0x60, opcode: op::READ_SHARED, addr, size: 6, allow_retry: true, snp_attr: true, mem_attr: 0b0101, ..Default::default() };
        f.flit(Dir::AtoB, r);
    }
    if f.rng.pct(50) {
        let from = f.pick(&[St::I, St::UC, St::UD, St::SC, St::SD, St::UCE, St::UDP]);
        let to = f.pick(&[St::I, St::UC, St::UD, St::SC, St::SD, St::UCE, St::UDP]);
        f.cyc += 1;
        let (dat, r8, dn) = (f.rng.pct(50), f.rng.below(8) as u8, f.rng.pct(50));
        f.ev(Ev::State { node, addr, from, to, why: Why::Snoop { opc: sop, dat, resp: r8, dngsd: dn } });
    }
    let (fnid, rts, dng) = (if f.rng.pct(70) { fwd_nid } else { 4 }, f.rng.pct(50), f.rng.pct(30));
    let snp = Flit { ch: Ch::Snp, src: 0, tgt: node, txn, opcode: sop, addr, fwd_nid: fnid, fwd_txn, ret_to_src: rts, dngsd: dng, ..Default::default() };
    f.flit(Dir::BtoA, snp);
    let resp = f.pick(&[0u8, 1, 2, 3, 4, 5, 6, 7]);
    let fwd_state = f.pick(&[0u8, 1, 2, 3, 6, 7]);
    if f.rng.pct(50) {
        let fwded = f.rng.pct(40);
        f.flit(Dir::AtoB, Flit { ch: Ch::Rsp, src: node, tgt: 0, txn, opcode: if fwded { op::SNP_RESP_FWDED } else { op::SNP_RESP }, resp, fwd_state, ..Default::default() });
    } else {
        let fwded = f.rng.pct(40);
        let n = f.pick(&[1u32, 2, 2, 3]);
        for b in 0..n {
            f.flit(Dir::AtoB, Flit { ch: Ch::Dat, src: node, tgt: 0, txn, opcode: if fwded { op::SNP_RESP_DATA_FWDED } else { op::SNP_RESP_DATA }, resp, be: 0xffff_ffff, data_id: (b * 2) as u8, fwd_state, ..Default::default() });
        }
    }
    if fwd_nid != 0 && f.rng.pct(60) {
        f.flit(Dir::AtoB, Flit { ch: Ch::Dat, src: node, tgt: 3, txn: fwd_txn, opcode: op::COMP_DATA, resp: 1, be: 0xffff_ffff, data_id: 0, home_nid: 0, ..Default::default() });
    }
    f.cyc += 3;
    f.ck.finish();
    f
}

fn digest_chi(h: &mut Fnv, ck: &Checker) {
    h.feed(&(ck.violations.iter().map(|v| (v.cycle, v.rule, v.link, v.msg.clone())).collect::<Vec<_>>(), &ck.counts));
}

#[test]
fn request_flow_sweep_pins_every_violation() {
    let mut h = Fnv::new();
    let mut fired = std::collections::BTreeSet::new();
    for seed in 0..1_000_000u64 {
        let f = one_flow(seed);
        fired.extend(f.ck.violations.iter().map(|v| v.rule));
        digest_chi(&mut h, &f.ck);
        if seed % 10_000 == 9_999 {
            cp("flow_sweep", (seed / 10_000) as u32, &h);
        }
    }
    assert!(fired.len() >= 25, "{}", fired.len());
    pin("flow_sweep", h.0);
}

#[test]
fn snoop_flow_sweep_pins_every_violation() {
    let mut h = Fnv::new();
    let mut fired = std::collections::BTreeSet::new();
    for seed in 0..500_000u64 {
        let f = snoop_flow(seed);
        fired.extend(f.ck.violations.iter().map(|v| v.rule));
        digest_chi(&mut h, &f.ck);
        if seed % 10_000 == 9_999 {
            cp("snoop_sweep", (seed / 10_000) as u32, &h);
        }
    }
    assert!(fired.len() >= 8, "{}", fired.len());
    pin("snoop_sweep", h.0);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// second family of flow sweeps: data beat identifiers and byte enables, duplicate acknowledges, returned credits, DVM rounds, Exclusive CleanUnique

fn flow2(seed: u64) -> Flow {
    let mut f = Flow::new(seed ^ 0x5555_aaaa);
    let node = f.pick(&[1u16, 2]);
    let home = 0u16;
    let txn = f.pick(&[0x10u16, 0x400, 0xfff]);
    let kind = f.rng.below(7);
    let be_full = 0xffff_ffffu64;
    let be = |f: &mut Flow| f.pick(&[be_full, be_full, be_full, 0, 0xffff, 0xffff_0000, 0xff, 0xff00, 0x1, 0x8000_0000, 0xf0f0_f0f0]);
    let addr = f.pick(&[0x8000_0000u64, 0x8000_0020, 0x8000_0040, 0x8000_0008, 0x8000_0010, 0x8000_0028, 0x8000_0030, 0x8000_0007]);
    let mut req = Flit { ch: Ch::Req, src: node, tgt: home, txn, addr, size: 6, allow_retry: true, snp_attr: true, mem_attr: 0b0101, ..Default::default() };
    let dids = |f: &mut Flow| -> Vec<u8> {
        match f.rng.below(6) {
            0 => vec![0, 2],
            1 => vec![2, 0],
            2 => vec![0, 1],
            3 => vec![1, 3],
            4 => vec![0],
            _ => vec![0, 2, 0],
        }
    };
    match kind {
        0 => {
            // reads with every data identifier order and byte enables
            req.opcode = f.pick(&[op::READ_SHARED, op::READ_CLEAN, op::READ_UNIQUE, op::READ_NOT_SHARED_DIRTY, op::READ_ONCE, op::READ_NO_SNP]);
            if matches!(req.opcode, op::READ_ONCE | op::READ_NO_SNP) {
                req.snp_attr = req.opcode == op::READ_ONCE;
                req.mem_attr = if req.opcode == op::READ_ONCE { 0b0101 } else { 0b0000 };
                req.size = f.pick(&[3u8, 4, 5, 6]);
            }
            req.exp_ack = f.rng.pct(50);
            f.flit(Dir::AtoB, req.clone());
            let ids = dids(&mut f);
            let resp = f.pick(&[0u8, 1, 2, 6, 7]);
            for d in ids {
                let b = be(&mut f);
                let ho = f.pick(&[home, 5]);
                let re = if f.rng.pct(10) { 2 } else { 0 };
                f.flit(Dir::BtoA, Flit { ch: Ch::Dat, src: home, tgt: node, txn, opcode: op::COMP_DATA, resp, be: b, data_id: d, dbid: 0x44, home_nid: ho, resp_err: re, ..Default::default() });
            }
            if req.exp_ack {
                let n = f.pick(&[1u32, 1, 2]);
                for _ in 0..n {
                    f.flit(Dir::AtoB, Flit { ch: Ch::Rsp, src: node, tgt: home, txn: 0x44, opcode: op::COMP_ACK, ..Default::default() });
                }
            }
        }
        1 => {
            // writes: data beats with byte enables, duplicate data, early / late completion
            req.opcode = f.pick(&[op::WRITE_BACK_FULL, op::WRITE_CLEAN_FULL, op::WRITE_EVICT_FULL, op::WRITE_UNIQUE_FULL, op::WRITE_UNIQUE_PTL, op::WRITE_NO_SNP_FULL, op::WRITE_NO_SNP_PTL, op::WRITE_BACK_PTL, op::EVICT]);
            if matches!(req.opcode, op::WRITE_NO_SNP_FULL | op::WRITE_NO_SNP_PTL) {
                req.snp_attr = f.rng.pct(10);
                req.mem_attr = 0;
            }
            if matches!(req.opcode, op::WRITE_UNIQUE_PTL | op::WRITE_NO_SNP_PTL | op::WRITE_BACK_PTL) {
                req.size = f.pick(&[3u8, 4, 5]);
            }
            f.flit(Dir::AtoB, req.clone());
            let resp = f.pick(&[0u8, 1, 2, 6, 7]);
            let wop = if f.rng.pct(50) { op::COMP_DBID_RESP } else { op::DBID_RESP };
            f.flit(Dir::BtoA, Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode: wop, resp, dbid: 0x50, ..Default::default() });
            let ids = dids(&mut f);
            let opc = if matches!(req.opcode, op::WRITE_NO_SNP_FULL | op::WRITE_NO_SNP_PTL | op::WRITE_UNIQUE_FULL | op::WRITE_UNIQUE_PTL) { op::NON_COPY_BACK_WR_DATA } else { op::COPY_BACK_WR_DATA };
            for d in ids {
                let b = be(&mut f);
                f.flit(Dir::AtoB, Flit { ch: Ch::Dat, src: node, tgt: home, txn: 0x50, opcode: opc, resp, be: b, data_id: d, ..Default::default() });
            }
            if f.rng.pct(50) {
                f.flit(Dir::BtoA, Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode: op::COMP, resp, ..Default::default() });
            }
        }
        2 => {
            // atomics: windows of every size and alignment
            req.opcode = f.pick(&[0x28u8, 0x30, 0x38, 0x39]);
            req.size = f.pick(&[0u8, 1, 2, 3, 4, 5]);
            req.snp_attr = false;
            req.mem_attr = f.pick(&[0u8, 2, 4]);
            req.addr = addr + u64::from(f.pick(&[0u8, 1, 2, 4, 8, 16]));
            f.flit(Dir::AtoB, req.clone());
            f.flit(Dir::BtoA, Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode: op::DBID_RESP, dbid: 0x50, ..Default::default() });
            let n = f.pick(&[1u32, 2]);
            for b in 0..n {
                let bm = be(&mut f);
                f.flit(Dir::AtoB, Flit { ch: Ch::Dat, src: node, tgt: home, txn: 0x50, opcode: op::NON_COPY_BACK_WR_DATA, be: bm, data_id: (b * 2) as u8, ..Default::default() });
            }
            if req.opcode != 0x28 {
                for b in 0..n {
                    let bm = be(&mut f);
                    f.flit(Dir::BtoA, Flit { ch: Ch::Dat, src: home, tgt: node, txn, opcode: op::COMP_DATA, be: bm, data_id: (b * 2) as u8, ..Default::default() });
                }
            } else {
                f.flit(Dir::BtoA, Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode: op::COMP, ..Default::default() });
            }
        }
        3 => {
            // Exclusive CleanUnique / MakeUnique / CleanShared with the response variants
            req.opcode = f.pick(&[op::CLEAN_UNIQUE, op::MAKE_UNIQUE, op::CLEAN_SHARED, op::CLEAN_INVALID, op::MAKE_INVALID, op::EVICT]);
            req.excl = f.rng.pct(60);
            req.exp_ack = f.rng.pct(50);
            if matches!(req.opcode, op::CLEAN_SHARED | op::CLEAN_INVALID | op::MAKE_INVALID) {
                req.snp_attr = false;
                req.mem_attr = 0;
            }
            f.flit(Dir::AtoB, req.clone());
            let resp = f.below8();
            let err = f.rng.below(4) as u8;
            f.flit(Dir::BtoA, Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode: op::COMP, resp, resp_err: err, dbid: 0x44, ..Default::default() });
            if req.exp_ack {
                f.flit(Dir::AtoB, Flit { ch: Ch::Rsp, src: node, tgt: home, txn: 0x44, opcode: op::COMP_ACK, ..Default::default() });
            }
        }
        4 => {
            // retry, then a credit given back instead of a resend
            req.opcode = f.pick(&[op::READ_SHARED, op::WRITE_BACK_FULL, op::CLEAN_UNIQUE, op::READ_NO_SNP]);
            if req.opcode == op::READ_NO_SNP {
                req.snp_attr = false;
                req.mem_attr = 0;
                req.size = 4;
            }
            f.flit(Dir::AtoB, req.clone());
            let pcrd = f.pick(&[0u8, 1, 3]);
            f.flit(Dir::BtoA, Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode: op::RETRY_ACK, pcrd, ..Default::default() });
            let grants = f.pick(&[0u32, 1, 1, 2]);
            for _ in 0..grants {
                f.flit(Dir::BtoA, Flit { ch: Ch::Rsp, src: home, tgt: node, txn: 0, opcode: op::PCRD_GRANT, pcrd, ..Default::default() });
            }
            let returns = f.pick(&[0u32, 1, 1, 2, 3]);
            for _ in 0..returns {
                let t = if f.rng.pct(85) { pcrd } else { 2 };
                f.flit(Dir::AtoB, Flit { ch: Ch::Req, src: node, tgt: home, txn: 0x77, opcode: op::PCRD_RETURN, pcrd: t, ..Default::default() });
            }
        }
        5 => {
            // a DVM operation: the request, the snoops to the other nodes (two parts), their responses, the data and the Comp
            req.opcode = op::DVM_OP;
            req.size = 3;
            req.snp_attr = false;
            req.mem_attr = 0;
            req.addr = f.pick(&[0u64, 1 << 11, 2 << 11, 3 << 11, 4 << 11, 5 << 11, 0x8, 0x800 | 0x10]);
            f.flit(Dir::AtoB, req.clone());
            f.flit(Dir::BtoA, Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode: op::DBID_RESP, dbid: 0x50, ..Default::default() });
            let b = be(&mut f);
            f.flit(Dir::AtoB, Flit { ch: Ch::Dat, src: node, tgt: home, txn: 0x50, opcode: op::NON_COPY_BACK_WR_DATA, be: b, data: [req.addr, 0, 0, 0], ..Default::default() });
            let other = if node == 1 { 2 } else { 1 };
            let parts = f.pick(&[1u32, 2, 2]);
            for p in 0..parts {
                let good = dvm_ref::parts(req.addr, req.addr, 48)[p as usize];
                let a = if f.rng.pct(85) { good.0 } else { good.0 ^ 0x40 };
                f.flit(Dir::BtoA, Flit { ch: Ch::Snp, src: home, tgt: other, txn: 0x60 + p as u16, opcode: op::SNP_DVM_OP, addr: a, fwd_nid: good.1, fwd_txn: good.2.into(), ..Default::default() });
                if f.rng.pct(85) {
                    f.flit(Dir::AtoB, Flit { ch: Ch::Rsp, src: other, tgt: home, txn: 0x60 + p as u16, opcode: op::SNP_RESP, ..Default::default() });
                }
            }
            f.flit(Dir::BtoA, Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode: op::COMP, ..Default::default() });
        }
        _ => {
            // snoop responses of every kind to a snoop of a state, with data of every width
            let sop = f.pick(&[op::SNP_SHARED, op::SNP_CLEAN, op::SNP_ONCE, op::SNP_UNIQUE, op::SNP_CLEAN_INVALID, op::SNP_MAKE_INVALID, op::SNP_CLEAN_SHARED, op::SNP_NOT_SHARED_DIRTY, op::SNP_SHARED_FWD, op::SNP_UNIQUE_FWD, op::SNP_CLEAN_FWD, op::SNP_ONCE_FWD]);
            let st = f.pick(&[St::I, St::UC, St::UD, St::SC, St::SD, St::UCE, St::UDP]);
            let end = f.pick(&[St::I, St::UC, St::UD, St::SC, St::SD, St::UCE, St::UDP]);
            f.cyc += 1;
            f.ev(Ev::State { node, addr, from: St::I, to: st, why: Why::Req { opc: op::READ_UNIQUE, resp: 6 } });
            let fwd = matches!(sop, 0x11..=0x17);
            let (dn, rts) = (f.rng.pct(30), f.rng.pct(50));
            f.flit(Dir::BtoA, Flit { ch: Ch::Snp, src: home, tgt: node, txn: 0x70, opcode: sop, addr, fwd_nid: if fwd { 3 } else { 0 }, fwd_txn: if fwd { 0x61 } else { 0 }, dngsd: dn, ret_to_src: rts, ..Default::default() });
            let dat = f.rng.pct(50);
            let pd = f.rng.pct(40);
            let resp = (match end {
                St::I => 0u8,
                St::SC => 1,
                St::UC | St::UCE => 2,
                St::UD | St::UDP => 6,
                St::SD => 7,
            }) | if pd { 4 } else { 0 };
            if dat {
                let ids = dids(&mut f);
                for d in ids {
                    let b = be(&mut f);
                    let fs = f.rng.below(8) as u8;
                    f.flit(Dir::AtoB, Flit { ch: Ch::Dat, src: node, tgt: home, txn: 0x70, opcode: if fwd { op::SNP_RESP_DATA_FWDED } else { op::SNP_RESP_DATA }, resp, be: b, data_id: d, fwd_state: fs, ..Default::default() });
                }
            } else {
                let fs = f.rng.below(8) as u8;
                f.flit(Dir::AtoB, Flit { ch: Ch::Rsp, src: node, tgt: home, txn: 0x70, opcode: if fwd { op::SNP_RESP_FWDED } else { op::SNP_RESP }, resp, fwd_state: fs, ..Default::default() });
            }
            f.cyc += 1;
            f.ev(Ev::State { node, addr, from: st, to: end, why: Why::Snoop { opc: sop, dat, resp: resp & 7, dngsd: false } });
        }
    }
    f.cyc += 3;
    f.ck.finish();
    f
}

impl Flow {
    fn below8(&mut self) -> u8 {
        self.rng.below(8) as u8
    }
}

#[test]
fn data_flow_sweep_pins_every_violation() {
    let mut h = Fnv::new();
    let mut fired = std::collections::BTreeSet::new();
    for seed in 0..1_000_000u64 {
        let f = flow2(seed);
        fired.extend(f.ck.violations.iter().map(|v| v.rule));
        digest_chi(&mut h, &f.ck);
        if seed % 20_000 == 19_999 {
            cp("flow2_sweep", (seed / 20_000) as u32, &h);
        }
    }
    assert!(fired.len() >= 25, "{}", fired.len());
    pin("flow2_sweep", h.0);
}

/// MaxOutstanding: more than 1024 transactions of one node on one link are outstanding (E.b: 1024 TxnIDs of the 12-bit field are allowed by the checker's limit).
#[test]
fn the_1025th_outstanding_request_of_a_node_is_a_violation_and_other_nodes_are_counted_apart() {
    for (node2, link2, expect) in [(1u16, 0usize, true), (2, 0, false), (1, 1, false)] {
        let mut f = Flow::new(7);
        f.link = 0;
        for t in 0..1024u16 {
            f.flit(Dir::AtoB, Flit { ch: Ch::Req, src: 1, tgt: 0, txn: t, opcode: op::READ_ONCE, addr: 0x8000_0000, size: 6, allow_retry: true, snp_attr: true, mem_attr: 0b0101, ..Default::default() });
            if f.ck.violations.iter().any(|v| v.rule == Rule::MaxOutstanding) {
                panic!("a violation at the {}th request", t + 1);
            }
            // keep the credits coming: one per flit
            f.ev(Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
        }
        assert!(!f.ck.fired(Rule::MaxOutstanding));
        f.link = link2;
        f.flit(Dir::AtoB, Flit { ch: Ch::Req, src: node2, tgt: 0, txn: 2000, opcode: op::READ_ONCE, addr: 0x8000_0000, size: 6, allow_retry: true, snp_attr: true, mem_attr: 0b0101, ..Default::default() });
        assert_eq!(f.ck.fired(Rule::MaxOutstanding), expect, "node {node2} link {link2}");
        if expect {
            assert_eq!(f.ck.fired_count(Rule::MaxOutstanding), 1);
            let v = f.ck.violations.iter().find(|v| v.rule == Rule::MaxOutstanding).unwrap();
            assert!(v.msg.contains("1025 outstanding transactions"), "{}", v.msg);
        }
    }
}

#[test]
fn accessors_and_defaults_of_the_checker() {
    let links = vec![LinkCfg { req_dir: Dir::AtoB, sn_link: false }];
    let cfg = ChiCfg::new(links.clone(), 32);
    assert_eq!((cfg.dvm_links, cfg.data_bytes, cfg.links.len()), (0, 32, 1));
    let mut ck = Checker::new(cfg);
    assert!(ck.violations.is_empty() && ck.counts.is_empty() && ck.tap.is_none());
    assert!(!ck.fired(Rule::NoCredit) && ck.fired_count(Rule::NoCredit) == 0);
    ck.set_dvm_links(0b11);
    assert_eq!(ck.cfg().dvm_links, 0b11);
    // a flit without a credit: the rule fires once, `fired` / `fired_count` answer for that rule only
    ck.event(1, Ev::Flit { link: 0, dir: Dir::AtoB, flit: Flit { ch: Ch::Req, opcode: 0, ..Default::default() } });
    assert!(ck.fired(Rule::NoCredit));
    assert_eq!(ck.fired_count(Rule::NoCredit), 1);
    assert!(!ck.fired(Rule::FlitInactive) || ck.fired_count(Rule::FlitInactive) == 1);
    assert!(!ck.fired(Rule::CreditLeak) && ck.fired_count(Rule::CreditLeak) == 0);
    ck.event(2, Ev::Flit { link: 0, dir: Dir::AtoB, flit: Flit { ch: Ch::Req, opcode: 0, ..Default::default() } });
    assert_eq!(ck.fired_count(Rule::NoCredit), 2);
    assert_eq!(ck.violations[0].cycle, 1);
    assert_eq!(ck.violations[ck.violations.len() - 1].cycle, 2);
    // the tap records every event with its cycle, in order
    let mut ck = Checker::new(ChiCfg::new(links, 32));
    ck.tap = Some(Vec::new());
    ck.event(5, Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req });
    ck.event(6, Ev::Pend { link: 0, dir: Dir::BtoA, ch: Ch::Dat });
    let t = ck.tap.take().unwrap();
    assert_eq!(t, vec![(5, Ev::Lcrd { link: 0, dir: Dir::AtoB, ch: Ch::Req }), (6, Ev::Pend { link: 0, dir: Dir::BtoA, ch: Ch::Dat })]);
}

/// The opcode numbers of E.b Tables 13-13 .. 13-16 (REQ, RSP, SNP, DAT).
#[test]
fn opcode_constants_and_validity_follow_the_opcode_tables() {
    use op::*;
    for (got, want) in [
        (REQ_LCRD_RETURN, 0x00), (READ_SHARED, 0x01), (READ_CLEAN, 0x02), (READ_ONCE, 0x03), (READ_NO_SNP, 0x04), (PCRD_RETURN, 0x05), (READ_UNIQUE, 0x07), (CLEAN_SHARED, 0x08), (CLEAN_INVALID, 0x09), (MAKE_INVALID, 0x0A),
        (CLEAN_UNIQUE, 0x0B), (MAKE_UNIQUE, 0x0C), (EVICT, 0x0D), (WRITE_EVICT_FULL, 0x15), (WRITE_CLEAN_FULL, 0x17), (WRITE_UNIQUE_PTL, 0x18), (WRITE_UNIQUE_FULL, 0x19), (WRITE_BACK_PTL, 0x1A), (WRITE_BACK_FULL, 0x1B),
        (WRITE_NO_SNP_PTL, 0x1C), (WRITE_NO_SNP_FULL, 0x1D), (READ_NOT_SHARED_DIRTY, 0x26), (DVM_OP, 0x14), (PREFETCH_TGT, 0x3A),
        (RSP_LCRD_RETURN, 0x0), (SNP_RESP, 0x1), (COMP_ACK, 0x2), (RETRY_ACK, 0x3), (COMP, 0x4), (COMP_DBID_RESP, 0x5), (DBID_RESP, 0x6), (PCRD_GRANT, 0x7), (READ_RECEIPT, 0x8), (SNP_RESP_FWDED, 0x9), (RESP_SEP_DATA, 0xB), (DBID_RESP_ORD, 0xE),
        (SNP_SHARED, 0x01), (SNP_CLEAN, 0x02), (SNP_ONCE, 0x03), (SNP_NOT_SHARED_DIRTY, 0x04), (SNP_UNIQUE_STASH, 0x05), (SNP_MAKE_INVALID_STASH, 0x06), (SNP_UNIQUE, 0x07), (SNP_CLEAN_SHARED, 0x08), (SNP_CLEAN_INVALID, 0x09),
        (SNP_MAKE_INVALID, 0x0A), (SNP_STASH_UNIQUE, 0x0B), (SNP_STASH_SHARED, 0x0C), (SNP_DVM_OP, 0x0D), (SNP_SHARED_FWD, 0x11), (SNP_CLEAN_FWD, 0x12), (SNP_ONCE_FWD, 0x13), (SNP_NOT_SHARED_DIRTY_FWD, 0x14), (SNP_UNIQUE_FWD, 0x17), (SNP_QUERY, 0x10),
        (SNP_RESP_DATA, 0x1), (COPY_BACK_WR_DATA, 0x2), (NON_COPY_BACK_WR_DATA, 0x3), (COMP_DATA, 0x4), (SNP_RESP_DATA_PTL, 0x5), (SNP_RESP_DATA_FWDED, 0x6), (WRITE_DATA_CANCEL, 0x7), (DATA_SEP_RESP, 0xB), (NCB_WR_DATA_COMP_ACK, 0xC),
    ] {
        assert_eq!(got, want);
    }
    // a flit with an unassigned opcode is a ReservedOpcode violation, an assigned one is not (opcode 0 is a link flit)
    let rsp_ok = |o: u8| matches!(o, 0x0..=0xE | 0x10 | 0x11 | 0x14);
    let snp_ok = |o: u8| matches!(o, 0x00..=0x0D | 0x10..=0x17);
    let dat_ok = |o: u8| matches!(o, 0x0..=0x7 | 0xB | 0xC);
    for ch in Ch::ALL {
        for o in 0..=255u8 {
            let mut f = Flow::new(1);
            f.link = 0;
            let src = 1;
            let fl = Flit { ch, src, tgt: 0, txn: 5, opcode: o, ..Default::default() };
            let dir = if ch == Ch::Snp { Dir::BtoA } else { Dir::AtoB };
            f.flit(dir, fl);
            let reserved = f.ck.fired(Rule::ReservedOpcode);
            let want = o != 0 && match ch {
                Ch::Req => req_class(o).is_none(),
                Ch::Rsp => !rsp_ok(o),
                Ch::Snp => !snp_ok(o),
                Ch::Dat => !dat_ok(o),
            };
            assert_eq!(reserved, want, "{ch:?} opcode {o:#x}");
        }
    }
}

#[test]
fn rule_ids_and_names_follow_the_catalogue() {
    // docs/ref/chi/rules.md: `| ID | Name | ...` rows; each Rule's id() is the ID of the row that names it
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/chi/rules.md")).expect("rules.md");
    let mut rows = std::collections::BTreeMap::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split('|').map(str::trim).collect();
        if c.len() >= 5 && c[1].contains('-') && c[1].chars().next().is_some_and(|x| x.is_ascii_uppercase()) && !c[1].starts_with("NC-") {
            rows.insert(c[2].to_string(), c[1].to_string());
        }
    }
    let mut n = 0;
    for r in Rule::all() {
        let name = format!("{r:?}");
        assert_eq!(rows.get(&name).map(String::as_str), Some(r.id()), "{name}");
        assert!(!r.cite().is_empty() && r.cite() != "?", "{name}");
        n += 1;
    }
    assert_eq!(n, rows.len(), "every catalogue row has a Rule");
    let ids: std::collections::BTreeSet<&str> = Rule::all().map(Rule::id).collect();
    assert_eq!(ids.len(), n, "the ids are distinct");
}

/// A PCrdReturn gives back one held credit of its type; a second one, one of another type, or one with no PCrdGrant held is a violation (E.b 2.11.4).
#[test]
fn a_credit_is_returned_once_and_only_of_the_type_granted() {
    let mut f = Flow::new(3);
    f.link = 0;
    let (node, home) = (1u16, 0u16);
    let rsp = |opcode: u8, pcrd: u8, txn: u16| Flit { ch: Ch::Rsp, src: home, tgt: node, txn, opcode, pcrd, ..Default::default() };
    f.flit(Dir::BtoA, rsp(op::PCRD_GRANT, 2, 0));
    let ret = |pcrd: u8| Flit { ch: Ch::Req, src: node, tgt: home, txn: 9, opcode: op::PCRD_RETURN, pcrd, ..Default::default() };
    f.flit(Dir::AtoB, ret(2));
    assert!(!f.ck.fired(Rule::PCrdReturnNoCredit), "{:?}", f.ck.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    f.flit(Dir::AtoB, ret(2));
    assert_eq!(f.ck.fired_count(Rule::PCrdReturnNoCredit), 1, "the credit was returned already");
    f.flit(Dir::BtoA, rsp(op::PCRD_GRANT, 1, 0));
    f.flit(Dir::AtoB, ret(3));
    assert_eq!(f.ck.fired_count(Rule::PCrdReturnNoCredit), 2, "a credit of another type");
    f.flit(Dir::AtoB, ret(1));
    assert_eq!(f.ck.fired_count(Rule::PCrdReturnNoCredit), 2);
    // two grants, two returns
    f.flit(Dir::BtoA, rsp(op::PCRD_GRANT, 0, 0));
    f.flit(Dir::BtoA, rsp(op::PCRD_GRANT, 0, 0));
    f.flit(Dir::AtoB, ret(0));
    f.flit(Dir::AtoB, ret(0));
    assert_eq!(f.ck.fired_count(Rule::PCrdReturnNoCredit), 2);
    f.flit(Dir::AtoB, ret(0));
    assert_eq!(f.ck.fired_count(Rule::PCrdReturnNoCredit), 3);
}

/// The size of an atomic is reported in bytes; a size beyond the 3-bit field is reported as 128 bytes at most.
#[test]
fn an_atomic_with_a_bad_size_reports_the_size_in_bytes() {
    for (size, text) in [(6u8, "Size 64 bytes"), (7, "Size 128 bytes"), (9, "Size 128 bytes")] {
        let mut f = Flow::new(5);
        f.link = 0;
        f.flit(Dir::AtoB, Flit { ch: Ch::Req, src: 1, tgt: 0, txn: 4, opcode: 0x38, addr: 0x8000_0000, size, allow_retry: true, mem_attr: 0, ..Default::default() });
        let v: Vec<String> = f.ck.violations.iter().filter(|v| v.rule == Rule::AtomicReq).map(|v| v.msg.clone()).collect();
        assert_eq!(v.len(), 1, "size {size}: {v:?}");
        assert!(v[0].contains(text), "size {size}: {}", v[0]);
    }
}
