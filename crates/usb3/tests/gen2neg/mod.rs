// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code, clippy::wrong_self_convention, clippy::collapsible_if)]
//! A Gen 2x1 symbol-stream writer for the checker's negative tests (the Gen 2 counterpart of `common::W`): a healthy 128b/132b bring-up (Polling.LFPS bursts, SYNC,
//! TSEQ, TS1, TS2, SDS, idle, LGOOD / LCRD1 / LCRD2 advertisement) in both directions, then deliberate defects, one tick (825 ps symbol) at a time.

use std::collections::VecDeque;
use usb3::checker::*;
use usb3::code::*;
use usb3::hdr::*;
use usb3::mac::Item;
use usb3::sym::*;
use usb3::sym2::*;
use usb3::Rule;

pub const TSEQ_SETS: u32 = 3;

pub struct W2 {
    pub c: Checker,
    pub t: u64,
    pub tx: [SymTx2; 2],
    enc: [Encoder; 2],
    pub fill: [bool; 2],
    pub auto_skp: bool,
    y: [u32; 2],
    pub seq: [u8; 2],
    /// Next LCRD index per direction (the partner's credits for packets sent by `d`) and class.
    pub cred: [[u8; 2]; 2],
    /// Symbols injected in front of the transmit queue (raw line symbols, no scrambler involved).
    pub inj: [VecDeque<Sym>; 2],
    /// Data symbols sent since the last control block (block position as the receiver counts it).
    pub pos: [usize; 2],
    /// The TS2 link function of each direction (bit 3: Disable Scrambling) and whether each direction stops scrambling its data blocks after its SDS.
    pub lf2: [u8; 2],
    pub scr_off: [bool; 2],
}

impl W2 {
    /// A writer whose checker holds the link to this revision of the specification (`usb3::rev`).
    pub fn with_rev(rev: usb3::rev::Rev) -> W2 {
        let mut w = W2::new();
        w.c = Checker::new(CheckCfg { tseq_sets: TSEQ_SETS, rev, ..CheckCfg::gen2() });
        w
    }
    pub fn new() -> W2 {
        W2 {
            c: Checker::new(CheckCfg { tseq_sets: TSEQ_SETS, ..CheckCfg::gen2() }),
            t: 1,
            tx: [SymTx2::default(), SymTx2::default()],
            enc: [Encoder::new_gen2(), Encoder::new_gen2()],
            fill: [false; 2],
            auto_skp: true,
            y: [0; 2],
            seq: [0; 2],
            cred: [[0; 2]; 2],
            inj: [VecDeque::new(), VecDeque::new()],
            pos: [0; 2],
            lf2: [0; 2],
            scr_off: [false; 2],
        }
    }

    pub fn tick(&mut self) {
        for d in 0..2 {
            let it = if let Some(s) = self.inj[d].pop_front() {
                Item::Sym(s)
            } else {
                match self.tx[d].pop() {
                    Some(s) => Item::Sym(s),
                    None => {
                        if self.fill[d] {
                            if self.auto_skp && self.y[d] >= 640 {
                                self.tx[d].skp();
                                self.y[d] -= 640;
                            } else {
                                self.tx[d].idle();
                            }
                            Item::Sym(self.tx[d].pop().unwrap())
                        } else {
                            Item::Idle
                        }
                    }
                }
            };
            if let Item::Sym(s) = it {
                if !self.tx[d].last_skp {
                    self.y[d] += 1;
                }
                if s.k {
                    self.pos[d] = 0;
                } else {
                    self.pos[d] = (self.pos[d] + 1) % BLOCK;
                }
            }
            let li = self.enc[d].enc(it);
            self.c.feed(d, self.t, li);
        }
        self.t += 1;
    }

