<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB device class models (crates/usbclass, crates/usbclass-carc)

Per class: a descriptor parser and validator, a host class driver written against a transfer-level port, a device-side class model, and a
cited protocol checker with a negative test for every rule. The drivers run on the in-memory pipe, on the USB 2.0 host model of `crates/usb`
(`H2`: any `Bus`, including the UTMI PHY of the Carcilator foreign module), and the checker runs on whatever the driver did. The device models
run at transfer level (`Dev`) and at packet level (`PktDev`: tokens, data packets, handshakes, toggles, NAK, short and zero-length packets, on the
checked line of the `usb` crate), and as SystemVerilog reference devices on UTMI (`rtl/usbclass_ref`: mass storage, HID, CDC-NCM, UVC, UAC2; 8 bits / 60 MHz or
16 bits / 30 MHz; the UVC and UAC2 devices also with a high-bandwidth isochronous endpoint). The USB Type-C Bridge class 1.1 (the PPM commands of UCSI over USB) is a class
of its own (`bridge.rs`). The host model also drives the D+ / D- pins of a full-speed device core that has no UTMI side (`usb::pins`).
Rule catalogue: `rules.md` (generated from `usbclass::Rule`, gated by `tests/catalogue.rs`; 150+ rules, each with a source citation or
"defined here"). Compliance map: `compliance-map.md` / `.tsv` (every item of the USB-IF compliance specifications mapped to a rule, a run or
a reason). Sources: `/mnt/ssd/carc-models-specs/usbclass` and `usbcts`; short cited quotes only.

## Architecture

| Layer | Where |
|---|---|
| `Pipe`: the transfer-level port a class driver is written against (control, bulk with stream ID, interrupt, isochronous, alternate setting, clear halt) | `src/xfer.rs` |
| `Function` / `Dev` / `LoopPipe`: a class function model + the standard requests + an in-memory pipe | `src/dev.rs` |
| `H2`: `Pipe` on `usb::host::Host<B>` | `src/h2.rs` |
| `Checked<P>` + `Checker`: records every transfer as an `Ev`, parses the descriptors, runs the descriptor rules and one checker per class function found; `Side` leaves host or device rules out for stimulus runs | `src/mon.rs` |
| `Cfg`: configuration descriptor tree; `B`: bounds-checked reads (the crate denies `clippy::indexing_slicing`) | `src/walk.rs`, `src/bytes.rs` |
| classes | `cdc.rs` (CDC base, ACM), `net.rs` (ECM, NCM NTB16 / NTB32), `msc.rs` + `msc_dev.rs` + `msc_host.rs` + `scsi.rs` (Bulk-Only Transport, thirteen cases, SCSI subset), `uasp.rs`, `hid.rs` (report descriptor parser per 6.2.2), `uvc.rs` (probe / commit, payload headers, iso and bulk), `uac.rs` (1.0 / 2.0 / 3.0, clock, sample rate, feedback), `uac4.rs` (Audio 4.0 extended descriptors), `inst.rs` (Billboard, USBTMC, Still Image / MTP containers, MBIM), `bridge.rs` (USB Type-C Bridge 1.1: Bridge Capability descriptor, the four class requests, the PPM commands and responses of chapter 4 on the CCI / COMMAND of `usbpd::ucsi`, the operational model of chapter 5, PAM / Billboard notifications) |
| `PktDev`: a `Dev` behind the packet layer of the `usb` crate (`usb::device::DevExt`); `PktRig`: the host model, the checked line, the packet device and the class checker in one value | `src/pdev.rs` |
| the packetisation rules PKT-1 .. PKT-7 (control read ended by a short packet, USBTMC Bulk-IN termination and NAK behaviour, audio isochronous packet sizes, the data PID sequences of high-bandwidth isochronous endpoints), fed by `Ev::Pkts` (`Host::pkt_log`, with the PID of every isochronous data packet) | `src/pkt.rs` |
| descriptor ROMs of the SV devices, generated from the Rust models (`cargo run -p usbclass --example dump_rom`, gate `tests/rom.rs`) | `src/rom.rs`, `rtl/usbclass_ref/rom/` |
| host sessions by class number (the `CLASS` parameter) | `src/prog.rs` |
| Carcilator foreign module: UTMI PHY + host + class session + checker | `crates/usbclass-carc` |

