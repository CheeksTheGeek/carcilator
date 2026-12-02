<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB device class models (crates/usbclass, crates/usbclass-carc)

Per class: a descriptor parser and validator, a host class driver written against a transfer-level port, a device-side class model, and a
cited protocol checker with a negative test for every rule. The drivers run on the in-memory pipe, on the USB 2.0 host model of `crates/usb`
(`H2`: any `Bus`, including the UTMI PHY of the Carcilator foreign module), and the checker runs on whatever the driver did. The device models
run at transfer level (`Dev`) and at packet level (`PktDev`: tokens, data packets, handshakes, toggles, NAK, short and zero-length packets, on the
checked line of the `usb` crate), and as SystemVerilog reference devices on UTMI (`rtl/usbclass_ref`: mass storage, HID, CDC-NCM, UVC, UAC2).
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
| classes | `cdc.rs` (CDC base, ACM), `net.rs` (ECM, NCM NTB16 / NTB32), `msc.rs` + `msc_dev.rs` + `msc_host.rs` + `scsi.rs` (Bulk-Only Transport, thirteen cases, SCSI subset), `uasp.rs`, `hid.rs` (report descriptor parser per 6.2.2), `uvc.rs` (probe / commit, payload headers, iso and bulk), `uac.rs` (1.0 / 2.0 / 3.0, clock, sample rate, feedback), `uac4.rs` (Audio 4.0 extended descriptors), `inst.rs` (Billboard, USBTMC, Still Image / MTP containers, MBIM) |
| `PktDev`: a `Dev` behind the packet layer of the `usb` crate (`usb::device::DevExt`); `PktRig`: the host model, the checked line, the packet device and the class checker in one value | `src/pdev.rs` |
| the packetisation rules PKT-1 .. PKT-5 (control read ended by a short packet, USBTMC Bulk-IN termination and NAK behaviour, audio isochronous packet sizes), fed by `Ev::Pkts` (`Host::pkt_log`) | `src/pkt.rs` |
| descriptor ROMs of the SV devices, generated from the Rust models (`cargo run -p usbclass --example dump_rom`, gate `tests/rom.rs`) | `src/rom.rs`, `rtl/usbclass_ref/rom/` |
| host sessions by class number (the `CLASS` parameter) | `src/prog.rs` |
| Carcilator foreign module: UTMI PHY + host + class session + checker | `crates/usbclass-carc` |

The USB 2.0 host model of `crates/usb` now does what the sessions need (the previous pass bridged both gaps in `H2`): SET_INTERFACE of any
interface with the toggles of that interface setting restarted on both sides (`Host::set_interface_n`, USB 2.0 9.4.10 / 9.1.1.5; the checker
resets only that interface's endpoints, rule USB-D9 judges the request) and bulk transfers ended by a zero-length packet
(`Host::bulk_out_term` / `bulk_in_term`, 5.8.3; rule USB-X12 over the host's transfer log). `H2::zlp_sent` counts the transfers that ended with one.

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
`tb_usbclass.sv` (`FUNC` 1 .. 6, `-G HS=1`) around the `usb_class_host` foreign module; each function has `+FAULT` codes in the RTL (header of
`uc_<function>.sv`), each caught by exactly its own rule. `tools/usbclass/run_all.sh` builds ten configurations (`ref_<function>_<fs|hs>`; UVC is
high speed only), runs the PASS run, every fault run and the 20-seed sweep of each.

## Open-source RTL under Carcilator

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

* **Third-party RTL: CDC-ACM and one UVC core.** `core_usb_cdc` (CDC-ACM) and `yang151-bit/usb2.0-HS-uvc` (UVC, UTMI) run; no open-source MSC, HID or
  UAC core on UTMI / ULPI exists (`oss-search.md`: the ones that exist are behind a bit-level full-speed line interface). UASP, Billboard, USBTMC,
  MTP / still image and MBIM have no RTL, only the Rust models.
* **USB 3 host class traffic.** `crates/usb3`'s host is a tick-driven job queue (`Job::BulkIn { expect }` needs the data up front, stream
  payloads are the fixed patterns of its own device) and `crates/usb3` is not changed by this lane, so class drivers cannot run through it. The
  UASP stream behaviour (tag = stream ID, stream 0 invalid, READY IUs on the status stream) is checked on the `Pipe` with `sid` and the SuperSpeed
  descriptors (endpoint companions, MaxStreams) are validated; the link layer, ERDY / NRDY and bursts are the usb3 lane's rules.
* **A Rust class device on a UTMI link** (to test host RTL) would need a host-side PHY model that does not exist in `crates/usb`; `PktDev` runs behind
  the model-to-model line (`LineBus`), which carries the same packets and the USB 2.0 checker. The SV devices are 8-bit UTMI only, and the
  high-bandwidth (multi-transaction) isochronous case is not modelled.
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
| open-source UVC core (`yang151-bit/usb2.0-HS-uvc`) run, findings recorded (`oss-search.md`) | done |
| mutation | done: 2009 + 36 mutants over two passes, 20 equivalent survivors explained, 0 unexplained (`mutation-report.md`) |
