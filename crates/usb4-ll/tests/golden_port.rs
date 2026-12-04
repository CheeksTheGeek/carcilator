// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop, clippy::type_complexity)]
//! Golden traces of the Port: one hash of everything a Port puts on the wire (every lane word and sideband level of both directions, every unit), of its notes with their instants and of its
//! counters, for a set of complete scenarios (Lane Initialization, Training, Lane Bonding, CL0s / CL1 / CL2 entry and exit, Time Sync Notification, an asymmetric transition and a Link Recovery
//! at Gen 4; every injected defect of `port::fault` on a Gen 2 / Gen 3 and on a Gen 4 Link).
//!
//! What it pins: a Link of correct Ports, every one of whose runs the checker accepts with no rule violated (`clean.rs`, `iface.rs`, the clause-level tests), puts exactly these words on the
//! wire at exactly these instants. The expected hashes (`golden_port.txt`) were written from a tree in which every rule test and the mutation runs of `docs/ref/usb4-ll/mutation-report.md`
//! hold; a change of the Port that moves one unit of one word, one note or one counter in any of these scenarios fails here, so the exact counts and instants of a Port flow that no clause
//! fixes ("at least 16 TS2": the Port sends exactly 16) are held at the value of the reference Port (defined here: the specification states minima and windows, the Port picks a value). The
//! file is rewritten with `GOLDEN_UPDATE=1 cargo test -p usb4-ll --test golden_port` after a deliberate change, and the change is then reviewed with the rule tests.
//! Written for the survivors of `tools/usb4-ll/mutate_port.py` on `port.rs`.
mod common;
use common::Pair;
use std::collections::BTreeMap;
use usb4_ll::line::*;
use usb4_ll::port::Cfg;
use usb4_ll::t::*;

struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf29ce484222325)
    }
    fn b(&mut self, x: u64) {
        for i in 0..8 {
            self.0 ^= (x >> (8 * i)) & 0xFF;
            self.0 = self.0.wrapping_mul(0x100000001b3);
        }
    }
    fn word(&mut self, w: &Word) {
        self.b(w.kind as u64 | (w.s as u64) << 8 | (w.first as u64) << 16 | (w.unk as u64) << 17);
        self.b(w.d as u64);
        self.b((w.d >> 64) as u64);
    }
    fn pins(&mut self, p: &Pins) {
        for w in &p.lane {
            self.word(w);
        }
        self.b(match p.sb {
            None => 2,
            Some(false) => 0,
            Some(true) => 1,
        } | (p.ssc as u64) << 4);
    }
    fn s(&mut self, s: &str) {
        for c in s.bytes() {
            self.b(c as u64);
        }
        self.b(0xFFFF);
    }
}

#[derive(Clone, Copy)]
enum Base {
    G2,
    G3,
    G3Fec,
    G2x2,
    G3x2,
    G4,
}

fn cfgs(b: Base, fa: u32, fb: u32) -> (Cfg, Cfg) {
    let (mut a, mut c) = Pair::default_cfgs(20);
    for x in [&mut a, &mut c] {
        x.ll.cl1_enable = true;
        x.ll.cl0s_enable = true;
        match b {
            Base::G2 => {
                x.lanes = 1;
                x.gen3 = false;
                x.rsfec2 = false;
            }
            Base::G3 => {
                x.lanes = 1;
                x.rsfec3 = false;
            }
            Base::G3Fec => {
                x.lanes = 1;
                x.rsfec3 = true;
            }
            Base::G2x2 => {
                x.lanes = 2;
                x.gen3 = false;
                x.rsfec2 = true;
            }
            Base::G3x2 => {
                x.lanes = 2;
                x.rsfec3 = true;
                x.rsfec2 = true;
                x.ll.cl2_enable = true;
            }
            Base::G4 => {
                x.gen4 = true;
                x.cable_gen4 = true;
                x.cable_gen3 = true;
                x.cable_asym = true;
                x.asym3tx = true;
                x.asym3rx = true;
                x.lanes = 2;
                x.ll.cl2_enable = true;
            }
        }
    }
    if matches!(b, Base::G2x2 | Base::G3x2) {
        a.ll.lane_bonding = true;
    }
    a.clx_delay = Some(20 * US);
    a.clx_exit_delay = Some(60 * US);
    c.clx_delay = Some(25 * US);
    a.tsnos_every = Some(7 * US);
    a.fault = fa;
    c.fault = fb;
    (a, c)
}

