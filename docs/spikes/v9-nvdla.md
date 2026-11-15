# v9-nvdla: NVDLA stack overflow in the front end, and what NVDLA does at the LRM default after it

Lane v9-nvdla, branch `lane/v9-nvdla` from 7672568e (integ/v107). CPUs 4-7,20-23, everything under
`/mnt/ssd/carc-lanes/v9-nvdla`. Input: the v9-sweep row `NVDLA:default ... fatal runtime error: stack overflow,
aborting` (rc=134 after 34 s, before any rustc).

## 1. Root cause

The overflowing stack (gdb, `bt` of the crashed thread, 2 679 frames, run twice):

```
slang::...::Expression::visitExpression / sem_children        (ast.rs, from `Expression::left`)
carc_elab::expr::<binary>  <- expr_inner <- expr  <- binary <- expr_inner <- expr ...   x 850
carc_elab::stmt::assign_expr <- cont_assign <- lower_item <- build_def
rayon: map / fold_with / helper / join_context / ... / worker main_loop
```

Function: `carc-elab/src/expr.rs` `expr` -> `expr_inner` -> `binary` -> `expr` (left operand), one group of three
frames (about 2.4 KiB) per link. Input shape: a **left-deep chain of 850 binary operators in one continuous
`assign`** (`a | b | c | ...`, a generated NVDLA reduction). The stack is a **rayon worker's** (`build_def` runs
every definition on `into_par_iter`, `crates/carc-elab/src/defs.rs`), whose default stack is 2 MiB, not the main
thread's 8 MiB.

It is not deterministic: of five runs of the same command two crashed and three went on (one of them with
`RAYON_NUM_THREADS=1`), which is what a work-stealing pool does (the definition holding the chain lands on a worker, or on a different one, depending on timing; the other
workers were idle in `wait_until`). That is why v8-nvdla* never saw it and why only the sweep (loaded machine, 8 CPUs)
did.

## 2. Fix (e89f16d8, 6ab39c11, 4b557471)

* `carc-elab/src/expr.rs`: `expr` now hands a left-deep chain of at least `SPINE_MIN` = 32 plain binary operators to
  `expr_spine`, which lowers the bottom link first and then each link up with a loop. The lowered value of a link's left
  operand is parked in `self.spine` (span + value) and returned by `expr` when `binary` asks for that operand, so every
  link runs the unchanged `expr_node` / `binary` code, in the recursive order (left operand, then right operand, per
  link), at constant stack depth. A link whose operator lowers its operands as wildcards (`===`, `!==`, `==?`, `!=?`)
  ends the spine (`spine_op_ok`); only the outermost link keeps the caller's `wild` request. Chains shorter than 32 take
  exactly the old path.
* Sibling passes: the same 3 000-link chain goes through the optimiser, analysis and the native generator on a 2 MiB
  thread (test below) without overflowing, so no other pass recurses per link at that depth. Not done: right-deep chains
  (`a | (b | (c ...))`), chains with a conversion between links, and nested `?:` chains still recurse through `expr`;
  slang's own binder recurses per link and gives out near 7 000 links on a 2 MiB stack (a dependency we do not modify;
  the elaboration of such a chain happens before our code runs).
* `carcilator/src/main.rs`: the global rayon pool is built with a 256 MiB stack (virtual memory only), so that the
  remaining recursive shapes do not depend on which thread a definition lands on. This is defence in depth, not the fix.

Tests `crates/carc-codegen-native/tests/spine.rs` (all three crash or fail without the change, as marked):

| test | shape | proves |
|---|---|---|
| `a_three_thousand_link_chain_elaborates` | `w = v ^ (v>>0) ^ (v>>1) ^ ...`, 3 000 links, elaboration only | red before (`thread has overflowed its stack`, rc 134, SPINE_MIN forced to usize::MAX), green after |
| `a_deep_chain_runs_through_every_pass` | 3 000 links of `^ + |`, optimiser, analysis, native generator | the later passes survive the depth; native == interpreter |
| `mixed_chains_match_the_interpreter` | 300-link `^`, 300-link `+ - | &`, a 200-link `&&` chain with a call in the right operand (lazy path), a `===` link ending a 120-link chain | the loop emits the same code order: native == interpreter |

`cargo test -p carc-elab` (all 69 tests) and the three above pass; `cargo clippy --release -p carc-elab -p carcilator
-p carc-codegen-native --all-targets -- -D warnings` is clean.

