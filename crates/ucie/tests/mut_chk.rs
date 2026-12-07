// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that kill the mutation survivors of `chk.rs` (round 8, lane uciesurvB) and the two recorded limits of the repair code (`phy.rs:798`, `phy.rs:1651`). Each test names the rule
//! and the clause it protects; the survivors it kills and the equivalence arguments for the rest are in `docs/ref/ucie/mutation-r8-chk.md`.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::link::Link;
use ucie::msg;
use ucie::phy::RDI_ACTIVE;
use ucie::pins::Geometry;
use ucie::sb::{self, PktRx};
use ucie::seq_table::{S_ACTIVE, S_MBINIT_REPAIRVAL};

// ---- the two recorded limits of the previous lane ------------------------------------------------------------------------------

fn both_active(g: Geometry) -> Link {
    let (ca, cb) = cfgs(g);
    let mut l = Link::new(ca, cb, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    l
}

/// 4.5.3.2 (standard package): {SBINIT Out of Reset} carries MsgInfo 0000h (the Result[3:0] field exists only for the Advanced Package); every {SBINIT Out of Reset} A puts on its
/// sideband pins is decoded with a packet receiver on the wire (`phy.rs:1651`, `sb_res.unwrap_or(0)`).
#[test]
fn standard_package_sbinit_out_of_reset_msginfo_is_zero_on_the_wire() {
    let mut l = both_active(Geometry::STD16);
    let m = msg::by_name("SBINIT out of Reset");
    let mut rx = PktRx::new();
    let (mut seen, mut bad) = (0, vec![]);
    for _ in 0..400_000u64 {
        l.step();
        if let Some((h, _)) = rx.tick(l.ta.sb_d, l.ta.sb_ck)
            && sb::is_msg(sb::opcode(h))
            && (sb::msgcode(h), sb::msgsub(h)) == (m.code, m.sub)
        {
            seen += 1;
            if sb::msginfo(h) != 0 {
                bad.push(sb::msginfo(h));
            }
        }
        if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            break;
        }
    }
    assert!(seen >= 1, "no {{SBINIT Out of Reset}} decoded from A's pins");
    assert!(bad.is_empty(), "MsgInfo of a standard package's {{SBINIT Out of Reset}}: {bad:?}");
}

/// 4.5.3.3.2 / UC-CR (REPAIRVAL): the Receiver repair of the Valid pin follows {MBINIT.REPAIRVAL apply repair req} only for MsgInfo[1:0] = 00b ("repair RVLD_L": the Receiver pin
/// stays the Valid pin, 0000b in RxVal). A foreign message source (B's sideband queue is fed by hand) sends the request with MsgInfo[1:0] = 1 / 2 / 3 (no repair) and 0 (with any higher bit too: repairs) (`phy.rs:798`).
#[test]
fn repairval_apply_repair_acts_on_msginfo_bits_1_0_only() {
    let m = msg::by_name("MBINIT.REPAIRVAL apply repair req");
    let rx_val_after = |info: Option<u16>| {
        let mut l = both_active(Geometry::ADV64);
        // the request is only handled in the state that owns it (MBINIT.REPAIRVAL): inject when module A enters it
        let mut n = 0u64;
        while l.a.st != S_MBINIT_REPAIRVAL && n < 3_000_000 {
            l.step();
            n += 1;
        }
        assert_eq!(l.a.st, S_MBINIT_REPAIRVAL);
        if let Some(info) = info {
            l.b.push_sideband(sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, m.code, m.sub, info, None), None);
        }
        let mut v = l.a.adv.rx_val;
        for _ in 0..2_000 {
            l.step();
            if l.a.st != S_MBINIT_REPAIRVAL {
                break;
            }
            v = l.a.adv.rx_val;
        }
        v
    };
    let base = rx_val_after(None);
    assert_eq!(rx_val_after(Some(0)), 0, "MsgInfo 0: the Receiver repair applies (the injected request is seen)");
    for info in [1u16, 2, 3] {
        assert_eq!(rx_val_after(Some(info)), base, "MsgInfo {info:#x}: MsgInfo[1:0] != 0 is not the repair of the Valid Receiver");
    }
    for info in [4u16, 8, 0x10, 0xfffc] {
        assert_eq!(rx_val_after(Some(info)), 0, "MsgInfo {info:#x}: bits above [1:0] are not part of the field");
    }
}

// ---- counters of a fresh checker --------------------------------------------------------------------------------------------------

