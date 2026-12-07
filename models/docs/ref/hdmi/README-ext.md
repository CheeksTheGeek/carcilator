<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 2.1 ALLM / EMP / VRR / FVA and eARC (slice e)

Models, rules, tests and end-to-end benches of four HDMI 2.1 features, written from the HDMI 2.1 text in `/mnt/bulk/carc-scratch-models/hdmi2/spec/h21.txt` (section numbers below
are those of that document). The 2.0 document has no ALLM, EMP, VRR, FVA or eARC text (grep of `h20.txt`), so those rules are `Since 2.1` (`HDMI21-*`, the revision comes from the ID prefix, `hdmi::rev::since`)
and a checker held to a lower `Rev` reports nothing for them (`a_21_checker_is_silent_for_older_revisions`: ALLM / EMP / VRR / `check_edid` / `CmChecker` / `DmacChecker`). The exception is the HF-VSIF:
it exists in 2.0 (H20 10.2, PB5 = reserved bits 7:1 + `3D_Valid`) and 2.1 only redefines PB5 (CCBPC, ALLM_Mode), so its format and checksum rules are `HDMI2-L2` / `HDMI2-L3` (Since 2.0, applied by
a 2.0 checker with the 2.0 reading of PB5) and have a `rev::HISTORY` row; `HDMI21-L1` (ALLM_Mode needs the HF-VSDB ALLM bit) and `L4` are 2.1-new.

| part | files | rules |
|------|-------|-------|
| ALLM + HF-VSIF (10.11, 10.2) | `crates/hdmi/src/ext/allm.rs` | `HDMI2-L2`, `HDMI2-L3`, `HDMI21-L1`, `HDMI21-L4` |
| EMP transport (8.8, 10.10) | `ext/emp.rs` | `HDMI21-M1..M15` |
| VRR / FVA, Video Timing EMP (7.6, 10.10.2.4) | `ext/vrr.rs`, `ext/checker.rs` | `HDMI21-V1..V19` |
| eARC Common Mode Data Channel (9.5.3) | `crates/hdmi/src/earc.rs`, `earc/nodes.rs`, `earc/cds.rs` | `HDMI21-A1..A37` (`A6` unused) |
| eARC Differential Mode Audio Channel (9.5.2) | `earc/dmac.rs` | `HDMI21-A38..A50` |
| rules | `ext/rules.rs`, `earc_rules.rs`, catalogue `docs/ref/hdmi/rules2.md` | 38 + 49 = 87 |
| tests | `tests/ext_neg.rs` (26), `tests/earc_neg.rs` (19), `tests/dmac_neg.rs` (10) | negative per rule, clean twin, at-limit, picosecond-exact |
| RTL | `rtl/hdmi2_ref/{ext_src,tb_ext,earc_rx,tb_earc,dmac_src,tb_dmac}.sv` | independent of the Rust |
| Carcilator | `crates/hdmi2-carc/src/{ext,earc}.rs`, `tools/hdmi2/{shell.d,kinds.d,configs.d}/{ext,earc,dmac}*` | |

The sink capabilities are the lead's `hdmi::hf_vsdb::HfVsdb`; HF-VSDB framing and version rules are the lead's, the VRR fields (VRRMIN, VRRMAX, CNMVRR) are `HDMI21-V19`.

## What is modelled

* **ALLM**: HF-VSIF builder / parser (Tables 10-3, 10-4: PB5 = CCBPC, ALLM_Mode, 3D_Valid), the sink state machine of Figure 10-18 (`AllmSink`, low latency = ALLM_Mode OR user
  setting, reaction time a parameter) and the checker: ALLM_Mode only for a sink with the HF-VSDB ALLM bit (L1), HF-VSIF format (L2) and checksum (L3), the sink's reaction within 1 s (L4, "should").
* **EMP**: header and data set fields (Tables 8-17, 8-18, 8-19), data set fragmenting / reassembly (21 + 28 bytes per EMP, Sequence_Index modulo 256), First / Last / New / End /
  DS_Type rules, one transmission per MTW, whole data set inside one MTW, no interleaving, 9-MTW period, the FAPA (`FAPA_End = FVA_Factor x FLOOR(Vblank / 2)`, both
  `FAPA_start_location` values), supported data sets, the Video Timing data set parameters, and the sink's EM timeout of 10 sequential MTWs (`EmSink`).
