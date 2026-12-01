// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AHB Manager + Subordinate + checker back to back: AHB-Lite and AHB5, widths, endianness, wait states, BUSY, waited-transfer changes,
//! ERROR with and without cancel, locked and exclusive sequences, the decoder / default Subordinate bus, the multi-Manager arbiter,
//! plus defects the scoreboard or the checker must catch.

use amba::ahb::check::Rule;
use amba::ahb::harness::*;
use amba::ahb::ic::*;
use amba::ahb::mgr::*;
use amba::ahb::sub::*;
use amba::ahb::*;

fn ok(r: &Report) {
    assert!(r.clean(), "violations {:?} scoreboard {:?} finished {}", r.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>(), r.scoreboard.iter().take(4).collect::<Vec<_>>(), r.finished);
}

fn pair(cfg: AhbCfg, seed: u64, stress: bool, f: impl FnOnce(&mut MgrCfg, &mut SubCfg)) -> (Pair, Report) {
    let mut m = if stress { MgrCfg::stress(cfg.clone(), seed) } else { MgrCfg::new(cfg.clone()) };
    m.seed = seed;
    let mut s = if stress { SubCfg::stress(cfg, seed + 100) } else { SubCfg::new(cfg) };
    s.seed = seed + 100;
    f(&mut m, &mut s);
    let mut p = Pair::new(m, s);
    let r = p.run(3, 600_000);
    (p, r)
}

#[test]
fn lite_widths_clean() {
    amba::trace::enable();
    for bytes in [1usize, 2, 4, 8, 16, 32] {
        let (p, r) = pair(AhbCfg::lite(bytes), 11 + bytes as u64, true, |m, _| {
            m.excl_pct = 0;
            m.n_txns = 300;
        });
        ok(&r);
        assert!(p.ck.stats.transfers > 300);
    }
    amba::trace::check(0x6b3cce64fcdfe926);
}

#[test]
fn ahb5_all_features_clean_across_seeds() {
    amba::trace::enable();
    for seed in 1..=6u64 {
        let cfg = AhbCfg { user_req_bits: 6, user_data_bits: 8, user_resp_bits: 2, ..AhbCfg::ahb5(8) };
        let (p, r) = pair(cfg, seed, true, |m, _| m.n_txns = 500);
        ok(&r);
        let st = &p.mgr.stats;
        assert!(st.bursts.iter().all(|&b| b > 0), "every HBURST type exercised: {:?}", st.bursts);
        assert!(st.busy > 0 && st.narrow > 0 && st.sparse > 0 && st.wrap_wrapped > 0, "{st:?}");
        assert!(st.locked_seqs > 0 && st.excl_seqs > 0);
        assert!(p.ck.stats.wait_cycles > 0 && p.ck.stats.locked > 0);
    }
    amba::trace::check(0x7910fa90cc9a3f0e);
}

#[test]
fn waited_transfer_changes_and_error_cancel_are_exercised() {
    amba::trace::enable();
    let mut early = 0;
    let mut cancels = 0;
    let mut idle_addr = 0;
    for seed in 1..=4u64 {
        let (p, r) = pair(AhbCfg::ahb5(4), seed, true, |m, s| {
            let w = ErrRange { lo: 0x200, hi: 0x300, read: true, write: true };
            m.err = vec![w.clone()];
            s.err = vec![w];
            s.waits = (1, 4);
            m.excl_pct = 0;
            m.n_txns = 600;
        });
        ok(&r);
        early += p.ck.stats.wait_type_changes;
        cancels += p.ck.stats.error_cancels;
        idle_addr += p.ck.stats.idle_addr_changes;
        assert!(p.sub.stats.errors > 0 && p.mgr.stats.errors == p.sub.stats.errors);
    }
    assert!(early > 20 && cancels > 5 && idle_addr > 20, "early {early} cancels {cancels} idle_addr {idle_addr}");
    amba::trace::check(0xcdb5d9a75fbbdf0c);
}

#[test]
fn endianness_be32_and_be8() {
    amba::trace::enable();
    for e in [Endian::Be32, Endian::Be8] {
        let mut cfg = AhbCfg::ahb5(8);
        cfg.endian = e;
        let (_, r) = pair(cfg, 5, true, |m, _| m.excl_pct = 0);
        ok(&r);
    }
    amba::trace::check(0x94f79b12b14b072f);
}

#[test]
fn exclusive_sequences_with_and_without_a_monitor() {
    amba::trace::enable();
    let (p, r) = pair(AhbCfg::ahb5(4), 3, true, |m, _| {
        m.excl_pct = 60;
        m.lock_pct = 0;
        m.n_txns = 300;
    });
    ok(&r);
    assert!(p.mgr.stats.excl_ok > 5 && p.mgr.stats.excl_failed > 5, "{:?}", p.mgr.stats);
    assert_eq!(p.sub.stats.excl_writes_ok, p.mgr.stats.excl_ok);
    // no monitor: HEXOKAY always LOW, every exclusive write fails and does not update memory
    let (p, r) = pair(AhbCfg::ahb5(4), 3, true, |m, s| {
        m.excl_pct = 60;
        m.expect_excl = false;
        s.exclusive = false;
    });
    ok(&r);
    assert_eq!(p.sub.stats.excl_writes_ok, 0);
    amba::trace::check(0x920ac825120a4217);
}