/// A checker that has seen nothing reports nothing: every counter of the harness starts at 0 (`Checker::new`, `chk.rs:597`).
#[test]
fn a_fresh_checker_has_every_counter_at_zero() {
    let c = Checker::new(Geometry::STD16, MS);
    assert_eq!(
        [
            c.mg_hb, c.msgs, c.frames, c.id_windows, c.lfsr_windows, c.flits, c.f2_flits, c.pds_tokens, c.raw_words, c.pm_l1_in, c.recals, c.pm_ad_rsp, c.pm_ad_nak, c.pm_ad_exit,
            c.retrains, c.repairs, c.trainerrors, c.pm_l1_out, c.pm_l2_in, c.pm_l2_out, c.shp_exits, c.test_flits, c.degrades, c.mg_flits, c.mg_sb_msgs
        ],
        [0u64; 25]
    );
    assert_eq!(c.cxl_flits, [0; 3]);
    assert!(c.rule_ids().is_empty());
}

// ---- hardware-driven register bits as the checker predicts them (hw_bits, chk.rs 1602 .. 1615 and the read judgement 1686 .. 1704) -----------------------

use ucie::d2d;
use ucie::pins::{Dir, Level};
use ucie::sb::SbTx;
use ucie::seq_table::{S_PHYRETRAIN, S_RESET};

/// A checker driven with scripted sideband packets: register reads of one module are requested by its partner and completed with chosen data.
struct Rig {
    chk: Checker,
    tx: [SbTx; 2],
    st: [u8; 2],
    g: Geometry,
    t: u64,
    tweak: Option<Box<dyn Fn(u64, usize, &mut Dir)>>,
}

impl Rig {
    fn new(g: Geometry) -> Rig {
        Rig { chk: Checker::new(g, MS), tx: [SbTx::new(), SbTx::new()], st: [S_RESET; 2], g, t: 0, tweak: None }
    }

    fn ticks(&mut self, n: u64) {
        for _ in 0..n {
            let mut d = [Dir::reset(self.g), Dir::reset(self.g)];
            for (i, di) in d.iter_mut().enumerate() {
                let (dd, ck) = self.tx[i].tick();
                di.sb_d = dd;
                di.sb_ck = ck;
                di.trk = Level::Lo;
                if let Some(f) = &self.tweak {
                    f(self.t, i, di);
                }
            }
            self.t += 1;
            self.chk.tick(&d[0], &d[1], self.st[0], self.st[1]);
        }
    }

    fn state(&mut self, i: usize, s: u8) {
        self.st[i] = s;
        self.chk.assume_state(i, s);
    }

    /// A transition of module `i` seen on the pins (the checker sees the change, unlike `state`).
    fn go(&mut self, i: usize, s: u8) {
        self.st[i] = s;
        self.ticks(3);
    }

    /// Module `1 - i` writes `data` to `addr` of module `i` (completed with Success).
    fn write(&mut self, i: usize, cfg: bool, addr: u32, data: u32) {
        let op = if cfg { sb::OP_CFG_WR32 } else { sb::OP_MEM_WR32 };
        self.tx[1 - i].push(sb::reg_req_hdr(op, sb::SRC_ADAPTER, 2, 0xf, addr, Some(u64::from(data))), Some(u64::from(data)));
        self.ticks(3000);
        self.tx[i].push(sb::cpl_hdr(sb::OP_CPL, 2, 0xf, sb::ST_SC, None), None);
        self.ticks(1500);
    }

    /// Module `1 - i` reads `addr` of module `i`, which completes with `data`: the rule ids the checker reported for this read.
    fn read(&mut self, i: usize, cfg: bool, addr: u32, data: u32) -> Vec<&'static str> {
        let n0 = self.chk.v.len();
        let op = if cfg { sb::OP_CFG_RD32 } else { sb::OP_MEM_RD32 };
        self.tx[1 - i].push(sb::reg_req_hdr(op, sb::SRC_ADAPTER, 1, 0xf, addr, None), None);
        self.ticks(1500);
        self.tx[i].push(sb::cpl_hdr(sb::OP_CPL32, 1, 0xf, sb::ST_SC, Some(u64::from(data))), Some(u64::from(data)));
        self.ticks(3000);
        // (the pins of a scripted run are not a trained link's: only the register rules are of interest here)
        self.chk.v[n0..].iter().map(|v| v.rule.id()).filter(|id| id.starts_with("UC-RG") || *id == "UC-RL3").collect()
    }
}

