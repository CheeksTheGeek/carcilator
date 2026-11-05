# v8-snap: loop-array change tracking and index-select loops

Branch `lane/v8-snap` (integ/v37 + v8-dispatch). Machine loaded; instructions are the reliable column.

## 1. Loop-array snapshots of the written elements only (`stat.rs`)
A cluster that writes a loop array copied the whole array at entry and compared all of it at the end (421
clusters, 849 whole-array copies in the OpenTitan build, 32..512 bytes each). The written elements come from the
units' write accesses (`Unit::writes`, in bits, divided by the element width): at most 4 element ranges, merged by
distance; whole array when the units are incomplete, a unit is not of the top definition, or the ranges cover more
than half. Single elements are emitted as `s.snN[e] = s.vN[e]` and an unrolled compare with the marks inline.
OpenTitan census: whole copies 849 -> 86 (563 single-element, 216 range copies). `CARC_SN_WHOLE=1` keeps the old code.

## 2. Index-select loops (`idxsel.rs`)
EL2 `BHT_rd_mux`: `for (j<256) if (addr == 8'(j)) rd = mem[j];` ran 256 compares and a 512-bit select per iteration
(`dc196` 6.4 % of EL2 dhry). A block `S` on every edge into the loop header sets the induction variable to the next
iteration a guard can take (min over guards of the invariant operand in `[iv, N)`), the loop stays as written. Conditions
are in the module doc (guards `inv == trunc(iv)`, `N <= 2^m`, regions of pure ops and blocking writes, invariants
not written by regions, no alias ports). `CARC_NO_IDXSEL=1` keeps the loop. Entry point: `fold_bit_loops`.

## 3. Measurements (min of 3 interleaved rounds, one core; outputs identical)
| design | instr G base -> new | cycles G base -> new |
|---|---|---|
| EL2 dhry x100 | 4.111 -> 3.899 (-5.2 %) | 1.960 -> 1.835 (loaded; -6 %) |
| E902 cmark | 12.367 -> 12.367 | 6.29 -> 6.31 (same code, layout noise) |
| C906 memcpy x140 | 5.491 -> 5.431 (-1.1 %) | 3.687 -> 3.654 |
| E906 cmark x2 | 35.450 -> 35.450 | 20.08 -> 19.96 |
| OpenTitan hello | 24.218 -> 20.225 (-16.5 %) | 10.19 -> 9.84 (-3.5 %, min; later rounds 16.2/17.1 -> 12.5 loaded) |

OpenTitan stdout equals Verilator's `vl.out` for both. EL2 `icmiss` rose 5.2 -> 8.6 M (code layout), cycles still fell.

## 4. Tests
`static_path::loop_array_snapshot_covers_the_written_elements_only` (red first: 2 whole copies before),
`tests/idxsel.rs` (4 tests: EL2 shape, qualifying shapes, unsigned-bound cast, five loops that must stay loops;
written after the implementation, not red first). `cargo test -p carc-codegen-native -p carcilator-rt`: 464 passed, 0 failed.
Scheduling filter -j 2: interp 268/402 and native 284/402 pass, identical to v8-dispatch, 0 pass->fail.
