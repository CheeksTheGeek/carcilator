# Porting rules for pcieVhost -> Rust (every agent reads all of this)

C source of truth: `/root/lab/pcievhost-oracle/src` (read-only for you; a detached worktree of the fork at `da59299`).
C tests: `/root/lab/pcievhost-oracle/test/kat/*.c`, `/root/lab/pcievhost-oracle/test/flitfec/test_flitfec.c`.
Rust crate: `crates/pcievhost` (GPL-3.0-or-later). Plan and gates: `PLAN.md`.

## 1. What "done" means

A module is done when, in your branch:
1. every C function of your files has a Rust port in your module(s), with a `// C: <file>:<Function>` line above it;
2. every C known-answer test that exercises your files is ported to `crates/pcievhost/tests/kat_<test>.rs` with the same
   vectors and the same expected values (G1), and passes;
3. a differential test `crates/pcievhost/tests/diff_<module>.rs` drives the C functions (through `pcievhost-cref`) and your
   Rust functions with the same deterministic pseudo-random inputs (at least 10 000 cases, or every input for small domains)
   and asserts equal outputs and equal state afterwards (G2). Header-only C functions get exported wrappers appended to
   `crates/pcievhost-cref/c/shims.c` under a comment naming your module; their `extern "C"` declarations go in
   `crates/pcievhost-cref/src/<module>.rs` (one file per module, already created);
4. `cargo test -p pcievhost` and `cargo clippy -p pcievhost --all-targets -- -D warnings` pass;
5. you committed on your own branch.

Compiling is not done. A test you weakened to make it pass is not done.

## 2. Behaviour