/// What a flipped bit of a hardware-driven register must do: judged (reported as the hardware rule), ignored (clean), or neither (anything but the hardware rule).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bit {
    Judged,
    Ignored,
    Other,
}

/// (The checker reports a rule at most a few times, so every probe gets a fresh checker from `mk`.) Read `addr` (D2D/PHY block) of module 0 with `good` (clean) and with every bit of it flipped in turn; `kind(b)` says what bit `b` must do. `hw`: the rule id of a judged bit.
fn flip_all(mk: &dyn Fn() -> Rig, m: usize, addr: u32, hwv: u32, hw: &'static str, kind: impl Fn(u32) -> Bit, what: &str) {
    // the register's reset value outside the judged bits, `hwv` inside them
    let jm = (0..32u32).filter(|b| kind(*b) == Bit::Judged).fold(0u32, |a, b| a | 1 << b);
    let good = (ucie::regs::RegFile::new().read(1, addr) & !jm) | hwv;
    let r = mk().read(m, false, addr, good);
    assert!(r.is_empty(), "{what}: the expected value {good:08x} is reported: {r:?}");
    for b in 0..32u32 {
        let r = mk().read(m, false, addr, good ^ (1 << b));
        match kind(b) {
            Bit::Judged => assert_eq!(r, vec![hw], "{what}: bit {b} flipped must be {hw} alone"),
            Bit::Ignored => assert!(r.is_empty(), "{what}: bit {b} is not judged, got {r:?}"),
            Bit::Other => assert!(!r.contains(&hw), "{what}: bit {b} is not hardware-driven here, got {r:?}"),
        }
    }
}

fn bits(mask: u32) -> impl Fn(u32) -> bool {
    move |b| mask >> b & 1 != 0
}

/// Bit kinds from the judged and the ignored masks.
fn kind(judged: u32, ignored: u32) -> impl Fn(u32) -> Bit {
    move |b| {
        if bits(ignored)(b) {
            Bit::Ignored
        } else if bits(judged)(b) {
            Bit::Judged
        } else {
            Bit::Other
        }
    }
}

fn rig_in(g: Geometry, st: u8, fin: Option<u64>) -> Rig {
    let mut r = Rig::new(g);
    r.ticks(5);
    r.state(0, st);
    r.state(1, st);
    if let Some(f) = fin {
        r.chk.assume_fin(0, f);
        r.chk.assume_fin(1, f);
    }
    r
}

/// 9.5.3.8 Header Log 2: bit 13 (Parameter Exchange Successful) and the Flit Format (17:14) are judged while the module is ACTIVE with a Finalized Configuration; the Adapter Timeout
/// encoding (3:0) never; with no Finalized Configuration or outside ACTIVE nothing of the dword is judged.
#[test]
fn header_log_2_is_judged_in_active_with_a_format_and_nowhere_else() {
    let judged = 1 << 13 | 0xf << 14;
    for (fin, fmt) in [(d2d::ADV_RAW, 1u32), (d2d::ADV_68B, 2)] {
        flip_all(&|| rig_in(Geometry::STD16, S_ACTIVE, Some(fin)), 0, 0x2c, 1 << 13 | fmt << 14, "UC-RG5", kind(judged, 0xf), &format!("ACTIVE, format {fmt}"));
        flip_all(&|| rig_in(Geometry::STD16, S_PHYRETRAIN, Some(fin)), 0, 0x2c, 0, "UC-RG5", kind(0, judged | 0xf), &format!("PHYRETRAIN, format {fmt}"));
    }
    flip_all(&|| rig_in(Geometry::STD16, S_ACTIVE, None), 0, 0x2c, 0, "UC-RG5", kind(0, judged | 0xf), "ACTIVE, no Finalized Configuration");
}

const RL3: &str = "UC-RL3";

