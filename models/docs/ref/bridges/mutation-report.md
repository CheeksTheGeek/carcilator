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

The Avalon-MM monitor `avalon/src/mm/check.rs` is in the models scope (it was mutated with the Host and the Agent). The ACE / CHI monitors (`amba/{ace,chi}.rs`) and the coherent models are the scope of the coherent-model section below.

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

## Source mutation of the coherent models (TileLink TL-C, AMBA ACE, AMBA CHI)

Same tool (`tools/mutate/logic.py`), 13 files: `tilelink/src/{cache,hub,topo,sys,net}.rs`, `amba/src/{ace,ace_sys,ace_pin,chi,chi_sys,chi_nodes,chi_link,chi_pin}.rs`. Every mutable token is mutated once: **11045 mutants, 10330 killed, 314 do not compile (CFAIL), 401 survive; every survivor
has a written proof (274 EQUIV, 24 DEAD rows in `tools/mutate/logic-explained-coherent.tsv`, generated from `tools/mutate/explain_gen.py` and the per-file fragments `tools/mutate/explain_frag_{A1,A2,B,C,D,E,F}.py`); `tools/mutate/logic_check.py`: 0 unexplained, 0 stale.**
The consolidated result file is `docs/ref/bridges/logic-mutation-results-coherent.tsv` (one row per mutant id; the id set equals `logic.py --list` of the 13 files: 0 missing, 0 extra).

| file | mutants | killed | do not compile | survive (each proven) |
|---|---|---|---|---|
| `amba/src/ace.rs` | 1125 | 1073 | 33 | 19 |
| `amba/src/ace_pin.rs` | 1870 | 1750 | 32 | 88 |
| `amba/src/ace_sys.rs` | 675 | 596 | 31 | 48 |
| `amba/src/chi.rs` | 1836 | 1707 | 78 | 51 |
| `amba/src/chi_link.rs` | 190 | 182 | 7 | 1 |
| `amba/src/chi_nodes.rs` | 2288 | 2119 | 65 | 104 |
| `amba/src/chi_pin.rs` | 382 | 367 | 11 | 4 |
| `amba/src/chi_sys.rs` | 1278 | 1181 | 44 | 53 |
| `tilelink/src/cache.rs` | 504 | 482 | 8 | 14 |
| `tilelink/src/hub.rs` | 351 | 345 | 2 | 4 |
| `tilelink/src/net.rs` | 89 | 86 | 1 | 2 |
| `tilelink/src/sys.rs` | 173 | 168 | 0 | 5 |
| `tilelink/src/topo.rs` | 284 | 274 | 2 | 8 |

**How the run went.** Pass 1 (`--pass1`: only the pinned logic binary of the family, `COH_FAILFAST=1`) over all files; the stale survivors were re-run against the newer tests (`docs/ref/bridges/wip/pass1/`: 893 survivors left of 10764), then pass 2 (the full `FILE_FAST` binaries) over
all survivors: the first rows of pass 2 showed that it kills almost nothing the pass-1 binaries did not (`ace.rs`/`chi.rs`: 62 of 63 survivors survive; `chi_link`/`chi_pin`/`ace_sys`: the first 22 rows, 22 of 22), so the survivors were triaged per file group, each group's final `logic.py --only` run (FILE_FAST plus every
`*_cohx_*` test binary) is in `docs/ref/bridges/wip/{A1,A2,B,C,D,E}-result.tsv`. Honest limits of that evidence: the machine was at load 75-90 for most of the work, so some groups judged their new kills with a reduced judging set (the new `*_cohx_*` binary, or it plus `chi_ext_logic`, via a private copy of `logic.py`); a kill by a subset of the binaries is a kill
under the full set, and the survivors were all re-run under the full official set. The consolidated file of the first campaign recorded 14 mutants as killed by the resource limit (13 timeouts of 600 s and one memory cap; the "25" counted the same mutants again in the group files); the re-run of all of them is below.

