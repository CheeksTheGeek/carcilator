# v8-compat: Verilator-compatible comb NBA, a safer silent skip, small-run overhead

Lane v8-compat, 2026-11-07, branch `lane/v8-compat` from `lane/v8-vx` (627851a). Machine pve; the A/B numbers of
section 2 and 3 were taken on CPUs 6-11 after the integration verification finished (six designs in parallel,
one pinned CPU each, variants interleaved per round, min of 5, `perf stat -e cycles:u,instructions:u`). Instructions are
deterministic (identical code gives the same count to the digit); cycles move by 1-2 % with the neighbours.

## 1. `--comb-nba-blocking` (opt-in Verilator compatibility)

`--comb-nba-blocking` / `CARC_COMB_NBA_BLOCKING=1`: every `<=` without intra-assignment delay in an `always_comb`,
`always_latch` or `always @*` becomes a blocking assignment on the elaborated design (`crates/carcilator/src/comb_nba.rs`,
called at the end of `interp_run::elaborate`), so the interpreter, the hybrid and the native generator see the same
design. One `%Warning-COMBDLY` per affected process names the kind, the module and the number of writes. Default: LRM.
Harness: `COMB_NBA_BLOCKING=blackparrot|all|none` (default none). Documented in docs/divergences.md.

| check | result |
|---|---|
| `crates/carcilator/tests/comb_nba_blocking.rs` (BlackParrot's posedge flop -> `~clk` NBA latch -> flop, `/mnt/ssd/carc-lanes/v8-bpdiv/red/t1.sv`) | red: option unknown / output `seen,cnt` one cycle late; green: with the flag native == interpreter == the reference Verilator's output (stored in `tests/sv/comb_nba_blocking.vl.out`); without the flag native == interpreter and differs from Verilator (LRM) |
| `always_comb { b <= a; c <= b + 1; } always @* d <= c + 1;` by hand | native == interpreter in both modes, two warnings with the flag, none without |
| BlackParrot 1x1 cmark (RTLMeter harness, `COMB_NBA_BLOCKING=blackparrot`) | "stdout identical from Verilator" (was "differs": `Total ticks` 2604809 vs 2604802) |
| BlackParrot 1x1 dhry | stdout identical from Verilator (was differs) |
| BlackParrot 2x2 dhry | stdout identical from Verilator (was differs) |

## 2. `CARC_SILENT_SKIP` and the counter rule

New rule (`counted_vars` in stat.rs): a reporting unit that reads a variable some clocked unit counts with
(`v <= v + k`, `v - k`, `k` built from constants) is dirty at every edge of its clock and gains nothing from being
skipped, so it stays an "always" unit (census line `reports and reads a free-running counter`).
`CARC_NO_COUNTER_RULE=1` refuses the rule. Test `static_path::reporting_unit_reading_a_counter_stays_always`
(`sv/silentcounter.sv`: red without the rule, two skippable reporters; green with it, one; native == interpreter in
both modes).

Same-binary A/B (one carcilator binary, generation-time switches): `off` = default (no silent skip), `sil` =
`CARC_SILENT_SKIP=1 CARC_NO_COUNTER_RULE=1` (the v8-vx state), `silr` = `CARC_SILENT_SKIP=1` (with the rule).
Stdout identical across the three variants for every design. Cells: cycles G / instructions G.

| design (workload) | off | sil (v8-vx) | silr (with rule) | silr vs off (cycles / instr) |
|---|---|---|---|---|
| BlackParrot 1x1 dhry (15000) | 147.854 / 355.802 | 134.566 / 343.914 | 137.054 / 344.761 | **-7.3 % / -3.10 %** |
| E902 cmark (1) | 4.161 / 12.1871 | 4.204 / 12.2948 (+0.88 %) | 4.130 / 12.1871 | -0.7 % / **0.00 %** |
| Vortex mini sgemm (3) | 129.181 / 323.308 | 127.613 / 322.382 | 127.931 / 322.003 | -1.0 % / -0.40 % |
| EH1 hiperf dhry (300) | 2.206 / 6.8729 | 2.221 / 6.8852 (+0.18 %) | 2.202 / 6.8729 | -0.2 % / **0.00 %** |
| EL2 asic dhry (300) | 6.551 / 19.8834 | 6.620 / 19.9023 (+0.10 %) | 6.624 / 19.8834 | +1.1 % (noise) / **0.00 %** |
| OpenTitan hello | 7.256 / 17.1205 | 7.267 / 17.1598 (+0.23 %) | 7.162 / 17.1501 | -1.3 % / **+0.17 %** |

The rule removes every loss the v8-vx version had (E902 +0.88 %, EH1 +0.18 %, EL2 +0.10 % instructions are now exactly
the default's count) and keeps the BlackParrot gain (-7.3 % cycles). One design still loses: OpenTitan +0.17 %
instructions. Its three silent units (`CARC_SILENT_LOG=1` lists them) are the UART TX logger and two Ibex controller
units (`ctrl_fsm_cs`, `instr_valid_id_q`, ...: the core's own state, dirty on most edges while the CPU runs). No static
property separates them from BlackParrot's assertion units (both read 3-13 registers); that needs a run-time dirty-rate
rule. **Decision: stays opt-in** (the brief allows the default only when nothing loses); the harness switch is
`SILENT_SKIP=blackparrot|all|none` (default none).

## 3. Small-run overhead: Example kind / loud

The 0.2 s runs are not start-up cost. The model is built, started and exited in 205 k user instructions (1.6 ms) with
five output lines, so process start-up, model construction, static tables, first settle, stdout and exit are all below
1 % of the run. The time is the 1 M simulated cycles: `top.v` reads a `string` in its `$display`, which makes the
`always @(posedge clk)` block an event-kernel thread (not a static unit), and every cycle paid for `Terms`, a `BitVec`
clone per re-arm, and a `drain_warns` that took the thread-local `unique` report vector (alloc + in-place collect) at
every evaluation to find it empty.

| change | switch | effect |
|---|---|---|
| `drain_warns`/`drain_warns_now` return early when no report is pending | none (pure) | 15.9 % of the cycles in the profile |
| event terms of a native two-state field (<= 128 bit) are `term_nu` (a `u128` term) instead of `term_cell(&bv(..))` | `CARC_NO_TERM_U=1` | no `BitVec` built and cloned per re-arm |
| `term_nu` is `term_u` under a name the snapshot/prune scans know | | first version (plain `term_u`) lost the start-of-run snapshot and broke `t_scheduling_5`; test `static_path::self_changing_wait_still_refires` (`sv/selfwake.sv`, red with `term_u`) |

Harness-style measure (CPU 7, min of 7, `hello` test, task-clock ms; Verilator `Vsim` of the same config):

| config | before (v8-vx) | after | Verilator | ratio before -> after |
|---|---|---|---|---|
| Example kind | 302.7 ms, 3.703 G instr, 1.104 G cycles | **202.1 ms, 2.963 G instr, 0.737 G cycles** | 211.2 ms | 1.43 -> **0.96** |
| Example loud | 295.4 ms, 3.704 G, 1.080 G | **200.9 ms, 2.964 G, 0.732 G** | 223.6 ms | 1.32 -> **0.90** |

What remains in the profile is the event kernel's per-edge work for the clock tick and the one dynamic thread
(`notify_now`, `subscribe`, `static_eval`); a thread that re-arms an unchanged subscription could stay subscribed (the
`persist` mechanism exists for combinational threads), which would be the next step but only matters for designs whose
clocked logic is dynamic.
