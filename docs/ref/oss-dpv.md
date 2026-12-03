# hamsternz/DisplayPort_Verilog (an open DisplayPort source) against the DP sink and checker

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/dpv.sh`, bench `tools/oss/rtl/tb_dpv.sv`. Nothing cloned is committed (clone `/mnt/bulk/carc-scratch-models/oss3/dpv`,
`https://github.com/hamsternz/DisplayPort_Verilog` at `3d509d41c07a151704f3e7135a032d16d9b6a0b1`, MIT).

**Result: PASS** (`OSS dpv: PASS`): the design reads the EDID and the DPCD over AUX, picks 2 lanes at 2.7 Gbit/s, writes the link configuration and trains the link
(clock recovery on TPS1 with the sink's voltage-swing request, equalization on TPS2, `trainings_ok=1`, 27 AUX bursts), then clears TRAINING_PATTERN_SET. The checker reports
exactly the documented findings (`DP-A2 DP-D5 DP-L6`, plus `DP-L11` towards a sink that supports TPS3 / TPS4); the run script fails on any other rule ID and on a missing training.

## Search (GitHub, 2026-12-02)

`gh search repos` for `displayport`, `DisplayPort FPGA`, `displayport source verilog` / `transmitter` / `tx vhdl`, `eDP source controller fpga`:

| repository | what it is | verdict |
|---|---|---|
| `hamsternz/DisplayPort_Verilog` (276 stars, MIT) | Verilog DisplayPort **source**: AUX channel with EDID / DPCD decode, link-training state machine, scrambler, test streams (800x600 .. 3840x2160) | **chosen** |
| `hamsternz/FPGA_DisplayPort` (316 stars) | the same project in VHDL | not run (Carcilator takes Verilog / SystemVerilog) |
| `Parretto/DisplayPort` (93 stars) | listed as "DisplayPort IP-core", language reported as C | not inspected |
| the rest of the results | monitor tools, KiCad boards, OSD software, Xilinx block designs | no RTL to run |

## Inspection and what is unmodified

The design's top level (`src/top_level_nexys_video.v`) wraps an Artix-7 GTP bank (`src/artix7/`, Xilinx primitives). The bench is that top level with the transceiver bank replaced
at the boundary the design itself defines: 20 bits per lane per 135 MHz symbol clock (two 10-bit characters `{force_disparity, K, data[7:0]}`, 8b/10b done by the transceiver), turned
into the sink's logical 9-bit symbols at 270 MHz (the `force_disparity` bit is dropped: the sink model has no running disparity). Everything else is the design's own and unmodified:
`channel_management` (HPD debounce 2.2 ms, AUX channel, EDID and DPCD decode, `link_signal_mgmt`), the test stream, `main_stream_processing` (idle pattern inserter, scrambler reset,
scrambler, training patterns, lane skew). The one configuration edit its README prescribes is made on a copy in the output directory: `src/test_streams/test_source.v` instantiates
the 3840x2160 YCbCr 4:2:2 stream, which needs 10 M symbol clocks per frame; the 800x600 RGB 4:4:4 two-lane stream is selected instead. AUX is the design's single-ended line
(`auxch_out` / `auxch_tri` / `auxch_in`), the swing / pre-emphasis one-hots select levels 0..2 on every lane.

## Findings

| rule | what the design does | verdict |
|---|---|---|
| `DP-A2` PreSync (27 times) | every AUX request starts with 16 Manchester zeros (the SYNC pattern) and no pre-charge pulses: 16 zeros where DP2 3.4.1 wants 26 to 32 | design (a sink that locks on the 16 zeros accepts it, which is why it works on the monitors it was tested with) |
| `DP-D5` EnhancedFraming (1) | LANE_COUNT_SET is written without ENHANCED_FRAME_EN although the DPCD advertises ENHANCED_FRAME_CAP | design: it never uses enhanced framing (its idle pattern is a single BS, not BS BF BF BS) |
| `DP-L6` HonourAdjust (2) | after the sink's ADJUST_REQUEST asks for voltage swing level 1, the design writes level 0 again to TRAINING_LANEx_SET: its `clock_voltage_*` states walk the swing levels themselves and only read the request in the `clock_adjust` state | design |
| `DP-L11` PatternSelect (1, only towards a TPS3 / TPS4 sink) | equalization always uses TPS2; the DPCD says TPS3 and TPS4 are supported (DP2 3.5.1.2: use the highest) | design; the second run (`tps12`: a sink without TPS3 / TPS4) shows it gone |

Model limitation, not fixed: after the training the sink model returns from "training pattern" to "normal" only on `BS BF` (enhanced framing). This design's non-enhanced idle pattern
(BS, VB-ID, Mvid, Maud) is therefore not recognised: `idle_seqs=0 lines=0`, and with a DPCD 1.1 sink (`+DPCD_REV=0x11 +ENH_FRAME=0`, config `dp11` of the script, kept out of the default gate) `DP-L13`
(a training pattern still on the link) is reported although the link carries the idle pattern. The main-link video of this design is therefore not judged. Supporting non-enhanced framing needs
the receiver in `crates/dp/src/rx.rs` to know the framing mode (`Checker::enh` already tracks ENHANCED_FRAME_EN) and the framing rules (BsSequence) to accept a single BS; that is a change of the
catalogue, not done here. `DPCD_REV` and `ENH_FRAME` are new parameters of `dp_sink` (default 0x14 / 1, unchanged behaviour).

Other changes: the sink's `DP E2E FAIL` line now ends with `(trainings_ok= frames= lines= idle_seqs= aux_bursts=)` (the script reads `trainings_ok`).
