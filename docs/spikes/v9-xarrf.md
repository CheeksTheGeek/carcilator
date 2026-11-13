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

## 5. After the counter initialiser: the model boots in lockstep, then stalls (not solved)

With `cnt` initialised (model b3/b4: both testbench copies, LRM default, `+probe +bound=N`): the AST supplies go good, `rst_por_aon_n`/`rst_lc_n` release, the power manager walks
`OtpInit` (clock 2000-10000) -> `RomCheckDone` (12000) -> `Active` (clock ~74000), rom_ctrl reports `done = good = mubi4 True`, Ibex leaves reset at `pc = 0x8080` and the first
SW line is printed **at tick 765 125, the tick Verilator prints it**: `765125: SW test transitioned to SwTestStatusInBootRom.` Verilator's next line is `945135 ... InTest` (18 000
clocks later); this model never prints it (1.3 M ticks in the 52 s probe run; the b3 model run to 1 M clocks, `pc` still circling in `0x96xx..0xaexx`). Hello, aes and sha therefore do **not**
run to the end: the brief's item 4 is not obtained.

What the census of that stall shows (b4: `CARC_XCENSUS=1`, 389 644 evaluations, 52 371 variables X in every one of them):

* the **register files** of the always-on and system blocks never leave X: rstmgr (`reset_info_*_qs`, `sw_rst_*`, `err_code_*`), pwrmgr (`intr_*`, `control_*`, `reset_en_*`), alert_handler
  (5 950, nearly all `u_reg_wrap`), pinmux, plic, spi_device, flash_ctrl, entropy_src, csrng, ... ; their `qs` values are what the ROM reads, so Ibex loads X (`reset_info` decides
  the boot path of the test ROM);
* pwrmgr's slow FSM `u_slow_fsm.state_q` (a plain `PRIM_FLOP_A` flop under `SIMULATION`) is X for the whole run although `state_d` is known (the `case` on X takes `default`): the flop
  never executed either its reset or its clocked assignment; the slow handshake outputs (`slow_req_pwrup`, `slow_ack_pwrdn`, ...) are X with it;
* the fast FSM, the `rstmgr` resets and the clocks are known from clock ~2000.

Hypotheses, in the order to test them (none verified; each needs a probe build, which this lane did not repeat: it had already spent its four OpenTitan builds):

1. an asynchronous reset asserted **at time 0** (X -> 0 on a net derived from `cnt`/`vcc_supp`) not seen as `negedge` by the flops. **Tested and not an engine defect in the plain forms**: reducer
   `xspec_async_reset_t0` (reset from a net of a known 0, from an initial block, a 1 -> 0 -> 1 pulse, and X -> 1 that is never a reset): native equals the interpreter and the end state
   equals iverilog's (`t=15 a=0111 b=0111 c=0111 d=xxxx`; only the instant at which the time-0 reset is applied differs: ours by t=1, iverilog's by t=15). A flop whose reset rises from X
   without ever falling stays X, in iverilog too (LRM 9.4.2);
2. `clk_aon` (the Verilator top's divider) toggles in the model but the slow domain's `negedge rst_slow_ni` falls before any `clk_slow` edge, same class as 1;
3. further testbench defects of the `cnt` kind (no reset, no initial value) in the AST simulation model (`ast.sv`); a text search of `always_ff` without reset in the Verilator top finds only `cnt`.

Probe to add (testbench copy, no engine change): `always @(negedge u_dut.top_earlgrey.u_pwrmgr_aon.u_slow_fsm.rst_ni)` / `posedge ...clk_i` displays with `$time`, the same on `u_rstmgr_aon.rst_ni`, and a
`$display` of `u_dut.cnt` at 0, 50, 500 ticks.
## 6. Verification, builds, what is kept

* `cargo fmt --all --check`, `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings`: clean.
* `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native` in full (75 test binaries): all pass but one, `wide_constant_arguments_are_bound_into_a_copy_of_the_function` (v9-opx): its premise (the 6434-bit
  `ariane_cfg_t` argument is only static with the constant-argument copies) is now false, because a wide four-state parameter is a `BitVec` parameter; the test now also asserts that without the copies
  alone the unit stays static and keeps the old red state with both switches (`CARC_NO_CONSTARG=1 CARC_NO_WQ_ARG=1`); passes. `-p carc-schedule` in full: 12 binaries ok.
* OpenTitan harness builds: four (b1 census only, b2 probes + census, b3 probes with the counter fix, b4 the same with census and rom/kmac probes) against the budget of two: b1 was a wasted build
  (no probes, killed by the 120 s bound before the census dumps), b4 was spent on the stall census. The model dir kept: `/mnt/bulk/carc-bench/v9-xarrf/b3/OpenTitan/default/nat/Vsim` (both testbench
  copies, LRM default, no census; `+probe +bound=<clocks>` for the boot probes, stock behaviour without them).
* The 4 AST ADC `real` units are the only forced-dynamic units left in OpenTitan; the next generator item there is `real` values in the static path (not four-state arrays).
