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
  link training included). `pinlink`: the pin-level variant (a mailbox between the controller's backend and a link that crosses UTMI / PIPE pins, see
  "Pin-level links"). A transfer-level `HubDev` (a High-speed hub with a full-speed function behind it) routes by Route String.
* `driver`: a driver written the way system software follows xHCI chapter 4 (reset, DCBAA, scratchpads, command and event rings, port
  reset, slots, contexts, control / bulk / interrupt / isochronous transfers, recovery). It talks to a `HostIf` (BAR 32-bit accesses, host
  memory, time, interrupt wait): the same program runs on the in-process model (`sim`) and as a Carcilator PCIe host program.
  `DrvFault` makes it break exactly one rule (66 variants); `driver/ext.rs` holds the extended flows (below).
* `checker`: 75 rules (`XHCI-R/D/T/C/P/V`, and `S` streams, `H` hubs, `L` link power management, `E` TRB flags, `I` intervals), cited by section. It sees register accesses and host memory the way a driver does and keeps a
  shadow of the driver's structures: R = registers / initialisation, D = doorbells, T = rings and TRBs, C = commands and contexts,
  P = ports, V = what the controller shows the driver (event pointers, completion codes, context states, residuals, capability sanity).
  `ModelFault` (19 variants) breaks the V rules in the controller.
* `scenario`: the session both the tests and the Carcilator run execute (init, NOOP, enumeration with Evaluate Context, control IN / OUT,
  interrupt, bulk across a 64 KB boundary, multi-TRB TDs, Stop Endpoint, alternate setting 1 with isochronous OUT / IN, STALL and
  recovery, drop endpoints, command ring stop, Reset Device, Disable Slot).

## Extended xHCI features (`Opts::ext`, `session_ext`, `driver/ext.rs`)

What the basic session leaves out, each with cited rules (`rules.md`), negatives and CTS rows (`cts.md`):

* **Streams** (xHCI 4.12, 6.2.3, 6.2.4, 5.6): Max Primary Streams, LSA, a linear Primary Stream Array and a primary array whose Stream Contexts
  point to Secondary Stream Arrays of 8 .. 256 entries (SCT 2 .. 7); doorbells carry the Stream ID; the model locates the stream's ring, runs the TD and keeps the
  dequeue pointer in the Stream Context (`XHCI-S1` .. `S4`, `V12`). HCCPARAMS1.MaxPSASize = 4 (defined here).
* **Hubs** (4.3.7, 6.2.2): Hub flag, Number of Ports, TTT / MTT, Route String, Parent Hub Slot ID and Parent Port Number (`H1` .. `H4`, `V13`). `Plug::Hub` is
  a transfer-level High-speed hub with two downstream ports and a full-speed function on port 1: its class requests (hub descriptor, port power / reset / status)
  are answered, every transfer is routed to the downstream port the Route String names. The driver enumerates the hub, sets Hub = 1, powers and resets the
  port, addresses the function with Route String 1 and the hub's slot and port as its Transaction Translator, and loops bulk data back through the hub.
* **Link power management** (4.15, 4.19.4, 4.23.5.1): PLS requests with the Write Strobe (U3, U0, Resume, L1 on a USB 2 port), U1 / U2 inactivity timers of a USB 3 port
  (PORTPMSC), USB 2 L1 requests (L1 Device Slot, BESL, L1S) and Hardware LPM (HLE, PORTHLPMC L1 Timeout, HIRD mode, BESLD): entry after the idle time, exit on
  activity (`L1` .. `L8`, `V14`, `V19`). Defined here: the model's device always accepts an L1 request, U3 / L1 entries complete at once and always set PLC.
* **BEI / ENT / PAE / Event Data** (4.17.5, 4.12.3, 4.10.1.1.1): a Transfer Event of a TRB with BEI does not set Interrupt Pending; ENT chains to a terminating Event
  Data TRB; HCCPARAMS1.PAE = 1 parses the Event Data TRB behind a short packet (`E1`, `E2`, `V15`, `V17`).
* **Stop Endpoint events** (4.6.9): Stop Endpoint on an endpoint with a TD in progress (an IN TD the device NAKs) generates a Transfer Event with completion code Stopped
  (26) before the command completes; the TD restarts from where it was (`V16`). Stopped - Length Invalid / Short Packet are not generated.
