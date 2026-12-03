// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the TileLink <-> AXI bridges (`tilelink::bridge`): the AXI transfers each TileLink operation becomes (Get, Put, Intent, the atomics as AXI5
//! `AWATOP` and as read-modify-write), the error mapping (`denied` / `corrupt`), the greedy aligned split of AXI bursts into TileLink operations, the beat-by-beat bridging of
//! FIXED / WRAP / narrow / unaligned bursts, back-pressure, and a reset in every state. The atomic operators are restated independently of the models.

use amba::addr::{AtomicOp, Atop, encode_atop};
use amba::sub::{ErrRange as AxiErr, SubCfg, Subordinate};
use amba::types::{Cfg as AxiCfg, DECERR, INCR, MgrSig, RBeat, Req, SLVERR, SubSig, WBeat};
use tilelink::bridge::{AxiToTl, TlToAxi};
use tilelink::slave::{Slave, SlaveCfg};
use tilelink::*;

const FIXED: u8 = 0;
const WRAP: u8 = 2;

// ---------------------------------------------------------------------------------------------------------------------------------
// TileLink -> AXI

struct RigT {
    br: TlToAxi,
    sub: Subordinate,
    w: usize,
    cfg: TlCfg,
    aws: Vec<Req>,
    ars: Vec<Req>,
    ws: Vec<WBeat>,
    bs: usize,
    rs: usize,
    /// the A beats of a multi-beat operation are being collected
    collecting: bool,
}

impl RigT {
    fn new(level: Level, w: usize, lite: bool, atom: Option<bool>, err: Vec<AxiErr>) -> RigT {
        let cfg = TlCfg::new(level, w);
        let mut ac = if lite { AxiCfg::lite(w) } else { AxiCfg::axi4(w) };
        if atom == Some(true) {
            ac = AxiCfg::axi5(w);
            ac.atomics = true;
        }
        let mut sc = SubCfg::new(ac);
        sc.err = err;
        let br = TlToAxi::new(cfg.clone(), lite).with_axi5_atomics(atom == Some(true));
        let mut r = RigT { br, sub: Subordinate::new(sc), w, cfg, aws: Vec::new(), ars: Vec::new(), ws: Vec::new(), bs: 0, rs: 0, collecting: false };
        r.clock(true, &MOut::default());
        r.clock(false, &MOut { d_ready: true, ..Default::default() });
        r
    }

    fn clock(&mut self, rst: bool, m: &MOut) {
        let (a, b) = (self.br.axi.clone(), self.sub.sig.clone());
        if !rst {
            if a.awvalid && b.awready {
                self.aws.push(a.aw.clone());
            }
            if a.arvalid && b.arready {
                self.ars.push(a.ar.clone());
            }
            if a.wvalid && b.wready {
                self.ws.push(a.w.clone());
            }
            if b.bvalid && a.bready {
                self.bs += 1;
            }
            if b.rvalid && a.rready {
                self.rs += 1;
            }
        }
        self.br.clock(rst, m, &b);
        self.sub.clock(!rst, &a);
        if !rst {
            // idle() is false while an AXI transfer, a response or a half-collected request is outstanding
            let x = &self.br.axi;
            if x.awvalid || x.wvalid || x.arvalid || x.bready || x.rready || self.br.out.d.valid || self.collecting {
                assert!(!self.br.idle(), "idle() with an operation outstanding");
            }
        }
    }

    /// One TileLink operation: its A beats, then D beats are collected (D_READY LOW for `d_stall` cycles after each shows).
    fn op(&mut self, beats: &[Beat], d_stall: u32, n_resp: usize) -> Vec<Beat> {
        let mut i = 0;
        let mut out = Vec::new();
        let mut stall = 0u32;
        for _ in 0..3000 {
            let valid = i < beats.len();
            let dv = self.br.out.d.valid;
            let m = MOut { a: Out { valid, beat: if valid { beats[i].clone() } else { Beat::default() } }, d_ready: !(dv && stall > 0), ..Default::default() };
            if dv && stall > 0 {
                stall -= 1;
                let held = self.br.out.d.clone();
                self.clock(false, &m);
                assert_eq!(self.br.out.d, held, "D held while D_READY is LOW");
                continue;
            }
            let acc = valid && self.br.out.a_ready;
            let got = if dv { Some(self.br.out.d.beat.clone()) } else { None };
            self.clock(false, &m);
            if acc {
                i += 1;
            }
            self.collecting = i > 0 && i < beats.len();
            if let Some(b) = got {
                out.push(b);
                stall = d_stall;
                if out.len() == n_resp {
                    self.collecting = false;
                    for _ in 0..8 {
                        self.clock(false, &MOut { d_ready: true, ..Default::default() });
                    }
                    return out;
                }
            }
        }
        panic!("operation did not finish");
    }

    fn put(&mut self, addr: u64, size: u8, mask: u128, data: &[u8]) -> Beat {
        let w = self.w;
        let n = self.cfg.beats(size, true) as usize;
        let beats: Vec<Beat> = (0..n).map(|k| Beat { opcode: if mask == self.cfg.active(addr, size) || n > 1 { A_PUT_FULL } else { A_PUT_PARTIAL }, size, address: addr, mask, data: data[k * w..(k + 1) * w].to_vec(), ..Default::default() }).collect();
        self.op(&beats, 0, 1).remove(0)
    }

    fn get(&mut self, addr: u64, size: u8) -> Vec<Beat> {
        let n = self.cfg.beats(size, false).max(self.cfg.beats(size, true)) as usize;
        let b = Beat { opcode: A_GET, size, address: addr, mask: self.cfg.active(addr, size), data: vec![0; self.w], ..Default::default() };
        self.op(&[b], 0, n)
    }
}

fn pat(nb: usize, k: u64) -> Vec<u8> {
    (0..nb).map(|i| (k as u8).wrapping_mul(29).wrapping_add(i as u8 * 3 + 1)).collect()
}

fn fill(sub: &mut Subordinate, lo: u64, n: u64) {
    for a in lo..lo + n {
        sub.mem.write_byte(a, (a as u8).wrapping_mul(11) ^ 0x4d);
    }
}

fn mem_byte(a: u64) -> u8 {
    (a as u8).wrapping_mul(11) ^ 0x4d
}

