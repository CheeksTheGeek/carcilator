# v6-codesize: where the generated Rust's bytes and build time go

Lane v6-codesize, main d21cb6d. Tools: `tools/codesize/{items,lines,dup}.py` (run on a generated `main.rs`).
Subject: VeeR-EL2 `default` (RTLMeter, `CARCILATOR_CODEGEN=native-only`, `--main --timing`), 12.7 MB / 441 680 lines
in one `c/n_top/src/main.rs`; the schedule says "no per-Definition static schedule (aliased port in the static
path); flatten: 18744 static units", so the whole design is ONE Definition (`D0`, 15 727 fields, 18 744 units).

## 1. Byte breakdown (EL2 default, 12 719 609 bytes)

| item | bytes | share | notes |
|---|---:|---:|---|
| static unit functions `u0_N` (18 744) | 6 718 342 | 52.8% | 360 B / 15.7 lines per unit |
| `dwN` activity dispatchers (245) | 1 811 781 | 14.2% | `match bit { n => { let o = s.vX; u0_N(s); if s.vX != o { s.dm[..] \|= .. } } }` |
| `wiN_init_N` (6, dynamic-world initialisers) | 1 162 687 | 9.1% | `BitVec::from_planes(..)` literals |
| other root items (main, World, consts, ...) | 695 951 | 5.5% | |
| `struct WI0` (16 525 fields) | 391 507 | 3.1% | one `BitVec`/`Vec` per dynamic variable |
| `impl D0` (`D0::new`, 15 733 field literals) | 356 617 | 2.8% | |
| `struct D0` | 312 061 | 2.5% | |
| `grpN_N` clocked groups | 235 858 | 1.9% | |
| `setchunk_N` + `icochunk_N` (77) | 380 828 | 3.0% | the same units called a 2nd and 3rd time |
| `pN` coroutine processes (49) | 162 536 | 1.3% | |
| the rest (loops, helpers, ...) | ~0.5 MB | ~4% | |

Inside the unit functions (6.68 MB, `tools/codesize/lines.py`):

| line kind | lines | bytes | share |
|---|---:|---:|---:|
| `let vN: T = <expr>` (op results) | 50 934 | 2 244 995 | 33.5% |
| fn header / `#[inline]` / braces | 66 258 | 814 400 | 12.2% |
| `let vN: T = s.vM;` (field loads) | 30 518 | 701 891 | 10.5% |
| `let vN: T = 0x..;` constants (many unused) | 25 353 | 568 107 | 8.5% |
| `s.vN = ..` stores | 18 257 | 484 647 | 7.2% |
| `let mut vN: T = 0;` (multi-block units' declarations) | 23 305 | 484 056 | 7.2% |
| `return;`, `blk = N; continue 'run`, `match blk` arms | ~45 000 | ~0.8 MB | ~12% |

Duplication (`tools/codesize/dup.py`): 16 155 of the 18 744 units are `#[inline]` (<= 40 ops) and each is
called from three places: its `dwN` arm, one `icochunk_N` and one `setchunk_N` (15 467 / 15 132 / 15 068 calls), so
LLVM sees about 3 copies of every small unit. Distinct unit bodies with field numbers normalised: 9 071 of 18 744
(4 218 with constants normalised too). That is the saving a per-Definition (instance-shared) layout could reach
for this flattened design: about 50% of the unit bytes, not 30x. The design is mostly a single core, so
instance sharing is not the main cause of the 30x gap to Verilator on EL2; verbosity and what rustc does with
it are.

## 2. Where rustc's time goes (EL2 default, stable 1.97.1, `-Ztime-passes`, 16 CGUs, opt-level 2)

Baseline: 8 m 31 s wall (508 s of rustc), of which **LLVM_passes 468 s (92%)**; the front end is 40 s
(type_check 12.9, MIR borrowck 7.4, codegen_crate 4.7). `user` 9 m 35 s is about equal to wall: the LLVM work
is on **one thread** (`opt cgu.03` = 365+ s) while 15 cores idle.

Experiments (same `main.rs`, all measured):

| variant | wall | what it shows |
|---|---:|---|
| baseline, `codegen-units=16` | 8 m 31 s | |
| `codegen-units=128` | 7 m 49 s | more CGUs do not help: one item dominates |
| every `#[inline]` unit made `#[inline(never)]` | 8 m 03 s | inlining 3 copies of the small units is NOT the cause |
| `D0::new` built with `write_bytes` + the 40 non-zero fields | 7 m 57 s | the 15.7k-field literal is NOT the cause |
| `World.i0: ManuallyDrop<WI0>` | **1 m 03 s** | the cause |

Unoptimised-IR instruction counts per function (`--emit=llvm-ir -Copt-level=0`): `drop_in_place::<WI0>` **231 321**
instructions in one function (one `invoke` with an unwind cleanup edge per field of the 16 525-field struct),
`D0::new` 31 904, `static_eval` 27 565, `wi0_init_N` 18 000 each, `grp8_N` 14 000 each; every unit is < 6 400.
The drop glue of the big per-instance storage struct `WI0` (all `BitVec`/`Vec` fields) is a single function that
no CGU split can divide; at opt-level 2 it costs ~7 of the 8.5 minutes.

## 3. Fix 1: do not generate drop glue for huge storage structs

`hier.rs`: a per-instance storage struct `WI<i>` with more than `GenOptions::no_drop_fields` (1024) fields is stored as
`std::mem::ManuallyDrop<WI<i>>` in `World`. The world lives until process exit, so its heap is reclaimed by the OS;
small structs keep their glue (no behaviour change for them).
