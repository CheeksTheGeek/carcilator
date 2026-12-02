// SPDX-License-Identifier: GPL-3.0-or-later
//! Back-to-back harness without a simulator: the two nodes of a scenario clocked directly with the wiring of the fork's
//! `verilog/test/test.v` (Verilator build): each direction's lanes registered on the falling edge (a node reads the
//! partner's output of the previous edge), electrical idle wired straight through (node 1 sees node 0's write of the same
//! edge, node 0 sees node 1's of the previous edge: the oracle's order). For fast debugging; the shipped path is Carcilator.
//!
//! Usage: b2b <scenario> [--edges N] [--reset-edge K] [--trace DIR] [--spec] [--check] [--fault crc@K|seq0@K] [--cto V]   (exits when a node finishes the simulation)
//! `--cto V`: the Completion Timeout observer on node 0 (the requester, rule CHK-TL:CplTimeout) with the Completion Timeout Value V (0..15, Device Control 2 bits 3:0).

use pcievhost::bus::{Control, Params, PinsIn, PinsOut};
use pcievhost::cto::CtoWatch;
use pcievhost::specphy::link6::FlitFault;
use pcievhost::specrev::RevFilter;
use pcievhost::exec::Runner;
use pcievhost::specphy::pipeblk::{PipeToWire, WireToPipe, WordChecker};
use pcievhost::specphy::shell::SpecNode;

/// `--pipe`: the lanes of one direction go through PIPE words (32-bit data path, StartBlock / SyncHeader) in block mode.
struct PipeDir {
    tx: Vec<WireToPipe>,
    rx: Vec<PipeToWire>,
    chk: Vec<WordChecker>,
    skp: u8,
}

impl PipeDir {
    fn new(skp: u8) -> Self {
        PipeDir { tx: (0..16).map(|_| WireToPipe::new(skp)).collect(), rx: (0..16).map(|_| PipeToWire::new()).collect(), chk: (0..16).map(|_| WordChecker::new(skp)).collect(), skp }
    }