/// A perturbation of the line between the Ports, so that conditions that never bind on a symmetric zero-latency Link do (a count that the other clause of a condition always passes first, a
/// timer whose start is the later of two events): 1 / 2 / 3 lane latency in one or both directions, 4 skew between the lanes, 5 / 6 one lost unit, 7 / 8 the partner connects late.
fn perturb(p: &mut Pair, k: u8, up_hint: u64) {
    use std::collections::VecDeque;
    match k {
        1 | 2 | 3 => {
            let (da, db) = match k {
                1 => (5usize, 0usize),
                2 => (0, 11),
                _ => (3, 7),
            };
            let mut q: [VecDeque<[Word; 3]>; 2] = [VecDeque::new(), VecDeque::new()];
            p.tap = Some(Box::new(move |_, d, pins| {
                let n = if d == 0 { da } else { db };
                if n == 0 {
                    return;
                }
                q[d].push_back(pins.lane);
                pins.lane = if q[d].len() > n { q[d].pop_front().unwrap() } else { [Word::EI; 3] };
            }));
        }
        4 => {
            p.skew = [usb4_ll::skew::SkewLine::new([0, 4, 4]), usb4_ll::skew::SkewLine::new([0, 2, 2])];
        }
        5 | 6 => {
            let (dir, at) = if k == 5 { (0usize, up_hint + 30 * US) } else { (1usize, up_hint + 55 * US) };
            let mut done = false;
            p.tap = Some(Box::new(move |t, d, pins| {
                if d == dir && !done && t >= at && pins.lane[0].kind == Kind::Blk {
                    done = true;
                    pins.lane[0] = Word::EI;
                }
            }));
        }
        _ => {
            let until = if k == 7 { 300 * US } else { 1_370 * US };
            p.tap = Some(Box::new(move |t, _, pins| {
                if t < until {
                    *pins = Pins::IDLE;
                }
            }));
        }
    }
}

/// The hash of one complete scenario.
fn scenario(b: Base, fa: u32, fb: u32) -> u64 {
    scenario_p(b, fa, fb, 0)
}

fn scenario_p(b: Base, fa: u32, fb: u32, k: u8) -> u64 {
    let (a, c) = cfgs(b, fa, fb);
    let g4 = matches!(b, Base::G4);
    let mut p = Pair::new(a, c);
    p.chk.cfg.tl_idle_only = false;
    if k >= 1 {
        // one lost unit / the later steps need an instant at which the Link is up: a clean run of the same Link tells it
        let up_hint = if k == 5 || k == 6 { 3_500 * US } else { 0 };
        perturb(&mut p, k, up_hint);
    }
    let mut h = Fnv::new();
    let step = |p: &mut Pair, h: &mut Fnv| {
        p.step();
        h.pins(&p.pa);
        h.pins(&p.pb);
    };
    // Lane Initialization, Training, Bonding: until both Ports are in CL0 or the time is out (a defect may keep a Link from it)
    let end_up = p.t + if g4 { 14 * MS } else { 30 * MS } + if k == 8 { 1_400 * US } else { 0 };
    while p.t < end_up && !(p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0) {
        step(&mut p, &mut h);
    }
    // the flows that follow
    let mut plan: Vec<(u64, u8)> = Vec::new();
    let t0 = p.t;
    if g4 {
        plan.push((t0 + 40 * US, 1));
        plan.push((t0 + 400 * US, 2));
    }
    let end = t0 + 700 * US;
    while p.t < end {
        for (at, what) in &plan {
            if p.t >= *at && p.t < *at + 2_000 {
                match what {
                    1 => {
                        p.a.cfg.ll.target_asym = 2;
                        p.a.cfg.ll.start_asym_flow = true;
                    }
                    _ => p.a.initiate_recovery(),
                }
            }
        }
        step(&mut p, &mut h);
    }
    for port in [&p.a, &p.b] {
        for (t, m) in &port.log {
            h.b(*t);
            h.s(m);
        }
        for v in [
            port.clx.entered as u64,
            port.clx.exited as u64,
            port.c4_entries as u64,
            port.c4_exits as u64,
            port.recoveries as u64,
            port.disconnects as u64,
            port.te_count as u64,
            port.dbe_count as u64,
            port.max_skew_ps,
            port.tsn_tx as u64,
            port.tsn_rx as u64,
            port.asym_done as u64,
            port.blocks_rx_bad,
            port.blocks_rx_corrected,
        ] {
            h.b(v);
        }
    }
    h.b(p.chk.violations().len() as u64);
    h.0
}

#[test]
fn the_defect_ids_this_file_covers_are_all_of_them() {
    let ids = fault_ids();
    assert!(ids.iter().all(|&f| f <= 80), "a defect id above 80: add its defect_* tests {ids:?}");
}

fn fault_ids() -> Vec<u32> {
    let src = include_str!("../src/port.rs");
    let start = src.find("pub mod fault {").unwrap();
    let body = &src[start..];
    let end = body.find("\n}\n").unwrap();
    body[..end]
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            let rest = l.strip_prefix("pub const ")?;
            let (_, v) = rest.split_once(": u32 = ")?;
            v.trim_end_matches(';').parse::<u32>().ok()
        })
        .collect()
}

fn golden_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden_port.txt")
}

fn load() -> BTreeMap<String, u64> {
    std::fs::read_to_string(golden_path()).map(|s| s.lines().filter_map(|l| l.split_once(' ').map(|(k, v)| (k.to_string(), u64::from_str_radix(v, 16).unwrap()))).collect()).unwrap_or_default()
}

