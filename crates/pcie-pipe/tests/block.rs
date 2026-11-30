// SPDX-License-Identifier: GPL-3.0-or-later
//! PIPE block mode (128b/130b, Rev 7.1 `TxStartBlock` / `TxSyncHeader` / `RxStartBlock` / `RxSyncHeader`, 32-bit original-PIPE data
//! path) on a live link: two spec-mode pcieVhost nodes train to Gen3 / Gen4 / Gen5 and run the closed-loop scenario with every
//! lane of both directions carried as PIPE words ([`pcievhost::specphy::pipeblk`]) and checked by the block-framing rules
//! `PIPE-BLK-02a..d` and the lane checker of the spec layer (`PHY-*`). The nodes stand in for the MAC here: the reference MAC of this
//! crate (`mac.rs`) has no Gen3 LTSSM yet (docs/ref/pcie-phy/README.md, gaps).

use pcievhost::bus::{Control, Params, PinsIn, PinsOut};
use pcievhost::exec::Runner;
use pcievhost::specphy::pipeblk::{PipeToWire, WireToPipe, WordChecker};
use pcievhost::specphy::shell::SpecNode;

struct Dir {
    tx: Vec<WireToPipe>,
    rx: Vec<PipeToWire>,
    chk: Vec<WordChecker>,
    skp: u8,
}

impl Dir {
    fn new(skp: u8) -> Self {
        Dir { tx: (0..16).map(|_| WireToPipe::new(skp)).collect(), rx: (0..16).map(|_| PipeToWire::new()).collect(), chk: (0..16).map(|_| WordChecker::new(skp)).collect(), skp }
    }

    fn pass(&mut self, row: [u16; 16], skp: u8) -> [u16; 16] {
        if skp != self.skp {
            *self = Dir::new(skp);
        }
        let mut o = [0u16; 16];
        for l in 0..16 {
            if let Some(w) = self.tx[l].push(row[l]) {
                self.chk[l].word(&w);
                self.rx[l].push_word(&w);
            }
            o[l] = self.rx[l].pop();
        }
        o
    }
}

struct Outcome {
    finished: bool,
    blocks: [u64; 2],
    pipe_ids: Vec<&'static str>,
    lane_ids: Vec<&'static str>,
    decoded: u64,
}

fn run(scenario: &str) -> Outcome {
    let mk = |node: u32| {
        let make = pcievhost_scenarios::program(scenario, node).expect("scenario");
        let params = Params { node, link_width: 16, endpoint: node, disable_scrambling: 0, disable_8b10b: 0 };
        let mut sn = SpecNode::new(Runner::new(params, make), 16);
        sn.enable_check();
        sn
    };
    let mut n = [mk(0), mk(1)];
    let mut pd = [Dir::new(0xAA), Dir::new(0xAA)];
    let mut last = [PinsOut::default(), PinsOut::default()];
    last[0].elec_idle_out = 0xffff;
    last[1].elec_idle_out = 0xffff;
    let mut finished = false;
    for e in 1..=20_000u64 {
        let not_reset = e > 3;
        let out0 = n[0].clock(PinsIn { link_in: last[1].link_out, elec_idle_in: last[1].elec_idle_out & 1, rx_detect: 0, not_reset });
        let out1 = n[1].clock(PinsIn { link_in: last[0].link_out, elec_idle_in: out0.elec_idle_out & 1, rx_detect: 0, not_reset });
        last = [out0, out1];
        for k in 0..2 {
            let m = n[k].link.mode();
            if m.block && (3..=5).contains(&m.rate_gen) {
                last[k].link_out = pd[k].pass(last[k].link_out, if m.rate_gen == 5 { 0x99 } else { 0xAA });
            }
        }
        if last.iter().any(|o| o.control != Control::Run) {
            finished = true;
            break;
        }
    }
    let blocks = [pd[0].tx.iter().map(|t| t.blocks).sum(), pd[1].tx.iter().map(|t| t.blocks).sum()];
    let mut pipe_ids: Vec<&'static str> = pd.iter().flat_map(|d| d.chk.iter().flat_map(|c| c.ids())).collect();
    pipe_ids.sort_unstable();
    pipe_ids.dedup();
    let mut lane_ids: Vec<&'static str> = n.iter().flat_map(|s| s.violations().into_iter().map(|v| v.id)).collect();
    lane_ids.sort_unstable();
    lane_ids.dedup();
    Outcome { finished, blocks, pipe_ids, lane_ids, decoded: n[0].checked().0 }
}

#[test]
fn gen3_gen4_gen5_links_run_over_pipe_blocks() {
    for sc in ["usercodeGen3", "usercodeGen4", "usercodeGen5"] {
        let o = run(sc);
        assert!(o.finished, "{sc}: the scenario did not finish");
        assert!(o.blocks[0] > 300 && o.blocks[1] > 300, "{sc}: blocks {:?}", o.blocks);
        assert!(o.pipe_ids.is_empty(), "{sc}: {:?}", o.pipe_ids);
        assert!(o.lane_ids.is_empty(), "{sc}: {:?}", o.lane_ids);
        assert!(o.decoded > 30, "{sc}: the lane checker decoded {} blocks", o.decoded);
    }
}