/// 9.5.3.5 / 9.5.3.9 / 9.5.3.10: while ACTIVE the Parity Log (all 64 bits), bit 4 of the Correctable Error Status and bit 9 of the Error and Link Testing Control are judged (UC-RL3) and
/// the two lowest bits of the Correctable Error Status are not (CRC Error Detected / Adapter LSM to Retrain: bit errors the checker does not see); outside ACTIVE none of the
/// hardware-driven bits is judged (bit 4 of 0x1c, 0x13 with the two event bits, all of the logs, bit 9 of 0x30).
#[test]
fn runtime_link_testing_registers_are_judged_in_active_and_ignored_outside() {
    let act = || rig_in(Geometry::STD16, S_ACTIVE, None);
    let off = || rig_in(Geometry::STD16, S_PHYRETRAIN, None);
    flip_all(&act, 0, 0x1c, 0, RL3, kind(1 << 4, 0x3), "Correctable Error Status, ACTIVE");
    flip_all(&off, 0, 0x1c, 0, RL3, kind(0, 0x13), "Correctable Error Status, PHYRETRAIN");
    flip_all(&act, 0, 0x30, 0, RL3, kind(1 << 9, 0), "Error and Link Testing Control, ACTIVE");
    flip_all(&off, 0, 0x30, 0, RL3, kind(0, 1 << 9), "Error and Link Testing Control, PHYRETRAIN");
    for (addr, name) in [(0x34, "Parity Log 0"), (0x38, "Parity Log 1")] {
        flip_all(&act, 0, addr, 0, RL3, kind(u32::MAX, 0), &format!("{name}, ACTIVE"));
        flip_all(&off, 0, addr, 0, RL3, kind(0, u32::MAX), &format!("{name}, PHYRETRAIN"));
    }
}

/// An x64 pair in ACTIVE: module 0 transmits with Runtime Link Testing and one parity byte `bad` (0 .. 63) of its insert is wrong, which module 1's Receiver logs (3.9: "bit X modulo the
/// number of Lanes of the Parity Log", 4.5 Correctable Error Status bit 4).
fn rig_logged(bad: usize) -> Rig {
    let mut r = rig_in(Geometry::ADV64, S_ACTIVE, None);
    r.chk.assume_rlt(0, 1);
    r.chk.declare_parity_error_at_tx(0);
    let mut tx = ucie::rlt::Tx::new(1);
    let chunk = |k: u64| (0..64u64).map(|b| ((k * 64 + b).wrapping_mul(2654435761) >> 7) as u8 | 4).collect::<Vec<u8>>();
    for k in 0..ucie::rlt::DATA_PER_N / 64 {
        let c = chunk(k);
        tx.data(&c);
        r.chk.feed_rlt_chunk(0, &c);
    }
    let mut k = 0;
    while let Some(mut p) = tx.parity(64) {
        if k == 0 {
            p[bad] ^= 1;
        }
        k += 1;
        r.chk.feed_rlt_chunk(0, &p);
        if !tx.due() {
            break;
        }
    }
    r
}

/// The wrong parity byte `bad` sets bit `bad` of module 1's log (low word for 0 .. 31, high word for 32 .. 63) and bit 4 of its Correctable Error Status; module 0 logs nothing.
#[test]
fn a_wrong_parity_byte_is_in_the_partners_parity_log_at_its_bit() {
    for bad in [0usize, 5, 31, 32, 40, 63] {
        let (lo, hi) = if bad < 32 { (1u32 << bad, 0) } else { (0, 1u32 << (bad - 32)) };
        let mut r = rig_logged(bad);
        assert!(!r.chk.rule_ids().contains(&"UC-RL1"), "byte {bad}: {:?}", r.chk.rule_ids());
        assert_eq!(r.read(1, false, 0x34, lo), Vec::<&str>::new(), "byte {bad}: Parity Log 0");
        assert_eq!(r.read(1, false, 0x38, hi), Vec::<&str>::new(), "byte {bad}: Parity Log 1");
        assert_eq!(r.read(1, false, 0x1c, 1 << 4), Vec::<&str>::new(), "byte {bad}: Correctable Error Status bit 4");
        // the other word, and an unlogged log, are wrong
        assert_eq!(rig_logged(bad).read(1, false, 0x34, hi), if lo == hi { vec![] } else { vec![RL3] }, "byte {bad}: Parity Log 0 with the high word's value");
        assert_eq!(rig_logged(bad).read(1, false, 0x38, lo), if lo == hi { vec![] } else { vec![RL3] }, "byte {bad}: Parity Log 1 with the low word's value");
        assert_eq!(rig_logged(bad).read(1, false, 0x1c, 0), vec![RL3], "byte {bad}: bit 4 unset");
        // module 0 logged nothing
        assert_eq!(rig_logged(bad).read(0, false, 0x1c, 1 << 4), vec![RL3], "byte {bad}: the transmitter has no log");
        assert_eq!(rig_logged(bad).read(0, false, 0x34, 1 << (bad % 32)), vec![RL3], "byte {bad}: the transmitter has no log");
    }
}

