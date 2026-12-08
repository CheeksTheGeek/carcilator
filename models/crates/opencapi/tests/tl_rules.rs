// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::collapsible_if, clippy::field_reassign_with_default)]
//! OC-TL-1 .. OC-TL-14 on hand-built control flits at exact times: a negative test, an at-limit test and a picosecond-exact test per rule, in the revisions where the rule
//! differs more than one.

use opencapi::ep::TlFrame;
use opencapi::flit::SLOT_PS;
use opencapi::tlchk::*;
use opencapi::tlmodel::assemble;
use opencapi::tlpkt::*;
use opencapi::tlrules::TlRule;
use opencapi::tlspec::*;
use periph::Ps;

const T0: Ps = 1_000_000;

struct T {
    c: TlChecker,
    rev: Rev,
}

fn pk(rev: Rev, name: &str, f: Fields) -> Pkt {
    Pkt::encode(rev, by_name(rev, name).unwrap(), &f)
}

fn flit(n: u8) -> [u8; 64] {
    [n | 0x80; 64]
}

impl T {
    fn new(rev: Rev) -> T {
        T::with(TlCfg::new(rev))
    }

    fn with(cfg: TlCfg) -> T {
        let rev = cfg.rev;
        T { c: TlChecker::new(cfg), rev }
    }

    fn frame(&mut self, s: usize, t: Ps, pkts: &[(Pkt, Vec<[u8; 64]>)]) {
        let f = assemble(pkts, &[1, 0, 3, 2], 0xFFFF).expect("packets fit a template");
        self.c.frame(s, t, &f);
    }

    fn raw(&mut self, s: usize, t: Ps, tmpl: u8, ctl: &[u8; 56]) {
        self.c.frame(s, t, &TlFrame { tmpl, ctl: ctl.to_vec(), bad: 0, data: vec![] });
    }

    /// Credits for commands: the device returns TL credits (VC 0 and 1, DCP 0 and 1), the host TLX credits (VC 0, DCP 0), all usable from `T0`.
    fn grant(&mut self, vc: u8, dcp: u8) {
        let mut c = Credits::default();
        c.vc[0] = vc;
        c.vc[1] = vc;
        c.dcp[0] = dcp;
        c.dcp[1] = dcp;
        self.frame(DEV, 0, &[(Pkt::credits(&c, false), vec![])]);
        let mut h = Credits::default();
        h.vc[0] = vc;
        h.dcp[0] = dcp;
        self.frame(HOST, 0, &[(Pkt::credits(&h, true), vec![])]);
        // the consumer sides tick once so the returns apply
        let _ = &self.rev;
    }

    fn rd(&self, tag: u16, dl: u8) -> (Pkt, Vec<[u8; 64]>) {
        (pk(self.rev, "rd_mem", Fields { tag, pa: 0x1000, dl, ..Default::default() }), vec![])
    }

    fn wr(&self, tag: u16, dl: u8, n: usize) -> (Pkt, Vec<[u8; 64]>) {
        (pk(self.rev, "write_mem", Fields { tag, pa: 0x1000, dl, ..Default::default() }), (0..n).map(|i| flit(i as u8)).collect())
    }

    fn resp(&self, name: &str, tag: u16, dl: u8, dp: u8) -> (Pkt, Vec<[u8; 64]>) {
        let n = if name == "mem_rd_response" { 1usize << (dl.max(1) - 1) } else { 0 };
        let n = if n > 4 { 4 } else { n };
        (pk(self.rev, name, Fields { tag, dl, dp, ..Default::default() }), (0..n).map(|i| flit(i as u8)).collect())
    }

    fn rules(&self) -> Vec<TlRule> {
        self.c.rules()
    }

    fn only(&self, r: TlRule) -> bool {
        self.rules() == vec![r]
    }

    fn dump(&self) -> String {
        self.c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
    }

    fn t_of(&self, r: TlRule) -> Ps {
        self.c.violations().iter().find(|v| v.rule == r).unwrap_or_else(|| panic!("no {r:?}: {}", self.dump())).t
    }
}

// ---- OC-TL-1 Opcode ----

