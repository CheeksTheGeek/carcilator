# v9-bp4: thunk-free sharing of the replicated tiles' code (BlackParrot 2x2 cmark: negative, nothing default-on)

Lane v9-bp4 (2026-11-16), branch `lane/v9-bp4` from main 16d1fe6e. CPUs 8-11,24-27 (measurements on CPU 11, 27 idle), scratch `/mnt/ssd/carc-lanes/v9-bp4` (deleted at hand-back).
Workload as v9-bp16: RTLMeter BlackParrot 2x2 `cmark` (`+iterations=1 +init_mem=prog.mem +verilator+quiet`), LRM default, `tools/bench/v9hot/gen.py BP2`, `--no-comb-nba-blocking`.
Numbers are **full runs** (`perf stat` `cycles:u instructions:u ic_cache_fill_sys:u ic_cache_fill_l2:u`, min / median of interleaved runs); stdout md5 is identical to the base in every run.
Builds used: **2x2 harness builds 4 of 4** (base, thunk-free, + uniform positions, + canonical blocks + interleave), **4x4: 0** (nothing was positive at 2x2), 1x1: 1 (forced thunk-free
compile/run check) + gen-only runs.

## 1. Result

| 2x2 cmark | cycles G min / median (runs) | instructions G | fills beyond L2 G (per 1k instr) | fills from L2 G | exec text MB | text symbols |
|---|---|---:|---:|---:|---:|---:|
| base (default) | 346.35 / 353.60 (5) | 282.207 | 36.2-36.5 (129) | 7.0-7.2 | 86.54 | 165 037 |
| 1. thunk-free sharing (`CARC_SSHARE_INST=1 CARC_NO_CANON_BLOCKS=1 CARC_NO_SSHARE_UNI=1`) | 441.80 / 449.73 (3) **+27.6 % / +27.2 %** | 373.989 (+32.5 %) | 40.1-40.2 (107) | 11.7 | 49.85 | 246 619 |
| 1b. + uniform positions stay in the text (`CARC_NO_CANON_BLOCKS=1`) | 402.27 / 410.31 (3) **+16.1 % / +16.0 %** | 312.963 (+10.9 %) | 34.8-34.9 (111) | 11.6-11.9 | 48.24 | 246 105 |
| 2. + canonical block keys + tile-interleaved block order (`CARC_SSHARE_INST=1`) | 402.24 / 403.97 (3) **+16.1 % / +14.2 %** | 323.606 (+14.7 %) | 30.5 (94) | 14.1-14.4 | 47.56 | 252 748 |
| Verilator 5.053 (v9-bp16, not re-measured) | 199.4 | 183.5 | | | | |

Verdict: **negative at every step**. The text shrinks 45 % (86.5 -> 47.6 MB) and the fills beyond the L2 fall 16 % at best, but the instructions grow 11-15 % (32 % before the uniform positions
are put back in the text) and the cycles end 14-16 % above the base. Nothing is default-on; everything below is opt-in behind `CARC_SSHARE_INST=1` as in v9-bp16 (which stays off by default),
with the three new A/B switches `CARC_NO_SSHARE_ENT=1`, `CARC_NO_SSHARE_UNI=1`, `CARC_NO_INTERLEAVE=1`. No 4x4 build was made (the brief asks for one only for what is positive at 2x2); the 4x4
base numbers of v9-bp16 (6.85e12 cycles, Verilator 1.12e12) stand.

## 2. What was built

