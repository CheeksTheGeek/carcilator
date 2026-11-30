// SPDX-License-Identifier: GPL-3.0-or-later
//! The second batch of opt-in link options (`pcievhost::link_opts`, docs/design/pcie-downshift.md section 4 on): lane reversal, x12,
//! Recovery.Speed with electrical idle and its fallback, autonomous speed and width changes. Two engines back to back as in
//! `link_opts.rs`, real memory-write traffic in both directions after every step (a reversed or mis-striped link would garble
//! it), and the pins watched for the electrical-idle time. No C oracle exists for these options.

use pcievhost::bus::addr::{LINK_STATE, PVH_FINISH};
use pcievhost::bus::{Control, Params, PinsIn, PinsOut};
use pcievhost::consts::*;
use pcievhost::exec::{Port, Runner};
use pcievhost::link_opts::*;
use pcievhost::ltssm::{LtssmObs, BW_AUTONOMOUS, BW_MGMT};
use pcievhost::node::Engine;
use pcievhost_scenarios::common::register_reset_irq;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
enum Step {
    /// Both ends change the speed (`ltssm_change_rate`).
    Rate(u32),
    /// Node 1 asks autonomously (`ltssm_autonomous_change`), node 0 runs its half.
    RateAuto(u32),
    /// Both ends retrain at the rate the link is at (`ltssm_retrain`).
    Retrain,
    /// Both ends change the width (`ltssm_change_width`).
    Width(i32),
    /// Node 1 asks autonomously (`ltssm_autonomous_width`), node 0 runs its half.
    WidthAuto(i32),
}

#[derive(Clone)]
struct Cfg {
    widths: [u32; 2],
    /// Generation the link is trained to.
    train: u32,
    steps: Vec<Step>,
    downshift: bool,
    /// Negotiate the width (on unless a test says otherwise).
    negotiate: bool,
    /// The wires cross over the lowest `wire_rev` lanes (0: straight).
    wire_rev: u32,
    /// Lane reversal supported by each end.
    reversal: [bool; 2],
    x12: bool,
    speed_ei: bool,
    /// `CONFIG_TL_FAIL_RATE` of each end.
    fail_rate: [i32; 2],
    /// Node 1's `CONFIG_TL_AUTONOMOUS` is on (capability at 0x60); `hasd`/`hawd`: its Hardware Autonomous Speed/Width Disable bits.
    autonomous: bool,
    hasd: bool,
    hawd: bool,
}

impl Default for Cfg {
    fn default() -> Self {
        Cfg {
            widths: [4, 4],
            train: 1,
            steps: Vec::new(),
            downshift: false,
            negotiate: true,
            wire_rev: 0,
            reversal: [false; 2],
            x12: false,
            speed_ei: false,
            fail_rate: [0; 2],
            autonomous: false,
            hasd: false,
            hawd: false,
        }
    }
}

/// What one engine shows at L0 after a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snap {
    rate: i32,
    use_128b130b: bool,
    flit_mode: bool,
    obs_width: u8,
    link_width: i32,
    lane_reversed: bool,
    eq_complete: bool,
    fallbacks: u32,
    eios_sent: u32,
    /// LTSSM substate watchdogs that expired so far (a state that only ended by giving up).
    watchdogs: u32,
    /// `LtssmObs::bw_events` taken since the previous snapshot.
    bw: u8,
    /// The memory writes of the partner arrived byte-exact.
    traffic_ok: bool,
    /// What an autonomous request of this step returned (always true for the others).
    accepted: bool,
}

#[derive(Default)]
struct Out {
    snaps: Vec<Snap>,
    obs: Option<Rc<LtssmObs>>,
}

type Log = Rc<RefCell<Out>>;

fn ts(g: u32) -> i32 {
    use pcievhost::ltssm_rate::{gen_to_ts_rate, PcieGen};
    gen_to_ts_rate(match g {
        1 => PcieGen::Gen1,
        2 => PcieGen::Gen2,
        3 => PcieGen::Gen3,
        4 => PcieGen::Gen4,
        5 => PcieGen::Gen5,
        6 => PcieGen::Gen6,
        7 => PcieGen::Gen7,
        _ => PcieGen::Gen8,
    })
}

