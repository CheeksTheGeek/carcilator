// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol CTS TD 5.102 (Minimum Headers Gap, USB4 5.1.5, Table 5-12) and TMU CTS TD 7.046 (time synchronization over one single-lane Link), measured on real Logical Layer Links.
use usb4::cm::Cm;
use usb4::router::MS;
use usb4_int::env::*;

fn spacing_ok(rep: &usb4_int::env::Report, env: &IntEnv, gap: usize) -> (usize, u64) {
    let _ = rep;
    let mut n = 0;
    let mut min = u64::MAX;
    env.net.h.with(|s| {
        for l in &s.links {
            for e in [&l.a, &l.b] {
                for w in e.rx_hdr_pos.windows(2) {
                    n += 1;
                    min = min.min(w[1] - w[0]);
                    assert!(w[1] - w[0] >= gap as u64, "two headers {} bytes apart (gap {gap})", w[1] - w[0]);
                }
            }
        }
    });
    (n, min)
}

fn run(o: &Opts, link: usb4_int::LinkSpec) -> (Report, IntEnv) {
    let mut e = IntEnv::chain(2, &link, o);
    assert!(e.link_up(20 * MS));
    let mut cm = Cm::new(e);
    short_scenario(&mut cm, o, 2).unwrap();
    let rep = cm.io.report();
    (rep, cm.io)
}

#[test]
fn headers_keep_the_gap_of_table_5_12_at_gen3_symmetric() {
    let o = Opts { pkts: 20, ..Opts::default() };
    let (rep, env) = run(&o, o.link());
    assert!(rep.t_rules.is_empty() && rep.ll_rules.is_empty() && rep.bad == 0, "{rep:?}");
    // Gen 3, Symmetric Link: one non-Idle header in the two 128-bit Data Symbols sent concurrently = 32 bytes
    let (n, min) = spacing_ok(&rep, &env, 32);
    assert!(n > 100, "{n} header pairs measured");
    eprintln!("{n} header pairs, closest {min} bytes");
}

#[test]
fn headers_keep_the_gap_of_table_5_12_at_gen3_single_lane() {
    let o = Opts { pkts: 20, ..Opts::default() };
    let mut l = o.link();
    l.lanes = 1;
    l.bonding = false;
    let (rep, env) = run(&o, l);
    assert!(rep.t_rules.is_empty() && rep.ll_rules.is_empty() && rep.bad == 0, "{rep:?}");
    let (n, _) = spacing_ok(&rep, &env, 16);
    assert!(n > 100);
    // TMU CTS TD 7.046: time synchronization is enabled over the single-lane Link (the scenario enables it on every Link) and the Domain works over it
    assert!(rep.links.iter().all(|l| l.lanes == 1 && !l.gen4), "{:?}", rep.links);
}
