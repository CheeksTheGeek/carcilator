# v9-dom: dominating operands in the four-state guard, and a run-time replacement for the unit-count gate

Lane v9-dom (2026-11-15), branch `lane/v9-dom` from main 2da6574f (v115). CPUs 8-11,24-27, measurements on CPU 11 (27 idle), **min / median of interleaved runs**, instructions exact, LRM default (four-state). Every binary is a `tools/bench/v9hot/gen.py` build (`VX`, `BP`, `EL2`) of the same design, base = main 2da6574f, new = this lane. Harness builds used: 1 Vortex mini, 1 BlackParrot 1x1, 1 VeeR-EL2 (run directories only). Both items are **negative as default**: the code is in, tested, and **off** (`CARC_XDOM=1`, `CARC_XARR_ADAPT=1`); the reasons and numbers follow.

## 1. Dominating operands (`CARC_XDOM=1`, opt-in)

**What it does.** For `a && b`, `a || b`, `a & b`, `a | b` (`fast.rs lazy_dom_operand`): the values only the operand `l` computes (its exclusive cone in the block, no use outside it, none of its variables written by the unit) have their reads' unknown-plane tests moved from the unit's entry into the fast body, behind the other operand `d` when `d` is a known value that decides the result (LRM 11.4.7 `0 && x`, `1 || x`; 11.4.8 `0 & x`, `all-ones | x`). The entry of the unit stops testing them (`XSpan::Lazy`, `stat.rs dual_unit`). The body is `if (any bit set) { let dm = <d decides>; <count a save per variable>; if !dm & <plane test> { xdh(s, bit); <four-state body>; return; } }`; a variable whose tests find unknown bits at least as often as `d` spared them (`XD_WINDOW` = 256 hits, `XD_DEN` = 1) goes back to the entry guard (`s.xm` bit, `s.xd` counters; the entry test `(if xm { xdp(..); test } else { 0 })` counts its runs and returns to the lazy form after `XD_PROBE` = 65536 of them). Reducer: `xspec.rs::a_deciding_operand_makes_the_other_operands_unknown_bits_irrelevant` (`tests/sv/xspec_dom.sv`: an array read at constant positions in a generate loop (the MSHR shape), scalar `&&`/`||`/`&`/`|`, X on the non-deciding side, X on both sides, a known value that does not decide; native == interpreter with `CARC_XB_CHECK=1` in the default, `CARC_XDOM_VARS=1` and `CARC_XDOM_STATIC=1` forms; the structural check exists only with `CARC_XDOM=1`).

**What it finds (Vortex mini).** 9 409 sites in the fast bodies and cluster bodies of Vortex (5 233 scalar variables, 4 480 array elements at constant positions): the MSHR `valid_table[i] && (addr_table[i] == ..)` of v9-xcen and the same shape in every cache and register file bank.

### Experiments (every number is the same Vortex mini `hello` unless said otherwise, base = 1.2165-1.2377 G cycles, 2.4405 G instructions)

| variant | cycles | instructions |
|---|---:|---:|
| scalars and arrays, static (no counters) | **+10.7 %** (1.3479 G) | +1.6 % |
| scalars and arrays, counters + entry guard | +48 % (1.80 G) | -12 % |
| **arrays only**, static | +0.2 % | -1.6 % |
| **arrays only**, counters + entry guard (the code as committed) | -0.3 % (1.2336 vs 1.2377) | -1.5 % |

Negative experiment 1 (scalars): a scalar `qx` plane that is X as often as not (unreset pipeline data behind a valid bit) sends the unit to its four-state body *from the middle of its work*: the fast prefix is run for nothing, the branch follows the data (branch misses 8.1 M -> 10.6 M, L2 misses 34 M -> 44 M: the prefix and the four-state body are both in the footprint of a 50 MB front-end-bound design). Scalar reads stay on the entry guard (`CARC_XDOM_VARS=1` brings them back).

The first counters version was 48 % slower for a reason that has nothing to do with the policy: **`fuse::state_vars` refuses to inline a fast body that names `s.xd`, `s.xm` or `xdh(s, ..)`** (it knows `s.xb`, `s.xn`, `xbp`, `xbc` only), so every cluster that held such a unit lost its guarded fast branch (`no guarded fast branch` 60 -> 479 clusters). Fixed in `fuse.rs` (the three names name no variable); worth remembering for any new helper a fast body calls.

### Measurements of the committed form (`CARC_XDOM=1` against base; stdout md5 equal everywhere)

| workload | base cycles min / med | `CARC_XDOM=1` | change | instructions |
|---|---:|---:|---:|---:|
| Vortex mini hello (7) | 1.2377 / 1.2503 G | 1.2336 / 1.2429 G | -0.3 % / -0.6 % | 2.4405 -> 2.4049 G (-1.5 %) |
| Vortex mini saxpy (5) | 72.50 / 73.03 G | 72.03 / 72.26 G | **-0.65 % / -1.1 %** | 122.71 -> 120.97 G (-1.4 %) |
| Vortex mini sgemm (5) | 82.16 / 83.06 G | 82.46 / 82.56 G | +0.4 % / -0.6 % | 126.53 -> 124.07 G (-1.9 %) |
| BlackParrot 1x1 cmark (5, `+init_mem=prog.mem`) | 37.40 / 37.78 G | 37.35 / 37.89 G | -0.1 % / +0.3 % | 59.961 G, identical |
| **VeeR-EL2 dhry 300 (7, three sets)** | 3.4014 / 3.4132 G | 3.4714 / 3.4801 G | **+2.1 % / +2.0 %** (later sets +0.8 %, +1.4 %) | 8.7003 -> 8.8403 G (**+1.6 %**) |

