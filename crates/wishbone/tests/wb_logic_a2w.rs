// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the AXI4 -> Wishbone bridge (`wishbone::bridge::AxiToWb`): the Wishbone beats (address, SEL, DAT, CTI, BTE) of each AXI burst kind
//! against hand-derived expectations of the rules in the module documentation (B4 4.1 Table 4-2 / 4-3, RULE 4.35 / 4.40), the AXI responses, back-pressure on B / R,
//! the W-before-AW buffer limit, `idle()` against the transaction state and a reset in every state.

use amba::types::{Cfg as AxiCfg, MgrSig, Req, SLVERR, SubSig, WBeat};
use wishbone::bridge::AxiToWb;
use wishbone::slave::{Slave, SlaveCfg};
use wishbone::*;

const FIXED: u8 = 0;
const INCR: u8 = 1;
const WRAP: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    adr: u64,
    we: bool,
    sel: u8,
    dat: u64,
    cti: u8,
    bte: u8,
    err: bool,
}

struct Rig {
    br: AxiToWb,
    sl: Slave,
    beats: Vec<Seen>,
    cyc: usize,
    pipelined: bool,
}

fn mkcfg(db: usize, cti: bool, pipelined: bool) -> WbCfg {
    WbCfg { cti, pipelined, ..WbCfg::new(db) }
}

impl Rig {
    fn new(cfg: WbCfg, err: Vec<wishbone::master::ErrWin>) -> Rig {
        let mut sc = SlaveCfg::new(cfg.clone());
        sc.waits = (0, 0);
        sc.antic_skip_pct = 0;
        sc.stall_pct = 0;
        sc.err = err;
        let mut r = Rig { pipelined: cfg.pipelined, br: AxiToWb::new(cfg, 1), sl: Slave::new(sc), beats: Vec::new(), cyc: 0 };
        for _ in 0..3 {
            r.clock(true, &MgrSig::default());
        }
        r.clock(false, &MgrSig::default());
        r
    }

    fn clock(&mut self, rst: bool, m: &MgrSig) {
        let (wm, s) = (self.br.master.sig.clone(), self.sl.sig.clone());
        // standard mode: a beat ends when STB meets a termination; pipelined: a request is taken when STB meets no STALL
        let taken = if self.pipelined { wm.cyc && wm.stb && !s.stall } else { wm.cyc && wm.stb && s.term() };
        if !rst && taken {
            self.beats.push(Seen { adr: wm.adr, we: wm.we, sel: wm.sel, dat: wm.dat, cti: wm.cti, bte: wm.bte, err: s.err });
        }
        self.br.clock(rst, m, &s);
        self.sl.clock(rst, &wm);
        self.cyc += 1;
    }

    /// One write: AW first, then the W beats, B accepted after `b_stall` extra cycles.
    fn write(&mut self, rq: &Req, data: &[(Vec<u8>, u128)], b_stall: u32) -> (u32, u8) {
        let n = rq.beats() as usize;
        let (mut aw_done, mut wi, mut stall) = (false, 0usize, b_stall);
        for _ in 0..5000 {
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
                return resp;
            }
        }
        panic!("write did not finish: {}", self.br.describe());
    }

    fn read(&mut self, rq: &Req, r_stall: u32) -> Vec<amba::types::RBeat> {
        let mut out = Vec::new();
        let (mut ar_done, mut stall) = (false, 0u32);
        for _ in 0..5000 {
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
                    return out;
                }
            }
        }
        panic!("read did not finish: {}", self.br.describe());
    }
}

fn req(id: u32, addr: u64, len: u8, size: u8, burst: u8) -> Req {
    Req { id, addr, len, size, burst, ..Default::default() }
}

fn word(v: u64) -> Vec<u8> {
    v.to_le_bytes()[..4].to_vec()
}

fn data4(n: usize) -> Vec<(Vec<u8>, u128)> {
    (0..n).map(|i| (word(0xa0b0_c000 + i as u64), 0xf)).collect()
}

fn s(adr: u64, we: bool, sel: u8, dat: u64, cti: u8, bte: u8) -> Seen {
    Seen { adr, we, sel, dat, cti, bte, err: false }
}

