# v9-armsf: store-forwarding stalls in clocked-arm change compares of wide outputs (NEGATIVE, not landed)

Lane v9-armsf (2026-11-17), base b2df5217. Fixture: VeeR-EH2 default dhry_mt (`tools/bench/v9/EH2_tb_top.sv`), LRM four-state, harness build, `+iterations=300`, `perf stat` on CPU 11 (27 idle), interleaved A/B,
min and median of 7-15 pairs. The host was loaded by other lanes: the same base binary measured 9.95 to 10.6 G cycles between sessions, so only same-session pairs count.

## 1. The prize (item 1)

`perf record -e ls_bad_status2.stli_other -c 20011` on the base binary: 218.6 M failures per run (EH2 dhry_mt 300 it; cycles 9.89 G, instructions 23.69 G). By symbol kind:

| kind | share of stli | share of cycles (`cycles:u` sampling) |
|---|---:|---:|
| `dw<N>` (dirty walks, cluster output compare; v9-chgreg / v9-dwsf area) | 43.8 % | 40.8 % |
| `dc<N>` | 24.0 % | 24.4 % |
| unit bodies `u0_N_f` | 15.7 % | 11.6 % |
| **clocked arms (`crun*` + `cra*`)** | **3.8 %** (about 8 M events) | 14.5 % |
| kernel / heap | 5.1 % | 3.0 % |

The arms hold 3.8 % of the failures. The hot sites are the pattern of v9-armeh: `mov [r14+0x56a0],rax; mov [r14+0x56a8],rdx; movdqu xmm1,[r14+0x56a0]; pxor; pcmpeqb`
(a 16-byte compare over two 8-byte limb stores; `crun9`, `crun7` also a 24-byte one, `crun16`). In EH2 default the arms are inline in `crun<w>` (unshared), `cra12_21` only 0.04 %.
At about 12 cycles per exposed failure the whole arm share is at most 8 M x 12 = ~100 M cycles = **about 1 % of the run**, below the layout noise between two builds of this binary (+-1-2 %).
The "85 % of `cra12_21`" of v9-armeh is true of that function but the function is 0.04 % of the failures.

## 2. Experiments (all in `track::ne_l`, emitted by `wrap_ne` for the wide X-free arm compare `ne_all(&s.qv<N>, &bq<N>)` and the wide two-state compare; 114 sites in the EH2 crate)

All three compare the limbs of the value just stored with 8-byte loads ORed in registers (`(a0^b0)|(a1^b1)|..`, values of 16-64 bytes, longer keep `ne_all`).

| variant | instructions | `stli_other` | cycles (A base vs B new, min / median) |
|---|---:|---:|---|
| 1. `ptr::read_volatile` of the limbs of `a` | +0.07 % | 216 -> 214 M (crun7 0.74 -> 0.17 %, crun9 0.58 -> 0.15 % of failures, crun16 0.34 -> 0.51) | 9 pairs: **+1.9 % / +4.0 %** (arm samples 12026 -> 12782, +6 %) |
| 2. plain 8-byte loads | identical (23.688 G) | identical | LLVM re-merges the limbs into the vector load (no `pcmpeqb` is gone, no change): 7 pairs 10.586 -> 10.508 (noise) |
| 3. plain loads with an empty `asm!` register barrier per limb (blocks the merge, no volatile) | +0.03 % | 215 -> 210 M | 15 pairs: **+1.0 % / +5.1 %** (new 10.046 / 10.572 vs base 9.947 / 10.058) |

Stdout was not compared: nothing is landed. Variants 1 and 3 remove the targeted failures in the hot arms but the cycles get worse: the arm itself runs slower (more scalar loads and a longer dependency chain through the `acc`
OR than one vector compare), the saved stall is at most ~1 % of the run, and the failures are not hidden behind other work in the way the dwsf blocks were.

## 3. Not done / what would be left

* Items 2 (default-on switch, reducer) and 3 (whole-set measurement) were not done: the change did not pay on the main target, so no code is committed (`CARC_NO_ARMSF` was the planned switch).
* The alternative, comparing in registers at the last store of each output (no reload at all), is bounded by the same <= 1 % prize and needs a last-writer analysis of the arm body: not worth it for EH2.
* The EH2 stli mass is in the cluster dirty walks (`dw` 44 %, `dc` 24 %, unit bodies 16 %): blocks of more than four variables still use the 16-byte vector compare (v9-dwsf section 4), which is where a forwarding fix could still pay.
