# v9-perdef: one copy of unit code per module definition (BlackParrot 1x1 oracle) -- negative, with the reason

Lane v9-perdef (2026-11-17), base 8d5d4f3d + the v9-pinst branch merged (`archive/lane/v9-pinst`, per-instance layout, correct, opt-in) + `CARC_PINST_ROOT=1`.
Fixture: BlackParrot 1x1 cmark `+init_mem=prog.mem +iterations=1`, LRM default, `tools/bench/v9hot/gen.py BP`, CPU 15 (31 idle), 5 interleaved runs, min / median.
Scratch measurement scripts were in `/mnt/ssd/carc-lanes/v9-perdef` (meas.py, lbr2.py, cen.py; deleted at hand-back).

## 1. What was built

`CARC_PINST_ROOT=1` (with `CARC_PINST=1 CARC_PINST_DEPTH=1`): the whole design is the one instance and the scope-signature nesting makes one struct type per repeated module
shape (BP1x1 has no indexed tile family, so v9-pinst's detector found nothing). Census: 451 struct types, 3373 nested slots, 694 scope shapes (466 occur twice), 7162 fields in
the root struct, 18 498 of 23 132 state fields moved. Plus `CARC_SSHARE_F_MIN=300` (share the fast bodies `_f`). This is the v9-pinst2 layout on a design where it can apply, i.e. the
existing table-indexed `sshare` with the own-struct field offsets turned into constants.

## 2. Oracle result (step 4 of the brief): executed bytes do not drop; cycles and fills go up

| | cycles G (min / med) | instr G | branch-miss G | ic_fill_miss G (min / med) | stdout md5 |
|---|---:|---:|---:|---:|---|
| b0: default | 25.603 / 25.656 | 49.235 | 0.136 | 0.714 / 0.737 | e5febd77 |
| r1: `CARC_PINST=1 CARC_PINST_ROOT=1 CARC_PINST_DEPTH=1 CARC_SSHARE_F_MIN=300` | 26.361 / 26.536 (**+3.0 %**) | 51.063 (+3.7 %) | 0.115 | 0.753 / 0.795 (**+5 to +8 %**) | e5febd77 |

Executed bytes (LBR, `perf record -j any,u -e ex_ret_brn_tkn:u -c 10007`, `tools/bench/lbr/lbr.py` classes, 1 iteration; exec bytes / 64-byte lines touched):

| class | b0 exec KB / lines KB | r1 exec KB / lines KB |
|---|---:|---:|
| `dw` (dirty walks, clusters inlined) | 556 / 634 | 555 / 627 |
| `dc_x` | 285 / 434 | 249 / 358 |
| `crun` | 181 / 252 | 181 / 250 |
| `u_s` | 118 / 147 | 129 / 161 |
| `dc` | 121 / 133 | 117 / 128 |
| `u_f` | 48 / 61 | 37 / 46 |
| other (incl. the 2532 `shf` bodies) | 111 / 186 | 181 / 272 |
| **total** | **1453 / 1886** | **1482 / 1880** |

So the executed footprint is unchanged (1886 -> 1880 KB of lines) even though 20 424 of 39 994 units now run through 3002 shared functions: the sharing moved 70 KB into `shf`
bodies and removed 35 KB from `dc_x` and 11 KB from `u_f`. It could not touch `dw`/`dc` (38 + 8 % of the executed bytes), because there the units are not functions at all (below).

## 3. Why (what a per-definition design would have to overcome)

1. **The executed fast path is the clusters, and the units in them are inline blocks.** A fast cluster `dc<N>` holds its units as `'u<K>: { ... break 'u<K>; }` blocks, fused with the dirty marks and the
   change compare; the standalone `u<d>_<u>_f` functions are 48 KB of the 1453. Sharing per definition means outlining each block into a call, which loses the register forwarding between
   the units of a cluster and costs a call, prologue and memory round trip each (the +3.7 % instructions above for the small part that was shared).
2. **The duplication that is there to remove is small.** Census of the 17 549 `'u` blocks in the fast `dc` bodies (4.84 MB of source, gen-only with sharing off, `cen.py`):

   | normalisation | distinct blocks | bytes |
   |---|---:|---:|
   | none | 17 549 | 4.84 MB |
   | struct slot indices, local numbering and plain-group ids erased (what a constant-offset layout can give) | 16 548 | 4.66 MB (-4 %) |
   | **every variable id erased** (an upper bound: widths and literals are kept, but nothing the instance owns differs) | 11 608 | **3.38 MB (-30 %)** |

   The integrator's 4.6x for `u_f` (digits stripped) is a property of the units that appear in `u_f` / slow bodies, not of the cluster-resident code that runs. Ideal sharing of the fast clusters
   removes at most ~30 % of 676 KB executed (`dw` + `dc`), ~200 KB: 1.45 MB -> ~1.25 MB executed, still over the 1 MB L2, before the call overhead is paid.
3. **Most places a unit touches are not in its own instance struct.** In the 2532 shared fast bodies: 5122 own-struct accesses against 9679 accesses of other places (the port and net variables,
   which the flattened design stores once, at the driving side), 14 164 table loads and 11 387 literal-table loads (`shf5`: 36 offsets, 49 literals). Base counting on the unshared units (gen-only,
   `CARC_NO_SSHARE=1`): of 39 994 units 22 212 touch one struct base, 15 318 two, 539 more; so a body could be a function of (own base, one other base) with constant field offsets, but the other
   base is a different struct type per call site (a class per (own type, other type) pair), and the X-present bit of each variable, the literals of other parameterisations and the callees would still need a
   per-instance value (per-instance bit ranges: the brief's item 2, not built).
4. **Verilator itself does not do this.** Its default flattens (`--inline-mult`) and emits per-instance code; its 756 KB BP footprint is two-state code size, not module sharing.

## 4. Verdict

The brief's design was not built end to end (no per-instance X-bit ranges, no direct-call clusters): the oracle it asks for in step 4 says executed bytes do not drop, and the static census gives the bound
(at most ~200 KB of the fast path, 14 % of the 1.45 MB executed, for an instruction cost of +3 to +15 %). Stopped after the oracle and the census (one build pair, one measurement, one static bound).
Nothing lands default-on. Committed, all opt-in and default-off (the merged `pinst` code only runs with `CARC_PINST=1`, `stat.rs` gained only the `set_names` call under that flag):
the v9-pinst merge, `CARC_PINST_ROOT=1` and the shape statistics line. The v9-pinst xspec tests were not carried (their appends conflicted with v9-bp1's test at one spot); the reducers
`tests/sv/xspec_pinst*.sv` are in the tree.
