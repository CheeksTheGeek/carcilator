<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB host controller models (`usbhc`)

xHCI, EHCI, OHCI and UHCI as Rust models written from the specifications (Intel xHCI Revision 2.0, EHCI 1.0, UHCI 1.1, OpenHCI
1.0a; the xHCI Compliance Test Specification revision 1.21; UTMI 1.05 for the PHY side that `crates/usb` already models). Each controller
comes with its register map and data-structure codecs, a behavioural controller, a driver, a driver-visible rule checker and negatives
for every rule. Specifications are licensed: the sources cite sections and quote nothing but a few words.

| Item | Where |
|------|-------|
| Crate (pure Rust, simulator independent) | `crates/usbhc` |
| Carcilator foreign modules + PCIe host program | `crates/usbhc-carc` |
| Rule catalogue (generated, gated) | `docs/ref/usbhc/rules.md` |
| xHCI compliance test mapping (generated, gated) | `docs/ref/usbhc/cts.md` |
| Build / run / gates | `tools/usbhc/{build,run_all,test,mutate}.sh`, `tools/usbhc/gen_tb.py`, `tools/usbhc/faults.tsv` |
| AXI adapters of the Carcilator testbench; the SV reference controller | `rtl/usbhc_ref/axi_adapt.sv`, `rtl/usbhc_ref/xhci_ref.sv` |

## xHCI (`usbhc::xhci`)

* `regs`, `trb`, `ctx`: capability / operational / runtime / doorbell / port registers, extended capabilities (USB Legacy Support with
  BIOS hand-off, Supported Protocol with PSI dwords, Debug Capability registers), every TRB type and completion code, Slot / Endpoint /
  Input Control Context for 32- and 64-byte contexts.
* `model`: the behavioural controller. Command ring (Enable / Disable Slot, Address Device, Configure Endpoint incl. Deconfigure,
  Evaluate Context, Reset / Stop Endpoint, Set TR Dequeue Pointer, Reset Device, No Op; the optional commands answer TRB Error;
  command ring stop / abort), device slots with Output Device Contexts written back to memory, transfer rings (control, bulk, interrupt,
  isochronous; short packets, Event Data, Link TRBs, TRB Error / halt states), event rings with ERST, Event Ring Full, interrupt
  moderation and MSI, the root port state machine (attach / detach, USB 2 reset, USB 3 hot / warm reset, disable, change bits and Port
  Status Change Events). One async engine (`Xhc::run`) over a `Dma` port and a `UsbBackend`; every await completes at once in unit tests and
  stays pending over the bus pins in the Carcilator foreign module.
* `backend`: the USB side at transfer granularity. USB 2.0: `usb::host::Host` over `usb::link::LineBus` (the packet and line level
  model with the protocol checker on the line, full and high speed); USB 3.x: `usb3::bench::Bench` (host and device MACs joined by the line,
  link training included). **Not** pin-level: the model drives neither UTMI nor PIPE pins (see Limits).
* `driver`: a driver written the way system software follows xHCI chapter 4 (reset, DCBAA, scratchpads, command and event rings, port
  reset, slots, contexts, control / bulk / interrupt / isochronous transfers, recovery). It talks to a `HostIf` (BAR 32-bit accesses, host
  memory, time, interrupt wait): the same program runs on the in-process model (`sim`) and as a Carcilator PCIe host program.
  `DrvFault` makes it break exactly one rule (38 variants).
* `checker`: 47 rules (`XHCI-R/D/T/C/P/V`), cited by section. It sees register accesses and host memory the way a driver does and keeps a
  shadow of the driver's structures: R = registers / initialisation, D = doorbells, T = rings and TRBs, C = commands and contexts,
  P = ports, V = what the controller shows the driver (event pointers, completion codes, context states, residuals, capability sanity).
  `ModelFault` (11 variants) breaks the V rules in the controller.