* **VRR / FVA**: Table 7-12 vertical timing, FVA_FactorMAX (Table 7-13), MMAX, MMIN (Table 7-15), VRRLIM, MDelta,Limit, RMRR in integer arithmetic; the worked values of the text are
  test oracles (1139, 2278, 1705, 4534, 225, -900, -964, 562, Table 7-17 factors 2 / 5 / 1 / 3, RMRR 115.38 / 258.62 Hz); the Video Timing EMP of Table 10-31 and its field rules; negative
  MVRR, M_CONST pairs and the +-0.1 % error, CinemaVRR, accuracy of FVA_Factor_M1 against the transmitted timing, a missing Video Timing EMP.
* **eARC CMDC**: biphase-mark bursts (`Burst`), the 26-bit packet with BCH(15,10) ECC and parity, COMMA ON / OFF, discovery and disconnect (Figures 9-22, 9-23, Table 9-31), the
  eARC TX (`EarcTx`) and RX (`EarcRx`) nodes (time driven like `cec.rs`), read / write transactions (Table 9-36), heartbeat and status registers (Tables 9-37, 9-38), latency control
  (Tables 9-39, 9-40) and the Capabilities Data Structure (Tables 9-41 .. 9-44); `CmChecker` judges the wires.
* **eARC DMAC**: IEC 60958 sub-frames with B / M / W preambles and biphase-mark coding of slots 4 .. 31, the falling-edge modulation, channel status (Tables 9-23 .. 9-28), MUTE and
  format change (9.5.2.5), the IEC 61937 BCH(32,24) ECC with even-bit interleaving (Figure 9-19), U-bit messages with the CRC of Figure 9-18; `DmacChecker` judges the edge stream.

## "Defined here" (the text leaves it open) and why

* **MTW** is only a pointer to CTA-861-G 6.10.1 (not in the text): defined as the interval from the end of an active video region (or, with FAPA_start_location, from its first active
  pixel) to the start of the next active region. The EMP checker is fed `packet` and `end_mtw` by the caller (an MTW begins where the previous one ended).
* **Packet level** for EMP / HF-VSIF: the checkers take a packet with the time and a position (`in_active`, `lines_to_next_active`); the TMDS / FRL data island carrier, packet BCH
  parity and island timing belong to the link slices. Packet-level position is the abstraction the E2E bench uses (byte-serial packets plus raster signals).
* **New flag**: an identical DS_Type 0 payload must clear New for both Sync values (the text says "shall" for Sync = 1, "should" for Sync = 0 plus a 100 ms rule that is not modelled).
  A zero-length data set that is not a minimum length data set needs End = 1 (MLDS reading). A data set after End = 1 counts as a restart (New = 1).
* **M_CONST**: the "pair" is read as the MVRR values of one M_CONST = 1 run spanning at most two sequential values (7.6.3.4); the error is the accumulated frame period error
  against a target the caller gives, over 0.1 % of the target period (10.10.2.4), exceeding for more than one frame in a row. The informative 0.5 % / 24.976 figures of 7.6.4.2 are typos
  (they contradict 10.10.2.4 and Table 7-20). The CinemaVRR floor is checked on the target period (24/1.001 Hz = 41 708 333 333 ps).
