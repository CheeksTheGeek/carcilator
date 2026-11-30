<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# RISC-V External Debug Support over JTAG: sources and "defined here" choices

`crates/riscv-debug` models the JTAG debug transport, the Debug Module (DM) and a host debugger, written from the public spec. The rule
catalogue is [rules.md](rules.md) (generated from `riscv_debug::checker::Rule`, gated by `crates/riscv-debug/tests/catalogue.rs`).
PDFs are kept outside git in `/mnt/ssd/carc-models-specs/riscv-debug/`.

## Sources

| Document | File | Used for |
|----------|------|----------|
| "RISC-V External Debug Support", version **0.13.2** (22 Mar 2019) | `riscv-debug-release.pdf` | chapter 3 (DM, DMI, run control, abstract commands, program buffer, system bus access, registers 3.12), chapter 4 (Debug Mode, dcsr, dpc, single step, reset), 6.1 (JTAG DTM), appendix B (debugger scripts) |
| RISC-V Privileged Architecture 2019-06-08 | `riscv-privileged-20190608.pdf` | exception causes and `mepc` / `mcause` / `mtvec` behaviour of the simple hart |
| RISC-V Unprivileged ISA 2019-12-13 | `/root/hw-specs/riscv/riscv-spec-20191213.pdf` | the RV32I / Zicsr encodings the simple hart executes |
| TI SSYA002C JTAG primer | (see `docs/ref/periph/README.md`) | the TAP state machine, reused from `crates/periph` |

Spec versions newer than 0.13.2 (0.14, 1.0 with `dmcontrol.hartreset`, `abstractcs` changes, `sbcs` changes, the `dmcs2` register, the
Quick Access removal, `progbuf` / `nextdm` clarifications) are **not** modelled; the DM reports `dmstatus.version = 2` and the DTM
`dtmcs.version = 1`, exactly as 0.13.2 defines.

## What exists

| Part | Where | Notes |
|------|-------|-------|
| JTAG DTM | `riscv-debug/src/dtm.rs` | a `periph::jtag::Tap` with a new additive `TapExt` hook (5-bit IR, IDCODE / `dtmcs` 0x10 / `dmi` 0x11 / BYPASS 0x1f, every other code BYPASS); busy and sticky error; `idle` hint; `dmireset`, `dmihardreset` |
| DMI + Debug Module | `riscv-debug/src/dm.rs` | `dmcontrol` (haltreq, resumereq, hartreset, ackhavereset, hasel, hartsel, setresethaltreq, clrresethaltreq, ndmreset, dmactive), `dmstatus`, `hartinfo`, `haltsum0-3`, `hawindowsel` / `hawindow`, `abstractcs`, `command` (Access Register, Quick Access, Access Memory), `abstractauto`, `data0-11`, `progbuf0-15`, `authdata`, `sbcs` / `sbaddress0-3` / `sbdata0-3`, `confstrptr0-3`, `nextdm` |
| Simple hart | `riscv-debug/src/hart.rs` | RV32I subset + Zicsr, `dcsr` / `dpc` / `dscratch0-1`, traps, ebreak, single step, Program Buffer execution, RAM |
| Host debugger | `riscv-debug/src/debugger.rs` | examine, authenticate, halt, resume, step, GPR / CSR read / write (abstract, Program Buffer fallback), memory read / write via abstract command, system bus, Program Buffer, hart arrays, `ndmreset`, `hartreset`, halt-on-reset, quick access |
| Rule checker | `riscv-debug/src/checker.rs` | 61 rules in 7 families (`RVD-D`, `M`, `A`, `S`, `R`, `C`, `H`) over decoded JTAG scans (`scan.rs`), DMI accesses with a white-box probe, system bus accesses and hart halt / resume events |
| Bench | `riscv-debug/src/bench.rs` | the existing `periph` JTAG `Driver`, `Tap` and `Rig` (with an additive `Rig::on_pins` observer) plus the debugger transport trait `Jtag` |
| Scenarios | `riscv-debug/src/scenario.rs` | scripts shared by the Rust tests and the Carcilator end-to-end runs |

## "Defined here" choices

* **DMI timing.** The DM is clocked by TCK in the Rust model (every rising edge in any state is one DM clock); a DMI operation completes
  `DtmCfg::latency` TCK edges after Update-DR; `dtmcs.idle` is a configured hint (reference: 4). Busy (op 3) and a DMI error (op 2) are
  sticky until `dmireset` / `dmihardreset`; the TAP reset does not change the DTM state.
* **`dmi` width.** `abits + 34` bits with `abits` at most 30 (the TAP shift register is 64 bits); the reference uses 7.
* **Hart model.** XLEN = DXLEN = 32, one instruction per DM clock, reset vector `0x8000_0000`, 16 KiB RAM at `0x8000_0000`, only M-mode
  (`dcsr.prv` reads 3 and ignores writes), `mtvec` resets to 0. `hartinfo` advertises the data registers as memory-mapped at
  `0xffff_ffc0` (dataaddr 0xfc0 sign-extended) and two `dscratch` registers.
* **Abstract commands.** Access Register needs a halted hart (`cmderr` 4 otherwise), size 2 only (32 bit), CSR access optional (`DmCfg::abstract_csr`),
  FPRs do not exist (`cmderr` 3); Access Memory needs a halted hart, physical addresses, sizes 8 / 16 / 32 bit, misaligned or unmapped = `cmderr` 5;
  Quick Access requires a running hart and a program buffer. A command that fails validation never sets `busy`; one that is accepted executes its
  transfer `cmd_latency` clocks later, then the program buffer one instruction per clock (an exception or a jump out of the buffer = `cmderr` 3).
  `aarpostincrement` increments `regno` in the stored command (so `abstractauto` repeats the next register).