fn rate_config(g: u32) -> i32 {
    match g {
        1 => CONFIG_DATA_RATE_GEN1 as i32,
        2 => CONFIG_DATA_RATE_GEN2 as i32,
        3 => CONFIG_DATA_RATE_GEN3 as i32,
        4 => CONFIG_DATA_RATE_GEN4 as i32,
        5 => CONFIG_DATA_RATE_GEN5 as i32,
        6 => CONFIG_DATA_RATE_GEN6 as i32,
        7 => CONFIG_DATA_RATE_GEN7 as i32,
        _ => pcievhost::gen8::CONFIG_DATA_RATE_GEN8,
    }
}

fn pattern(from: u32, round: u32) -> Vec<u16> {
    (0..64u32).map(|i| ((i * 7 + from * 31 + round * 13 + 5) & 0xff) as u16).collect()
}

/// Both nodes write 64 bytes to the partner's memory and check the partner's write arrived.
async fn traffic(e: &mut Engine, node: u32, round: u32) -> bool {
    let base = |from: u32| 0x1000_0000u64 + u64::from(from) * 0x1000 + u64::from(round) * 0x100;
    e.mem_write(base(node), &pattern(node, round), 64, 0, 0x100 * node, false).await;
    // (the partner may have finished its training some thousand clocks after this end)
    let mut got = vec![0u16; 64];
    for _ in 0..200 {
        e.send_idle(50).await;
        e.read_ram_byte_block(base(1 - node), &mut got, 64);
        if got == pattern(1 - node, round) {
            // and let the partner's own check see this end's write before the next step starts
            e.send_idle(600).await;
            return true;
        }
    }
    false
}

fn snap(e: &Engine, traffic_ok: bool, accepted: bool) -> Snap {
    let o = &e.ltssm_x.obs;
    Snap {
        rate: o.rate.get(),
        use_128b130b: e.usrconf.use_128b130b != 0,
        flit_mode: e.usrconf.flit_mode_enable != 0,
        obs_width: o.width.get(),
        link_width: e.link_width,
        lane_reversed: o.lane_reversed.get(),
        eq_complete: o.eq_complete.get(),
        fallbacks: o.speed_fallbacks.get(),
        eios_sent: o.eios_sent.get(),
        watchdogs: o.watchdog_timeouts.get(),
        bw: o.bw_events.take(),
        traffic_ok,
        accepted,
    }
}

async fn program(port: Port, node: u32, c: Cfg, log: Log) {
    let mut e = Engine::new(port.clone());
    log.borrow_mut().obs = Some(e.ltssm_x.obs.clone());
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
    if c.reversal[node as usize] {
        e.configure_pcie(CONFIG_TL_LANE_REVERSAL, 1);
    }
    if c.x12 {
        e.configure_pcie(CONFIG_TL_X12, 1);
    }
    if c.speed_ei {
        e.configure_pcie(CONFIG_TL_SPEED_EI, 1);
    }
    if c.fail_rate[node as usize] != 0 {
        e.configure_pcie(CONFIG_TL_FAIL_RATE, c.fail_rate[node as usize]);
    }
    if c.autonomous && node == 1 {
        e.configure_pcie(CONFIG_TL_AUTONOMOUS, 0x60);
        e.write_config_space(0x60 + 0x30, if c.hasd { 1 << 5 } else { 0 });
        e.write_config_space(0x60 + 0x10, if c.hawd { 1 << 9 } else { 0 });
    }
    loop {
        e.send_os(IDL as i32).await;
        if irq.get() != 0 {
            break;
        }
    }
    if c.train >= 3 {
        e.configure_pcie(CONFIG_ENABLE_SKIPS as i32, 20000);
    }
    let w = c.widths[node as usize] as i32;
    if c.train >= 3 {
        e.configure_pcie(rate_config(c.train), 0);
    }
    e.init_link_gen(w, if c.train >= 3 { ts(c.train) } else { ts(1) }).await;
    if c.train == 2 {
        e.ltssm_change_rate(ts(2)).await;
    }
    e.init_fc().await;
    // (the two ends leave their training some hundreds of clocks apart when the ports differ in width)
    e.send_idle(3000).await;
    let ok = traffic(&mut e, node, 0).await;
    log.borrow_mut().snaps.push(snap(&e, ok, true));
    for (k, &st) in c.steps.iter().enumerate() {
        let mut accepted = true;
        match st {
            Step::Rate(g) => {
                if g >= 3 {
                    e.configure_pcie(rate_config(g), 0);
                }
                e.ltssm_change_rate(ts(g)).await;
            }
            Step::RateAuto(g) => {
                if g >= 3 {
                    e.configure_pcie(rate_config(g), 0);
                }
                if node == 1 {
                    accepted = e.ltssm_autonomous_change(ts(g)).await;
                } else if !c.hasd {
                    e.ltssm_change_rate(ts(g)).await;
                }
            }
            Step::Retrain => e.ltssm_retrain().await,
            Step::Width(n) => e.ltssm_change_width(n, false).await,
            Step::WidthAuto(n) => {
                if node == 1 {
                    accepted = e.ltssm_autonomous_width(n).await;
                } else if !(c.hawd && n < i32::from(e.ltssm_x.obs.width.get())) {
                    // (node 1 refuses a narrowing under Hardware Autonomous Width Disable, so its partner has no half to run; a widening runs)
                    e.ltssm_change_width(n, false).await;
                }
            }
        }
        for _ in 0..200 {
            e.send_idle(1).await;
        }
        let ok = traffic(&mut e, node, k as u32 + 1).await;
        log.borrow_mut().snaps.push(snap(&e, ok, accepted));
    }
    if node == 0 {
        // (node 1 may still be in its last check)
        e.send_idle(20000).await;
        port.stop(PVH_FINISH);
    }
}

