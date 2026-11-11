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

(see below, filled in as the lane proceeds)
