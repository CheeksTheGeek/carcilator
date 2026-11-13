# v9-xarrf: four-state unpacked arrays as native fields, then OpenTitan's next boot X trap

Lane `v9-xarrf` (2026-11-12), base fd89a547. CPUs 28-31, count-based metrics only.

## 1. What forced OpenTitan's units dynamic, and what removes it

`CARC_GEN_ONLY=1` of OpenTitan at the LRM default (`tools/bench/rtlmeter_carc.py`, `CARC_NATIVE_LOG=1`), base binary, final plan:
**181 009 static / 7 921 dynamic units, 383 forced dynamic** (7 214 `FeedsDynamic`, 315 `ReadsDynamic`). The forcing reasons of the emitter
(`unit_failed`) of the first emission pass, counted from `native.build.log` ("static unit .. cannot be emitted"):

| n | reason | what it is |
|---:|---|---|
| 120 | local unpacked array of this element type | function array arguments of four-state elements (aes `aes_mvm`) |
| 59 | element of a four-state local array | `resolve` refused any element access of a four-state local array (prim_arbiter_ppc, sha2 multimode, otbn alu, ibex) |
| 34 | element of an array wider than the typed limit | `place_q` refused elements wider than `QMAX` (1024 bits: kmac keccak, 1600-bit rows) though the select is narrow |
| 28 | four-state value in the static path (N bits) | **a four-state local or place of 129..1024 bits** went to the two-state wide path (`wide_op`), which refuses four-state values |
| 18 | four-state parameter or result wider than the typed limit | keccak functions over a 1600-bit state |
| 5 | variable is not a native field (cause: parameter) | parameter arrays of four-state elements (kmac `AppCfg`, spi_tpm `TpmReturnByHwAddr`) |
| 113 | variable is not a native field (cause: unpacked array of four-state elements) | **a consequence, not a cause**: TL-UL crossbar arrays have wide (> 64 bit) elements, which are native only when no event-driven unit touches them (`quad_native_set`); the dynamic closure of the 270 above touches them, they leave, and the units that use them become forced in the next round |

The brief's claim that four-state unpacked arrays are not native fields is true only for that round-2 class: four-state arrays already are native two-plane
fields (`quad_native_set`, `nat_array`). What was missing was the four-state body's access to *local* arrays, array *arguments*, parameter arrays,
wide locals and wide function values. Round 2 disappears once round 1 does.

## 2. Changes (all default-on, each with an off switch, in `fast.rs`, `fast/quad.rs`, `fast/wide.rs`)

* `Root::QLA` (element of a four-state local array; `CARC_NO_QLARR_ELEM=1`): read (`place_q`, `elem_q`), write (`store_qla_src`), part selects, wide
  elements (`[u64; 2K]` limbs, BitVec above the typed limit), out-of-range positions read X and drop writes (LRM 7.4.6, 11.5.1). Four-state body only; the fast body keeps
  refusing (the unit then has only its four-state body).
* Array function arguments of four-state elements (`CARC_NO_QLARR_ARG=1`): the callee takes `&[T; N]` of the two-plane elements; actuals are a local array, a native
  two-plane array (the storage type is `qf_phys`) or a constant aggregate (`aggq`).
* Parameter arrays of four-state elements (`param_array_q`, `CARC_NO_QPARAM_ARR=1`): a `const` table in the two-plane layout (X and Z bits included), read like a local array.
* Wide four-state locals (`CARC_NO_WIDE_QL=1`): 129..1024 bits are `Qn` locals whose reads and writes now take the four-state path (`wide_ql_place`); above 1024 bits
  `Root::WQL`, a `BitVec` local (`CARC_NO_WQ_ARG=1`), and the same for function parameters and results (by value `BitVec`, outputs `&mut BitVec`).
* Elements of arrays wider than the typed limit selected by a narrow window (`CARC_NO_WIDE_ARR_SEL=1`).
* Instruments: `CARC_NATIVE_LOG_BODY=<unit>` (Debug of a failing unit's body), "four-state array .. stays out of the native fields" lines.

Reducers (`crates/carc-codegen-native/tests/xspec.rs`, `tests/sv/xarr_*.sv`; `CARC_XB_CHECK=1`; native == interpreter; static >= two-state, dynamic <= two-state):
`xarr_local` (2/2 static/dynamic, 1/3 with the switch), `xarr_funcarg` (5/2, 1/6), `xarr_param` (6/2 against two-state 5/3, 3/5), `xarr_widelocal`
(5/2, 4/3 and 3/4 with the switches) and `xarr_wide`; `xarr_rules_are_red_with_their_off_switches` runs each reducer with its switch and demands fewer static or more dynamic units.

## 3. OpenTitan (gen-only, LRM default)

