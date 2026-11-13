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

* `Root::QLElem` (element of a four-state local array; `CARC_NO_QLARR_ELEM=1`): read (`place_q`, `elem_q`), write (`store_qla_src`), part selects, wide
  elements (`[u64; 2K]` limbs, BitVec above the typed limit), out-of-range positions read X and drop writes (LRM 7.4.6, 11.5.1). Four-state body only; the fast body keeps
  refusing (the unit then has only its four-state body).
* Array function arguments of four-state elements (`CARC_NO_QLARR_ARG=1`): the callee takes `&[T; N]` of the two-plane elements; actuals are a local array, a native
  two-plane array (the storage type is `qf_phys`) or a constant aggregate (`aggq`).
* Parameter arrays of four-state elements (`param_array_q`, `CARC_NO_QPARAM_ARR=1`): a `const` table in the two-plane layout (X and Z bits included), read like a local array.
* Wide four-state locals (`CARC_NO_WIDE_QL=1`): 129..1024 bits are `Qn` locals whose reads and writes now take the four-state path (`wide_ql_place`); above 1024 bits
  `Root::WLocal`, a `BitVec` local (`CARC_NO_WQ_ARG=1`), and the same for function parameters and results (by value `BitVec`, outputs `&mut BitVec`).
* Elements of arrays wider than the typed limit selected by a narrow window (`CARC_NO_WIDE_ARR_SEL=1`).
* Instruments: `CARC_NATIVE_LOG_BODY=<unit>` (Debug of a failing unit's body), "four-state array .. stays out of the native fields" lines.

Reducers (`crates/carc-codegen-native/tests/xspec.rs`, `tests/sv/xarr_*.sv`; `CARC_XB_CHECK=1`; native == interpreter; static >= two-state, dynamic <= two-state):
`xarr_local` (2/2 static/dynamic, 1/3 with the switch), `xarr_funcarg` (5/2, 1/6), `xarr_param` (6/2 against two-state 5/3, 3/5), `xarr_widelocal`
(5/2, 4/3 and 3/4 with the switches) and `xarr_wide`; `xarr_rules_are_red_with_their_off_switches` runs each reducer with its switch and demands fewer static or more dynamic units.

## 3. OpenTitan (gen-only, LRM default)

`CARC_GEN_ONLY=1` of OpenTitan, LRM default, same harness config as v9-bench (`OpenTitan:default`), final plan (the plan the model is built from):

| | static units | dynamic units | forced dynamic | forced by |
|---|---:|---:|---:|---|
| base (fd89a547) | 181 009 | 7 921 | 383 | 120 array args, 59 local-array elements, 34 wide-element selects, 28 wide locals, 18 wide function values, 6 parameter arrays, + 113 TL-UL arrays |
| this lane | 188 866 | 10 | 4 | the AST ADC model's `real` values (`unit_failed`: "real value in the static path"; a different class) |

The OpenTitan harness build (testbench copies, LRM default): 188 866 static / 10 dynamic units; build 1 030 s wall (4 CPUs), 4.8 GB peak.
The designs of the brief's check list generate **byte-identical crates** with the base binary and with this one (E902 default, BlackParrot 1x1, EL2 default with the
TRST-pulse testbench, EH1 hiperf with the TRST-pulse testbench; same static/dynamic counts: 13 501/6, 55 371/20, 17 164/4, 16 883/2): none of the new forms occurs in them, so
E902 cmark and EL2 dhry run the same machine code and there is nothing to measure (an identical binary has identical instructions). No unit count there improves either:
the shapes only occur in OpenTitan among the benches (aes, kmac, keymgr, otbn, TL-UL crossbars).

## 4. The next boot X trap (after the aon divider of v9-otdyn)

Method: a second testbench copy `tools/bench/v9/OT_chip_sim_tb_probe.sv` with `$display` probes of the boot path (`+probe`, `+bound=N`), a model built with
`CARC_XCENSUS=1` (the X-present bitmap sampled after every evaluation; the model dumps every variable's samples at exit), bounded at 125 000 clocks (hello ends at 102 709 under
Verilator). Probes from the first sample after the reset pulse (clock 2000) to the last: `clk_aon=0`, `rst_por_aon_n=00` (rstmgr's power-on reset never released),
`rst_sys_n=00`, `clk_main=0`, `pwr_state=000000110111` (pwrmgr stuck in its first state), `rom_done=1001 1001` (mubi4 False: rom_ctrl never done), `pc_if=0`. 53 699 variables
are X for the whole run; their roots are the AST's `vcc_pok`, `vcc_pok_h`, `vcaon_pok`, `vcaon_pok_h` (and with them every `rst_*_clk_n`, `clk_*_en`, `usb_ref_val`) and, one level up,
`u_dut.vcc_supp` and **`u_dut.cnt`**.

Cause (genuine LRM behaviour of the testbench RTL, not an engine bug): `chip_earlgrey_verilator.sv` has

```
  logic [3:0] cnt;
  always_ff @(posedge clk_aon) if (cnt < 4'hf) cnt <= cnt + 1'b1;     // no reset, no initial value
  assign vcc_supp = cnt < 4'h4 ? 1'b0 : cnt < 4'h8 ? 1'b1 : cnt < 4'hc ? 1'b0 : 1'b1;   // fake POR
```

`cnt` starts X (LRM 6.8), `cnt < 4'hf` is X and the `if` takes its else branch (12.4), so `cnt` is never written, `vcc_supp` is X for ever and the AST never reports its supplies
good. Verilator's two-state start (zero) makes the counter count. Same class as the divider of v9-otdyn and the VeeR TRST wire: the testbench copy
(`OT_chip_earlgrey_verilator.sv`, FILE_SUBST) declares `logic [3:0] cnt = 4'h0;`, which is Verilator's start value written down. RTLMeter sources are untouched.