* Byte for byte the C behaviour, including integer widths and wrapping (use `wrapping_*` where C wraps, `as` casts where C
  truncates, signed `>>` where C shifts a signed value), evaluation order, and floating point: same operations in the same
  order; `sqrt`/`fabs`/`ceil` are Rust's; `erfc`, `cos`, `sin`, `pow`, `log`, `log10`, `fmod`, `lround` come from
  `crate::libm` (glibc's, bit-identical). Never use `mul_add` unless the C does `fma`.
* Printed output (`VPrint`/`printf`) goes through `crate::vprint!` with the identical format (field widths, `%x` vs `%X`,
  `%f` precision, colour escape strings).
* Bugs in the C are ported as bugs; note them with `// C-BUG:` and do not fix them.

## 3. Shape

* One Rust function per C function, named in snake_case (`Gen3ScrambleByte` -> `gen3_scramble_byte`). Keep the C argument
  order; drop `node` (see state below).
* No mutable globals, no `static mut`, no `unsafe` (except `crate::libm` and later the DPI glue). Immutable tables: `const`,
  or `static` built once with `std::sync::OnceLock` (the C `gf_ready`/`Gen3SeedTableReady` lazy tables).
* Per-node mutable state (C arrays indexed by `node`, or by `node` and lane): one `pub struct` per module with
  `#[derive(Clone, Debug)]` and a `Default` (or `new()`) equal to the C static initial values; functions take `&mut` of it
  in place of `node`. The engine (`node::Engine`) owns one of each. The state type names are fixed (section 5).
* Process-global mutable state that both nodes read and write (rare; e.g. `si_margin.c`'s `g_ber_target`): put it in your
  module's `...Shared` struct, take `&mut ...Shared` explicitly, and list it in your module doc. Do not silently make it
  per-node.
* Pointers into arrays become slices plus indices; `-1`-terminated arrays stay terminated (`types::PKT_TERMINATION`).
  Packets are `types::Pkt` in a `types::PktSlab`; a packet pointer is a `types::PktId` (see `types.rs`).
* `memcpy`/`memset` become slice copies/fills of the same lengths.
* Public items get one doc line saying what they are; keep the C comments that explain spec behaviour (with their spec
  page references), drop comments that only describe C mechanics.

## 4. Process (agents)

* Work only in your own worktree and branch. Never run `git reset --hard`, `git checkout <other branch>`, `git stash`,
  `git worktree remove`, or anything that touches another worktree or branch. Never edit files outside your module(s), your
  tests, and your `pcievhost-cref` file(s), except appending to `shims.c` under your module's comment.
* `lib.rs` and `si/mod.rs` already declare every module; do not edit them.
* Build with `CARGO_TARGET_DIR=/mnt/bulk/carc-target/carc-models-<your group>` and `taskset -c 1-3`; keep `-j` at 3.
  Nothing writes into `/tmp` or `/dev/shm`.
* If a type from another module is missing, define the smallest local stand-in, mark it `// CONTRACT:`, and report it.

## 5. Contract: module paths and per-node state types

| group | Rust module(s) | C | per-node state type(s) |
|---|---|---|---|
| A1 | `pcicrc32`, `codec`, `codec_gen3`, `framing_gen3` | pcicrc32.c, codec.c, codec_gen3.c, framing_gen3.c | `codec::CodecState` (C `CodecState_t`), `codec_gen3::Gen3State` (`Gen3Lfsr`, `Gen3PrecodeBit` of one node), framing state as `framing_gen3::*` types named after the C typedefs |
| A2 | `fec`, `flit6_codec`, `flit`, `flit_stream`, `flit_dlp`, `tlp_prefix`, `gen6_flit` | fec.c, flit6_codec.c, flit.c, flit_stream.c, flit_dlp.h, tlp_prefix.h, gen6_flit.c | `flit_stream::FlitTxStream`, `flit_stream::FlitRxStream` (C `FlitTxStream_t`/`FlitRxStream_t`); other C typedefs keep their names without `_t` |
| A3 | `gen6_nego`, `mod_ts`, `ts_retimer`, `skp_sched`, `ltssm_rate` | gen6_nego.c, mod_ts.h, ts_retimer.h, skp_sched.h, ltssm_rate.h | `mod_ts::ModTsApCtx`, `ts_retimer::TsRetimerLatch`; others after their C typedefs |
| A4 | `si::codec_si`, `si::channel`, `si::eq`, `si::noise` | codec_si.c, si_channel.c, si_eq.c, si_noise.c | `si::codec_si::SiNodeState` holds every per-node SI array of these files (`SiState[dir][node][lane]` -> `[dir][lane]`, `SiNodeParams`, `SiNodeInited`, `SiChan`, `Eq`) |
| A5 | `si::{margin, com, pam4, stateye, compliance, gen7, ssc}` | si_*.c | adds its per-node arrays to `SiNodeState` as fields of new structs (`si::pam4::Pam4NodeState`, `si::margin::MarginNodeState`, ...) that `SiNodeState` holds |
| E0 | `node`, `utils` | pcie_utils.h/.c, `PcieModelState_t` and every per-node static of the engine files | `node::Engine` |
| E1 | `pcie` | pcie.c | (fields of `Engine`) |
| E2 | `ltssm` | ltssm.c | (fields of `Engine`) |
| E3 | `displink`, `mem` | displink.c, mem.c | (fields of `Engine`) |

The engine (E groups) is `impl Engine` blocks spread over `utils.rs`, `pcie.rs`, `ltssm.rs`, `displink.rs`, `mem.rs`.

## 6. Engine rules (E groups)

* **async set.** Exactly the functions `python3 tools/async_set.py` lists are `async fn` (it walks the call graph from the
  lane-output loops of `SendPacket`, `SendOs`, `SendTsInternal`), minus the receive path below. Every other function is
  synchronous. A lane exchange is `self.port.vwrite(LINKADDR0 + lane, code, lane != width - 1).await`.
* **Delta exchanges** (`VWrite`/`VRead` with a non-zero `delta` literal: `LINK_STATE`, `GEN2_CLK`, `CLK_COUNT`, ...) are
  `self.port.access_now(addr, data, we)`, synchronous.
* **Stops.** `VWrite(PVH_FATAL|PVH_STOP|PVH_FINISH, 0, 0, node)` is `self.port.stop(addr)` followed at once by a `return`
  (with the function's default value) from the calling function. It is synchronous, so error paths and `CheckContDisp` do
  not make their callers `async`. In C the thread never came back from that exchange; the model is built with
  `panic = "abort"` so nothing may unwind: after `stop` the node's register accesses are ignored and its printing is
  muted until its next `.await`, where the runner drops it. Never `panic!`/`unwrap` on an error path the C handles with a stop.
* **The receive path is synchronous.** `ExtractPhyInput` and everything it calls (`ProcessInput`, `ProcessOS`,
  `UpdateConsumedFC`, `PcieSendErrMsg`, `CheckDelayQueue`, `CheckSkips`, ...) run inside `SendPacket`/`SendOs`/`SendTs`, which
  set `draining_queue`, so every send they make is a queue-only enqueue. Port those sends as calls to synchronous
  enqueue-only helpers (e.g. `send_fc_queued`, `message_queued`), and `assert!(self.draining_queue, "...")` where C passes
  `draining_queue` as the `queue` argument: if C could ever reach `SendPacket` there, the port panics rather than diverging.
* **Queue-only sends (`_q`), the E0/E1 contract.** The receive path calls these `pcie.c` functions, always with
  `queue = true` (or `draining_queue`, which is set there): `SendFC`, `Message`, `MessageVendorDigest`, `MemWriteDigest`,
  `PartCompletionDelay`, `PartCompletionLockDelay`, `FlitCarrierEmit`, `FlitStreamAck`, `FlitStreamReplayFrom`,
  `FlitStreamSendAckNak`. Group E1 provides for each a synchronous `pub fn <snake_name>_q(&mut self, <the same arguments
  without queue>)` (same return type) that does exactly what C does with `queue = true`; the `async fn <snake_name>` calls
  it and then, when `queue` is false, `self.send_packet().await` where the C sends. If the C would reach `SendPacket` even
  with `queue = true` (`WaitTxSeqWindow` with a full sequence window), the `_q` variant does what C's re-entered
  `SendPacket` does: print `"SendPacket: %s***Error --- Re-entered SendPacket() at node %d%s\n"` and `self.port.stop(PVH_FATAL)`.
  Group E0 calls only the `_q` variants from the receive path. Functions that pass a literal `true` for queue everywhere
  (`FlitStreamAck`, `FlitStreamReplayFrom`, `FlitStreamSendAckNak`, `FlitCarrierEmit` from them) may be fully synchronous.
* **`VPrint` is `printf`** (`crate::vprint!`); `DebugVPrint` compiles to nothing in the oracle build: drop it.
* **Packets.** `malloc` of an `sPkt_t` + data is `self.pkts.alloc(Pkt { .. })`; `DISCARD_PACKET`/`CheckFree` is
  `self.pkts.take(id)`; `&this->AckHolder` is `ACK_HOLDER` (its data is the slab slot's own `data`).
* **User callbacks** (`vuser_cb`, `vuser_os_cb`, `vuser_flit_cb`): take the `Option` out of the field, call it, put it back if
  the field is still empty. A received packet given to `vuser_cb` is moved out of the slab (`take`) and passed by value.
* **Holding `&mut self` across `.await`** is fine: the engine is owned by its node's program future.
* **Process-global C state used by the engine:** the display format strings (`fmtupstr`, ... in displink.c, set once by
  `ConfigDispFormat`) become fields of `Engine` initialised identically in each node; `si_margin.c`'s globals per section 3.

## 7. Scenario rules (S lanes)

A scenario is `verilog/test/<name>/` of the fork (`VUserMain0.cpp` = node 0 via the C++ `pcieModelClass`, `VUserMain1.c` =
node 1 via the C API). Its port is `crates/pcievhost-scenarios/src/<module>.rs` (already registered in `lib.rs`; the stub
stops with PVH_FATAL), two `pub async fn`s `host(port, node)` and `endpoint(port, node)`.

**Template:** `src/usercode.rs` (the Gen1 baseline, G3-green). Helpers: `src/common.rs` (glibc `rand()`, scoreboard,
reset IRQ, type-0 config space). The C++ class is `src/model.rs` (`PcieModel`, generated: every C++ default argument is
spelled out; check each call's overload/argument order against `pcieModelClass.h` of the fork). The C API is
`pcie.e.<snake_name>` on the `Engine`.

**Done = G3 PASS:** `oracle/g3.sh <name>` (b2b harness + `oracle/compare.py` against the golden run in
`/root/lab/carc-models/oracle/runs/<name>`) prints `G3 PASS`, and the scenario's own verdict lines (`SCOREBOARD: ...`, the
`PASS`/`FAIL` prints) match the oracle `log.txt`. Lane traces must be equal on every compared edge of both nodes, and the
run must end on the same edge.

**Port faithfully:** same call order, same `tag++` points, same buffers (`common::rand()` is glibc's `rand()`, one shared
sequence per process: if both C nodes call `rand()` the interleaving is the simulator's; note it if it matters), same
prints (`vprint!` with the C format turned into Rust `{}`; the display log should diff clean apart from same-edge
interleaving of the two nodes' prints). `VWrite(PVH_FINISH/STOP/FATAL)` → `port.stop(addr::...)` then `return`.
`VTick(n)` / plain `VWrite(addr, data, 0)` → `port.vwrite(..).await` (one clock); `delta = 1` → `port.access_now`.

**When G3 fails, find the first divergent edge and the first divergent event; never guess:**
1. `compare.py` prints the first divergent edge per node. Diff the display logs per stream (PCIED0/PCIEU1) to see the
   first differing packet.
2. Instrument both sides with the SAME print, gated on `PVH_DBG` (Rust: `if std::env::var_os("PVH_DBG").is_some() {
   eprintln!(..) }`; C: `if (getenv("PVH_DBG")) fprintf(stderr, ..)`), keyed by node and `TicksSinceReset`, at the
   decision that differs (queueing, Ack/Nak, FC update, LTSSM transitions...). Line them up: the first differing line is
   the bug.
3. The C oracle you instrument must be YOUR OWN COPY (the shared tree is read-only for lanes):
   `cp -r /root/lab/pcievhost-oracle /root/lab/vproc $SCR/` (keep them siblings: the makefile uses `../../../vproc`),
   then in `$SCR/pcievhost-oracle/verilog/test`: `rm -f ../../lib/libpcievhost.a ../../lib/obj/*.o libvproc.a obj/*.o;
   rm -rf ../../../vproc/test/obj work; PVH_DBG=1 taskset -c 1-3 make -f makefile.verilator USRCDIR=<name> run`.
4. Remove every debug print before committing.

**Engine bugs** found this way are fixed in the engine (`crates/pcievhost/src/*.rs`) as the C does it, in a SEPARATE commit
titled `engine: <what>` whose message names the scenario, the edge, the C line and the evidence (the lined-up debug
output). Keep engine fixes minimal and C-faithful; never special-case a scenario in the engine. Re-run `oracle/g3.sh
usercode` after any engine change (it must stay PASS) and `cargo test -p pcievhost`.

Example (found on `usercode`): CLK_COUNT read during edge N must return N (the oracle reads it after the edge's
non-blocking update), else TicksSinceReset is one low and the `% HdrConsumptionRate` FC phase moves an UpdateFC ahead of an
Ack.