**Re-run after the model fixes (2026-12-06, lane `cohfix`).** The four model bugs below and the two the seed sweeps found shifted the lines of `ace.rs`, `ace_pin.rs`, `chi.rs`, `chi_nodes.rs` and `chi_sys.rs`, so each of the five files was mutated again as a whole (8397 mutants; the other eight files were not touched and keep their
rows). Pass 1 (pinned logic binaries, `COH_FAILFAST=1`): `ace.rs` + `ace_pin.rs` 2995 mutants, 2685 killed, 65 CFAIL, 245 survive; `chi.rs` + `chi_nodes.rs` + `chi_sys.rs` 5402 mutants, 4491 killed, 187 CFAIL, 724 survive. Pass 2 (`FILE_FAST` plus every `*_cohx_*` binary, 900 s per mutant): ACE 245 survivors, 135 killed, 110 survive;
CHI 724 survivors, `chi.rs` 53 / `chi_nodes.rs` 124 / `chi_sys.rs` 53 survive. 25 of the survivors were new code or a code that the pinned digests no longer reached (the fixes moved the seeded runs, so the old digest kills were gone); each was killed by a new test (re-judged with `--only`: 3 in `ace_pin.rs`, 2 in `chi.rs`, 20 in `chi_nodes.rs`) or got a proof in
`tools/mutate/explain_frag_F.py` (overlapping field ranges that OR the same bit twice, `min(64)` / `/ 15` forms that agree for the CHI data widths 16, 32 and 64 bytes, shifts masked in the release profile, the unreachable `0x27` case of an atomics arm). The explanation keys of the other files that carry a line number were re-keyed by `difflib` over the old and the new source (the `line=` / 6th
positional argument / `for ln in (...)` forms of the fragments). Result files: `docs/ref/bridges/wip/cohfix/` (pass 1, pass 2, the re-judgements, the timeout re-runs) and the consolidated `logic-mutation-results-coherent.tsv`: `logic_check.py`: 0 unexplained, 0 stale; the id set equals `logic.py --list` of the 13 files (11045, 0 missing, 0 extra).