* **Interval scheduling** (6.2.3.6, 6.2.3.8, 4.14.3): the Interval and Max ESIT Payload of periodic endpoints follow Table 6-12 (the driver converts bInterval),
  and the model serves an interrupt endpoint once per 2^Interval microframes (`I1`, `I2`, `V18`).
* Not modelled: isochronous scheduling by Frame ID, Set TR Dequeue Pointer for a stream, bandwidth domains, HCCPARAMS2.U3C, device-initiated wake.

## EHCI / OHCI / UHCI

`ehci`, `ohci`, `uhci`: registers, schedule structures (EHCI periodic frame list / QH / qTD, iTD and siTD codecs excluded from the
controller; OHCI HCCA / ED / general TD; UHCI frame list / QH / TD), a behavioural controller on a `UsbBackend` (EHCI: asynchronous
schedule, interrupt queue heads of the periodic schedule, async advance doorbell, port ownership; OHCI: control and bulk lists, done queue,
root hub; UHCI: frame list walk, queue heads, TD chains), a driver (a `session` that resets, enumerates and loops a bulk transfer back, with a
halted-endpoint recovery) and a rule checker: EHCI 15 rules, OHCI 13, UHCI 14, each with an exact negative (`tests/{ehci,ohci,uhci}.rs`).
They run in-process (`legacy::LegacySim`) and, over the PCIe BAR, in Carcilator: `EhciUser`, `OhciUser`, `UhciUser` (`crates/usbhc-carc/src/legacy.rs`) are the
controller models as foreign modules behind the xdma shell (the same register and DMA buses as the xHCI model; the UHCI I/O registers sit in a memory BAR, defined
here; the legacy drivers poll, no MSI), and each driver is a host program (`usbhc_ehci`, `usbhc_ohci`, `usbhc_uhci`) running `session_seeded` (the seed changes the
bulk loopback length and pattern; the device sits on port 1 + seed % 2). `tools/usbhc/faults_<name>.tsv` lists the driver and controller defects of each; a fault
run counts only with exactly its own rule. 102 runs (3 x 20 seeds and 42 defects) all match. Two findings of the first runs: the UHCI controller writes the queue head's
element pointer back after retiring the TDs (UHCI 1.1 3.3.2), so the driver now waits for that update before linking the next chain; and PCIe latency made the
xHCI driver's timeouts too short for pin-level runs (command and event waits are 60000 polls).

## SV reference xHCI controller (`rtl/usbhc_ref/xhci_ref.sv`)

A controller written in SystemVerilog independently of the Rust model: registers, command ring, event ring and MSI, the command set of the driver session (Enable /
Disable Slot, Address Device, Configure Endpoint with Deconfigure, Evaluate Context, Stop / Reset Endpoint, Set TR Dequeue Pointer, Reset Device), Output Device Contexts
in host memory (read-modify-write by DMA), control / bulk / interrupt transfer rings on DCI 1 .. 7 with Link TRBs, chained TRBs, short packets, residuals and Transfer
Events, a USB 2 full-speed port 1 and a USB 3 SuperSpeed port 3, and a behavioural device behind each (descriptors, SET_ADDRESS / SET_CONFIGURATION, the vendor register
file, a bulk loopback FIFO, an interrupt endpoint of the full-speed device). The host program runs the **full driver session** on both ports (20 seeds each, plus the
command-subset session and the interrupt-driven run) and every driver defect of the basic session (38), 99 runs, all matching. Not implemented: isochronous endpoints
and alternate settings, the STALL hook (the runs use `+USBHC_NOSTALL`), Event Data TRBs, streams, hubs.

## Carcilator run totals (`tools/usbhc/run_all.sh`, 2026-12)

`model` and `hub` 219 runs, `pinu` 52 (UTMI full / high speed: 40 sessions + 12 defects), `pinp` 50 (PIPE: 20 sessions + 20 sessions with U1 / U2 / U3 round trips on the pins + 10 defects), `ref` 99, `ehci` / `ohci` / `uhci` 102,
`litex` 3 (third-party OHCI core, only with `LITEX_OHCI_V`): every run matches its expectation, a defect run only by its own rule ID and never by a timeout. Mutation run of
the checkers: 165 mutants, 163 killed, 2 survivors, both explained in `tools/usbhc/mutation-explained.tsv` (0 unexplained). Per-run timeout 1800 s (a safety bound; a fault run
only counts when its rule line is printed).