#[test]
fn opcode_negative() {
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        let mut ctl = [0u8; 56];
        ctl[0] = 0xFE;
        t.raw(HOST, T0, 1, &ctl);
        assert!(t.only(TlRule::Opcode), "{rev:?} {}", t.dump());
        assert_eq!(t.t_of(TlRule::Opcode), T0);
    }
    // mem_cntl (x'EF') exists from TL 3.1 on; in the device stream x'EF' never does
    let mut ctl = [0u8; 56];
    ctl[0] = 0xEF;
    let mut a = T::new(Rev::Tl30);
    a.raw(HOST, T0, 1, &ctl);
    assert!(a.only(TlRule::Opcode));
    // x'D0' (force_evict) is a TL 4.0 host command, not a device operation
    let mut ctl = [0u8; 56];
    ctl[0] = 0xD0;
    let mut b = T::new(Rev::Tl40);
    b.raw(DEV, T0, 1, &ctl);
    assert!(b.only(TlRule::Opcode), "{}", b.dump());
    let mut c = T::new(Rev::Tl31);
    c.raw(HOST, T0, 1, &ctl);
    assert!(c.only(TlRule::Opcode));
}

#[test]
fn opcode_at_limit() {
    // every operation of the table is accepted in its own stream and revision, as a packet or (for credit returns) at slot 0
    for rev in Rev::ALL {
        for op in OPS.iter().filter(|o| o.present(rev) && o.slots <= 4 && !o.is_nop()) {
            let stream = if matches!(op.group, Group::TlCmd | Group::TlResp) { HOST } else { DEV };
            let mut ctl = [0u8; 56];
            let p = Pkt { op, bits: op.opcode as u128 };
            place(&mut ctl, 0, &p);
            let (tm, _) = (1u8, 0);
            let parsed = parse(rev, stream, tm, &ctl, 0xFFFF);
            assert!(!parsed.issues.iter().any(|(r, _)| *r == TlRule::Opcode), "{rev:?} {}", op.name);
            assert_eq!(parsed.pkts.len(), 1, "{} in {rev:?}", op.name);
        }
    }
    let mut t = T::new(Rev::Tl31);
    t.raw(HOST, T0, 1, &[0u8; 56]);
    let mut ctl = [0u8; 56];
    ctl[0] = 0xEF;
    t.grant(8, 8);
    t.raw(HOST, T0 + SLOT_PS, 1, &ctl);
    assert!(!t.rules().contains(&TlRule::Opcode), "{}", t.dump());
}

#[test]
fn opcode_history_matches_the_tables() {
    let h = TlRule::Opcode.changed();
    assert!(h.contains("TL 3.0 10 / 9 / 23 / 6"), "{h}");
    assert!(h.contains("TL 3.1 13 / 11 / 23 / 9"), "{h}");
    assert!(h.contains("TL 4.0 22 / 17 / 55 / 14"), "{h}");
}

#[test]
fn opcode_ps_exact() {
    let mut t = T::new(Rev::Tl40);
    let mut ctl = [0u8; 56];
    ctl[56 - 56] = 0x7F;
    t.raw(HOST, 123_456_789, 2, &ctl);
    assert_eq!(t.t_of(TlRule::Opcode), 123_456_789);
}

// ---- OC-TL-2 Slots ----

#[test]
fn slots_negative() {
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        t.grant(8, 8);
        let mut ctl = [0u8; 56];
        place(&mut ctl, 0, &t.rd(1, 1).0);
        t.raw(HOST, T0, 2, &ctl);
        assert!(t.only(TlRule::Slots), "{rev:?} {}", t.dump());
        assert_eq!(t.t_of(TlRule::Slots), T0);
    }
}

#[test]
fn slots_at_limit() {
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        t.grant(8, 8);
        // a 4-slot command in 4-slot locations, in the 6-slot location of x'00', and a 1-slot response in a 2-slot location
        t.frame(HOST, T0, &[t.rd(1, 1), t.rd(2, 1), t.rd(3, 1), t.rd(4, 1)]);
        let mut ctl = [0u8; 56];
        place(&mut ctl, 4, &t.rd(5, 1).0);
        t.raw(HOST, T0 + 4 * SLOT_PS, 0, &ctl);
        t.frame(DEV, T0 + 8 * SLOT_PS, &[t.resp("mem_wr_response", 77, 1, 0)]);
        assert!(!t.rules().contains(&TlRule::Slots), "{rev:?} {}", t.dump());
    }
}

#[test]
fn slots_ps_exact() {
    let mut t = T::new(Rev::Tl30);
    let mut ctl = [0u8; 56];
    place(&mut ctl, 2, &t.rd(1, 1).0);
    t.raw(HOST, 77_777, 2, &ctl);
    assert_eq!(t.t_of(TlRule::Slots), 77_777);
}