/// What the harness saw on the pins of one node.
#[derive(Default, Clone, Debug)]
struct Pins {
    /// The longest run of engine clocks with every lane of the node in electrical idle, after the link first came up.
    max_ei_run: u32,
    /// Runs (of at least 8 clocks) of that kind.
    ei_runs: u32,
}

struct Result2 {
    snaps: [Vec<Snap>; 2],
    pins: [Pins; 2],
}

/// [`run_raw`] for a run that must train cleanly: no LTSSM substate watchdog may have expired in it (a state that only ended by
/// giving up would otherwise pass for a trained link).
fn run(c: &Cfg) -> Result2 {
    let r = run_raw(c).unwrap_or_else(|e| panic!("{e}"));
    for (node, s) in r.snaps.iter().enumerate() {
        assert!(s.iter().all(|x| x.watchdogs == 0), "node {node}: an LTSSM substate watchdog expired: {s:?}");
    }
    r
}

/// Back-to-back wiring of `src/bin/b2b.rs` (same edge order), with the wires crossed over the lowest `wire_rev` lanes when asked.
/// `Err` when the simulation does not finish.
fn run_raw(c: &Cfg) -> Result<Result2, String> {
    let logs: [Log; 2] = [Rc::new(RefCell::new(Out::default())), Rc::new(RefCell::new(Out::default()))];
    let mk = |node: u32| {
        let (c, log) = (c.clone(), logs[node as usize].clone());
        let params = Params { node, link_width: c.widths[node as usize], endpoint: node, disable_scrambling: 0, disable_8b10b: 0 };
        Runner::new(params, move |port: Port| program(port, node, c, log))
    };
    let mut n = [mk(0), mk(1)];
    let mut last = [PinsOut::default(), PinsOut::default()];
    last[0].elec_idle_out = 0xffff;
    last[1].elec_idle_out = 0xffff;
    let w = c.wire_rev as usize;
    let cross = |o: &PinsOut| {
        let mut l = o.link_out;
        l[..w].copy_from_slice(&o.link_out[..w]);
        l[..w].reverse();
        l
    };
    let mut pins = [Pins::default(), Pins::default()];
    let mut run = [0u32; 2];
    for e in 1..=2_000_000u64 {
        let not_reset = e > 3;
        let out0 = n[0].clock(PinsIn { link_in: cross(&last[1]), elec_idle_in: last[1].elec_idle_out & 1, rx_detect: 0, not_reset });
        let out1 = n[1].clock(PinsIn { link_in: cross(&out0), elec_idle_in: out0.elec_idle_out & 1, rx_detect: 0, not_reset });
        last = [out0, out1];
        for k in 0..2 {
            let up = !logs[k].borrow().snaps.is_empty();
            let mask = if c.widths[k] >= 16 { 0xffffu16 } else { (1u16 << c.widths[k]) - 1 };
            if up && last[k].elec_idle_out & mask == mask {
                run[k] += 1;
                pins[k].max_ei_run = pins[k].max_ei_run.max(run[k]);
                if run[k] == 8 {
                    pins[k].ei_runs += 1;
                }
            } else {
                run[k] = 0;
            }
        }
        if last.iter().any(|o| o.control != Control::Run) {
            return Ok(Result2 { snaps: [logs[0].borrow().snaps.clone(), logs[1].borrow().snaps.clone()], pins });
        }
    }
    let wd: Vec<u32> = logs.iter().map(|l| l.borrow().obs.as_ref().map_or(0, |o| o.watchdog_timeouts.get())).collect();
    Err(format!("no finish; LTSSM watchdogs expired: {wd:?}"))
}