#[test]
fn tl_get_and_put_become_axi_reads_and_writes() {
    let mut r = RigT::new(Level::Uh, 8, false, None, Vec::new());
    fill(&mut r.sub, 0x1000, 0x200);
    // Get of a full bus word, of a sub-word at an offset, of a burst of 8 beats
    let d = r.get(0x1008, 3);
    assert_eq!(r.ars.last().unwrap(), &Req { addr: 0x1008, len: 0, size: 3, burst: INCR, ..Default::default() });
    assert_eq!((d[0].opcode, d[0].size, d[0].denied, d[0].corrupt, d[0].source), (D_ACCESS_ACK_DATA, 3, false, false, 0));
    assert_eq!(d[0].data, (0..8).map(|i| mem_byte(0x1008 + i)).collect::<Vec<_>>());
    let d = r.get(0x1012, 1);
    assert_eq!(r.ars.last().unwrap(), &Req { addr: 0x1012, len: 0, size: 1, burst: INCR, ..Default::default() });
    assert_eq!(d[0].data[2..4], [mem_byte(0x1012), mem_byte(0x1013)]);
    let d = r.get(0x1040, 6);
    assert_eq!(r.ars.last().unwrap(), &Req { addr: 0x1040, len: 7, size: 3, burst: INCR, ..Default::default() });
    assert_eq!(d.len(), 8);
    for (k, b) in d.iter().enumerate() {
        assert_eq!((b.opcode, b.size, b.denied), (D_ACCESS_ACK_DATA, 6, false));
        assert_eq!(b.data, (0..8).map(|i| mem_byte(0x1040 + 8 * k as u64 + i)).collect::<Vec<_>>());
    }
    assert_eq!(r.br.transfers, 3);
    // Put: a full word, a partial word (mask), a 4-beat burst; the AXI strobes are the mask restricted to the active lanes
    let ack = r.put(0x1100, 3, 0xff, &pat(8, 1));
    assert_eq!((ack.opcode, ack.size, ack.denied), (D_ACCESS_ACK, 3, false));
    assert_eq!(r.aws.last().unwrap(), &Req { addr: 0x1100, len: 0, size: 3, burst: INCR, ..Default::default() });
    assert_eq!((r.ws.last().unwrap().strb, r.ws.last().unwrap().last), (0xff, true));
    assert_eq!(r.sub.mem.read(0x1100, 8), pat(8, 1));
    r.put(0x1110, 3, 0b0101_0110, &pat(8, 2));
    assert_eq!(r.ws.last().unwrap().strb, 0b0101_0110);
    assert_eq!(r.sub.mem.read(0x1110, 8).iter().zip(pat(8, 2)).enumerate().map(|(i, (a, b))| if 0b0101_0110u32 >> i & 1 != 0 { *a == b } else { *a == mem_byte(0x1110 + i as u64) }).collect::<Vec<_>>(), vec![true; 8]);
    // sub-word put at an offset: strobes outside the active lanes are dropped even when the mask names them
    r.put(0x1124, 2, 0xff, &pat(8, 3));
    assert_eq!(r.aws.last().unwrap(), &Req { addr: 0x1124, len: 0, size: 2, burst: INCR, ..Default::default() });
    assert_eq!(r.ws.last().unwrap().strb, 0xf0, "active lanes of a 4-byte access at offset 4");
    r.put(0x1140, 5, 0xff, &(0..4).flat_map(|k| pat(8, 10 + k)).collect::<Vec<u8>>());
    assert_eq!(r.aws.last().unwrap(), &Req { addr: 0x1140, len: 3, size: 3, burst: INCR, ..Default::default() });
    let n_w = r.ws.len();
    assert_eq!(r.ws[n_w - 4..].iter().map(|w| w.last).collect::<Vec<_>>(), vec![false, false, false, true]);
    assert_eq!(r.ws[n_w - 4..].iter().map(|w| w.data.clone()).collect::<Vec<_>>(), (0..4).map(|k| pat(8, 10 + k)).collect::<Vec<_>>());
    assert_eq!(r.br.transfers, 7);
    assert_eq!((r.bs, r.rs), (4, 10));
}

#[test]
fn tl_lite_bridge_uses_full_width_transfers_and_the_mask_as_strobes() {
    let mut r = RigT::new(Level::Ul, 4, true, None, Vec::new());
    fill(&mut r.sub, 0x2000, 0x40);
    // a byte get at offset 3: the whole word at the aligned address (AXI4-Lite has no narrow transfers)
    let d = r.get(0x2003, 0);
    assert_eq!(r.ars.last().unwrap(), &Req { addr: 0x2000, len: 0, size: 2, burst: INCR, ..Default::default() });
    assert_eq!(d[0].data, (0..4).map(|i| mem_byte(0x2000 + i)).collect::<Vec<_>>());
    // a put with the mask as given
    r.put(0x2005, 0, 0b0010, &[0, 0x77, 0, 0]);
    assert_eq!(r.aws.last().unwrap(), &Req { addr: 0x2004, len: 0, size: 2, burst: INCR, ..Default::default() });
    assert_eq!(r.ws.last().unwrap().strb, 0b0010);
    assert_eq!(r.sub.mem.read_byte(0x2005), 0x77);
    // the lite bridge is not TL-UH: a hint is acknowledged without any AXI traffic
    let (na, nr) = (r.aws.len(), r.ars.len());
    let d = r.op(&[Beat { opcode: A_INTENT, size: 2, address: 0x2000, mask: 0xf, ..Default::default() }], 0, 1);
    assert_eq!((d[0].opcode, d[0].denied, d[0].corrupt), (D_HINT_ACK, false, false));
    assert_eq!((r.aws.len(), r.ars.len()), (na, nr));
}

#[test]
fn tl_errors_become_denied_and_corrupt_and_do_not_leak_into_the_next_operation() {
    for resp in [SLVERR, DECERR] {
        let mut r = RigT::new(Level::Uh, 8, false, None, vec![AxiErr { lo: 0x3000, hi: 0x3100, resp, read: true, write: true, beat: None }]);
        fill(&mut r.sub, 0x3100, 0x100);
        // a failing Get: AccessAckData, denied and corrupt, zero data
        let d = r.get(0x3010, 3);
        assert_eq!((d[0].opcode, d[0].denied, d[0].corrupt, d[0].data.clone()), (D_ACCESS_ACK_DATA, true, true, vec![0; 8]));
        // the next, good, Get is clean
        let d = r.get(0x3110, 3);
        assert_eq!((d[0].denied, d[0].corrupt), (false, false));
        assert_eq!(d[0].data[0], mem_byte(0x3110));
        // a failing burst Get: every beat denied / corrupt
        let d = r.get(0x3040, 5);
        assert_eq!(d.len(), 4);
        assert!(d.iter().all(|b| b.denied && b.corrupt && b.data == vec![0; 8]));
        // a failing Put: AccessAck denied (no corrupt flag), and a following good put is clean
        let ack = r.put(0x3020, 3, 0xff, &pat(8, 4));
        assert_eq!((ack.opcode, ack.denied, ack.corrupt), (D_ACCESS_ACK, true, false));
        let ack = r.put(0x3120, 3, 0xff, &pat(8, 5));
        assert_eq!((ack.denied, ack.corrupt), (false, false));
    }
    // EXOKAY is not an error
    let mut r = RigT::new(Level::Uh, 8, false, None, vec![AxiErr { lo: 0x3000, hi: 0x3100, resp: 1, read: true, write: true, beat: None }]);
    let d = r.get(0x3010, 3);
    assert!(!d[0].denied);
    let ack = r.put(0x3020, 3, 0xff, &pat(8, 4));
    assert!(!ack.denied);
}