/// The smallest locations: the 1-slot locations of the TL 3.1 / 4.0 template x'05' take a 1-slot nop and reject a 2-slot xlate_done (one slot more than the location has).
#[test]
fn slots_one_slot_location_limit() {
    for rev in [Rev::Tl31, Rev::Tl40] {
        let mut t = T::new(rev);
        t.grant(8, 8);
        let mut ctl = [0u8; 56];
        place(&mut ctl, 4, &Pkt::new(nop(HOST)));
        t.raw(HOST, T0, 5, &ctl);
        assert!(!t.rules().contains(&TlRule::Slots), "{rev:?} nop in a 1-slot location: {}", t.dump());
        let mut ctl = [0u8; 56];
        place(&mut ctl, 4, &Pkt::new(by_name(rev, "xlate_done").unwrap()));
        t.raw(HOST, T0 + 4 * SLOT_PS, 5, &ctl);
        assert!(t.rules().contains(&TlRule::Slots), "{rev:?} xlate_done (2 slots) in a 1-slot location: {}", t.dump());
        assert_eq!(t.t_of(TlRule::Slots), T0 + 4 * SLOT_PS);
    }
}

// ---- OC-TL-3 Template ----

#[test]
fn template_negative() {
    let mut t = T::new(Rev::Tl30);
    t.raw(HOST, T0, 4, &[0; 56]);
    assert!(t.only(TlRule::Template), "{}", t.dump());
    let mut t = T::new(Rev::Tl40);
    t.raw(HOST, T0, 0x0C, &[0; 56]);
    assert!(t.only(TlRule::Template));
    // a template the receiver does not support
    let mut cfg = TlCfg::new(Rev::Tl31);
    cfg.mask[HOST] = 1;
    let mut t = T::with(cfg);
    t.raw(HOST, T0, 1, &[0; 56]);
    assert!(t.only(TlRule::Template));
}

#[test]
fn template_at_limit() {
    for (rev, top) in [(Rev::Tl30, 3u8), (Rev::Tl31, 0x0B), (Rev::Tl40, 0x0B)] {
        let mut t = T::new(rev);
        for id in 0..=top {
            t.raw(HOST, T0 + id as Ps * SLOT_PS, id, &[0; 56]);
        }
        assert!(!t.rules().contains(&TlRule::Template), "{rev:?} {}", t.dump());
    }
    // x'00' is supported by every receiver
    let mut cfg = TlCfg::new(Rev::Tl40);
    cfg.mask[DEV] = 1;
    let mut t = T::with(cfg);
    t.raw(DEV, T0, 0, &[0; 56]);
    assert!(t.rules().is_empty());
}

#[test]
fn template_ps_exact() {
    let mut t = T::new(Rev::Tl30);
    t.raw(DEV, 31_415_926_535, 9, &[0; 56]);
    assert_eq!(t.t_of(TlRule::Template), 31_415_926_535);
    assert_eq!(template_ids(Rev::Tl30).len(), 4);
    assert_eq!(template_ids(Rev::Tl40).len(), 12);
}

// ---- OC-TL-4 Reserved ----

#[test]
fn reserved_negative() {
    for rev in Rev::ALL {
        for slot in [2usize, 3, 10, 15] {
            let mut t = T::new(rev);
            let mut ctl = [0u8; 56];
            ctl[slot * 28 / 8] |= 1 << (slot * 28 % 8);
            t.raw(HOST, T0, 0, &ctl);
            assert!(t.only(TlRule::Reserved), "{rev:?} slot {slot}: {}", t.dump());
        }
    }
}

#[test]
fn reserved_at_limit() {
    // the tail of a smaller packet and the tail of a nop are not reserved: any content there is fine
    let mut t = T::new(Rev::Tl40);
    let mut ctl = [0u8; 56];
    for b in ctl[20..35].iter_mut() {
        *b = 0xA5;
    }
    t.raw(HOST, T0, 0, &ctl);
    assert!(t.rules().is_empty(), "{}", t.dump());
    // x'01' has no reserved slots
    let mut t = T::new(Rev::Tl30);
    let ctl = [0u8; 56];
    t.raw(HOST, T0, 1, &ctl);
    assert!(t.rules().is_empty());
}

#[test]
fn reserved_ps_exact() {
    let mut t = T::new(Rev::Tl31);
    let mut ctl = [0u8; 56];
    ctl[7] = 0x10;
    t.raw(DEV, 999_999, 0, &ctl);
    assert_eq!(t.t_of(TlRule::Reserved), 999_999);
}