/// 3.9: a Transmitter whose {ParityFeature.Req} was answered with {ParityFeature.Nak} reads bit 9 of the Error and Link Testing Control as 1 (and only that Transmitter).
#[test]
fn a_nak_to_the_parity_feature_request_sets_bit_9_of_the_requester_only() {
    let mk = || {
        let mut r = rig_in(Geometry::STD16, S_PHYRETRAIN, None);
        r.chk.inject(1, "ParityFeature.Req", 0, 0);
        r.chk.inject(0, "ParityFeature.Nak", 0, 0);
        r.state(0, S_ACTIVE);
        r.state(1, S_ACTIVE);
        r
    };
    let b = ucie::regs::RegFile::new().read(1, 0x30) & !(1 << 9);
    assert_eq!(mk().read(1, false, 0x30, b | 1 << 9), Vec::<&str>::new());
    assert_eq!(mk().read(1, false, 0x30, b), vec![RL3]);
    assert_eq!(mk().read(0, false, 0x30, b), Vec::<&str>::new());
    assert_eq!(mk().read(0, false, 0x30, b | 1 << 9), vec![RL3]);
    // an Ack is no Nak
    let mut r = rig_in(Geometry::STD16, S_PHYRETRAIN, None);
    r.chk.inject(1, "ParityFeature.Req", 0, 0);
    r.chk.inject(0, "ParityFeature.Ack", 0, 0);
    r.state(0, S_ACTIVE);
    r.state(1, S_ACTIVE);
    assert_eq!(r.read(1, false, 0x30, b), Vec::<&str>::new());
}

/// 9.5.3: a register bit of write-1-to-clear kind that the software wrote 1 to and that reads 1 is a write of 1 that SET it (UC-RG3), not a log mismatch (UC-RL3); a bit that was not
/// written is the log's (the write is remembered per register: 0x1c and 0x30 only, and only when the completion was Success).
#[test]
fn a_set_after_a_write_of_one_is_rg3_and_without_the_write_it_is_rl3() {
    let act = || rig_in(Geometry::STD16, S_ACTIVE, None);
    for (addr, bit, other) in [(0x1cu32, 4u32, 0u32), (0x30, 9, 0)] {
        let b = ucie::regs::RegFile::new().read(1, addr) & !(1 << bit);
        let mut r = act();
        r.write(0, false, addr, 1 << bit);
        // the hardware expects the bit clear (no event): it reads 1 after the write of 1
        let v = r.read(0, false, addr, b | 1 << bit);
        assert!(v.contains(&"UC-RG3") && !v.contains(&RL3), "{addr:#x}: set after a write of 1: {v:?}");
        let mut r = act();
        let v = r.read(0, false, addr, b | 1 << bit);
        assert!(v.contains(&RL3) && !v.contains(&"UC-RG3"), "{addr:#x}: set without a write: {v:?}");
        // a write of 1 to another bit does not explain it
        let mut r = act();
        r.write(0, false, addr, 1 << (bit + 1 + other));
        let v = r.read(0, false, addr, b | 1 << bit);
        assert!(v.contains(&RL3) && !v.contains(&"UC-RG3"), "{addr:#x}: the write was to another bit: {v:?}");
        // the other module never wrote
        let mut r = act();
        r.write(0, false, addr, 1 << bit);
        let v = r.read(1, false, addr, b | 1 << bit);
        assert!(v.contains(&RL3) && !v.contains(&"UC-RG3"), "{addr:#x}: the partner module's register: {v:?}");
    }
    // another register that is written is not tracked
    let mut r = act();
    r.write(0, false, 0x34, u32::MAX);
    assert_eq!(r.read(0, false, 0x34, 1), vec![RL3]);
}

/// 9.5.3.2 Internal Error: a LinkError of the RDI (ACTIVE -> TRAINERROR) sets bit 2 of the Uncorrectable Error Status of the D2D/PHY block; a read that returns 0 there is UC-RG5.
/// Only that dword: the same bit of another dword of the Link DVSEC that software wrote with 1s is no hardware bit.
#[test]
fn internal_error_is_judged_at_its_register_only() {
    let mut r = rig_in(Geometry::STD16, S_ACTIVE, None);
    r.go(0, S_RESET);
    r.go(0, S_ACTIVE);
    r.go(0, ucie::seq_table::S_TRAINERROR);
    assert_eq!(r.read(0, false, 0x10, 1 << 2), Vec::<&str>::new(), "Internal Error set after the LinkError");
    assert_eq!(r.read(0, false, 0x10, 0), vec!["UC-RG5"], "Internal Error missing");
    // Adapter Timeout (bit 0) is the hardware's: not judged
    assert_eq!(r.read(0, false, 0x10, 1 << 2 | 1), Vec::<&str>::new());
    // the Link DVSEC dword 0x10 (configuration space) after software wrote 1s: its bit 2 is no Internal Error
    let mut r = rig_in(Geometry::STD16, S_ACTIVE, None);
    r.write(0, true, 0x10, u32::MAX);
    assert!(!r.read(0, true, 0x10, 0).contains(&"UC-RG5"));
    // and the same offset in the Test/Compliance block
    let mut r = rig_in(Geometry::STD16, S_ACTIVE, None);
    r.write(0, false, 0x10_0010, u32::MAX);
    assert!(!r.read(0, false, 0x10_0010, 0).contains(&"UC-RG5"));
}

