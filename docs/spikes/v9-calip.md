# v9-calip: Caliptra builds again (four-state variables of any width are native fields)

Lane `v9-calip` (2026-11-15), base main d053ab80, CPUs 8-11,24-27. Scratch `/mnt/ssd/carc-lanes/v9-calip`.
Builds: two harness builds of Caliptra:default (b1 = after the two-plane limit was lifted, b2 = the final code), plus free `CARC_GEN_ONLY=1` censuses.

## 1. The failure, and what the log line really was

v9-sweep recorded `static unit u0_88669 ... cannot be emitted: ... variable tb_services_i.mldsa_test_vector is not a native field (four-state, 98464 bits, not in the two-plane set)`, then `cargo build of the generated crates failed`.

* `mldsa_test_vector` is a 98 464-bit packed struct (`seed`, `pubkey`, `privkey`, `msg`, `signature`, `verify_res`, `sign_rnd`, 32-bit dwords). The testbench writes it whole (`= 'h0`), by member (`.seed = ...`, `.signature = {.signature[0:1155], 8'h00}`), by `$sscanf("%h", member)`, reads members by constant and variable-offset selects inside concatenations (`.pubkey[(ctr*2)+1][7:0]`), passes a slice to a function (`change_endian({256'h0, tv.seed})`), prints them with `$fwrite("%h")`, and an `always_comb` reads `.seed`/`.msg`.
* The refusal itself is not fatal: a unit the emitter cannot express is replanned dynamic ("a static unit cannot be emitted (replanned with it dynamic)"). The reducer shows this: on the old binary the 98 464-bit variable is a kernel `BitVec`, the four `always_comb` units run on the event kernel, and the program builds and runs. The refusal line is the first sign, not the cause of the crate failure; the cause of the sweep's `cargo build` failure was not visible in the sweep log and I did not reproduce it on the old binary (spending a harness build on a result the sweep already had would have left no build for the fix). With the limit lifted the whole Caliptra model builds (section 4).
* The gate: `quad_candidate` admits four-state variables of `1..=quad_max()`, `quad_max()` was `MAX_QWIDE = PLAIN_WIDE = 20480`, so every wider four-state variable stayed a kernel value and every static unit touching it was refused.

## 2. The change (default on)

1. `quad_max()` is `max(max_wide(), 20480)` instead of 20 480. `CARC_QWIDE_PLAIN=1` (generation time) restores 20 480.
2. `max_wide()` (the widest wide native value, `[u64; K]`, two-state and four-state alike) defaults to 16 777 216 bits instead of 262 144. SystemVerilog's maximum vector is 16 777 215 bits (slang/Verilator both reject more: `packed type of 16777216 bits is too large`), so no variable is refused by width any more. `CARC_MAX_WIDE=262144` restores the previous limit. Needed in Caliptra for `tb_axi_complex_i.i_axi_fifo.i_fifo.gen_normal_fifo.storage` (524 288 bits, four-state), which the b0 census showed as `four-state value in the static path (524288 bits)`.
3. `quad_max_arr()` (widest element of a four-state unpacked array) was `min(quad_max(), 5632)`; it is `quad_max()` now. `CARC_QWIDE_ARR_LEGACY=1` restores 5632.

No emitter change was needed: wide two-plane fields (`[u64; 2K]`, `qf_phys`), their reads and writes through `qpack`/`ubq_wide`/`qput_pl`, variable-offset selects (`Qn::sel` word shifts, v9-otfast) and event-driven access through `bvq`/`ubq` (xspec) already handled any `K`; only the three gates above stopped them. The generated field for `mldsa_test_vector` is `qv0`/`qx0 : [u64; 1539]`, held in `Qn<L<1539>, 98464>` locals where a body reads it.

### What stays a refusal by width (grep of `unsup(`/`not_native_cause`, with Caliptra's census)

Fixed here (refusals reachable by width alone):

| gate | old limit | now |
|---|---|---|
| four-state variable as a two-plane field (`quad_candidate`, `quad_max`) | 20 480 bits | `max_wide()` |
| `max_wide()`: any wide native value, two-state and four-state | 262 144 bits | 16 777 216 (past the SV maximum) |
| four-state unpacked array element (`quad_max_arr`) | 5 632 bits | `quad_max()` |

Not width limits of the native fields, but still width-conditioned, not changed (each falls back to a correct dynamic/`BitVec` path, none is a build failure):

