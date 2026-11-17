# v9-dirty4: why VeeR-EH1 walks the dirty words four times per clock, and what the four walks cost (about 1 % of the instructions)

Lane v9-dirty4 (2026-11-17), base ee249645. CPUs 8-9,24-25: builds on 8,24; every measurement on CPU 9 (25 idle), `perf stat`
`instructions:u` / `cycles:u`, interleaved base/new, min of 3. Every build is the harness build (`tools/bench/rtlmeter_carc.py`, TRST-fixed EH1
testbench, LRM default four-state, self-profile trained on `hello`; the `self-profile:` line of each `native.build.log` reads "instrumented build ...,
training 0.1s (4 profile file(s)), merge+profile build ..."); harness status `stdout identical from Verilator` for every build, md5 of every measured run's
stdout equal base/new.

## 1. The four passes (EH1 dhry, 100 iterations = 43 986 design clocks, gdb breakpoints and single-stepping on the harness build)

Hit counts: `run_dirty_go` 175 977 (4.0 per clock), `dirty_one` 87 998 (2), `tk4` (clock toggle) 87 984, `crun0..4` 1 per clock, `crun5` 2 per clock, `ccm5` 1,
`sync_out_go` 1, `dw16` 175 965 (every call of `run_dirty_go`), `dw0..15` about 1 per clock. The sequence of one clock (every breakpoint, in order):

```
tk4 (clk rises) -> dirty_one -> run_dirty_go [A: entry]  -> crun0..crun5 (clocked groups, NBA commit) -> run_dirty_go [B: post] -> sync_out_go
tk4 (clk falls) -> dirty_one -> run_dirty_go [C: entry]  -> crun5                                     -> run_dirty_go [D: post]
```

`static_eval` calls `run_dirty` once after `dirty_scan` (the entry pass: the input change marks clusters) and once after each round that fired a clocked
group (`eval_post`); it runs twice per clock (rise, fall), and both edges fire a group (`crun5` is clocked on both edges). So the four are: entry and
post of each edge. Nothing is entered redundantly: dirty words per pass (`s.dm` read at the entry of `run_dirty_go`):

| pass | dirty words | what runs | instructions (gdb count, inclusive) |
|---|---|---|---:|
| A entry (rise) | `dm[16]` bit 50 | `dc1074` (input 1 changed) | 221 |
| B post (rise) | 0-2, 4, 5, 7-11, 13-16 | about 385 clusters | 43 055 - 52 474 |
| C entry (fall) | `dm[16]` bit 50 | `dc1074` | 220 |
| D post (fall) | `dm[16]` bit 51 | `dc1075` | 187 |

Clusters 1074 and 1075 are the last in the order and write `s.cm[..]` (the clocked-group masks the round reads), so the entry passes cannot be deferred
into the post pass: the round needs their result. A and D/C are what the brief calls "three of the four run a handful of clusters": one cluster each.

Fixed cost per pass (pass C: 85 instructions in `run_dirty_go`, 136 in `dw16`, the cluster inlined in the latter): `run_dirty_go` is two sweeps of 17
`cmpq`/`je` (the second finds every word empty), `dw16` the 8 group tests and the loop test. About 125 instructions per small pass, 500 per clock
of 59 K: **0.85 % of the instructions**. The brief's premise that the four walks are expensive is not borne out: the walk's cost is the 385 cluster runs of
pass B (80 % of the clock), not the number of entries.

## 2. The change (default on, exact): one sweep when no cluster marks a lower word

`run_dirty_go` loops `{ any = false; for each dirty word: dw<w>; if !any break }`: a pass that ran anything is followed by a sweep that finds nothing. The
second sweep is needed only when a cluster marks a word below its own (a mark to a higher word is met later in the same sweep, a mark to its own word by the
`while` of `dw<w>`). `stat.rs` now scans the final text of every cluster function for `s.dm[<n>]` stores (`marks_lower_word`; a non-literal index counts as
lower) and, when no cluster marks below its own word (and the walk is not bounded/profiled), emits the single sweep
`if s.dm[w] != 0 { dw<w>(s, k); }` for each word. `CARC_DIRTY_REPASS=1` (generation time) restores the loop. EH1 has no such mark (the only `dm` writers in
the walk are the `dc<N>` bodies); EL2 has one, so it keeps the loop (instruction count identical).

| workload | base instr G | new instr G | change | base cycles G | new cycles G |
|---|---:|---:|---:|---:|---:|
| EH1 dhry 300 | 7.7860 | 7.7683 | **-0.23 %** | 2.6874 | 2.7043 (+0.6 %, noise) |
| EH1 cmark 2 | 52.1514 | 51.9591 | **-0.37 %** | 17.3494 | 17.3125 (-0.2 %) |
| EL2 dhry 300 | 7.8273 | 7.8273 | 0 (loop kept) | 2.6629 | 2.6728 (+0.4 %, identical code: noise) |

Cycles do not move beyond the build-to-build noise of the self-profiled builds (identical instruction counts differ by 0.4-1 % in cycles), which is the
verdict on this whole class: the instruction share of the pass bookkeeping is under 1 % and IPC is 2.9, so even removing all of it is below what the
protocol can resolve. The change is kept (exact, never more instructions, one switch to turn off) but is not a measurable cycle win on EH1.

E902 cmark, Servant qerv dhry and BlackParrot 1x1 cmark were not rebuilt (no cycle effect on the three rows above; those designs have 1-4 dirty words
or loops, and the instruction change is at most the second sweep of 17 words).

## 3. What was not done, and why

* Deferring the entry pass into the post pass (2 passes per clock instead of 4): invalid on EH1, the entry clusters feed the round (`cm` marks).
* A summary word over `dm` to scan only dirty words: every mark site (hundreds of `s.dm[w] |= ..` stores per cluster body) would pay an extra store; the scan
  being replaced is 34 predictable instructions per pass.
* The 385 cluster runs of pass B are the cost (v9-cmp, v9-dense, v9-dwshape cover what is exact there).

## 4. Tests and gates

`static_path::dirty_walk_is_one_sweep_without_back_marks_and_equals_the_interpreter` (new, `tests/sv/dirty_sweep.sv`: posedge and negedge registers, comb cones
feeding each other, clusters of one or two steps): native equals the interpreter in the default form and with `CARC_DIRTY_REPASS=1`, and the source has the
`loop {` exactly with the switch. Lib test `stat::dirty4_tests` (`marks_lower_word`). fmt, clippy `-D warnings` and `CARC_XB_CHECK=1` xspec: see the hand-back.