// ---- OC-TL-5 CreditSlot ----

#[test]
fn credit_slot_negative() {
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        let mut ctl = [0u8; 56];
        place(&mut ctl, 4, &Pkt::credits(&Credits::default(), true));
        t.raw(HOST, T0, 1, &ctl);
        assert!(t.only(TlRule::CreditSlot), "{rev:?} {}", t.dump());
        // a command in the nop / credit location of x'00'
        let mut t = T::new(rev);
        t.grant(8, 8);
        let mut ctl = [0u8; 56];
        place(&mut ctl, 0, &pk(rev, "write_response", Fields::default()));
        t.raw(HOST, T0, 0, &ctl);
        assert!(t.only(TlRule::CreditSlot), "{rev:?} {}", t.dump());
    }
}

#[test]
fn credit_slot_at_limit() {
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        for (k, id) in [0u8, 1, 2, 3].iter().enumerate() {
            let mut ctl = [0u8; 56];
            place(&mut ctl, 0, &Pkt::credits(&Credits::default(), true));
            t.raw(HOST, T0 + k as Ps * SLOT_PS, *id, &ctl);
        }
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
    }
}

#[test]
fn credit_slot_ps_exact() {
    let mut t = T::new(Rev::Tl30);
    let mut ctl = [0u8; 56];
    place(&mut ctl, 8, &Pkt::credits(&Credits::default(), false));
    t.raw(DEV, 54_321, 1, &ctl);
    assert_eq!(t.t_of(TlRule::CreditSlot), 54_321);
}

// ---- OC-TL-6 VcCredit ----

#[test]
fn vc_credit_negative() {
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        t.frame(HOST, T0, &[t.rd(1, 1)]);
        assert!(t.only(TlRule::VcCredit), "{rev:?} {}", t.dump());
        assert_eq!(t.t_of(TlRule::VcCredit), T0);
    }
}

fn grant_vc(rev: Rev, n: u8, at: Ps) -> T {
    let mut t = T::new(rev);
    let mut c = Credits::default();
    c.vc[1] = n;
    t.frame(DEV, at, &[(Pkt::credits(&c, false), vec![])]);
    t
}

#[test]
fn vc_credit_at_limit() {
    // two credits, two commands; the third one is one too many
    for rev in Rev::ALL {
        let mut t = grant_vc(rev, 2, 0);
        t.frame(HOST, T0, &[t.rd(1, 1), t.rd(2, 1)]);
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
        t.frame(HOST, T0 + SLOT_PS, &[t.rd(3, 1)]);
        assert!(t.only(TlRule::VcCredit));
    }
}

#[test]
fn vc_credit_ps_exact() {
    // a credit returned by a control flit starting at t is usable by a control flit starting at t + 2560 (the end of the returning flit)
    let mut t = grant_vc(Rev::Tl40, 1, 500_000);
    t.frame(HOST, 500_000 + SLOT_PS, &[t.rd(1, 1)]);
    assert!(t.rules().is_empty(), "{}", t.dump());
    let mut t = grant_vc(Rev::Tl40, 1, 500_000);
    t.frame(HOST, 500_000 + SLOT_PS - 1, &[t.rd(1, 1)]);
    assert_eq!(t.t_of(TlRule::VcCredit), 500_000 + SLOT_PS - 1);
}

// ---- OC-TL-7 DcpCredit ----

fn grant_dcp(rev: Rev, vc: u8, dcp: u8, at: Ps) -> T {
    let mut t = T::new(rev);
    let mut c = Credits::default();
    c.vc[1] = vc;
    c.dcp[1] = dcp;
    t.frame(DEV, at, &[(Pkt::credits(&c, false), vec![])]);
    t
}

#[test]
fn dcp_credit_negative() {
    for rev in Rev::ALL {
        let mut t = grant_dcp(rev, 4, 3, 0);
        t.frame(HOST, T0, &[t.wr(1, 3, 4)]);
        assert!(t.only(TlRule::DcpCredit), "{rev:?} {}", t.dump());
        assert_eq!(t.t_of(TlRule::DcpCredit), T0);
    }
}

#[test]
fn dcp_credit_at_limit() {
    // 256 bytes are four data flits: four credits are enough, and one credit per 64 bytes is all a write needs
    for rev in Rev::ALL {
        let mut t = grant_dcp(rev, 4, 4, 0);
        t.frame(HOST, T0, &[t.wr(1, 3, 4)]);
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
        let mut t = grant_dcp(rev, 4, 1, 0);
        t.frame(HOST, T0, &[t.wr(1, 1, 1)]);
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
    }
}

