# v8-size: making OpenTitan, XuanTie-C910, Caliptra and NVDLA build

Lane v8-size, main 2356429. Scratch: `/mnt/bulk/carc-tmp/v8-size` (generated crates and logs), per-design
generated sources were produced with `carcilator --binary` and a stub `cargo` for generation-only runs.

## 1. Where the bytes are (generation only, `CARCILATOR_CODEGEN=native-only`, RTLMeter flags)

All four designs take the hierarchical event-kernel emitter (`hier.rs`), not the static path:

| design | why not static | generated Rust before | after this lane |
|---|---|---|---|
| Caliptra | `force`/`release` in the testbench disables the static partition for the whole design | 490.5 MB (one 65.9 MB function) | see section 4 |
| OpenTitan | aliased port in the static path; flatten refused: `export "DPI-C"` outside the top (one per `prim_util_memload`/`ibex_if_stage`) | 498 MB | see section 4 |
| XuanTie-C910 | aliased port; flatten refused: instances with different time units | 857 MB | |
| NVDLA | same as C910 (`10ps/1ps` std cells under a `1ns/1ns` top) | ~1.8 GB | |

Item histogram of Caliptra (`tools/codesize/items.py`): `pi<inst>_<n>` process functions 79%, `ti` event-term
functions 6%, per-instance `WI<i>` struct + impl 4.7%, frames 3%, `start_p*` 2%. OpenTitan: process functions 80%
(387 849 of them, 1 KB average), `impl WI` + `struct WI` 10% (39 379 instances), `start_p*` 5%.

## 2. What was wrong, and the changes

1. **A 65 536-entry RAM cleared by `'{default:'{default:8'h00}}` was one write per element** (`carc-elab`
   `pattern()`): one Caliptra process function was 65.9 MB / 1.31 M lines, 14% of the whole design, and a
   single rustc item no crate split can divide. A constant default/replicated pattern over >= 16 elements now
   lowers to a fill loop (`FILL_LOOP_MIN`). Test: `carc-elab` `large_default_pattern_is_a_fill_loop` (CIR has
   under 16 element writes, interpreter prints the same values). Generation time 297 s -> 62 s.
2. **Force-aware stores** (`body.rs` `store_core`): a model that uses `force` spelled five lines (about 450 bytes)
   around every store; 242 000 of them were 112 MB of Caliptra. A plain bit-vector store is now
   `k.store_f(cell, &mut slot, nv)` / `k.store_fs(..)` (carcilator-rt `Kernel`), a net driver store is
   `net::drive` / `net::drive_only`. Native regress `t_(force|tri|strength|inout|net|wire)`: 90 pass, no pass->fail
   vs `docs/regress-status-native.tsv`.
3. **Crate graph** (`crates.rs`, new): a generated source of 64 MB or more (`CARCILATOR_SPLIT_MIN`) is cut into
   library crates of about 8 MB (`CARCILATOR_CRATE_BYTES`) along the items' own reference graph (Tarjan SCCs,
   dependencies first; every `impl` stays with its type; `use`/macros copied to each crate; everything `pub`).
   rustc then holds about 2 GB per crate instead of the whole design, and cargo builds independent crates in
   parallel. A library item that needs something pinned to the binary (`main`, `#[no_mangle]`, `extern`,
   `#[used]`) refuses the split. Not used with DPI, VPI, a C++ main or `main_tail` (those keep one crate).
4. **Shared instance structs**: instances whose `WI<i>` struct and impls are identical share one type
   (`pub type WI<n> = WI<first>`): OpenTitan 51 MB of struct/impl text -> 8 MB.

## 3. Measured and estimated limits

* rustc needs about 190 B/B (about 2 GB for an 8 MB crate); the crate graph removes the OOM but not the
  build time, which is proportional to the bytes: Caliptra split into 48 crates builds at -j4 on the shared CPUs
  16-31 in the time given in section 4.
* Sharing code between instances of one Definition (design-v2 section 3.3) was measured on the generated text:
  with only the instance number, cell ids and driver ids as parameters, Caliptra's 156 707 process functions have
  38 554 distinct shapes (340 MB -> 161 MB, 2.1x, because 151 MB are shapes that occur once), OpenTitan's
  387 849 have 61 094 (399 MB -> 79 MB, 5x, before the 388 k per-instance spawn wrappers). Not implemented: it
  needs per-instance storage reached through pointers (aliased ports point into the parent) and a per-thread
  parameter block in the kernel.
* `export "DPI-C"` outside the top blocks flattening of OpenTitan; hoisting it needs a scope-keyed export table.
* Mixed time units (C910, NVDLA): `flatten` refuses them. The hierarchical emitter already scales delays per
  instance (`Cx::enter`), so the builds do not need flatten for that; flatten with mixed units would need the
  delays of the coarser definitions multiplied into the finest unit and `$time`/`%t` users excluded.