/// Compare `got` with the golden file (or rewrite its entries with GOLDEN_UPDATE=1).
fn check(entries: Vec<(String, u64)>) {
    if std::env::var("GOLDEN_UPDATE").is_ok() {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut m = load();
        for (k, v) in entries {
            m.insert(k, v);
        }
        std::fs::write(golden_path(), m.iter().map(|(k, v)| format!("{k} {v:016x}\n")).collect::<String>()).unwrap();
        return;
    }
    let m = load();
    for (k, v) in entries {
        assert_eq!(m.get(&k).copied(), Some(v), "golden trace {k}: the wire of this scenario changed (GOLDEN_UPDATE=1 rewrites it after a reviewed change)");
    }
}

macro_rules! clean {
    ($name:ident, $base:expr) => {
        #[test]
        fn $name() {
            check(vec![(stringify!($name).to_string(), scenario($base, 0, 0))]);
        }
    };
}

clean!(clean_gen2, Base::G2);
clean!(clean_gen3, Base::G3);
clean!(clean_gen3_fec, Base::G3Fec);
clean!(clean_gen2_two_lanes, Base::G2x2);
clean!(clean_gen3_two_lanes, Base::G3x2);
clean!(clean_gen4, Base::G4);

/// The defect `f` in Port A (and, unless the Link is a Gen 4 one that costs 10 s a run, in Port B).
fn defect(base: Base, tag: &str, f: u32) {
    let mut v = vec![(format!("{tag}_a{f}"), scenario(base, f, 0))];
    if !matches!(base, Base::G4 | Base::G2) {
        v.push((format!("{tag}_b{f}"), scenario(base, 0, f)));
    }
    check(v);
}

#[test]
fn defect_g3x2_1() {
    defect(Base::G3x2, "g3x2", 1);
}

#[test]
fn defect_g3x2_2() {
    defect(Base::G3x2, "g3x2", 2);
}

#[test]
fn defect_g3x2_3() {
    defect(Base::G3x2, "g3x2", 3);
}

#[test]
fn defect_g3x2_4() {
    defect(Base::G3x2, "g3x2", 4);
}

#[test]
fn defect_g3x2_5() {
    defect(Base::G3x2, "g3x2", 5);
}

#[test]
fn defect_g3x2_6() {
    defect(Base::G3x2, "g3x2", 6);
}

#[test]
fn defect_g3x2_7() {
    defect(Base::G3x2, "g3x2", 7);
}

#[test]
fn defect_g3x2_8() {
    defect(Base::G3x2, "g3x2", 8);
}

#[test]
fn defect_g3x2_9() {
    defect(Base::G3x2, "g3x2", 9);
}

#[test]
fn defect_g3x2_10() {
    defect(Base::G3x2, "g3x2", 10);
}

#[test]
fn defect_g3x2_11() {
    defect(Base::G3x2, "g3x2", 11);
}

#[test]
fn defect_g3x2_12() {
    defect(Base::G3x2, "g3x2", 12);
}

#[test]
fn defect_g3x2_13() {
    defect(Base::G3x2, "g3x2", 13);
}

#[test]
fn defect_g3x2_14() {
    defect(Base::G3x2, "g3x2", 14);
}

#[test]
fn defect_g3x2_15() {
    defect(Base::G3x2, "g3x2", 15);
}

#[test]
fn defect_g3x2_16() {
    defect(Base::G3x2, "g3x2", 16);
}

#[test]
fn defect_g3x2_17() {
    defect(Base::G3x2, "g3x2", 17);
}

#[test]
fn defect_g3x2_18() {
    defect(Base::G3x2, "g3x2", 18);
}

#[test]
fn defect_g3x2_19() {
    defect(Base::G3x2, "g3x2", 19);
}

#[test]
fn defect_g3x2_20() {
    defect(Base::G3x2, "g3x2", 20);
}

#[test]
fn defect_g3x2_21() {
    defect(Base::G3x2, "g3x2", 21);
}

#[test]
fn defect_g3x2_22() {
    defect(Base::G3x2, "g3x2", 22);
}

#[test]
fn defect_g3x2_23() {
    defect(Base::G3x2, "g3x2", 23);
}

#[test]
fn defect_g3x2_24() {
    defect(Base::G3x2, "g3x2", 24);
}

#[test]
fn defect_g3x2_25() {
    defect(Base::G3x2, "g3x2", 25);
}

#[test]
fn defect_g3x2_26() {
    defect(Base::G3x2, "g3x2", 26);
}

#[test]
fn defect_g3x2_27() {
    defect(Base::G3x2, "g3x2", 27);
}

#[test]
fn defect_g3x2_28() {
    defect(Base::G3x2, "g3x2", 28);
}

#[test]
fn defect_g3x2_29() {
    defect(Base::G3x2, "g3x2", 29);
}

#[test]
fn defect_g3x2_30() {
    defect(Base::G3x2, "g3x2", 30);
}

#[test]
fn defect_g3x2_31() {
    defect(Base::G3x2, "g3x2", 31);
}

#[test]
fn defect_g3x2_32() {
    defect(Base::G3x2, "g3x2", 32);
}

#[test]
fn defect_g3x2_33() {
    defect(Base::G3x2, "g3x2", 33);
}

