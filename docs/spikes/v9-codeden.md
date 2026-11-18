# v9-codeden: bytes per unit of logic -- Vortex executed code against Verilator's; no byte lever above the layout noise

Lane v9-codeden (2026-11-17), base 1f21cb77, CPUs 4-7,20-23, measured on CPU 7 (23 idle). Fixture: `tools/bench/rtlmeter_carc.py Vortex:mini`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0
ONLY_TESTS=saxpy`, `SELF_PROFILE_TRAIN=hello`; every build log (base, dbg, e1, e2) says
**`self-profile: instrumented build 73-77s, training 0.4s (5 profile file(s)), merge+profile build 76-80s`**. Executed bytes = LBR (`perf record -j any,u -e ex_ret_brn_tkn:u -c 10007`,
`CARC_NO_HUGE_TEXT=1`, `setarch -R`, `+iterations=1`) through `tools/bench/v9/codeden.py` (the v9-share/v9-eh2 method; keeps every executed instruction with its function, bytes, visits).
Line attribution: `CARC_DEBUG_LINES=1` (new, generation time: `debug = "line-tables-only"` in the workspace manifest; the executed set is 1059 KB against 1057 KB without, so it does not move the
layout) + `llvm-symbolizer --inlining`; `tools/bench/v9/codeden_shapes.py` buckets bytes by the generated line (the innermost frame inside the generated crates, so bytes inlined from
`carcilator-rt` count for the generated line that called them).

## 1. The answer to "why is our executed code bigger per unit of logic"

Executed bytes (saxpy, 1 iteration): **ours 1057 KB, Verilator 260 KB** (Verilator's text is 1.68 MB but it runs three huge functions: `_nba_sequent__TOP__` 128 KB + the fpnew copy 108 KB +
`_nba_comb` 21 KB; every comb function is inlined into them). Ours splits by function class (KB): `dw` 316, `u*_s` 287 (four-state unit bodies), `dc_x` 142, `cra` 96, `crun` 51,
`ccm` 34, `dc` 22, `static_eval` 18, `shs` 16, `u_f` 15, `p` 16, other 33.

* **Fast path 576-609 KB, slow path 446-450 KB.** The slow path (`_s`, `dc_x`, `shs`) is executed because 49 % of the unit runs are slow (v9-vx4); Verilator has no counterpart.
* **The plain logic of the fast path is Verilator-sized.** The generated lines that are the unit's own statements (`let vN = ...; svar = ...`, no mark, no X test, no snapshot) are 300 KB of the fast path against 260 KB for the
  whole of Verilator's design (1.15x). Bytes per unit of *logic* are therefore not the problem; the other ~300 KB of the fast path and the whole slow path are machinery.

### Every executed byte by construct (whole executed set, 1059 KB; `codeden_shapes.py`; generated lines, inlined runtime helpers counted at their call site)

| construct | KB | % | sites | B/site |
|---|---:|---:|---:|---:|
| X-present bit update after a four-state store (`to_planes`/plane stores + `xbp`) | 151 | 14.3 | 2458 | 63 |
| four-state plane ops (`Qn::mux/eq/raw/from_planes/rep/put/set_slice/sel/ext`, `qsel_pl`, `qput_pl`) | 134 | 12.7 | 4358 | 32 |
| X snapshot / compare of the `dc_x` / `dc` wrappers (`xld`, `xne`, `qpack`, `ne_pl`, `ne_all`, `track::snap/diff`) | 128 | 12.1 | 4181 | 31 |
| plain unit statements | 108 | 10.2 | 11504 | 9.6 |
| change marks (`ch`, `s.dm\|=`, `s.cm\|=`, `rm`, `f\|=`) | 82 | 7.7 | 5017 | 16.7 |
| `Qn` dynamic index (`index().and_then(checked_sub ..)`, fast `matches!` dominance reads) | 51 | 4.8 | 715 | 73 |
| dual-path entry guards (`xl(cx[..] != 0)`, `xl(xb..)`) | 47 | 4.5 | 2309 | 21 |
| partial-field store `(v & !M) \| (x << k)` | 27 | 2.5 | 1984 | 14 |
| dirty walk (test, clear, call) | 25 | 2.4 | 955 | 27 |
| wide `w_get/w_put/dst[q]` | 11 | 1.0 | 354 | 32 |
| unmapped (line 0: prologue/epilogue, spills) / runtime without a generated caller | 58 / 41 | 5.5 / 3.9 | | |
| other generated lines (long `dc` / `dc_x` wrapper remainder, `crun`, `ccm`) | ~196 | ~18 | | |

By path (same method): **fast 609 KB** = plain 300 (49 %), change/dirty mark 62, X-present tests 57, X snapshot/compare 44, X-bit updates 42, unmapped 40, dirty walk 25, runtime 23, `Qn` 15.
**Slow 450 KB** = `Qn` ops 152 (34 %), X-bit updates 118 (26 %), plain 66, X snapshot/compare 64, unmapped 18, runtime 17.

### Machine-code classes against Verilator (executed KB, same instrument)

| class | ours | Verilator | ours / V |
|---|---:|---:|---:|
| loads | 210 | 45 | 4.7x |
| and/or/xor/not (reg) | 124 | 31 | 4.0x |
| reg-reg `mov` | 109 | 17 | 6.3x |
| stores | 107 | 30 | 3.6x |
| `jcc` | 71 | 11 | 6.5x |
| shifts | 70 | 22 | 3.2x |
| spills (rsp-relative stores + loads) | 108 | 53 | 2.0x |
| `setcc`/`cmov` | 39 | 5 | 7x |
| `push`/`pop` | 14 | 0.7 | 20x |
| `call` | 11 | 1.5 | 7x |
| total | 1057 | 260 | 4.1x |

The call frames, `jcc`, `setcc`, `cmov` and `mov` excess is the dual path and the mark/compare bookkeeping (above), not arithmetic.

### The classes the brief names, measured over the whole executed set

| class | executed KB | of 1059 |
|---|---:|---:|
| Rust bounds checks / `unwrap` / slice-index panic guards (`jcc` to a block that calls `panic_bounds_check` etc., plus the feeding `cmp`) | **2.9** (321 sites) | 0.3 % |
| conditional branches whose target is never executed (all guards: bounds, X-live tests, dirty bits) | 43 | 4.1 % |
| wide-value helpers (`L<K>` limb loops of `qp.rs`, any inlined frame) | 66 | 6.2 % |
| 10-byte `movabs` mask constants (nibble/lane packing) | 31.6 (Verilator 2.6) | 3.0 % |
| `s` pointer reloaded from the stack (aliasing/register pressure of the giant `dw`) | 1.0 | 0.1 % |
| variable shifts through `cl` (`mov ecx,N` + `shr r,cl`) | 4.9 | 0.5 % |
| calls: `call` + `ret` + `push/pop` frames of `_s`/`dc_x` | ~26 | 2.5 % |
| X-bit update check itself (`mov/and/shr/cmp/jne`, 20 B a site) | ~43 of the 151 above | 4 % |

No Rust-specific waste (bounds checks, `unwrap`, `s` aliasing) is above 0.3 %. The two-plane / X machinery is every large class.

### Worked pieces (ten shapes; the SV module of a unit is not recorded anywhere in the generated source, so a piece is a generated-code shape with its Rust and its bytes)

1. **Small comb cluster `dc1153`** (3 outputs, inlined in `dw18`): 139 instructions, 637 B on the fast arm. The logic is 3 statements (a 4-way mux of a 128-bit field, a 32-bit mux
   with two 16-entry array reads, an AND); about a third of the bytes are the wrapper: entry `cmp BYTE PTR [cx],0` + snapshot of the three outputs, then `cmp/setne` per output,
   `or` x3, `shl 9`, `test/cmovne` (the `0x204` fan-out mask), `or [dm]`, `or [cm]` for the marks. Verilator: the three statements only.
2. **Dirty walk step** `if s.dm[18] & 0x20 != 0 { s.dm[18] &= !0x20; dc1157(s, k); }`: 27 B a site, 955 sites, 25 KB; Verilator has no equivalent (it runs the cone unconditionally).
3. **`xbp` after a four-state store** (`s.gN.qvA = q.v; s.gM.qxA = q.u; xbp(s, B, qx != 0)`): store, `test`, `setne`, `mov dl,[xb]; and dl,M; shr dl,k; cmp cl,dl; jne` = ~25 B for a narrow variable; 184 B for
   a 4-limb value (`to_planes` copies a zero-initialised stack array and ORs eight limbs for `nz`). 2458 sites, 151 KB.
4. **`dc_x` X snapshot/compare**: `ox = xld(&qx)` before (volatile load + stack store, a limb loop for planes over 128 bits), `f |= xne(&qx, &ox)` after: 31 B a site, 4181 sites, 128 KB; wide planes cost
   `read_volatile` limb loops (23 KB for `xld`, 12 KB for `xne`).
5. **Dynamic array read in a fast body with the X-dominance guard** (`if xb & M != 0 && !matches!(Some(v as i64).and_then(|i| i.checked_sub(15)?.checked_mul(-1)?; (0..16).contains(&d)..)) { bail }` then the same
   index again for the read): ~50 B per read, the index computed twice.
6. **`Qn` dynamic index** in `u_s` bodies (`vN.index(false).and_then(..)`, 64 copies in one `u0_1622_s`: 42 B each, one `Qn<L<8>,512>` assembled with 64 `put`s = 834 B): 715 sites, 51 KB.
7. **Partial-field store** `qv = (qv & !0xf0000000000) | ((v as u64) << 40)` (+ the `XS` X-clear test): 14 B + a 10 B `movabs`; 1984 sites, 27 KB (Verilator: 2.6 KB of `movabs` in total).
8. **Change mark** `let rm = (((rb != qv) as u64) * 0xf) | ... ; f0 |= rm & M != 0; s.dm[N] |= (c0 & K) | (f1 << 9); s.cm[N] |= f0 << 41`: 16.7 B a site, 5017 sites, 82 KB.
9. **Entry guards** `if xl(s.cx[N] != 0) { dcN_x } else { fast }`: 21 B a site, 47 KB, one per cluster per sequence.
10. **Four-state unit body `u_s`** (4 units of 11.5 KB executed each, 45 KB): 36 % of the bytes of `u0_1622_s` are line-0 (prologue `push` x6 / `sub rsp,0x378`, `pxor/movdqa` zeroing of 512-bit stack values, spills).

## 2. Experiments (Vortex saxpy `+iterations=1`, CPU 7, interleaved base/new, 3 runs; base 38.68-38.99 G cycles over six runs; stdout of every build equal to the base's)

| build | executed KB | instructions | cycles (3 runs) | ic_fill_miss | verdict |
|---|---:|---:|---|---:|---|
| base (1f21cb77) | 1057 | 82.763 G | 38.76 / 38.81 / 38.74 and 38.99 / 38.88 / 38.68 | 0.68-0.73 G | |
| e1: `xbp` as two branches (`if on { if bit == 0 {flip} } else if bit != 0 {flip}`; a micro-benchmark of three sites shows 83 against 87 hot bytes) | **1045 (-1.1 %)** | 82.377 G (-0.5 %) | 39.25 / 39.12 / 39.10 | 0.73-0.75 G | **+0.9 % cycles, ic_fill +8 %: negative** |
| e2: unsigned `w`-bit index that always lands inside the array is masked to `w` bits first (`i & 0xf`), so LLVM drops the range test and the bounds check; 1089 sites | **1064 (+0.7 %)** | 82.620 G (-0.2 %) | 38.88 / 38.96 / 38.98 | 0.69-0.75 G | cycles inside noise, bytes did not fall: negative |

Both reverted (not committed). The `xbp` change is exact and cuts bytes, and cycles still rise by one percent: the PGO layout of a different build moves cycles by about that much
(v9-eh2 / the brief: up to 3 % build to build), so **a byte cut below about 3 % cannot be told from layout noise on this fixture**, and the largest single construct above (14 %) has at most 5-10 %
of slack in its encoding. e2 did not shrink the code because the proofs it could add were already largely made by LLVM where the index lives in a register of its own width, and a mask is an
instruction where it did not.

## 3. Verdict

* Bytes per unit of *logic* are on par (plain statements 300 KB against Verilator's whole 260 KB). The 4x is machinery: the dual path (fast + slow arms, both executed), X-bit counters, snapshot/compare/mark, dirty walks, and
  four-state plane arithmetic. No class is Rust overhead: bounds checks 0.3 %, `s` reloads 0.1 %, `cl` shifts 0.5 %.
* Every class is 5-15 % of the executed bytes and spread over thousands of sites of 10-60 B (`xbp` 14 %, `Qn` ops 13 %, X snapshot/compare 12 %, marks 8 %); an exact micro-encoding saves 5-25 % of one class
  (0.5-3 % of the total), under the layout noise. Reaching the L2 (about -15 % of Vortex's bytes) needs a structural change of one of those classes, not an encoding.
* Structural candidates with their measured bound (none implemented here): (a) X snapshot/compare without the snapshot: the `_s` unit would return the changed-planes mask and `dc_x` would drop the `ox` copies
  (up to 128 KB, 12 %; exactness needs the first-writer/last-writer rule per variable, since per-unit "changed" flags would mark spurious changes where two units write one variable); (b) batching the X-bit updates of
  one unit per `xb` byte (variable ids of one unit are adjacent: 2244-2246 in the example; one compare per byte, a cold `xflipn` loop over the differing bits; up to ~1/3 of the 43 KB check part and the `nz` assembly);
  (c) a limb-loop `to_planes` that writes `v`/`u` directly instead of through a zero-initialised stack array (the wide part of the 151 KB).

## 4. Not done

* No lane code landed: no cross-design pairs (BlackParrot, EH2, EH1, E902) were run, because there is no change to compare. No `xspec` run: the only committed code change is the generation-time `CARC_DEBUG_LINES`
  knob (manifest text only, off by default), and the committed scripts.
* A per-SV-module piece table needs a unit-to-SV map the generated source does not carry; the pieces above are generated-code shapes.

Scratch: `/mnt/ssd/carc-lanes/v9-codeden` (models, LBR data, pickles). Committed: `tools/bench/v9/codeden.py`, `tools/bench/v9/codeden_shapes.py`, the `CARC_DEBUG_LINES` knob.