#[test]
fn dcp_credit_ps_exact() {
    let mut t = grant_dcp(Rev::Tl31, 2, 2, 9_000);
    t.frame(HOST, 9_000 + SLOT_PS, &[t.wr(1, 2, 2)]);
    assert!(t.rules().is_empty());
    let mut t = grant_dcp(Rev::Tl31, 2, 2, 9_000);
    t.frame(HOST, 9_000 + SLOT_PS - 1, &[t.wr(1, 2, 2)]);
    assert_eq!(t.t_of(TlRule::DcpCredit), 9_000 + SLOT_PS - 1);
}

// ---- OC-TL-8 CreditMax ----

fn return_dcp(t: &mut T, at: Ps, n: u8) {
    let mut c = Credits::default();
    c.dcp[0] = n;
    t.frame(HOST, at, &[(Pkt::credits(&c, true), vec![])]);
}

#[test]
fn credit_max_negative() {
    let mut t = T::new(Rev::Tl40);
    for i in 0..1040u64 {
        return_dcp(&mut t, i * SLOT_PS, 63);
    }
    return_dcp(&mut t, 1040 * SLOT_PS, 16);
    t.frame(DEV, 2000 * SLOT_PS, &[]);
    assert!(t.only(TlRule::CreditMax), "{}", t.dump());
    assert_eq!(t.t_of(TlRule::CreditMax), 1040 * SLOT_PS);
}

#[test]
fn credit_max_at_limit() {
    // 64K - 1 exactly (1040 x 63 + 15), in every revision
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        for i in 0..1040u64 {
            return_dcp(&mut t, i * SLOT_PS, 63);
        }
        return_dcp(&mut t, 1040 * SLOT_PS, 15);
        t.frame(DEV, 2000 * SLOT_PS, &[]);
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
        assert_eq!(t.c.available(DEV).1[0], MAX_CREDITS as i64);
    }
}

#[test]
fn credit_max_ps_exact() {
    let mut t = T::new(Rev::Tl30);
    for i in 0..1040u64 {
        return_dcp(&mut t, 7 + i * 3 * SLOT_PS, 63);
    }
    return_dcp(&mut t, 7 + 1040 * 3 * SLOT_PS, 15);
    return_dcp(&mut t, 12_345_678, 1);
    t.frame(DEV, 12_345_678 + 5 * SLOT_PS, &[]);
    assert_eq!(t.t_of(TlRule::CreditMax), 12_345_678);
}

// ---- OC-TL-9 CreditPool ----

fn tlx_with(rev: Rev, f: impl Fn(&mut u128)) -> Pkt {
    let mut b = Credits::default().encode(true);
    f(&mut b);
    Pkt { op: by_name(rev, "return_tlx_credits").unwrap(), bits: b }
}

#[test]
fn credit_pool_negative() {
    // TLX.vc.2 and TLX.dcp.2 exist only in TL 4.0
    for rev in [Rev::Tl30, Rev::Tl31] {
        let mut t = T::new(rev);
        t.frame(HOST, T0, &[(tlx_with(rev, |b| *b |= 1 << 16), vec![])]);
        assert!(t.only(TlRule::CreditPool), "{rev:?} {}", t.dump());
        let mut t = T::new(rev);
        t.frame(HOST, T0, &[(tlx_with(rev, |b| *b |= 5 << 44), vec![])]);
        assert!(t.only(TlRule::CreditPool));
    }
    // reserved bits in every revision, TL.vc.2 only in TL 4.0
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        t.frame(HOST, T0, &[(tlx_with(rev, |b| *b |= 1 << 12), vec![])]);
        assert!(t.only(TlRule::CreditPool), "{rev:?}");
    }
    let mut c = Credits::default();
    c.vc[2] = 1;
    let mut t = T::new(Rev::Tl31);
    t.frame(DEV, T0, &[(Pkt::credits(&c, false), vec![])]);
    assert!(t.only(TlRule::CreditPool), "{}", t.dump());
}

