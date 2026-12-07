// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-TL: tuser field maps against `docs/ref/pcie4_uscale_plus_ports.md` (widths) and `docs/ref/pg213-axis.md` section 1.

use pcie4_axis::tuser::defined_bits;
use pcie4_axis::{Interface, Width, fields, tuser_width};

const IFACES: [Interface; 4] = [Interface::Cq, Interface::Cc, Interface::Rq, Interface::Rc];

/// ports.md rows `m_axis_cq_tuser`, `s_axis_cc_tuser`, `s_axis_rq_tuser`, `m_axis_rc_tuser`.
fn port_width(i: Interface, w: Width) -> usize {
    let wide = w == Width::W512;
    match (i, wide) {
        (Interface::Cq, false) => 88,
        (Interface::Cq, true) => 183,
        (Interface::Cc, false) => 33,
        (Interface::Cc, true) => 81,
        (Interface::Rq, false) => 62,
        (Interface::Rq, true) => 137,
        (Interface::Rc, false) => 75,
        (Interface::Rc, true) => 161,
    }
}

#[test]
fn widths_match_generated_ports() {
    for i in IFACES {
        for w in Width::ALL {
            assert_eq!(tuser_width(i, w), port_width(i, w), "{i:?} {w:?}");
        }
    }
}

#[test]
#[allow(clippy::needless_range_loop)]
fn fields_fit_and_do_not_overlap() {
    for i in IFACES {
        for w in Width::ALL {
            let fs = fields(i, w);
            let mut used = vec![None::<&str>; tuser_width(i, w)];
            for f in fs {
                assert!(f.width > 0 && f.width <= 64, "{i:?} {w:?} {}", f.name);
                assert!(f.lo + f.width <= used.len(), "{i:?} {w:?} {} exceeds {}", f.name, used.len());
                for b in f.lo..f.lo + f.width {
                    assert!(used[b].is_none(), "{i:?} {w:?}: {} overlaps {:?} at bit {b}", f.name, used[b]);
                    used[b] = Some(f.name);
                }
            }
        }
    }
}

#[test]
fn every_map_is_gapless_except_cq_narrow() {
    for i in IFACES {
        for w in Width::ALL {
            if i == Interface::Cq && w != Width::W512 {
                continue; // KNOWN_GAPS, see the ignored test below
            }
            assert_eq!(defined_bits(i, w), tuser_width(i, w), "{i:?} {w:?}");
        }
    }
}

#[test]
fn spot_checks_against_the_tables() {
    // [B Table 2-7] CQ: parity 84:53; [A Table 2-15] CQ 512: parity 182:119, is_eop0_ptr 91:88.
    let f = |i, w, n: &str| *fields(i, w).iter().find(|x| x.name == n).unwrap();
    assert_eq!((f(Interface::Cq, Width::W256, "parity").lo, f(Interface::Cq, Width::W256, "parity").width), (53, 32));
    assert_eq!(f(Interface::Cq, Width::W512, "parity").lo, 119);
    assert_eq!(f(Interface::Cq, Width::W512, "is_eop0_ptr").lo, 88);
    // [B Table 2-11] RQ: seq_num[5:4] at 61:60, parity 59:28; [A/B Table 2-19] RQ 512 parity 136:73.
    assert_eq!(f(Interface::Rq, Width::W64, "seq_num_hi").lo, 60);
    assert_eq!(f(Interface::Rq, Width::W512, "parity").lo, 73);
    // [B Table 2-13] RC: discontinue 42, parity 74:43; 512: is_sop3_ptr 75:74, parity 160:97.
    assert_eq!(f(Interface::Rc, Width::W128, "discontinue").lo, 42);
    assert_eq!(f(Interface::Rc, Width::W512, "is_sop3_ptr").lo, 74);
    // [B Table 2-9] CC: discontinue 0, parity 32:1; 512: discontinue 16, parity 80:17.
    assert_eq!(f(Interface::Cc, Width::W64, "parity").lo, 1);
    assert_eq!(f(Interface::Cc, Width::W512, "discontinue").lo, 16);
}

/// KNOWN_GAPS: m_axis_cq_tuser is 88 bits at 64/128/256 (ports table) but PG213 v1.1 Table 2-7 defines bits 84:0 only.
/// Bits 87:85 are in no table we hold; they are not invented. Un-ignore when the v1.3 64/128/256 table is retrieved.
#[test]
#[ignore = "KNOWN_GAP: m_axis_cq_tuser[87:85] undefined in the sources (port is 88 bits, Table 2-7 defines 85)"]
fn cq_narrow_tuser_map_covers_the_whole_port() {
    for w in [Width::W64, Width::W128, Width::W256] {
        assert_eq!(defined_bits(Interface::Cq, w), tuser_width(Interface::Cq, w));
    }
}