## Pin-level links (`crates/usbhc-carc/src/pins.rs`, `crates/usbhc/src/xhci/pinlink.rs`)

`Opts` are unchanged; the controller model's USB side is a `PinHub`: a root port whose bus is a link hands each bus request (reset, control transfer, bulk / interrupt /
isochronous transaction) to a mailbox, and the foreign module that owns the pins serves it from its host program, one clock at a time:

* **UTMI** (`UtmiLink`, full and high speed): `usb`'s UTMI PHY and USB 2.0 host model (`UtmiBench`) with the USB protocol checker on the line and the UTMI checker on the pins, in
  front of the RTL device controller `rtl/usb_ref/usb_dev_utmi.sv`. Between requests the host keeps the bus alive (SOFs). The UTMI clock is a 2 GHz simulation clock (defined
  here): every UTMI timing is counted in UTMI clocks, nominally 60 MHz, so the clock only sets how fast they pass against the 250 MHz controller clock.
* **PIPE** (`PipeLink`, SuperSpeed): `usb3-pipe-carc`'s `Usb3PipeHost` in external mode (`EXT` = 1: no scripted program; the owner pushes the host's jobs) with the link and PIPE checkers, in
  front of the RTL device controller `rtl/usb3_ref/usb3_dev_pipe.sv` (link training scaled as the `quick` configuration: 64 TSEQ sets, 100 cycles of Rx.Detect.Quiet).
* The rule IDs the checkers on the pins report join the run's `USBHC RULES` line; an RTL defect (`+FAULT=n`) ends with exactly its own rule. The run table keeps the defects of
  `usb_dev_utmi.sv` (1-6) and, for PIPE, 1, 2, 3, 5, 51, 52, 53, 54 and 57 of `usb3_dev_pipe.sv`, plus 4 with the power management flow.
* **Link power management on the PIPE pins** (`+USBHC_PM`; `UsbBackend::pm_pins` / `link_pm`, `LinkPm`): the root port of a link with pins no longer flips PLS by itself. The U1 / U2
  inactivity timers (PORTPMSC, xHCI 4.19.4.1) and a PLS write of U3 (5.4.8: U3 "from the U0 state") become requests to the link: `PipeLink` runs `Job::GoUx` (LGO_Ux, LAU, the PHY in
  P1 / P2 / P3) and, for the way back, the exit handshake (the port's exit LFPS, the partner's answer, Recovery to U0; a port stays in U1 for tU1MinResidency first, rule `U3-P9`).
  Activity on a port in U1 / U2 starts the exit before the transfer; a PLS write of U0 / Resume exits U2 / U3. PORTSC changes only when the link has finished ("Transitions between
  different states are not reflected until the transition is complete", 5.4.8), so XHCI-V14's window is raised to the link's (`pls_wait`, 10 ms of clocks, the longest U3 wakeup burst of USB 3.2
  Table 6-30) in pin-level runs. The session (`Opts::pm`) enters U1 by timer and leaves it by a transfer, enters U2 by timer and leaves it by a write of U0, requests U3 and resumes, and proves the link
  by a loopback; the PASS line counts the transitions the link completed (`ux_exit`, `u1_enter`, `u2_enter`, `u3_enter`) and the run table requires all of them positive.
