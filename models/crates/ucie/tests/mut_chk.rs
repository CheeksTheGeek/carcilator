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

/// A scripted change of the pins of module `.1` at tick `.0`.
type PinTweak = Box<dyn Fn(u64, usize, &mut Dir)>;

/// A checker driven with scripted sideband packets: register reads of one module are requested by its partner and completed with chosen data.
struct Rig {
    chk: Checker,
    tx: [SbTx; 2],
    st: [u8; 2],
    g: Geometry,
    t: u64,
    tweak: Option<PinTweak>,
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
    // nor is the same offset of another block, or another register of the block, as the one that explains the bit
    for (addr, other_addr, bit) in [(0x1cu32, 0x10_001cu32, 4u32), (0x1c, 0x10, 4), (0x30, 0x10_0030, 9), (0x30, 0x1c, 9)] {
        let b = ucie::regs::RegFile::new().read(1, addr) & !(1 << bit);
        let mut r = act();
        r.write(0, false, other_addr, 1 << bit);
        let v = r.read(0, false, addr, b | 1 << bit);
        assert!(v.contains(&RL3) && !v.contains(&"UC-RG3"), "{addr:#x} after a write of {other_addr:#x}: {v:?}");
    }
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

// ---- UC-LN5: the announced data lane repair names the failed Receiver lanes (chk.rs 1982 .. 2043) --------------------------------------------------

use ucie::seq_table::S_MBINIT_REPAIRMB;

/// Module 0 asks for the results of the data test in MBINIT.REPAIRMB, module 1 reports the lanes `failed` of module 0's Transmitter as failed (a result bit is 1 for a lane that
/// passed), module 0 announces {Apply repair req} with TRD_P bytes `apply`; the rule ids of that announcement.
fn lane_apply(g: Geometry, failed: &[usize], apply: u64, results_in: u8) -> Vec<&'static str> {
    let mut c = Checker::new(g, MS);
    c.assume_state(0, results_in);
    c.assume_state(1, results_in);
    c.inject(0, "Tx Init D to C results req", 0, 0);
    let lanes = if g.n >= 64 { u64::MAX } else { (1u64 << g.n) - 1 };
    let pass = failed.iter().fold(lanes, |a, q| a & !(1 << q));
    c.inject(1, "Tx Init D to C results resp", 0, pass);
    c.assume_state(0, S_MBINIT_REPAIRMB);
    c.assume_state(1, S_MBINIT_REPAIRMB);
    c.inject(0, "MBINIT.REPAIRMB Apply repair req", 0, apply);
    c.rule_ids().into_iter().filter(|r| *r == "UC-LN5").collect()
}

/// TRD_P bytes: the lower failed lane of group 0 (byte 0), the upper (byte 1), then group 1 (bytes 2, 3); 0xff = none.
fn trd(b: [u8; 4]) -> u64 {
    b.iter().enumerate().fold(0, |a, (k, x)| a | u64::from(*x) << (8 * k))
}

#[test]
fn the_announced_repair_names_exactly_the_failed_lanes_of_each_group_of_32() {
    let g = Geometry::ADV64;
    let mr = S_MBINIT_REPAIRMB;
    // one failed lane, two in a group, one in each group, two in the upper group (lane 63 included: the 64-bit result word)
    for (failed, good) in [
        (vec![5usize], trd([5, 0xff, 0xff, 0xff])),
        (vec![5, 20], trd([5, 20, 0xff, 0xff])),
        (vec![5, 40], trd([5, 0xff, 40, 0xff])),
        (vec![40, 63], trd([0xff, 0xff, 40, 63])),
        (vec![0, 31], trd([0, 31, 0xff, 0xff])),
        (vec![32, 63], trd([0xff, 0xff, 32, 63])),
    ] {
        assert!(lane_apply(g, &failed, good, mr).is_empty(), "{failed:?}: the right announcement");
        assert_eq!(lane_apply(g, &failed, trd([0xff; 4]), mr), vec!["UC-LN5"], "{failed:?}: no announcement");
        assert_eq!(lane_apply(g, &failed, good ^ 1 << 24 | 1 << 8, mr).len(), 1, "{failed:?}: a wrong lane");
    }
    // more than two failed lanes in a group of 32 is not repairable: the announcement is not judged (no repair can be named), however many groups there are
    assert!(lane_apply(g, &[33, 40, 50], trd([0xff; 4]), mr).is_empty(), "three failed lanes of the upper group");
    assert!(lane_apply(g, &[0, 1, 2], trd([0xff; 4]), mr).is_empty(), "three failed lanes of the lower group");
    assert!(lane_apply(g, &[62, 63, 45], trd([0xff; 4]), mr).is_empty(), "three failed lanes at the top of the upper group");
    // two in each group are repairable: a wrong announcement is reported; two + one split over the groups at the 32 boundary is too
    assert_eq!(lane_apply(g, &[0, 1, 32], trd([0xff; 4]), mr), vec!["UC-LN5"]);
    assert_eq!(lane_apply(g, &[30, 31, 32, 33], trd([0xff; 4]), mr), vec!["UC-LN5"]);
    // the x32 module: its result word has 32 lanes, bit 31 is the last
    let g = Geometry::ADV32;
    assert!(lane_apply(g, &[31, 3], trd([3, 31, 0xff, 0xff]), mr).is_empty());
    assert_eq!(lane_apply(g, &[31], trd([0xff; 4]), mr), vec!["UC-LN5"]);
    assert!(lane_apply(g, &[1, 2, 3], trd([0xff; 4]), mr).is_empty(), "three failed lanes of the only group");
    assert_eq!(lane_apply(g, &[1, 2], trd([0xff; 4]), mr), vec!["UC-LN5"], "two are repairable");
    // the results of the data test of another state do not count as those of MBINIT.REPAIRMB: with none, an announcement is not judged
    assert!(lane_apply(Geometry::ADV64, &[5], trd([0xff; 4]), 0x30).is_empty(), "results taken in another state");
}

// ---- the sideband pins of the checker: unknown levels and the tick where the functional sideband takes hold (chk.rs 1155 .. 1175) --------------------

/// UC-PN1: an X or Z level on any one sideband pin (the main pair in both packages, the redundant pair in an Advanced Package) is reported, whichever pin it is (`chk.rs:1156`).
#[test]
fn an_unknown_level_on_any_one_sideband_pin_is_pn1() {
    for (g, pins) in [(Geometry::STD16, 2usize), (Geometry::ADV64, 4)] {
        for pin in 0..pins {
            for lv in [Level::X, Level::Z] {
                let mut r = Rig::new(g);
                r.tweak = Some(Box::new(move |t, i, d| {
                    if g.adv() {
                        d.sb_drd = d.sb_d;
                        d.sb_ckrd = d.sb_ck;
                    }
                    if t > 50 && i == 0 {
                        match pin {
                            0 => d.sb_d = lv,
                            1 => d.sb_ck = lv,
                            2 => d.sb_drd = lv,
                            _ => d.sb_ckrd = lv,
                        }
                    }
                }));
                r.ticks(100);
                assert!(r.chk.v.iter().any(|v| v.rule.id() == "UC-PN2" && v.to_string().contains("sideband pin ")), "{g:?}: pin {pin} {lv:?}: {:?}", r.chk.rule_ids());
            }
        }
    }
    // control: no unknown level, no report of that rule
    let mut r = Rig::new(Geometry::ADV64);
    r.tweak = Some(Box::new(|_, _, d| {
        d.sb_drd = d.sb_d;
        d.sb_ckrd = d.sb_ck;
    }));
    r.ticks(100);
    assert!(!r.chk.v.iter().any(|v| v.rule.id() == "UC-PN2" && v.to_string().contains("sideband pin ")));
}

