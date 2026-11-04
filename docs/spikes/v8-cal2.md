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
(see sections 3-5 below: measurements)

RESULTS-PLACEHOLDER