fn atomic_ref(arith: bool, param: u8, size: u8, old: u64, opd: u64) -> u64 {
    let bits = 8u32 << size;
    let mask = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let sx = |v: u64| -> i64 {
        let s = 64 - bits;
        ((v << s) as i64) >> s
    };
    let (old, opd) = (old & mask, opd & mask);
    let r = if arith {
        match param {
            ARITH_MIN => if sx(old) <= sx(opd) { old } else { opd },
            ARITH_MAX => if sx(old) >= sx(opd) { old } else { opd },
            ARITH_MINU => old.min(opd),
            ARITH_MAXU => old.max(opd),
            _ => old.wrapping_add(opd),
        }
    } else {
        match param {
            LOGIC_XOR => old ^ opd,
            LOGIC_OR => old | opd,
            LOGIC_AND => old & opd,
            _ => opd,
        }
    };
    r & mask
}

fn le(v: u64, n: usize) -> Vec<u8> {
    v.to_le_bytes()[..n].to_vec()
}

#[test]
fn tl_atomics_as_axi5_atomics_and_as_read_modify_write() {
    for axi5 in [true, false] {
        let mut r = RigT::new(Level::Uh, 8, false, Some(axi5), Vec::new());
        let mut n_ops = 0u64;
        for (arith, params) in [(true, vec![ARITH_MIN, ARITH_MAX, ARITH_MINU, ARITH_MAXU, ARITH_ADD]), (false, vec![LOGIC_XOR, LOGIC_OR, LOGIC_AND, LOGIC_SWAP])] {
            for param in params {
                for size in 0u8..=3 {
                    for (k, (old, opd)) in [(0x8070_6050_4030_2010u64, 0x0102_0304_0506_0708u64), (0x00ff_00ff_00ff_0080, 0xffff_ffff_ffff_ff7f), (0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0001)].into_iter().enumerate() {
                        let base = 0x4000 + (n_ops % 8) * 0x20;
                        let addr = base + (u64::from(k as u8) * (1u64 << size)) % 8 / (1u64 << size) * (1u64 << size);
                        let n = 1usize << size;
                        let off = (addr & 7) as usize;
                        // memory holds the old value at the operand's bytes; the surrounding bytes must be untouched
                        for b in 0..8u64 {
                            r.sub.mem.write_byte(base + b, 0xa0 + b as u8);
                        }
                        r.sub.mem.write(addr, &le(old, n));
                        let mut data = vec![0u8; 8];
                        data[off..off + n].copy_from_slice(&le(opd, n));
                        let mask = ((1u128 << n) - 1) << off;
                        let beat = Beat { opcode: if arith { A_ARITH } else { A_LOGIC }, param, size, source: 3, address: addr, mask, data, ..Default::default() };
                        let nb = r.sub.mem.read(base, 8);
                        let d = r.op(&[beat], 0, 1);
                        assert_eq!((d[0].opcode, d[0].size, d[0].source, d[0].denied, d[0].corrupt), (D_ACCESS_ACK_DATA, size, 3, false, false), "axi5 {axi5} arith {arith} p{param} s{size}");
                        assert_eq!(d[0].data[off..off + n], le(old, n)[..], "old value: axi5 {axi5} arith {arith} p{param} s{size} k{k}");
                        let want = atomic_ref(arith, param, size, old, opd);
                        let mut exp = nb.clone();
                        exp[off..off + n].copy_from_slice(&le(want, n));
                        assert_eq!(r.sub.mem.read(base, 8), exp, "new value: axi5 {axi5} arith {arith} p{param} s{size} k{k}");
                        n_ops += 1;
                    }
                }
            }
        }
        assert_eq!(r.br.atomics, n_ops);
        assert_eq!(r.br.transfers, n_ops);
        if axi5 {
            // AXI5: one AW (with the atomic code) and one W per atomic, one R, no AR
            assert_eq!((r.aws.len() as u64, r.ars.len()), (n_ops, 0));
            // the operator codes
            let mut r2 = RigT::new(Level::Uh, 8, false, Some(true), Vec::new());
            for (arith, param, atop) in [(true, ARITH_ADD, Atop::Load { op: AtomicOp::Add, big: false }), (true, ARITH_MIN, Atop::Load { op: AtomicOp::Smin, big: false }), (true, ARITH_MAX, Atop::Load { op: AtomicOp::Smax, big: false }), (true, ARITH_MINU, Atop::Load { op: AtomicOp::Umin, big: false }), (true, ARITH_MAXU, Atop::Load { op: AtomicOp::Umax, big: false }), (false, LOGIC_XOR, Atop::Load { op: AtomicOp::Eor, big: false }), (false, LOGIC_OR, Atop::Load { op: AtomicOp::Set, big: false }), (false, LOGIC_AND, Atop::Load { op: AtomicOp::Clr, big: false }), (false, LOGIC_SWAP, Atop::Swap)] {
                let beat = Beat { opcode: if arith { A_ARITH } else { A_LOGIC }, param, size: 2, address: 0x4100, mask: 0xf, data: vec![1, 2, 3, 4, 0, 0, 0, 0], ..Default::default() };
                r2.op(&[beat], 0, 1);
                assert_eq!(r2.aws.last().unwrap().atop, encode_atop(atop), "param {param} arith {arith}");
            }
            // AND is CLR of the inverted operand: the operand bytes of the write are inverted, other lanes are not
            let mut r3 = RigT::new(Level::Uh, 8, false, Some(true), Vec::new());
            let beat = Beat { opcode: A_LOGIC, param: LOGIC_AND, size: 1, address: 0x4102, mask: 0b0000_1100, data: vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88], ..Default::default() };
            r3.op(&[beat], 0, 1);
            assert_eq!(r3.ws[0].data, vec![0x11, 0x22, !0x33, !0x44, 0x55, 0x66, 0x77, 0x88]);
            assert_eq!(r3.ws[0].strb, 0b0000_1100);
        } else {
            // read-modify-write: a narrow AR of the operand's size, then an AW of the same size
            assert_eq!((r.aws.len() as u64, r.ars.len() as u64), (n_ops, n_ops));
            assert!(r.aws.iter().chain(&r.ars).all(|q| q.len == 0 && q.atop == 0));
        }
    }
}

#[test]
fn tl_default_bridge_carries_atomics_out_as_read_modify_write() {
    // `TlToAxi::new` without `with_axi5_atomics`: the AXI4 subordinate has no atomics
    let cfg = TlCfg::new(Level::Uh, 4);
    let mut br = TlToAxi::new(cfg.clone(), false);
    let mut sub = Subordinate::new(SubCfg::new(AxiCfg::axi4(4)));
    sub.mem.write(0x100, &[1, 0, 0, 0]);
    let beat = Beat { opcode: A_ARITH, param: ARITH_ADD, size: 2, address: 0x100, mask: 0xf, data: vec![5, 0, 0, 0], ..Default::default() };
    let mut seen = Vec::new();
    let mut taken = false;
    for _ in 0..200 {
        let m = MOut { a: Out { valid: !taken, beat: beat.clone() }, d_ready: true, ..Default::default() };
        taken |= !taken && br.out.a_ready;
        let b = sub.sig.clone();
        let a = br.axi.clone();
        if a.arvalid && b.arready {
            seen.push("ar");
        }
        if a.awvalid && b.awready {
            seen.push("aw");
        }
        let d = br.out.d.clone();
        br.clock(false, &m, &b);
        sub.clock(true, &a);
        if d.valid {
            assert_eq!(d.beat.data, vec![1, 0, 0, 0]);
        }
    }
    assert_eq!(seen, vec!["ar", "aw"]);
    assert_eq!(sub.mem.read(0x100, 4), vec![6, 0, 0, 0]);
}

