# carc-models: protocol, bus and memory models for Carcilator

Status: plan, 2026-11-26. Owner: Chaitanya Sharma. Home: `models/` of the Carcilator repository.

## 1. Why

Carcilator turns SystemVerilog into Rust, the way Verilator turns it into C++. A Rust model of a protocol partner can therefore
live in the same crate as the generated design: one process, one compiler, calls that rustc can inline. pcieVhost showed the
value of the idea on Verilator (a C PCIe link partner driven by a user C program through VProc and DPI). This library takes it
to its end:

* every major memory, bus and interface standard, as software models in Rust;
* each model attached to the user's RTL at whichever layer the user's design stops at;
* the user's RTL simulated exactly (four-state, IEEE 1800-2023), the model side at native Rust speed;
* designs that depend on vendor or ASIC IP (DDR controllers and PHYs, PCIe hard blocks, HBM stacks) run in an RTL simulator,
  and the user's RTL is verified against industry-standard partners.

## 2. Scope (the whole library)

| family | generations | layers (see section 3) |
|---|---|---|
| PCIe | Gen1 - Gen8, flit mode, CXL later | lane symbols / SerDes, PIPE (`crates/pcie-pipe`, `docs/design/pcie-pipe.md`: Gen1/Gen2 done, Gen3+ open), transaction (TLP AXI-stream, XDMA/QDMA-shaped, P-tile/R-tile-shaped) |
| DDR | DDR, DDR2, DDR3, DDR4, DDR5, DDR6 | DRAM pins (device), DFI (PHY + DRAM), controller ports (AXI / MIG- and EMIF-shaped) |
| LPDDR | LPDDR2 - LPDDR6 | as DDR |
| GDDR | GDDR, GDDR2 ... GDDR7, GDDR7X/8 as published | as DDR |
| HBM | HBM, HBM2, HBM2E, HBM3, HBM3E, HBM4 | channel / pseudo-channel pins, DFI-like, AXI-port controllers |
| later | CXL.io/.mem/.cache, USB 2/3/4, Ethernet MAC/PCS (10G-800G), AXI/AHB/APB/ACE/CHI (AXI3/4/4-Lite/5 + AXI4-Stream done: `crates/amba`, `crates/amba-carc`, `docs/ref/axi/`; AHB/APB/ACE/CHI open), I2C/SPI/UART/JTAG, MIPI, UCIe | per family |

## 3. Architecture decisions

**D1. Every model is a layered stack; the user picks the layer.** Each layer has a port-exact SystemVerilog shell. A user whose
RTL is a memory controller attaches at the DRAM pins; one who bought a PHY attaches at DFI; one who instantiates vendor IP
attaches at the IP's own ports and gets controller + PHY + DRAM from us.

**D2. Two implementations per layer.** A fast functional path that does not simulate the layers below it (the speed), and the
composed path (the layer on top of the real lower layers). A differential harness runs the same traffic through both: the fast
paths are proven against the full stack, so fast never drifts into wrong.

**D3. Carcilator integration: the foreign module.** A module whose body is Rust, declared in SystemVerilog, scheduled by
Carcilator like RTL: ports, sensitivity, evaluation only when an input it reads changed, inlinable. Until it exists, models
attach through Carcilator's Rust DPI path (`docs/dpi.md`: a `.rs` DPI module compiled into the generated crate, no C ABI), which
needs one small Carcilator addition: linking an external crate into the generated model (section 6, C1).

**D4. Four-state at the boundary.** Models receive the user's real X/Z. An X on DQ during a write, an X address, an X lane
symbol are exact, reported protocol errors, never a silent 0.

**D5. Speed by not simulating what nobody observes.** Fast paths move transactions and bursts; pin activity exists only when
the user's design sits at the pin layer.

**D6. User programs are Rust `async`.** pcieVhost's user C program runs on a VProc thread and blocks for each clock. In Rust it
is an `async fn` that the model polls once per clock: no threads, no context switches, deterministic, and the protocol engine
code keeps its shape (each blocking point is an `.await`).

**D7. Trust.** Every model has a spec-conformance ledger (rule -> clause -> test), known-answer tests for every coding, CRC,
scrambler and FEC, and differential tests (fast vs composed; Rust vs the C original where one exists; vendor models where they
may legally be run).

