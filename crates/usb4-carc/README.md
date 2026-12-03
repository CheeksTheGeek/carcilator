# usb4-carc

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Carcilator foreign modules `usb4_carc::Usb4Env` (testbench `tb_usb4.sv`: Host - Device 1 - Device 2) and `usb4_carc::Usb4EnvLong` (`tb_usb4_long.sv`: a 3-deep chain with two DP tunnels and a PCIe tunnel) for the USB4 reference Router (`rtl/usb4_ref`). It runs the Connection Manager (`usb4::cm`) on its own thread in lockstep
with the clock, drives tunneled PCIe / USB3 / DP traffic into the Protocol Adapter streams of the Routers, checks what arrives bit for bit, and feeds every wire to
`usb4::Checker`. The Host Interface is driven through its Memory BAR registers (`hostif.rs`), with an interrupt handler and a script that exercises the register interface; the DPTX, PCIe Wake and Time Posting sources are Connection Manager scenario steps. Output: `USB4 E2E PASS|FAIL [...]`, `USB4 VIOLATION` lines and `USB4 RULES [..] <ids>`.

`Cargo.toml` is generated from `Cargo.toml.in` (it links `carcilator-rt` from `$CARC_SRC`); use `tools/usb4/build.sh` and `tools/usb4/run_all.sh`. Plusargs are listed in
`docs/ref/usb4/README.md` section 6. Stream ports are 35 bits: bit 32 valid, bit 33 start of packet, bit 34 end of packet, bits 31:0 data.
