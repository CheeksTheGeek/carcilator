// SPDX-License-Identifier: GPL-3.0-or-later
//! The opt-in link options of `pcievhost::link_opts` at the engine level (docs/design/pcie-downshift.md): two engines wired back
//! to back, trained, and changed through a list of speeds; what each engine's coding state, observed rate and width are after
//! every step is checked, with the option on and (the negative control) with it off. No C oracle exists for these options.

use pcievhost::bus::addr::{LINK_STATE, PVH_FINISH};
use pcievhost::bus::{Control, Params, PinsIn, PinsOut};
use pcievhost::consts::*;
use pcievhost::exec::{Port, Runner};
use pcievhost::link_opts::*;
use pcievhost::node::Engine;
use pcievhost_scenarios::common::register_reset_irq;
use std::cell::RefCell;
use std::rc::Rc;

/// What one engine shows at L0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snap {
    /// TS data-rate identifier the observer shows.
    rate: i32,
    use_128b130b: bool,
    flit_mode: bool,
    tx_precode: bool,
    /// `cfg_negotiated_width` source: the observer's lane count.
    obs_width: u8,
    /// The lanes the engine's data path stripes over.
    link_width: i32,
}

#[derive(Clone)]
struct Cfg {
    /// The lane count of each node's port.
    widths: [u32; 2],
    /// Generation the link is trained to (TS rate id) and the speeds it is then changed through.
    train: i32,
    seq: Vec<i32>,
    downshift: bool,
    negotiate: bool,
    /// `CONFIG_GEN6_LANE_FAIL` of each node.
    fail: [i32; 2],
}

type Log = Rc<RefCell<Vec<Snap>>>;

fn snap(e: &Engine) -> Snap {
    Snap {
        rate: e.ltssm_x.obs.rate.get(),
        use_128b130b: e.usrconf.use_128b130b != 0,
        flit_mode: e.usrconf.flit_mode_enable != 0,
        tx_precode: e.usrconf.tx_precode_on != 0,
        obs_width: e.ltssm_x.obs.width.get(),
        link_width: e.link_width,
    }
}

fn rate_config(ts: i32) -> i32 {
    match ts {
        x if x == TS_DATA_RATE_GEN1 as i32 => CONFIG_DATA_RATE_GEN1 as i32,
        x if x == TS_DATA_RATE_GEN2 as i32 => CONFIG_DATA_RATE_GEN2 as i32,
        x if x == TS_DATA_RATE_GEN3 as i32 => CONFIG_DATA_RATE_GEN3 as i32,
        x if x == TS_DATA_RATE_GEN4 as i32 => CONFIG_DATA_RATE_GEN4 as i32,
        x if x == TS_DATA_RATE_GEN5 as i32 => CONFIG_DATA_RATE_GEN5 as i32,
        x if x == TS_DATA_RATE_GEN6 as i32 => CONFIG_DATA_RATE_GEN6 as i32,
        x if x == TS_DATA_RATE_GEN7 as i32 => CONFIG_DATA_RATE_GEN7 as i32,
        _ => pcievhost::gen8::CONFIG_DATA_RATE_GEN8,
    }
}

async fn program(port: Port, node: u32, c: Cfg, log: Log) {
    let mut e = Engine::new(port.clone());
    e.initialise_pcie(Some(Box::new(|_, _| {})));
    port.vwrite(LINK_STATE, 0, false).await;
    let irq = register_reset_irq(&port);
    e.pcie_seed(node);
    if c.downshift {
        e.configure_pcie(CONFIG_TL_ALLOW_DOWNSHIFT, 1);
    }
    if c.negotiate {
        e.configure_pcie(CONFIG_TL_NEGOTIATE_WIDTH, 1);
    }
    if c.fail[node as usize] != 0 {
        e.configure_pcie(pcievhost::pcie::CONFIG_GEN6_LANE_FAIL, c.fail[node as usize]);
    }
    loop {
        e.send_os(IDL as i32).await;
        if irq.get() != 0 {
            break;
        }
    }
    e.configure_pcie(CONFIG_ENABLE_SKIPS as i32, 20000);
    let w = c.widths[node as usize] as i32;
    if c.train >= TS_DATA_RATE_GEN3 as i32 {
        e.configure_pcie(rate_config(c.train), 0);
    }
    e.init_link_gen(w, if c.train >= TS_DATA_RATE_GEN3 as i32 { c.train } else { TS_DATA_RATE_GEN1 as i32 }).await;
    if c.train == TS_DATA_RATE_GEN2 as i32 {
        e.ltssm_change_rate(c.train).await;
    }
    for _ in 0..200 {
        e.send_idle(1).await;
    }
    log.borrow_mut().push(snap(&e));
    for &ts in &c.seq {
        if ts >= TS_DATA_RATE_GEN3 as i32 {
            e.configure_pcie(rate_config(ts), 0);
        }
        e.ltssm_change_rate(ts).await;
        for _ in 0..200 {
            e.send_idle(1).await;
        }
        log.borrow_mut().push(snap(&e));
    }
    if node == 0 {
        port.stop(PVH_FINISH);
    }
}

