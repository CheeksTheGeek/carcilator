<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Bus bridges, crossbars and coherent systems: mutation report

The bridges (AXI <-> Wishbone, Avalon-MM, TileLink; `crates/amba/src/bridge.rs` and the bridge modules of `wishbone`, `avalon`, `tilelink`), the
interconnects (`wishbone/intercon.rs`, `tilelink/xbar.rs`, `amba/ahb/ic.rs`, `amba/chi_fabric.rs`) and the coherent systems (ACE / CHI) have no
checker of their own: they are judged by the protocol monitors of the families they connect, placed on both sides of the device under test. The
mutation work therefore has two layers.

1. **Monitor layer.** Every rule, report site, limit and guard of those monitors is mutated (`docs/ref/amba/`, `wishbone/`, `avalon/`,
   `tilelink/` `mutation-report.md`: 0 unexplained in each); the bridge, crossbar and coherent-system test binaries (`bridges`, `wb_intercon`,
   `tl_bridges`, `tl_net`, `tl_coherent`, `av_models`, `ace_system`, `ace_pins`, `chi_system`, `chi_pins`) are part of the census of those runs, so a
   monitor mutation is also checked through the bridge and system traffic (the network rules `N-1` .. `N-7` and the scoreboard lines are killed by
   `tl_net`, `ace_system`, `ace_pins`, `chi_system`, `chi_pins`).
2. **Carcilator negatives.** `tools/bridges/run_all.sh` (24 clean topologies, 20 fault runs), `tools/amba/run_coh.sh` (23 clean, 51 fault runs) and the
   family gates run reference RTL and the model under Carcilator; a fault run (a pin fault in the bridge, or a reference-RTL defect built with
   `--bug N`) counts as caught only when `BRIDGE E2E FAIL` / `AMBA E2E FAIL` is present, the PASS line is absent AND the defect's own rule ID or
   scoreboard line is in the log; a timeout is never a catch.

## Source mutation of the bridge and crossbar logic (`tools/mutate/logic.py`)

Rule-off does not apply to a bridge or a crossbar (they report nothing), so their code is mutated directly: every mutable token of the files below is changed one at a time
(`tools/mutate/logic.py`; the generic checker driver `mutate.py` is not suited: it mutates report sites).

| kind | mutation |
|---|---|
| `lit` | an integer literal +1 / -1 (address constants, burst limits, 4 KB / 1 KB boundaries, widths, queue depths) |
| `cmp` | `<` `<=` `>` `>=` `==` `!=` moved to the boundary twin |
| `logic` | `&&` <-> `||` |
| `arith` | `+` <-> `-`, `&` <-> `|`, `^` -> `|`, `<<` <-> `>>`, `*` -> `+` |
| `minmax` | `min` <-> `max` |
| `bool` | `true` <-> `false` |
| `invert` | the condition of an `if` (or a guard of a match arm) negated |
| `delete` | an assignment / compound assignment / `push` statement removed |

Files (the logic of address translation, burst splitting, ID / source remapping, arbitration and response merging): `amba/src/bridge.rs` (AHB -> APB, AXI-Lite -> APB, AXI -> AHB),
`amba/src/ahb/ic.rs` and `ahb/addr.rs` (AHB decode, multiplexor, arbiter, burst address helpers), `wishbone/src/bridge.rs` (WB <-> AXI, burst merging), `wishbone/src/intercon.rs` (shared bus / crossbar arbitration,
`LOCK_O`), `avalon/src/bridge.rs` (Avalon-MM <-> AXI, 4 KB splitting, line wrap), `tilelink/src/bridge.rs` (TL <-> AXI, atomics, denied / corrupt mapping), `tilelink/src/xbar.rs` (routing by address, source / sink prefix remap,
round-robin arbitration, decode errors).