#[test]
fn defect_g3x2_34() {
    defect(Base::G3x2, "g3x2", 34);
}

#[test]
fn defect_g3x2_35() {
    defect(Base::G3x2, "g3x2", 35);
}

#[test]
fn defect_g3x2_36() {
    defect(Base::G3x2, "g3x2", 36);
}

#[test]
fn defect_g3x2_37() {
    defect(Base::G3x2, "g3x2", 37);
}

#[test]
fn defect_g3x2_38() {
    defect(Base::G3x2, "g3x2", 38);
}

#[test]
fn defect_g3x2_39() {
    defect(Base::G3x2, "g3x2", 39);
}

#[test]
fn defect_g3x2_40() {
    defect(Base::G3x2, "g3x2", 40);
}

#[test]
fn defect_g3x2_41() {
    defect(Base::G3x2, "g3x2", 41);
}

#[test]
fn defect_g3x2_42() {
    defect(Base::G3x2, "g3x2", 42);
}

#[test]
fn defect_g3x2_43() {
    defect(Base::G3x2, "g3x2", 43);
}

#[test]
fn defect_g3x2_44() {
    defect(Base::G3x2, "g3x2", 44);
}

#[test]
fn defect_g3x2_45() {
    defect(Base::G3x2, "g3x2", 45);
}

#[test]
fn defect_g3x2_46() {
    defect(Base::G3x2, "g3x2", 46);
}

#[test]
fn defect_g3x2_47() {
    defect(Base::G3x2, "g3x2", 47);
}

#[test]
fn defect_g3x2_48() {
    defect(Base::G3x2, "g3x2", 48);
}

#[test]
fn defect_g3x2_49() {
    defect(Base::G3x2, "g3x2", 49);
}

#[test]
fn defect_g3x2_50() {
    defect(Base::G3x2, "g3x2", 50);
}

#[test]
fn defect_g3x2_51() {
    defect(Base::G3x2, "g3x2", 51);
}

#[test]
fn defect_g3x2_52() {
    defect(Base::G3x2, "g3x2", 52);
}

#[test]
fn defect_g3x2_53() {
    defect(Base::G3x2, "g3x2", 53);
}

#[test]
fn defect_g3x2_54() {
    defect(Base::G3x2, "g3x2", 54);
}

#[test]
fn defect_g3x2_55() {
    defect(Base::G3x2, "g3x2", 55);
}

#[test]
fn defect_g3x2_56() {
    defect(Base::G3x2, "g3x2", 56);
}

#[test]
fn defect_g3x2_57() {
    defect(Base::G3x2, "g3x2", 57);
}

#[test]
fn defect_g3x2_58() {
    defect(Base::G3x2, "g3x2", 58);
}

#[test]
fn defect_g3x2_59() {
    defect(Base::G3x2, "g3x2", 59);
}

#[test]
fn defect_g3x2_60() {
    defect(Base::G3x2, "g3x2", 60);
}

#[test]
fn defect_g3x2_61() {
    defect(Base::G3x2, "g3x2", 61);
}

#[test]
fn defect_g3x2_62() {
    defect(Base::G3x2, "g3x2", 62);
}

#[test]
fn defect_g3x2_63() {
    defect(Base::G3x2, "g3x2", 63);
}

#[test]
fn defect_g3x2_64() {
    defect(Base::G3x2, "g3x2", 64);
}

#[test]
fn defect_g3x2_65() {
    defect(Base::G3x2, "g3x2", 65);
}

#[test]
fn defect_g3x2_66() {
    defect(Base::G3x2, "g3x2", 66);
}

#[test]
fn defect_g3x2_67() {
    defect(Base::G3x2, "g3x2", 67);
}

#[test]
fn defect_g3x2_68() {
    defect(Base::G3x2, "g3x2", 68);
}

#[test]
fn defect_g3x2_69() {
    defect(Base::G3x2, "g3x2", 69);
}

#[test]
fn defect_g3x2_70() {
    defect(Base::G3x2, "g3x2", 70);
}

#[test]
fn defect_g3x2_71() {
    defect(Base::G3x2, "g3x2", 71);
}

#[test]
fn defect_g3x2_72() {
    defect(Base::G3x2, "g3x2", 72);
}

#[test]
fn defect_g3x2_73() {
    defect(Base::G3x2, "g3x2", 73);
}

#[test]
fn defect_g3x2_74() {
    defect(Base::G3x2, "g3x2", 74);
}

#[test]
fn defect_g3x2_75() {
    defect(Base::G3x2, "g3x2", 75);
}

#[test]
fn defect_g3x2_76() {
    defect(Base::G3x2, "g3x2", 76);
}

#[test]
fn defect_g3x2_77() {
    defect(Base::G3x2, "g3x2", 77);
}

#[test]
fn defect_g3x2_78() {
    defect(Base::G3x2, "g3x2", 78);
}

#[test]
fn defect_g3x2_79() {
    defect(Base::G3x2, "g3x2", 79);
}

#[test]
fn defect_g3x2_80() {
    defect(Base::G3x2, "g3x2", 80);
}