    pub fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.tick();
        }
    }

    pub fn flush(&mut self) {
        while !self.tx[0].is_empty() || !self.tx[1].is_empty() || !self.inj[0].is_empty() || !self.inj[1].is_empty() {
            self.tick();
        }
    }

    pub fn burst(&mut self, d: usize, len: u64) {
        for i in 0..len {
            self.c.feed(d, self.t + i, LineItem::Lfps);
        }
        self.c.feed(d, self.t + len, LineItem::Idle);
    }

    pub fn to_u0(&mut self) {
        self.to_idle();
        self.advertise();
    }

    /// Training up to the first idle symbols (no advertisement yet).
    pub fn to_idle(&mut self) {
        // Polling.LFPS: 18 bursts of 1 us every 10 us in both directions
        for _ in 0..18 {
            for d in 0..2 {
                self.burst(d, 1212);
            }
            self.t += 12121;
        }
        for d in 0..2 {
            self.tx[d].want_scr_off(self.scr_off[d]);
            self.tx[d].sync();
            for _ in 0..TSEQ_SETS {
                self.tx[d].tseq();
            }
            for i in 0..36 {
                if i % 32 == 0 {
                    self.tx[d].sync();
                }
                self.tx[d].ts(i >= 12, if i >= 12 { self.lf2[d] } else { 0 });
            }
            self.tx[d].sds();
            for _ in 0..24 {
                self.tx[d].idle();
            }
        }
        self.flush();
        self.fill = [true; 2];
        self.seq = [0; 2];
    }

    pub fn advertise(&mut self) {
        for d in 0..2 {
            self.lc(d, Lc::Good(15));
            for x in 0..4 {
                self.lc(d, Lc::Lcrd(x));
            }
            for x in 0..4 {
                self.lc(d, Lc::Lcrd2(x));
            }
            self.cred[d] = [0; 2];
        }
        self.flush();
        self.run(10);
    }

    pub fn lc(&mut self, d: usize, c: Lc) {
        self.tx[d].lc(c.word());
    }

    pub fn class_of(p: &Pkt) -> usize {
        match p {
            Pkt::Dp(x) if x.tt != TT_ISO && x.tt != TT_INT => 1,
            _ => 0,
        }
    }

    pub fn hp(&mut self, d: usize, p: Pkt) -> u8 {
        let s = self.seq[d];
        self.seq[d] = (s + 1) & 15;
        self.hp_seq(d, p, s, false);
        s
    }

    pub fn hp_seq(&mut self, d: usize, p: Pkt, seq: u8, dl: bool) {
        let p = match p {
            Pkt::Dp(mut x) if x.tt == 0 => {
                x.tt = TT_BULK;
                Pkt::Dp(x)
            }
            o => o,
        };
        let b = hp_bytes_ssp(p.to_dw(), Lcw { seq, dl, ..Default::default() });
        match p {
            Pkt::Dp(x) => self.tx[d].dph(&b, x.len),
            _ => self.tx[d].hp(&b),
        }
    }

    /// The partner's LGOOD + LCRD for a header packet sent by `d` (`seq` as sent) of credit class `class`.
    pub fn ack(&mut self, d: usize, seq: u8, class: usize) {
        self.flush();
        let o = 1 - d;
        self.lc(o, Lc::Good(seq));
        let x = self.cred[d][class];
        self.lc(o, if class == 0 { Lc::Lcrd(x) } else { Lc::Lcrd2(x) });
        self.cred[d][class] = (x + 1) & 3;
    }

    /// A data packet from `d` followed by its payload.
    pub fn dp(&mut self, d: usize, dph: Dph, data: &[u8]) -> u8 {
        let s = self.hp(d, Pkt::Dp(dph));
        self.tx[d].dpp(data, crc32(data), false);
        s
    }

    pub fn end(&mut self) -> Vec<&'static str> {
        self.flush();
        for d in 0..2 {
            self.c.feed(d, self.t, LineItem::Idle);
        }
        self.c.finish(self.t + 1);
        self.c.rule_set()
    }

    pub fn show(&self) {
        for v in &self.c.v {
            eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
        }
    }

    /// Queue the symbols of a SKP ordered set (4N = 20 SKP symbols, SKPEND, seed) for raw injection on `d`, the seed being whatever (the descrambler state is not known here).
    pub fn inject_skp(&mut self, d: usize, seed: [u8; 3]) {
        for _ in 0..SKP_SYMS {
            self.inj[d].push_back(Sym { d: G2_SKP, k: true });
        }
        self.inj[d].push_back(Sym { d: G2_SKPEND, k: true });
        for b in seed {
            self.inj[d].push_back(Sym { d: b, k: true });
        }
    }

    /// Run idle fill until the next symbol of direction `d` starts a block.
    pub fn to_block_boundary(&mut self, d: usize) {
        self.flush();
        while self.pos[d] != 0 {
            self.tick();
        }
    }
}

