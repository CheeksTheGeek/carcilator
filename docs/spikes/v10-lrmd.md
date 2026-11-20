# v10-lrmd: LRM round 4 (DPI aggregates, interpreter open arrays, `always @*` at time 0)

## Done

### 35.5 composite DPI arguments (interp and native)

An unpacked struct or a fixed-size unpacked array argument is passed as a pointer to a C-layout image (LRM 35.5.6, H.7.3,
H.7.8): the callee sees what its C compiler lays out for the matching C type (padding, nested structs, arrays inside
structs, 2-D arrays row-major, arrays of structs). For `[L:R]` the element with the lower index has C index 0, so a
descending range is stored reversed. Members: `byte/shortint/int/longint` as the C integers, `bit`/`logic` scalars as
`svBit`/`svLogic`, other packed values as `svBitVecVal[]` / `svLogicVecVal[]`, `real`/`shortreal`, `chandle`.

- `carcilator_rt::cspec` (new): `CSpec` (the C type, text form `S(i4,d,A3r(i4))`), `Leaf`, `encode`/`decode`. One
  implementation serves both engines. `TypeTable::dpi_cspec` (carc-ir) builds the text from the CIR type.
- Interpreter: `DpiArg::Mem { spec, bytes }`; `carc-dpi` passes the pointer for every direction and copies the image back
  for `output`/`inout`.
- Native: the call site passes the `Value` and the text; the generated wrapper builds a `carcilator_dpi::native::CompBuf`.
  No generated-code change for designs without such an argument.
- Interpreter open arrays: `DpiArg::Open { dims, ent_bits, real, leaves }`, which `carc-dpi` turns into an
  `svOpenArrayHandle` over `OpenBuf::from_leaves` (the native buffer, so both engines share the svdpi queries). Output and
  inout copy back.

Probes (golden written from the LRM): `tests/lrm/c35/dpi_comp.sv`, `dpi_comp2.sv` (mixed padding, nesting, inout/output,
descending ranges, 2-D, array of struct, 40-bit four-state, bit and logic members), `dpi_open2.sv` (descending bounds,
output, inout, real elements, dynamic and 2-D actuals). Test `crates/carcilator/tests/dpi_aggregate.rs` runs all of them
in both engines. Unit tests of the layout in `cspec.rs`.

Not done: string and union members (rejected with a message), composite arguments of `export "DPI-C"`, Rust DPI
functions with composite arguments; a 2-state unsigned 8/16/64-bit member is read as a vector (the CIR does not keep
whether it was declared `byte unsigned`).

### 9.2.2.2.2 `always @*` at time 0

The default is the LRM's: `always @*` does not run at time 0, it is `always @(everything it reads)`. `--legacy-star-init`
(on with `--verilator-compat`) restores the Verilator rule. Row added to `docs/divergences.md`.

How: for a non-suspending `always @*` that reads something, elaboration (`defs.rs`, `star_change_event`) writes out the
event: a change of every root variable the statement reads (hierarchical and package variables included; a called
function's own reads are not part of it, the arguments are; a variable assigned before it is read is left out). The
process becomes `Sensitivity::Explicit` with `Body::no_time0` set, so `carc_ir::runs_at_time0` (the Verilator rule that a
combinational `always @(x)` runs once at initialisation) returns false for it. Every engine then runs it through the path
`always @(a or b)` already has (interpreter arming, static Level units, kernel). The interpreter re-arms such a block on
its current values (`arm_explicit` ignores the snapshot of the previous wake), so what its own body wrote is not an event.
A block that reads a class member, an unpacked array, suspends or reads nothing keeps the old path (and so, for an array
reader, still runs at time 0: a whole-array change term loops natively under static writers, `arrwake.rs`).

Probes: `tests/lrm/ch09/star.sv` (6 rules: time 0, change, array/real/packed struct/enum, function reads, assigned first,
reads nothing, hierarchical and package), and `seq.sv` `9.2.2.2.2-general`; all pass in both engines.

### Native fixes the change exposed

- `stat.rs` (cluster fast-branch tests): a Level unit (explicit change-event process) inside a guarded fast branch added no X
  test for what it reads, but its wrapper runs the unit's fast body, which writes value planes only. A pass with an unknown bit
  in a read variable left the output's unknown plane stale (`xspec_xchg`: `y` printed 0 instead of X, four-state, plain native,
  no tiers). It now adds the unit's tests like any dual unit. A latent bug of `always @(a or b)`, reached by every `always @*`.