**What judges a mutant.** `cargo test --release` of the package, restricted to the binaries that link the mutated module (`PKG`, `FILE_FAST` in `logic.py`), under `prlimit --as=8589934592` and a timeout: a mutant that fails a test, panics,
aborts, runs out of its 8 GB address space or does not end within the timeout is KILLED (a non-terminating mutant is a kill, never left running). The tests are the end-to-end suites with their monitor-pin digests (`amba::trace`: a per-thread FNV-1a digest of the pins every
monitor `sample` sees, pinned by the deterministic tests; a characterisation, not an independent oracle) and, added by this work, **directed tests with independent oracles** that drive the signals and sequences the end-to-end suites never reach and compare every pin with a restatement
of the specification:

* `amba/tests/bridge_logic.rs`, `bridge_logic_lite.rs`, `bridge_logic_axiahb.rs`, `ahb_ic_logic.rs`: AHB -> APB over every lane / size / `HWSTRB` pattern / protection and user combination, PSLVERR and decode errors, `PWAKEUP`, the address-width mask; AXI4-Lite -> APB (channel order, held halves, DECERR window, response holding,
  reset in every state); AXI4 -> AHB (the AHB beats of every burst kind against Tables of C 3.6, 1 KB cuts, per-beat SLVERR, back-pressure, `idle()` against the outstanding count, reset in every state); the AHB multiplexor / arbiter (data-phase multiplexing, handover rules restated, HMASTER, counters, reset).
* `wishbone/tests/wb_logic_w2a.rs`, `wb_logic_a2w.rs`, `wb_logic_x.rs`: the burst merge (4 KB / 256-beat cuts, FIXED chunks of 16, WRAP windows), posted acknowledges, a cycle that ends inside a burst, read prefetch and drain, the non-merging modes, error mapping, reset in every state; AXI -> Wishbone beats (CTI / BTE / SEL), 300-beat W buffer; the arbiter unit tests.
* `avalon/tests/av_logic.rs` (bridges), `av_logic_mm.rs`, `av_logic_mm2.rs`, `av_logic_chk.rs` (Host, Agent, monitor statistics, harness); `tilelink/tests/tl_logic_a.rs` (TL <-> AXI: Get / Put / Intent, every atomic operator as AXI5 `AWATOP` and as read-modify-write, errors, the greedy aligned split, one-byte buses, scripted master),
  `tl_logic_b.rs` (the crossbar beat by beat: prefixes, routing, decode errors, FIFO depth, every injected defect).