// ---------------------------------------------------------------------------------------------------------------------------
// lane reversal and x12
// ---------------------------------------------------------------------------------------------------------------------------

/// Lane reversal at x4, x8 and x16, at a rate that trains in Configuration alone (Gen1) and through a speed change to 128b/130b
/// (Gen3): the wires are crossed over the negotiated width, the upstream port finds the reversal in Configuration.Lanenum.Wait, and
/// memory writes in both directions arrive byte-exact (every symbol, scrambler seed and lane number run in logical order).
#[test]
fn lanes_reversed_at_x4_x8_x16_still_carry_traffic() {
    for g in [1u32, 3] {
        for w in [4u32, 8, 16] {
            let r = run(&Cfg { widths: [w, w], train: g, wire_rev: w, reversal: [true, true], ..Cfg::default() });
            for (node, s) in r.snaps.iter().enumerate() {
                let s = s.last().unwrap();
                assert_eq!((s.obs_width as u32, s.link_width as u32), (w, w), "gen{g} x{w} node {node}");
                assert!(s.traffic_ok, "gen{g} x{w} node {node}: the partner's memory write did not arrive: {s:?}");
                assert_eq!(s.watchdogs, 0, "gen{g} x{w} node {node}: Configuration converges on its own, not by a watchdog");
                assert_eq!(s.lane_reversed, node == 1, "gen{g} x{w}: the upstream port (node 1) reverses its lanes, the downstream one does not: node {node}");
            }
        }
    }
}

/// A reversed x4 link of a x16 port: reversal over the negotiated lanes only.
#[test]
fn a_reversed_narrow_link_in_a_wide_port() {
    let r = run(&Cfg { widths: [16, 4], train: 1, wire_rev: 4, reversal: [true, true], ..Cfg::default() });
    for (node, s) in r.snaps.iter().enumerate() {
        let s = s.last().unwrap();
        assert_eq!(s.obs_width, 4, "node {node}");
        assert!(s.traffic_ok, "node {node}: {s:?}");
        assert_eq!(s.watchdogs, 0, "node {node}: no watchdog");
    }
    assert!(r.snaps[1][0].lane_reversed);
}

/// Negative controls: crossed wires with an upstream port that lacks the option do not train (both ends only leave Configuration
/// by expired watchdogs and the run does not finish), straight wires with the option on are not reversed, and the option is inert
/// there (nothing in the snapshot differs from a plain run).
#[test]
fn reversal_is_detected_not_assumed() {
    let straight = run(&Cfg { widths: [8, 8], reversal: [true, true], ..Cfg::default() });
    assert!(straight.snaps.iter().all(|s| !s[0].lane_reversed && s[0].traffic_ok), "straight wires with the option on");
    let plain = run(&Cfg { widths: [8, 8], ..Cfg::default() });
    assert_eq!(straight.snaps[0], plain.snaps[0], "the option changes nothing on straight wires");
    assert_eq!(straight.snaps[1], plain.snaps[1]);
    // crossed wires, option off at the upstream port: Configuration never converges, so the traffic never starts
    let c = Cfg { widths: [8, 8], wire_rev: 8, reversal: [true, false], ..Cfg::default() };
    // (what happens: both ends' Lanenum.Wait/Accept give up on the 20000-iteration watchdog, over and over, and the two programs
    // never get a link that carries their traffic: the simulation does not finish)
    let r = run_raw(&c);
    match r {
        Err(e) => assert!(e.starts_with("no finish; LTSSM watchdogs expired: [") && !e.contains("[0,") && !e.contains(", 0]"), "{e}"),
        Ok(r) => panic!("crossed wires without reversal support trained: {:?}", r.snaps[1].last()),
    }
}