- `stat.rs` Level wrapper: a blocking write of the body to one of its own terms (`always @* n++`) is no event; the memo takes
  the new value after the body (`always @* begin y = a + 1; n++; end` reran for ever natively: DIDNOTCONVERGE). `hier.rs` /
  `design.rs`: the kernel re-arm of a `no_time0` process subscribes without the start-of-run snapshot check (the interpreter
  already did), else the same block beside any event-driven array reader looped (50M activations). Probe
  `9.4.2.2-star-self-write`. The `proc.sv` expectations `implicit-event-star` (n == 3) and `-no-written` (n == 2) counted the
  Verilator time-0 run; LRM says 2 and 1.
- `tiers_hot.rs`: a cluster holding a level-memo wrapper no longer gets a straight (hot) twin (`CARC_TIER_MEMO=1` at generation
  time lifts it); the twin left the same stale unknown plane. Four-state tier flow only (the two-state default has no tiers).
  The twin is the part to fix properly (tier S calling the wrapper needs the cold outputs' unknown plane written).
- Tests: `tiers.rs` fixtures keep `--legacy-star-init` (they are built on combinational `always @*` clusters) and a new
  `lrm_default_star_blocks_match_the_interpreter` runs `xspec_xchg` at the LRM default in three tier regions;
  `static_path::units_with_loops_are_structured_loops` expects 3 scan starts instead of 4 (the `sel_*` block, scalars only,
  is now a Level unit and takes no scan); `carc-elab` fixture `iface_basic.sv` uses `always_comb` (its golden relied on the
  time-0 run of `always @*`).

### Harness

`tools/bench/rtlmeter_carc.py`: `--legacy-star-init` goes with `--legacy-change-init` (OpenPiton by default, `LEGACY_CHANGE_INIT=all`
for every config); the interpreter build names `--no-legacy-star-init`; `check()` no longer raises `IndexError` when the verdict is
"differs" with no undocumented line. `hello` at the LRM default (`NATIVE_ONLY=1 RTLMETER_COMPAT=0`), native: XuanTie-E902,
Servant:serv, HummingbirdV2-E203, VeeR-EL2, VeeR-EH1 all "stdout identical to Verilator"; OpenPiton:1x1 identical (with the
legacy switch, as before). No other design needed the switch for `hello`. (EL2 and EH1 have no `always @*` at all.)

### Cost: default vs `--legacy-star-init` (native, wall seconds of the run, loaded host, same build flags)

| design / test | default (LRM) | `--legacy-star-init` |
|---|---|---|
| HummingbirdV2-E203 dhry (39 `always @*`) | 9.54 s, repeat 9.5 s | 3.60 s, repeat 3.6 s |
| HummingbirdV2-E203 cmark | 6.49 s | 3.09 s |
| XuanTie-E902 cmark (5 `always @*`) | 112.3 s | 113.0 s |

Both runs reproduce, so E203 is 2.1x to 2.6x slower at the LRM default: a star block is a guarded Level unit (memo compare of
its terms, no Verilator-style inlined combinational body, no scan/cluster fusion) instead of a combinational unit. Designs with
few star blocks see no change. A cheaper LRM-exact form needs a combinational unit that is skipped at time 0 until an input
moves; not attempted here. E203-class designs that need speed should pass `--legacy-star-init` (the harness knob is
`LEGACY_CHANGE_INIT=all`).

## Not done

- 9.2.2.2.2 for an `always @*` that reads an unpacked array (still runs at time 0, see above) and for a tier-S twin over level
  units (refused, see above).
- Speed of LRM-default `always @*` (above).

- 6.6.4.2 charge decay (trireg): needs a per-net timer plus the third delay of the net declaration in both engines and
  the strength resolution; larger than this lane. Row stays `fail`.
