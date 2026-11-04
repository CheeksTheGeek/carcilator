# v8-gaps2: the OpenTitan generator gaps outside native arrays

Branch `lane/v8-gaps2` from integ/v31. The v31 OpenTitan build forced 625 units dynamic (7 019 with the closure) where the
schedule alone makes 12 of 228 274 dynamic. This lane closes the gaps that are not "native arrays of wide/struct elements".
Every rule has an A/B switch (generation time) that restores the old refusal; exact four-state semantics are unchanged.

| # | gap (message) | cause | fix | A/B switch | test (`tests/gaps2.rs`) |
|---|---|---|---|---|---|
| 1 | "four-state value in the static path" (`reg_rdata_next` of alert_handler, pinmux, rv_plic; `reg_busy_sel`) | `unique case (1'b1) addr_hit[i]`: `addr_hit` (202 bits, two-state in CIR) is cast to a 202-bit four-state value for the comparison; the two-plane (`Q`) emitter only holds four-state values of at most 128 bits | the cast of a two-state wide value to a four-state wide value gets no local (`known_wide_src`); a bit/part select of it is taken from the limbs (`w_get`) as a `Q` with a zero unknown plane, X outside the value (`fast/quad.rs`) | `CARC_NO_WIDE_K4=1` | `reg_rdata_case_over_wide_hit_vector_is_static` |
| 2 | (superseded by v8-natarr's `store_w`, kept as test only) "non-blocking write to a dynamic part of an array element" (aes `key_init_q`, kmac `sw_key_data_reg`) | wide-element arrays queued (position, value, mask) only for constant part offsets | the offset may be a run-time `Option<i64>`: value and mask are placed by `w_ins` (clips at the element edge) | `CARC_NO_DYN_PART_NBA=1` | `nba_to_dynamic_part_of_wide_array_element_is_static` |
| 3 | "value of width 320/384", "wide operation Inside(17 values)" (lc_ctrl) | `case_cond` and `Op::Inside` only handled values of at most 128 bits | wide equality and unsigned ranges in `case_cond` (limb arrays), wide `Inside` in `emit_wide` | `CARC_NO_WIDE_CASE=1` | `case_and_inside_over_wide_values_are_static` |
| 4 | "is not a native field (cause: parameter)" (kmac `AppCfg`) | `param_array` only built `const` tables of elements of at most 128 bits | tables of `[u64; K]` elements (and the wide read of a `PArr` root) | `CARC_NO_WIDE_PARAM_ARRAY=1` | `parameter_array_of_wide_structs_is_static` |
| 5 | (also done by v8-natarr; merged to its version) "local unpacked array of this element type" (aes/csrng `key_full_d`, otp `req_arb.data_i`) | the temporary of a conditional between two arrays is a local array; locals were limited to elements of at most 128 bits | local arrays of `[u64; K]` elements, wide element store/read (blocking) | `CARC_NO_WIDE_LARR=1` | `local_array_of_wide_elements_is_static` |

Not done: `real` in the static path (4 units of the AST ADC); see the measurements section for what they still cost.

## Measurements (OpenTitan hello, `CARC_NATIVE_LOG` gen-only census and a full build)

Replanning rounds of the build log (`schedule has ... N of 228274 dynamic, M forced dynamic`), last round:

| build | dynamic | forced dynamic |
|---|---|---|
| integ/v31 (ot-v31-gaps.txt) | 7 019 | 625 |
| + fix 1 (four-state `reg_rdata_next`) | 7 013 | 616 |
| all five rules | **94** | 82 |

The 94 are the schedule's 12, the 4 `real` units of the AST ADC (forced) and 78 `usbdev.hw2reg` writers that the
generator forces dynamic because a dynamic unit also writes the variable (the schedule marks two always_comb units
`Conflict(SingleWriterViolation)`: loops over fields of an array of structs have interleaved bit hulls). The wide-array
gaps that the brief assigned to v8-natarr were not the cause of the remaining weight: they were forced by the units fixed here
(the NATARR retry gave up when `key_full_d`, `key_init_q`, `AppCfg`, `req_arb.data_i` could not be emitted).

Hello, one CPU, stdout identical to `vl.out` (lines starting `- ` ignored):

| | Verilator | v31 | v8-gaps2 |
|---|---|---|---|
| task-clock | 12.3 s | 36.4 s | **7.06 s** |
| instructions | 78 G | 298 G | **54.7 G** |
| threads (event-driven) | 0 | 7 068 | 143 |
| activations | 0 | 38.2 M | 0.44 M |
| static evals | 307 720 | 311 k | 307 759 |

Other designs (outputs identical to the v31 build; instructions unchanged because they never hit these gaps):
C906 memcpy 15.108 G (v31 15.104 G), EL2 dhry 5.406 G (v31 5.398 G); E902 cmark and E906 cmark outputs equal the v28 build's
(13.60 G / 38.4 G instructions).

Left: `real` in the static path; the usbdev/aes `hw2reg` mixed writers (a driver-analysis change: strided bit sets in
`carc-analyze::drivers`, or letting a static and a dynamic unit write disjoint bits of one variable).

## After merging integ/v32 (v8-natarr)

natarr's dynamic-part NBA (`store_w`) and wide local arrays replaced rules 2 and 5 here at the merge (their versions kept, the
`CARC_NO_DYN_PART_NBA` / `CARC_NO_WIDE_LARR` switches are gone; the tests stay as regression tests). Rules 1, 3 and 4 are
what lane v8-gaps2 adds on top. The merged build: still 94 dynamic / 82 forced (4 `real`, 78 `usbdev.hw2reg`, schedule's 12),
hello **7.07 s, 45.7 G instructions**, stdout identical to `vl.out`, threads=143, activations=435 403, static_evals=307 759
(v31: 36.4 s / 298 G; Verilator 12.3 s / 78 G).
