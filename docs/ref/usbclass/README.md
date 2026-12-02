<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB device class models (crates/usbclass, crates/usbclass-carc)

Host class drivers, device-side class models, descriptor validators and cited protocol checkers for the USB device classes, on the
USB 2.0 host model (`crates/usb`) and the in-memory pipe; a Carcilator foreign module (`usbclass-carc`) runs the drivers + checker over
the UTMI PHY against RTL. Rule catalogue: `rules.md` (generated from `usbclass::Rule`, gated by `tests/catalogue.rs`). One negative
test per rule (`tests/negatives.rs`, exhaustive `match`). Sources: `/mnt/ssd/carc-models-specs/usbclass`, `usbcts`.

## Architecture

| Layer | Where |
|---|---|
| `Pipe`: the transfer-level port a class driver is written against (control, bulk with stream ID, interrupt, isochronous, alt setting, clear halt) | `src/xfer.rs` |
| `Function` / `Dev` / `LoopPipe`: a class function model + the standard requests + an in-memory pipe | `src/dev.rs` |
| `H2`: `Pipe` on `usb::host::Host<B>` (any `Bus`: model line, UTMI PHY) | `src/h2.rs` |
| `Checked<P>` + `Checker`: records every transfer as an `Ev`, parses the configuration descriptor, runs the descriptor rules and one checker per class function found | `src/mon.rs` |
| `Cfg`: configuration descriptor tree (interfaces, alternate settings, endpoints, companions, IADs) | `src/walk.rs` |
| `B`: bounds-checked byte reads; the crate denies `clippy::indexing_slicing` | `src/bytes.rs` |
| class modules | `cdc.rs` (CDC base, ACM) |
| host programs by class (`Cls`) | `src/prog.rs` |

Bridged gaps of the USB 2.0 host model (it is not changed): its endpoint table is rewritten after each SET_INTERFACE, interface-N
SET_INTERFACE goes through `control` and toggles are resynchronised with CLEAR_FEATURE(ENDPOINT_HALT), it cannot send a zero-length packet
(`H2::zlp_skipped` counts the transfers that needed one).

## Ledger (done / remaining)

| Item | State |
|---|---|
| spine (Pipe, Dev, Checker, catalogue + negatives gates) | done |
| CDC base + ACM: validator, checker, device model, host driver | done |
| open-source core `ultraembedded/core_usb_cdc` @ d61b43f under Carcilator (tools/usbclass/run_all.sh `oss_cdc`) | done, see below |

## Open-source RTL runs

`oss_cdc`: `ultraembedded/core_usb_cdc` (Apache-2.0 CDC-ACM device core: UTMI side, FIFO data side), commit
`d61b43fbd97fcb333fde203d7b885da315e3c2d4`, cloned by `tools/usbclass/oss_fetch.sh` under `/mnt/bulk/carc-scratch-models/oss` (never
committed), only `src_v/*.v` compiled; the repository's `.core`, `.github/workflows` and `data/sky130.tcl` are FuseSoC / OpenLane
metadata and were not run. Testbench `rtl/usbclass_ref/tb_oss_cdc.sv` joins the core's FIFO ports in a loopback.

Findings (all reproducible with `tools/usbclass/run_all.sh oss_cdc`):

* The core's `always @*` transceiver control block (full-speed branch) has no event to run on when `enable_i` is a constant: under the
  LRM event semantics (Carcilator) `xcvr_select`, `term_select` and `op_mode` stay X until `enable_i` changes. The testbench drives
  `enable_i` from a flop that rises on the first clock; a simulator that evaluates every combinational block at time 0 would not show it.
* It ignores SET_LINE_CODING (README "Limitations") while its ACM descriptor announces D1 = 1 (Set/Get_Line_Coding): ACM-5 reports it.
* It ACKs every class request it does not know (`usb_cdc_core.v`, the `USB_CLASS_REQUEST` default arm): CDC-6 reports a request that is
  not in the ACM table being accepted.
* With the line coding requests skipped (`+UC_FLAGS=1`) the data path loops back and the run is clean.