#[test]
fn tl_atomic_strobes_are_the_mask_restricted_to_the_active_lanes() {
    for axi5 in [true, false] {
        let mut r = RigT::new(Level::Uh, 8, false, Some(axi5), Vec::new());
        // a 2-byte atomic at offset 2 whose mask names every lane: only lanes 2 and 3 go out as strobes
        let beat = Beat { opcode: A_ARITH, param: ARITH_ADD, size: 1, address: 0x4002, mask: 0xff, data: vec![0, 0, 5, 0, 0, 0, 0, 0], ..Default::default() };
        r.op(&[beat], 0, 1);
        assert_eq!(r.ws.last().unwrap().strb, 0b0000_1100, "axi5 {axi5}");
    }
}

#[test]
fn tl_atomics_that_cannot_be_carried_out_are_denied_without_axi_traffic() {
    // lite, wider than the bus, wider than 8 bytes
    for (level, w, lite, size) in [(Level::Uh, 4usize, true, 2u8), (Level::Uh, 4, false, 3), (Level::Uh, 16, false, 4), (Level::Uh, 8, true, 3)] {
        let mut r = RigT::new(level, w, lite, Some(false), Vec::new());
        let n = r.cfg.beats(size, true) as usize;
        let beats: Vec<Beat> = (0..n).map(|_| Beat { opcode: A_ARITH, param: ARITH_ADD, size, source: 2, address: 0, mask: r.cfg.mask_all(), data: vec![1; w], ..Default::default() }).collect();
        let d = r.op(&beats, 0, 1);
        assert_eq!((d[0].opcode, d[0].denied, d[0].corrupt, d[0].source, d[0].data.clone()), (D_ACCESS_ACK_DATA, true, true, 2, vec![0; w]), "{w} lite {lite} size {size}");
        assert_eq!((r.aws.len(), r.ars.len(), r.br.atomics), (0, 0, 0));
    }
    // the widest atomic that is carried out: 8 bytes on a 16-byte bus, and exactly the bus width
    for (w, size) in [(16usize, 3u8), (8, 3), (4, 2)] {
        let mut r = RigT::new(Level::Uh, w, false, Some(false), Vec::new());
        let beat = Beat { opcode: A_ARITH, param: ARITH_ADD, size, address: 0, mask: r.cfg.active(0, size), data: vec![1; w], ..Default::default() };
        let d = r.op(&[beat], 0, 1);
        assert!(!d[0].denied, "w {w} size {size}");
        assert_eq!(r.br.atomics, 1);
    }
}

#[test]
fn tl_messages_the_bridge_does_not_serve_are_denied_and_corrupt() {
    // a TL-C Acquire on a TL-UH / TL-UL bridge: no AXI traffic, AccessAckData denied + corrupt with zero data
    for op in [A_ACQUIRE_BLOCK, A_ACQUIRE_PERM] {
        let mut r = RigT::new(Level::Uh, 8, false, None, Vec::new());
        let beat = Beat { opcode: op, param: GROW_NTOB, size: 6, source: 9, address: 0x1000, mask: 0xff, data: vec![0; 8], ..Default::default() };
        let d = r.op(&[beat], 0, 1);
        assert_eq!((d[0].opcode, d[0].source, d[0].size, d[0].denied, d[0].corrupt, d[0].data.clone()), (D_ACCESS_ACK_DATA, 9, 6, true, true, vec![0; 8]));
        assert_eq!((r.aws.len(), r.ars.len()), (0, 0));
        // and the bridge goes on working
        let d = r.get(0x1000, 3);
        assert!(!d[0].denied);
    }
}

#[test]
fn tl_atomic_errors() {
    let e = |lo, hi, read, write| AxiErr { lo, hi, resp: SLVERR, read, write, beat: None };
    for axi5 in [true, false] {
        // read error (RMW: no write follows; AXI5: the whole atomic is denied)
        let mut r = RigT::new(Level::Uh, 8, false, Some(axi5), vec![e(0x5000, 0x5010, true, axi5)]);
        let beat = Beat { opcode: A_ARITH, param: ARITH_ADD, size: 3, address: 0x5000, mask: 0xff, data: vec![1; 8], ..Default::default() };
        let before = r.sub.mem.read(0x5000, 8);
        let d = r.op(std::slice::from_ref(&beat), 0, 1);
        assert_eq!((d[0].denied, d[0].corrupt, d[0].data.clone()), (true, true, vec![0; 8]), "axi5 {axi5}");
        if !axi5 {
            assert_eq!(r.aws.len(), 0, "a failed read issues no write");
            assert_eq!(r.sub.mem.read(0x5000, 8), before);
        }
        assert_eq!((r.br.transfers, r.br.atomics), (1, 1), "a failed atomic counts as one finished transfer (axi5 {axi5})");
        // the next atomic on good memory works: nothing leaked
        let ok = Beat { address: 0x5100, ..beat.clone() };
        let d = r.op(&[ok], 0, 1);
        assert_eq!((d[0].denied, d[0].corrupt), (false, false), "axi5 {axi5}: clean after an error");
        assert_eq!(r.br.atomics, 2);
        // write error (RMW: B error; AXI5: B error)
        let mut r = RigT::new(Level::Uh, 8, false, Some(axi5), vec![e(0x5000, 0x5010, false, true)]);
        let d = r.op(std::slice::from_ref(&beat), 0, 1);
        assert_eq!((d[0].denied, d[0].corrupt), (true, true), "axi5 {axi5}: B error");
        let d = r.op(&[Beat { address: 0x5100, ..beat }], 0, 1);
        assert!(!d[0].denied);
    }
}

#[test]
fn tl_ready_outputs_d_back_pressure_and_idle() {
    let mut r = RigT::new(Level::Uh, 4, false, None, Vec::new());
    assert!(r.br.idle() && r.br.out.a_ready && r.br.out.c_ready && r.br.out.e_ready);
    // a 4-beat Put: A_READY stays HIGH while the beats are collected, LOW while the AXI transfer and the response run
    let beats: Vec<Beat> = (0..4).map(|k| Beat { opcode: A_PUT_FULL, size: 4, address: 0x100, mask: 0xf, data: pat(4, k), ..Default::default() }).collect();
    for (k, b) in beats.iter().enumerate() {
        r.clock(false, &MOut { a: Out { valid: true, beat: b.clone() }, d_ready: true, ..Default::default() });
        assert_eq!(r.br.out.a_ready, k < 3, "beat {k}");
        assert!(!r.br.idle());
    }
    for _ in 0..40 {
        r.clock(false, &MOut { d_ready: false, ..Default::default() });
        if r.br.out.d.valid {
            break;
        }
    }
    assert!(r.br.out.d.valid && !r.br.out.a_ready && !r.br.idle(), "the D beat waits for D_READY");
    r.clock(false, &MOut { d_ready: true, ..Default::default() });
    r.clock(false, &MOut { d_ready: true, ..Default::default() });
    assert!(r.br.idle() && r.br.out.a_ready);
    // back-pressure on the D beats of a burst Get
    let mut r = RigT::new(Level::Uh, 4, false, None, Vec::new());
    fill(&mut r.sub, 0, 0x100);
    let d = r.get(0x40, 4);
    assert_eq!(d.len(), 4);
    let mut r = RigT::new(Level::Uh, 4, false, None, Vec::new());
    fill(&mut r.sub, 0, 0x100);
    let b = Beat { opcode: A_GET, size: 4, address: 0x40, mask: 0xf, data: vec![0; 4], ..Default::default() };
    let d = r.op(&[b], 2, 4);
    assert_eq!(d.iter().map(|x| x.data.clone()).collect::<Vec<_>>(), (0..4).map(|k| (0..4).map(|i| mem_byte(0x40 + 4 * k + i)).collect::<Vec<u8>>()).collect::<Vec<_>>());
}