* **System bus.** One bus master over the RAM, 8 / 16 / 32 (and a 64-bit data path), `sbasize` 32; accesses of unsupported `sbaccess` are not
  performed (`sberror` 4); an address increment happens only after a bus access that succeeded (the 0.13.2 text of 3.12.23 step 4 reads as
  unconditional, appendix C.1.3 corrects the order, and the debugger scripts of appendix B only need the per-access reading).
* **Authentication.** Defined here: a write of the key to `authdata` sets `authbusy` for 4 clocks, then `authenticated`; `dmactive` = 0 locks again.
  Locked, the DM reads 0 except `dmstatus` (authenticated, authbusy, version), `dmcontrol.dmactive` and `authdata`, writes are ignored except `dmcontrol`
  and `authdata` (spec 3.11).
* **Reset.** `ndmreset` and `hartreset` hold the harts in reset (unavailable) while 1 and set `havereset` on assertion; a hart that was halted when it was
  reset stays halted (spec 3.2 "halt state should be maintained"); a hart with `haltreq` or its halt-on-reset request set comes out halted before executing
  an instruction (`dcsr.cause` 5, or 3 for haltreq).
* **Checker limits.** Response limits (halt, resume, halt out of reset) and the command limit are `CheckerCfg` parameters. The spec bound for halt / resume
  is one second; the bench uses 100 us and 5 ms (simulation-sized), the Carcilator runs 100 us.
* **White-box probe.** Rules that need DM internals (`cmderr`, busy, which harts halted, bus access counters, hart selection) read the `Probe` both
  reference DMs export; only the `RVD-D` rules and the register-value rules work from the pins alone.
* **S9 / C-rules** compare against the model's own events (`pc` at entry, `instret`), which the SV reference exports as probe pins.

## Carcilator end-to-end (`tools/riscv-debug/run_all.sh`)

The host debugger (`crates/riscv-debug-carc::RvDbgHost`, the Rust debugger in lockstep with the simulation over the periph JTAG driver) drives the SV reference
DTM + DM + two-hart stub (`rtl/riscv_dbg_ref`, testbench `tb_rvdbg.sv`), and `RvDbgMonitor` runs the same `riscv_debug::checker::Checker` on the JTAG pins, the DMI
port, the probe pins and the hart events. `run_all.sh` builds five configurations (`full`; `slow`: `CMD_LAT = SB_LAT = 3000` so that "busy" is observable; `dtmbusy`: `DMI_LAT = 25`, `DTM_IDLE = 7`, the DTM
holds a request for 25 DM clocks so that a back-to-back dmi scan answers busy; `auth`: `AUTH_KEY` set, the DM is locked until the key is written to authdata;
`pb1`: `PBS = 1` program buffer word and `CMD_LIMIT_PS = 50 us`) and runs 94 plusarg runs: 33 clean scripts that must end `RVDBG E2E PASS` with no violation, and
61 defect runs, one per rule (56 RTL faults `+FAULT=n` / `+DTM_FAULT=n` of `rv_dm.sv`, `rv_hart_stub.sv`, `rv_dtm.sv`, plus the debugger-obligation / stimulus scripts h1-h4 and
d12 on a correct DM / DTM) that must end `RVDBG E2E FAIL` with a violation of **exactly** the expected rule and of no other (a timeout or an unrelated failure never counts).
One-step scripts (`a1 a2 a3 a5 a6 a8 a9 a7 r3 r6 s1 s2 s4 m2 m5 m6 m7 m9 m12 d5-d10 d12 pre progbuf`) mirror the Rust negatives of `crates/riscv-debug/tests/negatives.rs`;
every new one has a clean twin run on the correct DM / DTM. **All 61 rules** now have a Carcilator end-to-end negative.
The SV reference DM gained, for the 24 rules that first had only Rust negatives: the program buffer registers (`PBS` words: read back, busy-error guarded, `impebreak`
when `PBS` is 1, abstractauto bits 16 + n; the execution of the buffer, `postexec`, is not implemented: cmderr 2), abstractauto on the program buffer words,
authentication (`AUTH_KEY`: locked reads 0, writes ignored except dmcontrol.dmactive / authdata, authbusy for 4 clocks, relocked by dmactive = 0), and the hart array
(`hasel` + `hawindow`, one 32-bit window, `hawindowsel` has no implemented bits for 2 harts); the DTM gained the `DMI_LAT` request delay and seven faults.

## What it deliberately does not cover (gaps)

* Triggers (spec chapter 5: `tselect`, `tdata*`, `mcontrol`, `icount`, ...), `dscratch` use by a debugger, virtual `priv`, `dret` handling in the Program
  Buffer, `stepie`, `mprven`, floating-point registers, XLEN above 32, aarsize 64 / 128, virtual abstract memory addresses.
* A second DM (`nextdm` reads the configured value, there is no second DM behind it), hart-array masks wider than 64 harts, `haltsum1-3` beyond what the
  reference harts exercise.
* The non-JTAG DTMs (spec 6.2: the trace and the SBA-only transports) and the recommended connectors.
* Run-time behaviour of the real JTAG signals other than what `periph::jtag` already checks (timing at the pins).