**Real defects found by these tests and fixed** (each one was a mutant that survived, or a reset test that failed on the original; the cited behaviour is the one the model's own documentation and the monitors expect):

1. `AxiAhb`, `AxiToWb`, `AxiToAvm`, `AxiToTl`: a reset of the bridge alone left the *engine's scripted queue* (AHB `Manager`, Wishbone `Master`, Avalon `Host`, TileLink `ScriptMaster`) untouched, so the AHB / Wishbone / Avalon bursts of the discarded transaction were still issued after the reset and their results then
   hit `expect("a ... without a transaction")`. Fixed with `discard_queued()` on the engines. (Reset tests: `axi_ahb_reset_in_every_state_drops_everything`, `w2a`/`a2w`/`axi_reset_*`.)
2. `ScriptMaster` (TileLink): a reset left `rx_n` / the partial response (`rx`): the master never became idle again and the next result was prefixed with stale beats; a stray `D` beat produced a result with no transaction. Fixed: reset clears them, a beat nobody waits for is dropped.
3. `TlToAxi`: a reset after an error response was set (`resp`) denied the next, good, operation. Fixed: reset clears `resp`.

**Source simplifications the survivors proved possible** (each mutant on them was unobservable by construction; the statement was removed instead of being "explained"): write-only fields (`cur_addr`, `cur_resp`, `cur_data`, `seq`, `aw_done`, `w_sent` of `WbToAxi`, `rdata`, `got`, `next_tag`, `last_lock_accepted`), redundant registered-drive assignments in the AHB -> APB bridge
(`PENABLE` / `HREADYOUT` / `HRESP` are structurally invariant there), the default arms `unwrap_or` / `.max(1)` that no input reaches (now `expect` / removed), the `rq` queue of `AvmToAxi` (one beat in and out per edge), `atom_reading`, the duplicated guard of `respond` for atomics, redundant caps and `n > 1` tests.

**Result on the final tree** (`docs/ref/bridges/logic-mutation-results.tsv`, one row per mutant, bridge and crossbar scope): 2477 mutants, 28 do not compile (CFAIL, not counted), **2395 killed**, **54 survive**, every one of them on one of 37 lines explained in `tools/mutate/logic-explained.tsv` by a proof of equivalence
(`tools/mutate/explain_gen.py` holds the proof text; `tools/mutate/logic_check.py`: 0 unexplained, 0 stale). The two earlier GAP categories are gone: every former GAP-SCENARIO and GAP-DEFENSIVE survivor was killed by a test or removed with the dead code; the former RESET / INIT / IDLE / STAT lines were each either tested (reset,
`idle()` and the counters now have oracles) or are proofs in the table below. Rows come from per-file runs on the final source of each file (survivors re-run after the last tests were added: `merge.py`).

| file | mutants | killed | survive (equivalent) |
|---|---|---|---|
| `amba/src/bridge.rs` | 466 | 452 | 12 |
| `amba/src/ahb/ic.rs` | 59 | 57 | 1 |
| `amba/src/ahb/addr.rs` | 207 | 206 | 1 |
| `wishbone/src/bridge.rs` | 516 | 490 | 17 |
| `wishbone/src/intercon.rs` | 123 | 117 | 4 |
| `avalon/src/bridge.rs` | 359 | 347 | 11 |
| `tilelink/src/bridge.rs` | 490 | 471 | 8 |
| `tilelink/src/xbar.rs` | 257 | 255 | 0 |

The surviving mutants are of five kinds, each with a proof in `explain_gen.py`: (a) constructor values of fields that are assigned before first use on every path (`cur_write`, `resp_beat`, `w_sent`, `resp`, `final_ack`, ...); (b) a literal on a value that is ignored on that path (DECERR data, the `tag` echoed and never read,
the `dat` of a read beat the Master does not drive, `[0u8; 8]` fillers removed by a mask); (c) a value domain argument (`k` is 1 or 4 / 8 / 16, an AHB bus is a power of two bytes, EXOKAY (1) is below SLVERR, `burst_bits == 1` has `max_burst() == 1`); (d) a mask whose changed bit is cleared by the next operation (`- 1` -> `- 2` before `& !3`);
(e) a redundant conjunct or reset whose effect is unobservable (`expect.is_empty() && ahb.done()`, a stale `ractive`, `beats[k]` of an unowned slot, the default Subordinate's seed).

## Source mutation of the models and the monitors

The same tool (`tools/mutate/logic.py`, every mutable token of a file changed one at a time) was run on the models that the first run left out and on the monitors (the rule-raising code and the state it keeps). Results, one row per mutant, merged from per-file runs on the final source of each file
(`merge.py`: a later run of the survivors replaces the earlier row):

| scope | files | mutants | killed | do not compile | survive (each proven equivalent) |
|---|---|---|---|---|---|
| models (`logic-mutation-results-models.tsv`) | `avalon/src/mm/{host,agent,check,mod,harness}.rs`, `amba/src/chi_fabric.rs` | 1363 | 1272 | 42 | 49 |
| monitors (`logic-mutation-results-monitors.tsv`) | `amba/src/check.rs` (AXI), `amba/src/ahb/check.rs`, `amba/src/apb.rs` (the `Checker`, lines 205-380), `amba/src/stream.rs` (the `StreamChecker`, lines 181-296), `tilelink/src/check.rs`, `wishbone/src/check.rs` | 1685 | 1620 | 22 | 43 |

Together with the bridge and crossbar scope above: **5525 mutants, 5287 killed, 92 do not compile, 146 survive; `tools/mutate/logic_check.py` on the three result files: 0 unexplained, 0 stale** (105 proofs in `tools/mutate/logic-explained.tsv`, generated by `tools/mutate/explain_gen.py`; since this run a row names the exact mutations it
proves, not a whole line: a survivor of another kind on the same line would be reported). The 214 survivors the previous run left open (`logic-open-models.tsv`) are all closed, the file is empty; the monitor scope was run in two passes (a first pass over the monitor's own rule and model binaries, then the survivors against the new tests).

The Avalon-MM monitor `avalon/src/mm/check.rs` is in the models scope (it was mutated with the Host and the Agent). The ACE / CHI monitors (`amba/{ace,chi}.rs`) and the coherent models are the scope of the coherent-system mutation run, not of this one.

**Directed tests added** (each with an independent oracle, restated from the cited specification, from `docs/ref/*/rules.md` or from the RTL twin): `avalon/tests/av_logic_mm3.rs` (monitor: catalogue, fresh state, every reset effect, each condition of X / byteenable / hold / drop / allowance / burst rules, exact latency boundaries, statistics, watchdog; Agent reset and burst handling),
`av_logic_mm4.rs` (Host: scoreboard lane by lane, results, read-modify-write, pending limits, allowance statistics, pauses, reset, the generator against a restatement of its draw order), `wishbone/tests/wb_logic_chk.rs`, `tilelink/tests/tl_logic_chk.rs` (legality tables value by value, masks, bursts, response lookup, permissions, accounting), `amba/tests/axi_logic_chk.rs`,
`ahb_logic_chk.rs` (every pair of transfer types in the wait-state rules, exclusive reservations field by field, bursts, locked sequences), `apb_logic_chk.rs` (every pair of consecutive samples), `stream_logic_chk.rs`, `chi_rni_logic.rs` (the CHI request node against a scripted Home: flit layout, operation mix by a restatement of its draws, retry credits with exact link turnaround, completion, link shutdown, faults).

**Real defects found and fixed by these tests:**

1. `Host` (Avalon-MM): a read-modify-write on an interface with fixed-latency reads took the data of an *earlier read still in flight* as the value to modify (the check only looked at the RMW state, not at which read had returned; AV 3.2 lock: the write modifies what the locked read returned). Fixed: the data of the locked read is the one that empties the fixed-latency queue.
2. Citations that differed from the rule catalogues: Avalon `BB-2` (`AV 3.5.5` with a stray parenthesis), TileLink `B-4` (`TL 4.6, 8.3.3` without `8.4`), AHB `WT-3` (a shortened text); the model strings now equal the documents (the tests compare them).

**Source simplifications the survivors proved possible:** write-only fields (`Host.idle`, `ChiRni.cyc`, `ROp.txn`, `Checker.in_reset` / `seen_reset` of the AHB monitor), the default arm of `unwrap_or_else` of the RMW data, a redundant `beginbursttransfer = false`.

**Surviving mutants (each has its proof in `explain_gen.py`):** constructor values assigned before use (`cycle`, `run`, `wb_first`, `burst_hold`, `first_cycle`, `seq`, `next_resp_seq`, `quiet`, `saw_okay`), statements under `#[cfg(feature = "mutation")]` that are not in the judged build, redundant resets (`prev`, `stall`, `quiet`, `lock`), comparisons whose two forms select the same value
(`done < n` of a stored burst, `>=` against `>` where the other conjunct is already false, a one-bit `burstcount` whose only legal values are 0 and 1), statistics sequence numbers where only the order is used, array initial values that are fully overwritten, and a handful with a domain argument of the interface (`burst_bits == 1`).

Two honest limits. (1) The proofs of the Avalon `burst_bits == 1` mutants rest on the legal range of the one-bit `burstcount`: a test can drive 2 into the pin, and the models then treat it as the original does; that is a statement about illegal input, not covered. (2) A few equivalences (`byteenable != 0` -> `!= 1`, `atomic_out` subtraction, `0u32 - 1` forms) hold under the release build's wrapping arithmetic that judges the mutants; in a debug build the mutant would panic where the original does not.

Carcilator (`tools/bridges/run_all.sh`, `tools/{amba,wishbone,avalon,tilelink}/run_all.sh`, `tools/amba/run_coh.sh`) is not a mutant judge: each Rust bridge model is the DUT of a Carcilator run, but a source mutant needs a Carcilator rebuild per mutant. They are the independent gate of the unmutated final tree; their results are
in the section at the end of this file.
in the section at the end of this file.

## Bridge fault runs (`tools/bridges/run_all.sh`)

Each run is the clean twin of a topology plus one injected defect and must end in `BRIDGE E2E FAIL` with the signature in the table in the log.

| fault run | signature required in the log |
|---|---|
| `bug_axi2wb_sel` | `AMBA-MGR.*SCOREBOARD read id` |
| `bug_axi2wb_eob` | `WB-MON.*VIOLATION WB CTI-[34]` |
| `bug_axi2wb_rlast` | `AMBA-MON.*VIOLATION AXI R-2` |
| `bug_wb2axi_strobe` | `WB-MST.*SCOREBOARD.*read adr` |
| `bug_wb2axi_awlen` | `AMBA-MON.*VIOLATION AXI W-1` |
| `bug_wb2axi_wrap` | `WB-MST.*SCOREBOARD.*read adr` |
| `bug_axi2av_be` | `AMBA-MGR.*SCOREBOARD read id` |
| `bug_axi2av_rlast` | `AMBA-MON.*VIOLATION AXI R-2` |
| `bug_axi2av_rtl_nowrap` | `AMBA-MGR.*SCOREBOARD read id` |
| `bug_av2axi_strobe` | `AV-HOST.*SCOREBOARD` |
| `bug_av2axi_awlen` | `AMBA-MON.*VIOLATION AXI W-1` |
| `bug_axi2tl_rlast` | `AMBA-MON.*VIOLATION AXI R-2` |
| `bug_axi2tl_mask` | `TL-MON.*VIOLATION TL A-6` or `AMBA-MGR.*SCOREBOARD read id` |
| `bug_tl2axi_strobe` | `TL-MST.*SCOREBOARD` |
| `bug_tl2axi_awlen` | `AMBA-MON.*VIOLATION AXI W-1` |
| `bug_wb_rtl_sel` | `AMBA-MGR.*SCOREBOARD read id` |
| `bug_axi_rtl_strobe` | `WB-MST.*SCOREBOARD.*read adr` |
| `bug_axi_rtl_rlast` | `AMBA-MON.*VIOLATION AXI R-2` |
| `bug_avm_rtl_rd` | `AV-MON.*VIOLATION AVM RD-1` |
| `bug_tl_rtl_source` | `TL-MON.*VIOLATION TL D-3` |

Gate run for this report: all 24 clean topologies and all 20 fault runs matched their expectation (log: 44 `ok` lines, no `FAIL`).

## Gates on the final tree (2026-12-03, after the model and monitor mutation work)

| gate | result |
|---|---|
| `cargo test --workspace --release` | 547 test binaries, all pass (the new test binaries included) |
| `cargo clippy --workspace --release --all-targets -- -D warnings` | clean |
| `tools/bridges/run_all.sh` | 44 / 44 `ok` (24 clean topologies, 20 fault runs, each fault caught by its own rule ID) |
| `tools/amba/run_all.sh` | 12 / 12 `ok` |
| `tools/amba/run_coh.sh` | 74 / 74 `ok` (23 clean ACE / CHI systems, 51 fault runs, each caught by its own rule ID or scoreboard line) |
| `tools/wishbone/run_all.sh` | 35 / 35 `ok` |
| `tools/avalon/run_all.sh` | 54 / 54 `ok` |
| `tools/tilelink/run_all.sh` | 57 / 57 `ok` |
| `tools/{amba,wishbone,avalon,tilelink}/test.sh` | cargo test + clippy `-D warnings` of each crate and its `-carc` crate: all four exit 0 |
| `tools/mutate/logic_check.py` on the three result files / `logic-explained.tsv` | 5287 killed, 146 survive (all proven equivalent), 92 CFAIL; 0 unexplained, 0 stale |

The Carcilator scripts were run in shares (the configurations of one script split over several processes with their own output directories, each fault run with its clean twin), because one process per script would not finish on the shared machine; a share that exited 0 counts every configuration of its share.