pub fn dph(ep: u8, seq: u8, len: u16) -> Dph {
    Dph { addr: 1, ep, seq, len, ..Default::default() }
}

pub fn tp(sub: u8, ep: u8, dir_in: bool) -> Pkt {
    Pkt::Tp(Tp { sub, addr: 1, ep, dir_in, nump: 0, seq: 0, ..Default::default() })
}

/// Negatives of the Gen 2 rules; returns the rule IDs the checker reported.
pub fn neg2(rule: Rule) -> Vec<&'static str> {
    let mut w = W2::new();
    let ids = match rule {
        Rule::DphReplica => {
            w.to_u0();
            let d = dph(1, 0, 4);
            let b = hp_bytes_ssp(Pkt::Dp(Dph { tt: TT_BULK, ..d }).to_dw(), Lcw::default());
            // the length replica says 5, the length field 4
            w.tx[0].dph(&b, 5);
            w.tx[0].dpp(&[1, 2, 3, 4], crc32(&[1, 2, 3, 4]), false);
            w.ack(0, 0, 1);
            w.end()
        }
        Rule::ScramblingMode => {
            // the downstream port asserts Disable Scrambling in its TS2 and stops scrambling after its SDS; the upstream port keeps scrambling although the bit was asserted (G10, once:
            // the checker's receiver follows the line afterwards)
            w.lf2 = [8, 0];
            w.scr_off = [true, false];
            w.to_u0();
            w.run(200);
            w.end()
        }
        Rule::NullCrc => {
            w.to_u0();
            let d = dph(1, 0, 4);
            let b = hp_bytes_ssp(Pkt::Dp(Dph { tt: TT_BULK, ..d }).to_dw(), Lcw::default());
            w.tx[0].dph(&b, 4);
            // a partially nullified payload (full length, DPPABORT) whose CRC-32 was left valid
            w.tx[0].dpp(&[1, 2, 3, 4], crc32(&[1, 2, 3, 4]), true);
            w.ack(0, 0, 1);
            w.end()
        }
        Rule::BlockAlign => {
            w.to_u0();
            w.flush();
            w.auto_skp = false;
            // a SKP ordered set that starts in the middle of a data block (two tries: the first one may land on a boundary by chance)
            w.run(5);
            let s = w.c_seed();
            w.inject_skp(0, s);
            w.flush();
            w.run(7);
            let s = w.c_seed();
            w.inject_skp(0, s);
            w.flush();
            w.run(40);
            w.end()
        }
        Rule::TsxIgnore => {
            w.tx[0].odd_dc = true;
            tsx_stream(&mut w, 40, None);
            w.end()
        }
        Rule::SkpRxEq => {
            w.tx[0].sync();
            w.tx[0].tseq();
            w.tx[0].skp();
            w.tx[0].tseq();
            w.tx[0].skp();
            w.tx[0].tseq();
            w.end()
        }
        _ => unreachable!(),
    };
    if ids != vec![rule.id()] {
        w.show();
    }
    ids
}

/// `n` TS1 ordered sets of the downstream port (symbols 14 / 15 as `tx[0].odd_dc` says) towards an upstream port that sends TS1 itself and, when `ts2_after` is `Some(k)`,
/// goes on to TS2 after `k` of them (a SYNC ordered set every 16, as Gen 2 training needs).
pub fn tsx_stream(w: &mut W2, n: u32, ts2_after: Option<u32>) {
    w.tx[1].sync();
    w.tx[1].ts(false, 0);
    w.tx[0].sync();
    for i in 0..n {
        if i % 16 == 15 {
            w.tx[0].sync();
            w.tx[1].sync();
        }
        w.tx[0].ts(false, 0);
        w.tx[1].ts(ts2_after.is_some_and(|k| i >= k), 0);
    }
    w.flush();
}

impl W2 {
    /// The three seed symbols a SKP ordered set carries at this point (the receiver's LFSR state is the transmitter's): obtained from a scratch copy of the stream is not
    /// possible here, so the injected block uses the live state of direction 0's transmitter.
    pub fn c_seed(&self) -> [u8; 3] {
        let s = self.tx[0].scrambler_state();
        [((!(s >> 22) & 1) << 7) as u8 | ((s >> 16) & 0x7f) as u8, (s >> 8) as u8, s as u8]
    }
}
