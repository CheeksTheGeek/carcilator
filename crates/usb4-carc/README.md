# usb4-carc

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Carcilator foreign module `usb4_carc::Usb4Env` for the USB4 reference Router (`rtl/usb4_ref`). It runs the Connection Manager (`usb4::cm`) on its own thread in lockstep
with the clock, drives tunneled PCIe / USB3 / DP traffic into the Protocol Adapter streams of the Routers, checks what arrives bit for bit, and feeds every wire to
`usb4::Checker`. Output: `USB4 E2E PASS|FAIL [...]`, `USB4 VIOLATION` lines and `USB4 RULES [..] <ids>`.

`Cargo.toml` is generated from `Cargo.toml.in` (it links `carcilator-rt` from `$CARC_SRC`); use `tools/usb4/build.sh` and `tools/usb4/run_all.sh`. Plusargs are listed in
`docs/ref/usb4/README.md` section 6. Stream ports are 35 bits: bit 32 valid, bit 33 start of packet, bit 34 end of packet, bits 31:0 data.