1. **Thunk-free sharing** (`sshare.rs`, `Cfg::ent`, `emit_entries`): with `CARC_SSHARE_INST=1` every shared function (`_s`, `_f`, dual and plane-closed units, `_qc`, the clocked arms, the clusters
   `dc<N>` and their slow sequences `dc<N>_x`) takes `(s[, k], &Header)`. `Header` is the first field of a `#[repr(C)] static ShE<H, D0, T, K, A, B, X, F, Q, Y>` per unit
   (`E_<UNIT>`: offsets and bitmap bits `t`, literals `k`, entries of the shared callees `ce/cq/cx`, plain function pointers of the callees that are not shared and of `xaa/xat` `c/q/x`). The
   shared body casts the header to its entry type and reads its tables as before (`sh_t[i]`, `sh_k[i]`); a shared callee is called through its entry (`ecu(sh_ce[i], s)`: `(e.f)(s, e)`), an
   unshared callee through a plain pointer to a real function. The unit's own name stays an `#[inline(always)]` one-statement function that calls `shuK(s, &E_NAME.h)`, so a caller that is not
   shared calls the shared body directly and **no wrapper is address-taken** (checked on the generated text of BlackParrot 1x1 with a scan that finds 39 149 wrappers, 0 of them named outside a
   call, and a control scan that finds 3 578 address-taken plain functions). The kinds are classified in call order (`ent_level`: `_s`, leaf units, dual units, slow sequences, clusters/arms) so
   a body knows which callees are shared. `crates::split_xs` now marks an item that one library names in another as public (the entries live in the base crate and the body crates name them).
   The brief's remark that the wrappers were aligned to 128 B is not true for the 2x2: only workspaces of at most 64 MB of source carry `# carc: align` (the 1x1 does, the 2x2 does not); in the
   thunk-free build there are 6 463 symbols of at most 32 bytes (146 KB) in the whole binary.
2. **Uniform positions** (`uniform_positions`, `specialise`): a table position that holds the same value in every member of a class (a literal, a bitmap word or mask, a field offset, a callee) is put
   back in the shared text: the constant folds, the offset is an addressing mode, the callee is a direct call; only what differs between the instances is loaded from the entry. The classes are
   the same; the entries shrink (the typical cluster: 64 literals and 5 table words before, 0 and 4 after). The 32.5 % extra instructions of step 1 fell to 10.9 %.
3. **Canonical blocks + tile-interleaved order** (`mincut::interleave_blocks`, `fuse::blocked_activity_order_perm`, on with `CARC_SSHARE_INST=1`): see the cause below. The blocks whose key
   sequences occur exactly R times (R: the commonest replication count, 4 at 2x2) go to the place of their first occurrence and the copies follow, so the R runs of one shared cluster are consecutive.

## 3. Why it is negative (the cause)

* **Sharing alone does not cut the fills, because the walk visits the tiles one after the other.** Step 1 shrinks the text 42 % and the fills beyond the L2 go **up** (36.3 -> 40.1 G): the second
  tile's pass runs the first tile's code again one whole tile footprint (about the L2) later and misses again (LRU on a cyclic sweep). The cluster-related share of the fills fell only from
  19.5 G (dw 40.9 + dc_x 8.9 + dc 3.9 % of 36.3 G) to 17.0 G. v9-bp16's -13..-16 % had the same cause and the same size.
* **The tile-interleaved order helps the fills** (34.8 -> 30.5 G, -16 % against the base, per 1k instructions 129 -> 94) **but not enough, and it costs instructions** (+3.4 %: blocks that read what a
  later block of another tile writes are re-run by the dirty walk) so the cycles do not move (402.3 vs 403.97 G median). Even with the copies adjacent the shared cluster code is still the top
  source of the fills (`shd` 21.9 % of the fills beyond the L2 at 2x2 after the interleave, `crun/ccm` 16.0, `dw` 12.7, `shf` 7.2, `shs` 6.5; the base: `dw` with its inlined clusters 40.9, `crun/ccm`
  14.0, `shs` 9.9, `dc_x` 8.9). A likely reason (not measured): on cmark one core does most of the work, so the other tiles' copies of a shared cluster run rarely and there is little to gather; what is left is the
  single tile's own cluster code, which sharing cannot shrink.
* **The instruction bill is structural.** After the uniform positions are in the text, +10.9 % instructions remain (by symbol: `shd` 29.5 % of all instructions, `shf` 8.0, `shu` 5.6, `shx` 2.4, `u*`
  10.5 against the base's `dw`+inlined clusters 39.7, `dc_x` 7.6, `dc` 5.2, `u*` 4.5, `shs` 18.3 -> 10.7): every shared body loads its field offsets (one load per place and a pointer add instead of a
  constant displacement), reads its entry, and is called instead of being inlined into the dirty walk. A fill saved costs about the same in instructions as a few percent of cycles; the fills
  fall at most 16 % (about 5-6 G of 36 G) while the instructions grow 41 G.