    fn pass(&mut self, row: [u16; 16], skp: u8) -> [u16; 16] {
        if skp != self.skp {
            *self = PipeDir::new(skp);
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

enum N {
    R(Runner),
    S(Box<SpecNode>),
}

impl N {
    fn runner(&self) -> &Runner {
        match self {
            N::R(r) => r,
            N::S(s) => &s.runner,
        }
    }

    fn clock(&mut self, p: PinsIn) -> PinsOut {
        match self {
            N::R(r) => r.clock(p),
            N::S(s) => s.clock(p),
        }
    }
}

use std::io::Write as _;

/// Per node: what the lane checker decoded and the rules it reported at the revision (and at any revision).
fn node_summary(n: &[N; 2], rev: Option<RevFilter>) {
    for (k, nn) in n.iter().enumerate() {
        if let N::S(sn) = nn {
            let ids = |v: Vec<pcievhost::specphy::checker::Violation>| {
                let mut s: Vec<&str> = v.iter().map(|v| v.id).collect();
                s.sort_unstable();
                s.dedup();
                s
            };
            println!("spec node {k}: checker (blocks, flits) {:?} violations {:?} (spec_rev {}), found at any revision {:?}", sn.checked(), ids(sn.violations()), rev.map_or("6.0", |f| f.rev.label()), ids(sn.violations_raw()));
            println!("spec node {k}: mode {:?} {:?} errors {:?} f6 {:?} {:?}", sn.link.mode(), sn.link.stats, sn.link.errors, sn.link.f6.stats, sn.link.f6.errors);
        }
    }
}

/// The Completion Timeout observer of node 0: the longest a Non-Posted Request stayed outstanding and the rule it reports at the revision (and at any).
fn cto_summary(w: &Option<CtoWatch>, rev: Option<RevFilter>) {
    if let Some(w) = w {
        let f = rev.unwrap_or_default();
        let bounds = f.rev.cto_bounds_us(w.value).map(|b| b.1);
        println!(
            "cto observer node 0: requests {} longest outstanding {} ns (tag {:?}) Completion Timeout Value {:04b} upper bound {:?} us (spec_rev {}) violations {:?}, found at any revision {:?}",
            w.seen,
            w.peak_ns,
            w.peak_tag,
            w.value,
            bounds,
            f.rev.label(),
            w.violations(f),
            w.violations_raw(f.rev)
        );
    }
}

/// The harness: `args` as the command line of `b2b` (without the program name); `rev` is the Base Specification revision the lane checkers apply
/// (the filter comes from the caller, `pcie-rev` being proprietary: `crates/pcie-rev/examples/b2b_rev.rs`), `None` = every rule.
pub fn run(args: Vec<String>, rev: Option<RevFilter>) {
    run_report(args, rev);
}

/// What a run of [`run_report`] ended with.
#[derive(Debug)]
pub struct Report {
    /// A node finished the simulation (`PVH_FINISH`): not a timeout of the harness.
    pub finished: bool,
    /// The edge of the finish, or the number of edges run.
    pub edges: u64,
    /// The Completion Timeout observer of node 0 (`--cto`).
    pub cto: Option<CtoWatch>,
}

/// [`run`] returning what the run observed.
pub fn run_report(args: Vec<String>, rev: Option<RevFilter>) -> Report {
    let mut args = args.into_iter();
    let scenario = args.next().unwrap_or_else(|| "usercode".into());
    let (mut edges, mut reset_edge, mut trace): (u64, u64, Option<String>) = (5_000_000, 3, None);
    let mut spec = false;
    let mut check = false;
    let mut tap = false;
    let mut pipe = false;
    let mut skp: Option<u32> = None;
    let mut drop_limit: Option<usize> = None;
    let mut fault: Option<(FlitFault, u64)> = None;
    let mut cto: Option<CtoWatch> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--edges" => edges = args.next().unwrap().parse().unwrap(),
            "--reset-edge" => reset_edge = args.next().unwrap().parse().unwrap(),
            "--trace" => trace = args.next(),
            "--spec" => spec = true,
            "--check" => check = true,
            "--tap" => tap = true,
            "--pipe" => pipe = true,
            "--skp" => skp = args.next().and_then(|v| v.parse().ok()),
            "--cto" => cto = Some(CtoWatch::new(args.next().unwrap().parse().unwrap())),
            "--drop-limit" => drop_limit = args.next().and_then(|v| v.parse().ok()),
            // a deliberate defect of node 0's Flit Mode transmitter: <kind>@<index of the Payload flit>
            "--fault" => {
                let v = args.next().unwrap();
                let (k, at) = v.split_once('@').unwrap_or((v.as_str(), "0"));
                fault = Some((FlitFault::parse(k).unwrap_or_else(|| panic!("unknown fault {k}")), at.parse().unwrap()));
            }
            _ => panic!("unknown argument {a}"),
        }
    }
    let mk = |node: u32| {
        let make = crate::program(&scenario, node).unwrap_or_else(|| panic!("no scenario {scenario}"));
        let params = Params { node, link_width: 16, endpoint: node, disable_scrambling: 0, disable_8b10b: 0 };
        let mut r = Runner::new(params, make);
        if node == 0 && cto.is_some() {
            CtoWatch::enable(&mut r);
        }
        if spec {
            let mut sn = SpecNode::new(r, 16);
            if check {
                match rev {
                    Some(f) => sn.enable_check_rev(f),
                    None => sn.enable_check(),
                }
            }
            if node == 0 {
                sn.link.f6.fault = fault;
            }
            if tap {
                sn.tap = Some((vec![], vec![]));
            }
            if let Some(k) = skp {
                sn.link.skp_interval = k;
                sn.link.f6.skp_interval = k;
            }
            sn.link.drop_limit = drop_limit;
            N::S(Box::new(sn))
        } else { N::R(r) }
    };
    let mut n = [mk(0), mk(1)];
    let mut tr: Vec<Option<std::io::LineWriter<std::fs::File>>> = (0..2)
        .map(|k| trace.as_ref().map(|d| std::io::LineWriter::new(std::fs::File::create(format!("{d}/pvh_trace_{k}.txt")).unwrap())))
        .collect();
    let mut last = [PinsOut::default(), PinsOut::default()];
    let mut pd = [PipeDir::new(0xAA), PipeDir::new(0xAA)];
    // (before the first edge the wrappers drive idle: ElecIdleOut = ffff)
    last[0].elec_idle_out = 0xffff;
    last[1].elec_idle_out = 0xffff;
    for e in 1..=edges {
        let not_reset = e > reset_edge;
        let out0 = n[0].clock(PinsIn {
            link_in: last[1].link_out,
            elec_idle_in: last[1].elec_idle_out & 1,
            rx_detect: 0,
            not_reset,
        });
        if let Some(w) = cto.as_mut() {
            w.clock(n[0].runner());
        }
        let out1 = n[1].clock(PinsIn { link_in: last[0].link_out, elec_idle_in: out0.elec_idle_out & 1, rx_detect: 0, not_reset });
        for (k, o) in [out0, out1].iter().enumerate() {
            if let Some(w) = tr[k].as_mut() {
                let mut line = format!("O {e} {:04x}", o.elec_idle_out);
                for l in o.link_out {
                    line.push_str(&format!(" {l:03x}"));
                }
                writeln!(w, "{line}").unwrap();
            }
        }
        last = [out0, out1];
        if pipe {
            for k in 0..2 {
                if let N::S(sn) = &n[k] {
                    let m = sn.link.mode();
                    if m.block && m.rate_gen >= 3 && m.rate_gen <= 5 {
                        last[k].link_out = pd[k].pass(last[k].link_out, if m.rate_gen == 5 { 0x99 } else { 0xAA });
                    }
                }
            }
        }
        for o in &last {
            if o.control != Control::Run {
                println!("b2b: {:?} at edge {e}", o.control);
                if let (true, N::S(a), N::S(b)) = (tap, &n[0], &n[1]) {
                    {
                        for (t, r, name) in [(&a.tap, &b.tap, "0->1"), (&b.tap, &a.tap, "1->0")].map(|(x, y, nm)| (x, y, nm)) {
                            let keep = |rows: &[[u16; 16]]| rows.iter().flat_map(|r| r[..16].to_vec()).filter(|&x| x != 0 && x != 0x1f7 && x != 0x1bc && x != 0x11c).collect::<Vec<u16>>();
                            let tx = keep(&t.as_ref().unwrap().0);
                            let rx = keep(&r.as_ref().unwrap().1);
                            let n = tx.len().min(rx.len());
                            let bad = (0..n).find(|&i| tx[i] != rx[i]);
                            println!("tap {name}: tx {} rx {} first mismatch {:?}", tx.len(), rx.len(), bad.map(|i| (i, tx[i.saturating_sub(4)..(i + 8).min(n)].to_vec(), rx[i.saturating_sub(4)..(i + 8).min(n)].to_vec())));
                        }
                    }
                }
                if pipe {
                    for (k, d) in pd.iter().enumerate() {
                        let words: u64 = d.tx.iter().map(|t| t.words).sum();
                        let blocks: u64 = d.tx.iter().map(|t| t.blocks).sum();
                        let ids: Vec<&str> = d.chk.iter().flat_map(|c| c.ids()).collect();
                        println!("pipe dir {k}: {words} words, {blocks} blocks (all lanes), block-rule violations {ids:?}");
                    }
                }
                node_summary(&n, rev);
                cto_summary(&cto, rev);
                return Report { finished: true, edges: e, cto };
            }
        }
    }
    println!("b2b: {edges} edges, no finish");
    node_summary(&n, rev);
    cto_summary(&cto, rev);
    Report { finished: false, edges, cto }
}
