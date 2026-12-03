# hdl-util/hdmi (an open HDMI 1.4a transmitter) against the HDMI link sink

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/hdmi_util.sh`, bench `tools/oss/rtl/tb_hdmi_util.sv`. Nothing cloned is committed (clone `/mnt/bulk/carc-scratch-models/oss3/hdmi`,
`https://github.com/hdl-util/hdmi` at `517e21413d90affef34584c535e366be85a6b4cb`, MIT or Apache-2.0).

**Result: PASS** (`OSS hdmi-util: PASS`). 640x480 (VIC 1), 25.2 MHz, 3 frames: every pixel equals `hdmi::source::default_pixel` (921 600 pixels compared per run, 0 mismatches) and, in HDMI mode, every
audio word of the 48 kHz stream equals `default_sample(i)`; in DVI mode (`DVI_OUTPUT`) the sink's own verdict is `PASS` with no rule; in HDMI mode the sink reports the documented findings below, exactly
those (the script compares the set of rule ids with the expected one in every run).

## What runs

`src/*.sv` unmodified (the design's `sim/`, `test/`, `top/` are not run). The design disables its own serializer under `ifdef VERILATOR` and Carcilator defines `VERILATOR` like Verilator does, so
`tmds` / `tmds_clock` are undriven; the bench reads the 10-bit characters where the design's own Verilator bench reads them, `dut.tmds_internal[0..2]` (one character per channel per pixel clock).
`rgb` is registered from `(cx, cy)` as the design's README prescribes; the audio clock is 48 kHz with the sample for edge i presented on the edge before it. One 126 MHz clock makes the pixel
clock (60 ppm off 25.2 MHz). The sink starts 6 pixel clocks after the reset is released (`+SINK_AT_RESET` starts it at the release).

Runs: `hdmi` (four-state, the Carcilator default), `hdmi2s` (`--two-state`, Verilator semantics, run twice: sink started after the reset state, and at the release), `dvi`.

## Findings

* **Model bug, FIXED: `HDMI-I3` had the wrong polarity.** The design drives channel 0 bit 3 of a data island as `cx != 0`, i.e. 1 on every character of a packet, and the checker reported it on
  every packet (6161 packets, 6161 reports). The checker (and our own source, packet builder and reference RTL) had "bit 3 is 1 on the first character of a packet and 0 on the other 31" recorded as
  an interpretation because the extracted figure looked garbled. Re-reading the extraction of HDMI 1.4 Figure 5-3 (row D3 of TMDS channel 0 reads `1 | 0 | 1 | 1`: leading guard band, first character of the packet,
  rest of the packet, trailing guard band) gives the opposite: **0 on the first character, 1 on the other 31**. Fixed in `crates/hdmi` (packet builder, link checker, rule text),
  `rtl/hdmi_ref/hdmi_src.sv`, `docs/ref/hdmi/{README,rules}.md`; new test `crates/hdmi/tests/packet_start.rs` (states the polarity outright: the other tests build their streams with the same function the
  checker is tuned to, so an inverted pair is invisible to them). With the fix the design still violates the rule, on the first character of every packet (design finding, `HDMI-I3`, 6161 times):
  its `data_island_data[3] <= cx != 0` never goes low at a packet start.
* **Design: `HB1` / `HB2` of the Audio Clock Regeneration header are `8'dX`** (`audio_clock_regeneration_packet.sv`, the non-ModelSim branch: "a sink shall ignore HB1 and HB2"). In a four-state simulation the X
  runs into the header's BCH parity, so every ACR packet fails `HDMI-B1` (48 times, one per millisecond), no ACR packet is accepted (`HDMI-A4`, 24), and 5 484 subpacket parity errors (`HDMI-B2`) follow
  from the other X-valued fields. In hardware the synthesis tool picks a constant and the parity is consistent. The `hdmi` run keeps this finding (it must contain `HDMI-B1`); the two-state run does not have it.
* **Design: the first ACR packet carries `CTS = 24941`** (expected about 25 200, `HDMI-A3`, once): it is sent before the first complete measurement of the audio clock period.
* **Design: the reset state is a video guard band.** `video_guard` resets to 1, so the first characters out of reset are a video leading guard band without a preamble (`HDMI-P2`, once, and a spurious first video
  "line" of 0 pixels that makes the sink count 481 lines; only the `+SINK_AT_RESET` run shows them).
* **Bench convention, not a finding:** with the audio sample registered on the same edge the design samples it, every sample arrives one late and the stream starts with the reset value 0 (the first
  run of the bench had exactly that: `received[j + 1] = expected[j]`); the bench presents the sample half a clock earlier.
* The serial path (`serializer.sv`) is not exercised: the design removes it for Verilator-like tools.

Other changes: `+HDMI_PER_RULE=<n>` (print the first n violations of each rule instead of the first 40; the sink's closing line lists `rules=[<id>=<count> ...]`), the audio mismatch message names the best
alignment and the first received samples.