/// x12 joins the ladder: x12/x12, x16/x12 and x12/x16 settle at x12 (and carry traffic at Gen1 and Gen3), and without the option
/// the same ports settle at x8; at a flit rate (Gen6) x12 settles at x8 even with the option.
#[test]
fn x12_is_a_width_when_enabled() {
    for g in [1u32, 3] {
        for widths in [[12u32, 12], [16, 12], [12, 16]] {
            let r = run(&Cfg { widths, train: g, x12: true, ..Cfg::default() });
            for (node, s) in r.snaps.iter().enumerate() {
                let s = s.last().unwrap();
                assert_eq!((s.obs_width, s.link_width), (12, 12), "gen{g} {widths:?} node {node}: {s:?}");
                assert!(s.traffic_ok, "gen{g} {widths:?} node {node}: traffic over 12 lanes {s:?}");
            }
        }
        let r = run(&Cfg { widths: [12, 12], train: g, x12: false, ..Cfg::default() });
        let s = r.snaps[0].last().unwrap();
        assert_eq!(s.obs_width, 8, "gen{g}: without the option x12 falls to x8");
        assert!(s.traffic_ok);
    }
    let r = run(&Cfg { widths: [16, 12], train: 6, x12: true, ..Cfg::default() });
    for s in &r.snaps {
        assert_eq!(s.last().unwrap().obs_width, 8, "a flit rate has no x12");
    }
}

/// Ports of different widths negotiate down to the narrower and carry traffic both ways, including x12 (Gen1 with the default skip
/// interval, Gen3). The harness keeps the default skip interval at 8b/10b on purpose: the 16-bit scrambler of 8b/10b advances per
/// lane of a row, the wider end counted rows of its full width until Configuration narrowed it, so the two ends' scramblers stay
/// out of step until the next COM, which with a very long skip interval (20000 symbols, what the Gen3+ runs set) is a long time
/// (docs/design/pcie-downshift.md, W9).
#[test]
fn a_wide_port_with_a_narrower_partner_carries_traffic_both_ways() {
    for g in [1u32, 3] {
        for (widths, want) in [([16u32, 12], 12u32), ([12, 16], 12), ([16, 8], 8), ([8, 16], 8), ([16, 4], 4), ([4, 16], 4)] {
            let r = run(&Cfg { widths, train: g, x12: true, ..Cfg::default() });
            for (node, s) in r.snaps.iter().enumerate() {
                let s = s.last().unwrap();
                assert_eq!((u32::from(s.obs_width), s.link_width as u32), (want, want), "gen{g} {widths:?} node {node}");
                assert!(s.traffic_ok, "gen{g} {widths:?} node {node}: {s:?}");
            }
        }
    }
}

#[test]
fn the_ladder_with_x12() {
    assert_eq!(negotiated_width_x12(0xfff, 16, true), 12);
    assert_eq!(negotiated_width_x12(0xfff, 16, false), 8);
    assert_eq!(negotiated_width_x12(0xffff, 16, true), 16);
    assert_eq!(negotiated_width_x12(0x0fff, 12, true), 12);
    assert_eq!(negotiated_width_x12(0x07ff, 16, true), 8);
    assert_eq!(negotiated_width_x12(0xffff, 12, true), 12);
}

// ---------------------------------------------------------------------------------------------------------------------------
// Recovery.Speed with electrical idle, and the fallback
// ---------------------------------------------------------------------------------------------------------------------------

fn expect_coding(s: &Snap, g: u32) {
    assert_eq!(s.rate, ts(g), "observed rate at gen{g}: {s:?}");
    assert_eq!(s.use_128b130b, g >= 3, "128b/130b at gen{g}");
    assert_eq!(s.flit_mode, g >= 6, "flit mode at gen{g}");
}