* Three defects used to end with more than their own rule behind the xHC; each cause was a deviation and is fixed:
  `+FAULT=4` (short LFPS exit answer, `U3-P4`) needed a real exit handshake on the pins, which the PM flow now provides. `+FAULT=1` (`U3-K1`, CRC-16) also showed `U3-X6`: the checker kept
  the host's request outstanding when the device's answer arrived with a bad header, so the retransmission after LBAD / LRTY (USB 3.2 7.2.4.1.12) was measured against it 578 ns late. Table 8-36 measures
  from the request to "the first framing symbol of the response": the corrupt header is the response, the retry is link layer recovery of it, so the answer is now measured where it is first sent.
  `+FAULT=51` (`wTotalLength` 44 for a set of 96 bytes): the driver already reads the 9 byte header and then `wTotalLength` bytes (the order of common hosts; the descriptor request of USB 2.0 9.4.3 may use any `wLength`), and
  that read ends the set inside an endpoint list, which `U3-D3` took for a count error. 9.4.3 says the request returns "endpoint descriptors for all of the interfaces" and 9.6.3 that
  `wTotalLength` covers all descriptors returned, so a data stage that fills `wLength` and stops short of the endpoints its last interface declares is a cut set: `U3-D1`. A shortfall seen with
  the device's own end of data (a data stage shorter than `wLength`), before the next interface, or with too many endpoint descriptors stays `U3-D3` (defined here: from the cut set alone a count
  that is too large reads the same; the longer read tells them apart, which is what the usb3 end-to-end runs do).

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
* `enjoy-digital/usb3_pipe`: a USB 3 device core, not a host.
* **LiteX's generated OHCI core runs under Carcilator with our OHCI driver** (item 5; `tools/usbhc/run_all.sh litex`, only when `LITEX_OHCI_V` names the file).
  Source: `pythondata-misc-usb_ohci` at commit `17c1d3d` (the SpinalHDL `UsbOhci` of SpinalHDL's `spinal.lib.com.usb.ohci`), pre-generated
  `UsbOhciWishbone_Dw32_Pc1_Pf48000000.v` (one port, 48 MHz PHY clock, sha256 `ab0e0476fdf41e1581ccd952642fc62ea82dab3656517b17b816ef73f57d8228`),
  kept under `/mnt/bulk/carc-scratch-models/oss/litex-usbohci` and never committed. The package's build scripts were read before anything was run:
  `Makefile` is the maintainers' sdist / PyPI-upload recipe and `generate.py` is a bare `#TODO`; none of it was run (the Verilog is checked in, the package was only unpacked).
  Our side is `rtl/usbhc_ref/litex_ohci_adapt.sv` (register bus to the core's control Wishbone slave, its DMA Wishbone master to the 16-byte DMA bus word by
  word, a PHY clock of 187.5 MHz counted as 48 MHz) and the Rust `FsLine` foreign module (the D+/D- end of a full-speed bulk-loopback device built on the
  `usb` crate's `line` encoder / decoder and `Device`). Result: `USBHC E2E PASS control=4 bulk_out=53 bulk_in=53` with no rule ID, driven through the PCIe
  stack, the packets crossing the core's real PHY pins (SETUP / DATA0 / ACK on the line). Three things the run needed, none a driver workaround:
  1. the core's combinational logic is written `always @ (*)`, which IEEE 1800-2023 9.2.2.2.2 says "waits until a change occurs" (always_comb "executes
     once at time zero"), so outputs of constants stayed X in the four-state run (the data buffer address of the first DMA read); `build.sh` writes a copy
     of the core with `always_comb` in the output directory (the pinned file is not edited);
  2. the core's port reset is 50 ms of its 48 MHz clock (2.4 M PHY cycles), so the driver's polls are scaled with `+USBHC_SLOW=400` (the driver polls
     rather than sleeps; the run table passes it);
  3. the OHCI driver now honours HcRhDescriptorA.PSM (OHCI 7.4.4: with individual power switching a port is powered with SetPortPower, global power
     alone leaves it off); the controller model reports PSM = 0, so its runs are unchanged.
  The core is third-party and unmodified; faults of its own are not injected (no defect catalogue for a foreign RTL), so the runs are PASS runs only.

## Limits (defined here or not modelled)

* The USB side of the Rust controller is transfer-level over the `usb` / `usb3` models unless a root port is a pin-level link (UTMI full / high speed,
  PIPE SuperSpeed: the controller model itself drives no pins and does no line-state signalling; the links' host models and checkers do).
* The SV reference controller does not implement isochronous endpoints and alternate settings, the STALL hook, Event Data TRBs, streams or hubs, and has no UTMI / PIPE
  link; its USB side is a behavioural device per port (see its section).
* xHCI: one segment per event ring in the driver (the model handles several), no bandwidth / latency commands, no Debug Capability operation (its registers are modelled),
  isochronous scheduling by Frame ID is not modelled, transactions complete atomically per TD; Stopped - Length Invalid / Short Packet events are not generated; secondary
  bandwidth domains of hubs are not modelled; the hub is transfer-level (no split transactions on a wire).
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
