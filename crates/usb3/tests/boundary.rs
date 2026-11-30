// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Limit pairs for the USB 3 line checker: thresholds found by scanning one input one tick at a time and pinning the first tick at which a rule fires, so
//! that moving a limit by one tick (or one symbol) in the checker is a failing test. Written after a mutation run (tools/mutate,
//! docs/ref/usb3/mutation-report.md) showed the model-driven tests left them free.

mod common;
mod gen2neg;

use common::W;
use gen2neg::W2;
use usb3::Rule;
use usb3::checker::LineItem;
use usb3::checker::{CheckCfg, Checker, Encoder};
use usb3::code::{COM, SKP};
use usb3::hdr::*;
use usb3::mac::Item;
use usb3::sym::Sym;

/// The first value in `lo..hi` for which `f` reports the rule `id`.
fn first(lo: u64, hi: u64, f: impl Fn(u64) -> bool) -> Option<u64> {
    (lo..hi).find(|&v| f(v))
}

/// After the LPMA of a U1 entry the link is silent (Gen 1: 100 ns, Gen 2: 150 ns of margin for the block padding and the PHY pipeline): a symbol later than
/// that, before any LFPS exit, is a violation. The first violating tick after the end of the handshake is pinned for both rates.
#[test]
fn symbol_after_lpma_is_tolerated_for_50_gen1_ticks_and_75_scaled_gen2_ticks() {
    let g1 = |off: u64| {
        let mut w = W::new();
        w.to_u0();
        w.enter_u1();
        let t = w.t + off;
        w.c.feed(0, t, LineItem::Code(0x2FA));
        w.c.rule_set().contains(&Rule::UxSilence.id())
    };
    let f1 = first(0, 200, g1).expect("a late symbol is flagged");
    assert_eq!(f1, 50, "Gen 1: more than 50 ticks (100 ns) after the end of the LPMA");
    let g2 = |off: u64| {
        let mut w = W2::new();
        w.to_u0();
        w.lc(0, Lc::GoU1);
        w.flush();
        w.lc(1, Lc::Lau);
        w.flush();
        w.fill = [false; 2];
        w.lc(0, Lc::Lpma);
        w.flush();
        let t = w.t + off;
        w.c.feed(0, t, LineItem::Sym2(usb3::sym::Sym { d: 0, k: false }));
        w.c.rule_set().contains(&Rule::UxSilence.id())
    };
    let f2 = first(0, 400, g2).expect("a late symbol is flagged");
    assert_eq!(f2, 181, "Gen 2: more than 75 Gen 1 ticks (150 ns) = 181 ticks of 825 ps");
}

/// The SKP ordered-set interval: more than `skp_limit` symbols (lane ticks) without a SKP ordered set. Fed from a fresh checker, the (limit + 1)-th symbol
/// that is not a SKP symbol is the first violation, in all four line modes; where SKP symbols are not counted (8b/10b) they are interleaved to prove it.
#[test]
fn skp_interval_fires_on_the_symbol_after_the_limit_in_every_mode() {
    const L: u32 = 40;
    let modes: [(&str, CheckCfg, bool); 4] = [("gen1", CheckCfg::default(), true), ("gen2", CheckCfg::gen2(), false), ("gen1x2", CheckCfg::gen1x2(), true), ("gen2x2", CheckCfg::gen2x2(), false)];
    for (name, mut cfg, skips_uncounted) in modes {
        cfg.skp_limit = L;
        let x2 = cfg.x2;
        let gen2 = cfg.gen2;
        let mut c = Checker::new(cfg);
        let mut enc = if gen2 { Encoder::new_gen2() } else { Encoder::default() };
        let mut t = 100u64;
        let mut counted = 0u32;
        let mut first = None;
        for i in 0..(L + 20) {
            let skp = skips_uncounted && i % 7 == 3;
            let s = if skp { Sym { d: SKP, k: true } } else { Sym { d: COM, k: true } };
            let it = if x2 && gen2 { enc.enc(Item::Sym2(s, s)) } else if x2 { enc.enc(Item::Sym2(s, s)) } else { enc.enc(Item::Sym(s)) };
            if !skp {
                counted += 1;
            }
            c.feed(0, t, it);
            t += 1;
            if first.is_none() && c.rule_set().contains(&Rule::SkpInterval.id()) {
                first = Some(counted);
            }
        }
        assert_eq!(first, Some(L + 1), "{name}: flagged at the (limit + 1)-th counted symbol");
    }
}
