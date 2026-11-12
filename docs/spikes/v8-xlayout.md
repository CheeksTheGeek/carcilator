# v8-xlayout: what rustc PGO changes on EL2 at the LRM default, and how much of it a profile-free generator can reproduce

Base a2468aff (= lane/v8-xbody tip). VeeR-EL2 `dhry +iterations=100` with the TRST testbench fix (RTLMeter source copied, `jtag_trst_n` low for 20 time
units), native-only, one generator output (`CARC_GEN_ONLY=1`) rebuilt as often as needed (free rebuilds, `cargo build -p n_top`, the harness flags
`-C relro-level=partial -C llvm-args=-enable-ext-tsp-block-placement=true`). stdout of every run: md5 f07dfcb0 (finish line excluded), as in the base.
Counts are `perf stat` on CPU 25 (Zen 4; events named below); **cycles are noisy**: the SMT siblings of CPUs 24-31 (8-15) ran the integration gates
at 40-100 % load the whole lane, so cycle numbers are the minimum of interleaved runs and the front-end counts (which a busy sibling also moves, the
BTB and the L1i are shared) are always compared inside one interleaved set (`cmp.sh`).

The linker is **lld** (rustc 1.97 uses `rust-lld` by default on x86_64 Linux), so `-C link-arg=-Wl,--symbol-ordering-file=` works; GNU ld 2.44 (system)
would need `--section-ordering-file`.

## 1. Attribution: what PGO changes (the table that came before any change)

Same generated source, four binaries. "PGO order" = the profile-use build as rustc links it; "PGO, base order" = the same profile but the linker given the
base binary's symbol order (`--symbol-ordering-file` of the base `nm -n`), i.e. **in-function layout and code generation only**; "base, PGO order" =
the base code with the PGO binary's function order (`--symbol-ordering-file` of the PGO `nm -n`), i.e. **function order only**.

| build | cycles:u | instr | branch misses | `bp_de_redirect` | iTLB L2 misses (`bp_l1_tlb_miss_l2_tlb_miss`) | `de_no_dispatch.no_ops_from_frontend` / 6 | taken branches (`ex_ret_brn_tkn`) | L2 code misses (`ic_cache_fill_sys`) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| base (default single build) | 1.98 G | 4.660 G | 5.4 M | 5.6 M | 3.4 M | 942 M | 202 M | 38.7 M |
| base, PGO function order only | 1.90 G | 4.660 G | 5.2 M | 5.3 M | 1.6 M | 806 M | 202 M | 26.6 M |
| PGO, base order (in-function only) | 1.68 G | 4.573 G | 3.1 M | 1.8 M | 1.4 M | 660 M | 110 M | 13.2 M |
| PGO (full) | 1.61 G | 4.573 G | 2.8 M | 1.5 M | 1.4 M | 579 M | 110 M | 7.5 M |
| Verilator two-state (same session) | 1.57-1.64 G | 4.25 G | 2.0 M | 1.3 M | 0.0 M | 536 M | 337 M | |