**The 14 resource-limit kills, re-run with 2400 s (the mutants of the unchanged files on the unchanged files, the others on the final tree).** 7 are real kills by a test: `hub.rs:555` x 2 (`a_release_crossing_a_forwarded_access_falls_back_to_the_memory`), `cache.rs:457` (`a_whole_line_store_granted_only_branch_does_not_store`), `chi_sys.rs:726` x 2 (`ext_check_read_compares_with_the_snapshot_of_the_homes_transaction`: `now += 1` is
killed by the first binary of the full set; the pass-1 binary had hung on it), `chi.rs` `lit:0x05->4` (the memory cap of the first run is a normal kill now), and `ace_pin.rs:2409` (`while self.cycle < max && !all_done()` -> `||`), a real kill by `bench_run_steps_exactly_max_then_two_hundred` (`ace_cohx_c.rs`, run by hand: the mutant makes `AceBench::run` execute its whole cycle budget, up to 1.8 M cycles instead of ~20 k, so the binaries before it in
the judging set need more than 2400 s). 7 are hangs, documented here and recorded as `resource limit: hang`: `ace_sys.rs:262` x 2 (`self.now += 1` weakened or deleted: both loops of `run` are bounded by `now`, which never advances); `ace.rs:1443` (the `while` of `maybe_pop_snoop` inverted: with an empty snoop queue it pops nothing for ever) and `ace.rs:1444` (the `pop_front` deleted: the `while` condition never changes);
`ace_pin.rs:2236` (the `pop_front` of the report drain deleted: same); `topo.rs:93` x 2 (`+` -> `-` in the window of a master: `k * SLAVE_SPAN - i * MASTER_SPAN` wraps in the release build, the window is about 2^64 bytes wide and `XbarSystem::run` scans it byte by byte at `topo.rs:182`; the stack of the mutant's `tl_xbar_logic` binary, sampled with gdb after 45 s, is in `Memory::read_byte` called from that loop, for both operators).

**New test binaries (every one passes on the unmutated tree, clippy `-D warnings` clean):** `amba/tests/chi_cohx_a1.rs` (35 tests: `CWorld` units, atomic operators against an independent reference (E.b 4.2.5), the RN-F alone against a scripted link end, the Home against scripted nodes), `chi_cohx_a2.rs` (34: scripted Home / Subordinate: forwarding, DVM Sync type, atomics operand placement E.b 2.10.5,
byte enables, routing, run controller), `chi_cohx_b.rs` (35: credits, pin link, tracker table, fault timing, scoreboard replay), `chi_cohx_d.rs` (8) and `ace_cohx_d.rs` (8) (monitor limits and `ace_sys` scoreboard and fault arming), `ace_cohx_c.rs` (27: handshake blocking, DVM, exclusive access, fault arming), `tilelink/tests/tl_cohx_e.rs` (2),
`tl_flush_dirty.rs` (4). Oracles cite the rule ID / clause of `docs/ref/{ace,chi,tilelink}/rules.md` or say "defined here"; a pinned digest is never the argument of a kill.

**The "UNREACHABLE" labels are gone.** Two survivors (`dirty.len() > 1` -> `> 2` in `tilelink/src/sys.rs` and `topo.rs` `flush_check`) were labelled UNREACHABLE. They were wrong: under the injected fault `HubFault::MissingProbe` two caches do hold a dirty copy of one block (2586 two-dirty samples over 150 seeds x 4 flat topologies,
369 with the first copy equal to the golden line; hierarchical: 1455 / 196), and `flush_check` called at that moment must report the block: `tl_flush_dirty.rs` asserts it, which kills both mutants. The fault-free counterpart is also tested (`tl_flush_dirty.rs`: at most one dirty copy per block in every cycle, a copy dirty only under Trunk). The remaining survivors
are EQUIV / DEAD only, each with the guarding condition cited; five proofs hold only in the release profile (`debug_assert` off, shifts masked, no overflow checks) and say so.

**Model bugs found and fixed (2026-12-06, lane `cohfix`; each was pinned as "current behaviour" by a test of the first campaign, replaced by a cited correct-behaviour test, negative and at-limit tests and an injected fault that fires exactly its own detector):**
1. `WriteNoSnpPtl` zero fill (`chi_nodes.rs`, `chi_sys.rs` `hn_write_done`). E.b 2.10.3: a deasserted byte enable "must not be updated in memory" and a WriteNoSnpPtl to Normal memory may enable any combination of bytes, "including asserting all and asserting none". The Home now reads the line first (`needs_sn_read` lists WriteNoSnpPtl) and merges byte by byte; the merge itself was word-granular
   (a word with one enabled byte replaced eight bytes), also for `WriteUniquePtl`, and is byte-exact now (`wbe` per word). The Home checks the merged line against the golden line (a scoreboard line `partial write 0x1c of line N leaves ...`). Tests: `chi_cohx_b::write_no_snp_ptl_changes_only_the_bytes_it_enables`, `chi_cohx_a2::a_partial_non_snooped_write_changes_only_the_enabled_bytes` (byte, word, upper beat, BE = 0, BE = all,
   another line). Faults: `ChiFault::PtlZeroFill` and `fault::PTL_ZERO_FILL` (27) reproduce the old merge; both are seen by the data scoreboard (the Home's check and the read of the line) and by no protocol rule (`the_old_ptl_zero_fill_*`).
2. False DVM-5 on ACE with one manager. H D13.2.2 step 7 / E C12.3.2 step 7: the interconnect sends the DVM Complete to the initiator "when it has received a DVM Complete from each participating component"; with no participating component that is at once, so the interconnect was right and the checker wrong (it recorded a Sync only at an AC handshake at a recipient). Fixed in `ace.rs` (a Sync without recipients
   is recorded from its request). Tests: `ace_cohx_c::a_dvm_message_without_a_recipient_is_answered_and_its_sync_completed` (97 violations at seed 0 before, none now, every Sync completed on the AC wires), `ace_rules::{a_sync_with_no_recipient_is_completed_to_its_initiator_at_once, a_dvm_complete_on_ac_without_the_sync_it_completes_is_dvm_5}`; fault `DvmEarlyComplete` with a lone ACE manager sends a second Complete (exactly one DVM-5,
   `a_second_complete_to_a_lone_manager_fires_dvm_5_and_only_dvm_5`). The end-to-end seed sweep then found two more bugs of the same family, both present before this lane: with Syncs of two initiators in flight the checker matched a Manager's DVM Complete to the Sync that was created first, not to the first Sync that reached that Manager (a false "before the Sync's AC handshake", Rust bench seed 21), and the
   interconnect model did the same and completed a Sync before one of its recipients had (seed 126). A DVM Complete names no Sync (E C12.2: a component counts the Completes it owes), so both attribute a Manager's Completes to its Syncs in the order they reached it (`ace.rs` `sync_q`, `ace_pin.rs` `sync_fifo` / `sync_done`: a recipient may also complete before the initiator got its R). Tests:
   `ace_rules::overlapping_syncs_are_completed_in_the_order_they_reached_each_manager`, `ace_cohx_c::syncs_of_two_initiators_in_flight_are_clean_over_many_seeds` (124 runs of 3 or 4 caching managers with exclusives and DVM, and 60 runs at 90 percent DVM), fault `PinFault::DvmSyncAttribution` (the old attribution: DVM-5 alone, seeds 43, 79, 89 of the range).
3. CHI monitor and the channel width (`chi.rs`). E.b Table 2-15: the legal DataIDs are 0..=3 (128 bit), 0 and 2 (256 bit), 0 (512 bit), the packet of DataID d holds bytes 16 d ..; the multi-packet DataID check, the byte-enable window (2.10.3) and the DataID / byte enables of an atomic's data (ATM-2, ATM-3, 2.10.5) now follow `data_bytes`. The monitor also checks what Table 8-7 / 8-8 make
   inapplicable in a DVMOp (DVM-1: Range, Num[4], Num[3:0] of a non-TLBI, the unused Data[55:51]; Scale / TTL / TG share Data[9:4] with address bits and are not checked). Tests at 16, 32 and 64 bytes: `chi_cohx_d::{a_line_read_is_complete_*, a_dataid_the_channel_width_does_not_have_*, a_half_line_transfer_*, the_byte_enable_window_follows_*, atomic_data_sits_at_its_packet_and_lane_*, atomic_data_in_a_reserved_dataid_*, range_and_num_are_zero_*,
   the_unused_payload_bits_*}` (a reserved DataID fires DataBeats alone; the window and lane of every packet; the line complete only after every packet, in any order).
4. SnpDVMOp packing and the tracker leak (`chi_nodes.rs`, `chi_sys.rs`, `chi.rs`). Packing: `chi::snp_dvm_parts` is E.b Table 8-8 / 8-9 (Snp.Addr[x] per row, Snp.Addr[0] the part number, Range in FwdNID of part 1, Num[4:0] in FwdNID of part 2, VMID[15:8] in VMIDExt = FwdTxnID[7:0] of part 1, truncated to the address bits of the link) and the monitor compares each part with it; a Physical Instruction Cache Invalidate (type 0b010)
   carries PA[46] / PA[47] where the others carry VA[49] / VA[51] (Snp.Addr[41] / [42] of part 2, Table 8-26). The independent reference is `tests/dvm_ref/mod.rs`, written field by field, and its golden vectors come from a second transcription in Python; `snp_dvm_parts_equal_the_golden_vectors_of_table_8_8`, `every_bit_of_a_dvmop_reaches_its_snoop_bits_and_only_those` (every Req.Addr / Data bit, 8 types, 48 and 52 bits),
   `the_monitor_accepts_the_table_8_8_parts_in_either_order_and_rejects_any_other_payload` (every bit of both parts, FwdNID and VMIDExt). Fault `fault::DVM_OLD_PACK` (28) sends the old packing once (exact values in `the_old_dvm_packing_fault_sends_exactly_the_pre_fix_parts_once`): DVM-2 alone, also in the end-to-end run `bug_chi_dvm_oldpack`. Leak: opcode 0x3A (PrefetchTgt) has no response and no Retry and
   one that reaches a Home is discarded (E.b 2.3.6, 2.11, 9.4.5); 0x27 (CleanSharedPersist) is a Dataless request answered with Comp like CleanShared (2.3.5, Table 13-12), in both Homes. Neither allocates a tracker that stays. Tests: `a_prefetch_target_that_reaches_the_home_*` (nine in a row, then a read: TRACKERS is 8), `clean_shared_persist_is_answered_with_comp_after_snooping_the_holder` and the `chi_sys` twins. The run controller reads the Home's tracker census when the link
   went quiet and reports `tracker leak: N Home tracker(s) still held ...` (a scoreboard line, not a stall); `fault::PREFETCH_LEAK` (29) is the old bug (`the_old_prefetch_leak_*`, `the_run_controller_reports_a_tracker_that_is_still_held_*`).
5. The 20-seed sweep of the end-to-end configurations (`tools/amba/sweep_coh.sh`) showed that `+AMBA_SEED=n` gave every instance the same seed: three caching managers then issued the same operations at the same time (false DVM-4 / DVM-5 on `ace_dvm`, 15 of 20 seeds). The glue (`amba-carc` `ace.rs`, `chi.rs`) now adds 977 n to each instance's own `SEED` parameter.

Digests: the pinned digests of `chi_chk_logic`, `chi_coh_logic`, `chi_quick_logic`, `ace_chk_logic`, `ace_coh_logic`, `ace_quick_logic`, `ace_replay_logic` were re-pinned (`COH_PINS_PRINT`) after each model change; the runs that changed are the ones with DVM operations (the pin-level systems without DVM kept their digests), and the checker sweeps whose streams contain DVM parts, atomics or Syncs. A digest is never the argument of a kill of a new survivor.

**Source simplifications the survivors prove possible** (not made, to keep the ids stable): write-only fields `CWorld.seq`, `RTx.txn`, `HTx.targets`, `Job::locked`, `Job::cr_dt`, `DvmOp::data`, `GInner.state` data component; redundant statements listed per group in the agents' dead-code lists (`docs/ref/bridges/wip/STATE.md`).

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

## Gates after the 2026-12-06 model fixes (lane `cohfix`, final tree)

| gate | result |
|---|---|
| `cargo test --release -p amba` | 44 test binaries, 538 tests, all pass (29 tests added, 5 pin tests of "current behaviour" replaced; `chi_cohx_a2` 40, `chi_cohx_b` 38, `chi_cohx_d` 19, `ace_cohx_c` 32, `ace_rules` 21, `chi_rules` 31) |
| `cargo clippy --release -p amba --all-targets -- -D warnings`, `amba-carc` and `tilelink-carc` clippy | clean |
| `tools/tilelink/test.sh` | 190 tests in 19 binaries pass, clippy clean (the TileLink crate is unchanged) |
| `tools/amba/run_coh.sh` (3 shares, own twins) | 75 / 75 `ok` (23 clean systems, 52 fault runs; `bug_chi_dvm_oldpack` is new) |
| `tools/amba/sweep_coh.sh 20` (`+AMBA_SEED` 1..20, per-instance seeds) | ACE 7 clean configurations 140 / 140, CHI 9 configurations with the RTL RN-I 180 / 180, CHI 7 configurations with RTL RN-Fs 140 / 140: 460 / 460 |
| `tools/amba/run_all.sh` | 12 / 12 `ok` |
| `tools/bridges/run_all.sh` | 44 / 44 `ok` |
| `tools/tilelink/run_all.sh` | 57 / 57 `ok` |
| `tools/mutate/logic_check.py` on `logic-mutation-results-coherent.tsv` / `logic-explained-coherent.tsv` | 10330 killed, 401 survive (274 EQUIV + 24 DEAD rows), 314 CFAIL; 0 unexplained, 0 stale |

The logs of the end-to-end gates are in `docs/ref/bridges/wip/cohfix/gates/`. `tools/wishbone`, `tools/avalon` and the other crates were not touched.
