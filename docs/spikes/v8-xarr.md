# v8-xarr: arrays of wide four-state elements get a fast body (per-array X-present bit)

Base integ/v70 edd0bb3d. Goal: the 413 (of 531) units without a fast body because they touch an unpacked array of
four-state elements wider than 64 bits (`fast.rs var_loc`), plus the 22 "four-state array too long for the entry test".

## 1. How X presence is tracked today, and every path that stores into an unpacked array

### 1.1 Presence tracking

* Scalars / vectors: a two-plane native variable is split into `qv<N>` / `qx<N>`; a bit of the X-present bitmap `s.xb`
  (`fast::xbit`, `xb_test`) is set exactly when the unknown plane is non-zero (`CARC_XB_CHECK` verifies equality). `s.xn` counts set
  bits, `s.cx[k]` counts set bits of each set a cluster tests (v8-xfloor); `xbp`/`xbc`/`xflip` (generated, `stat.rs`) keep both.
* A unit entry (`stat.rs dual_unit`) ORs one test per input read by the fast body: the bit for a split variable, the unknown limbs
  that cover a constant select of a wide one, and for an unpacked array of two-plane elements `xarr_unk_test`: a scan of
  every element's unknown plane (`XARR_SCAN_MAX = 64` elements; longer arrays with a run-time index get no fast body), or, for
  constant element reads (`XSpan::Elem`, at most 8), a test of those elements. Clusters (`dc<N>`) merge the bit tests of their units.
* Arrays of elements wider than 64 bits had no fast reader or writer at all (`var_loc`).
* Arrays have a bit allocated in `QBIT` (every variable of `quad_native_set`) but nothing maintained it.

### 1.2 Every path that stores into a two-plane unpacked array (storage `s.v<N>`, element packed `[val|unk<<qw]` up to 64 bits, `[u64; 2K]` above)

| # | path | file | X possible |
|---|---|---|---|
| 1 | four-state body, blocking and NBA, element / bits / lvalue concat parts | `fast/quad.rs store_qa_src` (-> `store_qa_wide`, `store_qa_bits`, `store_arr`) | yes |
| 2 | fast body store of a known value (whole element or constant/dynamic bits) | `fast.rs store` xfast branch, `store_ka_bits` (new `store_kw` for wide) | no: value plane, zero unknown plane |
| 3 | whole-array copy `a = b` / port copy (`emit_agg` Write of an array value) | `fast.rs emit_agg` | copies the source planes |
| 4 | constant aggregate store (`emit_agg` Write of a constant) | same | no (aggregates with X are refused) |
| 5 | NBA queue commit `q<N>` (`(pos, value, mask)`) | `stat.rs` commit (`upd`) | what was queued (paths 1-4) |
| 6 | event-driven generic store (blocking and NBA closures) | `body.rs store_core_gen` | yes |
| 7 | event-driven whole-array store (`nats`) | `body.rs emit_store` | yes |
| 8 | event-driven typed store `Qn` into an element | `body/dynq.rs emit_store_typed_q` | yes |
| 9 | `$readmemh/b` of the event-driven emitter: stores through path 6; static `emit_readmem` writes the packed storage as plain values (not a two-plane aware path; units with it keep their old behaviour) | `body.rs`, `fast.rs emit_readmem` | yes |
| 10 | initial value of the struct (`x_init`: every element X; a net array Z) | `stat.rs` struct emission | yes: the bit starts set at the default |
| 11 | DPI / VPI / force / trace | quad natives are off when VPI or trace reaches variables (`quad_static_ok`); `force` of an array is refused | n/a |

Not stores: `arr_sync`/`np` shadow copies, change snapshots `sn`, `$writemem`.

## 2. Design

**The bit.** Every two-plane unpacked array of the top struct (any element width) owns the bit its variable number already had in
`QBIT`. Invariant: *clear => no element has an unknown bit*. A set bit over a known array is allowed (verified by
`CARC_XB_CHECK` as a superset check, `xb_verify_sup`). The array starts set at the default (LRM 6.8/7.4.6), clear at `--x-initial 0`.

