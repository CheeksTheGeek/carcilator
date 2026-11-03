# v8-size2: merge of v8-size, Caliptra/OpenTitan event-kernel cost, NVDLA build

Lane v8-size2 on integ/v16. Scratch `/mnt/bulk/carc-tmp/v8-size2`; benches `/mnt/bulk/carc-bench/v8s2*`. CPUs 16-31
(shared), design builds in one `systemd-run` scope (20 GB, 32 GB for NVDLA), `CARCILATOR_CODEGEN=native`.

## 1. Merge of lane/v8-size

`kernel.rs` conflicted with v8-dumpforce: both sides' force code is kept. v8-size's one-call stores (`store_f`,
`store_fs`, `store_net_f`) discarded `nv` for a wholly forced cell; v8-dumpforce's generated store called
`k.force_shadow_put(c, nv)` there so a release returns to the drivers' value. `store_f` now does the shadow put (`store_fs`
never had one: a bit select is not a whole store; `store_net_f` keeps the driver value through `net::drive_only`).
Gate (merge commit af12abd, before any other change): native and interp regress of
`t_(force|release|tri|strength|inout|net|wire|forceable)` (160 tests) and the scheduling filter (402 tests) with no
pass->fail against `docs/regress-status-{v2,native}.tsv` (interp 100 / 269 pass, native 111 / 283 pass, all equal to the
baselines); `cargo test` of carc-codegen-native and carcilator-rt; EL2 hello identical (0.26 s) and dhry identical
(591 s); C906 hello identical.

## 2. Result per design (final binary)

| design | generated | crates | build wall | hello |
|---|---|---|---|---|
| NVDLA | 705 MB | 85 | 1 171 s (32 GB scope; 12 GB of it the generator process) | **identical**, 48.3 s (Verilator 3.14 s), 29 GB resident |
| Caliptra | 284 MB | 37 | 1 434 s | finishes in about 1 470 s (Verilator 3.4 s); stdout differs: `$urandom_range` branch and a 100x `$time` print |
| OpenTitan | 424 MB | 55 | 1 755 s (under load) | not finished in 2 400 s: 1.42 G activations, simulated time 453 k (Verilator 16.5 s) |
| VeeR-EL2 default | unchanged | 1 | 51 s | hello identical 0.18 s; dhry identical 520 s (v8-size: 789 s, RTLMeter 890 s) |
| XuanTie-C906 | unchanged | 1 | 241 s | hello identical 0.33 s |

## 3. Measured and fixed

### 3.1 Caliptra hello (event kernel)

gdb on the running model (`thread apply all bt`, 30 samples per round), then `CARC_RT_STATS` progress lines (new: one
line per 4 M activations).

| step | what the samples showed | activations/s | notifies / activation | waiters / notify | simulated ps in 600 s |
|---|---|---|---|---|---|
| base (integ/v16 + v8-size) | `check_waiter` -> `BitVec::clone`/drop per waiter | 84 k | 3.3 | 71 | 12.3 M |
| in-place compare, limb-wise `sel`/`set_slice`/`sext`, narrow-term words, store only when changed | spread over `BitVec` arithmetic, `resolve_net`, process bodies; `check_waiter` 3 of 30 samples | 140 k | 0.63 | 3.7 | 20.5 M |

Caliptra hello now **finishes**: about 1 470 s wall (Verilator 3.4 s), 206 M activations, 128 M notifies, `$finish` reached. Its
stdout differs from Verilator's in two places, neither a kernel problem: (1) `BootFSM_BrkPoint = $urandom_range(1,0)` takes
the other branch (the reference prints "Breakpoint not set; skipping BOOTFSM_GO step", this run "Polling Flow Status ...";
the random sequence is not Verilator's); (2) the `%0d` of `$time` prints 100 times the reference value
(43590000 against 435900). Both are open.

Changes: `check_waiter` compares a bit term in place (`BitVec::sel_eq`, `sel_into`); `Term` gets `n4`/`lu`/`nw` so a 1-64 bit
select of a four-state vector is compared as two plane words (test `narrow_terms_fire_like_the_general_path`); `sel`,
`set_slice`, `sext` shift whole limbs (test `sel_and_set_slice_match_bitwise`); plain bit-vector stores assign and notify
only when the value changed (`Kernel::store_c`/`store_cs`, also `store_f`/`store_fs`): a store of the held value cannot
fire any term.

### 3.2 NVDLA

`stat::plan` itself was not the cost. With flatten allowed the flat plan is made in minutes now; the 2 h 45 min was
`hier.rs` `ProcCfg { dirty: cx.dirty.clone() }`: a `BTreeSet<usize>` of the static partition's inputs cloned for each of
263 k dynamic processes (gdb: `clone_subtree` in every sample). `Plan.inputs`, `Cx.dirty`, `ProcCfg.dirty` are
`Rc<BTreeSet>`. Generation (front end to Rust) is 7 min.

Then three build failures, each found by building:

1. rustc SIGKILLed on the 25 MB `D0` state crate: `#[derive(Clone)]` of a struct with 405 000 ungrouped fields
   (`lp`, `lvi`, `ip`, `np`, `tp` level/input/trigger shadows). Without the derive the crate builds in 2 GB and 3 min.
   `tidy::split_state` groups those fields as it did `v`/`n` (test `groups_the_level_input_and_trigger_fields_too`).
2. `scan_refs` did not see `{a, b} = x` stores (an lvalue concatenation has no root), so a dynamic store to a 1024-bit
   native variable emitted `[u64; 16] as u128` (E0605, `WIDE_MISUSE_TY`): `var_cells` walks `Place::Concat`.
3. One `match` of 89 529 arms in `sync_out` (rustc SIGKILL at opt-level 0): cut into functions of 2048 arms
   (`SYNC_ARMS`); text unchanged below that size (EL2/C906 generated source identical).

Result: 705 MB generated, 85 crates, build 1 171 s in a 32 GB scope (the 20 GB scope was SIGKILLed twice before fixes 1 and 3;
the generator process itself holds 12 GB while cargo runs, since the elaborated design lives in the caller), **hello
identical to Verilator: 48.3 s against 3.14 s, 29 GB resident**.

## 4. Not done

* Sharing code between instances of one Definition, and the scope-keyed `export "DPI-C"` table that would let OpenTitan
  flatten: not started (each needs a per-instance parameter block / scope table across carc-schedule, carc-ir
  `DpiExport` and the export dispatch in `dpi.rs`; measured only, see v8-size section 5).
* Caliptra's run time is spread over `BitVec` operations in dynamic process bodies (about 7 us per activation, 40 k
  activations per clock): further gains need the static path (blocked by the testbench's `force`) or typed narrow code in
  the dynamic emitter.