/// Two x64 modules exchange {SBINIT Out of Reset} (module 0 first, module 1 later), module 0 seeing the Result of channel defects `d1`'s combination and module 1 `d0`'s. From tick `from`
/// the pin `pin` (0 sb_d, 1 sb_ck, 2 sb_drd, 3 sb_ckrd) of module `m` is driven high on top of the mirror of the main pair that a module drives before the functional sideband applies.
fn sb_pin_high(m: usize, pin: usize, from: u64, d0: &ucie::pindef::PinDefects, d1: &ucie::pindef::PinDefects) -> Vec<&'static str> {
    let mut r = Rig::new(Geometry::ADV64);
    r.chk.declare_pin_defects(0, d0.clone());
    r.chk.declare_pin_defects(1, d1.clone());
    let code = msg::by_name("SBINIT out of Reset");
    r.tweak = Some(Box::new(move |t, i, d| {
        d.sb_drd = d.sb_d;
        d.sb_ckrd = d.sb_ck;
        if i == m && t >= from {
            match pin {
                0 => d.sb_d = Level::Hi,
                1 => d.sb_ck = Level::Hi,
                2 => d.sb_drd = Level::Hi,
                _ => d.sb_ckrd = Level::Hi,
            }
        }
    }));
    r.ticks(5);
    r.state(0, ucie::seq_table::S_SBINIT);
    r.state(1, ucie::seq_table::S_SBINIT);
    let res0 = ucie::sbrepair::expected_result(d1);
    let res1 = ucie::sbrepair::expected_result(d0);
    r.tx[0].push(sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, code.code, code.sub, u16::from(res0), None), None);
    r.ticks(1500);
    r.tx[1].push(sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, code.code, code.sub, u16::from(res1), None), None);
    r.ticks(3000);
    r.chk.rule_ids()
}

/// 4.5.3.2 steps 7 .. 9, UC-SR1 / UC-SR3 (defined here, spec-review round 8): until the functional sideband is applied the redundant pair mirrors the main pair (a pin that differs is
/// UC-SR1); from the apply on the pins that carry no message are low (a pin that is not is UC-SR3). The apply is at the first tick, 2 ticks or more after the later {SBINIT Out of
/// Reset} was decoded, at which the sideband clock has been low for 2 UI (20 ticks); the first tick from which an unused pin is judged as SR3 instead of SR1 is found by bisection and
/// is the same for the data and the clock pin, for every combination, and exactly the 2 UI after the last clock pulse of the later message.
#[test]
fn the_functional_sideband_takes_hold_two_ui_after_the_later_out_of_reset_message() {
    use ucie::pindef::{PinDefects, PinId};
    let st = |p: &[(PinId, Level)]| PinDefects { stuck: p.to_vec(), short: vec![] };
    let cases = [
        (PinDefects::default(), PinDefects::default()),
        (st(&[(PinId::Sbd, Level::Lo)]), PinDefects::default()),
        (PinDefects::default(), st(&[(PinId::Sbck, Level::Hi)])),
        (st(&[(PinId::Sbd, Level::Lo), (PinId::Sbckrd, Level::Hi)]), PinDefects::default()),
        (st(&[(PinId::Sbdrd, Level::Lo), (PinId::Sbck, Level::Lo)]), st(&[(PinId::Sbd, Level::Hi), (PinId::Sbckrd, Level::Lo)])),
    ];
    for (d0, d1) in &cases {
        for m in 0..2 {
            // which of the four pins carry no message after the apply (they are judged SR3 once it has taken hold)
            let mut applied_at = vec![];
            for pin in 0..4 {
                // SR1: the pin differs from the mirror before the apply; SR3: it is not low after it. Driven high from `from` on it is SR1 + SR3 when `from` is before the apply tick
                // and SR3 alone from the apply tick on
                let ids = |from: u64| sb_pin_high(m, pin, from, d0, d1);
                let sr3_alone = |from: u64| {
                    let v = ids(from);
                    v.contains(&"UC-SR3") && !v.contains(&"UC-SR1")
                };
                if !ids(4400).contains(&"UC-SR3") {
                    continue;
                }
                let (mut lo, mut hi) = (1000u64, 4400u64);
                assert!(!sr3_alone(lo), "an unused pin driven from tick {lo} on is SR1 and SR3");
                // both are reported in one pass: SR1 for the ticks before the apply, SR3 for those after it
                let both = ids(lo);
                // (a main pin that is itself the unused one is held high by the test, which garbles the words and keeps the apply from happening)
                assert!(pin < 2 || both.contains(&"UC-SR1") && both.contains(&"UC-SR3"), "pin {pin} from {lo}: {both:?}");
                while hi - lo > 1 {
                    let mid = (lo + hi) / 2;
                    if sr3_alone(mid) { hi = mid } else { lo = mid }
                }
                applied_at.push((pin, hi));
            }
            assert_eq!(applied_at.len(), 2, "module {m}, defects {d0:?} / {d1:?}: one unused data pin and one unused clock pin: {applied_at:?}");
            // the apply tick of this scripted run: the later message (module 1's, pushed at tick 1505) ends and the module's own sideband clock has then been low for 2 UI = 20 ticks;
            // module 0's clock was last high 18 ticks earlier than module 1's (its own message went out first). A main clock pin that is itself the unused one (pin 1) is held high
            // by the test from `from` on, which keeps the apply back by that one tick.
            for &(pin, at) in &applied_at {
                assert_eq!(at, if m == 0 { 2142 } else { 2160 } + u64::from(pin == 1), "module {m} pin {pin}, defects {d0:?} / {d1:?}");
            }
            assert!(applied_at[0].0 % 2 != applied_at[1].0 % 2, "one data pin (0, 2) and one clock pin (1, 3): {applied_at:?}");
        }
    }
}

/// The message of UC-SR2 names the Result that was sent (MsgInfo[3:0], whatever the higher bits) and the one the Receivers saw (`chk.rs:1130`, the printed value).
#[test]
fn the_sr2_message_names_both_results() {
    let mut c = Checker::new(Geometry::ADV64, MS);
    c.assume_state(0, ucie::seq_table::S_SBINIT);
    c.inject(0, "SBINIT out of Reset", 0xabc5, 0);
    let t: Vec<String> = c.v.iter().map(|v| v.to_string()).collect();
    assert_eq!(t.len(), 1, "{t:?}");
    assert!(t[0].contains("Result[3:0] = 0101, its Receivers saw 1111"), "{}", t[0]);
}

// ---- windows without a pattern, Adapter Compliance Mode ---------------------------------------------------------------------------------------------

/// 4.5.3.4: a {Tx Init D to C results req} for which the checker saw no LFSR pattern window (a module that has nothing to compare) opens no window: it is not counted and there is no
/// pattern rule to break (`chk.rs:2950`, the window of an MBTRAIN state exists only while a pattern is on the pins).
#[test]
fn a_results_request_without_a_pattern_is_no_lfsr_window() {
    for st in [0x31u8, 0x37, 0x3b] {
        let mut c = Checker::new(Geometry::ADV64, MS);
        c.assume_state(0, st);
        c.assume_state(1, st);
        c.inject(0, "Tx Init D to C results req", 0, 0);
        assert_eq!(c.lfsr_windows, 0, "state {st:#x}");
        assert!(!c.rule_ids().contains(&"UC-TR4"), "state {st:#x}: {:?}", c.rule_ids());
    }
}