* **FVA_FactorMAX**: FRL bandwidth uses a caller supplied overhead (Table 6-41 is the FRL slice's); compressed video `bppMin` (Table 7-23) is not modelled.
* **eARC pins**: the text has no digital pin model: one wire, idle high, each side drives `Option<bool>`, the first level of a burst is low; HPD is a separate wire driven by the TX.
* **TeARC_CM_DRIVE_STOP**: the table row has two numbers; read as typical 1 us, maximum 2 us. **TeARC_RX_TIMEOUT** (250 .. 300 ms) cannot be observed apart from the COMMA
  count (at most 11 intervals of at most 11 + 11 ms = 242 ms): `A6` is therefore not a rule. TX-side timeouts (TeARC_TX_TIMEOUT, CONN_START) and the 8 .. 12 ms COMMA the TX
  accepts are node behaviour, not rules; the 45 ms heartbeat minimum is a recommendation (only the 55 ms maximum is a rule).
* **Discovery bookkeeping**: an attempt that ends without heartbeat is judged 50 ms after its last COMMA OFF (defined here); `last heartbeat` for the lost-heartbeat limit is the
  acknowledge of the EARC_TX_STAT write; a COMMA begun while HPD is low is only judged by A10.
* **DMAC geometry**: Figures 9-12 / 9-13 are not in the text extraction; read from the PDF: every cell starts with a rising edge, the falling edge follows 0.4 T (cell 0) / 0.6 T
  (cell 1), sampled at T / 2. The B and W preambles (11101000, 11100100) and parity convention are those of IEC 60958-1 (only M is printed). The sub-frame accuracy window (64
  cells) and the 1 ms "stream ended" silence are defined here; the rate limits 4.096 .. 98.304 Mbps are rounded outward to 10172 .. 244141 ps. The U-bit CRC register is the
  Galois realisation of Figure 9-18, the message is taken from the U bits of sub-frame 1.
* **Format change** (A46, A47): any channel status change except MUTE (bit 146); MUTE must be set in the two blocks before the first changed block; the stream must have been
  silent for at least 100 ms.

## Gaps (not modelled or not a rule), explicitly

* Sink-internal obligations no signal shows: continuous presentation during VRR, no unrelated video / audio longer than 1 s on an ALLM change, Sink handling of unrecognised data sets.
* CVTEM (compressed video EMP) and the HDR dynamic metadata data sets are transported and judged for framing / sequence only; their payload semantics are not modelled.
* The HF-VSIF 3D payload (PB6 ..) and the CCBPC range; MDelta is a "should".
* eARC: all electrical parameters (Tables 9-20, 9-21, 9-30: voltages, rise / fall times, jitter, eye), HEC / H14b ARC interplay, content protection, audio latency adjustment
  accuracy of the RX (TERX_LAT_ADJ), the rule that a TX only sends audio the Capabilities Data Structure allows, Compressed Layout B zero padding, channel status sample-rate
  bits and the Table 9-28 InfoFrame bytes, ACP / ISRC packet content inside the U-bit messages, and the A32 side channel (`note_cap_update` / `note_latency_update`) has no RTL source.
* End-to-end fault runs exist for the rules the reference RTL can inject; the rest are covered by the unit negatives and at-limit tests (see the next section).

## End-to-end (Carcilator) coverage

`tools/hdmi2/run_all.sh ext earc_cm dmac` (one build per bench, scenarios and sink capabilities by plusarg; `EARC_SHARD=i/n` splits the long eARC runs over several instances sharing one
build; an eARC run takes about 3 to 6 minutes of wall time on this loaded machine, far below `RUN_TIMEOUT=900`). Final tree, `OUT_ROOT=/mnt/bulk/carc-scratch-models/hdmi2x/out`:
seed 0: `ext` 37 of 37 runs match their expectation, `dmac` 17 of 17, `earc_cm` 23 of 23; seed 3: 37, 17 and 23 of the same; seed 4: `ext` 37, `dmac` 17 (a fault run expects the `HDMI RULES`
line to be exactly the injected rule; every PASS run has positive counters and an empty rule line). Every testbench takes `+SEED=n` (RTL: ALLM_Mode frames, MVRR values, audio samples,
U-bit payload and, for the eARC RX, the first COMMA delay 100 .. 139 ms, COMMA ON / OFF 9.4 .. 10.6 ms and turnover 8 .. 13 us; Rust TX: HPD time, first heartbeat delay, heartbeat period
46 .. 54 ms, latency request); the RTL LFSRs use all 32 seed bits. The PASS line carries a stream hash that differs between seeds, adjacent ones included (eARC PASS run: seed 0
`3be5fd5eae982d2b`, 3 `749533dfdd124267`, 4 `b9e220d17faadfe5`; the ext VRR run and the dmac stereo run differ for seeds 0 / 3 / 4 the same way).

* Rules with an RTL fault run: `L1 L2 L3 L4`, `M1 M2 M3 M4 M5 M7 M9 M10 M11 M12 M14 M15`, `V1 V2 V6 V7 V8 V9 V10 V12 V13 V14 V18 V19`, `A1 A2 A4 A5 A8 A13 A14 A15 A16 A17 A18 A19 A20 A22 A23 A24 A25
  A27 A35 A36 A37`, `A38 .. A50`.
* Unit negatives, at-limit and picosecond tests only (the reference RTL has no such defect): `M6 M8 M13`, `V3 V4 V5 V11 V15 V16 V17`, `A3 A7 A9 A10 A11 A12 A21 A26 A28 A29 A30 A31 A32
  A33 A34` (A3 and A7 are ps-exact in `earc_neg.rs`; the 12-interval run needs a TX that never answers, which the unit bench does with `TxCfg::heartbeats = Some(0)`; the `+HEARTBEATS=n` plusarg of the Rust TX needs n >= 1).
* The eARC reference RTL is the RX; the TX in the end-to-end bench is the Rust node (`EarcTx`), the audio source in the DMAC bench is `dmac_src.sv`. There is no reference RTL for the eARC TX.