/// Back-to-back wiring of `src/bin/b2b.rs` (same edge order). Returns the two nodes' snapshots (one per L0: after training,
/// then after every change).
fn run(c: &Cfg) -> [Vec<Snap>; 2] {
    let logs: [Log; 2] = [Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(Vec::new()))];
    let mk = |node: u32| {
        let (c, log) = (c.clone(), logs[node as usize].clone());
        let params = Params { node, link_width: c.widths[node as usize], endpoint: node, disable_scrambling: 0, disable_8b10b: 0 };
        Runner::new(params, move |port: Port| program(port, node, c, log))
    };
    let mut n = [mk(0), mk(1)];
    let mut last = [PinsOut::default(), PinsOut::default()];
    last[0].elec_idle_out = 0xffff;
    last[1].elec_idle_out = 0xffff;
    for e in 1..=400_000u64 {
        let not_reset = e > 3;
        let out0 = n[0].clock(PinsIn { link_in: last[1].link_out, elec_idle_in: last[1].elec_idle_out & 1, rx_detect: 0, not_reset });
        let out1 = n[1].clock(PinsIn { link_in: last[0].link_out, elec_idle_in: out0.elec_idle_out & 1, rx_detect: 0, not_reset });
        last = [out0, out1];
        if last.iter().any(|o| o.control != Control::Run) {
            return [logs[0].borrow().clone(), logs[1].borrow().clone()];
        }
    }
    panic!("no finish");
}

fn ts(g: u32) -> i32 {
    pcievhost::ltssm_rate::gen_to_ts_rate(match g {
        1 => pcievhost::ltssm_rate::PcieGen::Gen1,
        2 => pcievhost::ltssm_rate::PcieGen::Gen2,
        3 => pcievhost::ltssm_rate::PcieGen::Gen3,
        4 => pcievhost::ltssm_rate::PcieGen::Gen4,
        5 => pcievhost::ltssm_rate::PcieGen::Gen5,
        6 => pcievhost::ltssm_rate::PcieGen::Gen6,
        7 => pcievhost::ltssm_rate::PcieGen::Gen7,
        _ => pcievhost::ltssm_rate::PcieGen::Gen8,
    })
}

fn speed_cfg(train: u32, seq: &[u32], downshift: bool) -> Cfg {
    Cfg { widths: [4, 4], train: ts(train), seq: seq.iter().map(|&g| ts(g)).collect(), downshift, negotiate: false, fail: [0, 0] }
}

/// The coding, observed rate and precoding at `gen` as the option defines them: 128b/130b from Gen3, flit mode from Gen6, the
/// precoding commit only where equalization ran.
fn expect_coding(s: &Snap, g: u32) {
    assert_eq!(s.rate, ts(g), "observed rate at gen{g}");
    assert_eq!(s.use_128b130b, g >= 3, "128b/130b at gen{g}");
    assert_eq!(s.flit_mode, g >= 6, "flit mode at gen{g}");
    if g < 3 {
        assert!(!s.tx_precode, "no precoding at gen{g}");
    }
}

#[test]
fn a_downshift_switches_the_coding_back_on_both_engines() {
    for (train, seq) in [(4u32, vec![1u32]), (6, vec![3]), (3, vec![2, 4]), (8, vec![5, 2, 6, 1]), (7, vec![7, 5])] {
        let logs = run(&speed_cfg(train, &seq, true));
        for (node, log) in logs.iter().enumerate() {
            assert_eq!(log.len(), seq.len() + 1, "node {node}: one L0 per change");
            expect_coding(&log[0], train);
            for (i, &g) in seq.iter().enumerate() {
                expect_coding(&log[i + 1], g);
            }
        }
        assert_eq!(logs[0], logs[1], "gen{train} -> {seq:?}: both ends agree after every change");
    }
}