/// Every speed change of the downshift matrix runs the same with Recovery.Speed's electrical idle: the coding and rate after each
/// change, both ends agreeing, traffic byte-exact before and after; the pins show EIOS then electrical idle of at least 800 ns of
/// the rate being left at every change, and the same run without the option shows no such idle.
#[test]
fn recovery_speed_holds_electrical_idle_and_keeps_the_matrix() {
    for (train, seq) in [(1u32, vec![3u32]), (2, vec![4]), (4, vec![1]), (6, vec![3]), (3, vec![2, 4]), (5, vec![2, 6, 1]), (8, vec![5, 2])] {
        let c = Cfg { train, steps: seq.iter().map(|&g| Step::Rate(g)).collect(), downshift: true, speed_ei: true, ..Cfg::default() };
        let r = run(&c);
        for node in 0..2 {
            let log = &r.snaps[node];
            assert_eq!(log.len(), seq.len() + 1, "node {node}");
            expect_coding(&log[0], train);
            let mut from = train;
            for (i, &g) in seq.iter().enumerate() {
                expect_coding(&log[i + 1], g);
                if g != from {
                    assert_eq!(log[i + 1].eios_sent, log[i].eios_sent + 1, "gen{train} -> {seq:?}: one EIOS sequence per change (node {node})");
                }
                assert!(log[i + 1].traffic_ok, "gen{train} -> {seq:?} step {i} node {node}: traffic {:?}", log[i + 1]);
                from = g;
            }
            // the longest idle of the run is at least the minimum of the rate left (the slowest rate of the chain bounds it)
            let mut left = train;
            let mut need = 0;
            for &g in &seq {
                if g != left {
                    need = need.max(speed_ei_ticks(ts(left)) as u32);
                }
                left = g;
            }
            assert!(r.pins[node].max_ei_run >= need, "gen{train} -> {seq:?} node {node}: idle {} < {}", r.pins[node].max_ei_run, need);
            assert!(r.pins[node].ei_runs as usize >= seq.iter().zip(std::iter::once(&train).chain(seq.iter())).filter(|(a, b)| a != b).count());
        }
        assert_eq!(r.snaps[0], r.snaps[1], "both ends agree");
        // negative control: without the option there is no electrical idle at a speed change
        let off = run(&Cfg { speed_ei: false, ..c.clone() });
        assert_eq!(off.snaps[0].last().unwrap().eios_sent, 0);
        assert!(off.pins[0].max_ei_run < 8, "gen{train} -> {seq:?}: the option-off run has no electrical idle ({})", off.pins[0].max_ei_run);
    }
}

#[test]
fn the_electrical_idle_minimum_is_800_ns_of_the_rate_left() {
    let t = |g: u32| speed_ei_ticks(ts(g));
    assert_eq!((t(1), t(2), t(3), t(4), t(5)), (200, 400, 800, 1600, 3200));
    assert_eq!((t(6), t(7), t(8)), (6400, 12800, 25600));
    // the fallback minimum is 6 us (successful_speed_negotiation = 0b), 7.5 times as long
    let f = |g: u32| speed_ei_ticks_ns(ts(g), SPEED_EI_MIN_FALLBACK_NS);
    assert_eq!((f(1), f(2), f(3), f(4)), (1500, 3000, 6000, 12000));
}

/// A speed change whose RcvrLock fails at the new rate returns both ends to the previous rate: the failure is injected at one end
/// (its lane drives nothing at that rate), the step ends at the old rate and coding on both ends with a fallback counted and the
/// Link Bandwidth Management event raised, the traffic still passes, and a later change to a rate that works succeeds.
#[test]
fn a_failed_lock_at_the_new_rate_falls_back_to_the_previous_one() {
    // (train, failing target, which end fails, follow-up change)
    let cases: [(u32, u32, usize, u32); 5] = [(1, 3, 1, 2), (3, 4, 0, 5), (2, 4, 1, 3), (4, 2, 1, 3), (6, 3, 0, 4)];
    for (train, bad, who, then) in cases {
        let mut fail_rate = [0; 2];
        fail_rate[who] = bad as i32;
        let c = Cfg { train, steps: vec![Step::Rate(bad), Step::Rate(then)], downshift: true, speed_ei: true, fail_rate, ..Cfg::default() };
        let r = run(&c);
        for node in 0..2 {
            let log = &r.snaps[node];
            expect_coding(&log[1], train);
            assert_eq!(log[1].fallbacks, 1, "gen{train} -> gen{bad} (fails at node {who}): node {node} fell back once");
            assert_eq!(log[1].bw & BW_MGMT, BW_MGMT, "the fallback is a Link Bandwidth Management event");
            assert_eq!(log[1].bw & BW_AUTONOMOUS, 0);
            assert!(log[1].traffic_ok, "gen{train} -> gen{bad} node {node}: traffic after the fallback {:?}", log[1]);
            assert_eq!(log[1].eios_sent - log[0].eios_sent, 2, "EIOS for the change and again for the fallback");
            // PCIe Base 6.0 4.2.7.4.3: the fallback entry to Recovery.Speed (successful_speed_negotiation = 0b) idles for at least
            // 6 us of the rate being left, which is the failed new rate
            let fb = speed_ei_ticks_ns(ts(bad), SPEED_EI_MIN_FALLBACK_NS) as u32;
            assert!(r.pins[node].max_ei_run >= fb, "gen{train} -> gen{bad} node {node}: longest idle {} < the {} of the 6 us fallback minimum", r.pins[node].max_ei_run, fb);
            expect_coding(&log[2], then);
            assert_eq!(log[2].fallbacks, 1, "the later change did not fall back");
            assert!(log[2].traffic_ok, "gen{train} -> gen{then} node {node}: {:?}", log[2]);
        }
        assert_eq!(r.snaps[0].iter().map(|s| (s.rate, s.use_128b130b)).collect::<Vec<_>>(), r.snaps[1].iter().map(|s| (s.rate, s.use_128b130b)).collect::<Vec<_>>());
    }
}

