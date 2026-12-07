// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Loopback BERT format rules and 8b/10b decode errors of the USB 3 line checker, each reported at its own place in the checker (the messages tell the places apart).
//! Written after a mutation run (tools/mutate, docs/ref/usb3/mutation-report.md) showed the model-driven tests exercised only one place of each.

mod common;

use common::W;
use usb3::Rule;
use usb3::checker::{CheckCfg, Checker, Encoder, LineItem};
use usb3::code::COM;
use usb3::mac::Item;
use usb3::sym::Sym;

const K28_3: u8 = 0x7c;
const K28_4: u8 = 0x9c;
const K28_7: u8 = 0xfc;

fn k(d: u8) -> (Sym, bool) {
    (Sym { d, k: true }, false)
}
fn dd(d: u8) -> (Sym, bool) {
    (Sym { d, k: false }, false)
}

/// A link that entered Loopback (TS2 with the loopback bit), then a BRST on `dir` followed by `syms`: the messages of the rule `rule`.
fn bert(dir: usize, syms: &[(Sym, bool)], rule: Rule) -> Vec<String> {
    let mut w = W::new();
    w.tx[0].ts(true, 0b100);
    w.flush();
    let mut v = vec![k(COM), k(K28_7)];
    v.extend_from_slice(syms);
    w.raw(dir, &v);
    w.flush();
    w.c.v.iter().filter(|x| x.rule == rule).map(|x| x.msg.clone()).collect()
}

fn any(m: &[String], s: &str) -> bool {
    m.iter().any(|x| x.contains(s))
}

#[test]
fn bert_format_rules_each_report_at_their_own_place() {
    let m = bert(0, &[k(K28_3), dd(0)], Rule::BertFormat);
    assert!(any(&m, "a single K28.3 inside the BERT"), "{m:?}");
    let m = bert(0, &[k(K28_4)], Rule::BertFormat);
    assert!(any(&m, "K symbol 9ch inside the BERT"), "{m:?}");
    let m = bert(0, &[k(K28_3), k(K28_3), dd(0)], Rule::BertFormat);
    assert!(any(&m, "master: a BERC is four K28.3"), "{m:?}");
    // the BERC of the master is four K28.3: no violation
    let m = bert(0, &[k(K28_3), k(K28_3), k(K28_3), k(K28_3)], Rule::BertFormat);
    assert!(m.is_empty(), "{m:?}");
    // the slave: a K symbol / a K28.3 after the two K28.3 of a BCNT
    let m = bert(1, &[k(K28_3), k(K28_3), k(K28_4)], Rule::BertFormat);
    assert!(any(&m, "K symbol after K28.3 K28.3 of a BCNT"), "{m:?}");
    let m = bert(1, &[k(K28_3), k(K28_3), k(K28_3)], Rule::BertFormat);
    assert!(any(&m, "K28.3 after K28.3 K28.3 of a BCNT"), "{m:?}");
    // two different counts
    let m = bert(1, &[k(K28_3), k(K28_3), dd(5), dd(6)], Rule::BertFormat);
    assert!(any(&m, "two different error counts"), "{m:?}");
    let m = bert(1, &[k(K28_3), k(K28_3), dd(5), dd(5)], Rule::BertFormat);
    assert!(m.is_empty(), "{m:?}");
}

/// The BCNT carries the number of BDAT symbols that differ, saturated at 255.
#[test]
fn bcnt_count_saturates_at_255() {
    let run = |count: u8| {
        let mut syms: Vec<(Sym, bool)> = (0..700).map(|_| dd(0xaa)).collect();
        syms.extend([k(K28_3), k(K28_3), dd(count), dd(count)]);
        bert(1, &syms, Rule::BertCount)
    };
    assert!(run(255).is_empty(), "{:?}", run(255));
    assert!(!run(254).is_empty());
    assert!(!run(0).is_empty());
}

/// 8b/10b decoding: a running disparity error and an invalid code group are reported with their own message, on one lane (Gen 1) and on two (Gen 1x2, with the lane number).
#[test]
fn decode_errors_are_reported_per_kind() {
    // K28.5 sent with the same running disparity twice
    let mut enc = Encoder::default();
    let g = match enc.enc(Item::Sym(Sym { d: COM, k: true })) {
        LineItem::Code(g) => g,
        _ => unreachable!(),
    };
    let mut c = Checker::new(CheckCfg::default());
    c.feed(0, 100, LineItem::Code(g));
    c.feed(0, 101, LineItem::Code(g));
    c.feed(0, 102, LineItem::Code(g));
    let m: Vec<_> = c.v.iter().filter(|x| x.rule == Rule::DecodeError).map(|x| x.msg.clone()).collect();
    assert!(any(&m, "running disparity error"), "{m:?}");
    let mut c = Checker::new(CheckCfg::default());
    c.feed(0, 100, LineItem::Code(0));
    let m: Vec<_> = c.v.iter().filter(|x| x.rule == Rule::DecodeError).map(|x| x.msg.clone()).collect();
    assert!(any(&m, "invalid code group"), "{m:?}");
    // two lanes
    let mut c = Checker::new(CheckCfg::gen1x2());
    c.feed(0, 100, LineItem::Code2([g, g]));
    c.feed(0, 101, LineItem::Code2([g, g]));
    c.feed(0, 102, LineItem::Code2([g, g]));
    let m: Vec<_> = c.v.iter().filter(|x| x.rule == Rule::DecodeError).map(|x| x.msg.clone()).collect();
    assert!(any(&m, "lane 0: running disparity error") && any(&m, "lane 1: running disparity error"), "{m:?}");
    let mut c = Checker::new(CheckCfg::gen1x2());
    c.feed(0, 100, LineItem::Code2([0, g]));
    let m: Vec<_> = c.v.iter().filter(|x| x.rule == Rule::DecodeError).map(|x| x.msg.clone()).collect();
    assert!(any(&m, "lane 0: invalid code group"), "{m:?}");
    // LFPS on lane 1 of the Configuration Lane port
    let mut c = Checker::new(CheckCfg::default());
    c.feed(0, 100, LineItem::Lfps1);
    assert!(c.rule_set().contains(&Rule::ConfigLane.id()));
    let mut c = Checker::new(CheckCfg::default());
    c.feed(0, 100, LineItem::LfpsBoth);
    assert!(c.rule_set().contains(&Rule::ConfigLane.id()));
}
