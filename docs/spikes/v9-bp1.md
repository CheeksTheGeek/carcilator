# v9-bp1: BlackParrot 1x1 per-cycle speed at the LRM default: the array ticks (cycles -4.3 % cmark, -5.0 % dhry)

Lane v9-bp1 (2026-11-16), branch `lane/v9-bp1` from main 37cd25c2. CPUs 8-11,24-27 (measurements on CPU 11, 27 idle), scratch `/mnt/ssd/carc-lanes/v9-bp1` (deleted at hand-back).
Workload: RTLMeter BlackParrot 1x1 `cmark +iterations=1` (460 535 simulated cycles) and `dhry +iterations=400`, `+verilator+quiet +init_mem=prog.mem`, LRM default (four-state), harness command line
(`rtlmeter_carc.py BlackParrot:1x1`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`, `--comb-nba-blocking`), Verilator = RTLMeter's `Vsim` (5.053). Numbers are `perf stat` `cycles:u` etc., **min / median of N interleaved
runs on CPU 11**; stdout (lines starting `- ` and the `$finish` line dropped) is identical to Verilator's in every row. Harness builds of BlackParrot 1x1: **3 of 4** (base, array ticks, + state on huge pages);
generator-only runs and the EL2 / E902 builds are not counted.

## 0. Result

| | base 37cd25c2 | this lane | change | Verilator |
|---|---:|---:|---:|---:|
| cmark 1: cycles G, min / median of 7 | 35.522 / 35.750 | **34.002 / 34.263** | **-4.3 % / -4.2 %** | 13.890 / 13.940 |
| cmark 1: cycles / Verilator | 2.557x / 2.565x | **2.448x / 2.458x** | | |
| cmark 1: instructions G | 60.870 | 59.818 | -1.7 % | 40.586 |
| cmark 1: branch misses M | 251 | 224 | -11 % | 15 |
| cmark 1: indirect-branch misses M (`ex_ret_brn_ind_misp`) | 57 | 27 | -53 % | |
| cmark 1: `ic_cache_fill_sys` G (code fetched beyond L2) | 1.315 | 1.284 | -2.4 % | 0.001 |
| cmark 1: L1 dTLB misses M | 74.6 | 30.2 | -60 % | 0.2 |
| dhry 400: cycles G, min / median of 5 | 20.463 / 20.679 | **19.578 / 19.637** | **-4.3 % / -5.0 %** | 7.052 / 7.121 |
| dhry 400: cycles / Verilator | 2.902x / 2.904x | **2.776x / 2.758x** | | |
| dhry 400: instructions G / branch misses M | 30.913 / 175 | 30.362 / 159 | -1.8 % / -9 % | 20.362 / 11 |

Two changes, both default on:

1. **The array tick of a four-state body (`xat<N>`)** is the counter inline, one tick per array and unit, and for a shared body the unit's own wrapper makes the tick (section 3). Alone (same binary with the
   state change switched off at run time, `CARC_NO_HUGE_STATE=1`): cmark **-3.7 % / -3.5 %** cycles (34.215 / 34.507 G), dhry -4.0 % / -5.0 %. `CARC_NO_XAT_INLINE=1` (generation time) restores the old form.
2. **The simulation state on huge pages** (section 4): cmark -0.6 % / -0.7 % (34.002 against 34.215 G), dhry within noise. `CARC_NO_HUGE_STATE=1` (run time or generation time) leaves it out.

Other designs, same binaries (harness builds, base against this lane; stdout equal to the base and to Verilator): E902 cmark `+iterations=2` 10.447 / 10.507 -> **10.341 / 10.388 G** (-1.0 % / -1.1 %,
instructions -0.67 %); VeeR-EL2 dhry 300 (`EL2_tb_top.sv`) instructions 8.7023 G both (its generated text differs in one array tick that dhry never runs and in the spawn closure of `main`: the state of EL2 is
under 8 MiB and is not advised), cycles 3.158 -> 3.189 G (+1.0 %, +0.8 % median: layout noise at identical instruction counts).

## 1. Where BlackParrot 1x1's cycles go today (base, cmark 1)

Ratio today: **2.56x cmark, 2.90x dhry** Verilator's cycles (the 3.4x / 3.8x of the 11-14 sweep is CPU time of the whole harness run, startup and the reference's own overheads included; `cycles:u` of the
simulation is what the earlier lanes' spikes use too). Instructions 1.50x, IPC 1.67 against 2.92.

| counter (cmark 1) | ours | Verilator |
|---|---:|---:|
| cycles G / instructions G | 35.7 / 60.87 | 13.8 / 40.59 |
| top-down: retiring / frontend (latency / bandwidth) / bad speculation / backend % of slots | 26.8 / 59.5 (39.6 / 19.9) / 5.0 / 7.7 | 49.2 / 35.5 (11.3 / 24.2) / 1.3 / 13.8 |
| branch misses M (indirect) | 265 (57) | 22 (0) |
| decoder redirects (`bp_de_redirect`) M | 227 | 3.9 |
| L1i misses G / op-cache misses G | 6.43 / 8.05 | 3.87 / 4.24 |
| `ic_cache_fill_sys` (code from L3 or beyond) G | 1.38 | 0.002 |
| L1 dTLB misses M / iTLB misses (text is on huge pages since v8-xlive) | 74.8 / 752 | 0.2 / 50 000 |
| text / `size` | 14.3 MB on THP / 16.5 MB | 1.7 MB |

Cycles by symbol class (`perf record -e cycles:u -c 1000003`, 36 089 samples) and the IPC inside each class (instruction samples at 2 000 003):

| class | cycles % | instructions % | IPC |
|---|---:|---:|---:|
| `dw<w>` (the dirty walk with the clusters `dc<N>` inlined) | 37.6 | 39.9 | 1.79 |
| `shs<K>` (shared four-state bodies) | 12.6 | 15.4 | 2.06 |
| `crun<N>` (clocked arms) | 12.2 | 7.8 | **1.08** |
| `dc<N>_x` (guarded slow sequences) | 7.9 | 8.0 | 1.71 |
| `dc<N>` (clusters not inlined) | 6.4 | 6.6 | 1.73 |
| `u_s` (unshared four-state bodies) | 3.0 | 3.2 | 1.83 |
| `xat<N>` (array ticks) | **2.7** | 1.6 | **1.01** |
| `u_f`, `cra`, `ccm` | 2.2, 2.0, 1.8 | 2.2, 1.5, 0.8 | 1.71, 1.25, **0.79** |
| `xflip` | 1.7 | 0.9 | 0.85 |
| `static_eval`, testbench processes, kernel, other | about 8 | | |

Who runs the slow path (call-graph samples, DWARF unwinding, 7 298 samples): of the 12.1 % in `shs`, 4.7 points are called from `dc_x`, 4.6 from `dw` (clusters with an inline slow branch), 1.9 from `crun`; `xat` 2.7 %
is 1.55 points under `crun`, 0.9 under `dc_x`. Dead code is not a lever: of 20 168 static units 523 (2.6 %) have no live reader. The kernel, the testbench processes and `static_eval` are about 5 %.

By the earlier spikes (v9-xdcx, v9-bpx, v9-noop, v9-text), none of which this lane repeated: the persistent X is real (85-94 % of the slow runs read X bits), 26.5 % of the cluster runs change nothing (21 % are real input
changes that the cluster's logic masks), the per-cycle code footprint is 1.4x Verilator's and the extra code comes from the L3.

## 2. The cost chosen: tiny out-of-line functions called through tables on the slow path

The profile above is flat: no class is above 40 %, no single `shs` above 1.7 %, no source construct above 1 % of the instructions (v9-dwshape). What the *IPC column* shows is two classes that retire a fraction of the
instructions they take cycles for: `crun` (arms, 1.08) and **`xat` (1.01, 2.7 % of the cycles for 1.6 % of the instructions)**. `xat<N>` is the entry of a four-state body that reads an unpacked array whose X-present
bit is set: it counts the entry and rescans the array every `len` entries (v8-xarr). BlackParrot has 272 such arrays (register files, the 8-way cache data RAMs, the TLBs); the profile is flat over 132 `xat` functions
(none above 0.09 %). What it costs:

* it was `#[inline(never)]`: a call and a return for three instructions of counting; 132 distinct hot functions of 128-byte-aligned text;
* in the 10 659 shared bodies (`shs`, sshare) it was a callee in the unit's table (`static C: [fn(&mut D0); N]`, `(sh_c[i])(s)`): an **indirect call** at the head of the body. 8.5 % of the 57 M indirect misses,
  and every shared body that ticked held two callee entries (`[xat14144, xat14144]`: the unit reads the array twice, so it counted twice);
* the shared bodies were keyed by their callees' number, so units that tick different arrays could not share.

## 3. The change

`fast.rs::xarr_helpers`, `stat.rs`, `sshare.rs` (`CARC_NO_XAT_INLINE=1` at generation time restores the old form):

* `xat<v>(s)` is `#[inline(always)]`: test the array's X-present bit, `s.xa[rank] += 1`, call `xar<v>(s)` (the rescan: reset, `xau`, clear the bit when no element has an unknown bit) every `len.max(8)` entries.
* a unit that reads one array twice gets one tick (`stat.rs`): the counter counts entries of the body, as the comment of the scan says, not reads.
* `sshare::split_ticks`: the `xat<N>(s);` lines that begin a `_s` body are not part of the shared function; the unit's wrapper (`u<d>_<u>_s`, `#[inline(always)]`) makes them before the call, as direct inline code
  (`Norm::pre`). The shared function holds no callee for them (`static C` tables 1 931 -> 250 in the generated BlackParrot, `(sh_c[` uses 126 -> 24), and bodies that differed only in the array they tick are one class.
  The tick is the first statement of the body, so the order of effects is unchanged; the effect of a tick is only when the bit is cleared (never the value), so a body that ticks once instead of twice is exact.

The scan interval is now counted in entries of bodies, not in reads, so an array read twice by every unit is rescanned half as often per read; the rescan only clears a bit that is set although no element has an
unknown bit, never the other way, so the cadence changes how soon the readers go back to their fast bodies, not what they compute (`CARC_XARR_UNSAFE=blind` is the red variant: a rescan that clears without looking).

Effect (BlackParrot 1x1 cmark, xat only): instructions 60.870 -> 59.818 G (-1.7 %), branch misses 251 -> 224 M, indirect misses 57 -> 27 M, cycles -3.7 %. The text: 272 inline copies and 272 `xar`
functions instead of 272 `xat` functions; shared source 6 929 178 -> 6 855 803 bytes (906 shared functions both). The saving is larger than the 1.6 % of instructions of `xat` because the calls were indirect
and the targets cold (IPC 1.0 inside them).

## 4. The state on huge pages

The state (`World`, 12.3 MB for BlackParrot 1x1: `World::new` builds it in a `Box`, `make` moves it, `real_main`'s frame holds it) lives on the 1 GiB stack of the simulation thread, on 4 KB pages: 74.6 M L1 dTLB
misses (1.4 % of the cycles when none is hidden). The generated `main` now starts the thread with `carcilator_rt::hugetext::advise_state(size_of::<World>())` before `real_main`: `madvise(MADV_HUGEPAGE)` on
the stack range below the thread's frame (three states plus 16 MiB, clamped to the stack mapping; states under 8 MiB are left alone). L1 dTLB misses 74.6 M -> 30.2 M, cycles -0.6 % / -0.7 % (the first build had an
unaligned `madvise` start, EINVAL: strace showed it; `the_state_of_a_big_model_asks_for_huge_pages_on_the_simulation_thread` now uses a state size that is not a page multiple). Best effort: no THP, no free huge page,
`enabled=never` leave the stack as it was. `CARC_NO_HUGE_STATE=1`.

## 5. Tests

* `xspec.rs::the_entry_tick_of_an_array_reader_is_inline_and_made_by_the_wrapper_of_a_shared_body` (`tests/sv/xspec_xat_hoist.sv`: four instances of a module whose comb units read a RAM that is partly written
  (X persists), one unit reading the RAM twice, one instance whose RAM is filled at start-up, X written into one word late; shared bodies forced with `CARC_SSHARE_MIN=0 CARC_SSHARE_S_MIN=0`): native equals the
  interpreter with `CARC_XB_CHECK=1` with the change and with `CARC_NO_XAT_INLINE=1`; the source holds tick lines directly before the call of a `shs` function and `pub fn xar`, the switch-off source neither;
  **red** with the switch set for the whole run (no tick made by a wrapper) and with `CARC_XARR_UNSAFE=blind` (the output differs). The 28 existing array reducers (`xarr*`, `wide_four_state_rams_*`, ...) and the
  eight sshare reducers pass.
* `tests/hugetext.rs::the_state_of_a_big_model_asks_for_huge_pages_on_the_simulation_thread` (a state under the minimum is left alone, the run-time switch, the request is accepted on a 1 GiB thread stack when
  the kernel allows `MADV_HUGEPAGE`, a callee frame of the state's size is touched afterwards). It was red before the alignment fix of the range.

## 6. What is left, ranked (cycles of the base cmark run; shares of the *new* profile in brackets)

1. **Front end: 59.5 % of the slots (latency 39.6 %) against 35.5 % (11.3 %).** 1.3 G fetches from the L3 against 0.001 G; the per-cycle footprint is 1.4x Verilator's (v9-text), the L2 is shared with
   175 KB of data lines per simulated cycle. Every item of the lists below is mostly this. Elasticity measured by v9-text: -12 % code L2 misses = -2.4 % cycles, so footprint rules need a large cut to move the total.
2. **The persistent-X slow path: `dc_x` + `shs` + `u_s` + `xflip` about 25 % of the cycles** (shs 11.5, dc_x 7.7, u_s 3.4, xflip 1.6 on the new profile), 32 % of the instructions. Real X (unwritten register files,
   caches, `'x` of the encoders): no static rule is left (v9-xdcx, v9-bpx, v9-xfield); the slow bodies are 2x their two-state text because plane arithmetic costs that.
3. **Cluster runs that change nothing, 26.5 %** (21 % masked real changes; v9-noop): no exact mark rule for the masking; per-step wake tracking is the cluster-size trade (`CARC_CLUSTER` 16: +14 % cycles).
4. **Clocked arms: `crun` 13.0 % of the cycles for 7.8 % of the instructions (IPC 1.03), `cra` 2.5 %, `ccm` 1.9 % (IPC 0.91), `shc` 0.7 %**: after this lane `crun` holds 34 % and `ccm` 23 % of the 27 M
   remaining indirect misses (the `match b` jump tables over the arms that ran). The bit-test form is the measured loser (v9-bp2s +5.5 %); `ccm` could iterate the pending queue bits (`s.qp`) instead of the arms
   that ran (about 1 % at best).
5. **`xflip` 1.6 %** (IPC 0.9): a variable-length loop over the cluster guard sets of the flipped variable (fan-out 0-3 for 99 % of the 28 800 bits) in cold text, ~21 M flips; a fixed-width padded table
   would remove the loop exit miss (about 0.5 %, a larger table).
6. **Testbench, kernel, `static_eval`: about 5 %** (`p<N>` processes 1.1 %, `static_eval` 1.6 %, kernel queue 1.0 %).
7. Not levers (measured): iTLB (text on huge pages: 752 misses), dead logic (2.6 % of units), data-side TLB beyond the 0.6 % taken here, the unconditional-hot-cluster policy (v8-bpperf4).

## 7. Gates

`cargo fmt --all` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test
--release --no-fail-fast -p carc-codegen-native -p carcilator-rt`: **1 018 passed, 0 failed, 7 ignored**. Not run (speed override): the base regressions, the scheduling filter.