## 3. NVDLA after the fix (LRM default: `RTLMETER_COMPAT=0`, four-state)

Harness: `tools/bench/rtlmeter_carc.py NVDLA:default` with the v9-sweep environment (native-only, LRM default,
`--no-legacy-change-init --no-legacy-random-stream --no-comb-nba-blocking`), CPUs 4-7,20-23, 40 GB scope. Two harness
builds were used: the first (pre-restart) was stopped by me after 64 min to raise the 90 min build limit; the second
is the one measured.

| step | result |
|---|---|
| front end / elaboration | passes (no overflow) |
| generator | about 68 min, one thread, 18.3 GB peak (`carc-native: mem ... peak 18314 MB`) |
| rustc of 240 cluster crates | about 55 min; one cluster (`n_c235`, one 62 000-line `static_eval` function) is the long pole (about 45 min alone) |
| build total | **8 452 s** (user 12 658 s), `status pass` |
| schedule census | 641 095 static units (comb 543 383, clocked groups 16 034), 1 123 of 703 681 dynamic, 1 058 forced dynamic (wide four-state value stored to a non-two-plane place; four-state RAM `r_nv_ram_rwsp_*`; static function keeping a local between calls) |

Tests (the harness runs Verilator first; ours is limited to `max(120, 10 x Verilator elapsed)`):

| test | Verilator elapsed / cycles | ours |
|---|---|---|
| hello | 3.14 s / 2 400 | timeout 120 s |
| gnet | 64.6 s / 48 409 | timeout 646 s |
| conv | 73.3 s / 68 672 | timeout 733 s |
| relu | 81.8 s / 80 940 | timeout 818 s |
| pool | 82.0 s / 81 724 | timeout 820 s |
| anet | (about 300 s) | not run: I stopped the harness when it reached this test (the five rows above are identical, and ours would have used its 3 000 s limit) |

All five that ran: **0 pass, 5 timeout** (no ours stdout comparison is possible: no output before the limit).

### Classification

Not a performance problem and not a crash: the simulation **runs** at about 600 cycles/s (74 000 time steps in
60 s with `CARC_RT_STEPLOG`, 1 to 2 static evaluations per step, flat profile with `static_eval` at 12 %), against
Verilator's roughly 800 cycles/s, but it **does not finish**. `tb_top` waits on `mseq2tb_test_done === 1'b1` (driven by
`csb_master_seq`, which drives the CSB registers of the DUT); Verilator's `hello` reaches `$finish` at t = 48 ns,
ours is at t = 741 us after 60 s and still waiting. No `MSEQ: Timed out ...` line is printed either, so the sequencer is
waiting for a CSB response / interrupt, not timing out. The v8-nvdla4 `N` binary of the same design (two-state,
`--verilator-compat`) finishes `hello` in 0.6 s with the identical `Iteration 0 ... $finish`. So the divergence comes
with the four-state LRM default, not with the stack fix and not with a regression since v8.

Hypothesis, **not proven** (no X trace could be had without a third NVDLA build, which the lane rules forbid):
uninitialised state in the DUT (NVDLA's data-path regs and RAM models have no reset) stays X at the LRM default, and an
X reaches the CSB response path, so the sequencer never sees `rvalid` / the interrupt; Verilator's two-state model
starts at 0 and does not. This is the same class as the v9-bench OpenTitan `hello` (no output in 1651 s) and the
"2-state-assuming RTL" cases of the real-RTL harness. Next step for whoever takes it: one build with `--x-initial zero`
(or a `$display` probe of `csb2nvdla_*` / `nvdla2csb_*` in a `FILE_SUBST` copy of `tb_top.v`, which keeps the same single
build) and a binary search for the first X on the response path.

### Observations worth a lane of their own

* The generator spends 68 min on one thread (peak 18 GB) before rustc starts, and one cluster crate takes 45 min in
  rustc: the four-state NVDLA build is 2.35 h on 8 CPUs against 17-21 min for the two-state build of v8-nvdla4/5.
  This build peaked at 18.3 GB, well under the 40 GB cap, so v9-bench's "killed after the generator, OOM presumed"
  four-state builds are at least not explained by the generator's memory.
* stdout is C stdio (`fwrite(stdout)`), fully buffered when redirected: a hung model prints nothing; run under
  `stdbuf -oL` to see `$display` while it runs.