// ---- Runtime Link Testing at the pins (rlt_filter) ----------------------------------------------------------------------------------

/// 3.9 / UC-RL1: where the parity insert is due, a chunk with any byte above 1 (bits 7:1 set: a byte of exactly 2 included) cannot be parity, it is data: late insert, reported once, the
/// chunk goes on as data (`chk.rs:546`).
#[test]
fn a_chunk_with_a_byte_of_two_where_the_insert_is_due_is_late_data() {
    for odd in [2u8, 3, 0x80] {
        let mut c = Checker::new(Geometry::STD16, MS);
        c.assume_rlt(0, 1);
        let mut model = ucie::rlt::Tx::new(1);
        for k in 0..ucie::rlt::DATA_PER_N / 16 {
            let d: Vec<u8> = (0..16u64).map(|b| ((k * 16 + b).wrapping_mul(2654435761) >> 7) as u8 | 4).collect();
            model.data(&d);
            c.feed_rlt_chunk(0, &d);
        }
        let mut chunk = vec![0u8; 16];
        chunk[7] = odd;
        assert_eq!(c.feed_rlt_chunk(0, &chunk), chunk, "byte {odd:#x}: the chunk stays data");
        assert_eq!(c.rule_ids(), vec!["UC-RL1"], "byte {odd:#x}");
    }
}

/// UC-RL1 / 3.9: the Runtime Link Testing Transmitter of a module is off again once it leaves ACTIVE (its counts start at 0 at every Active entry): the chunks of a module in PHYRETRAIN
/// pass the filter untouched even where an insert would have been due (`chk.rs:727`).
#[test]
fn leaving_active_ends_the_parity_insert_filter() {
    let mut r = rig_in(Geometry::STD16, S_ACTIVE, None);
    r.chk.assume_rlt(0, 1);
    for k in 0..ucie::rlt::DATA_PER_N / 16 {
        let d: Vec<u8> = (0..16u64).map(|b| ((k * 16 + b).wrapping_mul(2654435761) >> 7) as u8 | 4).collect();
        r.chk.feed_rlt_chunk(0, &d);
    }
    r.go(0, S_PHYRETRAIN);
    let ins = vec![0u8, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1];
    assert_eq!(r.chk.feed_rlt_chunk(0, &ins), ins, "no filter outside ACTIVE");
    assert!(!r.chk.rule_ids().contains(&"UC-RL1"));
    // control: in ACTIVE the same chunk is taken out as parity (wrong here: it is a UC-RL1)
    let mut r = rig_in(Geometry::STD16, S_ACTIVE, None);
    r.chk.assume_rlt(0, 1);
    for k in 0..ucie::rlt::DATA_PER_N / 16 {
        let d: Vec<u8> = (0..16u64).map(|b| ((k * 16 + b).wrapping_mul(2654435761) >> 7) as u8 | 4).collect();
        r.chk.feed_rlt_chunk(0, &d);
    }
    assert!(r.chk.feed_rlt_chunk(0, &ins).is_empty());
}

// ---- Clock, Track, Valid and Sideband Repair register (9.5.3.39) read over the sideband of a trained Advanced Package link -------------------------

use ucie::d2d::{Adapter, RegOp};
use ucie::pindef::{PinDefects, PinId};
use ucie::sbrepair;

