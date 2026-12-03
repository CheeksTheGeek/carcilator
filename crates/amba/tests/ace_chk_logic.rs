// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The ACE protocol checker (`ace.rs`) against the survivors of `tools/mutate/logic.py`.
//!
//! * the legality tables are swept exhaustively and compared with an independent restatement of the rows of IHI0022 H Tables D3-7, D3-8, D3-15,
//!   D3-19 (decode / encode), D5-5 (snoop end states) and D4-1 .. D4-19 (read / write end states) written as predicates (not as the tables of the model);
//! * seeded event streams (structured so that most events are legal: requests, responses, acknowledges, snoops, snoop data, cache-state reports, with a
//!   share of perturbed fields) are fed to the checker; the violations of every stream are pinned cumulatively (a characterisation, not an independent oracle).

use amba::ace::*;
use amba::types::{FIXED, INCR, WRAP};

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("ace_chk_logic.pins").into_iter().collect()
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn feed(&mut self, v: &dyn std::fmt::Debug) {
        for b in format!("{v:?}").bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        self.0 = (self.0 ^ 0xff).wrapping_mul(0x100_0000_01b3);
    }
}

fn pin(name: &str, got: u64) {
    if std::env::var("COH_PINS_PRINT").is_ok() {
        println!("PIN (\"{name}\", {got:#018x}),");
        return;
    }
    let want = pins().get(name).copied().unwrap_or_else(|| panic!("no pin for {name}: got {got:#018x}"));
    if got != want && std::env::var("COH_FAILFAST").is_ok() {
        eprintln!("digest of {name} is {got:#018x}, pinned {want:#018x}");
        std::process::exit(101);
    }
    assert!(got == want, "digest of {name} is {got:#018x}, pinned {want:#018x}");
}