/// 9.5.4.4.1 / UC-CP5: in PHY only Link Training mode (Adapter Compliance Control 01b) the Adapter injects no Link State request; in mode 10b (injection) one per enable is legal
/// (`chk.rs:2614`).
#[test]
fn a_link_state_request_in_phy_only_mode_is_cp5_and_in_injection_mode_it_is_not() {
    for (mode, want) in [(1u8, vec!["UC-CP5"]), (2, vec![])] {
        let mut c = Checker::new(Geometry::STD16, MS);
        for i in 0..2 {
            c.assume_state(i, S_ACTIVE);
            c.assume_acm(i, mode);
        }
        c.local_write(0, d2d::CI_LSI0, lsi_val(true, 0, 4, 0));
        c.inject(0, "LinkMgmt.Adapter0.Req.L1", 0, 0);
        assert_eq!(c.rule_ids(), want, "mode {mode}");
    }
}

// ---- CXL parameter exchange order and {FinCap.*} (chk.rs 1862 .. 1928) -----------------------------------------------------------------------------

fn cxl_ids(c: &Checker) -> Vec<&'static str> {
    c.rule_ids().into_iter().filter(|r| matches!(*r, "UC-CX1" | "UC-CX2" | "UC-AD7")).collect()
}

/// A CXL pair: module 0 is the Downstream Port, module 1 the Upstream Port; both advertise CXL 256B (and the 68B flit for module 1's side).
fn cxl_pair() -> (Checker, u64, u64, u64) {
    let (dp, up) = (d2d::ADV_CXL256 | d2d::ADV_DP | d2d::ADV_RETRY, d2d::ADV_CXL256 | d2d::ADV_UP | d2d::ADV_RETRY);
    (Checker::new(Geometry::STD16, MS), dp, up, d2d::resolve(dp, up))
}

fn idle_to(c: &mut Checker, t: u64) {
    idle_in(c, t, S_RESET);
}

fn idle_in(c: &mut Checker, t: u64, st: u8) {
    let g = Geometry::STD16;
    while c.now() < t {
        let mut d = [Dir::reset(g), Dir::reset(g)];
        d[0].trk = Level::Lo;
        d[1].trk = Level::Lo;
        c.tick(&d[0], &d[1], st, st);
    }
}