* **About 20 % of the PGO gain is function order, about 80 % is what happens inside functions.** The function order alone (an oracle: it is the PGO
  binary's order) buys 4.5 % of the cycles and halves the iTLB misses (3.4 M -> 1.6 M); it does nothing for the branch misses or the decoder redirects.
* The instructions per class are unchanged (`perf record -e instructions:u`: dc 60.6 -> 61.8 %, dc_x 9.4 -> 8.6 %, `_s` 7.5 -> 7.1 % of the total); the
  gain is **cycles per instruction**: dc 1 101 -> 1 025 -> 997 M cycles (base -> PGO base order -> PGO), dc_x 202 -> 144 -> 136, `_s` 199 -> 120 -> 105,
  `crun` 154 -> 123 -> 116, the rest 5-30 % each. It is spread over hundreds of functions, not a few: the largest single function moves 13 M of 305 M.
* Taken branches fall from 202 M to 110 M (the retired branches **rise** from 412 M to 523 M: PGO lays out the likely side of a data-dependent branch as
  the fall-through; static counts: cmov 16 917 -> 10 562, conditional jumps 228 K -> 241 K). By source construct (LBR taken-branch stacks, `llvm-symbolizer`
  line:column of a line-tables build, intra-function branches): the dc epilogue guard `if rm != 0 || xf { marks }` 17 M, `let v = if c {a} else {b}`
  4.2 M, labelled-block `if c { break 'a } else { break 'b }` 4.1 M, dc_x unit entry tests (`if xl(test) { u_s(s) } else { u_f(s) }`) 4.3 M and the
  X-present tests of the slow sequences 8 M, the dirty walk `if s.dm[w] & bit != 0 { .. dcN(s, k) }` 21.7 M. PGO removes 85 M of these 92 M intra-function
  taken branches.
* Why that costs so much here: the executed footprint is 1.08 MB of 64-byte lines (LBR-reconstructed; 974 KB under PGO), far beyond the 32 KB L1i, so
  the code **streams from L2** (372 M L1i fills for 4.66 G instructions: one line per 12.5 instructions) and every branch-prediction event (5.4 M
  mispredicts + 5.6 M decoder redirects) restarts the fetch at a line that is not in the L1i. The same straight-line function (`u0_12244_f`: same
  instructions, +12 % under PGO) takes 30 M cycles in the base and 23 M under PGO: the code did not change, the front-end state it runs in did.
* Profile ablation (profile-use with the profile of one function class only, base order): dc only 2.07 G (**worse** than the base, brmis 5.2 M), dc_x
  only 1.85 G (taken 180 M), `_s`+`_f`+unit entries only 2.04 G, everything else (dirty walk, `crun`, `static_eval`, runtime) 1.85 G (iTLB 1.5 M), `crun` only
  1.94 G, dirty walk only 1.96 G. The gain is not additive and needs the whole picture: no single class of functions carries it.

## 2. What was tried statically (all on the same EL2 default generator output, counts as above; "no gain" = within the noise of the shared core)

| change | cycles / counts | verdict |
|---|---|---|
| `-C llvm-args=-x86-cmov-converter=false` | 1.985 G, taken 192 M | no gain |
| ext-tsp block placement off (`CARC_NO_EXT_TSP`) | 2.035 G, brmis 5.7 M | the generator's default (on) is right; +2.6 % without |
| `CARC_DISPATCH_TABLE=dw` (tzcnt + table for the dirty walk) | 2.30 G, brmis 7.1 M | much worse (indirect mispredicts) |
| `CARC_DW_GROUP=16` | 2.01 G | no gain |
| `CARC_NO_ANY_SKIP=1` (branch-free epilogue marks, the 17 M taken branches) | 1.982 G, instr +3.5 %, brmis 5.4 -> 3.6 M | neutral: the mispredicts saved cost the instructions |
| xl hint removed from the dual-unit wrappers (dc_x entry tests plain) | 2.15 G, brmis 8.0 M | much worse |
| xl hint reversed (`_s` call likely) | 2.30 G, brmis 11.2 M | much worse: the cold-`_s` layout is right on average |
| profile-use + `-disable-select-optimize` | same as PGO | the select-to-branch pass is not the mechanism |
| `-phi-node-folding-threshold=0` / `-two-entry-...=0` | 2.6 G / 2.07 G, brmis 7.7 / 5.8 M | worse |
| `-C target-cpu=native` | 1.987 G, instr -2 % | no cycles |
| `-align-all-functions=6`, `-align-all-nofallthru-blocks=4/5` | 2.09 G, 2.01 G, 2.00 G | no gain |
| dc_x in their own output section (`#[link_section = ".carc_cold"]`, 1 223 functions): hot dc contiguous | 1.99 G; iTLB 2.8 M vs 3.2 M, L2 code misses 28.8 M vs 35.3 M, no_ops -6 % | counts better, cycles flat |
| static function order (dirty walk, `crun`, dc in cluster order, `_f`, dc_x in cluster order, `_s`) by `--symbol-ordering-file` | iTLB 6.1 M (**worse**; base 3.4 M), 2.07 G | no gain: a dc_x belongs next to its dc (page locality); only the hot-aware order (oracle above) wins |
| xs (four-state body) crates at opt-level 2 instead of 1 | same instructions | no gain |

@@ more rows and the result below are filled as the lane proceeds @@