/// 9.5.3.39 bits 23:16 (4.5.3.2 steps 6 .. 9): after the sideband repair the register of each module reads the Results the checker followed (its Transmitter field is the partner's
/// Result, its Receiver field its own); the read goes over the sideband of a trained x64 link and the checker judges it (`chk.rs` `sb_reg`, `hw_bits` of 0x1134).
#[test]
fn the_sideband_repair_register_reads_what_the_checker_followed() {
    let st = |p: &[(PinId, Level)]| PinDefects { stuck: p.to_vec(), short: vec![] };
    for (ab, ba) in [
        (PinDefects::default(), PinDefects::default()),
        (st(&[(PinId::Sbd, Level::Lo)]), PinDefects::default()),
        (PinDefects::default(), st(&[(PinId::Sbckrd, Level::Hi)])),
        (st(&[(PinId::Sbd, Level::Lo)]), st(&[(PinId::Sbck, Level::Hi)])),
    ] {
        let (mut a, mut b) = (Adapter::new(40), Adapter::new(40));
        for ad in [&mut a, &mut b] {
            ad.reg_access(RegOp { write: false, cfg: false, addr: 0x1134, data: 0 });
        }
        let (ca, cb) = cfgs(Geometry::ADV64);
        let mut l = Link::new(ca, cb, false);
        l.a_to_b.pins = ab.clone();
        l.b_to_a.pins = ba.clone();
        l.ada = Some(a);
        l.adb = Some(b);
        l.a.rdi_req = RDI_ACTIVE;
        l.b.rdi_req = RDI_ACTIVE;
        let mut chk = Checker::new(l.g, MS);
        chk.declare_pin_defects(0, ab.clone());
        chk.declare_pin_defects(1, ba.clone());
        for _ in 0..3_000_000u64 {
            l.step();
            chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
            if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE && l.ada.as_ref().is_some_and(|a| a.done() && a.reg_done()) && l.adb.as_ref().is_some_and(|a| a.done() && a.reg_done()) {
                break;
            }
        }
        assert!(chk.rule_ids().is_empty(), "{ab:?} / {ba:?}: {:?}", chk.rule_ids());
        // A's Result is what A's Receivers saw of B -> A (`ba`), B's what B's saw of A -> B (`ab`); a module's register has its Transmitter field = the partner's Result, its Receiver field = its own.
        // The reads of A come from B's register file and the reads of B from A's.
        let (res_a, res_b) = (sbrepair::expected_result(&ba), sbrepair::expected_result(&ab));
        for (me, ad, want) in [("A reads B", l.ada.as_ref().unwrap(), sbrepair::reg_bits(res_a, res_b)), ("B reads A", l.adb.as_ref().unwrap(), sbrepair::reg_bits(res_b, res_a))] {
            let v = ad.reg_results.last().and_then(|r| r.2).expect("a read result");
            assert_eq!(v >> 16 & 0xff, want >> 16 & 0xff, "{me}: bits 23:16 of {v:08x}, defects {ab:?} / {ba:?}");
        }
    }
}

// ---- UC-PM1 at the Adapter LSM request (chk.rs 1065 .. 1068) ----------------------------------------------------------------------------------

use ucie::d2d::{AN_ACK, AN_EXPLICIT, Hdr};
use ucie::flit256::{self, Class};

fn pm_chk() -> Checker {
    let mut c = Checker::new(Geometry::STD16, MS);
    let adv = d2d::ADV_STREAM | d2d::ADV_RETRY | d2d::ADV_STACK0 | d2d::ADV_MULTI | d2d::ADV_STACK1 | d2d::FIN_STD_END;
    for i in 0..2 {
        c.inject(i, "AdvCap.Adapter", 0, adv);
        c.assume_state(i, S_ACTIVE);
    }
    let e = |seq: u8| d2d::build(&[], Hdr { pid: d2d::PID_NOP, stack: false, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an: AN_EXPLICIT, seq });
    let ack = d2d::build(&[], Hdr { pid: d2d::PID_NOP, stack: false, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an: AN_ACK, seq: 255 });
    for _ in 0..9 {
        for m in [1, 0] {
            c.feed_flit(m, &e(255));
            c.feed_flit(m, &ack);
        }
    }
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
    c
}

fn payload_flit(seq: u8) -> [u8; d2d::FLIT] {
    let l = flit256::layout(3, Class::Stream).unwrap();
    let p: Vec<u8> = (0..l.payload_len()).map(|j| d2d::stub_byte(d2d::stub_base(0, seq), j)).collect();
    let mut f = l.put_payload(&p);
    l.set_header(&mut f, d2d::PID_STREAM << 6 | (seq >> 4), (seq & 0xf) | AN_EXPLICIT << 4);
    l.seal(&mut f);
    f
}

fn ack_flit(seq: u8) -> [u8; d2d::FLIT] {
    d2d::build(&[], Hdr { pid: d2d::PID_NOP, stack: false, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an: AN_ACK, seq })
}