/// 3.2.1.2 Figure 3-4 (UC-CX1 / UC-CX2): the Downstream Port's {AdvCap.Adapter} first, the Upstream Port's at least 635 ticks (its 64 UI packet) after it arrived, only the Downstream
/// Port sends {FinCap.Adapter} (before any {AdvCap.CXL}) and {FinCap.CXL} (after both {AdvCap.CXL}, equal to the common CXL protocols).
#[test]
fn the_cxl_parameter_exchange_order_and_values() {
    let cxl = (d2d::CXL_IO | d2d::CXL_MEM | d2d::CXL_CACHE) | d2d::CXL_68B_VH;
    // the whole exchange in order: clean
    let (mut c, dp, up, f) = cxl_pair();
    idle_to(&mut c, 10);
    c.inject(0, "AdvCap.Adapter", 0, dp);
    idle_to(&mut c, 10 + 700);
    c.inject(1, "AdvCap.Adapter", 0, up);
    c.inject(0, "FinCap.Adapter", 0, f);
    c.inject(0, "AdvCap.CXL", 0, cxl);
    c.inject(1, "AdvCap.CXL", 0, cxl);
    c.inject(0, "FinCap.CXL", 0, cxl);
    assert!(cxl_ids(&c).is_empty(), "{:?}", c.v.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    // the Upstream Port 635 ticks after the Downstream Port's message: legal; one tick earlier: UC-CX1
    for (gap, want) in [(635u64, vec![]), (634, vec!["UC-CX1"]), (636, vec![])] {
        let (mut c, dp, up, _) = cxl_pair();
        idle_to(&mut c, 10);
        c.inject(0, "AdvCap.Adapter", 0, dp);
        idle_to(&mut c, 10 + gap);
        c.inject(1, "AdvCap.Adapter", 0, up);
        assert_eq!(cxl_ids(&c), want, "gap {gap}");
    }
    // the Upstream Port's before any Downstream Port's: UC-CX1
    let (mut c, _, up, _) = cxl_pair();
    idle_to(&mut c, 2000);
    c.inject(1, "AdvCap.Adapter", 0, up);
    assert_eq!(cxl_ids(&c), vec!["UC-CX1"]);
    // an Upstream Port advertisement that is not CXL (no CXL format bit, or Streaming / PCIe) has no order to keep
    for adv in [d2d::ADV_UP | d2d::ADV_RETRY, d2d::ADV_UP | d2d::ADV_CXL256 | d2d::ADV_STREAM, d2d::ADV_UP | d2d::ADV_CXL256 | d2d::ADV_PCIE, d2d::ADV_UP | d2d::ADV_68B | d2d::ADV_PCIE] {
        let (mut c, ..) = cxl_pair();
        idle_to(&mut c, 2000);
        c.inject(1, "AdvCap.Adapter", 0, adv);
        assert!(cxl_ids(&c).is_empty(), "{adv:#x}: {:?}", cxl_ids(&c));
    }
    // ... and one that is CXL with the 68B flit alone is
    let (mut c, ..) = cxl_pair();
    idle_to(&mut c, 2000);
    c.inject(1, "AdvCap.Adapter", 0, d2d::ADV_UP | d2d::ADV_68B);
    assert_eq!(cxl_ids(&c), vec!["UC-CX1"]);
    // {FinCap.Adapter} from the Upstream Port
    let (mut c, dp, up, f) = cxl_pair();
    idle_to(&mut c, 10);
    c.inject(0, "AdvCap.Adapter", 0, dp);
    idle_to(&mut c, 800);
    c.inject(1, "AdvCap.Adapter", 0, up);
    c.inject(1, "FinCap.Adapter", 0, f);
    assert_eq!(cxl_ids(&c), vec!["UC-CX1"]);
    // {AdvCap.CXL} before {FinCap.Adapter}
    let (mut c, ..) = cxl_pair();
    c.inject(0, "AdvCap.CXL", 0, cxl);
    assert_eq!(cxl_ids(&c), vec!["UC-CX1"]);
    // {FinCap.Adapter} that is not the resolution of the two advertisements: UC-AD7 (and the right one is clean, above)
    let (mut c, dp, up, f) = cxl_pair();
    idle_to(&mut c, 10);
    c.inject(0, "AdvCap.Adapter", 0, dp);
    idle_to(&mut c, 800);
    c.inject(1, "AdvCap.Adapter", 0, up);
    c.inject(0, "FinCap.Adapter", 0, f ^ d2d::ADV_RETRY);
    assert_eq!(cxl_ids(&c), vec!["UC-AD7"]);
    // {FinCap.CXL}: from the Upstream Port, before both {AdvCap.CXL}, or with the wrong protocols
    let base = |s: &mut dyn FnMut(&mut Checker)| {
        let (mut c, dp, up, f) = cxl_pair();
        idle_to(&mut c, 10);
        c.inject(0, "AdvCap.Adapter", 0, dp);
        idle_to(&mut c, 800);
        c.inject(1, "AdvCap.Adapter", 0, up);
        c.inject(0, "FinCap.Adapter", 0, f);
        s(&mut c);
        cxl_ids(&c)
    };
    assert_eq!(base(&mut |c| { c.inject(0, "AdvCap.CXL", 0, cxl); c.inject(1, "AdvCap.CXL", 0, cxl); c.inject(1, "FinCap.CXL", 0, cxl); }), vec!["UC-CX1"], "from the Upstream Port");
    assert_eq!(base(&mut |c| { c.inject(0, "AdvCap.CXL", 0, cxl); c.inject(0, "FinCap.CXL", 0, cxl); }), vec!["UC-CX1"], "before the partner's {{AdvCap.CXL}}");
    assert_eq!(base(&mut |c| { c.inject(1, "AdvCap.CXL", 0, cxl); c.inject(0, "FinCap.CXL", 0, cxl); }), vec!["UC-CX1"], "before the own {{AdvCap.CXL}}");
    assert_eq!(base(&mut |c| { c.inject(0, "AdvCap.CXL", 0, cxl); c.inject(1, "AdvCap.CXL", 0, cxl & !d2d::CXL_CACHE); c.inject(0, "FinCap.CXL", 0, cxl); }), vec!["UC-CX2"], "a protocol only one side has");
    assert_eq!(base(&mut |c| { c.inject(0, "AdvCap.CXL", 0, cxl); c.inject(1, "AdvCap.CXL", 0, cxl); c.inject(0, "FinCap.CXL", 0, cxl & !d2d::CXL_MEM); }), vec!["UC-CX2"], "a missing protocol");
    assert_eq!(base(&mut |c| { c.inject(0, "AdvCap.CXL", 0, cxl); c.inject(1, "AdvCap.CXL", 0, cxl); c.inject(0, "FinCap.CXL", 0, cxl | 1 << 12); }), vec!["UC-CX2"], "an extra bit");
    assert!(base(&mut |c| { c.inject(0, "AdvCap.CXL", 0, cxl | 1 << 12); c.inject(1, "AdvCap.CXL", 0, cxl | 1 << 12); c.inject(0, "FinCap.CXL", 0, cxl); }).is_empty(), "bits outside the four protocol bits are not part of the resolution");
}

// ---- flit headers without Retry (chk.rs 2453, 2488, 2509, 2518 .. 2529) --------------------------------------------------------------------------------

/// A pair with Format 3 (256B, Standard End Header) negotiated, with or without Retry, in ACTIVE.
fn fmt3_chk(retry: bool) -> Checker {
    let mut c = Checker::new(Geometry::STD16, MS);
    let adv = d2d::ADV_STREAM | d2d::ADV_STACK0 | d2d::FIN_STD_END | if retry { d2d::ADV_RETRY } else { 0 };
    for i in 0..2 {
        c.inject(i, "AdvCap.Adapter", 0, adv);
        c.assume_state(i, S_ACTIVE);
    }
    c
}

/// A Format 3 NOP flit with header bytes `b0`, `b1` (sealed, so the CRC is right).
fn fmt3_flit(b0: u8, b1: u8) -> [u8; d2d::FLIT] {
    let l = flit256::layout(3, Class::Stream).unwrap();
    let mut f = l.put_payload(&vec![0u8; l.payload_len()]);
    l.set_header(&mut f, b0, b1);
    l.seal(&mut f);
    f
}

/// 3.3.2, Table 3-2 (UC-AD17): with no Retry negotiated the flit header drives byte 0 bits 3:0 and byte 1 bits 5:0 as reserved zeros; every one of those bits set in a Format 3 flit is
/// reported, and the same bits are the sequence number and Ack / Nak of a header with Retry (no UC-AD17 there).
#[test]
fn a_reserved_header_bit_without_retry_is_ad17_at_each_of_its_bits() {
    let quiet = |c: &mut Checker| c.feed_flit(0, &fmt3_flit(0, 0));
    for (byte, bits) in [(0usize, 0..4u32), (1, 0..6)] {
        for b in bits {
            let mut c = fmt3_chk(false);
            quiet(&mut c);
            assert!(!c.rule_ids().contains(&"UC-AD17"), "bit {b} of byte {byte}: the clean header");
            let (b0, b1) = if byte == 0 { (1u8 << b, 0) } else { (0, 1u8 << b) };
            c.feed_flit(0, &fmt3_flit(b0, b1));
            assert!(c.rule_ids().contains(&"UC-AD17"), "byte {byte} bit {b} set without Retry: {:?}", c.rule_ids());
            // with Retry the same bits are legal header fields: not UC-AD17
            let mut c = fmt3_chk(true);
            c.feed_flit(0, &fmt3_flit(b0, b1));
            assert!(!c.rule_ids().contains(&"UC-AD17"), "byte {byte} bit {b} with Retry: {:?}", c.rule_ids());
        }
    }
}

/// Table 3-1 / 3-4 (UC-AD2): a flit header with Retry that has the reserved Ack / Nak encoding 11b, the reserved flit type 11b, or (Streaming) the DLP bit of byte 0 set is reported
/// whichever single field it is; a Test flit outside the Test mode too (`chk.rs:2529`).
#[test]
fn each_reserved_header_field_is_ad2_alone() {
    let ad2 = |b0: u8, b1: u8| {
        let mut c = fmt3_chk(true);
        c.feed_flit(0, &fmt3_flit(b0, b1));
        c.rule_ids().contains(&"UC-AD2")
    };
    assert!(!ad2(0, 0), "a plain header");
    assert!(!ad2(0, 1 << 4), "Ack");
    assert!(!ad2(0, 2 << 4), "Nak");
    assert!(ad2(0, 3 << 4), "Ack / Nak 11b");
    assert!(ad2(0, 3 << 6), "flit type 11b");
    assert!(ad2(1 << 4, 0), "the DLP bit in a Streaming flit");
    assert!(ad2(0, 1 << 6), "a Test flit when no Test mode was set");
}

/// A pair with CXL 256B negotiated (Format 4 with Retry), in ACTIVE.
fn cxl_flit_chk() -> Checker {
    let mut c = Checker::new(Geometry::STD16, MS);
    let adv = d2d::ADV_CXL256 | d2d::ADV_RETRY;
    for i in 0..2 {
        c.inject(i, "AdvCap.Adapter", 0, adv);
        c.assume_state(i, S_ACTIVE);
    }
    c
}

/// A CXL flit of protocol identifier `pid` and sequence number `seq`; byte 0 bit 4 is `dlp_bit`; a CXL.io flit carries the DLP stub of `dlp_seq`.
fn cxl_flit(pid: u8, seq: u8, dlp_bit: u8, dlp_seq: u8, an: u8) -> [u8; d2d::FLIT] {
    let fmt = d2d::fmt_of(d2d::resolve(d2d::ADV_CXL256 | d2d::ADV_RETRY, d2d::ADV_CXL256 | d2d::ADV_RETRY));
    let l = flit256::layout(fmt, if pid == 1 { Class::Io } else { Class::Stream }).unwrap();
    let mut f = l.put_payload(&vec![0u8; l.payload_len()]);
    if pid == 1 {
        l.put_dlp(&mut f, dlp_seq);
    }
    l.set_header(&mut f, pid << 6 | dlp_bit << 4 | seq >> 4, an << 4 | (seq & 0xf));
    l.seal(&mut f);
    f
}

/// 3.3.3 / 3.3.4, Tables 3-4 / 3-5 (UC-CX3, counters of the harness): a CXL.io flit has the DLP bytes of its sequence number; the DLP bit of byte 0 (bit 4) is only for CXL.io flits (a
/// CXL.cachemem or ARB/MUX flit with it set is reported); explicit payload flits are counted per protocol identifier (`chk.rs:2518 .. 2526`).
#[test]
fn cxl_flits_are_counted_per_protocol_and_their_dlp_rules_hold() {
    let cx3 = |c: &Checker| c.rule_ids().contains(&"UC-CX3");
    for pid in 1u8..=3 {
        let mut c = cxl_flit_chk();
        c.feed_flit(0, &cxl_flit(pid, 1, 0, 1, d2d::AN_EXPLICIT));
        c.feed_flit(0, &cxl_flit(pid, 2, 0, 2, d2d::AN_EXPLICIT));
        let mut want = [0u64; 3];
        want[usize::from(pid) - 1] = 2;
        assert_eq!(c.cxl_flits, want, "pid {pid}");
        assert!(!cx3(&c), "pid {pid}: a legal flit");
        // Ack flits and protocol identifier 0 are not payload flits
        c.feed_flit(0, &cxl_flit(pid, 3, 0, 3, d2d::AN_ACK));
        assert_eq!(c.cxl_flits, want, "pid {pid}: an Ack flit is not counted");
    }
    let mut c = cxl_flit_chk();
    c.feed_flit(0, &cxl_flit(1, 1, 0, 9, d2d::AN_EXPLICIT));
    assert!(cx3(&c), "CXL.io with the DLP bytes of another sequence number");
    for pid in [2u8, 3] {
        let mut c = cxl_flit_chk();
        c.feed_flit(0, &cxl_flit(pid, 1, 1, 1, d2d::AN_EXPLICIT));
        assert!(cx3(&c), "pid {pid} with the DLP bit set");
    }
    let mut c = cxl_flit_chk();
    c.feed_flit(0, &cxl_flit(1, 1, 1, 1, d2d::AN_EXPLICIT));
    assert!(!cx3(&c), "the DLP bit is legal in a CXL.io flit");
    assert!(!c.rule_ids().contains(&"UC-AD2"), "and no reserved bit of the header: {:?}", c.rule_ids());
}

// ---- a flit error declared at the transmitter (chk.rs 1464) ------------------------------------------------------------------------------------------

/// 3.7 / UC-AD18: module `tx` sends a flit with a wrong CRC on purpose; it is the PARTNER's Adapter that has to take the Link to TRAINERROR. With nobody doing it, the report names the
/// partner, never the transmitter.
#[test]
fn a_flit_error_declared_at_a_transmitter_is_the_partners_to_handle() {
    for tx in 0..2usize {
        let mut c = Checker::new(Geometry::STD16, MS);
        c.assume_state(0, S_ACTIVE);
        c.assume_state(1, S_ACTIVE);
        c.declare_flit_error_at_tx(tx);
        idle_in(&mut c, 400_000, S_ACTIVE);
        let t: Vec<String> = c.v.iter().filter(|v| v.rule.id() == "UC-AD18").map(|v| v.to_string()).collect();
        assert_eq!(t.len(), 1, "transmitter {tx}: {:?}", c.rule_ids());
        assert!(t[0].contains(&format!("module {}", 1 - tx)), "transmitter {tx}: {}", t[0]);
    }
}

// ---- a request begun before the response to the previous one arrived (chk.rs 1954) --------------------------------------------------------------------

/// Module 0 sends {MBINIT.PARAM configuration req} at tick 5; module 1 answers it, the answer pushed at tick 1600; module 0 sends {MBINIT.PARAM SBFE req} `d` ticks after that. The ids
/// of rule UC-LT3 that the checker reports.
fn two_requests(d: u64) -> Vec<&'static str> {
    let mut r = Rig::new(Geometry::STD16);
    r.ticks(5);
    r.state(0, ucie::seq_table::S_MBINIT_PARAM);
    r.state(1, ucie::seq_table::S_MBINIT_PARAM);
    let m = |n: &str, data: u64| {
        let m = msg::by_name(n);
        (sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, m.code, m.sub, 0, if m.data { Some(data) } else { None }), if m.data { Some(data) } else { None })
    };
    let (h, dt) = m("MBINIT.PARAM configuration req", 0);
    r.tx[0].push(h, dt);
    r.ticks(1595);
    let (h, dt) = m("MBINIT.PARAM configuration resp", 0);
    r.tx[1].push(h, dt);
    r.ticks(d);
    let (h, dt) = m("MBINIT.PARAM SBFE req", 0);
    r.tx[0].push(h, dt);
    r.ticks(4000);
    r.chk.rule_ids().into_iter().filter(|x| *x == "UC-LT3").collect()
}

