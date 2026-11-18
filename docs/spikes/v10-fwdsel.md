# v10-fwdsel: forwarding selects/concats/extensions into their readers (Servant qerv): already landed in v9-winl; the residue is under 3 % of unit runs

Base da72d509. Scratch `/mnt/ssd/carc-lanes/v10-fwdsel`, CPUs 6-7,22-23. Servant:qerv (RTLMeter, `servant_sim.v` substitution), LRM default. **No forwarding code
was written: the brief's rule is already in the base.** Only a census print was added (`CARC_FWD_CENSUS=3`, `fwd-partial:` lines in `fwd.rs`).

## 1. The premise is stale

`lane/v9-winl` (dbbc5bae, "selection forwarding") is an ancestor of the base. `fwd.rs` already has `CopyFwd::sel`/`SelSeg` (single-writer, non-observable,
non-forced, plain-net wire that is a pure select / extension / truncation / concatenation / replicate of other variables; reads inside one segment are
re-rooted at the source by `fast.rs::fwd_loc`; X planes compose bit-for-bit; observed wires stay stored; reducers `xselfwd`, `xfwdwake_*`, `xfwdredo*`),
on by default when the schedule has at most 64 clocked groups (E902 has 95: +2.2 % instructions; v9-winl2 found no exact fix). The 125.0 G vs 107.9 G
(1.16x) of v9-serv section 6 was measured at adb9cc9a, after v9-winl (v9-winl gave serv dhry -8.5 %, qerv -8.6 %). v9-serv section 5 ("not started")
predates it. So the 1.16x is the gap that remains *after* selection forwarding.

## 2. Census on the current base (`CARC_FWD_CENSUS`, qerv, 237 comb units)

| class | units |
|---|---:|
| whole copies forwarded by the old rule | 39 (+2 unequal-type, left to it) |
| selects / extensions / concats forwarded (`FORWARDED (selection)`) | 33 (all candidates; 25 part-select/extension, 4 concat, 4 mixed with gates) |
| no variable bits at all (gates: `x == K`, `a & b`, muxes) | 124 |
| partial writes of the target (per-bit drivers: `csr_imm`, `wb_dbus_sel`, `co_immdec_*`, `imm`, ...) | 33 |
| other | 5 |

Of the 33 per-bit-driver units only about 11 are pure wires (`csr_imm[i] = x_i` four 1-bit copies, `pc_plus_{4,offset}_cy_r_w` as `{3'b0, x}`
as two drivers, `pc_plus_offset_aligned[1..4)`, `co_alu_rd_sel[2..3)`); the rest are `Eq`/`Mux`/`And` gates. (The `pure=false` in the dump is
`pure_body` rejecting `Place::Slice` writes; the dump is informative only.)

The forwarded wires whose copy unit stays alive (read whole through a concatenation or a zero-extension): `wb_dbus_dat = {dhi, dlo[23:0]}`,
`wb_dbus_adr = {data[31:2], 2'b0}`.

## 3. Runs per clock (`CARC_CLUSTER=1 CARC_PROF_CL`, one unit per cluster; dhry, 108.5 M design clocks)

| | unit runs | share of all unit runs |
|---|---:|---:|
| all 173 static comb units | 5 214.7 M (48.0 per clock) | 100 % |
| live forwarded wires (`wb_dbus_dat` 0.67/clk, `wb_dbus_adr` 0.30/clk in hello) | 93.8 M (0.86 per clock) | 1.8 % |
| pure per-bit-driver wires (`csr_imm` x4, `pc_plus_*_cy_r_w`) | 48.6 M (0.45 per clock) | 0.93 % |
| the rest: gates and per-bit gate drivers, run mostly every clock (the 12 hottest units each ~2.1 %) | | ~97 % |

Ceiling for both unimplemented wire classes (composed whole reads, multi-driver pure wires): 1.3 unit runs of 48 per clock, 2.7 % of unit runs, so about
2 % of the instructions at the very most (an average run costs about 150 instructions including the fixed change-detection cost), before the wake
imprecision the forwarding costs (v9-winl2) and before four-state composition of a read with a constant hole. That is below the run-to-run spread of
Servant (9-16 % in cycles) and cannot close a 16 % instruction gap.

## 4. Verdict

No default-on code lands. The mass of the Servant gap is not selects/concats/extensions (already forwarded) but the 124 gate units
(`opcode == K` decode wires, ands, muxes: about 97 % of unit runs) and the clocked / kernel side (v9-serv section 2: `crun0`, `dw0`, kernel 16 %). Verilator's
V3Gate inlines single-use gates too; that is expression inlining across change detection (v8-cone's territory: merging loses where the producer
changes rarely), a different lane than the brief's wire classes. Not started.

Not done, in order of expected value: (1) single-use gate inlining with a profile-trained choice; (2) composed whole reads (`{a[31:2],2'b0}`) in the fast
emitter, about 1.8 % of unit runs; (3) per-bit multi-driver pure wires (accept `writers == k` drivers that exactly tile `[0,bits)`), 0.9 %.