/// 10.1.7 (UC-PM1): {LinkMgmt.Adapter0.Req.L1} is sent from ACTIVE with every flit of both modules acknowledged. Quiet link: clean; module 0's own flit not acknowledged, or the
/// partner's, or module 0 not in ACTIVE: reported; once the partner acknowledges the flit: clean again.
#[test]
fn an_adapter_pm_request_needs_active_and_every_flit_of_both_modules_acknowledged() {
    let req = |c: &mut Checker| {
        c.assume_pm_adapter(0, ucie::phy::RDI_L1);
        c.inject(0, "LinkMgmt.Adapter0.Req.L1", 0, 0);
        c.rule_ids()
    };
    assert!(req(&mut pm_chk()).is_empty(), "quiet link");
    // module 0 sent a flit nobody acknowledged
    let mut c = pm_chk();
    c.feed_flit(0, &payload_flit(1));
    assert_eq!(req(&mut c), vec!["UC-PM1"], "own flit unacknowledged");
    // acknowledged by the partner: quiet again
    let mut c = pm_chk();
    c.feed_flit(0, &payload_flit(1));
    c.feed_flit(1, &ack_flit(1));
    assert!(req(&mut c).is_empty(), "own flit acknowledged: {:?}", c.rule_ids());
    // the partner's flit unacknowledged (module 0 is quiet itself)
    let mut c = pm_chk();
    c.feed_flit(1, &payload_flit(1));
    assert_eq!(req(&mut c), vec!["UC-PM1"], "partner's flit unacknowledged");
    // not ACTIVE
    let mut c = pm_chk();
    c.assume_state(0, S_PHYRETRAIN);
    assert_eq!(req(&mut c), vec!["UC-PM1"], "requester not in ACTIVE");
}

// ---- {SBINIT Out of Reset} MsgInfo and {ParityFeature.Req} at the message level ---------------------------------------------------------------------

/// 4.5.3.2 step 6 / UC-SR2: Result[3:0] is MsgInfo[3:0] of {SBINIT Out of Reset}; the other MsgInfo bits are not part of it (`chk.rs:1130`, mask 0xf). Module 1's channel has the Valid
/// defect `Sbd` stuck low, so module 0's Receivers saw 1100b (see `sbrepair::expected_result`); a clean channel gives 1111b.
#[test]
fn the_sbinit_result_is_msginfo_bits_3_0_and_only_those() {
    use ucie::pindef::{PinDefects, PinId};
    let stuck = PinDefects { stuck: vec![(PinId::Sbd, Level::Lo)], short: vec![] };
    for (def, want) in [(PinDefects::default(), 0xfu16), (stuck, u16::from(ucie::sbrepair::expected_result(&PinDefects { stuck: vec![(PinId::Sbd, Level::Lo)], short: vec![] })))] {
        // (every bit of the nibble: a flip of any is UC-SR2; a bit above is nothing)
        let fresh = |info: u16| {
            let mut c = Checker::new(Geometry::ADV64, MS);
            c.declare_pin_defects(1, def.clone());
            c.assume_state(0, ucie::seq_table::S_SBINIT);
            c.inject(0, "SBINIT out of Reset", info, 0);
            c.rule_ids().into_iter().filter(|r| *r == "UC-SR2").collect::<Vec<_>>()
        };
        assert!(fresh(want).is_empty(), "Result {want:04b}");
        for hi in [0x10u16, 0x20, 0x100, 0xfff0] {
            assert!(fresh(want | hi).is_empty(), "Result {want:04b} with MsgInfo {:#x}", want | hi);
        }
        for b in 0..4 {
            assert_eq!(fresh(want ^ (1 << b)), vec!["UC-SR2"], "Result {want:04b} with bit {b} flipped");
        }
    }
}

/// 3.9 / UC-RL2: {ParityFeature.Req} while the module's RDI is Active is reported; in Retrain it is not (`chk.rs:1004`).
#[test]
fn parity_feature_req_in_active_is_rl2_and_in_retrain_is_not() {
    let mut c = Checker::new(Geometry::STD16, MS);
    c.assume_state(0, S_ACTIVE);
    c.inject(0, "ParityFeature.Req", 0, 0);
    assert_eq!(c.rule_ids(), vec!["UC-RL2"]);
    let mut c = Checker::new(Geometry::STD16, MS);
    c.assume_state(0, S_PHYRETRAIN);
    c.inject(0, "ParityFeature.Req", 0, 0);
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
}