/// 4.5.3.3 (UC-LT3, "a new request is sent only after the previous one was answered"): the checker compares the START of a request (the arrival of its last bit minus its 64 UI) with the
/// arrival of the response to the previous one, with 30 ticks of margin for the decode; found by bisection on the push delay, the boundary of this scripted run is `d = 605` ticks (a golden value of this scripted run: one UI of 10 ticks, 64 UI of header word and the 30 ticks of margin are in it).
#[test]
fn a_request_begun_30_ticks_before_the_previous_response_arrived_is_the_limit() {
    assert!(!two_requests(3000).contains(&"UC-LT3"), "a request long after the response");
    assert!(two_requests(0).contains(&"UC-LT3"), "a request pushed together with the response");
    let (mut lo, mut hi) = (0u64, 3000u64);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if two_requests(mid).is_empty() { hi = mid } else { lo = mid }
    }
    assert_eq!(hi, 605, "the first push delay that is not UC-LT3");
}

// ---- Ack / Nak sequence numbers before any flit was sent (chk.rs 2919) ----------------------------------------------------------------------------

fn fresh_retry_chk() -> Checker {
    let mut c = Checker::new(Geometry::STD16, MS);
    let adv = d2d::ADV_STREAM | d2d::ADV_RETRY | d2d::ADV_STACK0 | d2d::FIN_STD_END;
    for i in 0..2 {
        c.inject(i, "AdvCap.Adapter", 0, adv);
        c.assume_state(i, S_ACTIVE);
    }
    c
}

/// 3.8 / UC-AD4: before any flit was sent or acknowledged the sequence numbers stand at 255 (1023 becomes 255); an Ack of 255 acknowledges nothing and is legal, an Ack of any other
/// number acknowledges a flit that was never sent. After one flit (1) the Ack of 1 is legal, of 2 is not.
#[test]
fn the_first_ack_of_a_fresh_link_can_only_be_255() {
    let bad = |seq: u8, sent: u8| {
        let mut c = fresh_retry_chk();
        for k in 1..=sent {
            c.feed_flit(0, &payload_flit(k));
        }
        c.feed_flit(1, &ack_flit(seq));
        c.v.iter().any(|v| v.rule.id() == "UC-AD4" && v.to_string().contains("for flits"))
    };
    assert!(!bad(255, 0), "255 of nothing");
    assert!(bad(1, 0), "1 of nothing");
    assert!(bad(254, 0), "254 of nothing");
    assert!(bad(2, 0));
    assert!(!bad(1, 1), "1 after one flit");
    assert!(bad(2, 1), "2 after one flit");
    assert!(!bad(255, 1), "255 after one flit (nothing new acknowledged)");
    assert!(!bad(2, 2));
    assert!(bad(3, 2));
}

/// 9.5.4.4.1 / UC-CP1: an Adapter in a Compliance Mode (injection) sends no new protocol flit; the first new flit of a link has sequence number 1, the next 2. The mode 0 sends them.
#[test]
fn a_new_protocol_flit_in_adapter_compliance_mode_is_cp1() {
    let cp1 = |mode: u8, flits: &[u8]| {
        let mut c = fresh_retry_chk();
        c.assume_acm(0, mode);
        for &k in flits {
            c.feed_flit(0, &payload_flit(k));
        }
        c.rule_ids().contains(&"UC-CP1")
    };
    assert!(!cp1(0, &[1, 2]), "mode 0");
    assert!(cp1(2, &[1]), "the first flit (seq 1) in a Compliance Mode");
    assert!(cp1(1, &[1]), "PHY only mode");
    assert!(cp1(2, &[1, 2]), "both flits are new");
    // a flit that repeats the one before (a replay) is not a new flit: after (1) the next new one is 2
    let mut c = fresh_retry_chk();
    c.feed_flit(0, &payload_flit(1));
    c.assume_acm(0, 2);
    c.feed_flit(0, &payload_flit(1));
    assert!(!c.rule_ids().contains(&"UC-CP1"), "{:?}", c.rule_ids());
    c.feed_flit(0, &payload_flit(2));
    assert!(c.rule_ids().contains(&"UC-CP1"), "{:?}", c.rule_ids());
}