**D8. Full system.** A PCIe root-complex model bridged to QEMU (the guest sees the user's RTL endpoint as a PCIe device) or a
Rust CPU model; memory models with a backing-store API (load images, snapshot, share host memory). Driver software runs against
RTL in one process.

**D9. Licensing.** pcieVhost is GPL-3.0-or-later (Simon Southwell); a Rust port of it is a derivative and is GPL-3.0-or-later,
in its own crate. New models written from the specifications choose their own license (owner's decision, open). Specifications
(JEDEC, PCI-SIG) are licensed documents: models are written from what they say, never from vendor encrypted IP.

## 4. First project: pcieVhost in Rust, built for Carcilator

Source: the local fork `/root/lab/pcievhost` (branch `gen6-si`, head `da59299`): Gen1-Gen5, Gen6 flit mode (P3-P7), behavioural
Gen6/Gen7 PHY (PAM4, FEC, equalisation, SSC, margining, compliance, channel/noise/stat-eye), 18 206 lines of C in `src/`,
the Verilog wrapper `verilog/pcieVHost/pcieVHost.v` (469 lines), 25 C known-answer tests (`test/kat`), the flit/FEC tier
(`test/flitfec`), and 45 back-to-back scenario programs (`verilog/test/usercode*`, root + endpoint linked in `test.v`).

### 4.1 Target shape

* `crates/pcievhost` (GPL-3.0-or-later): the model. One `Node` per link partner: `fn clock(&mut self, link_in: &LaneIn) ->
  LaneOut` per clock, with the protocol engine and the user program as `async` code polled inside it. No globals (the C code's
  per-node arrays become fields of `Node`), no `static mut`.
* Module map (C file -> Rust module): `codec` (8b10b), `codec_gen3` (128b/130b), `framing_gen3`, `codec_si`, `pcicrc32` + CRC
  helpers, `fec`, `flit`, `flit6_codec`, `flit_stream`, `gen6_flit`, `gen6_nego`, `mod_ts`, `ts_retimer`, `skp_sched`,
  `ltssm` (+ `ltssm_rate`), `displink`, `mem` + `mem_model`, `si::{com, channel, eq, pam4, ssc, noise, margin, stateye,
  compliance, gen7}`, `utils` (pcie_utils.c: flow control, Ack/Nak, replay, input processing, CRCs), `api` (pcie.c: the user API
  `mem_write`, `cfg_read`, `send_ts`, `configure`, ...), `carc` (the Carcilator DPI glue).
* `crates/pcievhost` exports the same API names in Rust style (`MemWrite` -> `mem_write`), `async` where the C call blocks.
* SystemVerilog: `sv/pcievhost.sv`, port-identical to `PcieVhost` (Clk, notReset, LinkIn0-15, LinkOut0-15, ElecIdle, clock
  selects), calling the model once per clock through Carcilator's Rust DPI. Later, the same shell over a foreign module (D3).
* The 45 user programs ported to Rust `async` programs (`scenarios/`), selected by a plusarg like the C `USRCDIR`.

### 4.2 The oracle and the gates

The C model under Verilator is the reference (`/root/lab/pcievhost-oracle`, a detached worktree of the fork; VProc cloned to
`/root/lab/vproc` by the fork's makefile). Verified: `usercode` (Gen1 baseline) builds and passes, 20 completions byte-exact,
0.66 s.

* G1 unit parity: every C known-answer test ported to a Rust test with the same vectors and the same expected values; the
  C KAT binaries' outputs are recorded and the Rust tests must reproduce every `[PASS]` line's value.
* G2 module differential: for the pure modules (codecs, CRCs, FEC, scramblers, framing, PAM4, ...), a differential test feeds
  random inputs to the C object (linked through `cc` in a dev-only test crate) and the Rust function; outputs equal.
* G3 trace parity: each of the 45 scenarios under Verilator + C records, per clock and per node, the 16 lane symbols out
  (plus electrical idle) and the model's printed log; the Rust model under Carcilator must reproduce the lane stream byte for
  byte and the same scoreboard verdict.
* G4 speed: the Rust + Carcilator run of each scenario against the C + Verilator run (wall time and cycles), single thread.

### 4.3 Phases

| phase | content | who |
|---|---|---|
| P0 | repo, workspace, oracle traces for all 45 scenarios and all KATs, the Rust architecture (Node, async executor, lane types, API skeleton, error/print plumbing), porting rules | lead (Opus) |
| P1 | leaf modules with their KATs and differential tests: codecs, CRCs, FEC, flit*, framing, mod_ts, ts_retimer, skp_sched, si_* | Sonnet agents, one module group each; Haiku for constant tables and test vector transcription |
| P2 | the engine: pcie_utils (flow control, Ack/Nak, replay, input processing), ltssm, displink, mem | Opus for the engine core, Sonnet for the rest |
| P3 | pcie.c API in async Rust; Carcilator glue and the SV shell | Opus |
| P4 | the 45 scenario programs in Rust | Sonnet/Haiku agents |
| P5 | G3 trace parity matrix, G4 speed, fix loop | lead + Sonnet fixers |
| P6 | Carcilator foreign module (D3) for the model, if C1 lands; re-measure | lead, coordinated with the Carcilator session |

### 4.4 Porting rules (every agent)

* Same behaviour, byte for byte, including the model's printed log lines where a gate compares them.
* No `unsafe` outside the DPI glue; no globals; integer widths as in C (wrapping arithmetic where C wraps).
* Each C function maps to one Rust function of the same name in snake case, with a `// C: <file>:<function>` line, so the
  differential tests and reviews can pair them.
* A module is done when its KAT (G1) and differential test (G2) pass; nothing is marked done on compile alone.

## 5. The rest of the library (after pcieVhost)

1. DDR4: DRAM device model with the full JEDEC timing and protocol checker; DFI layer; MIG-shaped controller shell; fast path
   + composed path + differential harness. The first pin-level design question (an FPGA design using vendor memory IP vs an ASIC
   controller at the pins) decides which shell comes first (open, owner).
2. PCIe transaction-level shells (XDMA/QDMA-, P-tile-shaped) on the Rust pcieVhost; QEMU bridge.
3. Widen per family: DDR5/6, LPDDR, GDDR, HBM; PCIe Gen7/Gen8 and CXL.

## 6. Carcilator changes this needs (coordinated with the Carcilator session; never edited in its working tree)

* C1. Link an external Rust crate into the generated model (a `--rust-dep name=path` option, or the DPI module's own
  `Cargo` dependency list). Needed for P3.
* C2. The foreign module (D3).
* C3. Whatever the SV shell needs that Carcilator does not yet support, found in P3.

## 7. Decisions (owner)

* License of the new (non-pcieVhost) models: **proprietary, all rights reserved** (owner, 2026-11-26). Every new crate carries
  `license = "LicenseRef-Proprietary"` and a header saying so; the pcieVhost port stays GPL-3.0-or-later in its own crates and
  no GPL code is ever copied into a proprietary one. Note: a binary that links a proprietary crate WITH the GPL pcieVhost
  crates is a combined work, and distributing it falls under the GPL (internal use creates no obligation). So any
  proprietary model meant to ship separately must not depend on the pcieVhost crates: transaction-level PCIe models that
  ship proprietary get their own clean-room engine written from the PCIe Base Specification, and the GPL port remains
  their differential oracle (run side by side, never linked into the shipped artifact).
* Owner's position (2026-11-26): the Rust pcieVhost is an exhaustive rewrite, not code reuse, so it is not bound by the GPL
  (Google v. Oracle cited). The lead's note: a function-by-function translation that keeps the C's structure, names and
  comments is generally a derivative work (translation), and Google v. Oracle was a fair-use ruling on API declarations; the
  port's files keep their GPL-3.0-or-later headers until the owner decides otherwise. Working rule: PCIe shells are built on
  the Rust pcieVhost now as proprietary crates (internal use); whether anything is distributed, and under which license, is
  the owner's decision before any distribution.
* First memory shell: **DRAM pins first** (owner, 2026-11-26): the DDR4 device model + JEDEC timing/protocol checker at the
  pins; DFI and the MIG-shaped controller shell follow on top of it.
* JEDEC specifications: the owner downloads them (JESD79-4 first) and gives the path; DDR4 starts when it is on disk.
* C2 (foreign module): requested from the Carcilator session 2026-11-26 (requirements 1-6 in the request); the owner
  schedules it against Carcilator's four-state performance work. Until then the models attach through the DPI shell.
* Push targets: still open (nothing is pushed anywhere without the owner's word).