#[test]
fn tl_reset_in_every_state() {
    let e = vec![AxiErr { lo: 0x3000, hi: 0x3100, resp: SLVERR, read: true, write: true, beat: None }];
    for stage in 0..6 {
        let mut r = RigT::new(Level::Uh, 8, false, Some(false), e.clone());
        fill(&mut r.sub, 0x3100, 0x100);
        let a = |op: u8, addr: u64, size: u8| Beat { opcode: op, param: 4, size, address: addr, mask: r.cfg.active(addr, size), data: vec![1; 8], ..Default::default() };
        let d_ready = MOut { d_ready: true, ..Default::default() };
        match stage {
            // a Put that fails (B = SLVERR), reset while its denied AccessAck waits on D
            0 => {
                r.clock(false, &MOut { a: Out { valid: true, beat: a(A_PUT_FULL, 0x3000, 3) }, d_ready: false, ..Default::default() });
                for _ in 0..30 {
                    r.clock(false, &MOut { d_ready: false, ..Default::default() });
                }
                assert!(r.br.out.d.valid && r.br.out.d.beat.denied);
            }
            // a read in flight
            1 => {
                r.clock(false, &MOut { a: Out { valid: true, beat: a(A_GET, 0x3100, 3) }, d_ready: true, ..Default::default() });
            }
            // a 2-beat put half collected
            2 => {
                r.clock(false, &MOut { a: Out { valid: true, beat: a(A_PUT_FULL, 0x3100, 4) }, d_ready: true, ..Default::default() });
            }
            // an atomic's read phase failed: reset in the denied response
            3 => {
                r.clock(false, &MOut { a: Out { valid: true, beat: a(A_ARITH, 0x3000, 3) }, d_ready: false, ..Default::default() });
                for _ in 0..30 {
                    r.clock(false, &MOut { d_ready: false, ..Default::default() });
                }
                assert!(r.br.out.d.valid && r.br.out.d.beat.denied);
            }
            // an atomic's read phase in flight
            4 => {
                r.clock(false, &MOut { a: Out { valid: true, beat: a(A_ARITH, 0x3100, 3) }, d_ready: true, ..Default::default() });
            }
            // a Get response pending on D
            _ => {
                r.clock(false, &MOut { a: Out { valid: true, beat: a(A_GET, 0x3100, 3) }, d_ready: false, ..Default::default() });
                for _ in 0..30 {
                    r.clock(false, &MOut { d_ready: false, ..Default::default() });
                }
            }
        }
        assert!(!r.br.idle(), "stage {stage}");
        r.clock(true, &d_ready);
        assert!(r.br.idle(), "stage {stage}");
        assert_eq!(r.br.axi, MgrSig::default(), "stage {stage}");
        assert!(!r.br.out.d.valid, "stage {stage}");
        for _ in 0..40 {
            r.clock(false, &d_ready);
        }
        assert!(!r.br.out.d.valid, "stage {stage}: a stale response appeared");
        // a clean Get after the reset: not denied (the error state of the interrupted operation must not survive), correct data
        let d = r.get(0x3108, 3);
        assert_eq!((d[0].denied, d[0].corrupt), (false, false), "stage {stage}");
        assert_eq!(d[0].data[0], mem_byte(0x3108), "stage {stage}");
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// AXI -> TileLink

#[derive(Clone, Debug, PartialEq, Eq)]
struct Op {
    opcode: u8,
    size: u8,
    address: u64,
    mask: u128,
    data: Vec<Vec<u8>>,
}

struct RigX {
    br: AxiToTl,
    sl: Slave,
    ops: Vec<Op>,
    cfg: TlCfg,
    /// AXI transactions accepted and not yet answered
    outstanding: i32,
}

impl RigX {
    fn new(level: Level, w: usize, lite: bool, denied: Vec<tilelink::master::Win>) -> RigX {
        let cfg = TlCfg::new(level, w);
        let mut sc = SlaveCfg::new(cfg.clone());
        sc.a_ready_pct = 100;
        sc.lat = (1, 1);
        sc.reorder = false;
        sc.gap_pct = 0;
        sc.denied = denied;
        let mut r = RigX { br: AxiToTl::new(cfg.clone(), lite), sl: Slave::new(sc), ops: Vec::new(), cfg, outstanding: 0 };
        r.clock(true, &MgrSig::default());
        r.clock(false, &MgrSig::default());
        r
    }

    fn clock(&mut self, rst: bool, m: &MgrSig) {
        let (om, s) = (self.br.master.out.clone(), self.sl.out.clone());
        if !rst && om.a.valid && s.a_ready {
            let b = &om.a.beat;
            let new = self.ops.last().is_none_or(|o| o.data.len() as u32 == self.cfg.beats(o.size, has_data(Chan::A, o.opcode)));
            if new {
                self.ops.push(Op { opcode: b.opcode, size: b.size, address: b.address, mask: b.mask, data: Vec::new() });
            }
            if has_data(Chan::A, b.opcode) {
                self.ops.last_mut().unwrap().data.push(b.data.clone());
            } else {
                self.ops.last_mut().unwrap().data.push(Vec::new());
            }
        }
        let (aw, ar, b, rl) = (m.awvalid && self.br.axi.awready, m.arvalid && self.br.axi.arready, m.bready && self.br.axi.bvalid, m.rready && self.br.axi.rvalid && self.br.axi.r.last);
        self.br.clock(rst, m, &s);
        self.sl.clock(rst, &om);
        if rst {
            self.outstanding = 0;
        } else {
            // idle() is exactly "no accepted AXI transaction is unanswered"
            self.outstanding += i32::from(aw) + i32::from(ar) - i32::from(b) - i32::from(rl);
            assert_eq!(self.br.idle(), self.outstanding == 0, "idle() against {} outstanding", self.outstanding);
        }
    }

    fn write(&mut self, rq: &Req, data: &[(Vec<u8>, u128)], b_stall: u32) -> (u32, u8) {
        let n = rq.beats() as usize;
        let (mut aw_done, mut wi, mut stall) = (false, 0usize, b_stall);
        for _ in 0..8000 {
            let m = MgrSig { awvalid: !aw_done, aw: rq.clone(), wvalid: wi < n, w: if wi < n { WBeat { data: data[wi].0.clone(), strb: data[wi].1, last: wi + 1 == n, ..Default::default() } } else { WBeat::default() }, bready: !(self.br.axi.bvalid && stall > 0), ..Default::default() };
            if self.br.axi.bvalid && stall > 0 {
                stall -= 1;
                let held = self.br.axi.b.clone();
                self.clock(false, &m);
                assert_eq!(self.br.axi.b, held, "B held while BREADY is LOW");
                continue;
            }
            if m.awvalid && self.br.axi.awready {
                aw_done = true;
            }
            if m.wvalid && self.br.axi.wready {
                wi += 1;
            }
            let done = self.br.axi.bvalid && m.bready;
            let resp = (self.br.axi.b.id, self.br.axi.b.resp);
            self.clock(false, &m);
            if done {
                for _ in 0..10 {
                    self.clock(false, &MgrSig::default());
                }
                return resp;
            }
        }
        panic!("write did not finish");
    }

    fn read(&mut self, rq: &Req, r_stall: u32) -> Vec<RBeat> {
        let mut out = Vec::new();
        let (mut ar_done, mut stall) = (false, 0u32);
        for _ in 0..8000 {
            let rv = self.br.axi.rvalid;
            let m = MgrSig { arvalid: !ar_done, ar: rq.clone(), rready: !(rv && stall > 0), ..Default::default() };
            if rv && stall > 0 {
                stall -= 1;
                let held = self.br.axi.r.clone();
                self.clock(false, &m);
                assert_eq!(self.br.axi.r, held, "R held while RREADY is LOW");
                continue;
            }
            if m.arvalid && self.br.axi.arready {
                ar_done = true;
            }
            let got = if rv { Some(self.br.axi.r.clone()) } else { None };
            self.clock(false, &m);
            if let Some(b) = got {
                let last = b.last;
                out.push(b);
                stall = r_stall;
                if last {
                    for _ in 0..10 {
                        self.clock(false, &MgrSig::default());
                    }
                    return out;
                }
            }
        }
        panic!("read did not finish");
    }
}

fn req(id: u32, addr: u64, len: u8, size: u8, burst: u8) -> Req {
    Req { id, addr, len, size, burst, ..Default::default() }
}

fn words(w: usize, n: usize, strb: u128) -> Vec<(Vec<u8>, u128)> {
    (0..n as u64).map(|k| (pat(w, k + 1), strb)).collect()
}

fn shape(r: &RigX) -> Vec<(u8, u8, u64)> {
    r.ops.iter().map(|o| (o.opcode, o.size, o.address)).collect()
}

#[test]
fn axi_incr_bursts_are_split_greedily_into_aligned_power_of_two_tl_operations() {
    // (bus bytes, start, beats, expected (size, address)); writes use PutFull, reads Get
    type Case = (usize, u64, usize, Vec<(u8, u64)>);
    let cases: Vec<Case> = vec![
        (8, 0x1000, 16, vec![(6, 0x1000), (6, 0x1040)]),
        (8, 0x1008, 16, vec![(3, 0x1008), (4, 0x1010), (5, 0x1020), (6, 0x1040), (3, 0x1080)]),
        (8, 0x1000, 1, vec![(3, 0x1000)]),
        (8, 0x1000, 2, vec![(4, 0x1000)]),
        (8, 0x1000, 3, vec![(4, 0x1000), (3, 0x1010)]),
        (8, 0x1010, 7, vec![(4, 0x1010), (5, 0x1020)].into_iter().chain([(3, 0x1040)]).collect()),
        (4, 0x2004, 5, vec![(2, 0x2004), (3, 0x2008), (3, 0x2010)]),
        (4, 0x2000, 8, vec![(5, 0x2000)]),
        (16, 0x4000, 12, vec![(6, 0x4000), (6, 0x4040), (6, 0x4080)]),
        (16, 0x4010, 1, vec![(4, 0x4010)]),
    ];
    for (w, start, n, want) in cases {
        let mut r = RigX::new(Level::Uh, w, false, Vec::new());
        for a in 0..0x6000u64 {
            r.sl.mem.write_byte(a, (a as u8) ^ 0x35);
        }
        let got = r.read(&req(2, start, n as u8 - 1, w.trailing_zeros() as u8, INCR), 0);
        assert_eq!(got.len(), n);
        assert_eq!(shape(&r), want.iter().map(|&(s, a)| (A_GET, s, a)).collect::<Vec<_>>(), "read w {w} start {start:#x} n {n}");
        assert!(r.ops.iter().all(|o| o.mask == r.cfg.active(o.address, o.size)));
        for (i, b) in got.iter().enumerate() {
            assert_eq!((b.id, b.resp, b.last), (2, 0, i + 1 == n));
            assert_eq!(b.data, (0..w as u64).map(|l| ((start + (i * w) as u64 + l) as u8) ^ 0x35).collect::<Vec<_>>(), "w {w} beat {i}");
        }
        assert_eq!((r.br.reads, r.br.ops), (1, want.len() as u64));
        // the write of the same shape
        let mut r = RigX::new(Level::Uh, w, false, Vec::new());
        let d = words(w, n, r.cfg.mask_all());
        assert_eq!(r.write(&req(3, start, n as u8 - 1, w.trailing_zeros() as u8, INCR), &d, 0), (3, 0));
        assert_eq!(shape(&r), want.iter().map(|&(s, a)| (A_PUT_FULL, s, a)).collect::<Vec<_>>(), "write w {w} start {start:#x} n {n}");
        for (i, (dd, _)) in d.iter().enumerate() {
            assert_eq!(r.sl.mem.read(start + (i * w) as u64, w), *dd, "w {w} beat {i}");
        }
        assert_eq!((r.br.writes, r.br.ops), (1, want.len() as u64));
    }
    // TL-UL and AXI4-Lite: one bus word per operation
    for (level, lite) in [(Level::Ul, false), (Level::Ul, true), (Level::Uh, true)] {
        let mut r = RigX::new(level, 8, lite, Vec::new());
        let n = if lite { 1 } else { 4 };
        r.write(&req(0, 0x100, n as u8 - 1, 3, INCR), &words(8, n, 0xff), 0);
        assert_eq!(shape(&r), (0..n as u64).map(|i| (A_PUT_FULL, 3, 0x100 + 8 * i)).collect::<Vec<_>>(), "{level:?} lite {lite}");
    }
}

#[test]
fn axi_one_byte_bus_splits_at_every_alignment() {
    // a 1-byte bus: operations are 1, 2, 4 .. bytes, naturally aligned, never longer than what is left
    for (start, n, want) in [(0x101u64, 1usize, vec![(0u8, 0x101u64)]), (0x101, 5, vec![(0, 0x101), (1, 0x102), (1, 0x104)]), (0x100, 3, vec![(1, 0x100), (0, 0x102)]), (0x103, 2, vec![(0, 0x103), (0, 0x104)]), (0x100, 8, vec![(3, 0x100)])] {
        let mut r = RigX::new(Level::Uh, 1, false, Vec::new());
        r.read(&req(0, start, n as u8 - 1, 0, INCR), 0);
        assert_eq!(shape(&r), want.iter().map(|&(s, a)| (A_GET, s, a)).collect::<Vec<_>>(), "start {start:#x} n {n}");
    }
}

#[test]
fn axi_partial_strobes_make_put_partial_with_the_mask_of_the_active_lanes() {
    let mut r = RigX::new(Level::Uh, 8, false, Vec::new());
    let d: Vec<(Vec<u8>, u128)> = vec![(pat(8, 1), 0xff), (pat(8, 2), 0x0f), (pat(8, 3), 0xff), (pat(8, 4), 0xff)];
    r.write(&req(0, 0x200, 3, 3, INCR), &d, 0);
    // a beat with a missing strobe breaks the full-mask run: the whole operation containing it is PutPartial
    assert!(r.ops.iter().any(|o| o.opcode == A_PUT_PARTIAL));
    let covered: u64 = r.ops.iter().map(|o| 1u64 << o.size).sum();
    assert_eq!(covered, 32);
    for o in &r.ops {
        let n = r.cfg.beats(o.size, true) as usize;
        assert_eq!(o.data.len(), n);
        let full = o.mask == r.cfg.active(o.address, o.size);
        assert_eq!(o.opcode, if full && o.data.len() == n && o.size >= 3 && d[((o.address - 0x200) / 8) as usize..][..n].iter().all(|b| b.1 == 0xff) { A_PUT_FULL } else { A_PUT_PARTIAL }, "{o:?}");
    }
    assert_eq!(r.sl.mem.read(0x208, 8).iter().zip(pat(8, 2)).map(|(a, b)| (*a, b)).take(4).map(|(a, b)| a == b).collect::<Vec<_>>(), vec![true; 4]);
    assert_eq!(&r.sl.mem.read(0x20c, 4), &vec![0; 4], "the lanes without a strobe are not written");
}

#[test]
fn axi_fixed_wrap_narrow_and_unaligned_beats_are_bridged_one_operation_per_beat() {
    let mut r = RigX::new(Level::Uh, 8, false, Vec::new());
    for a in 0..0x400u64 {
        r.sl.mem.write_byte(a, (a as u8) ^ 0x35);
    }
    // FIXED read, 3 beats: three Gets of the same word
    r.read(&req(0, 0x108, 2, 3, FIXED), 0);
    assert_eq!(shape(&r), vec![(A_GET, 3, 0x108); 3]);
    // WRAP 4 of full words at 0x110: the wrapped word order 0x110, 0x118, 0x100, 0x108
    r.ops.clear();
    r.read(&req(0, 0x110, 3, 3, WRAP), 0);
    assert_eq!(shape(&r), vec![(A_GET, 3, 0x110), (A_GET, 3, 0x118), (A_GET, 3, 0x100), (A_GET, 3, 0x108)]);
    // an unaligned INCR start: the first beat's word is the word of the address
    r.ops.clear();
    r.read(&req(0, 0x105, 2, 3, INCR), 0);
    assert_eq!(shape(&r), vec![(A_GET, 3, 0x100), (A_GET, 3, 0x108), (A_GET, 3, 0x110)]);
    // narrow beats (2 bytes): Gets of the whole word, mask = every active lane
    r.ops.clear();
    r.read(&req(0, 0x102, 3, 1, INCR), 0);
    assert_eq!(shape(&r), vec![(A_GET, 3, 0x100), (A_GET, 3, 0x100), (A_GET, 3, 0x100), (A_GET, 3, 0x108)]);
    assert!(r.ops.iter().all(|o| o.mask == 0xff));
    // narrow writes: PutPartial with the beat's strobes; a full-strobe beat is PutFull
    let mut r = RigX::new(Level::Uh, 8, false, Vec::new());
    let d: Vec<(Vec<u8>, u128)> = vec![(vec![1, 2, 3, 4, 5, 6, 7, 8], 0b0000_1100), (vec![9, 10, 11, 12, 13, 14, 15, 16], 0xff), (vec![17; 8], 0b0011_0000)];
    r.write(&req(0, 0x102, 2, 1, INCR), &d, 0);
    assert_eq!(r.ops.iter().map(|o| (o.opcode, o.mask)).collect::<Vec<_>>(), vec![(A_PUT_PARTIAL, 0b0000_1100), (A_PUT_FULL, 0xff), (A_PUT_PARTIAL, 0b0011_0000)]);
}

#[test]
fn axi_tl_errors_become_slverr_with_zero_data() {
    use tilelink::master::Win;
    let den = vec![Win { lo: 0x100, hi: 0x140 }];
    let mut r = RigX::new(Level::Uh, 8, false, den.clone());
    for a in 0..0x400u64 {
        r.sl.mem.write_byte(a, 0x66);
    }
    let got = r.read(&req(4, 0x100, 3, 3, INCR), 0);
    assert!(got.iter().all(|b| b.resp == SLVERR && b.data == vec![0; 8] && b.id == 4), "{got:?}");
    let got = r.read(&req(4, 0x200, 3, 3, INCR), 0);
    assert!(got.iter().all(|b| b.resp == 0 && b.data == vec![0x66; 8]));
    assert_eq!(r.write(&req(5, 0x108, 1, 3, INCR), &words(8, 2, 0xff), 0), (5, SLVERR));
    assert_eq!(r.write(&req(5, 0x208, 1, 3, INCR), &words(8, 2, 0xff), 0), (5, 0));
    // a transaction of two operations of which only the second is denied is denied as a whole
    let mut r = RigX::new(Level::Uh, 8, false, vec![Win { lo: 0x1040, hi: 0x1080 }]);
    let got = r.read(&req(1, 0x1000, 15, 3, INCR), 0);
    assert_eq!(got.len(), 16);
    assert!(got.iter().all(|b| b.resp == SLVERR && b.data == vec![0; 8]), "every beat of a transaction with a denied chunk");
}

#[test]
fn axi_back_pressure_buffer_limit_idle_and_reset() {
    for stall in [1u32, 3] {
        let mut r = RigX::new(Level::Uh, 8, false, Vec::new());
        assert_eq!(r.write(&req(2, 0x40, 1, 3, INCR), &words(8, 2, 0xff), stall), (2, 0));
        assert_eq!(r.read(&req(3, 0x40, 3, 3, INCR), stall).len(), 4);
    }
    let mut r = RigX::new(Level::Uh, 8, false, Vec::new());
    let beat = WBeat { data: vec![1; 8], strb: 0xff, last: false, ..Default::default() };
    let mut accepted = 0;
    for _ in 0..400 {
        if r.br.axi.wready {
            accepted += 1;
        }
        r.clock(false, &MgrSig { wvalid: true, w: beat.clone(), ..Default::default() });
    }
    assert_eq!(accepted, 300);
    assert!(!r.br.axi.wready);
    // idle(): AW held, AR running, B pending, R pending
    let mut r = RigX::new(Level::Uh, 8, false, Vec::new());
    assert!(r.br.idle());
    r.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x40, 0, 3, INCR), ..Default::default() });
    assert!(!r.br.idle() && !r.br.axi.awready);
    let mut r = RigX::new(Level::Uh, 8, false, Vec::new());
    r.clock(false, &MgrSig { arvalid: true, ar: req(1, 0x40, 0, 3, INCR), ..Default::default() });
    assert!(!r.br.idle());
    for _ in 0..60 {
        r.clock(false, &MgrSig { bready: true, ..Default::default() });
    }
    assert!(r.br.axi.rvalid && !r.br.idle(), "R is released by RREADY, not by BREADY");
    r.clock(false, &MgrSig { rready: true, ..Default::default() });
    for _ in 0..6 {
        r.clock(false, &MgrSig::default());
    }
    assert!(r.br.idle());
    let mut r = RigX::new(Level::Uh, 8, false, Vec::new());
    r.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x40, 0, 3, INCR), wvalid: true, w: WBeat { data: vec![1; 8], strb: 0xff, last: true, ..Default::default() }, ..Default::default() });
    for _ in 0..60 {
        r.clock(false, &MgrSig { rready: true, ..Default::default() });
    }
    assert!(r.br.axi.bvalid && !r.br.idle(), "B is released by BREADY, not by RREADY");
    r.clock(false, &MgrSig { bready: true, ..Default::default() });
    for _ in 0..6 {
        r.clock(false, &MgrSig::default());
    }
    assert!(r.br.idle());
}