#[test]
fn a2w_write_bursts_become_wishbone_beats() {
    // INCR, 4 words: incrementing burst, end of burst on the last
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    assert_eq!(r.write(&req(3, 0x100, 3, 2, INCR), &data4(4), 0), (3, 0));
    let want: Vec<Seen> = (0..4).map(|i| s(0x40 + i, true, 0xf, 0xa0b0_c000 + i, if i == 3 { CTI_EOB } else { CTI_INC }, 0)).collect();
    assert_eq!(r.beats, want);
    for i in 0..4u64 {
        assert_eq!(r.sl.mem.read(0x100 + 4 * i, 4), word(0xa0b0_c000 + i));
    }
    // FIXED, 3 beats: constant address burst
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    r.write(&req(0, 0x100, 2, 2, FIXED), &data4(3), 0);
    assert_eq!(r.beats.iter().map(|b| (b.adr, b.cti, b.bte)).collect::<Vec<_>>(), vec![(0x40, CTI_CONST, 0), (0x40, CTI_CONST, 0), (0x40, CTI_EOB, 0)]);
    // WRAP 4 / 8 / 16 full width: the wrapped word order, BTE 01 / 10 / 11 on every beat including the last
    for (n, start, bte) in [(4u64, 0x108u64, 1u8), (8, 0x14, 2), (16, 0x44, 3)] {
        let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
        r.write(&req(0, start, n as u8 - 1, 2, WRAP), &data4(n as usize), 0);
        let w0 = start / 4;
        let win = n;
        let want: Vec<(u64, u8, u8)> = (0..n).map(|i| (w0 / win * win + (w0 + i) % win, if i + 1 == n { CTI_EOB } else { CTI_INC }, bte)).collect();
        assert_eq!(r.beats.iter().map(|b| (b.adr, b.cti, b.bte)).collect::<Vec<_>>(), want, "wrap {n}");
    }
    // WRAP 2 is no Wishbone wrap: two separate end-of-burst beats
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    r.write(&req(0, 0x104, 1, 2, WRAP), &data4(2), 0);
    assert_eq!(r.beats.iter().map(|b| (b.adr, b.cti, b.bte)).collect::<Vec<_>>(), vec![(0x41, CTI_EOB, 0), (0x40, CTI_EOB, 0)]);
    // a wrap whose window is not full width (narrow beats) is not a Wishbone wrap
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    r.write(&req(0, 0x108, 3, 1, WRAP), &[(vec![1, 2, 0, 0], 0x3), (vec![3, 4, 0, 0], 0xc), (vec![5, 6, 0, 0], 0x3), (vec![7, 8, 0, 0], 0xc)], 0);
    assert!(r.beats.iter().all(|b| b.bte == 0));
    // no CTI: classic beats
    let mut r = Rig::new(mkcfg(4, false, false), Vec::new());
    r.write(&req(0, 0x100, 3, 2, INCR), &data4(4), 0);
    assert!(r.beats.iter().all(|b| b.cti == CTI_CLASSIC && b.bte == 0));
    assert_eq!(r.beats.iter().map(|b| b.adr).collect::<Vec<_>>(), vec![0x40, 0x41, 0x42, 0x43]);
    // pipelined: the same beats
    let mut r = Rig::new(mkcfg(4, true, true), Vec::new());
    assert_eq!(r.write(&req(0, 0x100, 3, 2, INCR), &data4(4), 0), (0, 0));
    assert_eq!(r.beats.len(), 4);
}