#[test]
fn defect_g4_1() {
    defect(Base::G4, "g4", 1);
}

#[test]
fn defect_g4_2() {
    defect(Base::G4, "g4", 2);
}

#[test]
fn defect_g4_3() {
    defect(Base::G4, "g4", 3);
}

#[test]
fn defect_g4_4() {
    defect(Base::G4, "g4", 4);
}

#[test]
fn defect_g4_5() {
    defect(Base::G4, "g4", 5);
}

#[test]
fn defect_g4_6() {
    defect(Base::G4, "g4", 6);
}

#[test]
fn defect_g4_7() {
    defect(Base::G4, "g4", 7);
}

#[test]
fn defect_g4_8() {
    defect(Base::G4, "g4", 8);
}

#[test]
fn defect_g4_9() {
    defect(Base::G4, "g4", 9);
}

#[test]
fn defect_g4_10() {
    defect(Base::G4, "g4", 10);
}

#[test]
fn defect_g4_11() {
    defect(Base::G4, "g4", 11);
}

#[test]
fn defect_g4_12() {
    defect(Base::G4, "g4", 12);
}

#[test]
fn defect_g4_13() {
    defect(Base::G4, "g4", 13);
}

#[test]
fn defect_g4_14() {
    defect(Base::G4, "g4", 14);
}

#[test]
fn defect_g4_15() {
    defect(Base::G4, "g4", 15);
}

#[test]
fn defect_g4_16() {
    defect(Base::G4, "g4", 16);
}

#[test]
fn defect_g4_17() {
    defect(Base::G4, "g4", 17);
}

#[test]
fn defect_g4_18() {
    defect(Base::G4, "g4", 18);
}

#[test]
fn defect_g4_19() {
    defect(Base::G4, "g4", 19);
}

#[test]
fn defect_g4_20() {
    defect(Base::G4, "g4", 20);
}

#[test]
fn defect_g4_21() {
    defect(Base::G4, "g4", 21);
}

#[test]
fn defect_g4_22() {
    defect(Base::G4, "g4", 22);
}

#[test]
fn defect_g4_23() {
    defect(Base::G4, "g4", 23);
}

#[test]
fn defect_g4_24() {
    defect(Base::G4, "g4", 24);
}

#[test]
fn defect_g4_25() {
    defect(Base::G4, "g4", 25);
}

#[test]
fn defect_g4_26() {
    defect(Base::G4, "g4", 26);
}

#[test]
fn defect_g4_27() {
    defect(Base::G4, "g4", 27);
}

#[test]
fn defect_g4_28() {
    defect(Base::G4, "g4", 28);
}

#[test]
fn defect_g4_29() {
    defect(Base::G4, "g4", 29);
}

#[test]
fn defect_g4_30() {
    defect(Base::G4, "g4", 30);
}

#[test]
fn defect_g4_31() {
    defect(Base::G4, "g4", 31);
}

#[test]
fn defect_g4_32() {
    defect(Base::G4, "g4", 32);
}

#[test]
fn defect_g4_33() {
    defect(Base::G4, "g4", 33);
}

#[test]
fn defect_g4_34() {
    defect(Base::G4, "g4", 34);
}

#[test]
fn defect_g4_35() {
    defect(Base::G4, "g4", 35);
}

#[test]
fn defect_g4_36() {
    defect(Base::G4, "g4", 36);
}

#[test]
fn defect_g4_37() {
    defect(Base::G4, "g4", 37);
}

#[test]
fn defect_g4_38() {
    defect(Base::G4, "g4", 38);
}

#[test]
fn defect_g4_39() {
    defect(Base::G4, "g4", 39);
}

#[test]
fn defect_g4_40() {
    defect(Base::G4, "g4", 40);
}

#[test]
fn defect_g4_41() {
    defect(Base::G4, "g4", 41);
}

#[test]
fn defect_g4_42() {
    defect(Base::G4, "g4", 42);
}

#[test]
fn defect_g4_43() {
    defect(Base::G4, "g4", 43);
}

#[test]
fn defect_g4_44() {
    defect(Base::G4, "g4", 44);
}

#[test]
fn defect_g4_45() {
    defect(Base::G4, "g4", 45);
}

#[test]
fn defect_g4_46() {
    defect(Base::G4, "g4", 46);
}

#[test]
fn defect_g4_47() {
    defect(Base::G4, "g4", 47);
}

#[test]
fn defect_g4_48() {
    defect(Base::G4, "g4", 48);
}

#[test]
fn defect_g4_49() {
    defect(Base::G4, "g4", 49);
}

#[test]
fn defect_g4_50() {
    defect(Base::G4, "g4", 50);
}

#[test]
fn defect_g4_51() {
    defect(Base::G4, "g4", 51);
}

#[test]
fn defect_g4_52() {
    defect(Base::G4, "g4", 52);
}

#[test]
fn defect_g4_53() {
    defect(Base::G4, "g4", 53);
}

#[test]
fn defect_g4_54() {
    defect(Base::G4, "g4", 54);
}

#[test]
fn defect_g4_55() {
    defect(Base::G4, "g4", 55);
}