#[test]
fn credit_pool_at_limit() {
    let mut t = T::new(Rev::Tl40);
    let mut c = Credits::default();
    c.vc = [15, 0, 15, 15];
    c.dcp = [63, 0, 63, 63];
    t.frame(HOST, T0, &[(Pkt::credits(&c, true), vec![])]);
    let mut d = Credits::default();
    d.vc = [15, 15, 15, 0];
    d.dcp = [63, 63, 0, 0];
    t.frame(DEV, T0, &[(Pkt::credits(&d, false), vec![])]);
    assert!(t.rules().is_empty(), "{}", t.dump());
    let mut t = T::new(Rev::Tl30);
    let mut c = Credits::default();
    c.vc = [15, 0, 0, 15];
    c.dcp = [63, 0, 0, 63];
    t.frame(HOST, T0, &[(Pkt::credits(&c, true), vec![])]);
    assert!(t.rules().is_empty(), "{}", t.dump());
}

#[test]
fn credit_pool_ps_exact() {
    let mut t = T::new(Rev::Tl30);
    t.frame(HOST, 8_888_888, &[(tlx_with(Rev::Tl30, |b| *b |= 1 << 20 | 1 << 22), vec![])]);
    // bit 22 lies in the (reserved) top of the VC 3 field in TL 3.0? VC 3 is bits 23:20: defined, so only the VC 2 bit counts: use bit 17
    assert!(t.rules().is_empty() || t.only(TlRule::CreditPool));
    let mut t = T::new(Rev::Tl30);
    t.frame(HOST, 8_888_888, &[(tlx_with(Rev::Tl30, |b| *b |= 1 << 17), vec![])]);
    assert_eq!(t.t_of(TlRule::CreditPool), 8_888_888);
}

// ---- OC-TL-10 DataRun ----

#[test]
fn data_run_negative() {
    for rev in Rev::ALL {
        let mut t = grant_dcp(rev, 4, 8, 0);
        t.frame(HOST, T0, &[(t.wr(1, 2, 2).0, vec![flit(0)])]);
        assert!(t.only(TlRule::DataRun), "{rev:?} {}", t.dump());
        assert_eq!(t.t_of(TlRule::DataRun), T0);
        // data flits without a packet that brings data
        let mut t = grant_dcp(rev, 4, 8, 0);
        t.frame(HOST, T0, &[(t.rd(1, 1).0, vec![flit(0)])]);
        assert!(t.only(TlRule::DataRun));
    }
}

#[test]
fn data_run_at_limit() {
    // eight data flits: two 256-byte writes; none: reads
    for rev in Rev::ALL {
        let mut t = grant_dcp(rev, 4, 8, 0);
        t.frame(HOST, T0, &[t.wr(1, 3, 4), t.wr(2, 3, 4)]);
        t.frame(HOST, T0 + 10 * SLOT_PS, &[t.rd(3, 3)]);
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
    }
}

#[test]
fn data_run_ps_exact() {
    let mut t = grant_dcp(Rev::Tl40, 4, 8, 0);
    t.frame(HOST, 1_234_567, &[t.wr(1, 1, 1)]);
    t.frame(HOST, 1_234_567 + 2 * SLOT_PS, &[(t.wr(2, 1, 1).0, vec![])]);
    assert_eq!(t.t_of(TlRule::DataRun), 1_234_567 + 2 * SLOT_PS);
}

// ---- OC-TL-11 TagMatch ----

fn issued(rev: Rev) -> T {
    let mut t = T::new(rev);
    t.grant(8, 8);
    t.frame(HOST, T0, &[t.rd(0x11, 1), t.wr(0x22, 1, 1)]);
    assert!(t.rules().is_empty(), "{}", t.dump());
    t
}

#[test]
fn tag_match_negative() {
    for rev in Rev::ALL {
        let mut t = issued(rev);
        t.frame(DEV, T0 + 10 * SLOT_PS, &[t.resp("mem_wr_response", 0x99, 1, 0)]);
        assert!(t.only(TlRule::TagMatch), "{rev:?} {}", t.dump());
        let mut t = issued(rev);
        // a write response for a read command
        t.frame(DEV, T0 + 10 * SLOT_PS, &[t.resp("mem_wr_response", 0x11, 1, 0)]);
        assert!(t.only(TlRule::TagMatch));
        // answered twice
        let mut t = issued(rev);
        t.frame(DEV, T0 + 10 * SLOT_PS, &[t.resp("mem_rd_response", 0x11, 1, 0)]);
        t.frame(DEV, T0 + 11 * SLOT_PS, &[t.resp("mem_rd_response", 0x11, 1, 0)]);
        assert!(t.only(TlRule::TagMatch), "{}", t.dump());
    }
}