* typed `Qn` stack planes stop at `QMAX = 2048` bits (v9-otfast); wider four-state locals/arguments/concatenations/replications are `BitVec` in dynamic bodies ("concatenation wider than the typed limit", "four-state read wider than the typed limit", "element of an array wider than the typed limit").
* `quad_cells_build`: cells (kernel values read by a four-state process without being native fields) are limited to 128-bit variables.
* two-state `bus_rejected`: a plain wide two-state variable over 20 480 bits is native only as a bus (at most 256 non-constant-offset uses); arrays of wide two-state elements stay at `PLAIN_WIDE` (20 480) element width. Not touched (two-state, not Caliptra's blocker).
* `force of more than 128 bits in a static unit` (`quad.rs:1438`; 2 units in Caliptra, replanned dynamic) and `delay wider than 128 bits`, `$value$plusargs into a value wider than 128 bits`, `concatenation/replication wider than 128 bits` in the narrow fast path (the wide path takes them). The force one is a missing feature (a force mask for wide two-plane fields), not a limit.
* Memory: a 4 Mbit (4 194 304-bit) four-state variable with whole-variable `^`, `+`, a variable-offset select and X in the high bits builds natively in seconds and equals the interpreter; a 16 Mbit one did not finish `rustc` in 20 minutes (the practical limit at the very top is compile time, not a refusal).

Not width: `MAX_ARR` (element count of arrays), `$strobe`/`$monitor` (36 of the 81 remaining refusals), `static function keeps a local between calls`, `non-bit value in the static path (string)`, and the `kept out of the native fields (resolved net or array)` memories.

## 3. Reducers

* `crates/carc-codegen-native/tests/sv/xspec_very_wide.sv` + `xspec.rs::a_98464_bit_packed_struct_is_a_native_two_plane_field`: the 98 464-bit packed struct with the Caliptra access forms (whole and member writes, X/Z in high dwords, self-referencing concatenation write, `always_comb` over a function of a slice, variable-offset selects `[(ctr*2)+1][7:0]` straddling limbs including an out-of-range index, a task writing a member, `$fwrite %h`, variable-offset part-select writes, `===`/`==` of the whole value). Native == interpreter with `CARC_XB_CHECK=1`; with `CARC_QWIDE_PLAIN=1` (the old limit) the same source gives the same output but fewer static units and more dynamic ones, which the test asserts (red before the fix: the variable was a kernel value). Verilator is not the oracle here: it is two-state (X reads 0) and also printed different values for the struct member loop writes; the reducer output was compared with `--interp` and with the old-limit native build.
* `tests/sv/xspec_very_wide2.sv` + `xspec.rs::four_state_variables_and_array_elements_past_the_old_width_limits_are_native`: a 524 288-bit variable read at variable offsets by an `always_comb` and an array of 8 192-bit four-state elements read by an `always_comb`. Native == interpreter both ways; the array's static/dynamic unit counts move with `CARC_QWIDE_ARR_LEGACY`. `max_wide` is read once per process, so the 524 288-bit part cannot be toggled in-process; it is checked by the source holding a `[u64; 8192]` `w.sd.qv` field (and by hand with `CARC_MAX_WIDE`: the b0 census refusal is gone).

## 4. Caliptra:default (harness `rtlmeter_carc.py`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`, as v9-sweep)

Census of the generator (`CARC_GEN_ONLY=1`): `cannot be emitted` lines in the generator log 81 (unfixed) -> 53 (after the two-plane limit) -> 49 (final; the generator logs a refused unit once per plan attempt, so the count is not a count of units); gone: `mldsa_test_vector` (98 464), `mlkem_test_vector` (51 456), the five `abr_mem_*.ram` (24 576..141 312 bits), the FIFO `storage` (524 288). 84 568 static units, 3 920 of 99 860 dynamic, 69 037 native two-plane variables. Build (cargo, 56 crates, 353 MB of generated source): 743-864 s, 4.0 GB peak in the generator.

All five tests the harness lists pass their post-hook, and none runs the hybrid:

| test | status | ver cycles | ours Ginsn:u | Verilator Ginsn:u | ratio | ours Gcyc:u | Verilator Gcyc:u | ratio | ours s | Verilator s |
|---|---|---|---|---|---|---|---|---|---|---|
| hello | pass (post-hook ok) | 4 870 | 62.0 | 18.4 | 3.37 | 30.6 | 12.0 | 2.55 | 8.6 | 3.3 |
| hmac | pass | 74 529 | 891.3 | 276.9 | 3.22 | 572.1 | 182.2 | 3.14 | 156.6 | 49.7 |
| sha3 | pass | 94 259 | 1128.3 | 350.1 | 3.22 | 560.0 | 241.4 | 2.32 | 152.7 | 65.8 |
| trng | pass | 121 296 | 1445.4 | 450.5 | 3.21 | 844.7 | 317.7 | 2.66 | 230.8 | 87.3 |
| mlkem | pass | 299 403 | 3719.0 | 1112.2 | 3.34 | 2355.8 | 805.8 | 2.92 | 643.2 | 220.9 |

`perf stat -e instructions:u,cycles:u,task-clock`, one run each, pinned to CPU 9, ours then Verilator back to back. Instruction counts are load independent; the cycle and time columns are noisy (a `cargo` job and the xspec run were on the same CPU set during these runs). About 3.2-3.4x Verilator's instructions on every test (the work per cycle is the same shape, so this is per-cycle simulation cost, not a boot cost as in OpenTitan). This lane did not profile it.

### stdout differs from Verilator in the same four lines in every test: LRM-permitted, not a bug

```
< SoC: Polling Flow Status...
<   >>> SoC: Ready for Fuses deasserted after polling           1 times
< SoC: Writing BootGo register
> SoC: Breakpoint not set; skipping BOOTFSM_GO step
```

`caliptra_top_tb_soc_bfm.sv:211`: `BootFSM_BrkPoint = $urandom_range(1,0);` ("drive like a const strap"). Which value the draw returns depends on the random stream, which the LRM leaves implementation-defined (18.14: only the per-process seeding and the call order are specified, not the generator). Verilator's draw here is 0 (no breakpoint), ours 1 (breakpoint, the BFM then polls flow status and writes BOOTFSM_GO). Both runs pass the post-hook. `--legacy-random-stream` (the harness's Caliptra setting) is one global stream but not Verilator's `vl_thread_rng` sequence: a reducer with `$urandom_range(1,0)`, `$urandom_range(7,0)` and `$urandom()` gives the same first values and then different `$urandom()` values. Matching Verilator's stream bit for bit is a separate piece of work, not width-related, not done.

## 5. Gates

`cargo fmt --all` (one commit), `cargo clippy -p carc-codegen-native --all-targets --release -- -D warnings` clean, `cargo test --release -p carc-codegen-native --test xspec` : 207 passed, 0 failed, 2 ignored (30 min), no other regressions run (SPEED OVERRIDE).