#[test]
fn axi_reset_in_every_state_discards_everything_including_the_master_state() {
    for stage in 0..5 {
        let mut r = RigX::new(Level::Uh, 8, false, Vec::new());
        for a in 0..0x400u64 {
            r.sl.mem.write_byte(a, (a as u8) ^ 0x35);
        }
        match stage {
            // a read whose TileLink responses have not all arrived
            0 => {
                r.clock(false, &MgrSig { arvalid: true, ar: req(1, 0x100, 15, 3, INCR), ..Default::default() });
                // until a first response beat of the 8-beat operation has been taken, and one more cycle
                let mut seen = 0;
                for _ in 0..200 {
                    if r.sl.out.d.valid {
                        seen += 1;
                    }
                    r.clock(false, &MgrSig { rready: false, ..Default::default() });
                    if seen >= 2 {
                        break;
                    }
                }
                assert!(seen >= 2, "no response beat arrived");
            }
            // a write of several operations, the first in flight
            1 => {
                r.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x108, 15, 3, INCR), ..Default::default() });
                for i in 0..16 {
                    r.clock(false, &MgrSig { wvalid: true, w: WBeat { data: pat(8, i), strb: 0xff, last: i == 15, ..Default::default() }, ..Default::default() });
                }
                for _ in 0..3 {
                    r.clock(false, &MgrSig::default());
                }
            }
            // a response pending on R / B
            2 => {
                r.clock(false, &MgrSig { arvalid: true, ar: req(1, 0x100, 1, 3, INCR), ..Default::default() });
                for _ in 0..60 {
                    r.clock(false, &MgrSig::default());
                }
            }
            3 => {
                r.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x100, 0, 3, INCR), wvalid: true, w: WBeat { data: pat(8, 1), strb: 0xff, last: true, ..Default::default() }, ..Default::default() });
                for _ in 0..60 {
                    r.clock(false, &MgrSig::default());
                }
            }
            // AW alone
            _ => r.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x100, 3, 3, INCR), ..Default::default() }),
        }
        assert!(!r.br.idle(), "stage {stage}");
        r.clock(true, &MgrSig::default());
        assert_eq!(r.br.axi, SubSig::default(), "stage {stage}");
        for _ in 0..60 {
            r.clock(false, &MgrSig::default());
        }
        assert!(r.br.idle(), "stage {stage}: the TileLink master never became idle again");
        assert!(!r.br.axi.rvalid && !r.br.axi.bvalid, "stage {stage}");
        // a fresh read works and issues exactly its own operation
        let before = r.ops.len();
        let got = r.read(&req(7, 0x208, 0, 3, INCR), 0);
        assert_eq!(got.len(), 1, "stage {stage}");
        assert_eq!(got[0].data, (0..8u64).map(|l| ((0x208 + l) as u8) ^ 0x35).collect::<Vec<_>>(), "stage {stage}");
        assert_eq!(shape(&r)[before..], [(A_GET, 3, 0x208)], "stage {stage}");
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the scripted TileLink master