/// 9.5.3.9: outside ACTIVE only bit 9 of the Error and Link Testing Control is the hardware's (and unjudged); bit 0 (the Runtime Link Testing enable, read / write) reads what software
/// wrote, in every state (`chk.rs:1613`, the fields of the zero tuple).
#[test]
fn software_written_bits_of_the_link_testing_control_read_back_outside_active() {
    let mut f = ucie::regs::RegFile::new();
    f.write(1, 0x30, 1, 0xf);
    let written = f.read(1, 0x30);
    assert_eq!(written & 1, 1, "the enable bit is stored");
    for st in [S_PHYRETRAIN, S_ACTIVE] {
        let mut r = rig_in(Geometry::STD16, st, None);
        r.write(0, false, 0x30, 1);
        assert_eq!(r.read(0, false, 0x30, written), Vec::<&str>::new(), "state {st:#x}: the value software wrote");
        // a read that returns the bit clear is a register that lost it (UC-RG1), in ACTIVE too: only bit 9 of this register is the hardware's
        let mut r = rig_in(Geometry::STD16, st, None);
        r.write(0, false, 0x30, 1);
        assert!(r.read(0, false, 0x30, written & !1).contains(&"UC-RG1"), "state {st:#x}: the stored enable bit read as 0");
    }
}

/// An x64 pair; with `run` the modules went through MBINIT.REPAIRCLK (the checker follows the clock / valid repair flow: no repair was needed), then each is in `st`.
fn adv_rig(st: u8, run: bool) -> Rig {
    let mut r = Rig::new(Geometry::ADV64);
    r.ticks(5);
    if run {
        r.go(0, ucie::seq_table::S_MBINIT_REPAIRCLK);
        r.go(1, ucie::seq_table::S_MBINIT_REPAIRCLK);
    }
    r.state(0, st);
    r.state(1, st);
    r.tweak = Some(Box::new(|_, _, d| {
        d.sb_drd = d.sb_d;
        d.sb_ckrd = d.sb_ck;
    }));
    r
}

/// 9.5.3.39 (Advanced Package): the Clock, Track, Valid and Sideband Repair register is judged bit by bit (bits 11:0 the clock / track / valid repair results, 23:16 the sideband
/// results) while the module is ACTIVE and the checker followed the repair flow; in any other case none of those bits is judged (`chk.rs:1615`).
#[test]
fn the_clock_track_valid_repair_register_is_judged_in_active_after_the_flow_only() {
    let judged = 0xff_0fffu32;
    // no repair: every Transmitter / Receiver result field reads 1111b, Valid 11b
    flip_all(&|| adv_rig(S_ACTIVE, true), 0, 0x1134, 0xfff, "UC-RG5", kind(judged, 0), "ACTIVE after the repair flow");
    flip_all(&|| adv_rig(S_PHYRETRAIN, true), 0, 0x1134, 0, "UC-RG5", kind(0, judged), "PHYRETRAIN after the repair flow");
    flip_all(&|| adv_rig(S_ACTIVE, false), 0, 0x1134, 0, "UC-RG5", kind(0, judged), "ACTIVE without a repair flow");
    // the register is the D2D/PHY block's of the Advanced Package only: the same read in a standard package is a plain register
    let mut r = Rig::new(Geometry::STD16);
    r.ticks(5);
    r.state(0, S_ACTIVE);
    r.state(1, S_ACTIVE);
    assert!(!r.read(0, false, 0x1134, 0xfff).contains(&"UC-RG5"));
}

/// UC-SR1: the sideband repair state of a training does not carry into the next one: after a module went through RESET the mirror of the redundant sideband pair is judged afresh (a
/// pair that differs from the main pair is reported once for the new pass), whatever was reported before (`chk.rs:863`).
#[test]
fn the_sideband_mirror_is_judged_again_after_a_reset() {
    let mut r = Rig::new(Geometry::ADV64);
    r.ticks(5);
    r.state(0, S_ACTIVE);
    r.state(1, S_ACTIVE);
    r.go(0, S_RESET);
    r.go(1, S_RESET);
    let t0 = r.t;
    r.tweak = Some(Box::new(move |t, i, d| {
        d.sb_drd = d.sb_d;
        d.sb_ckrd = d.sb_ck;
        if i == 0 && t >= t0 + 20 {
            d.sb_drd = Level::Hi;
        }
    }));
    r.ticks(100);
    assert!(r.chk.rule_ids().contains(&"UC-SR1"), "{:?}", r.chk.rule_ids());
}

// ---- which response answers which request (chk.rs 1826 .. 1848) -----------------------------------------------------------------------------------

/// UC-SB13: module 0 sends `req`, module 1 answers with `resp`; is that response an orphan?
fn orphan(req: &str, resp: &str) -> bool {
    let mut c = Checker::new(Geometry::STD16, MS);
    c.assume_state(0, S_ACTIVE);
    c.assume_state(1, S_ACTIVE);
    c.inject(0, req, 0, 0);
    c.inject(1, resp, 0, 0);
    c.rule_ids().contains(&"UC-SB13")
}

/// 10.1.7 / 3.5 / 3.9: a PMNAK answers a Request L1 or L2 of ITS OWN kind (RDI or Adapter LSM), {ParityFeature.Ack / Nak} answer {ParityFeature.Req} and nothing else; a response with
/// no request is an orphan (UC-SB13).
#[test]
fn a_response_answers_only_the_request_it_belongs_to() {
    for (req, resp) in [
        ("LinkMgmt.RDI.Req.L1", "LinkMgmt.RDI.Rsp.PMNAK"),
        ("LinkMgmt.RDI.Req.L2", "LinkMgmt.RDI.Rsp.PMNAK"),
        ("LinkMgmt.Adapter0.Req.L1", "LinkMgmt.Adapter0.Rsp.PMNAK"),
        ("LinkMgmt.Adapter0.Req.L2", "LinkMgmt.Adapter0.Rsp.PMNAK"),
        ("ParityFeature.Req", "ParityFeature.Ack"),
        ("ParityFeature.Req", "ParityFeature.Nak"),
    ] {
        assert!(!orphan(req, resp), "{resp} answers {req}");
    }
    for (req, resp) in [
        ("LinkMgmt.RDI.Req.L1", "LinkMgmt.Adapter0.Rsp.PMNAK"),
        ("LinkMgmt.Adapter0.Req.L1", "LinkMgmt.RDI.Rsp.PMNAK"),
        ("LinkMgmt.RDI.Req.Active", "LinkMgmt.RDI.Rsp.PMNAK"),
        ("LinkMgmt.Adapter0.Req.Active", "LinkMgmt.Adapter0.Rsp.PMNAK"),
        ("ParityFeature.Req", "LinkMgmt.RDI.Rsp.PMNAK"),
        ("LinkMgmt.RDI.Req.L1", "ParityFeature.Ack"),
        ("LinkMgmt.RDI.Req.L1", "ParityFeature.Nak"),
        ("LinkMgmt.Adapter0.Req.L2", "ParityFeature.Nak"),
    ] {
        assert!(orphan(req, resp), "{resp} does not answer {req}");
    }
    // no request at all
    let mut c = Checker::new(Geometry::STD16, MS);
    c.assume_state(1, S_ACTIVE);
    c.inject(1, "LinkMgmt.RDI.Rsp.PMNAK", 0, 0);
    assert!(c.rule_ids().contains(&"UC-SB13"));
}

