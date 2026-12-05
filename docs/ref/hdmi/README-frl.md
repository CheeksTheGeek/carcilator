<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.1 Fixed Rate Link (FRL): what the model implements

Written from **High-Definition Multimedia Interface Specification Version 2.1** (HDMI Forum, licensed; the PDF and its text extraction stay outside git: PDF in
`/root/hw-specs/vesa-displayport-hdmi/`, text extract `/mnt/ssd/carc-models-specs/hdmi2/`). Section numbers are that document's. Everything is paraphrased; only short quotes are cited.
The rule catalogue is [rules2.md](rules2.md) (section "FRL link", generated from `crates/hdmi/src/frl/rules.rs` by `crates/hdmi/tests/catalogue2.rs`); the mutation report is
[mutation2-frl.md](mutation2-frl.md). Code: `crates/hdmi/src/frl/`, tests `crates/hdmi/tests/frl_*.rs` and the unit tests inside the modules, SV reference `rtl/hdmi2_ref/frl_src.sv` +
`tb_frl.sv`, Carcilator foreign module `crates/hdmi2-carc/src/frl.rs`, tools `tools/hdmi2/{shell.d/frl.py,kinds.d/frl.sh,configs.d/frl.sh}`.

## 1. What is modelled

| Layer | Spec | Module | What |
|-------|------|--------|------|
| Scrambler | 6.5.7, Tables 6-59, 6-60 | `scr.rs` | one LFSR per lane (the TMDS LFSR, `scramble::lfsr1`), 16 states per character, seeds 0xFFFF .. 0xFFFC loaded by SR; the mask is the bit reversed state |
| 16b18b | 6.5.8, Tables 6-61, 6-62 | `c16b18b.rs` | encoder with a running disparity per lane (RFD / RMD / RED), SR and SSB characters, decoder; **data code map UNVERIFIED (see 3)** |
| Reed-Solomon | 6.5.4, Figure 6-41 | `rs.rs` | GF(256), p(x), g(x), encoder, t = 2 corrector (Berlekamp-Massey, Chien, Forney) |
| Character Block / Super Block | 6.5.2, 6.5.3, 6.5.4.1, 6.5.4.2 | `superblock.rs` | 502 + 8 characters, four blocks of 510, the dealing of the 1020 bytes of a block to the four RS blocks (3 lanes: every fourth byte; 4 lanes: 8 byte groups alternating natural / swapped), parity in the last 8 characters |
| Lanes, markers, lock | 6.5.5, 6.5.8 Figure 6-59, 6.5.9 | `lanes.rs` | character k on lane k mod 3 / 4, period k / 3 or k / 4, SSB / SR before period 0, 32 SSB then 1 SR, per lane lock detector (3 repeats, clear after 2 misses) |
| Character error detection | 6.6, 10.4.1.8 | `ced.rs` | RMD / RED clamp detector (one error per character), 15 bit saturating counters, Valid flags, SCDC 0x50 .. 0x5A layout, the 3 lane (0x50 .. 0x56) and 4 lane (0x50 .. 0x58) checksum |
| FRL packets | 6.5.1 .. 6.5.1.5, Tables 6-35 .. 6-37 | `packet.rs` | Map Character (type in 15:10, length in 9:0), Gap, Active Video (guard band bytes, Tri-Bytes, zero padding cases 1 .. 6), Video Blanking (Table 6-37 character map, repeat count compression), the multiplexer that cuts packets at the end of a Super Block, TMDS <-> Tri-Byte adaptors to `hdmi::source` / `hdmi::sink` |
| Stream models | 6.5 | `stream.rs` | `FrlSource` (Tri-Bytes -> packets -> Super Blocks -> lanes -> scrambling -> 16b18b, gap policy seeded), `FrlRx` (the shared receiver: lane decode, lock, CED, Super Block assembly, RS), `FrlSink` (packets -> Tri-Bytes) |
| Link training | 6.4.2, Figure 6-15, Tables 6-31 .. 6-34 | `train.rs` | LTP generators (LTP1 .. LTP8, Tables 6-32 / 6-33), `ScdcPort`, `SourceFsm` and `SinkFsm` (LTS:1 .. LTS:P, LTS:L), tFLT, rate fallback, FFE steps, LTP3 rule, FLT_no_timeout |
| Rules, checker | all | `rules.rs`, `check.rs` | 32 rules `HDMI21-F1 .. F12`, `R1 .. R3`, `L1 .. L4`, `T1 .. T13`, every numeric limit through `mutation::lim("V21.*")` |