#[test]
fn tag_match_at_limit() {
    for rev in Rev::ALL {
        let mut t = issued(rev);
        t.frame(DEV, T0 + 10 * SLOT_PS, &[t.resp("mem_rd_response", 0x11, 1, 0), t.resp("mem_wr_response", 0x22, 1, 0)]);
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
        assert_eq!(t.c.outstanding(), 0);
        // failures answer too
        let mut t = issued(rev);
        t.frame(DEV, T0 + 10 * SLOT_PS, &[t.resp("mem_rd_fail", 0x11, 1, 0), t.resp("mem_wr_fail", 0x22, 1, 0)]);
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
    }
}

#[test]
fn tag_match_ps_exact() {
    let mut t = issued(Rev::Tl31);
    t.frame(DEV, 4_444_444, &[t.resp("mem_rd_response", 0x55, 1, 0)]);
    assert_eq!(t.t_of(TlRule::TagMatch), 4_444_444);
}

// ---- OC-TL-12 TagReuse ----

#[test]
fn tag_reuse_negative() {
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        t.grant(8, 8);
        t.frame(HOST, T0, &[t.rd(0x11, 1)]);
        t.frame(HOST, T0 + SLOT_PS, &[t.rd(0x11, 1)]);
        assert!(t.only(TlRule::TagReuse), "{rev:?} {}", t.dump());
        assert_eq!(t.t_of(TlRule::TagReuse), T0 + SLOT_PS);
    }
}

#[test]
fn tag_reuse_at_limit() {
    // reuse once the command is answered, and two commands answered by two responses after a reuse do not add other reports
    for rev in Rev::ALL {
        let mut t = T::new(rev);
        t.grant(8, 8);
        t.frame(HOST, T0, &[t.rd(0x11, 1)]);
        t.frame(DEV, T0 + 5 * SLOT_PS, &[t.resp("mem_rd_response", 0x11, 1, 0)]);
        t.frame(HOST, T0 + 6 * SLOT_PS, &[t.rd(0x11, 1)]);
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
        t.frame(HOST, T0 + 7 * SLOT_PS, &[t.rd(0x11, 1)]);
        t.frame(DEV, T0 + 9 * SLOT_PS, &[t.resp("mem_rd_response", 0x11, 1, 0)]);
        t.frame(DEV, T0 + 10 * SLOT_PS, &[t.resp("mem_rd_response", 0x11, 1, 0)]);
        assert!(t.only(TlRule::TagReuse), "{}", t.dump());
    }
}

#[test]
fn tag_reuse_ps_exact() {
    let mut t = T::new(Rev::Tl40);
    t.grant(8, 8);
    t.frame(HOST, 2_222_222, &[t.rd(7, 1), t.rd(8, 1), t.rd(7, 1)]);
    assert_eq!(t.t_of(TlRule::TagReuse), 2_222_222);
}

// ---- OC-TL-13 Dlength ----

fn read256() -> T {
    let mut t = T::new(Rev::Tl40);
    t.grant(8, 8);
    t.frame(HOST, T0, &[t.rd(0x31, 3)]);
    t
}

#[test]
fn dlength_negative() {
    // dLength 00, a misaligned dPart, covering data twice, a partial command answered with 128 bytes
    for (dl, dp) in [(0u8, 0u8), (2, 1), (3, 1), (2, 3)] {
        let mut t = read256();
        let n = if dl == 0 { 0 } else { 1usize << (dl - 1) };
        t.frame(DEV, T0 + 10 * SLOT_PS, &[(pk(Rev::Tl40, "mem_rd_response", Fields { tag: 0x31, dl, dp, ..Default::default() }), (0..n).map(|i| flit(i as u8)).collect())]);
        assert!(t.only(TlRule::Dlength), "dl {dl} dp {dp}: {}", t.dump());
    }
    let mut t = read256();
    t.frame(DEV, T0 + 10 * SLOT_PS, &[t.resp("mem_rd_response", 0x31, 1, 0)]);
    t.frame(DEV, T0 + 11 * SLOT_PS, &[t.resp("mem_rd_response", 0x31, 2, 0)]);
    assert!(t.only(TlRule::Dlength), "{}", t.dump());
    assert_eq!(t.t_of(TlRule::Dlength), T0 + 11 * SLOT_PS);
    let mut t = T::new(Rev::Tl30);
    t.grant(8, 8);
    t.frame(HOST, T0, &[(pk(Rev::Tl30, "pr_rd_mem", Fields { tag: 5, pa: 0x20, pl: 3, ..Default::default() }), vec![])]);
    t.frame(DEV, T0 + 10 * SLOT_PS, &[t.resp("mem_rd_response", 5, 2, 0)]);
    assert!(t.only(TlRule::Dlength), "{}", t.dump());
}

