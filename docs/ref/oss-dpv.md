# hamsternz/DisplayPort_Verilog (an open DisplayPort source) against the DP sink and checker

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/dpv.sh`, bench `tools/oss/rtl/tb_dpv.sv`. Nothing cloned is committed (clone `/mnt/bulk/carc-scratch-models/oss3/dpv`,
`https://github.com/hamsternz/DisplayPort_Verilog` at `3d509d41c07a151704f3e7135a032d16d9b6a0b1`, MIT).

**Result: PASS** (`OSS dpv: PASS`): the design reads the EDID and the DPCD over AUX, picks 2 lanes at 2.7 Gbit/s, writes the link configuration and trains the link
(clock recovery on TPS1 with the sink's voltage-swing request, equalization on TPS2, `trainings_ok=1`, 27 AUX bursts), then clears TRAINING_PATTERN_SET. The checker reports
exactly the documented findings (`DP-A2 DP-D5 DP-L6 DP-M6`, plus `DP-L11` towards a sink that supports TPS3 / TPS4; `DP-M6` is visible since the receiver follows the framing the link configuration wrote, see below); the run script fails on any other rule ID and on a missing training.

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
| `DP-M6` ScramblerReset (the first BS sequence; later ones at the design's own cadence) | the idle pattern starts with a BS where DP2 3.1.6 wants an SR (the first sequence after the training), and the SR comes at sequence 283 and every 512 after that: the scrambler of the design is not reset at the start of the stream | design |
| `DP-L11` PatternSelect (1, only towards a TPS3 / TPS4 sink) | equalization always uses TPS2; the DPCD says TPS3 and TPS4 are supported (DP2 3.5.1.2: use the highest) | design; the second run (`tps12`: a sink without TPS3 / TPS4) shows it gone |

Model limitation, **fixed** (2026-12): the sink model used to return from "training pattern" to "normal" only on `BS BF` (enhanced framing), so this design's idle pattern (a lone BS, VB-ID, Mvid,
Maud) was not recognised and a DPCD 1.1 sink got `DP-L13`. Non-enhanced framing is legal (DP 1.1 2.2.1.1, 2.2.1.2, Table 2-1: ENHANCED_FRAME_EN, DPCD 00101h bit 7, is written only when both ends
support it; DP 1.2 and later require it, DP-D5). The receiver (`crates/dp/src/rx.rs`) now takes the framing mode from the link configuration (the checker and the sink observe 00101h, `LinkRx::enhanced`) and
parses BS / SR as single symbols in the default mode; the end of the training pattern is the first BS / SR followed by a data symbol other than the D11.6 / D30.3 of the TPS2 / TPS3 comma (read from the symbols, not from the DPCD: the source may start the idle pattern while its TRAINING_PATTERN_SET write is still on the AUX line); the scrambler resets at the single SR. Tests: `crates/dp/tests/framing.rs`; E2E configs `d11`, `d11x1` of `tools/dp/run_all.sh` (our own source,
`dp_src.sv`, frames its stream by the ENHANCED_FRAME_EN it wrote).

Config `dp11` of the script (a DPCD 1.1 sink without enhanced framing, in the default gate): training, then the idle pattern; the checker reports exactly `DP-A2 DP-L6 DP-M6` (no `DP-L13`, no
`DP-D5` since the sink has no ENHANCED_FRAME_CAP): `DP-M6` is the design's first BS sequence being a BS where DP2 3.1.6 wants an SR (the design sends SR at its own cadence, sequence 283 and every 512 after
that, and its scrambler is only reset then).

Config `dp11v` (in the default gate): the same link with the design's own 800x600 video. The sink judges the stream and compares each received frame with the stream documented in the design's source
(`src/test_streams/test_source_800_600_RGB_444_ch2.v`): MSA hw 800, vh 600, htotal 1056, vtotal 628, hsw 128, vsw 4, hstart 216, vstart 27 (the file's constant is 12'h01b, its comment says 37), active-low
syncs, Mvid 012F68h, Nvid 080000h, 800 x 600 pixels of CCh (the constant the file calls PIX_80 is 9'b011001100). **Result: the first frame is bit-exact** (`frames=1 lines=995`), and the script requires
at least one frame and none that differs; the other rules reported are the design's: `DP-M7` (its dummy symbols are 03h, DP2 2.2.1.4 wants all zeros before scrambling; DP 1.1 does not state a value, so
this is a DP2 finding), `DP-M11` (the stream starts mid-frame: no MSA packet in the vertical blanking before the first frame), `DP-M6` (as above) and the earlier `DP-A2`, `DP-L6`.

Other changes: the sink's `DP E2E FAIL` line now ends with `(trainings_ok= frames= lines= idle_seqs= aux_bursts=)` (the script reads `trainings_ok`).