Every uncompressed 4:4:4 / 4:2:2 / 4:2:0 line is, at this layer, a run of Tri-Bytes (the pixel packing is the video layer's: `hdmi::deepcolor`, the 4:2:0 item of the lead): the FRL layer
carries 3 bytes per TMDS character period whatever they mean; 4:2:0 only changes the Tri-Byte count per line (6.5.1.4.1 / 6.5.1.4.4: an even Tri-Byte count is zero padding case 1, an odd one case 4).

## 2. Anchors: printed values the code is checked against

* **Table 6-59** (the first 16 LFSR values of all four lanes) and **Table 6-33** (the first values of LTP5 .. LTP8: the seed and the next six values per lane, after four SR characters): exact (`scr.rs`, `train.rs`).
* **Table 6-62**: SR and SSB for RFD > 0 and RFD < 0, bit exact (`c16b18b.rs`); the comma bit sequences 0b00000001000 / 0b11111110111 are inside both and in no data stream (exhaustive over every adjacent
  pair of data words and over every data / special / data triple); RFD / RMD / RED in {+-1, +-3} for all 65536 characters and all four initial RFDs.
* **6.5.4**: p(x) = x^8 + x^4 + x^3 + x^2 + 1 and g(x) = x^4 + 15 x^3 + 54 x^2 + 120 x + 64 printed: g(x) is checked to be exactly the product of (x + alpha^i), i = 0 .. 3 with alpha = 2 (pins the field, the
  primitive element and the first root).
* **6.5.4.2**: all 16 lines "Breaking Character Block b up into groups of 16 bytes, Byte i, j, k, l get loaded into RSx" are reproduced by the dealing rule (`superblock.rs`); the 3 lane rule "Every 4th byte, from
  B0 through B1000 gets loaded into RS Block 0 ..." and the parity cells of Figures 6-42, 6-43, 6-44 (character 502 .. 509 of the Character Blocks) agree. 6.5.5: the period ranges 0 .. 169, 170 .. 339, ... (3 lanes) and
  "Character Block 1 starts on lane 2 in period 127" (4 lanes).
* **Figures 6-31 .. 6-36**: the Map Length of the single Active Video packet for HCactivebytes = 18, 19, 20, 21, 22, 17 (13, 15, 15, 15, 16, 13) and the three kinds of zero padding of cases 1 .. 6; **Figure 6-30**: 8520 bytes starting
  on the first character of a Super Block are cut into packets of 1023, 985, 1023, 985 and 252 (sum of the Map Lengths of a Super Block 2008); **Figure 6-38**: repeat count runs 528 -> 66 x RC7, 156 -> 19 x RC7 + RC3,
  533 -> 66 x RC7 + RC4, 5 -> RC4; **Table 6-36** (guard band bytes 0xAB 0x55 0xAB from the TMDS characters of `hdmi::tmds`); **Table 6-37** bit positions.
* **10.4.1** SCDC: FRL_Rate / FFE_Levels in 0x31 (FFE_Levels in bits 7:4), the LTP_req nibbles of 0x41 / 0x42, FLT_ready, lock bits, FRL_start / FLT_update; the register file itself is `hdmi::scdc::Scdc` (the lead's), `ced.rs` has its own
  counter model and the same layout (checked bit-exact against it in `frl_scdc.rs`).

## 3. UNVERIFIED and "defined here"

* **UNVERIFIED: the 16b18b data code map.** 6.5.8 says Sources "shall use" the 9b10b and 7b8b lookup tables of the companion file `HDMI_16b18b_Coding_v1.xlsx`; that file is not in the specification text, not in the PDF (no
  attachment: `pdfdetach -list` is empty) and not under `/root/hw-specs`. The tables of `c16b18b.rs` are therefore a documented CONSTRUCTION (rule in the module header, reproduced independently in `frl_src.sv`) that satisfies every
  property the text states (Table 6-62, disparity values, comma uniqueness, RFD / RMD / RED) and nothing more. A stream coded here is NOT claimed to be bit-identical to a real device's, and the model does not detect "wrong"
  data code words of a real transmitter. When the spreadsheet is available only the two tables of `c16b18b::build` have to change.
* **UNVERIFIED: Reed-Solomon test vectors.** 6.5.4.4 describes three vectors (a single 1, all 1, random) whose values are in `HDMI_ReedSolomon_TestVectors_v1.xlsx`, also not available. The order in which the symbols of a block enter the
  encoder (B0 first = highest power) and the order of the parity symbols (PS0 = the x^3 coefficient of the remainder, the first symbol the register of Figure 6-41 shifts out) are the usual systematic reading; they are
  tested for internal consistency (codeword, correction of every single error and of random double errors) and against g(x) only.
* **Reed-Solomon detection is weak by construction**: about half of the random patterns of 3 or more symbol errors decode to a wrong codeword (RS(255,251), t = 2). The end-to-end "uncorrectable" run injects a FIXED pattern
  proved uncorrectable in `crates/hdmi/tests/frl_e2e_pattern.rs`.
* Lane lock (6.5.9): "repeating 3 times" is read as three complete units (marker + 680 / 510 periods); lock is set at the end of the third unit (`lanes::LaneLock`). The lock-bit latency of the sink (rules L2 / L3) is one Super Block period
  (and 3 for a stream that stops): the text gives none (defined here).
* Character error detection (6.6.1): the sink does not know the transmitter's initial RFD, so `ced::LaneCed` keeps the set of running disparities still consistent with the stream and counts an error when a character overruns +-3 under all of
  them (defined here; on an error free stream no error is ever counted).
* Link training timing the text leaves open: SCDC accesses take no time inside the machines; the sink answers `respond_ps` after the FRL_Rate write; the Source polls every `poll_ps` and clears FLT_update `clear_ps` after the poll that saw it.
  "should" items (poll <= 2 ms, clear <= 10 ms) are rules T4 / T5 with those limits; "shall" items (tFLT, the sink's 10 ms and tFLT) are T3, T6, T7.
* Raw training patterns (LTP1 .. LTP4) leave the running disparity of the lane unchanged; the character phase of LTP4 (256 bit period, 14.2 characters) starts at bit 0 of the pattern at the first character (defined here).
* The SSB / SR schedule starts with an SR (the scramblers have to be reset): Super Block n carries SR when n mod 33 = 0, else SSB.
* The HDCP 2.2 keep-out region (6.5.1.5: no Repeat Count compression around the window of opportunity) is defined by the HDCP mapping specification relative to ENC_EN, which this model does not carry: `packet::blank_chars` takes the region
  as an optional parameter; nothing checks it.
* End-to-end test bench conventions: the lanes are parallel 18 bit words per character clock (no serialisation, no lane skew); the character clock is 2000 ps for every FRL_Rate; the SCDC timers run 1000 times faster than the
  specification's (500 cycles = 1 specification millisecond) and the checker divides its training limits by the same scale (`CheckCfg::scale`); a register access takes 12 clock cycles.

## 4. Rules and version history

32 rules, every one with a section citation or "defined here" and a reason; all are new in HDMI 2.1 (`since` = 2.1 by the `HDMI21-` prefix), so `History` is `all` and `rev.rs` needs no row. `Rev` gating:
the checker is an FRL checker, used only on links that train FRL.

## 5. End to end under Carcilator

`tools/hdmi2/configs.d/frl.sh`: configurations `frl4` (4 lanes), `frl4fb` (the link fails above FRL_Rate 5), `frl4ffe` (the sink needs TxFFE updates), `frl4end` (the sink never finishes), `frl3` (3 lanes); runs: clean runs, symbol errors
(corrected, counted, no violation), 23 source faults and 6 sink faults (29 FAIL runs), each expected to be caught by exactly its own rule: 29 of the 32 rules have an end-to-end fault run; **L1, L3 and T10 are covered by the
Rust negatives only** (the SV source has no way to make the foreign sink set a lock bit early / keep it, and the sink never requests LTP3). Everything that depends on a seed (start delay, gaps and packet cuts, video bytes, the position
of the character and symbol errors, the Super Block that +FAULT=11 damages) depends on `+SEED=n`. The SV source is written from the text (and from the construction rule for the data code), not transliterated from the Rust; the Tri-Byte
stream both sides use is the description at the top of `frl_src.sv`. Retraining from LTS:P (the sink asks for it) is covered by the Rust Bench test `retraining_from_lts_p_goes_back_through_lts_3_and_returns_to_lts_p_without_a_violation`;
no end-to-end run exercises it (the foreign sink never requests it).

Result (this tree): `tools/hdmi2/run_all.sh frl4 frl4fb frl4ffe frl4end frl3` = 36 runs (7 PASS, 29 FAIL), "runs matching their expectation: 36, not: 0"; `tools/hdmi2/sweep.sh 3` over the same configurations (seeds 1 .. 3): 108 runs, 0 mismatches. Two seeds differ:
the PASS lines of `frl3 +FAULT=40` are `tribytes=50944 gaps=6877` for seed 1 and `tribytes=50924 gaps=6911` for seed 2 (the gap policy, the packet cuts, the video bytes and the error position are seeded). The 20-seed sweep is for the lead to run
(`OUT_ROOT=/mnt/bulk/carc-scratch-models/hdmi2f/out HDMI_TARGET_PREFIX=hdmi2f SKIP_BUILD=1 tools/hdmi2/sweep.sh 20`, the five builds exist there).

## 6. Gaps (explicitly out of scope or not done)

* **6.5.6 Data Flow Metering and the capacity computations (Tables 6-38 ...)**, Section 7.8: not modelled; `FrlSource` inserts gaps by a seeded policy, not by the metering rule.
* **Compressed video transport / DSC (7.7)**: only the byte-level zero padding cases 2, 3, 5, 6 of 6.5.1.4 are modelled (`packet::active_chars(HCactivebytes)`), no DSC, no HCactive_bytes EMP (10.10.2.2).
* **HDCP over FRL (6.7)**: no cipher stage (see the keep-out item above).
* **Electrical (6.4.1)**, TxFFE analog levels and FFE training beyond the SCDC handshake (6.4.2.4.3, the TxFFE_*_Only test modes of 0x35 are not modelled by the machines).
* The SCDC read-request / update-flag polling rules of 10.4.1.3.1 (once per field, at least once per 250 ms) are not FRL rules here.
* "Shall"s of 6.4.2 that nothing checks: the Sink does not reprogram Ln(x)_LTP_req before FLT_update is cleared; the Sink sets Ln(x)_LTP_req to 0xF on all active lanes simultaneously; SR characters are transmitted simultaneously on all
  lanes of LTP5 .. LTP8; FFE_Levels is 0 when the Source does not support TxFFE selection (6.4.2.4.1); "Sinks shall program FLT_update within 10 ms" after anything but the FRL_Rate write.
* The 4:2:2 / 4:2:0 statement of section 1 is tested as "the FRL layer moves any Tri-Byte stream bit-exactly" (`tri_byte_streams_of_other_pixel_encodings_cross_the_frl_layer_bit_exactly`: 4:2:2 packed pixels, even and odd Tri-Byte counts per line);
  the 4:2:0 pixel packing and its half Tri-Byte rate belong to the 4:2:0 item.
* Source side TxFFE levels do not change the characters (no analog model); the Source Test Configuration bits FRL_Max / DSC_FRL_Max are not driven.
* No lane skew / deskew (the lanes are aligned in the model); no Hot Plug Detect / +5 V resets of the CED and RSCC registers (the lead's `Scdc` does them).