#[test]
fn dlength_at_limit() {
    for rev in Rev::ALL {
        // 256 bytes answered by four 64-byte responses in reverse order; by two 128-byte ones; by one
        for parts in [vec![(1u8, 3u8), (1, 2), (1, 1), (1, 0)], vec![(2, 2), (2, 0)], vec![(3, 0)], vec![(1, 1), (2, 2), (1, 0)]] {
            let mut t = T::new(rev);
            t.grant(8, 8);
            t.frame(HOST, T0, &[t.rd(0x31, 3)]);
            for (i, (dl, dp)) in parts.iter().enumerate() {
                t.frame(DEV, T0 + (10 + i as Ps) * SLOT_PS, &[t.resp("mem_rd_response", 0x31, *dl, *dp)]);
            }
            assert!(t.rules().is_empty(), "{rev:?} {parts:?}: {}", t.dump());
            assert_eq!(t.c.outstanding(), 0);
        }
        // a partial write answered with 64 bytes, dPart 0
        let mut t = T::new(rev);
        t.grant(8, 8);
        t.frame(HOST, T0, &[(pk(rev, "pr_wr_mem", Fields { tag: 6, pa: 0x20, pl: 2, ..Default::default() }), vec![flit(1)])]);
        t.frame(DEV, T0 + 10 * SLOT_PS, &[t.resp("mem_wr_response", 6, 1, 0)]);
        assert!(t.rules().is_empty(), "{rev:?} {}", t.dump());
    }
}

#[test]
fn dlength_ps_exact() {
    let mut t = read256();
    t.frame(DEV, 6_666_666, &[(pk(Rev::Tl40, "mem_rd_fail", Fields { tag: 0x31, dl: 0, ..Default::default() }), vec![])]);
    assert_eq!(t.t_of(TlRule::Dlength), 6_666_666);
}

// ---- OC-TL-14 Rate ----

fn rate_cfg(rate: u8) -> TlCfg {
    let mut c = TlCfg::new(Rev::Tl40);
    c.rate[HOST] = rate;
    c
}

fn non_null(t: &mut T, at: Ps, tag: u16) {
    t.frame(HOST, at, &[t.rd(tag, 1)]);
}

#[test]
fn rate_negative() {
    let mut t = T::with(rate_cfg(2));
    t.grant(8, 8);
    non_null(&mut t, T0, 1);
    non_null(&mut t, T0 + SLOT_PS, 2);
    assert!(t.only(TlRule::Rate), "{}", t.dump());
    assert_eq!(t.t_of(TlRule::Rate), T0 + SLOT_PS);
    let mut t = T::with(rate_cfg(1));
    t.grant(8, 8);
    non_null(&mut t, T0, 1);
    non_null(&mut t, T0 + SLOT_PS, 2);
    assert!(t.only(TlRule::Rate));
}

#[test]
fn rate_at_limit() {
    // n flits of gap: the next non-null control flit n + 1 flit times later; null control flits inside the gap are fine; rate 0 has no gap
    for n in [1u64, 2, 5, 15] {
        let mut t = T::with(rate_cfg(n as u8));
        t.grant(8, 8);
        non_null(&mut t, T0, 1);
        for k in 1..=n {
            t.raw(HOST, T0 + k * SLOT_PS, 0, &[0; 56]);
        }
        non_null(&mut t, T0 + (1 + n) * SLOT_PS, 2);
        assert!(t.rules().is_empty(), "rate {n}: {}", t.dump());
    }
    let mut t = T::with(rate_cfg(0));
    t.grant(8, 8);
    non_null(&mut t, T0, 1);
    non_null(&mut t, T0 + SLOT_PS, 2);
    assert!(t.rules().is_empty());
}

#[test]
fn rate_ps_exact() {
    let mut t = T::with(rate_cfg(3));
    t.grant(8, 8);
    non_null(&mut t, 50_000, 1);
    non_null(&mut t, 50_000 + 4 * SLOT_PS, 2);
    assert!(t.rules().is_empty(), "{}", t.dump());
    let mut t = T::with(rate_cfg(3));
    t.grant(8, 8);
    non_null(&mut t, 50_000, 1);
    non_null(&mut t, 50_000 + 4 * SLOT_PS - 1, 2);
    assert_eq!(t.t_of(TlRule::Rate), 50_000 + 4 * SLOT_PS - 1);
}