#[test]
fn script_master_reports_results_flags_and_idle() {
    use tilelink::bridge::{ScriptMaster, ScriptOp};
    let beat = |a: u64| Beat { opcode: A_GET, size: 2, address: a, mask: 0xf, data: vec![0; 4], ..Default::default() };
    let mut m = ScriptMaster::new();
    assert!(m.idle());
    assert!(m.out.d_ready && m.out.b_ready);
    m.push(ScriptOp { beats: vec![beat(0x10)], n_resp: 2 });
    assert!(!m.idle(), "an operation is queued");
    let ready = SOut { a_ready: true, ..Default::default() };
    m.clock(false, &ready);
    assert!(m.out.a.valid && m.out.a.beat.address == 0x10 && !m.idle());
    // the A beat is taken: the master now waits for its two responses with nothing queued and nothing on A
    m.clock(false, &ready);
    assert!(!m.out.a.valid);
    assert!(!m.idle(), "two responses are still expected");
    let d = |data: u8, denied: bool, corrupt: bool| SOut { d: Out { valid: true, beat: Beat { opcode: D_ACCESS_ACK_DATA, size: 2, data: vec![data; 4], denied, corrupt, ..Default::default() } }, a_ready: true, ..Default::default() };
    m.clock(false, &d(1, false, false));
    assert!(!m.idle() && m.results.is_empty(), "one response of two");
    m.clock(false, &d(2, true, false));
    assert!(m.idle());
    let r = m.results.pop_front().expect("a result");
    assert_eq!((r.denied, r.corrupt, r.data.clone()), (true, false, vec![vec![1; 4], vec![2; 4]]));
    assert!(m.out.d_ready && m.out.b_ready);
    // a corrupt flag alone
    m.push(ScriptOp { beats: vec![beat(0x20)], n_resp: 1 });
    m.clock(false, &ready);
    m.clock(false, &ready);
    m.clock(false, &d(3, false, true));
    let r = m.results.pop_front().expect("a result");
    assert_eq!((r.denied, r.corrupt), (false, true));
    // a response nobody waits for is dropped
    m.clock(false, &d(9, true, true));
    assert!(m.results.is_empty() && m.idle());
    // the ready flags are reset-HIGH too, and a reset clears a half-done operation
    m.push(ScriptOp { beats: vec![beat(0x30), beat(0x31)], n_resp: 1 });
    m.clock(false, &ready);
    m.clock(true, &ready);
    assert!(m.idle() && !m.out.a.valid && m.out.d_ready && m.out.b_ready);
    // an unread result does not survive a reset
    m.push(ScriptOp { beats: vec![beat(0x40)], n_resp: 1 });
    m.clock(false, &ready);
    m.clock(false, &ready);
    m.clock(false, &d(4, false, false));
    assert_eq!(m.results.len(), 1);
    m.clock(true, &ready);
    assert!(m.results.is_empty());
}