#[test]
fn defect_g4_56() {
    defect(Base::G4, "g4", 56);
}

#[test]
fn defect_g4_57() {
    defect(Base::G4, "g4", 57);
}

#[test]
fn defect_g4_58() {
    defect(Base::G4, "g4", 58);
}

#[test]
fn defect_g4_59() {
    defect(Base::G4, "g4", 59);
}

#[test]
fn defect_g4_60() {
    defect(Base::G4, "g4", 60);
}

#[test]
fn defect_g4_61() {
    defect(Base::G4, "g4", 61);
}

#[test]
fn defect_g4_62() {
    defect(Base::G4, "g4", 62);
}

#[test]
fn defect_g4_63() {
    defect(Base::G4, "g4", 63);
}

#[test]
fn defect_g4_64() {
    defect(Base::G4, "g4", 64);
}

#[test]
fn defect_g4_65() {
    defect(Base::G4, "g4", 65);
}

#[test]
fn defect_g4_66() {
    defect(Base::G4, "g4", 66);
}

#[test]
fn defect_g4_67() {
    defect(Base::G4, "g4", 67);
}

#[test]
fn defect_g4_68() {
    defect(Base::G4, "g4", 68);
}

#[test]
fn defect_g4_69() {
    defect(Base::G4, "g4", 69);
}

#[test]
fn defect_g4_70() {
    defect(Base::G4, "g4", 70);
}

#[test]
fn defect_g4_71() {
    defect(Base::G4, "g4", 71);
}

#[test]
fn defect_g4_72() {
    defect(Base::G4, "g4", 72);
}

#[test]
fn defect_g4_73() {
    defect(Base::G4, "g4", 73);
}

#[test]
fn defect_g4_74() {
    defect(Base::G4, "g4", 74);
}

#[test]
fn defect_g4_75() {
    defect(Base::G4, "g4", 75);
}

#[test]
fn defect_g4_76() {
    defect(Base::G4, "g4", 76);
}

#[test]
fn defect_g4_77() {
    defect(Base::G4, "g4", 77);
}

#[test]
fn defect_g4_78() {
    defect(Base::G4, "g4", 78);
}

#[test]
fn defect_g4_79() {
    defect(Base::G4, "g4", 79);
}

#[test]
fn defect_g4_80() {
    defect(Base::G4, "g4", 80);
}

#[test]
fn defect_g2_1() {
    defect(Base::G2, "g2", 1);
}

#[test]
fn defect_g2_2() {
    defect(Base::G2, "g2", 2);
}

#[test]
fn defect_g2_3() {
    defect(Base::G2, "g2", 3);
}

#[test]
fn defect_g2_4() {
    defect(Base::G2, "g2", 4);
}

#[test]
fn defect_g2_5() {
    defect(Base::G2, "g2", 5);
}

#[test]
fn defect_g2_6() {
    defect(Base::G2, "g2", 6);
}

#[test]
fn defect_g2_7() {
    defect(Base::G2, "g2", 7);
}

#[test]
fn defect_g2_8() {
    defect(Base::G2, "g2", 8);
}

#[test]
fn defect_g2_9() {
    defect(Base::G2, "g2", 9);
}

#[test]
fn defect_g2_10() {
    defect(Base::G2, "g2", 10);
}

#[test]
fn defect_g2_11() {
    defect(Base::G2, "g2", 11);
}

#[test]
fn defect_g2_12() {
    defect(Base::G2, "g2", 12);
}

#[test]
fn defect_g2_13() {
    defect(Base::G2, "g2", 13);
}

#[test]
fn defect_g2_14() {
    defect(Base::G2, "g2", 14);
}

#[test]
fn defect_g2_15() {
    defect(Base::G2, "g2", 15);
}

#[test]
fn defect_g2_16() {
    defect(Base::G2, "g2", 16);
}

#[test]
fn defect_g2_17() {
    defect(Base::G2, "g2", 17);
}

#[test]
fn defect_g2_18() {
    defect(Base::G2, "g2", 18);
}

#[test]
fn defect_g2_19() {
    defect(Base::G2, "g2", 19);
}

#[test]
fn defect_g2_20() {
    defect(Base::G2, "g2", 20);
}

#[test]
fn defect_g2_21() {
    defect(Base::G2, "g2", 21);
}

#[test]
fn defect_g2_22() {
    defect(Base::G2, "g2", 22);
}

#[test]
fn defect_g2_23() {
    defect(Base::G2, "g2", 23);
}

#[test]
fn defect_g2_24() {
    defect(Base::G2, "g2", 24);
}

#[test]
fn defect_g2_25() {
    defect(Base::G2, "g2", 25);
}

#[test]
fn defect_g2_26() {
    defect(Base::G2, "g2", 26);
}

#[test]
fn defect_g2_27() {
    defect(Base::G2, "g2", 27);
}

#[test]
fn defect_g2_28() {
    defect(Base::G2, "g2", 28);
}

#[test]
fn defect_g2_29() {
    defect(Base::G2, "g2", 29);
}

#[test]
fn defect_g2_30() {
    defect(Base::G2, "g2", 30);
}