* `scenario`: the session both the tests and the Carcilator run execute (init, NOOP, enumeration with Evaluate Context, control IN / OUT,
  interrupt, bulk across a 64 KB boundary, multi-TRB TDs, Stop Endpoint, alternate setting 1 with isochronous OUT / IN, STALL and
  recovery, drop endpoints, command ring stop, Reset Device, Disable Slot).

## EHCI / OHCI / UHCI

`ehci`, `ohci`, `uhci`: registers, schedule structures (EHCI periodic frame list / QH / qTD, iTD and siTD codecs excluded from the
controller; OHCI HCCA / ED / general TD; UHCI frame list / QH / TD), a behavioural controller on a `UsbBackend` (EHCI: asynchronous
schedule, interrupt queue heads of the periodic schedule, async advance doorbell, port ownership; OHCI: control and bulk lists, done queue,
root hub; UHCI: frame list walk, queue heads, TD chains), a driver (a `session` that resets, enumerates and loops a bulk transfer back, with a
halted-endpoint recovery) and a rule checker: EHCI 15 rules, OHCI 13, UHCI 14, each with an exact negative (`tests/{ehci,ohci,uhci}.rs`).
They run in-process (`legacy::LegacySim`); the legacy drivers are generic over `HostIf` and could run as PCIe host programs the same way
the xHCI one does, but only the xHCI one has a Carcilator host program here.

## Running

```
tools/usbhc/test.sh                      # cargo test + clippy -D warnings for usbhc and usbhc-carc
tools/usbhc/run_all.sh                   # builds the Carcilator configurations and runs the driver over the PCIe BAR
tools/usbhc/mutate.sh out.tsv "3 4 5 6"  # mutation run of the checkers
```

`run_all.sh` builds `usbhc_carc::Shell` (the xdma AXI Bridge shell with the xHCI host program `usbhc_xhci` registered) + the AXI adapters +
the xHCI controller model (`XhciUser`) or the SV reference controller (`xhci_ref`), and runs the xHCI driver as host program through the whole PCIe stack: BAR accesses are PCIe memory
requests, the driver's rings live in host memory the controller reads and writes by DMA, events arrive as MSI (`+USBHC_IRQ`). Runs: the
session on a full-speed, a high-speed and a SuperSpeed device for 20 seeds each, the interrupt-driven run, and one `FAIL:<rule>` run per
driver defect (`+USBHC_FAULT=`) and per controller defect (`+USBHC_MFAULT=`) from `tools/usbhc/faults.tsv`. A fault run counts only when the
`USBHC RULES` line is exactly the defect's own rule (never a timeout or time-limit line).

## Open-source controller RTL

No open-source xHCI, EHCI or OHCI controller RTL runnable under Carcilator with these drivers was found. What was found, searched and inspected
2026-12 (search results; inspected clones under `/mnt/bulk/carc-scratch-models/oss/usbhc-ultraembedded-cores`, nothing is committed):

* `ultraembedded/cores` (commit `cf4d771b5fbfa5ba9a34d58b127af54832c17545`), submodule `usb_host` = `ultraembedded/core_usb_host` (commit
  `81eb9f131dbb434a9047ae074fea5c31ef46ce5d`, GPL-3.0): "a cutdown USB host controller ... not compliant with any standard USB host interface
  specification, e.g OHCI or EHCI": a custom AXI4-Lite register map with internal FIFOs (no DMA, no rings), full speed only, with a UTMI
  interface to the PHY. The xHCI / EHCI / OHCI drivers cannot drive it (different programming model); running it would need a driver for its
  own registers and a host-side UTMI PHY + device model, which this repository does not have (`crates/usb` has the PHY of the peripheral side).
* An OpenCores USB host core (GPL, USB 1.1): the same class (not a standard host interface).
* `partsfoundry/extensible_host_controller_interface`: xHCI register / TRB / ring logic as Rust "pure computation", not RTL.
* `enjoy-digital/usb3_pipe`: a USB 3 device core, not a host. LiteX's generated `UsbOhci` Verilog (SpinalHDL) was not examined: it is OHCI and
  would need a D+/D- line-level device model.

