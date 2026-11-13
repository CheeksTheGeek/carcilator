# v9-otdyn: OpenTitan at the LRM default (bench trick #1), then Vortex sane

Lane `v9-otdyn` (2026-11-12), base 3545e8c0. CPUs 28-31, count-based metrics only. Scratch `/mnt/ssd/carc-lanes/v9-otdyn`.

## 1. Where OpenTitan hello at the LRM default spends its time (the brief's premise was wrong)

`perf record`/`CARC_RT_STEPLOG` on the v9-bench model (`def/OpenTitan/default`), bounded to 40-60 s:

* **It is not slow, it never boots.** Simulated time advances at a constant 1.7e5 ticks/s (6.9e6 ticks in 40 s, one static
  evaluation and 4 runs per 5-tick step, uniform over the whole run). Verilator's first output line is at tick 765 125 and the whole
  test ends at 1 027 085; our model passes both and prints nothing, so after 1651 s it had simulated ~2.8e8 ticks, 270x the length of the test.
  Per simulated tick it executes 29 k instructions against Verilator's 76 k (8.2e12 / 2.8e8 against 7.8e10 / 1.03e6): the "0.19x" and
  the "1651 s" of v9-bench section 5 item 5 are a design stuck at X running to the time bound. The two-state model finishes hello in 1.7 s.
* **Not an event livelock**: no step has runs/comb passes that grow; the profile is flat (static_eval 14.8 % self, xflip 3.4 %, BitVec 4 %, a long tail of
  `_s`/`dc` units), the 8 dynamic threads per clock edge are kmac/keccak `Value`/`BitVec` processes on clocks that do tick.
* **Genuine LRM X (first cause found)**: `chip_earlgrey_verilator.sv` instantiates `prim_clock_div #(.Divisor(4)) u_aon_div` with `.rst_ni(1'b1)`
  and says in a comment that Verilator uses sync resets and does not understand 'x. `cnt` and `clk_int` start X (LRM 6.8), are never reset, `cnt >= limit`
  is X (12.4: the else branch), `clk_int` is never assigned: `clk_aon` is X for ever and every clk_aon flop of top_earlgrey (pwrmgr, rstmgr, ...) is dead.
  Same class as the VeeR TRST wire (v8-xchain): a testbench defect for a four-state simulator, not an engine bug.
* Testbench copy `tools/bench/v9/OT_chip_earlgrey_verilator.sv` (RTLMeter sources untouched; build with
  `FILE_SUBST=chip_earlgrey_verilator.sv=<copy>`): a 1 -> 0 -> 1 pulse on the divider reset after time 0. With it the model's step profile changes
  (23.9 runs/step during start-up, then 0.5 runs and 0.5 comb passes per step, i.e. the two-state shape: the 4 permanent dynamic runs per step were the X clock), but
  **hello still prints nothing in 120 s (4.4e6 ticks)**: at least one more X trap on the boot path remains (candidates: other `rst_ni` ties in the Verilator top, AST POR
  generation from the constant `rst_ni = 1` of `chip_sim_tb`). Not found: needs a probe build with `$display` monitors (v8-xchain's method) or `--x-initial 0` to bisect.
  The OpenTitan test results below are therefore NOT obtained.

## 2. Census of the 383 forced-dynamic units (the brief's three classes are not what forces them)

The messages `cannot leave its fast body` (writes a place that is not a variable or a local: 1 913 units; `op Call{Pkg}`: 2 199; read-before-store of `or_tree`/`err_tree`/
`vld_tree`/`max_tree`/...: 3 547 + 3 547 + 700; 12 797 distinct units in total, final emission pass) are `unit_redo_why` (`fast.rs`): the unit has a speculative
two-state body but no way to *bail out* to the four-state body mid-way. They are an optimisation limit only; **no unit is forced dynamic by them** (the 3 plan
rounds of the log never list them as `forced dynamic`). The real forcing reasons (`unit_failed`, from "static unit ... cannot be emitted", 382 + 1 real-value rounds):

| round | n | reason (emitter message) | where |
|---|---|---|---|
| 0 | 4 | real value in the static path | AST ADC model |
| 1 | 120 | local unpacked array of this element type (`local_array`, two-state elements only: function array arguments) | aes sbox (`aes_mvm(.., A2X)`: sub_bytes 64, csrng cipher 40, key_expand 16) |
| 1 | 59 | element of a four-state local array (`resolve`, fast.rs LArr: only whole copies) | otbn alu flag groups, sha2 multimode, ibex ex_block/lockstep |
| 1 | 34 | element of an array wider than the typed limit (quad.rs:1143) | kmac/sha3 keccak_p (30) |
| 1 | 28 | four-state value in the static path (N bits) | keccak_p 5, otbn xoshiro256pp 4, keymgr key_chk 2, ... |
| 1 | 18 | four-state parameter or result wider than the typed limit | keccak 13 |
| 1 | 6 | variable is not a native field (cause: parameter) | kmac AppCfg, spi_tpm, ... |
| 2 | 113 | variable is not a native field (cause: unpacked array of four-state elements): `tl_u_o`, `tl_*_us_*`, fifo arrays | TL-UL crossbar sockets (31 in one `u_reg.u_socket` family) |

How 383 become 7 921 (`carc-schedule/src/build.rs`, `Strictness::Exact`, `boundary` on): a unit the emitter cannot run is `Incomplete`. The closure rules `ReadsDynamic`
(readers of what a dynamic unit writes) and `FeedsDynamic` (comb writers of what it reads) only stop at variables that *cross the boundary* (`crosses`): native
fields. Four-state unpacked arrays are kept out of the native fields (array cascade, `stat::array_cascade`), so every such array the Incomplete units touch is
opaque and the closure runs through it (round 2 above is the second wave). The relaxed-mode shortcut at build.rs:2372 ("only dynamic because the generator cannot emit it: a pure function, neither
side needs to join") exists but is gated on `Strictness::Relaxed`; the default is Exact. Final: 383 forced, 7 214 FeedsDynamic, 315 ReadsDynamic, 10 structural.
`SCHED-SEED` lines of `CARC_SCHED_DEBUG=1` give the per-seed drag counts (not collected here: the OpenTitan generator rounds cost 8 min each).

## 3. Gap closure: not done

A reducer for `aes_mvm` (package function over a package-parameter table of four-state elements, `ContAssign` callers, X and Z operands) kept its callers static in the
four-state build (3 static / 3 dynamic against two-state 1 / 5): the OpenTitan sbox shape needs something more (the 120 units are `data_o` of canright/dom sboxes, the
function is called through `?:` chains with instance-dependent tables). Not reproduced, no test or code change committed. The honest next step is to take the
`u0_NNN` ids from the final round of `native.build.log` (`CARC_NATIVE_LOG=1`) and print the failing unit's body (`CARC_NATIVE_LOG_DYN`) before writing the reducer.

## 4. Vortex sane

The 117 805 rustc errors of v9-bench do **not** reproduce at this base: the generator (`CARC_GEN_ONLY=1`) writes 87 crates, every `use n_cK::{D0g..}` list names
structs that live in the crate it names (D0g0..137 in n_c0, D0g138..166 in n_c1: checked by script), and `cargo check --workspace` of the generated tree finishes with 0 errors
(9.5 min). The failing model was built by an older binary (lane/v9-bench 9454911e); something merged since (v9-svast / opx / chgst) fixed it. Not bisected.