#[test]
fn defect_g2_31() {
    defect(Base::G2, "g2", 31);
}

#[test]
fn defect_g2_32() {
    defect(Base::G2, "g2", 32);
}

#[test]
fn defect_g2_33() {
    defect(Base::G2, "g2", 33);
}

#[test]
fn defect_g2_34() {
    defect(Base::G2, "g2", 34);
}

#[test]
fn defect_g2_35() {
    defect(Base::G2, "g2", 35);
}

#[test]
fn defect_g2_36() {
    defect(Base::G2, "g2", 36);
}

#[test]
fn defect_g2_37() {
    defect(Base::G2, "g2", 37);
}

#[test]
fn defect_g2_38() {
    defect(Base::G2, "g2", 38);
}

#[test]
fn defect_g2_39() {
    defect(Base::G2, "g2", 39);
}

#[test]
fn defect_g2_40() {
    defect(Base::G2, "g2", 40);
}

#[test]
fn defect_g2_41() {
    defect(Base::G2, "g2", 41);
}

#[test]
fn defect_g2_42() {
    defect(Base::G2, "g2", 42);
}

#[test]
fn defect_g2_43() {
    defect(Base::G2, "g2", 43);
}

#[test]
fn defect_g2_44() {
    defect(Base::G2, "g2", 44);
}

#[test]
fn defect_g2_45() {
    defect(Base::G2, "g2", 45);
}

#[test]
fn defect_g2_46() {
    defect(Base::G2, "g2", 46);
}

#[test]
fn defect_g2_47() {
    defect(Base::G2, "g2", 47);
}

#[test]
fn defect_g2_48() {
    defect(Base::G2, "g2", 48);
}

#[test]
fn defect_g2_49() {
    defect(Base::G2, "g2", 49);
}

#[test]
fn defect_g2_50() {
    defect(Base::G2, "g2", 50);
}

#[test]
fn defect_g2_51() {
    defect(Base::G2, "g2", 51);
}

#[test]
fn defect_g2_52() {
    defect(Base::G2, "g2", 52);
}

#[test]
fn defect_g2_53() {
    defect(Base::G2, "g2", 53);
}

#[test]
fn defect_g2_54() {
    defect(Base::G2, "g2", 54);
}

#[test]
fn defect_g2_55() {
    defect(Base::G2, "g2", 55);
}

#[test]
fn defect_g2_56() {
    defect(Base::G2, "g2", 56);
}

#[test]
fn defect_g2_57() {
    defect(Base::G2, "g2", 57);
}

#[test]
fn defect_g2_58() {
    defect(Base::G2, "g2", 58);
}

#[test]
fn defect_g2_59() {
    defect(Base::G2, "g2", 59);
}

#[test]
fn defect_g2_60() {
    defect(Base::G2, "g2", 60);
}

#[test]
fn defect_g2_61() {
    defect(Base::G2, "g2", 61);
}

#[test]
fn defect_g2_62() {
    defect(Base::G2, "g2", 62);
}

#[test]
fn defect_g2_63() {
    defect(Base::G2, "g2", 63);
}

#[test]
fn defect_g2_64() {
    defect(Base::G2, "g2", 64);
}

#[test]
fn defect_g2_65() {
    defect(Base::G2, "g2", 65);
}

#[test]
fn defect_g2_66() {
    defect(Base::G2, "g2", 66);
}

#[test]
fn defect_g2_67() {
    defect(Base::G2, "g2", 67);
}

#[test]
fn defect_g2_68() {
    defect(Base::G2, "g2", 68);
}

#[test]
fn defect_g2_69() {
    defect(Base::G2, "g2", 69);
}

#[test]
fn defect_g2_70() {
    defect(Base::G2, "g2", 70);
}

#[test]
fn defect_g2_71() {
    defect(Base::G2, "g2", 71);
}

#[test]
fn defect_g2_72() {
    defect(Base::G2, "g2", 72);
}

#[test]
fn defect_g2_73() {
    defect(Base::G2, "g2", 73);
}

#[test]
fn defect_g2_74() {
    defect(Base::G2, "g2", 74);
}

#[test]
fn defect_g2_75() {
    defect(Base::G2, "g2", 75);
}

#[test]
fn defect_g2_76() {
    defect(Base::G2, "g2", 76);
}

#[test]
fn defect_g2_77() {
    defect(Base::G2, "g2", 77);
}

#[test]
fn defect_g2_78() {
    defect(Base::G2, "g2", 78);
}

#[test]
fn defect_g2_79() {
    defect(Base::G2, "g2", 79);
}

#[test]
fn defect_g2_80() {
    defect(Base::G2, "g2", 80);
}


fn perturbed(base: Base, tag: &str, k: u8) {
    check(vec![(format!("{tag}_p{k}"), scenario_p(base, 0, 0, k))]);
}

#[test]
fn perturbed_g2_1() {
    perturbed(Base::G2, "g2", 1);
}

#[test]
fn perturbed_g2_2() {
    perturbed(Base::G2, "g2", 2);
}

