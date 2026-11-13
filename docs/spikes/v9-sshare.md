# v9-sshare: one function per class of four-state unit bodies

Base 652c938f (integ/v87). CPUs 24-27, measurements on CPU 25: **min and median of 11 interleaved runs** (7 for C906 cmark), Verilator two-state of the same set, **noisy** (other
lanes' gates on the sibling and the neighbours: spread inside a set 8-60 %; instructions are exact). Scratch `/mnt/ssd/carc-lanes/v9-sshare` (deleted at hand-back).
Generator: `crates/carc-codegen-native/src/sshare.rs`, run after the state split (`tidy::split_state`) so the field paths `s.g<N>.qv<V>` and their types are known.

## 1. Census (generated crates of the base, `u<d>_<u>_s` = four-state body, `_f` = fast body)

| design | `_s` functions | source | distinct: fields set aside | + bitmap bits / callees | + typed literals | all digits |
|---|---:|---:|---:|---:|---:|---:|
| C906 | 43 120 | 27.3 MB | 43 120 | 15 311 | **4 611** | 2 505 |
| EH2 asic | 33 014 | 24.9 MB | 33 014 | 13 002 | **2 712** | 1 816 |
| EL2 | 17 136 | 10.9 MB | 17 136 | 6 896 | **1 972** | 1 332 |
| E902 | 13 469 | 8.8 MB | 13 469 | 7 991 | **963** | 719 |

C906 `_f`: 43 120 functions, 17.5 MB, 14 554 after bits and locals, 13 298 with typed literals (the fast bodies keep untyped literals that differ; 2 742 up to all digits). EH2 `_f`: 33 014, 17.1 MB, 10 194.
C906 `dc<N>`: 3 255 cluster functions, `dc<N>_x` 3 075 (4.2 MB of source): one long line each, 387 and 1 260 distinct heads up to digits (the clusters are sequences of unit calls, so a cluster is
not a copy of another as a whole).

**What differs between copies of a `_s` body.** (1) The state fields it addresses (`s.g14.qv16502`): every copy differs in these and in nothing else that is structural. (2) The bit of the X-present bitmap
(`xbp(s, 161, nz)`, `xbc(s, 15)`, `(s.xb[2840] & 0x2)`): per variable, so also different in every copy. (3) The callee `xaa<N>(s)` / `xat<N>(s)` (the bit setter / tick of the instance): 6 400
bodies. (4) Integer literals with a type suffix (`Qn::<u8,1>::raw(0x1u8, 0x0u8)`, `qsel_pl(.., 6144, 5766i64)`): the offsets and the constants of the replicated module's parameters.
(5) The numbering of the locals (`v4` / `v6`): alpha-renaming. **Not different:** widths and types of the variables (the types are part of the class: a field of another type is another class), the
operations, the control flow. Constants that sit in a const-generic position (`Qn::<u32, 28>`) stay in the text.

**Executed footprint** (v9-cyc `fp.py`, LBR, C906 memcpy, 64-byte lines that execute): `_s` 250 KB of lines in 1 016 functions at the base (text 6.6 MB). With every body shared (first version): `_s` 137 KB
in 411 functions + the shared functions 34 KB (`other` 125 -> 159 KB), total 1 319 -> 1 238 KB of lines (-6 %), the `_s` text 6.6 -> 1.1 MB.

## 2. Design

One pass over the text (`sshare::share`): per `fn u<d>_<u>_s(s: &mut D<k>)` the body is normalised (a token-level rewrite, no regex) and the normalised text is the key of the class.
* the fields `s.g<N>.<f>` / `s.<f>` (names `v<N> n<N> qv<N> qx<N> nv<N> nx<N>`) become `(*sh_p<i>)`, a pointer the shared function computes from a byte offset
  (`core::mem::offset_of!(D0, g15.qv0)`); the type of every field is part of the key;
* integer literals with a type suffix outside a generic argument list, a pattern, a negative or an array length -> `sh_k[i]` (`u64`); the bit of the bitmap (`xbp`, `xbc`, `s.xb[N] & 0xM`) -> `sh_t[i]` (`u32`);
  the `xaa<N>(s)` / `xat<N>(s)` callee -> `sh_c[i]` (`fn(&mut D)`); `let`-declared locals that end in digits are renamed by order;
* bodies with a string/char literal or a `const`/`static` item are left alone (literals stay); a class of one is left as it was; **a body of fewer than 400 source bytes is left alone** and **the pass applies from 64 MB of generated source**;
* a class of two or more becomes `pub fn shs<K>(s, &T[, &K][, &C])` (the attributes of the first member: cold section, `inline(never)`), and each unit keeps its name as a one-statement
  `#[inline(always)]` function holding its tables as `static`s, so no caller changes.

Switches: `CARC_NO_SSHARE=1` off; `CARC_SSHARE_MIN=<bytes>` size from which it applies (default 64 MiB); `CARC_SSHARE_S_MIN=<bytes>` smallest body (default 400); `CARC_SSHARE_ARGS=1` passes
the values as arguments (tail call, no tables; measured, not better); `CARC_SSHARE_F_MIN=<bytes>` also shares the fast bodies `_f` of at least that size (off; measured, negative);
`CARC_SSHARE_UNSAFE=1` hands every unit of a class the table of the first one (test only).

Reducer (`tests/xspec.rs::the_four_state_bodies_of_instances_of_one_module_are_one_function`, design `tests/sv/xspec_sshare.sv`: four instances of one module with other constants and masks):
native == interpreter with `CARC_XB_CHECK=1`, the source holds fewer `shs` functions than `_s` units (red when the rule is off: `CARC_NO_SSHARE=1` has none), and the unsafe variant (wrong
instance's offsets) differs from the interpreter. Unit tests in `sshare.rs`: one text for two instances with other fields/locals/constants, other types are other classes, literal patterns and
negatives keep their literals, a comparison `v3 != 0` is not a macro call, bodies with labelled blocks are cut at their own closing brace (an earlier version cut them at the first `}` of a line).

## 3. Experiments and results (C906 memcpy +iterations=101 unless said; cycles min / median; instructions exact; `ic_cache_fill_sys` = L1i fills from beyond L2)

| variant | instructions | cycles min / med | fills beyond L2 | text+rodata | verdict |
|---|---:|---|---:|---:|---|
| base | 6.3045 G | 6.71 / 7.31 G | 445 M | 24.37 MB | |
| **all `_s` shared, u64 tables** (first version) | 6.2826 G | 6.57 / 6.63 G vs base 6.75 / 6.80 (quiet set: -2.7 % / -2.5 %) | 436 vs 444 M (-1.9 %) | 23.41 MB | small gain |
| all `_s` shared, u32 tables (`sh3`) | 6.2878 G (-0.3 %) | 6.73 / 7.14 G (+0.4 % / -2.3 %) | 441 M | 23.84 MB | noise-level |
| **bodies >= 400 bytes shared** (`sm1`, the default) | **6.2724 G (-0.5 %)** | **6.30 / 6.89 G (-6.1 % / -5.8 %)** | **413 M (-7.2 %)** | | **adopted** |
| values as arguments, tail call (`CARC_SSHARE_ARGS`) | 6.3514 G (+0.7 %) | 10.28 vs base 10.31 (heavily loaded set) | +4 % | 23.61 MB | negative: more instructions than the tables, no cycles |
| `_f` of >= 400 bytes shared too (`sf1`) | 6.4999 G (+3.1 %) | 7.03 vs 6.92 (`_s` only) | 460 vs 448 M | | negative: the hot bodies are not the replicated footprint |

C906 cmark +iterations=2 (7 interleaved, base / all shared / default): instructions 61.355 / 60.981 / **60.738 G**, cycles 53.75 / 53.02 / **51.22 G min** (**-4.7 %**), 54.15 / 54.53 / 52.29 G median (-3.4 %), branch misses
462 / 456 / 421 M (-9 %), fills beyond L2 2 848 / 2 819 / 2 718 M (-4.6 %). stdout md5 equal in every row (and equal to Verilator's).

**E902 cmark** (11 interleaved): all shared +1.8 % cycles (11.320 -> 11.528 G), +1.4 % instructions; bodies >= 400 bytes +1.9 % / +1.2 %: no L2 problem there (fills 0.9 M), so the call and the table loads are
pure cost. EL2 (L1i fills from beyond L2 are 3.6 per 1 000 instructions in v9-cyc): not worth the risk either. **The size rule (64 MB) leaves E902 (31 MB source) and EL2 (47 MB) with generated crates
identical to the base** (`diff -r` of the two generated workspaces differs only in the binary-name hash of `n_top/Cargo.toml`); C906 (113 MB) and EH2 asic (98 MB) take the pass.

**EH2 asic and EL2 could not be measured at the LRM default**: both models built from this base stop at time 0 with `DIDNOTCONVERGE ... rvtop.veer.dec.decode.i0_notbr_error` (EH2) /
`ifu.ifc.dma_stall` (EL2) before any instruction runs, with and without the pass and with `CARC_NO_WIDET_SPLIT=1` (the v9-cyc defect-1 switch); the testbench copies of `tools/bench/v9` and the harness
settings are the ones the v9 lanes used. That is a defect of the integration base, not of this pass; sharing is in the EH2 build (`shs` functions, the model compiles, stdout equals the base's).
