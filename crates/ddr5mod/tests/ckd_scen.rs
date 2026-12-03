// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CKD pin-level scenarios against the model and the independent output monitor: the clean script is clean, the defect (or the violating
//! host script) shows exactly its rule.

use ddr5::Bits;
use ddr5mod::ckd::{Ckd, CkdEv, CkdFault, CkdIn, CkdMon, KEYS, script};

fn run(key: &str, neg: bool, fault: Option<CkdFault>) -> Vec<&'static str> {
    let mut c = Ckd::new(416);
    c.fault = fault;
    let mut m = CkdMon::new();
    let mut p = CkdIn { dck: [Bits::bit(false); 4], drst_n: Bits::bit(false) };
    let mut ids: Vec<&'static str> = Vec::new();
    let ev = script(key, neg);
    let mut i = 0;
    while i < ev.len() {
        let t = ev[i].0;
        while i < ev.len() && ev[i].0 == t {
            match ev[i].1 {
                CkdEv::Dck(k, v) => p.dck[k] = Bits::bit(v),
                CkdEv::Drst(v) => p.drst_n = Bits::bit(v),
                CkdEv::Sb(rw, op) => {
                    c.sb_write(t, rw, op);
                    m.sb_write(t, rw, op);
                }
            }
            i += 1;
        }
        m.input(t, &p);
        let q = c.eval(t, &p);
        m.check(t, &p, &q);
    }
    ids.extend(c.take_findings().iter().map(|f| f.rule.id()));
    ids.extend(m.findings.iter().map(|f| f.rule.id()));
    ids.sort_unstable();
    ids.dedup();
    ids
}

#[test]
fn clean_scripts_are_clean() {
    for (k, _, _) in KEYS {
        assert_eq!(run(k, false, None), Vec::<&str>::new(), "{k}");
    }
}

#[test]
fn violating_forms_show_exactly_their_rule() {
    for (k, id, f) in KEYS {
        let fault = CkdFault::ALL.iter().find(|x| x.1 == *f).map(|x| x.0);
        assert!(f.is_empty() || fault.is_some(), "{k}: no defect {f}");
        assert_eq!(run(k, true, fault), vec![*id], "{k}");
    }
}