**Setting** (conservative, never missing a path): a four-state body store sets it when the stored value `has_unknown()`
(`store_qa_src`; a `BitVec` source sets unconditionally); a whole-array copy by a four-state body sets it when the source's bit is
set; the event-driven emitter sets it after every element store (when the element's unknown plane is non-zero) and unconditionally
after a whole-array store. Fast bodies store known data (their entry proved every input known), so they never touch the bit, which is
what makes their stores free.

**Clearing policy: a lazy rescan driven by the readers.** The guard of a fast reader tests the one bit. A reader sent to its four-state
body by the set bit counts the entry (`xat<N>`, first statement of the `_s` body); every `max(len, 8)` entries it scans the array
(`len * K` limbs, amortised K limbs per slow entry) and clears the bit if no element has an unknown bit. Justification: a store of known
data cannot clear (it does not know the other elements); a per-store counter would put a test in every fast store; the slow entries
are already the expensive path, and the scan is bounded by what they cost, so the worst case (an array that stays X forever: Vortex
RAM macros never fully written) costs K limbs per slow entry, and an array that becomes known is recovered within `len` slow entries.

**Fast bodies.** Wide-element reads (`[u64; 2K]` elements, value limbs read in place, constant or run-time index with the existing
`xguard`/`place_idx_safe` rules for an index outside the array and part selects outside the element), blocking and queued stores
(`store_kw`: value plane and zero unknown plane of the bits written; queue entries are `(pos, value, mask over both planes)` as
the four-state body's). Constant-index reads keep their per-element entry test (more precise than the bit).

**Found on the way (base bugs, fixed in separate commits).** `fast/qfield.rs write_planes`/`write_planes_bits` flipped the bitmap with
the raw `xb_put`, bypassing the cluster counters `s.cx[]` (counter != bits under `CARC_XB_CHECK` as soon as a wide split variable
is stored by a four-state body that sits in a counted set). `body/dynq.rs emit_store_typed_q` stored a wide split variable through
`&mut w.sd.v<N>`, which `qsplit.rs` refuses (every design with a testbench writing a >64-bit four-state variable failed to build).

## 3. Reducers (`tests/xspec.rs`, native == interpreter with `CARC_XB_CHECK=1`)

| test | SV | covers |
|---|---|---|
| `wide_four_state_rams_have_a_per_array_x_bit` | `xarr_wide_ram.sv` | 100- and 200-bit RAMs: initial X, known fill, X into one element after many X-free cycles read by another process (comb, constant and run-time index, clocked reader), X overwritten by known data, X index write (writes nothing), NBA of X, part-select store of X, index past the end |
| `long_narrow_arrays_and_whole_array_copies_have_a_per_array_x_bit` | `xarr_narrow_long.sv` | 200 x 8-bit array at a run-time index (was "too long for the entry test"), whole-array blocking and non-blocking copies of 70-bit arrays |
| `testbench_stores_into_four_state_arrays_set_their_bit` | `xarr_event.sv` | `initial` block stores (event-driven emitter) of X and known data into a 100-bit and an 8-bit array read by static units, at `--x-initial 0` |
| `without_setting_the_bit_on_a_four_state_store_the_wide_ram_reducer_fails` | `xarr_wide_ram.sv` | `CARC_XARR_UNSAFE=noset`: differs from the interpreter (red) |
| `without_setting_the_bit_on_a_testbench_store_the_event_reducer_fails` | `xarr_event.sv` | `CARC_XARR_UNSAFE=noevent`: differs (red) |
| `a_rescan_that_clears_without_looking_fails_the_wide_ram_reducer` | `xarr_wide_ram.sv` | `CARC_XARR_UNSAFE=blind`: the rescan clears the bit while X is present: differs (red) |

`$readmemh` into a four-state array: the event-driven emitter stores through the generic element store (covered by the testbench-store
reducer); the static `emit_readmem` has no two-plane path and is not reached for quad arrays by a reducer (no file-driven reducer).
