# v8-cal2: Caliptra census, NVDLA onto the static path

Base integ/v32 (v31 + v8-hierstat). Census: `CARC_GEN_ONLY=1 CARC_NATIVE_LOG=1 CARCILATOR_CODEGEN=native-only`,
RTLMeter argument lists, CPUs 28-31. New census switches (this lane, `stat.rs`): with `CARC_NATIVE_LOG` every
"schedule has" line is followed by `schedule dynamic by first reason: {...}`, and `CARC_NATIVE_LOG_DYN=1` adds
one line per (reason, unit kind, first written variable). `CARC_SCHED_DEBUG=1` already prints `SCHED-READSDYN`
(the cells the ReadsDynamic closure spreads through) and `SCHED-SEED` (what each seed drags in).

## 1. Caliptra: why 4 064 of 90 490 units are dynamic

Replanning rounds of the generation (identical to v8-hierstat's, five rounds): the schedule alone has **2 469
dynamic units (0 forced)**; the emitter then forces 1 142 more (round 2), growing to 4 112 in the last round.
Dynamic units of the schedule, by first reason: ReadsDynamic 1 561, Forces 660, FeedsDynamic 223, Suspends 13,
Conflict 11, Timed 1. (OpenTitan: 12 of 228 274.)

### The schedule's 2 469
`SCHED-SEED` / `SCHED-READSDYN` on round 1:

| seed | what | drags |
|---|---|---|
| `force`/`release` processes of `caliptra_top_tb_services.sv` (`inject_kv_error_check` x384, `dest_valid_release_local` x216, `pcr_vault_needs_release` x12, `cycleCnt_ff`), the soc_bfm DMA forces, `soft_int`/`timer_int` | `Forces`, always dynamic | 438 + 132 + 72 + 38 + ... |
| `key_vault1.kv_reg_hwif_in`, `pcr_vault1.pv_reg_hwif_in` (+ `pv_entry_we/next`): a comb process **and** the testbench's `force` of `kv_reg_hwif_in.KEY_CTRL[i].dest_valid.we` etc. are two writers | `Conflict(SingleWriterViolation)` | 372 + 96 + 72 |
| closure through the opaque cells `kv_reg_hwif_in` 504, `pv_reg_hwif_in` 480, `hmac i_hmac_reg.field_storage` 304, `doe ...field_storage` 92, `abr_reg_hwif_out` 71, `sha256 hwif_out` 27 ... | `ReadsDynamic` | 1 561 |

So about 2 000 of the 2 469 come from **one cause: the testbench forces part of an aggregate (`kv_reg_hwif_in`,
`pv_reg_hwif_in`, struct of arrays of structs)**, and everything reading those structs, or the registers that read
them (`hmac`, `doe`, `abr`, `sha256` register files), is dragged along because those cells are opaque (they cannot
cross the static/dynamic boundary, so the closure rule `ReadsDynamic` applies to them, `model.rs` `opaque`).

Two preconditions are missing for the static path to take them:
1. **The aggregates must be native** (arrays of wide/struct elements): v8-natarr. With them native the closure
   stops at the boundary (`crosses(slot)`), which removes the 1 561 `ReadsDynamic` and the 223 `FeedsDynamic`
   that hang off `field_storage` of hmac/doe/abr.
2. **Forced variables must be native too** (today the forced variable is excluded from the native fields so that
   the kernel's force-aware stores stay exact, hierstat section 2). For a variable with a static driver, the
   exact scheme is Verilator's: keep `V__drv` (what the drivers drove), `V__force_en`/`V__force_val`
   (written only by the force processes, which stay dynamic), and make every static store of `V` write
   `V__drv` and `V = (V__drv & !en) | (val & en)`; the kernel's `force`/`release` set `en`/`val`, re-merge, mark
   the static inputs dirty. A part-select force (`...KEY_CTRL[slot_id].dest_valid.we`) is a mask over one field.
   Not done: it needs precondition 1 first (the forced variables are the aggregates), touches every static store
   emitter (`fast.rs`, `body.rs`, `stat.rs`) and the kernel's force ops, and the exact-four-state default has to
   stay the same.

Reproducer for the shared cause (aggregate part-forced, driven by a comb process, read by clocked logic):
```
typedef struct packed { logic we; logic [7:0] next; } fld_t;
typedef struct { fld_t ctrl[4]; } hwif_t;
module top; logic clk=0; always #5 clk=~clk; hwif_t hwif_in; logic [7:0] q[4];
  always_comb for (int i=0;i<4;i++) begin hwif_in.ctrl[i].we=1'b0; hwif_in.ctrl[i].next=8'(i); end
  always_ff @(posedge clk) for (int i=0;i<4;i++) if (hwif_in.ctrl[i].we) q[i] <= hwif_in.ctrl[i].next;
  initial begin #12 force hwif_in.ctrl[2].we = 1'b1; #20 release hwif_in.ctrl[2].we; #20 $finish; end
endmodule
```

### Emission refusals (replanned dynamic), per round
`not a native field (resolved net or array)` 1 240 (natarr), `writes X which dynamic code also writes` ~200 (the
closure of those), `$isunknown` 15, `value of width N` 16, `$strobe/$monitor` 5, `$urandom_range` 3,
`system task in a function called from static code` 12, `function returning a non-bit value` 12, `unique/priority
case in a combinational unit` 2, `string` 2, `local unpacked array of this element type` 2, `function names a
module variable` 4. Closed here: `$isunknown` of a two-state value and `$urandom_range` in static units
(`fast.rs`; tests `sysfn_static.rs`, red first). The rest belong to v8-natarr / v8-gaps2 or are a handful of units.

### Where the 76 s go (hierstat's Vsim, `CARC_RT_STATS=1 CARC_RT_PROF=1`)
63 075 samples: thread bodies 58 %, notify 25 %, static eval 9 %, nba-write 6 %, kernel 2 %. 12.6 M activations
for ~4 850 clock cycles (2 600 per cycle), 157 M waiter checks, the hottest 15 threads are 4 % of the samples: a
flat profile over ~3 000 event-driven threads, which are exactly the cone above. The closure of the forced
aggregates is the cost; no single hot unit.

## 2. NVDLA: flatten across time units

### Cause and change
`flatten` refused a Definition under another `timescale` when it used delays, `$time`/`$stime`/`$realtime`,
`$timeformat`, `$printtimescale` or `%t` (`csb_master_seq` has no `timescale`, inherits 10ps/1ps under the 1ns/1ns
`tb_top`, and prints `%0t`). Fix (exact, no approximation): `carc_ir::Body` gets `time_unit: Option<TimeUnit>`;
`flatten` sets it on every body copied from an instance whose unit differs from the top's. The emitters take the
unit of the body first: `Em::unit()/tf()` (`body.rs`: delays, intra-assignment delays, `$time`, `$realtime`,
`%t` render unit, `$printtimescale`), `Fast::body_unit` (`fast.rs`: `ProcCfg`, `with_sys`, `with_split`, i.e.
static clocked units that print `$time`). Ticks per unit are `10^(unit - precision)` with the design's global
precision, so every factor is an integer and `$time` rounds as before (`(ticks + tf/2) / tf`). `$printtimescale`
is rewritten by `flatten` into a constant `$display` of the child's own module name and unit (a flat Definition
has one name; this also fixes the same-unit case, which printed the top's name). Verilator: V3Timing/V3Width
scale each delay and `$time` by the module's own `timeunit` at link time (`V3LinkParse`'s `timescale`
inheritance, `AstTimingControl`/`AstTime` carry the module's unit); a per-body unit is the same information.

Tests (`crates/carc-codegen-native/tests/timeunits.rs`, red first: output equal through the hierarchy emitter
but `last_static_units() == 0`): `finer_child_under_a_coarser_top` (the hierstat 3-line reproducer plus integer
and real delays, `$printtimescale`, `$time`/`%0t`/`%t`/`$realtime`, a clocked block printing `$time` and `%m`
in the static path), `coarser_child_under_a_finer_top`. The interpreter runs the hierarchy; the flat design is
not run by the interpreter (`carc-interp`'s `tfactor`/`unit_of` still read the Definition's unit), so
native == interpreter is checked on the original hierarchy.

Known gap (not new): `$realtime` in a static clocked unit is `system task RealTime in a native process`
(`fast.rs`), so the unit is replanned dynamic; `$time` works.

### NVDLA (hello, RTLMeter list)
| | v32 (hierstat) | now |
|---|---|---|
| route | `hier::emit`, per-Definition plan refused: 161 897 of 966 749 units dynamic | flatten: 705 621 units, **5 669 dynamic (20 forced)**, 637 095 static |
| generation | | 427 s (gen-only), 1 624 s with the rustc build, 12.4 GB |
| hello, one CPU | | 32.5 s user, 46 s wall; Verilator **2.7 s**; stdout identical ignoring the `- ` lines; `static_evals=12 060`, 6 032 threads, 21 052 activations |

Remaining dynamic units of the flat NVDLA, by first reason: Conflict 5 639, LatchGlitch 7, 1 each side-effect,
suspend, timed. **5 636 of the 5 639 are the RAM models**: the dynamic `Conflict` units are all writers of
`...ITOP.io.array` (`RAMDP_*`/`RAMPDP_*` in `designs/NVDLA/src`, e.g. `RAMDP_16X256_GL_M1_E2.v:399-404`:
`reg [255:0] array[0:15]; always @(negedge CLK_W) array[wa_ff] <= wd_ff;`), and the number of units per RAM
equals the **data width** (80X14: 14, 16X256: 256, 20X289: 288; 4 096 for the sixteen 16X256 shared-buffer
RAMs), so something splits the single array write into one unit per bit (the code that makes these units was
not located in this lane) and the units then conflict as `ProceduralShared` because the word index is dynamic
(`carc-analyze` `drivers.rs` `Access = [lo, hi)` widens `array[wa]` to the whole array, `precise = false`).
A naive per-bit reproducer (`for b: always @(posedge clk) array[wa][b] <= wd[b]`) stays static (8 static
units, no Conflict), so the reproducer is the NVDLA RAM source above itself (`CARC_NATIVE_LOG_DYN=1` lists
the units). Next lever: find the splitter, or let several units NBA-write disjoint bit ranges of one element
without a Conflict.

## 3. Regress and crate tests
Filter: scheduling filter plus `t_(timescale|timeformat|time_|inst|hier|urandom|rand|isunk|sys_|func)` (868 tests,
`-j 2`, CPUs 28-31), `t_fork_finish` excluded. Baselines `docs/regress-status-{native,v2}.tsv`, hierstat's
`s-hybrid.tsv` for hybrid.

| mode | baseline pass | now pass | pass -> fail |
|---|---|---|---|
| native-only | 485 | 488 | 0 |
| interp | 458 | 458 | 0 |
| hybrid (vs hierstat's s-hybrid, 442 common) | 127 | 127 | 0 |

Crate tests (`cargo test --release -p carc-codegen-native -p carc-schedule -p carc-ir -- --test-threads 1`): all
pass (54 test binaries, 0 failed). New: `timeunits.rs` (2), `sysfn_static.rs` (2).

## 4. OpenTitan hello and the four A/B designs
OpenTitan hello (`gen.sh`/`run.sh` copies): replanning rounds unchanged, final `7019 of 228274 dynamic, 625 forced
dynamic` (this lane closes nothing OpenTitan hits); `threads=7068 activations=38 204 703 static_evals=311 250`,
task-clock 35.4 s, 297.8 G instructions, stdout identical to `vl.out` ignoring `- ` lines (same numbers as v31).
A/B (`ab.sh`, one run each, outputs identical to the v28 builds ignoring `- ` lines): EL2 dhry, E902 cmark, C906
memcpy, E906 cmark. Instructions vs the v28 binaries: C906 11.39 G vs 11.21 G, E902 13.60 vs 13.20, EL2 5.40 vs
4.53, E906 38.40 vs 37.72. None of the four uses `$isunknown`, `$urandom_range` or a second timescale, so the
differences come from lanes between v28 and v32, not from this one (not bisected).

## 5. Not done
* Caliptra: the ~2 000 units behind the forced aggregates (section 1) need native aggregates (v8-natarr) and
  force-aware native stores; neither is in this lane. Caliptra stays at 76 s (hierstat); no Caliptra rebuild/run
  was made after the two small emitter changes (they close 15 + 3 units per round).
* NVDLA: the RAM-model Conflict (5 636 units) and Verilator parity (32 s vs 2.7 s).
* `carc-interp` does not honour `Body::time_unit` (it never runs a flattened design in the product).
* `$realtime` in a static clocked unit.