#[test]
fn locked_read_modify_write_sequences() {
    amba::trace::enable();
    let (p, r) = pair(AhbCfg::lite(4), 8, true, |m, _| {
        m.lock_pct = 40;
        m.excl_pct = 0;
        m.n_txns = 300;
    });
    ok(&r);
    assert!(p.mgr.stats.locked_seqs > 20 && p.ck.stats.locked > 40 && p.sub.stats.locked > 40);
    amba::trace::check(0xc4808376ba7ee1f3);
}

fn bus_system(seed: u64) -> System {
    let cfg = AhbCfg::ahb5(4);
    let regions = vec![(0x0, 0x1000), (0x2000, 0x3000)];
    let subs: Vec<Subordinate> = regions
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let mut s = SubCfg::stress(cfg.clone(), seed + i as u64);
            s.mem_base = r.0;
            s.mem_size = r.1 - r.0;
            Subordinate::new(s)
        })
        .collect();
    let bus = Bus::new(&cfg, subs, regions, seed);
    let mut m = MgrCfg::stress(cfg, seed);
    m.addr_lo = 0;
    m.addr_hi = 0x4000;
    m.excl_pct = 0;
    m.n_txns = 600;
    // 0x1000..0x2000 and 0x3000..0x4000 are unmapped: the default Subordinate answers ERROR (IDLE / BUSY zero-wait OKAY)
    m.err = vec![ErrRange { lo: 0x1000, hi: 0x2000, read: true, write: true }, ErrRange { lo: 0x3000, hi: 0x4000, read: true, write: true }];
    m.cancel_pct = 30;
    System::new(m, bus)
}

#[test]
fn decoder_mux_and_default_subordinate() {
    amba::trace::enable();
    for seed in 1..=3 {
        let mut s = bus_system(seed);
        let r = s.run(400_000);
        ok(&r);
        assert!(s.mgr.stats.errors > 10, "default Subordinate ERROR not exercised");
        assert!(s.bus.default.stats.errors > 10 && s.bus.subs.iter().all(|x| x.stats.reads + x.stats.writes > 20));
    }
    amba::trace::check(0xd0ea293c86f33bd1);
}

#[test]
fn multi_manager_arbiter_honours_hmastlock() {
    amba::trace::enable();
    let cfg = AhbCfg::ahb5(4);
    let mk = |i: u64, lo: u64, hi: u64| {
        let mut m = MgrCfg::stress(cfg.clone(), 20 + i);
        m.addr_lo = lo;
        m.addr_hi = hi;
        m.excl_pct = 0;
        m.lock_pct = 25;
        m.n_txns = 200;
        m.cancel_pct = 0;
        Manager::new(m)
    };
    let mgrs = vec![mk(0, 0, 0x400), mk(1, 0x400, 0x800), mk(2, 0x800, 0xc00)];
    let mut scfg = SubCfg::stress(cfg.clone(), 5);
    scfg.mem_size = 0x1000;
    let bus = Bus::new(&cfg, vec![Subordinate::new(scfg)], vec![(0, 0x1000)], 5);
    let mut c = cfg.clone();
    c.hmaster_bits = 8;
    c.regions = vec![(0, 0x1000)];
    let mut sys = MultiSystem::new(MultiBus::new(mgrs, bus), &c);
    let r = sys.run(900_000);
    ok(&r);
    assert!(sys.mb.handovers > 20, "arbiter never handed over: {}", sys.mb.handovers);
    assert!(sys.ck.stats.locked > 30);
    amba::trace::check(0xdd5321c72677defb);
}

#[test]
fn subordinate_defects_are_caught() {
    amba::trace::enable();
    // memory corrupted behind the Manager's back: scoreboard
    let mut mc = MgrCfg::new(AhbCfg::lite(4));
    mc.write_pct = 0;
    mc.addr_hi = 0x400;
    mc.n_txns = 300;
    let mut p = Pair::new(mc, SubCfg::new(AhbCfg::lite(4)));
    for a in 0..0x400 {
        p.sub.mem.write_byte(a, 0x5a);
    }
    let r = p.run(2, 100_000);
    assert!(!r.scoreboard.is_empty(), "corruption not noticed");
    // a Subordinate that answers ERROR with a single cycle: checker RS-1 (wrap the model and rewrite its response)
    let cfg = AhbCfg::lite(4);
    let mut m = MgrCfg::new(cfg.clone());
    m.err = vec![ErrRange { lo: 0, hi: 0x1000, read: true, write: true }];
    m.n_txns = 20;
    let mut s = SubCfg::new(cfg.clone());
    s.err = m.err.clone();
    let mut p = Pair::new(m, s);
    let mut ck_bad = amba::ahb::check::Checker::new(cfg);
    for cyc in 0..400 {
        let rn = cyc >= 3;
        let mm = p.mgr.sig.clone();
        let mut ss = p.sub.sig.clone();
        if ss.hresp && !ss.hready {
            // squash the first ERROR cycle: the second looks like a one-cycle ERROR
            ss.hresp = false;
        }
        ck_bad.sample(rn, &mm, &ss, &AhbXf::default());
        let real = p.sub.sig.clone();
        p.mgr.clock(rn, &real);
        p.sub.clock(rn, &mm, true, real.hready);
    }
    assert!(ck_bad.fired(Rule::ErrorSingleCycle) || ck_bad.fired(Rule::ErrorIncomplete), "{:?}", ck_bad.violations.first());
    amba::trace::check(0x50866b4f19044cfe);
}

#[test]
fn deterministic_per_seed() {
    amba::trace::enable();
    let run = |seed| pair(AhbCfg::ahb5(4), seed, true, |_, _| {}).1.cycles;
    assert_eq!(run(5), run(5));
    assert_ne!(run(5), run(6));
    amba::trace::check(0xcb6fb057f0b47550);
}