* The 4x4 stall is still the L3 cliff of v9-bp16 (19.4 MB of code fetched per simulated cycle against Verilator's 4.8 MB): 2x2 shows that cutting 16 % of the fills is not the lever.

## 4. Step 3: the per-tile dirty walk (designed, not implemented)

`dw` is no longer the top source after steps 1-2 (12.7 % of the fills, `shd` 21.9 %), so by the brief's own condition it is not implemented. The design, for whoever wants it: a shared walker needs
the tile's dirty words at a tile-relative position, i.e. the clusters of one tile in a run of whole words (pad each tile's cluster ids to a multiple of 64; with the canonical blocks every tile has the
same cluster count) and one entry table per tile (`[&ShD<D0>; C]`, position -> the cluster's entry); the walker is `dwt(s, k, wbase, &TILE_t)`: for the words of the tile, `tzcnt` over the set bits
(ascending, like the table form of `dw`), clear the bit, `(e.f)(s, k, e)`. It replaces `dw`'s 12 226 bit tests (2x2; ~40 bytes each) by one loop and a table of 3 000 pointers per tile, but it
keeps the tile-after-tile order that this lane shows is the reason the shared code is fetched again; combined with the interleaved block order the walker would have to run the words of all tiles
in an interleaved order too (word j of every tile in turn), which the interleaved cluster ids already give for free (adjacent bits) without a walker. The saving is bounded by `dw`'s 12.7 %
of the fills and a share of its 11 % of the instructions, less than the +10.9 % instructions that remain.

## 5. What is left, if the work is to continue

* The only structural fix of the instruction bill is a **per-instance state layout**: one struct per tile (identical type for identical tiles), the shared body taking `&mut Tile` (plus the few
  globals), so that the field offsets are constants of the shared text and the entry holds only the literals that differ. That is how Verilator's `this` pointer works and why its text for 16 tiles is
  15 MB. `sshare` can already tell which places are the same in every member (this lane's uniform positions); a place whose member offsets differ by one constant per alignment class would follow from
  a tile-contiguous `split_state` (`tidy.rs`, groups cut at instance boundaries instead of every N fields).
* Interleaving by block gathers little because one core does the work on cmark; a workload where all tiles run (a many-core coremark) is the one on which sharing + interleaving could pay.
* The default-on question is closed for now: `CARC_SSHARE_INST=1` stays opt-in.

## 6. Tests and checks

* `sshare::tests::a_shared_callee_is_called_through_its_entry` (entries, `ecu` call, no `static C: [fn(` table, the old convention behind `ent: false`),
  `what_every_instance_has_alike_stays_in_the_text` (constants/offsets/callees that are the same in every member are in the text, the others renumbered; `uni: false` puts everything back in the entries),
  `mincut::tests::the_copies_of_a_block_are_put_next_to_each_other`.
* `xspec.rs::the_units_and_clusters_of_instances_of_one_module_are_shared_functions` (reducer `tests/sv/xspec_sshare_inst.sv`, four tiles, other constants and X states each, `CARC_XB_CHECK=1`): native
  == interpreter with the entries, with `CARC_NO_SSHARE_ENT=1` (the tables of v9-bp16, no `ShE` in the source), and **red** with `CARC_SSHARE_UNSAFE` (the first member's entry for all); asserts entries
  exist, a shared cluster calls a shared callee through its entry, and no `static X: [fn(` / `static B: [fn(` table is left. `identical_tiles_get_identical_clusters_with_canonical_block_keys` still passes
  with the interleaved order on (native == interpreter). 126 `carc-codegen-native` lib tests, the filtered xspec set (6), fmt, clippy `-D warnings` on the crate pass.
* Defaults unchanged: gen-only runs of EL2, BlackParrot 1x1 and E902 with this branch and with main 16d1fe6e give byte-identical generated crates (`diff -rq`: only the binary-name hash in
  `n_top/Cargo.toml` differs); the 1x1/EL2 rule is the existing one (instance bodies are shared only from 256 MiB of source and only with `CARC_SSHARE_INST=1`), so the single-tile designs keep the
  generated text of main. The forced thunk-free 1x1 (`CARC_SSHARE_INST_MIN=0`) compiles and runs cmark (335 022 ticks against Verilator's 335 015 in the two-state build; the 1x1 base was not rebuilt, so the 7 ticks are not attributed). The 2x2 stdout of every variant equals the 2x2 base's.