/// After a fallback the link is at the previous rate and what recovers "at the current rate" must know it: a plain retrain and
/// width changes after the fallback keep that rate (the engine's record of the committed rate is the rate the link is at, not the
/// target that failed), start no speed change (no further EIOS sequence) and fall back no further.
#[test]
fn after_a_fallback_a_retrain_and_width_changes_stay_at_the_rate_the_link_is_at() {
    for (train, bad, who) in [(1u32, 3u32, 1usize), (3, 4, 0), (4, 2, 1), (5, 3, 0)] {
        let mut fail_rate = [0; 2];
        fail_rate[who] = bad as i32;
        let steps = vec![Step::Rate(bad), Step::Retrain, Step::Width(4), Step::Retrain, Step::Width(8)];
        let c = Cfg { widths: [8, 8], train, steps, downshift: true, speed_ei: true, fail_rate, ..Cfg::default() };
        let r = run(&c);
        for node in 0..2 {
            let log = &r.snaps[node];
            assert_eq!(log.len(), 6, "gen{train} -> gen{bad} node {node}");
            assert_eq!(log[1].fallbacks, 1, "gen{train} -> gen{bad} node {node}: the change fell back");
            for (i, w) in [(1usize, 8u8), (2, 8), (3, 4), (4, 4), (5, 8)] {
                expect_coding(&log[i], train);
                assert_eq!(log[i].obs_width, w, "gen{train} node {node} step {i}");
                assert_eq!(log[i].fallbacks, 1, "gen{train} node {node} step {i}: no second fallback");
                assert_eq!(log[i].eios_sent, log[1].eios_sent, "gen{train} node {node} step {i}: no further speed change, so no further EIOS");
                assert!(log[i].traffic_ok, "gen{train} node {node} step {i}: {:?}", log[i]);
            }
        }
    }
}