fn cp(test: &str, n: u32, h: &Fnv) {
    pin(&format!("{test}/{n}"), h.0);
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pct(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
}

const ALL_KINDS: [Kind; 26] = [
    Kind::ReadNoSnoop,
    Kind::ReadOnce,
    Kind::ReadClean,
    Kind::ReadNotSharedDirty,
    Kind::ReadShared,
    Kind::ReadUnique,
    Kind::CleanUnique,
    Kind::MakeUnique,
    Kind::CleanShared,
    Kind::CleanInvalid,
    Kind::MakeInvalid,
    Kind::DvmComplete,
    Kind::DvmMessage,
    Kind::ReadBarrier,
    Kind::WriteNoSnoop,
    Kind::WriteUnique,
    Kind::WriteLineUnique,
    Kind::WriteClean,
    Kind::WriteBack,
    Kind::Evict,
    Kind::WriteEvict,
    Kind::WriteBarrier,
    Kind::WriteUniquePtlStash,
    Kind::WriteUniqueFullStash,
    Kind::StashOnceShared,
    Kind::StashOnceUnique,
];

#[test]
fn decode_and_encode_follow_tables_d3_7_d3_8_d3_19() {
    // read decode, restated per row of H Table D3-7 (domain 0 / 3 = Non-shareable / System; 1 / 2 = Inner / Outer Shareable)
    let shareable = |d: u8| d == 1 || d == 2;
    for bar0 in [false, true] {
        for domain in 0..4u8 {
            for snoop in 0..16u8 {
                let want = if bar0 {
                    (snoop == 0).then_some(Kind::ReadBarrier)
                } else {
                    match snoop {
                        0 if !shareable(domain) => Some(Kind::ReadNoSnoop),
                        0 => Some(Kind::ReadOnce),
                        1 if shareable(domain) => Some(Kind::ReadShared),
                        2 if shareable(domain) => Some(Kind::ReadClean),
                        3 if shareable(domain) => Some(Kind::ReadNotSharedDirty),
                        7 if shareable(domain) => Some(Kind::ReadUnique),
                        11 if shareable(domain) => Some(Kind::CleanUnique),
                        12 if shareable(domain) => Some(Kind::MakeUnique),
                        8 if domain != 3 => Some(Kind::CleanShared),
                        9 if domain != 3 => Some(Kind::CleanInvalid),
                        13 if domain != 3 => Some(Kind::MakeInvalid),
                        14 if shareable(domain) => Some(Kind::DvmComplete),
                        15 if shareable(domain) => Some(Kind::DvmMessage),
                        _ => None,
                    }
                };
                assert_eq!(decode_read(bar0, domain, snoop), want, "read bar0 {bar0} domain {domain} snoop {snoop:#06b}");
            }
        }
    }
    for class in [Class::Ace, Class::Lite, Class::Ace5Lite] {
        for bar0 in [false, true] {
            for domain in 0..4u8 {
                for snoop in 0..16u8 {
                    let stash = class == Class::Ace5Lite;
                    let want = if bar0 {
                        (snoop == 0).then_some(Kind::WriteBarrier)
                    } else {
                        match snoop {
                            0 if !shareable(domain) => Some(Kind::WriteNoSnoop),
                            0 => Some(Kind::WriteUnique),
                            1 if shareable(domain) => Some(Kind::WriteLineUnique),
                            2 if domain != 3 => Some(Kind::WriteClean),
                            3 if domain != 3 => Some(Kind::WriteBack),
                            4 if shareable(domain) => Some(Kind::Evict),
                            5 if domain != 3 => Some(Kind::WriteEvict),
                            8 if stash => Some(Kind::WriteUniquePtlStash),
                            9 if stash => Some(Kind::WriteUniqueFullStash),
                            12 if stash => Some(Kind::StashOnceShared),
                            13 if stash => Some(Kind::StashOnceUnique),
                            _ => None,
                        }
                    };
                    assert_eq!(decode_write(class, bar0, domain, snoop), want, "{class:?} write bar0 {bar0} domain {domain} snoop {snoop}");
                }
            }
        }
    }
    for s in 0..16u8 {
        let want = match s {
            0 => Some(Kind::ReadOnce),
            1 => Some(Kind::ReadShared),
            2 => Some(Kind::ReadClean),
            3 => Some(Kind::ReadNotSharedDirty),
            7 => Some(Kind::ReadUnique),
            8 => Some(Kind::CleanShared),
            9 => Some(Kind::CleanInvalid),
            13 => Some(Kind::MakeInvalid),
            14 => Some(Kind::DvmComplete),
            15 => Some(Kind::DvmMessage),
            _ => None,
        };
        assert_eq!(decode_snoop(s), want, "ACSNOOP {s}");
        if let Some(k) = want {
            assert_eq!(encode_snoop(k), s, "{k:?}");
        }
    }
    // encode is the inverse of decode
    for k in ALL_KINDS {
        if k.is_write() {
            let (b, s) = encode_write(k);
            let d = if matches!(k, Kind::WriteNoSnoop) { 0 } else { 1 };
            let dec = decode_write(Class::Ace5Lite, b, d, s);
            assert_eq!(dec, Some(k), "write {k:?}");
        } else if !matches!(k, Kind::ReadNoSnoop) {
            let (b, s) = encode_read(k);
            assert!(decode_read(b, 1, s) == Some(k) || decode_read(b, 0, s) == Some(k), "read {k:?}");
        }
    }
    assert_eq!(encode_read(Kind::ReadNoSnoop), (false, 0));
    assert_eq!(encode_read(Kind::ReadOnce), (false, 0));
    assert_eq!(encode_read(Kind::ReadBarrier), (true, 0));
}

#[test]
fn kind_predicates_follow_the_specification_groups() {
    for k in ALL_KINDS {
        let barrier = matches!(k, Kind::ReadBarrier | Kind::WriteBarrier);
        assert_eq!(k.is_barrier(), barrier, "{k:?}");
        let stash = matches!(k, Kind::WriteUniquePtlStash | Kind::WriteUniqueFullStash | Kind::StashOnceShared | Kind::StashOnceUnique);
        assert_eq!(k.is_stash(), stash, "{k:?}");
        let write = matches!(k, Kind::WriteNoSnoop | Kind::WriteUnique | Kind::WriteLineUnique | Kind::WriteClean | Kind::WriteBack | Kind::Evict | Kind::WriteEvict | Kind::WriteBarrier) || stash;
        assert_eq!(k.is_write(), write, "{k:?}");
        let single = matches!(k, Kind::CleanUnique | Kind::MakeUnique | Kind::CleanShared | Kind::CleanInvalid | Kind::MakeInvalid | Kind::ReadBarrier | Kind::DvmComplete | Kind::DvmMessage);
        assert_eq!(k.single_beat(), single, "{k:?}");
        let line = matches!(k, Kind::ReadClean | Kind::ReadNotSharedDirty | Kind::ReadShared | Kind::ReadUnique | Kind::CleanUnique | Kind::MakeUnique | Kind::CleanShared | Kind::CleanInvalid | Kind::MakeInvalid | Kind::WriteLineUnique | Kind::WriteEvict | Kind::Evict);
        assert_eq!(k.line_sized(), line, "{k:?}");
        let lite = matches!(k, Kind::ReadNoSnoop | Kind::ReadOnce | Kind::CleanShared | Kind::CleanInvalid | Kind::MakeInvalid | Kind::ReadBarrier | Kind::WriteNoSnoop | Kind::WriteUnique | Kind::WriteLineUnique | Kind::WriteBarrier);
        assert_eq!(k.lite_ok(), lite, "{k:?}");
        let coh = matches!(k, Kind::ReadOnce | Kind::ReadClean | Kind::ReadNotSharedDirty | Kind::ReadShared | Kind::ReadUnique | Kind::CleanUnique | Kind::MakeUnique | Kind::CleanShared | Kind::CleanInvalid | Kind::MakeInvalid | Kind::WriteUnique | Kind::WriteLineUnique);
        assert_eq!(k.coherent_or_cmo(), coh, "{k:?}");
    }
    for (i, s) in St::ALL.into_iter().enumerate() {
        assert_eq!(s.bit(), 1 << i);
        assert_eq!(s.valid(), s != St::I);
        assert_eq!(s.unique(), matches!(s, St::UC | St::UD));
        assert_eq!(s.dirty(), matches!(s, St::UD | St::SD));
    }
    assert_eq!(set_of(&[St::UC, St::SD]), St::UC.bit() | St::SD.bit());
    assert_eq!(set_of(&[]), 0);
}

#[test]
fn response_and_end_state_tables_are_pinned_exhaustively() {
    let mut h = Fnv::new();
    let mut n = 0;
    for k in ALL_KINDS {
        for is in [false, true] {
            for pd in [false, true] {
                h.feed(&(k, is, pd, resp_ok(k, is, pd)));
                for from in St::ALL {
                    h.feed(&(k, from, is, pd, snoop_ends(k, from, pd, is)));
                    for sf in [false, true] {
                        h.feed(&(k, from, is, pd, sf, read_ends(k, from, is, pd, sf)));
                    }
                }
            }
        }
        for from in St::ALL {
            for sf in [false, true] {
                for sh in [false, true] {
                    h.feed(&(k, from, sf, sh, write_ends(k, from, sf, sh)));
                }
            }
        }
        n += 1;
        cp("tables", n, &h);
    }
    // restated: a Read with IsShared and PassDirty is allowed for ReadShared only (H Table D3-15)
    for k in ALL_KINDS {
        assert_eq!(resp_ok(k, true, true), k == Kind::ReadShared, "{k:?}");
        assert!(resp_ok(k, false, false));
        assert_eq!(resp_ok(k, false, true), matches!(k, Kind::ReadNotSharedDirty | Kind::ReadShared | Kind::ReadUnique), "{k:?}");
        assert_eq!(resp_ok(k, true, false), matches!(k, Kind::ReadOnce | Kind::ReadClean | Kind::ReadNotSharedDirty | Kind::ReadShared | Kind::CleanShared), "{k:?}");
    }
    // restated: a snoop that finds I ends I; a Unique line snooped by ReadUnique / CleanInvalid / MakeInvalid ends I; ReadOnce leaves a unique line unique or shared
    for k in [Kind::ReadUnique, Kind::CleanInvalid, Kind::MakeInvalid] {
        for from in St::ALL {
            assert_eq!(snoop_ends(k, from, from.dirty(), false), St::I.bit(), "{k:?} from {from:?}");
        }
    }
    assert_eq!(snoop_ends(Kind::ReadOnce, St::UC, false, true), St::UC.bit() | St::SC.bit());
    assert_eq!(snoop_ends(Kind::ReadOnce, St::UD, false, true), St::UD.bit() | St::SD.bit());
    assert_eq!(snoop_ends(Kind::ReadClean, St::UD, true, true), St::SC.bit());
    assert_eq!(snoop_ends(Kind::ReadClean, St::SC, false, false), St::I.bit());
    assert_eq!(snoop_ends(Kind::ReadClean, St::I, false, false), St::I.bit());
    assert_eq!(snoop_ends(Kind::CleanShared, St::SD, true, true), St::SC.bit());
    // a dirty line invalidated by MakeInvalid may pass no data
    assert_eq!(snoop_ends(Kind::MakeInvalid, St::UD, false, false), St::I.bit());
    assert_eq!(snoop_ends(Kind::ReadUnique, St::UD, false, false), 0, "a dirty line invalidated by ReadUnique must pass its data");
    pin("tables", h.0);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// seeded event streams

const LINES: [u64; 4] = [0x1000, 0x1040, 0x2000, 0x8000_0000];

struct Gen {
    rng: Rng,
    ck: Checker,
    cycle: u64,
    rd: Vec<(usize, u32, Kind, u8)>,
    wr: Vec<(usize, u32, Kind)>,
    rack: Vec<usize>,
    wack: Vec<usize>,
    snp: Vec<(usize, u64, Kind)>,
    next_id: u32,
    classes: Vec<Class>,
}

impl Gen {
    fn new(seed: u64) -> Gen {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let n = 2 + rng.below(3) as usize;
        let mut classes: Vec<Class> = (0..n).map(|_| rng.pick(&[Class::Ace, Class::Ace, Class::Lite, Class::Ace5Lite])).collect();
        classes[0] = Class::Ace;
        let mut cfg = AceCfg::new(classes.clone(), 16, 64);
        cfg.snoop_filter = rng.pct(60);
        cfg.barriers = rng.pct(70);
        Gen { rng, ck: Checker::new(cfg), cycle: 0, rd: Vec::new(), wr: Vec::new(), rack: Vec::new(), wack: Vec::new(), snp: Vec::new(), next_id: 0, classes }
    }

    fn ev(&mut self, e: Ev) {
        self.cycle += 1 - u64::from(self.rng.pct(15));
        self.ck.event(self.cycle, e);
    }

    fn line(&mut self) -> u64 {
        let l = self.rng.pick(&LINES);
        if self.rng.pct(15) { l + self.rng.pick(&[4u64, 16, 32, 48]) } else { l }
    }

    fn id(&mut self) -> u32 {
        if self.rng.pct(20) {
            self.rng.below(4) as u32
        } else {
            self.next_id += 1;
            self.next_id % 8
        }
    }

    fn request(&mut self, write: bool) {
        let mgr = self.rng.below(self.classes.len() as u64) as usize;
        let class = self.classes[mgr];
        let kinds: Vec<Kind> = ALL_KINDS.iter().copied().filter(|k| k.is_write() == write).collect();
        let kind = if self.rng.pct(85) {
            let ok: Vec<Kind> = kinds.iter().copied().filter(|k| class == Class::Ace && !k.is_stash() || class != Class::Ace && k.lite_ok() || class == Class::Ace5Lite).collect();
            self.rng.pick(&ok)
        } else {
            self.rng.pick(&kinds)
        };
        let (bar0, mut snoop) = if write { encode_write(kind) } else { encode_read(kind) };
        let mut domain = match kind {
            Kind::ReadNoSnoop | Kind::WriteNoSnoop => 0,
            _ if matches!(kind, Kind::CleanShared | Kind::CleanInvalid | Kind::MakeInvalid | Kind::WriteClean | Kind::WriteBack | Kind::WriteEvict) => self.rng.pick(&[0u8, 1, 2]),
            _ => self.rng.pick(&[1u8, 2]),
        };
        let barrier = kind.is_barrier();
        let dvm = matches!(kind, Kind::DvmMessage | Kind::DvmComplete);
        let line_sized = kind.line_sized();
        let mut len = if barrier || dvm || kind.single_beat() { 0 } else if line_sized { 3 } else { self.rng.below(4) as u8 };
        let mut size = if kind.single_beat() && !dvm && !barrier { 4 } else { self.rng.pick(&[2u8, 3, 4, 4, 4]) };
        let mut burst = if line_sized && !kind.single_beat() { self.rng.pick(&[INCR, INCR, WRAP]) } else { INCR };
        let mut cache = if barrier || dvm { 0b0010 } else if kind == Kind::ReadNoSnoop || kind == Kind::WriteNoSnoop { self.rng.pick(&[0b0010u8, 0b1111, 0b0011, 0b0000]) } else { 0b1111 };
        let mut addr = if barrier { 0 } else if dvm { self.rng.pick(&[0x0u64, 0x1230, 1 << 15 | 4 << 12, 3 << 12 | 1]) } else { self.line() };
        if line_sized && !dvm && self.rng.pct(90) {
            addr &= !63;
        }
        let mut lock = !write && self.rng.pct(10);
        let mut unique = kind == Kind::WriteEvict;
        if self.rng.pct(14) {
            // a perturbed field
            match self.rng.below(9) {
                0 => len = self.rng.below(16) as u8,
                1 => size = self.rng.below(7) as u8,
                2 => burst = self.rng.pick(&[FIXED, INCR, WRAP, 3]),
                3 => cache = self.rng.below(16) as u8,
                4 => addr ^= 1 << self.rng.below(13),
                5 => domain = self.rng.below(4) as u8,
                6 => snoop = self.rng.below(16) as u8,
                7 => lock = !lock,
                _ => unique = !unique,
            }
        }
        let id = self.id();
        let prot = self.rng.below(8) as u8 & if self.rng.pct(90) { 0 } else { 7 };
        let bar = u8::from(bar0) | if self.rng.pct(3) { 2 } else { 0 };
        self.ev(Ev::Req(AReq { mgr, write, id, addr, len, size, burst, lock, cache, prot, domain, bar, snoop, unique }));
        if write {
            self.wr.push((mgr, id, kind));
        } else {
            self.rd.push((mgr, id, kind, len));
        }
    }

    fn respond_read(&mut self) {
        if self.rd.is_empty() {
            return;
        }
        let i = self.rng.below(self.rd.len() as u64) as usize;
        let (mgr, id, kind, len) = self.rd.remove(i);
        let n = if self.rng.pct(92) { u32::from(len) + 1 } else { 1 + self.rng.below(5) as u32 };
        let shared = self.rng.pct(40);
        let pd = self.rng.pct(25);
        let err = if self.rng.pct(10) { self.rng.pick(&[1u8, 2, 3]) } else { 0 };
        let resp = err | u8::from(pd) << 2 | u8::from(shared) << 3;
        let resp = if self.rng.pct(5) { self.rng.below(16) as u8 } else { resp };
        for b in 0..n {
            let last = b == n - 1 || self.rng.pct(2);
            let rid = if self.rng.pct(2) { id ^ 1 } else { id };
            self.ev(Ev::R { mgr, id: rid, last, resp });
        }
        if self.classes[mgr] == Class::Ace && self.rng.pct(90) {
            if self.rng.pct(70) {
                self.ev(Ev::Rack { mgr });
            } else {
                self.rack.push(mgr);
            }
        }
        let _ = kind;
    }

    fn respond_write(&mut self) {
        if self.wr.is_empty() {
            return;
        }
        let i = self.rng.below(self.wr.len() as u64) as usize;
        let (mgr, id, _) = self.wr.remove(i);
        let resp = if self.rng.pct(10) { self.rng.below(4) as u8 } else { 0 };
        self.ev(Ev::B { mgr, id, resp });
        if self.classes[mgr] == Class::Ace && self.rng.pct(90) {
            if self.rng.pct(70) {
                self.ev(Ev::Wack { mgr });
            } else {
                self.wack.push(mgr);
            }
        }
    }

    fn snoop(&mut self) {
        let mgr = self.rng.below(self.classes.len() as u64) as usize;
        let kinds = [Kind::ReadOnce, Kind::ReadShared, Kind::ReadClean, Kind::ReadNotSharedDirty, Kind::ReadUnique, Kind::CleanShared, Kind::CleanInvalid, Kind::MakeInvalid, Kind::DvmMessage, Kind::DvmComplete];
        let kind = self.rng.pick(&kinds);
        let addr = if matches!(kind, Kind::DvmMessage | Kind::DvmComplete) { self.rng.pick(&[0u64, 0x1230, 1 << 15 | 4 << 12]) } else { self.line() & if self.rng.pct(90) { !63 } else { !0 } };
        let snoop = if self.rng.pct(95) { encode_snoop(kind) } else { self.rng.below(16) as u8 };
        self.ev(Ev::Ac { mgr, addr, snoop });
        self.snp.push((mgr, addr, kind));
    }

    fn snoop_response(&mut self) {
        if self.snp.is_empty() {
            return;
        }
        let i = self.rng.below(self.snp.len() as u64) as usize;
        let (mgr, _, _) = self.snp.remove(i);
        let resp = if self.rng.pct(80) { self.rng.pick(&[0u8, 1, 0b00101, 0b01001, 0b01101, 0b10001, 0b00100, 0b01000]) } else { self.rng.below(32) as u8 };
        self.ev(Ev::Cr { mgr, resp });
        if resp & 1 != 0 {
            let n = if self.rng.pct(90) { 4 } else { 1 + self.rng.below(5) as u32 };
            for b in 0..n {
                self.ev(Ev::Cd { mgr, last: b == n - 1 });
            }
        } else if self.rng.pct(5) {
            self.ev(Ev::Cd { mgr, last: true });
        }
    }

    fn trans(&mut self) {
        let mgr = self.rng.below(self.classes.len() as u64) as usize;
        let addr = self.line() & !63;
        let from = self.rng.pick(&St::ALL);
        let to = self.rng.pick(&St::ALL);
        let kind = self.rng.pick(&ALL_KINDS);
        let why = match self.rng.below(5) {
            0 => Why::Read { kind, is_shared: self.rng.pct(50), pass_dirty: self.rng.pct(30) },
            1 => Why::Write { kind, shareable: self.rng.pct(70) },
            2 => Why::Snoop { kind, resp: self.rng.below(32) as u8 },
            3 => Why::Store,
            _ => Why::Drop,
        };
        self.ev(Ev::Trans { mgr, addr, from, to, why });
    }

    fn step(&mut self) {
        match self.rng.below(22) {
            0..=2 => self.request(false),
            3..=5 => self.respond_read(),
            6..=7 => self.request(true),
            8..=9 => self.respond_write(),
            10 => {
                if let Some(mgr) = self.rack.pop() {
                    self.ev(Ev::Rack { mgr });
                } else {
                    let mgr = self.rng.below(self.classes.len() as u64) as usize;
                    self.ev(Ev::Rack { mgr });
                }
            }
            11 => {
                if let Some(mgr) = self.wack.pop() {
                    self.ev(Ev::Wack { mgr });
                } else {
                    let mgr = self.rng.below(self.classes.len() as u64) as usize;
                    self.ev(Ev::Wack { mgr });
                }
            }
            12..=13 => self.snoop(),
            14..=15 => self.snoop_response(),
            16 => {
                let mgr = self.rng.below(self.classes.len() as u64) as usize;
                let last = self.rng.pct(50);
                self.ev(Ev::Cd { mgr, last });
            }
            17..=20 => self.trans(),
            _ => {
                if self.rng.pct(30) {
                    let mgr = self.rng.below(self.classes.len() as u64) as usize;
                    self.ev(Ev::Unknown { mgr, what: "arvalid".into() });
                } else {
                    self.respond_read();
                    self.respond_write();
                }
            }
        }
    }
}

#[test]
fn seeded_event_streams_pin_every_violation() {
    let mut h = Fnv::new();
    let mut fired = std::collections::BTreeSet::new();
    let mut total = 0usize;
    for seed in 1..=4000u64 {
        let mut g = Gen::new(seed);
        for _ in 0..60 + seed % 80 {
            g.step();
        }
        // drain: answer everything open, in a legal way most of the time
        for _ in 0..40 {
            g.respond_read();
            g.respond_write();
            g.snoop_response();
        }
        g.ck.finish();
        total += g.ck.violations.len();
        for v in &g.ck.violations {
            fired.insert(v.rule);
        }
        h.feed(&(seed, g.ck.violations.iter().map(|v| (v.cycle, v.rule, v.mgr, v.msg.clone())).collect::<Vec<_>>(), &g.ck.counts));
        if seed % 100 == 0 {
            cp("streams", (seed / 100) as u32, &h);
        }
    }
    // the streams reach a large part of the rule catalogue, and are not all violations
    assert!(fired.len() >= 54, "only {} rules fired: {fired:?}", fired.len());
    assert!(total > 500);
    pin("streams", h.0);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// sweeps: one event (or one short exchange) per fresh checker, fields drawn from the interesting values of each

fn fresh(snoop_filter: bool, barriers: bool) -> Checker {
    fresh_bus(snoop_filter, barriers, 16)
}

fn fresh_bus(snoop_filter: bool, barriers: bool, bus: usize) -> Checker {
    let mut c = AceCfg::new(vec![Class::Ace, Class::Lite, Class::Ace5Lite, Class::Ace], bus, 64);
    c.snoop_filter = snoop_filter;
    c.barriers = barriers;
    Checker::new(c)
}

fn digest_ck(h: &mut Fnv, ck: &Checker) {
    h.feed(&ck.violations.iter().map(|v| (v.cycle, v.rule, v.mgr, v.msg.clone())).collect::<Vec<_>>());
}

fn areq_of(rng: &mut Rng, mgr: usize, id: u32) -> (AReq, Kind) {
    let write = rng.pct(45);
    let kinds: Vec<Kind> = ALL_KINDS.iter().copied().filter(|k| k.is_write() == write).collect();
    let kind = rng.pick(&kinds);
    let (bar0, mut snoop) = if write { encode_write(kind) } else { encode_read(kind) };
    let mut domain = rng.pick(&[0u8, 1, 2, 3, 1, 2]);
    if rng.pct(50) {
        domain = if matches!(kind, Kind::ReadNoSnoop | Kind::WriteNoSnoop) { rng.pick(&[0u8, 3]) } else { rng.pick(&[1u8, 2]) };
    }
    let len = rng.pick(&[0u8, 0, 1, 1, 2, 3, 3, 3, 4, 5, 6, 7, 7, 8, 14, 15, 15, 16, 17, 31, 255]);
    let size = rng.pick(&[0u8, 1, 2, 3, 4, 4, 4, 5, 6, 7]);
    let burst = rng.pick(&[INCR, INCR, WRAP, FIXED, 3]);
    let cache = rng.pick(&[0b0000u8, 0b0001, 0b0010, 0b0011, 0b0110, 0b0111, 0b1010, 0b1011, 0b1110, 0b1111, 0b1111]);
    let addr = rng.pick(&[0x1000u64, 0x1004, 0x1008, 0x1010, 0x1020, 0x1030, 0x103f, 0x0fc0, 0x0ff8, 0x1fff, 0x2000, 0x1ff0, 0x1040, 0x1c0, 0x8000_0000, 0x8000_0010]);
    let mut r = AReq { mgr, write, id, addr, len, size, burst, lock: rng.pct(15), cache, prot: rng.below(8) as u8, domain, bar: u8::from(bar0), snoop, unique: rng.pct(25) };
    match rng.below(10) {
        0 => r.bar = rng.below(4) as u8,
        1 => snoop = rng.below(16) as u8,
        _ => {}
    }
    r.snoop = snoop;
    (r, kind)
}

#[test]
fn request_field_sweep_pins_every_violation() {
    let mut h = Fnv::new();
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let mut fired = std::collections::BTreeSet::new();
    for i in 0..1_000_000u32 {
        let mut ck = fresh_bus(i % 3 != 0, i % 5 != 0, [16, 16, 4, 8, 32, 64][(i / 15 % 6) as usize]);
        let mgr = (rng.below(4)) as usize;
        let id0 = rng.below(4) as u32;
        let (r, _) = areq_of(&mut rng, mgr, id0);
        let second = rng.pct(30);
        ck.event(1, Ev::Req(r.clone()));
        if second {
            // a second request: same id (id reuse), the other channel, a DVM second part, a barrier pair
            let id1 = if rng.pct(50) { r.id } else { r.id + 1 };
            let (mut r2, _) = areq_of(&mut rng, mgr, id1);
            if rng.pct(30) {
                r2.write = !r.write;
            }
            ck.event(2, Ev::Req(r2));
        }
        ck.finish();
        fired.extend(ck.violations.iter().map(|v| v.rule));
        digest_ck(&mut h, &ck);
        if i % 20_000 == 19_999 {
            cp("req_sweep", i / 20_000, &h);
        }
    }
    assert!(fired.len() >= 20, "{}", fired.len());
    pin("req_sweep", h.0);
}

#[test]
fn response_sweep_pins_every_violation() {
    let mut h = Fnv::new();
    let mut n_cp = 0;
    for (ki, &kind) in ALL_KINDS.iter().enumerate() {
        for class_idx in [0usize, 1, 2] {
            for (len, size) in [(3u8, 4u8), (0, 4), (1, 4), (7, 3)] {
                for burst in [INCR, WRAP] {
                    for nbeats in [1u32, 2, 3, 4, 5, 8] {
                        for resp in 0..16u8 {
                            let mut ck = fresh_bus(true, true, [16, 4, 8, 32, 64][(nbeats as usize + resp as usize) % 5]);
                            let write = kind.is_write();
                            let (bar0, snoop) = if write { encode_write(kind) } else { encode_read(kind) };
                            let domain = if matches!(kind, Kind::ReadNoSnoop | Kind::WriteNoSnoop) { 0 } else { 2 };
                            let barrier = kind.is_barrier();
                            let r = AReq { mgr: class_idx, write, id: 1, addr: if barrier { 0 } else { 0x1000 }, len: if barrier { 0 } else { len }, size, burst, lock: resp & 8 != 0 && !write, cache: if barrier { 0b0010 } else { 0b1111 }, prot: 0, domain, bar: u8::from(bar0), snoop, unique: kind == Kind::WriteEvict };
                            ck.event(1, Ev::Req(r));
                            if write {
                                ck.event(2, Ev::B { mgr: class_idx, id: 1, resp: resp & 3 });
                                if class_idx == 0 && resp & 4 == 0 {
                                    ck.event(3, Ev::Wack { mgr: class_idx });
                                }
                            } else {
                                for b in 0..nbeats {
                                    ck.event(2 + u64::from(b), Ev::R { mgr: class_idx, id: 1, last: b == nbeats - 1, resp });
                                }
                                if class_idx == 0 && resp & 4 != 0 || resp == 3 {
                                    ck.event(20, Ev::Rack { mgr: class_idx });
                                }
                            }
                            ck.finish();
                            digest_ck(&mut h, &ck);
                        }
                    }
                }
            }
        }
        n_cp += 1;
        cp("resp_sweep", n_cp, &h);
        let _ = ki;
    }
    pin("resp_sweep", h.0);
}

#[test]
fn snoop_sweep_pins_every_violation() {
    let mut h = Fnv::new();
    let mut n_cp = 0;
    // prime a line so that the checker holds a state set for the snooped manager
    let primes: [Option<(Kind, u8)>; 6] = [None, Some((Kind::ReadUnique, 0b0000)), Some((Kind::ReadShared, 0b1000)), Some((Kind::ReadShared, 0b0100)), Some((Kind::ReadClean, 0b0000)), Some((Kind::ReadNotSharedDirty, 0b1100))];
    for snoop_code in 0..16u8 {
        for prime in primes {
            for mgr in [0usize, 1, 3] {
                for addr in [0x1000u64, 0x1008, 0x2000] {
                    for cr in 0..32u8 {
                        for cd in [0u32, 1, 2, 4, 5] {
                            let mut ck = fresh(true, true);
                            let mut c = 0u64;
                            let mut ev = |ck: &mut Checker, e: Ev| {
                                c += 1;
                                ck.event(c, e);
                            };
                            if let Some((k, resp)) = prime {
                                let (b, s) = encode_read(k);
                                let r = AReq { mgr, write: false, id: 1, addr: 0x1000, len: 3, size: 4, burst: INCR, lock: false, cache: 0b1111, prot: 0, domain: 2, bar: u8::from(b), snoop: s, unique: false };
                                ev(&mut ck, Ev::Req(r));
                                for b in 0..4 {
                                    ev(&mut ck, Ev::R { mgr, id: 1, last: b == 3, resp });
                                }
                                if mgr == 0 || mgr == 3 {
                                    ev(&mut ck, Ev::Rack { mgr });
                                }
                            }
                            ev(&mut ck, Ev::Ac { mgr, addr, snoop: snoop_code });
                            ev(&mut ck, Ev::Cr { mgr, resp: cr });
                            for b in 0..cd {
                                ev(&mut ck, Ev::Cd { mgr, last: b == cd - 1 });
                            }
                            ck.finish();
                            digest_ck(&mut h, &ck);
                        }
                    }
                }
            }
        }
        n_cp += 1;
        cp("snoop_sweep", n_cp, &h);
    }
    pin("snoop_sweep", h.0);
}

#[test]
fn state_report_sweep_pins_every_violation() {
    let mut h = Fnv::new();
    let mut n_cp = 0;
    let primes: [Option<(Kind, u8)>; 7] = [None, Some((Kind::ReadUnique, 0b0000)), Some((Kind::ReadShared, 0b1000)), Some((Kind::ReadShared, 0b0100)), Some((Kind::ReadClean, 0b0000)), Some((Kind::ReadNotSharedDirty, 0b1100)), Some((Kind::CleanUnique, 0b0000))];
    for sf in [true, false] {
        for prime in primes {
            for from in St::ALL {
                for to in St::ALL {
                    let mut whys: Vec<Why> = vec![Why::Store, Why::Drop];
                    for k in ALL_KINDS {
                        for sh in [false, true] {
                            for pd in [false, true] {
                                whys.push(Why::Read { kind: k, is_shared: sh, pass_dirty: pd });
                            }
                            whys.push(Why::Write { kind: k, shareable: sh });
                        }
                    }
                    for k in [Kind::ReadOnce, Kind::ReadShared, Kind::ReadClean, Kind::ReadNotSharedDirty, Kind::ReadUnique, Kind::CleanShared, Kind::CleanInvalid, Kind::MakeInvalid] {
                        for resp in 0..32u8 {
                            whys.push(Why::Snoop { kind: k, resp });
                        }
                    }
                    for why in whys {
                        let mut ck = fresh(sf, true);
                        let mut c = 0u64;
                        if let Some((k, resp)) = prime {
                            let (b, s) = encode_read(k);
                            let r = AReq { mgr: 0, write: false, id: 1, addr: 0x1000, len: if k == Kind::CleanUnique { 0 } else { 3 }, size: 4, burst: INCR, lock: false, cache: 0b1111, prot: 0, domain: 2, bar: u8::from(b), snoop: s, unique: false };
                            c += 1;
                            ck.event(c, Ev::Req(r));
                            for b in 0..(if k == Kind::CleanUnique { 1 } else { 4 }) {
                                c += 1;
                                ck.event(c, Ev::R { mgr: 0, id: 1, last: b == 3 || k == Kind::CleanUnique, resp });
                            }
                            c += 1;
                            ck.event(c, Ev::Rack { mgr: 0 });
                        }
                        c += 1;
                        ck.event(c, Ev::Trans { mgr: 0, addr: 0x1000, from, to, why });
                        ck.finish();
                        digest_ck(&mut h, &ck);
                    }
                }
            }
            n_cp += 1;
            cp("state_sweep", n_cp, &h);
        }
    }
    pin("state_sweep", h.0);
}

#[test]
fn rule_ids_and_names_follow_the_catalogue_and_the_defaults_are_the_documented_ones() {
    // docs/ref/ace/rules.md: `| ID | Name | ...` rows; each Rule's id() is the ID of the row that names it
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/ace/rules.md")).expect("rules.md");
    let mut rows = std::collections::BTreeMap::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split('|').map(str::trim).collect();
        if c.len() >= 5 && c[1].contains('-') && c[1].chars().next().is_some_and(|x| x.is_ascii_uppercase()) && !c[1].starts_with("NC-") {
            rows.insert(c[2].to_string(), c[1].to_string());
        }
    }
    let mut n = 0;
    for r in Rule::all() {
        let name = format!("{r:?}");
        assert_eq!(rows.get(&name).map(String::as_str), Some(r.id()), "{name}");
        assert!(!r.cite().is_empty() && r.cite() != "?", "{name}");
        n += 1;
    }
    assert_eq!(n, rows.len(), "every catalogue row has a Rule");
    let ids: std::collections::BTreeSet<&str> = Rule::all().map(Rule::id).collect();
    assert_eq!(ids.len(), n, "the ids are distinct");
    let cites: std::collections::BTreeSet<&str> = Rule::all().map(Rule::cite).collect();
    assert!(cites.len() > n / 2);
    let c = AceCfg::new(vec![Class::Ace], 16, 64);
    assert_eq!((c.data_bytes, c.line_bytes, c.snoop_filter, c.barriers), (16, 64, true, true));
    let mut ck = Checker::new(c);
    assert!(ck.violations.is_empty() && ck.counts.is_empty() && ck.tap.is_none());
    assert_eq!(ck.fired_count(Rule::ReadCombReserved), 0);
    let r = AReq { mgr: 0, write: false, id: 1, addr: 0x1000, len: 3, size: 4, burst: INCR, lock: false, cache: 0b1111, prot: 0, domain: 2, bar: 0, snoop: 0b0100, unique: false };
    ck.event(1, Ev::Req(r.clone()));
    ck.event(2, Ev::Req(AReq { snoop: 0b0101, ..r }));
    assert!(ck.fired(Rule::ReadCombReserved) && !ck.fired(Rule::WriteCombReserved));
    assert_eq!(ck.fired_count(Rule::ReadCombReserved), 2);
    assert_eq!(ck.cfg().data_bytes, 16);
    ck.tap = Some(Vec::new());
    ck.event(3, Ev::Rack { mgr: 0 });
    assert_eq!(ck.tap.take().unwrap(), vec![(3, Ev::Rack { mgr: 0 })]);
}
