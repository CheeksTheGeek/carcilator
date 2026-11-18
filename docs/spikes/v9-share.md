# v9-share: one body per module for replicated instances -- measured, the share is small (5-12 % of executed bytes, upper bound); nothing implemented

Lane v9-share (2026-11-17), base 9bfd8f4e. CPU 7 (23 idle), CPUs 4-7,20-23. Vortex mini built once by the harness flow (`tools/bench/rtlmeter_carc.py Vortex:mini`,
`NATIVE_ONLY=1 RTLMETER_COMPAT=0 ONLY_TESTS=saxpy`, `SELF_PROFILE_TRAIN=hello`); **build log: `self-profile: instrumented build 77.8s, training 0.4s (5 profile file(s)), merge+profile build 80.2s`**.
BlackParrot 1x1 (cmark) and EH2 (dhry_mt) are existing trained models of other lanes (their logs: `self-profile ... 4 profile file(s)`), copied, not rebuilt.

## 1. Method (`tools/bench/v9/dupbytes.py DATA BINARY K`)

Executed bytes come from LBR (`perf record -j any,u -e ex_ret_brn_tkn:u -c 10007`, `CARC_NO_HUGE_TEXT=1`, `setarch -R`; the v9-eh2 method). `objdump -d` of the binary; every instruction is
normalised (displacements, immediates, branch targets erased; mnemonic and registers kept), then
1. whole functions with identical normalised bodies (what a per-module function shared by instances would look like at function level), and
2. every window of K consecutive normalised instructions starting at an executed instruction: executed bytes covered by a window that occurs at least twice anywhere in the text ("in dup windows"), and the bytes that
   would disappear if each such window existed once ("savable").
This is an **upper bound** of per-module sharing: windows also match compiler idioms between different modules (plane arithmetic, xflip calls), and it ignores the cost of the call, the base
register and the per-instance bitmap offsets that a shared body needs. Registers are kept, so a copy differing only in register allocation is missed (a lower bound the other way).

## 2. Result (executed bytes; K = 24 instructions ~ 100 bytes, the smallest body worth a call)

| design | executed KB | whole identical functions | in dup windows K=24 | **savable K=24** | savable K=48 | savable K=10 |
|---|---:|---:|---:|---:|---:|---:|
| Vortex mini saxpy | 1044 | 0.4 % (5 KB) | 18.4 % (192 KB, visit share 12.1 %) | **12.5 % (131 KB)** | 5.8 % | 27.7 % (idioms) |
| BlackParrot 1x1 cmark | 1451 | 0.0 % | 8.0 % | **5.3 % (77 KB)** | 2.1 % | |
| EH2 dhry_mt | 1303 | 0.0 % | 13.0 % | **9.8 % (127 KB)** | 6.7 % | |

Vortex by class (executed KB, K=24 dup share): `dw` 317 (7 %), `u*_s` 260 (33 %: 85 KB), `dc*_x` 141 (15 %), `cra` 94 (26 %), `crun` 50 (10 %), `ccm` 34, `dc` 22, `u*_f` 16 (89 %, but 16 KB).
Hot code is dominated by `dw` (clusters with the units inlined and fused with marks and compares): there is almost nothing to share (7 %). The one class with a sizeable repeat is `u*_s`
(7 978 small functions, 33 B executed each): exactly the bodies the existing `sshare`/`shs` pass shares and `SHS_UNSHARE_K` deliberately leaves unshared, because sharing them all measured **+7.4 % cycles, +9 % ic_fill** on
Vortex (v9-bpfoot section 3: `CARC_SHS_UNSHARE_K=0`, 63.10 vs 58.76 G). No whole function repeats (0-0.4 %): the per-instance state offsets are in the body (v9-sshare section 1; the offsets
differ in every copy), and the fast path has no per-module function at all (v9-perdef section 3: units are inline blocks of the cluster).

## 3. Verilator

Its `obj_dir` for Vortex mini (239 files, text 1.68 MB against our 10.0 MB): only interface classes (`Vsim_VX_mem_bus_if__D4_T2`, `VX_execute_if__N4`, ...) are separate classes shared by their instances;
the logic modules are inlined into the root and the functions are named per instance path (`_nba_comb__TOP__tb__DOT__dut__DOT__clusters__BRA...`). **Verilator does not share per-module logic bodies;**
its smaller footprint is smaller code per unit of logic (two-state, no X planes), not sharing (also v9-perdef section 3 item 4).

## 4. Verdict

Per the brief (item 2: "if the share is small, report the numbers and hand back -- do not force it"): the share of hot bytes that is duplicated modulo state offsets is at most 12.5 % (Vortex), 9.8 % (EH2), 5.3 % (BP)
at a body size where a call pays, below the 15 % threshold, and that bound is optimistic (idiom matches, no call/base/offset cost). The only sizeable pocket (`u*_s`) is the measured-negative
unshare knob; the fast clusters share 7 %. The v9-perdef oracle (per-instance layout + per-definition bodies, BP: executed footprint unchanged, +3 % cycles, +5-8 % fills) agrees. No code change; the
measurement script is committed as `tools/bench/v9/dupbytes.py` (about 40 s per binary at K=24).