#[test]
fn a2w_narrow_and_unaligned_beats() {
    // 2-byte beats on a 4-byte bus: the two beats of a word have different SEL: runs of one beat, each its own EOB
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    let d: Vec<(Vec<u8>, u128)> = vec![(vec![1, 2, 0, 0], 0x3), (vec![0, 0, 3, 4], 0xc), (vec![5, 6, 0, 0], 0x3), (vec![0, 0, 7, 8], 0xc)];
    r.write(&req(0, 0x100, 3, 1, INCR), &d, 0);
    assert_eq!(r.beats.iter().map(|b| (b.adr, b.sel, b.cti, b.bte)).collect::<Vec<_>>(), vec![(0x40, 0x3, CTI_EOB, 0), (0x40, 0xc, CTI_EOB, 0), (0x41, 0x3, CTI_EOB, 0), (0x41, 0xc, CTI_EOB, 0)]);
    assert_eq!(r.sl.mem.read(0x100, 8), vec![1, 2, 3, 4, 5, 6, 7, 8]);
    // byte beats FIXED on one lane: same word, same SEL: constant address burst
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    let d: Vec<(Vec<u8>, u128)> = (0..3).map(|i| (vec![0, 0x10 + i, 0, 0], 0x2)).collect();
    r.write(&req(0, 0x101, 2, 0, FIXED), &d, 0);
    assert_eq!(r.beats.iter().map(|b| (b.adr, b.sel, b.cti)).collect::<Vec<_>>(), vec![(0x40, 0x2, CTI_CONST), (0x40, 0x2, CTI_CONST), (0x40, 0x2, CTI_EOB)]);
    // unaligned INCR start of full-width beats: first beat on the word of its address, the rest aligned words
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    let d: Vec<(Vec<u8>, u128)> = vec![(vec![0, 0xaa, 0xbb, 0xcc], 0xe), (word(0x11), 0xf), (word(0x22), 0xf)];
    r.write(&req(0, 0x101, 2, 2, INCR), &d, 0);
    assert_eq!(r.beats.iter().map(|b| (b.adr, b.sel)).collect::<Vec<_>>(), vec![(0x40, 0xe), (0x41, 0xf), (0x42, 0xf)]);
    // narrow reads: SEL is the lane set of each beat
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    for a in 0..0x20u64 {
        r.sl.mem.write_byte(a, a as u8 + 1);
    }
    let got = r.read(&req(0, 0x2, 3, 1, INCR), 0);
    assert_eq!(r.beats.iter().map(|b| (b.adr, b.sel)).collect::<Vec<_>>(), vec![(0, 0xc), (1, 0x3), (1, 0xc), (2, 0x3)]);
    // each R beat carries the whole word of its Wishbone beat
    assert_eq!(got.iter().map(|b| b.data.clone()).collect::<Vec<_>>(), vec![vec![1, 2, 3, 4], vec![5, 6, 7, 8], vec![5, 6, 7, 8], vec![9, 10, 11, 12]]);
}

#[test]
fn a2w_read_bursts_and_data_pins() {
    for (cti, pipelined) in [(true, false), (false, false), (true, true)] {
        for db in [1usize, 2, 4, 8] {
            let cfg = mkcfg(db, cti, pipelined);
            let mut r = Rig::new(cfg, Vec::new());
            for a in 0..0x200u64 {
                r.sl.mem.write_byte(a, (a as u8).wrapping_mul(3) ^ 0x55);
            }
            let size = db.trailing_zeros() as u8;
            let got = r.read(&req(9, 0x40, 3, size, INCR), 0);
            assert_eq!(got.len(), 4);
            for (i, b) in got.iter().enumerate() {
                assert_eq!((b.id, b.resp, b.last), (9, 0, i == 3), "db {db}");
                let want: Vec<u8> = (0..db as u64).map(|k| ((0x40 + i as u64 * db as u64 + k) as u8).wrapping_mul(3) ^ 0x55).collect();
                assert_eq!(b.data, want, "db {db} beat {i}");
            }
            assert_eq!(r.beats.len(), 4);
            for (i, b) in r.beats.iter().enumerate() {
                assert_eq!((b.adr, b.we, b.sel), (0x40 / db as u64 + i as u64, false, WbCfg::new(db).sel_mask()), "db {db}");
                if cti && !pipelined || cti {
                    assert_eq!(b.cti, if i == 3 { CTI_EOB } else { CTI_INC });
                } else {
                    assert_eq!(b.cti, CTI_CLASSIC);
                }
                assert_eq!(b.dat & !WbCfg::new(db).data_mask(), 0, "the data word has no bits above the bus");
            }
        }
    }
}

#[test]
fn a2w_write_data_pins_have_no_bits_above_the_bus_width() {
    for db in [1usize, 2, 4] {
        let mut r = Rig::new(mkcfg(db, true, false), Vec::new());
        let d: Vec<(Vec<u8>, u128)> = (0..2).map(|i| (vec![0xf0 + i as u8; db], u128::MAX >> (128 - db))).collect();
        r.write(&req(0, 0x20, 1, db.trailing_zeros() as u8, INCR), &d, 0);
        for b in &r.beats {
            assert_eq!(b.dat & !WbCfg::new(db).data_mask(), 0, "db {db}: {:#x}", b.dat);
        }
        assert_eq!(r.beats[0].dat & 0xff, 0xf0);
    }
}

