// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mini DisplayPort 1.0 (VESA Mini DisplayPort Connector Standard 1.0, 2009): the digital content of an otherwise mechanical standard, which is the pin-to-signal assignment of the
//! two connector roles (Tables 2-1, 2-2) and the wiring of the cable and adaptor assemblies (Figures 2-8 .. 2-12). A cable or adaptor is a permutation of the 20 pins; the lane
//! swaps of a sink-side connector are what lets one cable carry ML_Lane n to ML_Lane n. The tables are data; `check_wiring` is the continuity checker, which derives the assembly
//! from the two connector tables and compares it with the figure, so a transcription error in any of the six tables shows.

/// The signals of a DisplayPort or Mini DisplayPort connector (the six ground pins are told apart by their pin).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sig {
    Gnd,
    L(u8, bool), // ML_Lane n, true = (p)
    Aux(bool),
    Hpd,
    Cfg(u8),
    Pwr,
}

use Sig::*;

/// Table 2-1: the source side Mini DisplayPort connector, pin 1 .. 20.
pub const MDP_SRC: [Sig; 20] = [Gnd, Hpd, L(0, true), Cfg(1), L(0, false), Cfg(2), Gnd, Gnd, L(1, true), L(3, true), L(1, false), L(3, false), Gnd, Gnd, L(2, true), Aux(true), L(2, false), Aux(false), Gnd, Pwr];
/// Table 2-2: the sink side Mini DisplayPort connector.
pub const MDP_SINK: [Sig; 20] = [Gnd, Hpd, L(3, false), Cfg(1), L(3, true), Cfg(2), Gnd, Gnd, L(2, false), L(0, false), L(2, true), L(0, true), Gnd, Gnd, L(1, false), Aux(true), L(1, true), Aux(false), Gnd, Pwr];
/// The full size source connector (DP 1.1a pin assignment table, as the Mini DisplayPort figures use it).
pub const DP_SRC: [Sig; 20] = [L(0, true), Gnd, L(0, false), L(1, true), Gnd, L(1, false), L(2, true), Gnd, L(2, false), L(3, true), Gnd, L(3, false), Cfg(1), Cfg(2), Aux(true), Gnd, Aux(false), Hpd, Gnd, Pwr];
/// The full size sink connector.
pub const DP_SINK: [Sig; 20] = [L(3, false), Gnd, L(3, true), L(2, false), Gnd, L(2, true), L(1, false), Gnd, L(1, true), L(0, false), Gnd, L(0, true), Cfg(1), Cfg(2), Aux(true), Gnd, Aux(false), Hpd, Gnd, Pwr];

/// A connector kind at one end of an assembly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    MdpSrc,
    MdpSink,
    DpSrc,
    DpSink,
}

pub fn table(e: End) -> &'static [Sig; 20] {
    match e {
        End::MdpSrc => &MDP_SRC,
        End::MdpSink => &MDP_SINK,
        End::DpSrc => &DP_SRC,
        End::DpSink => &DP_SINK,
    }
}

/// One wire of an assembly: from pin `a` (1-based) of the near connector to pin `b` of the far one, `None` for the pin 20 of a cable (no wire: DP_PWR).
pub type Wire = (u8, Option<u8>);

/// Figure 2-8: Mini DisplayPort source to Mini DisplayPort sink cable. Figure 2-9: Mini DisplayPort source to full size sink. Figure 2-10: full size source to Mini DisplayPort sink.
/// Figure 2-11: Mini DisplayPort source plug to full size source-side connector (adaptor, pin 20 wired). The wires are listed in the figures' row order.
pub const FIG_2_8: [Wire; 20] = [(1, Some(8)), (3, Some(12)), (5, Some(10)), (7, Some(13)), (9, Some(17)), (11, Some(15)), (13, Some(7)), (15, Some(11)), (17, Some(9)), (19, Some(19)), (2, Some(2)), (4, Some(4)), (6, Some(6)), (8, Some(1)), (10, Some(5)), (12, Some(3)), (14, Some(14)), (16, Some(16)), (18, Some(18)), (20, None)];
pub const FIG_2_9: [Wire; 20] = [(1, Some(11)), (3, Some(12)), (5, Some(10)), (7, Some(8)), (9, Some(9)), (11, Some(7)), (13, Some(5)), (15, Some(6)), (17, Some(4)), (19, Some(19)), (2, Some(18)), (4, Some(13)), (6, Some(14)), (8, Some(2)), (10, Some(3)), (12, Some(1)), (14, Some(16)), (16, Some(15)), (18, Some(17)), (20, None)];
pub const FIG_2_10: [Wire; 20] = [(2, Some(8)), (1, Some(12)), (3, Some(10)), (5, Some(13)), (4, Some(17)), (6, Some(15)), (8, Some(7)), (7, Some(11)), (9, Some(9)), (19, Some(19)), (18, Some(2)), (13, Some(4)), (14, Some(6)), (11, Some(1)), (10, Some(5)), (12, Some(3)), (16, Some(14)), (15, Some(16)), (17, Some(18)), (20, None)];
pub const FIG_2_11: [Wire; 20] = [(1, Some(2)), (3, Some(1)), (5, Some(3)), (7, Some(5)), (9, Some(4)), (11, Some(6)), (13, Some(8)), (15, Some(7)), (17, Some(9)), (19, Some(19)), (2, Some(18)), (4, Some(13)), (6, Some(14)), (8, Some(11)), (10, Some(10)), (12, Some(12)), (14, Some(16)), (16, Some(15)), (18, Some(17)), (20, Some(20))];

/// Continuity of an assembly between `near` and `far` connectors: every wire joins pins that carry the same signal (ground pins join ground pins, p to p and n to n), every pin
/// is wired once at most on either side, and the cable has no wire on pin 20 unless `pwr` (the adaptor wires all 20). Returns the faults.
pub fn check_wiring(near: End, far: End, wires: &[Wire], pwr: bool) -> Vec<String> {
    let mut v = Vec::new();
    let (tn, tf) = (table(near), table(far));
    let (mut un, mut uf) = ([false; 21], [false; 21]);
    for &(a, b) in wires {
        let (a, sa) = (a as usize, tn[a as usize - 1]);
        if std::mem::replace(&mut un[a], true) {
            v.push(format!("near pin {a} wired twice"));
        }
        match b {
            None if sa == Pwr && !pwr => {}
            None => v.push(format!("near pin {a} ({sa:?}) has no wire")),
            Some(b) => {
                let b = b as usize;
                if std::mem::replace(&mut uf[b], true) {
                    v.push(format!("far pin {b} wired twice"));
                }
                let sb = tf[b - 1];
                if sa == Pwr && !pwr {
                    v.push("a cable wires DP_PWR (pin 20 has no wire in a cable)".into());
                }
                if sa != sb {
                    v.push(format!("near pin {a} {sa:?} joins far pin {b} {sb:?}"));
                }
            }
        }
    }
    if wires.len() != 20 {
        v.push(format!("{} wires", wires.len()));
    }
    v
}