#[test]
fn perturbed_g2_3() {
    perturbed(Base::G2, "g2", 3);
}

#[test]
fn perturbed_g2_4() {
    perturbed(Base::G2, "g2", 4);
}

#[test]
fn perturbed_g2_5() {
    perturbed(Base::G2, "g2", 5);
}

#[test]
fn perturbed_g2_6() {
    perturbed(Base::G2, "g2", 6);
}

#[test]
fn perturbed_g2_7() {
    perturbed(Base::G2, "g2", 7);
}

#[test]
fn perturbed_g2_8() {
    perturbed(Base::G2, "g2", 8);
}

#[test]
fn perturbed_g3_1() {
    perturbed(Base::G3, "g3", 1);
}

#[test]
fn perturbed_g3_2() {
    perturbed(Base::G3, "g3", 2);
}

#[test]
fn perturbed_g3_3() {
    perturbed(Base::G3, "g3", 3);
}

#[test]
fn perturbed_g3_4() {
    perturbed(Base::G3, "g3", 4);
}

#[test]
fn perturbed_g3_5() {
    perturbed(Base::G3, "g3", 5);
}

#[test]
fn perturbed_g3_6() {
    perturbed(Base::G3, "g3", 6);
}

#[test]
fn perturbed_g3_7() {
    perturbed(Base::G3, "g3", 7);
}

#[test]
fn perturbed_g3_8() {
    perturbed(Base::G3, "g3", 8);
}

#[test]
fn perturbed_g3fec_1() {
    perturbed(Base::G3Fec, "g3fec", 1);
}

#[test]
fn perturbed_g3fec_2() {
    perturbed(Base::G3Fec, "g3fec", 2);
}

#[test]
fn perturbed_g3fec_3() {
    perturbed(Base::G3Fec, "g3fec", 3);
}

#[test]
fn perturbed_g3fec_4() {
    perturbed(Base::G3Fec, "g3fec", 4);
}

#[test]
fn perturbed_g3fec_5() {
    perturbed(Base::G3Fec, "g3fec", 5);
}

#[test]
fn perturbed_g3fec_6() {
    perturbed(Base::G3Fec, "g3fec", 6);
}

#[test]
fn perturbed_g3fec_7() {
    perturbed(Base::G3Fec, "g3fec", 7);
}

#[test]
fn perturbed_g3fec_8() {
    perturbed(Base::G3Fec, "g3fec", 8);
}

#[test]
fn perturbed_g2x2_1() {
    perturbed(Base::G2x2, "g2x2", 1);
}

#[test]
fn perturbed_g2x2_2() {
    perturbed(Base::G2x2, "g2x2", 2);
}

#[test]
fn perturbed_g2x2_3() {
    perturbed(Base::G2x2, "g2x2", 3);
}

#[test]
fn perturbed_g2x2_4() {
    perturbed(Base::G2x2, "g2x2", 4);
}

#[test]
fn perturbed_g2x2_5() {
    perturbed(Base::G2x2, "g2x2", 5);
}

#[test]
fn perturbed_g2x2_6() {
    perturbed(Base::G2x2, "g2x2", 6);
}

#[test]
fn perturbed_g2x2_7() {
    perturbed(Base::G2x2, "g2x2", 7);
}

#[test]
fn perturbed_g2x2_8() {
    perturbed(Base::G2x2, "g2x2", 8);
}

#[test]
fn perturbed_g3x2_1() {
    perturbed(Base::G3x2, "g3x2", 1);
}

#[test]
fn perturbed_g3x2_2() {
    perturbed(Base::G3x2, "g3x2", 2);
}

#[test]
fn perturbed_g3x2_3() {
    perturbed(Base::G3x2, "g3x2", 3);
}

#[test]
fn perturbed_g3x2_4() {
    perturbed(Base::G3x2, "g3x2", 4);
}

#[test]
fn perturbed_g3x2_5() {
    perturbed(Base::G3x2, "g3x2", 5);
}

#[test]
fn perturbed_g3x2_6() {
    perturbed(Base::G3x2, "g3x2", 6);
}

#[test]
fn perturbed_g3x2_7() {
    perturbed(Base::G3x2, "g3x2", 7);
}

#[test]
fn perturbed_g3x2_8() {
    perturbed(Base::G3x2, "g3x2", 8);
}

#[test]
fn perturbed_g4_1() {
    perturbed(Base::G4, "g4", 1);
}

#[test]
fn perturbed_g4_2() {
    perturbed(Base::G4, "g4", 2);
}

#[test]
fn perturbed_g4_3() {
    perturbed(Base::G4, "g4", 3);
}

#[test]
fn perturbed_g4_4() {
    perturbed(Base::G4, "g4", 4);
}

#[test]
fn perturbed_g4_5() {
    perturbed(Base::G4, "g4", 5);
}

#[test]
fn perturbed_g4_6() {
    perturbed(Base::G4, "g4", 6);
}

#[test]
fn perturbed_g4_7() {
    perturbed(Base::G4, "g4", 7);
}

#[test]
fn perturbed_g4_8() {
    perturbed(Base::G4, "g4", 8);
}