/// The negative control: without the option the engine keeps the coding it had after a change to a rate below Gen3 (128b/130b)
/// or below Gen6 (flit mode), which is what the option exists to fix. If this passed with the option off, the test above would
/// prove nothing.
#[test]
fn without_the_option_the_coding_stays() {
    let off = run(&speed_cfg(4, &[1], false));
    assert_eq!(off[0][1].rate, ts(1), "the observed rate still follows");
    assert!(off[0][1].use_128b130b, "128b/130b is kept after a change to Gen1 without the option");
    let off = run(&speed_cfg(6, &[3], false));
    assert!(off[0][1].flit_mode, "flit mode is kept after a change to Gen3 without the option");
}

/// An upward change, or a change to the same rate, is untouched by the option: the same snapshots with it on and off.
#[test]
fn the_option_does_nothing_for_upward_changes() {
    for (train, seq) in [(1u32, vec![3u32]), (2, vec![6]), (3, vec![3, 8])] {
        let on = run(&speed_cfg(train, &seq, true));
        let off = run(&speed_cfg(train, &seq, false));
        assert_eq!(on, off, "gen{train} -> {seq:?}");
    }
}

#[test]
fn selectors_collide_with_nothing() {
    assert_eq!((CONFIG_TL_ALLOW_DOWNSHIFT, CONFIG_TL_NEGOTIATE_WIDTH), (203, 204));
    let taken = [
        pcievhost::tl::CONFIG_TL_PASSTHROUGH,
        pcievhost::tl::CONFIG_TL_FC_BY_CONSUMPTION,
        pcievhost::gen8::CONFIG_DATA_RATE_GEN8,
    ];
    for s in [CONFIG_TL_ALLOW_DOWNSHIFT, CONFIG_TL_NEGOTIATE_WIDTH] {
        assert!(!taken.contains(&s) && !(0..=99).contains(&s));
    }
    assert_ne!(CONFIG_TL_ALLOW_DOWNSHIFT, CONFIG_TL_NEGOTIATE_WIDTH);
}

fn width_cfg(widths: [u32; 2], fail: [i32; 2], train: u32, negotiate: bool) -> Cfg {
    Cfg { widths, train: ts(train), seq: Vec::new(), downshift: false, negotiate, fail }
}

/// Width negotiation: both engines agree on the width, the observer reports it (`cfg_negotiated_width`) and the data path stripes
/// over exactly those lanes, at a rate that trains in Configuration alone (Gen1), through a speed change (Gen3, 128b/130b) and
/// through flit mode (Gen6, where the Gen6 degrade policy runs as well).
#[test]
fn the_link_negotiates_the_width_both_ends_can_run() {
    // (port widths, failed lanes of each node, expected width)
    let cases: [([u32; 2], [i32; 2], i32); 9] = [
        ([16, 4], [0, 0], 4),
        ([4, 16], [0, 0], 4),
        ([16, 1], [0, 0], 1),
        ([2, 8], [0, 0], 2),
        ([16, 16], [0, 0], 16),
        ([8, 8], [0xf0, 0xf0], 4),
        ([8, 8], [0, 0xf0], 4),
        ([16, 16], [0xff00, 0], 8),
        ([16, 8], [0x08, 0], 2),
    ];
    for g in [1u32, 3, 6] {
        for (widths, fail, want) in cases {
            let logs = run(&width_cfg(widths, fail, g, true));
            for (node, log) in logs.iter().enumerate() {
                let s = log.last().unwrap();
                assert_eq!((s.obs_width as i32, s.link_width), (want, want), "gen{g} widths {widths:?} fail {fail:x?}: node {node} {s:?}");
            }
        }
    }
}

/// Negative control: without the option the configured width stays (`cfg_negotiated_width` is the configured one), so
/// the x16 end of an x16/x4 link keeps striping over 16 lanes.
#[test]
fn without_the_option_the_width_is_the_configured_one() {
    let logs = run(&width_cfg([16, 16], [0xff00, 0], 1, false));
    for log in &logs {
        let s = log.last().unwrap();
        assert_eq!((s.obs_width, s.link_width), (16, 16), "{s:?}");
    }
}