/// Negative control: the same failure injection without the option is not acted on (the option is what models the fallback), and
/// a speed change that does not fail never falls back.
#[test]
fn no_fallback_without_a_failure() {
    let c = Cfg { train: 1, steps: vec![Step::Rate(3)], speed_ei: true, fail_rate: [0, 4], ..Cfg::default() };
    let r = run(&c);
    for s in &r.snaps {
        assert_eq!(s[1].fallbacks, 0);
        expect_coding(&s[1], 3);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------
// autonomous speed and width changes
// ---------------------------------------------------------------------------------------------------------------------------

/// The endpoint asks for a speed change on its own: both ends see a Link Autonomous Bandwidth Status event (and not Link Bandwidth
/// Management Status, which is for a retrain started through Retrain Link and for changes that correct unreliable operation); a change the root complex asked for (the same steps through `Step::Rate`) raises none. Hardware Autonomous Speed
/// Disable makes the endpoint refuse (the link stays where it was, no event).
#[test]
fn an_autonomous_speed_change_sets_the_bandwidth_events() {
    for (train, to) in [(1u32, 2u32), (3, 4), (4, 3), (1, 3)] {
        let auto = run(&Cfg { train, steps: vec![Step::RateAuto(to)], downshift: true, speed_ei: true, autonomous: true, ..Cfg::default() });
        let plain = run(&Cfg { train, steps: vec![Step::Rate(to)], downshift: true, speed_ei: true, autonomous: true, ..Cfg::default() });
        for node in 0..2 {
            let a = &auto.snaps[node][1];
            assert_eq!(a.bw, BW_AUTONOMOUS, "an autonomous change raises Link Autonomous Bandwidth Status only: gen{train} -> gen{to} node {node}");
            expect_coding(a, to);
            assert!(a.traffic_ok && a.accepted);
            let p = &plain.snaps[node][1];
            assert_eq!(p.bw, 0, "a requested change is not autonomous: gen{train} -> gen{to} node {node}");
            expect_coding(p, to);
        }
    }
    let refused = run(&Cfg { train: 3, steps: vec![Step::RateAuto(4)], autonomous: true, hasd: true, ..Cfg::default() });
    assert!(!refused.snaps[1][1].accepted, "Hardware Autonomous Speed Disable is respected");
    for s in &refused.snaps {
        expect_coding(&s[1], 3);
        assert_eq!(s[1].bw, 0);
        assert!(s[1].traffic_ok);
    }
    // the option off: the request is refused too
    let off = run(&Cfg { train: 3, steps: vec![Step::RateAuto(4)], autonomous: false, hasd: true, ..Cfg::default() });
    assert!(!off.snaps[1][1].accepted);
}

/// An autonomous width change (narrower, then wider again by a requested one): the data path follows on both ends, traffic passes
/// at every width, the events appear for the autonomous one only; Hardware Autonomous Width Disable is respected.
#[test]
fn an_autonomous_width_change_narrows_and_widens_the_link() {
    for g in [1u32, 3] {
        let c = Cfg { widths: [16, 16], train: g, steps: vec![Step::WidthAuto(4), Step::Width(16), Step::WidthAuto(8)], autonomous: true, ..Cfg::default() };
        let r = run(&c);
        for node in 0..2 {
            let log = &r.snaps[node];
            assert_eq!(log.len(), 4);
            for (i, (w, bw)) in [(16u8, 0u8), (4, BW_AUTONOMOUS), (16, 0), (8, BW_AUTONOMOUS)].into_iter().enumerate() {
                assert_eq!((log[i].obs_width, log[i].link_width), (w, i32::from(w)), "gen{g} step {i} node {node}: {:?}", log[i]);
                assert_eq!(log[i].bw, if i == 0 { 0 } else { bw }, "gen{g} step {i} node {node}");
                assert!(log[i].traffic_ok, "gen{g} step {i} node {node}: traffic at x{w} {:?}", log[i]);
                assert_eq!(log[i].rate, ts(g), "a width change keeps the rate");
            }
        }
    }
    let refused = run(&Cfg { widths: [8, 8], train: 1, steps: vec![Step::WidthAuto(2)], autonomous: true, hawd: true, ..Cfg::default() });
    assert!(!refused.snaps[1][1].accepted, "Hardware Autonomous Width Disable is respected");
    assert_eq!(refused.snaps[0][1].obs_width, 8);
}

/// PCIe Base 6.0 4.2.7.5: Hardware Autonomous Width Disable forbids reducing the width for non-reliability reasons; an up-size to the
/// configured width stays allowed (the L0p rules even require it). Narrowed by a requested change, the link widens autonomously
/// with the bit set, and a further autonomous narrowing is refused.
#[test]
fn hardware_autonomous_width_disable_forbids_only_a_reduction() {
    let r = run(&Cfg { widths: [16, 16], train: 1, steps: vec![Step::Width(4), Step::WidthAuto(16), Step::WidthAuto(8)], autonomous: true, hawd: true, ..Cfg::default() });
    assert!(r.snaps[1][2].accepted, "an autonomous widening is allowed with Hardware Autonomous Width Disable set");
    assert_eq!((r.snaps[0][2].obs_width, r.snaps[1][2].obs_width), (16, 16));
    assert!(!r.snaps[1][3].accepted, "an autonomous narrowing is refused");
    assert_eq!(r.snaps[0][3].obs_width, 16);
}

#[test]
fn selectors_of_the_second_batch_collide_with_nothing() {
    let all = [
        CONFIG_TL_ALLOW_DOWNSHIFT,
        CONFIG_TL_NEGOTIATE_WIDTH,
        CONFIG_TL_LANE_REVERSAL,
        CONFIG_TL_X12,
        CONFIG_TL_SPEED_EI,
        CONFIG_TL_AUTONOMOUS,
        CONFIG_TL_FAIL_RATE,
        pcievhost::tl::CONFIG_TL_PASSTHROUGH,
        pcievhost::tl::CONFIG_TL_FC_BY_CONSUMPTION,
        pcievhost::gen8::CONFIG_DATA_RATE_GEN8,
    ];
    for (i, a) in all.iter().enumerate() {
        assert!(!(0..=99).contains(a), "{a} is in the C range");
        for b in &all[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_eq!(LANE_REVERSE, 211, "the wrapper register follows PVH's BLOCK_MODE (210)");
}