#[test]
fn a2w_error_responses() {
    let w = |lo, hi| wishbone::master::ErrWin { lo, hi };
    // an ERR on a write beat: B = SLVERR (the whole transaction); a read: every R beat SLVERR with zero data
    let mut r = Rig::new(mkcfg(4, true, false), vec![w(0x41, 0x42)]);
    assert_eq!(r.write(&req(5, 0x100, 3, 2, INCR), &data4(4), 0), (5, SLVERR));
    assert!(r.beats.iter().any(|b| b.err));
    assert_eq!(r.write(&req(6, 0x200, 3, 2, INCR), &data4(4), 0), (6, 0), "a transaction that avoids the window is clean");
    let mut r = Rig::new(mkcfg(4, true, false), vec![w(0x41, 0x42)]);
    for a in 0..0x400u64 {
        r.sl.mem.write_byte(a, 0x77);
    }
    let got = r.read(&req(7, 0x100, 3, 2, INCR), 0);
    assert_eq!(got.len(), 4);
    assert!(got.iter().all(|b| b.resp == SLVERR && b.data == vec![0; 4] && b.id == 7), "{got:?}");
    assert_eq!(got.iter().map(|b| b.last).collect::<Vec<_>>(), vec![false, false, false, true]);
    let got = r.read(&req(7, 0x200, 3, 2, INCR), 0);
    assert!(got.iter().all(|b| b.resp == 0 && b.data == vec![0x77; 4]));
}

#[test]
fn a2w_back_pressure_on_b_and_r() {
    for stall in [1u32, 2, 5] {
        let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
        for a in 0..0x100u64 {
            r.sl.mem.write_byte(a, a as u8);
        }
        assert_eq!(r.write(&req(2, 0x40, 1, 2, INCR), &data4(2), stall), (2, 0));
        let got = r.read(&req(3, 0x40, 3, 2, INCR), stall);
        assert_eq!(got.len(), 4);
        assert_eq!(got[2].data, vec![0x48, 0x49, 0x4a, 0x4b]);
    }
}

#[test]
fn a2w_w_before_aw_is_buffered_up_to_300_beats() {
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    let beat = WBeat { data: word(1), strb: 0xf, last: false, ..Default::default() };
    let mut accepted = 0;
    for _ in 0..400 {
        let m = MgrSig { wvalid: true, w: beat.clone(), ..Default::default() };
        if r.br.axi.wready {
            accepted += 1;
        }
        r.clock(false, &m);
    }
    assert_eq!(accepted, 300, "300 W beats buffered, then WREADY LOW");
    assert!(!r.br.axi.wready);
    // an AW for a 1-beat burst starts it as soon as the address arrives; the beats it consumes free room
    let m = MgrSig { awvalid: true, aw: req(1, 0x20, 0, 2, INCR), bready: true, ..Default::default() };
    r.clock(false, &m);
    r.clock(false, &MgrSig { bready: true, ..Default::default() });
    assert!(r.br.axi.wready, "room again");
}

#[test]
fn a2w_ready_outputs_and_idle() {
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    assert!(r.br.idle());
    assert!(r.br.axi.awready && r.br.axi.arready && r.br.axi.wready);
    // AW alone: held until its data arrives
    r.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x40, 1, 2, INCR), ..Default::default() });
    assert!(!r.br.idle() && !r.br.axi.awready && r.br.axi.arready && r.br.axi.wready, "AW held");
    // AR alone with nothing else: taken at once and runs
    let mut r2 = Rig::new(mkcfg(4, true, false), Vec::new());
    r2.clock(false, &MgrSig { arvalid: true, ar: req(1, 0x40, 0, 2, INCR), rready: true, ..Default::default() });
    assert!(!r2.br.idle() && r2.br.axi.arready, "AR taken and running; the next AR can already be held");
    // a write in progress blocks a second AW but not an AR
    let mut r3 = Rig::new(mkcfg(4, true, false), Vec::new());
    r3.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x40, 0, 2, INCR), wvalid: true, w: WBeat { data: word(1), strb: 0xf, last: true, ..Default::default() }, ..Default::default() });
    r3.clock(false, &MgrSig::default());
    assert!(!r3.br.axi.awready, "a second write address waits for the write in progress");
    // B pending keeps the bridge busy until accepted
    for _ in 0..40 {
        r3.clock(false, &MgrSig::default());
    }
    assert!(r3.br.axi.bvalid && !r3.br.idle());
    r3.clock(false, &MgrSig { bready: true, ..Default::default() });
    r3.clock(false, &MgrSig::default());
    assert!(r3.br.idle() && !r3.br.axi.bvalid);
    // an R beat pending keeps it busy; RREADY alone is what releases it, BREADY does not
    let mut r4 = Rig::new(mkcfg(4, true, false), Vec::new());
    r4.clock(false, &MgrSig { arvalid: true, ar: req(1, 0x40, 0, 2, INCR), ..Default::default() });
    for _ in 0..40 {
        r4.clock(false, &MgrSig { bready: true, ..Default::default() });
    }
    assert!(r4.br.axi.rvalid && !r4.br.idle());
    r4.clock(false, &MgrSig { bready: true, rready: false, ..Default::default() });
    assert!(r4.br.axi.rvalid);
    r4.clock(false, &MgrSig { rready: true, ..Default::default() });
    r4.clock(false, &MgrSig::default());
    assert!(!r4.br.axi.rvalid && r4.br.idle());
}