/// 4.5.3.4.12: a request left unanswered by a state change may still be answered, for 1.5 times the 8 ms timeout; a response after that is an orphan. The same for the {ParityFeature.Nak}
/// answering an abandoned {ParityFeature.Req} (not an Ack). The boundary is found by bisection of the delay after the state change (`chk.rs:1843`).
#[test]
fn an_abandoned_request_is_answered_for_one_and_a_half_timeouts() {
    let late = |req: &str, resp: &str, delay: u64| {
        let mut c = Checker::new(Geometry::STD16, MS);
        c.assume_state(0, ucie::seq_table::S_PHYRETRAIN);
        c.assume_state(1, ucie::seq_table::S_PHYRETRAIN);
        c.inject(0, req, 0, 0);
        // the state change that abandons it
        let t0 = c.now() + 1;
        idle_in(&mut c, t0, S_ACTIVE);
        idle_in(&mut c, t0 + delay, S_ACTIVE);
        c.inject(1, resp, 0, 0);
        c.rule_ids().contains(&"UC-SB13")
    };
    let first = |req: &str, resp: &str| {
        assert!(!late(req, resp, 1), "{req}: answered at once");
        assert!(late(req, resp, 400_000), "{req}: answered far too late");
        let (mut lo, mut hi) = (1u64, 400_000u64);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if late(req, resp, mid) { hi = mid } else { lo = mid }
        }
        hi
    };
    let limit = 8 * MS * 3 / 2;
    let a = first("ParityFeature.Req", "ParityFeature.Nak");
    // answered exactly 1.5 x 8 ms after the state change is still an answer (the limit is inclusive), one tick later it is an orphan
    assert_eq!(a, limit + 1, "the first orphan delay, the limit 1.5 x 8 ms = {limit} ticks");
    // a response that belongs to no abandoned request is an orphan, however fresh the abandoned one is
    assert!(late("ParityFeature.Req", "LinkMgmt.RDI.Rsp.PMNAK", 1));
    assert!(late("LinkMgmt.RDI.Req.L1", "ParityFeature.Nak", 1));
    // the Ack answers an abandoned {ParityFeature.Req} as well (its response in the message table)
    assert!(!late("ParityFeature.Req", "ParityFeature.Ack", 1));
}

// ---- clock gating of a module in ACTIVE (chk.rs 2157) ---------------------------------------------------------------------------------------------

/// Module 0 in ACTIVE drives the forwarded clock CKP / CKN with an edge at each tick of `edges` (levels alternate, the first edge goes high; CKN is the inverse); the rules the checker
/// reports. The UI is 2 ticks (rate 0), so the clock counts as gated 4 UI = 8 ticks after its last edge.
fn clock_run(edges: &[u64], until: u64) -> Vec<&'static str> {
    let mut r = Rig::new(Geometry::STD16);
    r.ticks(1);
    r.state(0, S_ACTIVE);
    r.state(1, S_ACTIVE);
    let edges = edges.to_vec();
    r.tweak = Some(Box::new(move |t, i, d| {
        d.ckp = Level::Lo;
        d.ckn = Level::Hi;
        if i == 0 {
            let k = edges.iter().filter(|e| **e <= t).count();
            if k % 2 == 1 {
                d.ckp = Level::Hi;
                d.ckn = Level::Lo;
            }
        }
        d.trk = Level::Lo;
    }));
    r.ticks(until);
    r.chk.v.iter().filter(|v| v.rule.id() == "UC-MB6").map(|v| v.rule.id()).collect()
}

/// 4.1 / UC-MB6: a clock that stops (gated: 4 UI without an edge) parks at the level it has; two stops in ACTIVE at the same level in a row are reported. The gating is recognised exactly
/// 4 UI after the last edge: a restart on the tick 4 UI later is still the same burst, one tick later the clock was gated in between (`chk.rs:2157`).
#[test]
fn a_clock_is_gated_exactly_four_ui_after_its_last_edge() {
    // burst 1: high at 100, low at 102 (parks low); burst 2: high at 102 + gap, low 2 ticks later (parks low again)
    let two = |gap: u64| clock_run(&[100, 102, 102 + gap, 104 + gap], 300);
    assert_eq!(two(9), vec!["UC-MB6"], "4 UI + 1 tick: two stops at the same level");
    assert!(two(8).is_empty(), "4 UI: the restart comes in the tick of the gating, one burst");
    assert!(two(7).is_empty(), "3 UI + 1 tick: no gating yet");
    assert!(two(6).is_empty());
    assert!(two(40).len() == 1, "a long pause is a gating too");
    // no edge so far is no gating (the first stop is the end of the first burst)
    assert!(clock_run(&[100, 102], 300).is_empty(), "one stop");
    assert!(clock_run(&[2, 4, 100, 102], 300).len() == 1, "a burst at the start and one after it: two stops");
}

/// UC-PR (protocol identifier of a flit against the Finalized Configuration): before any {FinCap.Adapter} the configuration reads as all zero in the report (`chk.rs:2756`).
#[test]
fn the_protocol_identifier_report_names_the_finalized_configuration() {
    let mut c = Checker::new(Geometry::STD16, MS);
    c.assume_state(0, S_ACTIVE);
    c.assume_state(1, S_ACTIVE);
    c.feed_flit(0, &fmt3_flit(3 << 6 | 1, 0));
    let t: Vec<String> = c.v.iter().map(|v| v.to_string()).collect();
    assert!(t.iter().any(|x| x.contains("protocol identifier 3 for FinCap 00000000")), "{t:?}");
}

// ---- Format 2 (68B) flit and PDS headers, driven by header-bit defects of the Rust Adapter (chk.rs 2453, 2488, 2740) ----------------------------------

use ucie::d2d::F2Flt;

/// Two Format 2 Adapters (`retry`: Retry negotiated) with the Rust transmitter of module A defective as `f`; the rule ids of the run.
fn f2_run(retry: bool, f: F2Flt) -> Vec<&'static str> {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let mk = |fl: Option<F2Flt>| {
        let mut a = nr_adapter(200, 2, retry);
        a.flt2 = fl;
        a
    };
    l.ada = Some(mk(Some(f)));
    l.adb = Some(mk(None));
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    for _ in 0..3_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) && l.a.st == S_ACTIVE && l.t > 50_000 {
            break;
        }
    }
    chk.rule_ids()
}

/// 3.3.2, Table 3-3 (UC-AD9): a 68B flit header with Retry has byte 1 bits 7:6 = 00b and Ack / Nak 00b, 01b or 10b; bits 7:6 (one at a time) and the encoding 11b are reported, the Nak
/// encoding 10b is a legal header field (`chk.rs:2740`).
#[test]
fn a_68b_flit_header_with_retry_has_two_zero_bits_and_no_ack_nak_11b() {
    let ad9 = |a: u8, b: u8| f2_run(true, F2Flt::HdrXor(60, a, b)).contains(&"UC-AD9");
    assert!(!f2_run(true, F2Flt::HdrXor(60, 0, 0)).contains(&"UC-AD9"), "an untouched header");
    assert!(ad9(0, 0x40), "byte 1 bit 6");
    assert!(ad9(0, 0x80), "byte 1 bit 7");
    // the Ack / Nak field of a payload flit is 00b (explicit sequence number): 11b is the reserved encoding, 01b and 10b are fields of other flits, not of this one
    assert!(ad9(0, 0x30), "Ack / Nak 11b");
    assert!(!f2_run(true, F2Flt::HdrXor(60, 0, 0x20)).contains(&"UC-AD9"), "Ack / Nak 10b is an encoding of the field");
    assert!(!f2_run(true, F2Flt::HdrXor(60, 0, 0x10)).contains(&"UC-AD9"), "Ack / Nak 01b is an encoding of the field");
}