The USB 2.0 host model of `crates/usb` now does what the sessions need (the previous pass bridged both gaps in `H2`): SET_INTERFACE of any
interface with the toggles of that interface setting restarted on both sides (`Host::set_interface_n`, USB 2.0 9.4.10 / 9.1.1.5; the checker
resets only that interface's endpoints, rule USB-D9 judges the request) and bulk transfers ended by a zero-length packet
(`Host::bulk_out_term` / `bulk_in_term`, 5.8.3; rule USB-X12 over the host's transfer log). `H2::zlp_sent` counts the transfers that ended with one.

This pass adds to the host model: **high-bandwidth isochronous transfers** (USB 2.0 5.9.2: `Host::iso_in` issues up to three IN tokens per microframe, the first data PID says how
many (DATA2 three, DATA1 two, DATA0 one), `Host::iso_out` splits the data into at most three transactions of at most wMaxPacketSize bytes with MDATA / DATA0 / DATA1 / DATA2;
`Cfg::host_eps` keeps bits 12..11 of an isochronous wMaxPacketSize), and **`usb::pins`**: `PinBench` is the model's host on the three pins of a full-speed device core (60 MHz
clock, five clocks per bit): the host's packets are encoded by `usb::line::encode` and driven as `(oe, dp, dn)`, the device's packets are rebuilt from the sampled pins by
`PacketDecoder`, the USB 2.0 checker sees every edge of both sides, the host program is the same `Bus` future that runs over UTMI (`crates/usb/tests/pins.rs` tests both
directions against a pin-level device). The Carcilator foreign module is `usb_class_fs_host` (`FsClassHost` of `crates/usbclass-carc`; ports `clk reset dp_i dn_i oe dp_o dn_o`;
the testbench makes the nets: `assign usb_dp = oe ? dp_o : 1'bz` and the pull-up / pull-downs as weak drivers; `+UC_TRACE` prints the packets on the line).

## USB Type-C Bridge class 1.1 (`bridge.rs`)

Source: `/mnt/ssd/carc-models-specs/usbpd/USB-C_Bridge_Rev_1_1_-_Clean.txt` (class 12h, subclass 00h, protocol 00h) and its compliance specification
`usbcts/USBTypeCBridge-ComplianceTestSpec-v1.02.txt` (522 assertions mapped in `compliance-map.tsv`). The Bridge carries the PPM commands of UCSI between the USB host and
the Type-C connectors of a device container: the host sends a COMMAND (8 bytes) with the class request SEND_PPM_COMMAND on the control pipe and receives the response, a CCI
(32 bits) followed by up to 38h bytes of data, and the asynchronous connector notifications on the Interrupt IN notification endpoint (64 bytes, bInterval 4). The CCI, COMMAND
and command codes are `usbpd::ucsi` (`Cci`, `Control`, `cmd`, `change`: add-only reuse, the Bridge's CCI has bit 0 and bits 16 .. 24 reserved); the data structures of Tables 4-14 .. 4-29
(capabilities, connector capabilities, connector status, PDOs with `usbpd::msg::Pdo`, error status) are here.

| Part | Where |
|---|---|
| Bridge Capability descriptor (7 bytes, 21h, bcdVersion 0100h, bmConnectorMask, bmAttributes PPM / PAM / PFUM / Billboard), interface and notification endpoint validators | `bridge::validate` (BRG-1 .. BRG-3) |
| device model with two connectors: PPM state machine of 5.2 (PPM_RESET always accepted and disables every notification, a command while another waits for its acknowledge and a CANCEL of nothing are request errors, CANCEL drops the response, ACK_PCR_PAN of a command and of a connector change, one asynchronous notification at a time), a connect event after 200 ms, PAM (SEND_PD_DATA / GET_PD_DATA with a PD_NOTIFICATION), Billboard notifications | `BridgeFn` (17 `BridgeFault`s) |
| checker: request fields, COMMAND structure, CCI, the response of every command, the data structures, notification structure, notification enables, sequencing, PD / Billboard | `BridgeCheck` (BRG-4 .. BRG-13) |
| host driver: PPM_RESET, silence while notifications are off, SET_NOTIFICATION_ENABLE, GET_CAPABILITY, per connector GET_CONNECTOR_CAPABILITY / GET_CONNECTOR_STATUS / GET_PDOS, a failing command and GET_ERROR_STATUS, CANCEL, the asynchronous connect event, PAM, Billboard; host defects 1 .. 6; `F_PROBE` the request errors | `bridge_session`, CLASS 15 of the foreign module |

Runs: `tests/bridge.rs` (20 seeds clean on the in-memory pipe, every device fault caught by exactly its rule, every host defect by exactly its rule, synthetic event sequences for the rules a
session cannot reach: asynchronous notifications while none is enabled, two before an acknowledge, a refused PPM_RESET, notification shapes), at packet level on the checked line (full and high
speed: tokens, data packets, handshakes, the notification endpoint NAKing while empty), sweeps of every descriptor byte and every field of every recorded transfer (`golden/bridge_*.txt`),
fuzz. No SV device: the class has no third-party RTL and the PPM is a software state machine.

Not checked, with reasons: the PD Authentication and Firmware Update messages behind SEND_PD_DATA (their specifications, USB Type-C Authentication and USB PD Firmware Update, are not in the set; BRG-12
checks the transport), remote wakeup of the Bridge (5.8: physical layer), the requirement of two PD ports of the device container, the Billboard-Only Bridge's missing connectors beyond the descriptor
(BRG-3).

## Gates

| Gate | Command |
|---|---|
| unit tests, negatives (one per rule), catalogue, compliance map, perturbation sweeps, fuzz | `tools/usbclass/test.sh` (also clippy `-D warnings`; the tests also run in debug, overflow checks on) |
| Carcilator runs with FAIL:<rule> fault runs, 20-seed sweep | `tools/usbclass/run_all.sh` |
| rule-level mutation | `tools/usbclass/mutate.sh out.tsv cdc.rs msc.rs ...` (report: `mutation-report.md`) |
| compliance map regeneration | `python3 -I tools/usbclass/cts_map.py` |

Testing approach: every rule has a negative that must report exactly that rule's ID (`tests/negatives.rs`, an exhaustive `match`).
`tests/sweeps.rs` perturbs every byte of every descriptor set and payload and every field of every recorded transfer of a clean session
and compares the verdicts with the golden files in `tests/golden/` (reviewed with `USBCLASS_BLESS=1`); `tests/fuzz.rs` throws random
damage and random traffic at every checker (no panic, overflow or hang); `tests/boundary.rs` holds the limit vectors a single-field sweep
cannot reach and the bounded-parser tests (HID report sizes / usages, NTB divisor / remainder / index / length, MSC and UVC arithmetic).

## SV reference class devices (`rtl/usbclass_ref`)

`usbclass_dev.sv` is a USB 2.0 device front end over UTMI (8-bit, 60 MHz; the SIE of `rtl/usb_ref/usb_dev_utmi.sv`: CRC, PID and token decode,
handshakes, toggles, halts, the high-speed chirp handshake, suspend / reset recognition) with the standard requests, and a function module behind it
through one interface (header of `usbclass_dev.sv`): `uc_msc.sv` (Bulk-Only Transport over a 64 KiB SCSI block device: all thirteen cases of BOT 6.7,
Reset Recovery, STALL rules, REQUEST SENSE data), `uc_hid.sv` (boot keyboard + report-ID device, idle rate, protocols, reports), `uc_ncm.sv` (NTB16
loopback with alignment, sequence numbers, zero-length packets, notifications), `uc_uvc.sv` (probe / commit, payload headers, isochronous
or bulk payloads, `BULK` parameter), `uc_uac.sv` (UAC2: clock source with rate range, isochronous OUT, isochronous feedback at 16.16 / 10.14). The
descriptors are ROM functions generated from the Rust models (`rom/uc_*_rom.svh`, tests/rom.rs fails when one is stale). Testbench
`tb_usbclass.sv` (`FUNC` 1 .. 8, `-G HS=1`, `-G WIDTH16=1`) around the `usb_class_host` foreign module; each function has `+FAULT` codes in the RTL (header of
`uc_<function>.sv`), each caught by exactly its own rule. `tools/usbclass/run_all.sh` builds `ref_<function>_<fs|hs>[16]` (UVC and the high-bandwidth devices are
high speed only), runs the PASS run, every fault run and the 20-seed sweep of each.

* **16-bit UTMI** (`usbclass_dev16.sv`, `-G WIDTH16=1`): the 8-bit link on a 60 MHz clock (`clk2x`, which a PLL would derive from the 30 MHz interface clock) behind the 16-bit
  interface of UTMI 1.05 (DataBus16_8 high, RXValidH, TXValidH). Receive: the 16-bit word becomes two bytes (the high byte half a cycle later); transmit: a four-byte FIFO makes
  words of two bytes (the last one alone with TXValidH low), a word is held while TXReady is low and replaced at the first interface edge after the PHY took it, so TXValid
  never drops inside a packet (UTMI-U1 / U9 judge it); the high-speed chirp passes through. The testbench makes both clocks (`clk2x` rises 1 ps after every rising edge of
  the interface clock and half a period later: the link samples what the PHY computed at that edge and the PHY samples what the link computed one interface cycle earlier,
  so no race). Every function runs at 16 bits (PASS, every fault run, 20 seeds).
* **High-bandwidth isochronous** (USB 2.0 5.9.2, Figures 5-11 and 5-12): `FUNC 7` is a UVC camera whose alternate setting 1 has wMaxPacketSize 1400h (three transactions of 1024
  bytes per microframe): payloads of 3072 bytes (6-byte header + 3066 pixels), frames of exactly two payloads (146 x 21 YUY2), sent as DATA2, DATA1, DATA0 (the front end
  takes the PID from the function's `in_hb`: the transactions still to come); `FUNC 8` is a UAC2 speaker at 3.072 MHz (384 frames, 1536 bytes per microframe, wMaxPacketSize
  0C00h: MDATA then DATA1 from the host; the front end accepts MDATA / DATA2 on an isochronous OUT endpoint). The Rust models are `UvcFn::new_hb()` and `UacFn::new_hb()`;
  rules PKT-6 (device, IN) and PKT-7 (host, OUT) judge the PID sequences, the class checkers see the concatenated microframe as one payload / packet.

## Open-source RTL under Carcilator

`oss_fs_*`: `WangXuan95/FPGA-USB-Device` (LGPL-2.1, commit `ebf0696f0b1dc604a4ed8eedee4c3eae1643e66f`, cloned by `oss_fetch.sh`, never committed): six full-speed device
functions behind three FPGA pins (`usb_dp_pull`, `usb_dp`, `usb_dn`; no UTMI, no ULPI): serial (CDC-ACM), serial2 (two CDC-ACM), camera (UVC), disk (MSC), keyboard (HID), audio
(UAC1 speaker + microphone). The repository has no build script, Makefile or workflow (README and RTL only); the `fpga_examples` tops use Altera primitives and are not
compiled. `rtl/usbclass_ref/tb_oss_fs.sv` makes the user side of each function and the D+ / D- nets; the host is the pin-level host of `usb::pins` with the class driver and checker
of `usbclass`. One patched copy goes to the output directory (never into the clone): `tools/usbclass/patch_fs_core.py` replaces the core's power-on hold `RESET_CYCLES = 120000000`
(2 s: the core keeps its pull-up off for 2 s after reset; a localparam cannot be overridden, and an unpatched run of the serial function did not get past the hold in 15 minutes of
Carcilator time, about 170 thousand clocks per second) by 60000 clocks. Findings, all from `tools/usbclass/run_all.sh oss_fs_serial oss_fs_serial2 oss_fs_camera oss_fs_disk oss_fs_keyboard oss_fs_audio`
and documented in `oss-search.md`.

`oss_cdc`, `oss_cdc_hs`: `ultraembedded/core_usb_cdc` (Apache-2.0 CDC-ACM device core: UTMI side, FIFO data side), commit
`d61b43fbd97fcb333fde203d7b885da315e3c2d4`, cloned by `tools/usbclass/oss_fetch.sh` under `/mnt/bulk/carc-scratch-models/oss` (never
committed; `build.sh` verifies the SHA and never fetches); only `src_v/*.v` is compiled, the repository's `.core`, `.github/workflows` and
`data/sky130.tcl` are FuseSoC / OpenLane metadata and were not run. Testbench `rtl/usbclass_ref/tb_oss_cdc.sv` joins the core's FIFO ports in a
loopback. Full speed 8-bit, and high speed (chirp handshake, 512-byte bulk packets).

Findings (reproducible with `tools/usbclass/run_all.sh oss_cdc oss_cdc_hs`):

* The core's `always @*` transceiver control block (full-speed branch) has no event to run on when `enable_i` is a constant: under the LRM
  event semantics (Carcilator) `xcvr_select`, `term_select` and `op_mode` stay X until `enable_i` changes. The testbench drives `enable_i` from a
  flop that rises on the first clock; a simulator that evaluates every combinational block at time 0 does not show it.
* It ignores SET_LINE_CODING (README "Limitations") while its ACM descriptor announces D1 = 1 (Set / Get_Line_Coding): rule ACM-5 reports it.
* It ACKs every class request it does not know (the `USB_CLASS_REQUEST` default arm): CDC-6 reports a request that is not in the ACM table being accepted.
* With the line coding requests skipped (`+UC_FLAGS=1`) the data path loops back and the run is clean; the host-defect runs
  (`+UC_HFAULT=1..5`: bad line coding value, reserved control line bits, short SET_LINE_CODING, an unsupported class request, SEND_BREAK with data)
  are each reported by exactly their rule.

## Limits (what is not done, and why)

* **Third-party RTL: CDC-ACM, one UVC core on UTMI and the six functions of FPGA-USB-Device on D+ / D-.** `core_usb_cdc` (CDC-ACM), `yang151-bit/usb2.0-HS-uvc` (UVC, UTMI) and
  `WangXuan95/FPGA-USB-Device` (CDC-ACM, composite CDC, UVC, MSC, HID, UAC1) run; no open-source MSC, HID or UAC core on UTMI / ULPI exists (`oss-search.md`). UASP,
  Billboard, USBTMC, MTP / still image, MBIM and the Bridge have no third-party RTL, only the Rust models.
* **USB 3 host class traffic.** `crates/usb3`'s host is a tick-driven job queue (`Job::BulkIn { expect }` needs the data up front, stream
  payloads are the fixed patterns of its own device) and `crates/usb3` is not changed by this lane, so class drivers cannot run through it. The
  UASP stream behaviour (tag = stream ID, stream 0 invalid, READY IUs on the status stream) is checked on the `Pipe` with `sid` and the SuperSpeed
  descriptors (endpoint companions, MaxStreams) are validated; the link layer, ERDY / NRDY and bursts are the usb3 lane's rules.
* **A Rust class device on a UTMI link** (to test host RTL) would need a host-side PHY model that does not exist in `crates/usb`; `PktDev` runs behind
  the model-to-model line (`LineBus`), which carries the same packets and the USB 2.0 checker. The Bridge has Rust device models only (transfer level and packet level, no SV device).
  The pin-level host is full speed only (the core under test has no high-speed side).
* The SCSI command standards (SPC / SBC), the UAS standard and the Audio 3.0 class text are not in the specification set: SCSI layouts and the UAS IU
  layouts are "defined here"; Audio 3.0 rules cite the UAC3 compliance specification; Audio 4.0 uses its own text.
* Compliance items that are not checkable are listed with reasons in `compliance-map.md` (unit and effect descriptors of UAC / UVC, BADD, CBI,
  encoders, device-specific controls, link-level UAS, multi-device checks).

## Ledger

| Item | State |
|---|---|
| spine (Pipe, Dev, Checker, catalogue / negatives / compliance gates, sweeps, fuzz) | done |
| CDC base + ACM; ECM; NCM (NTB16 / NTB32); MBIM | done |
| MSC Bulk-Only (thirteen cases, Reset Recovery), SCSI subset; UASP | done |
| HID (report descriptor parser, boot protocol, idle rate) | done |
| UVC 1.1 / 1.5 (probe / commit, payload headers, iso and bulk) | done |
| UAC 1.0 / 2.0 / 3.0 (descriptors, clock, sample rate, feedback), Audio 4.0 extended descriptors | done |
| Billboard, USBTMC, Still Image / MTP | done |
| open-source RTL (`core_usb_cdc`) on Carcilator FS + HS with fault runs and a 20-seed sweep | done |
| compliance map | done |
| packet-level device models (`PktDev`) and rules PKT-1 .. PKT-5 with negatives and limit vectors | done |
| SV reference class devices: MSC BOT + SCSI, HID, CDC-NCM, UVC (iso, bulk), UAC2 on UTMI, FS / HS, PASS, fault runs, 20-seed sweeps | done |
| open-source UVC core (`yang151-bit/usb2.0-HS-uvc`) run, findings recorded; the second-frame pixel error diagnosed to the core (`oss-search.md`, rule UVC-11) | done |
| open-source `WangXuan95/FPGA-USB-Device` (CDC, CDC x 2, UVC, MSC, HID, UAC) on D+ / D- under the pin-level host `usb::pins`, findings recorded | done |
| SV reference devices: 16-bit UTMI option (every function, FS / HS), high-bandwidth isochronous UVC (3 x 1024) and UAC2 (2 x 1024), PASS, faults, 20-seed sweeps | done |
| USB Type-C Bridge 1.1 (`bridge.rs`): descriptors, requests, PPM commands, device model, host driver, rules BRG-1 .. BRG-13, compliance map of its CTS | done |
| mutation | done: 2009 + 36 mutants over two passes, 20 equivalent survivors explained, 0 unexplained (`mutation-report.md`) |
