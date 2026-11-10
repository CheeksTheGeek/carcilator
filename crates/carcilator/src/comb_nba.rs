// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--comb-nba-blocking` (also `CARC_COMB_NBA_BLOCKING=1`): Verilator-compatible `<=` in a
//! combinational process (lane v8-compat).
//!
//! IEEE 1800-2023 4.5 commits a `<=` in the NBA region whatever process it sits in, and the default
//! of Carcilator follows it. Verilator runs the `<=` of an `always_comb`, an `always_latch` and an
//! `always @*` as a blocking assignment (`%Warning-COMBDLY`). A design written against that
//! behaviour (BlackParrot's `bsg_dlatch`: `always_latch if (clk_i) data_r <= data_i;` feeding flops
//! clocked on the edge that opens the latch) simulates differently under the LRM. This pass makes
//! the Verilator reading opt-in: every non-blocking write without intra-assignment delay in such a
//! process becomes blocking, and each affected process is named in a warning. It runs on the
//! elaborated design, before every consumer, so the interpreter, the hybrid and the native generator
//! agree.
//!
//! Not rewritten: `always @(a or b)` with an explicit list (clocked for Verilator too), `final`
//! blocks, writes with an intra-assignment delay, `<=` inside functions the process calls, and the
//! processes the elaborator synthesises (sequential UDP state).

use carc_ir::{Design, Op, ProcKind, Sensitivity, WriteKind};

/// Is the switch on (option or environment)?
pub fn enabled(flag: bool) -> bool {
    flag || std::env::var_os("CARC_COMB_NBA_BLOCKING").is_some_and(|v| v != "0")
}

/// Rewrite the combinational processes of `d`; returns how many processes changed.
pub fn apply(d: &mut Design) -> usize {
    let mut n = 0;
    let mut notes = Vec::new();
    let files = &d.files;
    for def in d.defs.iter_mut() {
        let name = def.name.clone();
        let procs: Vec<_> = def.procs.iter().cloned().collect();
        // The state variable of a sequential UDP is an edge-triggered flop (`t_udp_sequential`): the
        // elaborator-made `always_comb` that drives it keeps its `<=` non-blocking.
        let udp: std::collections::HashSet<_> = def
            .vars
            .iter_enumerated()
            .filter(|(_, v)| v.name.as_str().starts_with("__Vudp"))
            .map(|(i, _)| i)
            .collect();
        for (idx, p) in procs.into_iter().enumerate() {
            let comb = match p.kind {
                ProcKind::AlwaysComb | ProcKind::AlwaysLatch => true,
                ProcKind::Always => matches!(p.sens, Sensitivity::Implicit),
                _ => false,
            };
            if !comb {
                continue;
            }
            let (loc, kind, bid) = (p.loc, p.kind, p.body);
            let body = &mut def.bodies[bid];
            let mut hit = 0;
            let ops: Vec<_> = body
                .blocks
                .iter()
                .flat_map(|b| b.ops.iter().copied())
                .collect();
            {
                for v in ops {
                    if let Op::Write { kind, place, .. } = &mut body.values[v].op
                        && matches!(kind, WriteKind::NonBlocking { delay: None })
                        && !matches!(place.root(), Some(carc_ir::Place::Var(x)) if udp.contains(x))
                    {
                        *kind = WriteKind::Blocking;
                        hit += 1;
                    }
                }
            }
            if hit > 0 {
                n += 1;
                let what = match kind {
                    ProcKind::AlwaysComb => "always_comb",
                    ProcKind::AlwaysLatch => "always_latch",
                    _ => "always @*",
                };
                notes.push(format!(
                    "%Warning-COMBDLY: {}Non-blocking assignment '<=' in {what} (process {idx}) of module '{}' ({hit} write{}) executes as a blocking assignment '=' (--comb-nba-blocking)",
                    if loc.line > 0 {
                        format!("{}:{}:{}: ", files.file_name(loc), loc.line, loc.col)
                    } else {
                        String::new()
                    },
                    name,
                    if hit == 1 { "" } else { "s" }
                ));
            }
        }
    }
    notes.sort();
    notes.dedup();
    for m in notes {
        eprintln!("{m}");
    }
    n
}