#[test]
fn a2w_kinds_of_wishbone_cycle_and_reset() {
    // the Wishbone Master's cycle statistics: a single beat is a single cycle, longer transactions are a block (write) / a burst (read)
    let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
    r.write(&req(0, 0x40, 0, 2, INCR), &data4(1), 0);
    assert_eq!((r.br.master.stats.cycles_single, r.br.master.stats.cycles_block, r.br.master.stats.cycles_burst), (1, 0, 0));
    r.write(&req(0, 0x40, 1, 2, INCR), &data4(2), 0);
    assert_eq!((r.br.master.stats.cycles_single, r.br.master.stats.cycles_block, r.br.master.stats.cycles_burst), (1, 1, 0));
    r.read(&req(0, 0x40, 0, 2, INCR), 0);
    assert_eq!((r.br.master.stats.cycles_single, r.br.master.stats.cycles_block, r.br.master.stats.cycles_burst), (2, 1, 0));
    r.read(&req(0, 0x40, 1, 2, INCR), 0);
    assert_eq!((r.br.master.stats.cycles_single, r.br.master.stats.cycles_block, r.br.master.stats.cycles_burst), (2, 1, 1));
    assert_eq!((r.br.writes, r.br.reads), (2, 2));
    // reset in every state: nothing of the interrupted work reappears
    for stage in 0..4 {
        let mut r = Rig::new(mkcfg(4, true, false), Vec::new());
        match stage {
            0 => r.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x40, 1, 2, INCR), ..Default::default() }),
            1 => {
                r.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x40, 1, 2, INCR), wvalid: true, w: WBeat { data: word(5), strb: 0xf, last: false, ..Default::default() }, ..Default::default() });
                r.clock(false, &MgrSig { wvalid: true, w: WBeat { data: word(6), strb: 0xf, last: true, ..Default::default() }, ..Default::default() });
            }
            2 => {
                r.clock(false, &MgrSig { awvalid: true, aw: req(1, 0x40, 0, 2, INCR), wvalid: true, w: WBeat { data: word(5), strb: 0xf, last: true, ..Default::default() }, ..Default::default() });
                for _ in 0..40 {
                    r.clock(false, &MgrSig::default());
                }
            }
            _ => {
                r.clock(false, &MgrSig { arvalid: true, ar: req(1, 0x40, 0, 2, INCR), ..Default::default() });
                for _ in 0..40 {
                    r.clock(false, &MgrSig::default());
                }
            }
        }
        assert!(!r.br.idle(), "stage {stage}");
        r.clock(true, &MgrSig::default());
        assert_eq!(r.br.axi, SubSig::default(), "stage {stage}");
        r.beats.clear();
        for _ in 0..40 {
            r.clock(false, &MgrSig::default());
        }
        assert!(r.br.idle(), "stage {stage}");
        assert!(!r.br.axi.bvalid && !r.br.axi.rvalid, "stage {stage}: no stale response");
        assert!(r.beats.is_empty(), "stage {stage}: stale Wishbone beats {:?}", r.beats);
        // and the bridge works after it
        assert_eq!(r.write(&req(4, 0x80, 0, 2, INCR), &data4(1), 0), (4, 0));
    }
}
