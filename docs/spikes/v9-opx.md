# v9-opx: OpenPiton 1x1 at the LRM default (four-state) against Verilator two-state

Base deb0015b (integ/v79 + v9-e902 + v9-chgst one-plane edge sampling + v9-xbfix OpenPiton build fix). OpenPiton 1x1, harness flags (`--legacy-change-init`), native-only. Counts are `instructions:u` and
`branch-misses:u` (exact; `perf stat` on CPU 5); cycles are `cycles:u`, min of 5 interleaved runs on CPU 5 (noisy: other lanes share the machine). dhry is run as `+iterations=60 / 120`
(the full test is 6200): the slope between the two is the steady state per iteration, the intercept is the boot (about 2.2 G instructions at the default).

## 1. Attribution (base deb0015b)

`dhry +iterations=60`: default 20.79 G instructions, `--two-state` 4.26 G, Verilator 5.26 G. Per dhry iteration (slope 60 -> 120): default 272 M, `--two-state` 48 M, Verilator 54 M. Boot (`hello`): default 2.03 G,
two-state 0.79 G, Verilator 0.99 G. So the default was **5.7x two-state per iteration and 3.9x Verilator**, and 15x Verilator's branch misses.

Method: `perf record --call-graph dwarf` (instructions:u, 20 iterations, 10 k samples) of the harness build; every sample is classified by its leaf symbol, by the generated function that owns it
(`tools` of this lane: `classify.py`, `rtentry.py`: the outermost runtime frame under a generated frame) and, with a line-tables rebuild of the same generated crates, by generated source line.

| class (leaf symbol, % of instructions) | base |
|---|---:|
| `BitVec`/`ops`/`SmallVec` code (`from_planes`, `resize`, `bin`, `and`, `mask`, `sel`, `ge`/`le`, `splat`, ...) | **45.9** |
| static_eval (trigger sampling, dirty-chunk calls) | 8.5 |
| event kernel (`Kernel::run`, `notify_now`, `check_waiter`, ...) | 8.9 |
| dirty walk `dw` (inlined fast clusters) | 6.3 |
| `Qn` (typed plane ops, inlined) | 3.4 |
| event-driven process bodies (`p<N>`) | 3.2 |
| `arr_sync` | 2.6 |
| `crun`/`ccm` (clocked units) | 2.5 |
| `_s` four-state bodies | 2.2 |
| `dc_x` slow sequences | 2.1 |
| `dc` / `_f` fast bodies | 2.4 |
| other (libc, runtime) | 11.6 |

The 46 % in `BitVec` code is not X cost. By the runtime entry point that reaches it:

| runtime entry (generated caller) | % of all instructions | what it is |
|---|---:|---|
| `Qn::bin_bv` (power) | **19.9** | `(2 ** l1) - 1` with `l1` a known `integer` loop counter, in the four-state bodies of the cva6 issue stage / LSU clusters |
| `Qn::case_range` / `ops::case_range` | **17.4** | the cva6 decoder's `case (x) inside [lo:hi]` over 3- and 8-bit fields |
| event kernel `run` (threads) + `notify_now` | 7.7 + 3.9 | event-driven processes and the static/dynamic boundary |
| `ops::extract`, `splat`, `to_bv`, `inside`, `case_match` of dynamic bodies | 8 | event-driven code |

Both are operators without a plane formula, which the typed four-state body sent through `BitVec` (`to_bv` -> `ops::bin`'s own machine-word path -> `from_bv`): the machine-word path exists, the conversions around it
cost more than the operation, and **every operand was known**. Nothing about X.

X census (`CARC_XCENSUS`, `CARC_XSPEC_STATS=2`, `CARC_XUNIT`; one stats build, `dhry +iterations=20`, 65 300 evaluations):

* 12 304 variables are X at some evaluation; mean population 3 850 per evaluation; **no evaluation has an empty bitmap**.
* 3 702 are X in at least 99 % of the evaluations (never reset and never written: cva6 core 1 447, the NoC routers of the tile and the chipset I/O crossbars 1 100, L1.5 157, L2 144, debug module 67...),
  171 more are X between 10 % and 99 %, 6 082 only while reset settles (< 1 %).
* This is LRM 6.8 behaviour (registers without reset start as X; OpenPiton's testbench only resets part of the design) and it must stay. The `chipset` routers and the UDN/DDN nodes that the program never uses are
  X for the whole run but their clusters never run.
* Of the 12.4 M dual-unit runs in 20 iterations, 3.0 M (24 %) took the four-state body; the causes by class (the variable sets that sent the run slow): 3.36 M (c) unknown again after a known value, 0.64 M (a) unknown
  whenever observed, 24 k (b) unknown only before the first known value. The leaders are datapath registers that are X between valid operations (`i_scoreboard.rs_data`, `resolved_branch`, `dmbr_replenish_cycles`,
  FIFO pointers of the chip-to-FPGA bridge). Cost of that class (`_s` + `dc_x` after the rules below): about 12 % of the instructions: the genuine X tax.

The other part of the gap is a **schedule difference**, not X: at the LRM default 71 of 26 892 units were event-kernel processes (two-state: 22). 8 units were refused by the emitter ("four-state parameter or result wider than
the typed limit"): `is_inside_execute_regions(ArianeCfg, addr)` and its relatives take cva6's 6 434-bit `ariane_cfg_t` constant as a parameter; each forced its readers and feeders (cva6's whole commit/issue control, 25 more units)
onto the kernel as `FeedsDynamic`. Those threads were 29 % of the instructions plus the boundary (`sync_out`/`notify_now`/`arr_sync`) cost.

## 2. Changes (default-on, with off switches)

See the table at the end for numbers. Each has a reducer in `crates/carc-codegen-native/tests/xspec.rs` (native equals the interpreter with `CARC_XB_CHECK=1`).

(filled in below)