EL2 has 1 174 such sites, **no hit at all** (`CARC_XD_LOG=1` prints no window), and still pays 1.5 % instructions: the unit that does not test at its entry pays the test and the save counter in its body on every run, and EL2's slow runs are not dominated reads. With the outer `if (bit set)` gate (committed) EL2 is +1.4 % cycles / +1.5 % instr, without counters (`CARC_XDOM_STATIC=1`) +0.6 % / +1.2 %. Vortex's expected gain (the MSHR share, 8 % of the slow runs) is 1.4-1.9 % of the instructions and 0.4-0.7 % of the cycles (a front-end-bound design converts instructions poorly, v9-vxx); EL2's cost is the same size. **No static property separates them** (the cost is paid by every site, the gain by the sites whose dominator is usually the deciding value), and the run-time decision that would (switch a variable to the lazy form only after it has been seen to be dominated while X) needs the dominated-and-X count, which only the fast body can take, which is the cost. Hence off by default.

## 2. The unit-count gate: a run-time decision per array (`CARC_XARR_ADAPT=1`, opt-in, negative)

`xarr_elem_on` (v9-xcen: element tests of dynamic array reads for designs of at most 19 500 units) is a size proxy fitted to three designs. The run-time form implemented (`xd_helpers`, `xdh`/`xdp`, state `s.xd[bit] = [saves, hits]` and `s.xm`): the fast body counts the reads that find a known element and calls `xdh(s, bit)` on one that does not; after 256 hits an array whose hits are not outnumbered by its saves is guarded by its bit at the entry again (`(if xm { xdp(..); xat<v>(s); bit } else { 0 })`: the array's rescan runs with it) and returns to the element tests after 65 536 entries. Reducer `xspec.rs::an_array_that_hits_unknown_elements_often_switches_to_the_array_guard` (`tests/sv/xspec_array_adapt.sv`: eight words, four never written, index walking all of them, the unwritten half written late; native == interpreter).

| variant | Vortex hello cycles | Vortex saxpy cycles | BlackParrot cmark cycles |
|---|---:|---:|---:|
| base (xcen: window on Vortex, off on BlackParrot) | 1.2214 G | 71.61 G | 37.75 G |
| window removed, element tests everywhere, no counters (xcen's rule forced on BP) | | | 38.28 G (**+1.4 %**) |
| run-time decision (`CARC_XARR_ADAPT=1`) | 1.2300 G (+0.7 %) | 71.22 G min / 73.03 G med (noisy) | 39.40 G (**+4.4 %**) |

Negative experiment 2 (BlackParrot): the run-time form is worse than the forced element tests it was meant to repair (+4.4 % against +1.4 %; instructions -0.4 %): BlackParrot's 1 177 readers of 64-word RAMs pay the per-read save counter and, on the reads that find X, the call and window bookkeeping, and the decision never fixes the branch misprediction because a window of 256 hits mixes both kinds of read. Negative experiment 3 (Vortex, before the `fuse` fix, so a mixed result): +12 to +19 % on hello, which the `state_vars` finding explains for most of it; after the fix hello is +0.7 % and saxpy within noise, not a win over the window. Stop rule applied (3 negatives): the unit-count window of v9-xcen stays the default.

**What a principled gate needs and this lane could not build:** the hit rate of a read (X element / reads) per array, **measured**, with a cost per read below one instruction (the counter `add [s.xd], 1` is one instruction but costs a store per read in 1 177 readers, and the policy's window comes from hits, which BlackParrot has in plenty). Candidates not tried: sampling (count every 64th read through a per-array down-counter held in a register of the cluster, not a state slot); a profile-guided run (`CARC_XD_LOG` prints the windows; a second build reads them) which the generator flow does not have.

## 3. Findings outside the brief

* **sshare's size gate is a cliff for Vortex.** `sshare::MIN_BYTES` = 49 000 000 of generated source; Vortex mini is 50.37 MB at base, 49.40 MB with an early form of the arrays-only change, **48.89 MB** with another (the lazy tests shrink the entry guards): below the limit the shared four-state bodies (774 functions, -10 % cycles, v9-vtx) are not emitted at all (0 `fn shs`), +19 % on hello. The final default form is 51.4 MB (above), but any change that shrinks Vortex's text by 2 % loses the 10 % silently; the gate reads `generated source ... bytes before the shared bodies` in `CARC_NATIVE_LOG`.
* Two `v9-xcen` runs (`/mnt/ssd/carc-lanes/v9-xcen/m/g-base/BP/nat/Vsim`, PIDs 3019322 and 3089304) have been running for 4.9 and 4.6 hours on CPU 11 (a BlackParrot run without `+init_mem=prog.mem` never ends); PID 472678 is a same-kind leftover of this lane (started without `+init_mem`). They take a share of CPU 11 and must be killed by their owners.
* BlackParrot's run needs `+init_mem=prog.mem` (`execute-0/cmark/_execute/cmd`); the xcen `meas.py` default does not pass it.

## 4. Tests and gates

`a_deciding_operand_makes_the_other_operands_unknown_bits_irrelevant` and `an_array_that_hits_unknown_elements_often_switches_to_the_array_guard` (new, with `readers_of_a_dynamic_array_element_test_the_element_not_the_array` unchanged); `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native` once, fmt, clippy `-D warnings` once: see the hand-back.
