// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! Flit Mode on the PIPE (PIPE Rev 7.1, PCI Express Base 6.0 4.2.3.4): the specification of the PIPE has no Flit Mode. The word "flit" does not occur in the 643108 Rev 7.1 text
//! (0 matches), Table 3-1 gives 64 GT/s no Original-PIPE data width ("64 GT/s 4000 MHz N/A (20 bits)": the 64 GT/s rate exists on the SerDes architecture only, where the MAC does
//! the "8b/10b or 128b/130b or 1b/1b encode/decode" of its architecture figure), and 128b/130b is carried as Data Blocks and Ordered Set blocks (`TxStartBlock`, `TxSyncHeader`).
//! A Flit Mode stream at 8.0 / 16.0 / 32.0 GT/s is Data Blocks of 16 bytes without tokens, SDS then Control SKP OS, a SKP OS at fixed intervals (4.2.3.4.5), so it needs no signal of
//! its own on the Original-PIPE words: what this test shows is that the PIPE words carry it. Two spec-mode training nodes negotiate Flit Mode, train to the rate, and carry TLPs in
//! flits (`pcie-flit` Ports); every lane of both directions goes through `PIPE words` (`pipeblk`: the 32-bit data path with `StartBlock` / `SyncHeader`) and the word checker
//! (`PIPE-BLK-02a..d`), the lane checkers of the spec layer see the stream the words rebuild.

use pcie_flit::node::{FlitNode, NodeConfig};
use pcie_flit::tlp::{Base, FmTlp};
use pcie_flit_bind::port::NodePort;
use pcievhost::bus::{PinsIn, PinsOut};
use pcievhost::specphy::pipeblk::{PipeToWire, WireToPipe, WordChecker};
use pcievhost::specphy::train::{Cfg, Role};
use pcievhost::specphy::trainnode::TrainNode;

fn tags(n: &FlitNode) -> Vec<u16> {
    n.rx.iter().filter_map(|r| if let Base::Mem { tag, .. } = r.tlp.base { Some(tag) } else { None }).collect()
}

/// One direction of the Link as PIPE words.
struct Dir {
    tx: Vec<WireToPipe>,
    rx: Vec<PipeToWire>,
    chk: Vec<WordChecker>,
    skp: u8,
    words: u64,
}

impl Dir {
    fn new(skp: u8) -> Self {
        Dir { tx: (0..16).map(|_| WireToPipe::new(skp)).collect(), rx: (0..16).map(|_| PipeToWire::new()).collect(), chk: (0..16).map(|_| WordChecker::new(skp)).collect(), skp, words: 0 }
    }

    fn pass(&mut self, row: [u16; 16], skp: u8) -> [u16; 16] {
        if skp != self.skp {
            let words = self.words;
            *self = Dir::new(skp);
            self.words = words;
        }
        let mut o = [0u16; 16];
        for l in 0..16 {
            if let Some(w) = self.tx[l].push(row[l]) {
                self.chk[l].word(&w);
                self.rx[l].push_word(&w);
                self.words += 1;
            }
            o[l] = self.rx[l].pop();
        }
        o
    }

    fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.chk.iter().flat_map(|c| c.ids()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

fn run(target: u8, lanes: usize) -> (TrainNode, TrainNode, [Dir; 2], bool, Vec<u16>, Vec<u16>) {
    let (mut cd, mut cu) = (Cfg::new(Role::Dsp, lanes, target), Cfg::new(Role::Usp, lanes, target));
    cd.flit = true;
    cu.flit = true;
    let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
    let (pa, a) = NodePort::new(FlitNode::new("A", NodeConfig::default()));
    let (pb, b) = NodePort::new(FlitNode::new("B", NodeConfig::default()));
    d.set_flit_port(Box::new(pa));
    u.set_flit_port(Box::new(pb));
    d.request_speed(target);
    d.enable_check();
    u.enable_check();
    let mut pd = [Dir::new(0xAA), Dir::new(0xAA)];
    let (mut dp, mut up) = (PinsOut { elec_idle_out: 0xffff, ..Default::default() }, PinsOut { elec_idle_out: 0xffff, ..Default::default() });
    let mut sent = false;
    let skp = |r: u8| if r >= 4 { 0x99 } else { 0xAA };
    for _ in 0..40_000_000u64 {
        let x = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out & 1, rx_detect: 0, not_reset: true });
        let y = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out & 1, rx_detect: 0, not_reset: true });
        dp = x;
        up = y;
        // the 128b/130b rates go through PIPE words (the rate of the transmitting node; at 2.5 / 5.0 GT/s the lanes are 8b/10b code groups, not blocks)
        if (2..=4).contains(&d.rate()) {
            dp.link_out = pd[0].pass(dp.link_out, skp(d.rate()));
        }
        if (2..=4).contains(&u.rate()) {
            up.link_out = pd[1].pass(up.link_out, skp(u.rate()));
        }
        if d.rate() == target && a.borrow().active() && b.borrow().active() {
            if !sent {
                sent = true;
                for i in 0..24u16 {
                    let dw = 2 + (i as usize % 20);
                    a.borrow_mut().submit(0, FmTlp::mem_write(0x0100, i, 0x1000 + 64 * i as u64, &vec![i as u8; 4 * dw], 0xf, 0xf));
                    b.borrow_mut().submit(0, FmTlp::mem_write(0x0200, 100 + i, 0x8000 + 64 * i as u64, &vec![!(i as u8); 4 * dw], 0xf, 0xf));
                }
            }
            if tags(&a.borrow()).len() >= 24 && tags(&b.borrow()).len() >= 24 {
                let (ta, tb) = (tags(&a.borrow()), tags(&b.borrow()));
                return (d, u, pd, true, ta, tb);
            }
        }
    }
    let (ta, tb) = (tags(&a.borrow()), tags(&b.borrow()));
    (d, u, pd, false, ta, tb)
}

#[test]
fn flit_mode_streams_ride_the_pipe_words_at_8_16_and_32_gts() {
    for (target, lanes) in [(2u8, 4usize), (3, 4), (4, 2)] {
        let (d, u, pd, ok, ta, tb) = run(target, lanes);
        assert!(ok, "target {target} x{lanes}: {:?} {:?} stats {:?}", d.core.state(), u.core.state(), d.stats);
        assert_eq!(tb, (0..24).collect::<Vec<u16>>(), "target {target}: A -> B");
        assert_eq!(ta, (100..124).collect::<Vec<u16>>(), "target {target}: B -> A");
        assert!(d.core.flit() && u.core.flit(), "Flit Mode negotiated");
        for (i, p) in pd.iter().enumerate() {
            assert!(p.words > 2000, "target {target}: direction {i} carried {} PIPE words", p.words);
            assert!(p.ids().is_empty(), "target {target}: direction {i}: {:?}", p.ids());
        }
        for n in [&d, &u] {
            let v = n.violations();
            assert!(v.is_empty(), "target {target} x{lanes}: {:?}", v.iter().take(4).collect::<Vec<_>>());
        }
    }
}