/// Table 3-2 (UC-AD17): a PDS Flit Header without Retry drives byte 0 bit 4 and byte 1 bit 7; every one of the other bits (byte 0 bits 3:0, byte 1 bits 6:0) is reserved (`chk.rs:2453`).
#[test]
fn a_reserved_bit_of_a_pds_header_without_retry_is_ad17() {
    assert!(!f2_run(false, F2Flt::PdsXor(1, 0, 0)).contains(&"UC-AD17"), "an untouched PDS header");
    for bit in 0..4 {
        assert!(f2_run(false, F2Flt::PdsXor(1, 1 << bit, 0)).contains(&"UC-AD17"), "byte 0 bit {bit}");
    }
    for bit in 0..7 {
        assert!(f2_run(false, F2Flt::PdsXor(1, 0, 1 << bit)).contains(&"UC-AD17"), "byte 1 bit {bit}");
    }
}

/// 4.5.3.3.2 / 4.5.3.3.3 (UC-TR1, standard package): the clock repair pattern is 128 iterations; a {MBINIT.REPAIRCLK result req} after fewer (here none) is reported at the request, and
/// the number of bursts counted is in the message (`chk.rs:1972`).
#[test]
fn a_clock_pattern_of_the_wrong_length_is_reported_at_the_result_request() {
    let mut c = Checker::new(Geometry::STD16, MS);
    c.assume_state(0, ucie::seq_table::S_MBINIT_REPAIRCLK);
    c.assume_state(1, ucie::seq_table::S_MBINIT_REPAIRCLK);
    c.inject(0, "MBINIT.REPAIRCLK init req", 0, 0);
    c.inject(0, "MBINIT.REPAIRCLK result req", 0, 0);
    let t: Vec<String> = c.v.iter().filter(|v| v.rule.id() == "UC-TR1").map(|v| v.to_string()).collect();
    assert_eq!(t.len(), 1, "{:?}", c.rule_ids());
    assert!(t[0].contains("0 clock repair iterations"), "{}", t[0]);
}

/// A trained x32 pair on a straight or a reversed board: (rule ids, Per Lane ID windows the checker closed, LFSR windows).
fn id_window_run(reversed: bool) -> (Vec<&'static str>, u64, u64) {
    let (ca, cb) = cfgs(Geometry::ADV32);
    let mut l = Link::new(ca, cb, reversed);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = Checker::new(l.g, MS);
    for _ in 0..3_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            break;
        }
    }
    assert!(l.a.st == S_ACTIVE && l.b.st == S_ACTIVE);
    (chk.rule_ids(), chk.id_windows, chk.lfsr_windows)
}

/// 4.2 / 4.5.3.3.5 (UC-LN1, UC-TR3): the Per Lane ID pattern of MBINIT.REVERSALMB and MBINIT.REPAIRMB are windows the checker closes at the {result req}: two modules each run
/// them (REVERSALMB twice on a link that needs the second try: once per Receiver, REPAIRMB once per module), counted by the harness (`chk.rs:2937`).
#[test]
fn the_per_lane_id_windows_of_reversalmb_and_repairmb_are_closed_and_counted() {
    for rev in [false, true] {
        let (ids, idw, lfw) = id_window_run(rev);
        assert!(ids.is_empty(), "reversed {rev}: {ids:?}");
        // straight: 2 modules x (REVERSALMB, REPAIRMB); reversed: REVERSALMB is repeated once per module after the lanes were found flipped; the six LFSR pattern windows are those of the
        // MBTRAIN data-to-clock tests of the two modules
        assert_eq!((idw, lfw), (if rev { 6 } else { 4 }, 6), "reversed {rev}");
    }
}

/// 9.5.4: the Adapter Test Status of the Test/Compliance block is driven by the hardware: its value is not the checker's to judge, whatever it reads (`chk.rs:1686`).
#[test]
fn the_adapter_test_status_register_is_not_judged() {
    for v in [0u32, 0xdead_beef, u32::MAX] {
        let mut r = rig_in(Geometry::STD16, S_ACTIVE, None);
        assert!(r.read(0, false, 0x10_0000 + d2d::CI_TEST_STATUS, v).is_empty(), "value {v:08x}");
    }
}

/// 7.1.2.2 / UC-RG: the mailbox Data / Status registers of the Link DVSEC are driven by the hardware while a mailbox access is in flight (the trigger was written and the access has not
/// completed): a read then has no value the checker can predict. After the trigger write (access due), after the access went out (tag 24 outstanding): not judged; with no mailbox
/// access at all the same reads are judged against the register file (`chk.rs:1686`).
#[test]
fn the_mailbox_registers_are_not_judged_while_an_access_is_in_flight() {
    let weird = 0xdead_0001u32;
    // no mailbox access: judged
    let mut r = rig_in(Geometry::STD16, S_ACTIVE, None);
    assert!(!r.read(0, true, d2d::MBX_DATA_LOW, weird).is_empty(), "no access: the value is wrong");
    // trigger written: the access is due
    let mut r = rig_in(Geometry::STD16, S_ACTIVE, None);
    r.write(0, true, d2d::MBX_CONTROL, 1);
    assert!(r.read(0, true, d2d::MBX_DATA_LOW, weird).is_empty(), "access due");
    // the access went out with its tag
    let mut r = rig_in(Geometry::STD16, S_ACTIVE, None);
    r.write(0, true, d2d::MBX_CONTROL, 1);
    r.tx[0].push(sb::reg_req_hdr(sb::OP_MEM_RD32, sb::SRC_ADAPTER, 24, 0, 0, None), None);
    r.ticks(1500);
    assert!(r.read(0, true, d2d::MBX_STATUS, weird).is_empty(), "access outstanding");
}

// ---- lane order flipped after MBINIT.REVERSALMB (chk.rs 2995) ---------------------------------------------------------------------------------------

use ucie::mb::{Idle, Job, MbTx};

/// Module 0 sends a Per Lane ID pattern window in `st` on a board whose lane order is `reversed`; `chk` closes it with the request that ends it.
fn id_window(chk: &mut Checker, g: Geometry, st: u8, reversed: bool) {
    chk.assume_state(0, st);
    let mut tx = MbTx::new(g);
    tx.idle = Idle::Low;
    tx.map.reversed = reversed;
    tx.play(Job::Id);
    chk.arm_id(0);
    let idle = Dir::reset(g);
    for _ in 0..(128 * 16 * 2 + 400) {
        let d = tx.tick();
        chk.tick(&d, &idle, st, S_RESET);
    }
    chk.inject(0, if st == ucie::seq_table::S_MBINIT_REVERSALMB { "MBINIT.REVERSALMB result req" } else { "Tx Init D to C results req" }, 0, 0);
}

/// 4.2 / 4.5.3.3.5 (UC-LN1): the lane order is found in MBINIT.REVERSALMB (the Transmitter may reverse there) and kept: a later Per Lane ID window with the order flipped is reported;
/// the same order again is not, and REVERSALMB itself may change it.
#[test]
fn a_lane_order_that_flips_after_reversalmb_is_ln1() {
    let g = Geometry::ADV32;
    let (rv, rp) = (ucie::seq_table::S_MBINIT_REVERSALMB, ucie::seq_table::S_MBINIT_REPAIRMB);
    for (first, second, flip) in [(false, false, false), (true, true, false), (false, true, true), (true, false, true)] {
        let mut c = Checker::new(g, MS);
        id_window(&mut c, g, rv, first);
        assert!(!c.rule_ids().contains(&"UC-LN1"), "the first window ({first}) learns the order: {:?}", c.rule_ids());
        id_window(&mut c, g, rp, second);
        assert_eq!(c.rule_ids().contains(&"UC-LN1"), flip, "REVERSALMB {first}, then REPAIRMB {second}: {:?}", c.rule_ids());
    }
    // in REVERSALMB itself a new try may change the order (the Transmitter reverses and the pattern is sent again)
    let mut c = Checker::new(g, MS);
    id_window(&mut c, g, rv, false);
    id_window(&mut c, g, rv, true);
    assert!(!c.rule_ids().contains(&"UC-LN1"), "{:?}", c.rule_ids());
}