## Limits (defined here or not modelled)

* The USB side of the Rust controller is transfer-level over the `usb` / `usb3` models, not UTMI / PIPE pins: no PHY, no line-state
  signalling by the controller (the usb crate's UTMI link model and `usb-carc` / `usb3-pipe-carc` cover the pins for the device side).
* The SV reference controller `rtl/usbhc_ref/xhci_ref.sv` implements the command subset only: the capability / operational / runtime registers,
  HCRST / Run-Stop / CNR, the command ring (No Op, Enable Slot, Disable Slot; every other command answers TRB Error), Link TRBs, the event ring
  with the ERST and its cycle state, MSI, command ring stop, and two root ports (port 1 has a full-speed device that appears after reset).
  No contexts, slots beyond Enable / Disable, transfers or USB 3 (the Rust model has them); the host program runs the matching driver
  session with `+USBHC_SCEN=cmd`. The controller's USB side is a port state machine only: there is no UTMI link in the reference.
* xHCI: one segment per event ring in the driver (the model handles several), no streams, no bandwidth / latency commands, no hub topology,
  no BEI / ENT / PAE, no hardware LPM, no U1 / U2 / U3 power management, no Debug Capability operation (its registers are modelled), isochronous
  scheduling by Frame ID is not modelled, Stop Endpoint generates no Stopped event, transactions complete atomically per TD.
* Halt recovery and data toggles (item closed 2026-12). The `usb` device model is **not** deviating: `usb::device` resets the data toggle of
  exactly the addressed direction on CLEAR_FEATURE(ENDPOINT_HALT) (USB 2.0 9.4.5: "a ClearFeature(ENDPOINT_HALT) request always results in the
  data toggle being reinitialized to DATA0", for the endpoint the request names). The old statement that it reset both directions was wrong, and
  the missing IN transfer after the recovery was a controller-model gap: after SET_INTERFACE the device resets the toggles of its endpoints
  (9.4.10, 9.1.1.5) but the xHC model kept its host-side toggles, and it answered Parameter Error to a Configure Endpoint with Drop = Add = 1 for
  an endpoint. xHCI 2.0 4.6.6 defines Drop = 1 and Add = 1 (release and re-add; the note on alternate settings says reused endpoints "shall be
  reset ... the Add and Drop flags for the reused EP shall be set to '1'") and 4.6.8 the data toggle reset. Fixed in `Xhc::cmd_configure` (D = A = 1
  is accepted, every added endpoint starts at DATA0) and in the driver's `set_alt` (reused endpoints are dropped and added); the scenario now does
  a bulk IN after the halt recovery on every speed.
* Timing numbers (clocks per microframe, reset durations, IMOD unit) are defined here and marked where used.

## USB 2.0 citations checked against the base specification (usb_20.txt, 2026-12)

| Cited | What the specification says there (short quote) | Used by |
|-------|-------------------------------------------------|---------|
| 7.1.7.5 Reset Signaling | root port resets "at least 50 ms (TDRSTR)", each SE0 assertion at least 10 ms (TDRST), gaps under 3 ms (TRHRSI); recovery "10 ms (TRSTRCY)" | UHCI-P1, EHCI-R5, backend reset recovery |
| 8.5.3 Control Transfers | "A SETUP always uses a DATA0 PID"; the Status stage "always uses a DATA1 PID" | UHCI-T3, OHCI-T3, EHCI-T4, EHCI-T6 |
| 8.6 Data Toggle Synchronization and Retry | transmitter and receiver "must have their sequence bits synchronized at the start of a transaction" | UHCI-T4 |
| 9.2.6.3 Set Address Processing | "SetAddress() recovery interval of 2 ms" | backend (SET_ADDRESS recovery) |
| 9.4.5 (Halt feature of the endpoint status) | ClearFeature(ENDPOINT_HALT) "always results in the data toggle being reinitialized to DATA0" | usb::device (per addressed direction) |
