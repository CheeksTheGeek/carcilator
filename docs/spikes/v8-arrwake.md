# v8-arrwake: static array writes that wake dynamic waiters (the array boundary)

Lane v8-arrwake on lane/v8-arrwake (integ/v30). Status: implementation and unit tests done; regress and
OpenTitan measurements NOT done (see the end).

## Mechanism

Before: any event-driven wait on a native unpacked array (`always @(arr[i])`, an implicit `always @*` read,
`wait (arr[i])`) made the emitter refuse (`NATARR:<v>`), the array left the native fields and every static unit
touching it went to the kernel (`forced dynamic`, then the dragging of its readers/writers).

Now (`CARC_NO_ARRAY_SYNC=1` restores the old rule):
* `stat.rs` computes the waited-on native arrays (explicit event terms, reads of `Implicit` processes, `wait`
  conditions; flat designs, element <= 128 bits, <= 1024 elements, no initialiser) and emits for each
  `arr_sync<v>(s, k)`: compare with the shadow `np<v>` (last told copy) and `k.notify_elem` per changed element.
* Static writers: the array gets an `om` bit (writers mark it like any watched output); `sync_out` calls `arr_sync`.
* Event-driven writers (`body.rs` typed store and `notify_code`, `fast.rs store_arr`, blocking and NBA closure)
  call `arr_sync<v>` after the store, so dynamic writes wake waiters and keep `np` exact.
* Waiters: `hier.rs collect_rw` (implicit) and `body.rs loc_term` (explicit) push `term_nelem` (constant index of a
  one-dimensional array, element filter + value-change filter + edge of bit 0, kernel entry kind 3) or `term_narr`
  (run-time index, whole array, multi-dimensional: any element change). Out-of-range explicit index: nothing watched.
* Runtime (`kernel.rs`): `Now::Elem`, `notify_elem`, `term_nelem`, `term_narr`, deferral keeps one entry per element.
* Safety valve: an array a waiter reaches that has no `arr_sync` (not computed waited-on, wide, big, whole-array use
  by event-driven code) still gets `NATARR` and leaves the native fields as before.
* Static readers of arrays written dynamically: unchanged path (`k.dirty_in`), tested.

## Tests (red first)
`crates/carc-codegen-native/tests/arrwake.rs` (9; all fail with `CARC_NO_ARRAY_SYNC=1` except the fallback one):
explicit element waits incl. edge and unchanged rewrite, implicit constant/run-time/whole reads with wake counts equal
to the interpreter, comb element writers and array copy, dynamic writers with static+dynamic readers (blocking and
NBA), struct elements of 97 bits written per field (tl_u_o shape), row copies, 2-D 100-bit arrays, whole-array
fallback. Kernel unit test `native_array_element_notifications_wake_element_and_array_waiters`.
Observation: the interpreter wakes `always @*` on any element change for a constant `arr[3]` read; native keeps the
element filter (LRM 9.4.2.2 longest static prefix), so tests avoid counting such wakes across implementations.

## Not done
* OpenTitan census of the 107 `tl_u_o` units and hello measurement (dynamic units, activations, wall): not run,
  /mnt/bulk ran out of inodes during this lane; OT builds on /mnt/ssd/carc-arrwake were stopped on request.
* Regress (native-only, hybrid, interp) over the scheduling filter plus array filters: not run to completion.
* Full crate test run: all suites through `random` passed before the stop; `regions` .. `wide` and `static_path`
  (`--test-threads 1`) not rerun after the disk failure.
* 4-design RTLMeter A/B.
