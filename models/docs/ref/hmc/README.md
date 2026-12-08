<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Hybrid Memory Cube (HMC) reference extraction

Source: "Hybrid Memory Cube Specification 2.1" (HMC Consortium, Pub. 10/15; file `HMC-Specification-Rev2.1-20151105.pdf`), text extract under
`/mnt/ssd/carc-models-specs/hmc/HMC-2.1.txt` (pdftotext -layout). Cited as "HMC 2.1 <section / table>". Only short quotes; no spec text is committed.

Revisions on disk: **2.1 only**. HMC 1.0 / 1.1 / 2.0 and the Register Addendum are NOT on disk. Version history therefore comes from the 2.1 "Revision History"
(2.1 versus 2.0 edits) and the in-text "identical to revision 1.x" notes; the revision-1.1 field layout is taken from the open-source openHMC controller
(unihd-cag/openhmc, `rtl/include/hmc_field_functions.h`, pinned in `tools/oss/hmc_openhmc.sh`), cited as "openHMC (rev 1.1 layout)", never from memory.

## 1. Layers and units
- A FLIT is 128 bits (16 B). Packets are 1 .. 17 FLITs, header 8 B at the start and tail 8 B at the end (Link Data Transmission, Transaction Layer, Packet Length).
- Serialization (Tables 3 .. 5): the least significant bits first; full width 16 lanes = 8 UI per FLIT, half width 8 lanes = 16 UI, quarter width 4 lanes = 32 UI.
  In UI n of a w-lane link, lane i carries FLIT bit n*w + i.
- Bit rates (Table 108): 12.5, 15, 25, 28, 30 Gb/s, +-100 ppm. UI = 1e6/rate ps (80, 66.667, 40, 35.714, 33.333 ps).
- Scrambling: PRBS31 `1 + x^-28 + x^-31` for protocol 2.x, PRBS15 `1 + x^-14 + x^-15` for protocol 1.x (Table 6). Per-lane seeds are not given in the text ("defined here").
- TS1 (Table 7): 16-bit character, bits 15..12 = 1111, 11..8 = 0000, 7..4 lane field (0xC highest active lane, 0x3 lowest, 0x5 other), 3..0 sequence (0..15, +1 per TS1).
- Lane run length: at most 100 identical consecutive bits per lane (Lane Run Length Limitation).

## 2. Packet formats (2.1)
Request header (Figure 15, Table 12): CUB[63:61], RES[60:58], ADRS[57:24], RES[23], TAG[22:12], LNG[11:7], CMD[6:0].
Request tail (Figure 16, Table 13): CRC[63:32], RTC[31:29], SLID[28:26], RES[25:22], Pb[21], SEQ[20:18], FRP[17:9], RRP[8:0].
Response header (Figure 17, Table 14): CUB[63:61], RES[60:42], SLID[41:39], RES[38:34], AF[33], RES[32:23], TAG[22:12], LNG[11:7], CMD[6:0].
Response tail (Figure 18, Table 15): CRC[63:32], RTC[31:29], ERRSTAT[28:22], DINV[21], SEQ[20:18], FRP[17:9], RRP[8:0].
Flow packets use the request layout. CRC: Koopman CRC-32K, polynomial x32+x30+x29+x28+x26+x20+x19+x17+x16+x15+x11+x10+x7+x6+x4+x2+x+1 (0x741B8CD7 normal
form), the LSB of the packet first, over the whole packet with the CRC field replaced by zeros. A FLIT of all zeros has a correct CRC (NULL FLIT), hence initial
value 0 and no final XOR (checked by `crc.rs` tests). A poisoned packet carries the inverted CRC; receiving one does not trigger a retry.
RTC encoding (Table 16): 0,1,2,4,8,16,32,64 tokens for 000 .. 111.

Revision 1.1 layout (openHMC): CMD[5:0], LNG[10:7], DLN[14:11], TAG[23:15] (9 bit), ADRS[57:24], CUB[63:61]; tail RRP[7:0], FRP[15:8], SEQ[18:16], ERRSTAT[26:20],
RTC[31:27] (5 bit), CRC[63:32]. The StartRetry / ClearErrorAbort flags are FRP bit 0 / 1 (flit bits 72 / 73 of openHMC for the 8-bit FRP).

## 3. Commands (Tables 23, 100, 101)
Request CMD (6..0) and request length: WR16..WR128 = 0001000 .. 0001111 (LNG 2..9), WR256 = 1001111 (17), MD_WR = 0010000 (2), P_WR16..P_WR128 = 0011000 .. 0011111,
P_WR256 = 1011111, RD16..RD128 = 0110000 .. 0110111 (LNG 1), RD256 = 1110111, MD_RD = 0101000 (1). Atomics: 2ADD8 0010010, ADD16 0010011, P_2ADD8 0100010,
P_ADD16 0100011, 2ADDS8R 1010010, ADDS16R 1010011, INC8 1010000, P_INC8 1010100, XOR16 1000000, OR16 1000001, NOR16 1000010, AND16 1000011, NAND16 1000100,
CASGT8 1100000, CASLT8 1100001, CASGT16 1100010, CASLT16 1100011, CASEQ8 1100100, CASZERO16 1100101, EQ16 1101000, EQ8 1101001, BWR 0010001, P_BWR 0100001,
BWR8R 1010001, SWAP16 1101010 (Table 23; Table 50 prints 1010001 for SWAP16 which collides with BWR8R: Table 23, the command table, is used; recorded in `history.md`).
Response CMD: RD_RS 0111000, WR_RS 0111001, MD_RD_RS 0111010, MD_WR_RS 0111011, ERROR 0111110. Flow CMD: NULL 000000, PRET 000001, TRET 000010, IRTRY 000011 (Table 101; corrected 2026-12-08, earlier text had 000011 / 000101 / 000111).
Response lengths: RD_RS 1 + data FLITs, WR_RS 1, MD_RD_RS 2, MD_WR_RS 1, ERROR 1. Atomic responses: WR_RS or RD_RS (2) with AF.
Valid-field summary (Table 102): NULL: everything 0. PRET: CMD, CRC, LNG, RRP valid; ADRS, CUB, FRP, RTC, SEQ, TAG must be 0. TRET: FRP, RTC, SEQ valid. IRTRY:
FRP valid (FRP[0] StartRetry, FRP[1] ClearErrorAbort), RRP valid, RTC and SEQ 0. Poisoned: CMD, ADRS, TAG, ERRSTAT, DINV, AF not valid; CRC, FRP, RRP, RTC, SEQ, LNG valid.

## 4. Flow control and retry (Packet Flow Control, Link Retry)
- One token = one FLIT of the receiver's input buffer. The transmitter decrements by LNG per non-flow packet and must not send when tokens < LNG. Flow packets (NULL, PRET,
  TRET, IRTRY) cost no tokens. Tokens return in the RTC of the next packet in the opposite direction or in a TRET (up to 64 per packet).
- Transaction-layer init: HMC sends TRETs first (first TRET FRP = 1, RRP = 0); host sends >= (largest response FLITs + 6) tokens (23 for 256 B), HMC accepts up to 1023
  tokens per link; more raises ERRSTAT 0x02 (host token overflow warning).
- SEQ: +1 per packet saved for retransmission (not PRET / IRTRY / NULL); first packet after reset carries 1; replayed packets keep their SEQ; modulo 8.
- FRP: position in the retry buffer (FLIT addressed, up to 512 FLITs) of the NEXT packet's header = (tail position + 1); the first packet (a TRET) has FRP 1. RRP:
  latest FRP extracted by the local link slave, 0 until one arrived; PRET carries it when nothing else is sent. TRET is saved in the retry buffer.
- Error abort (slave): LNG, CRC or SEQ error -> drop (or poison) the packet and all following, stop extracting FRP / RRP / RTC; the local master sends a contiguous stream
  of IRTRY packets with StartRetry (FRP[0]=1), programmable count, no NULL between; the peer answers with LinkRetry: IRTRY stream with ClearErrorAbort (FRP[1]=1), then
  replays all saved packets (RRP refreshed, CRC recomputed). The slave counts consecutive StartRetry (ClearErrorAbort) IRTRY up to the receive threshold; any other FLIT
  clears the counters; Error Abort is cleared by the ClearErrorAbort threshold. Retry timer: StartRetry repeats on timeout up to the attempt limit, then link_retry_failed.
- Poisoned packets still extract FRP / RRP / RTC; tokens of a poisoned packet are not returned until the retransmission arrived.
- NULL FLITs: >= 32 before the first non-NULL flow packet after TS1 (Power-On steps 5e, 5f); the sleep-exit figure notes the requester must receive non-NULL within 16 NULLs.

## 5. Addressing (Tables 9 .. 11)
34-bit ADRS: byte[3:0] ignored (16 B granularity), then per max block size (32/64/128/256 B) vault[4:0], bank (3 bits for 4 GB, 4 bits for 8 GB), DRAM bits above.
256 B: vault = ADRS[12:8], bank = ADRS[15:13] (4 GB) / [16:13] (8 GB); 128 B: vault [11:7], bank [14:12] / [15:12]; 64 B: vault [10:6], bank [13:11] / [14:11];
32 B: vault [9:5], bank [12:10] / [13:10]. Bits 33:32 ignored (4 GB), bit 33 ignored (8 GB). Vault [4:3] = quadrant, [2:0] = vault in quadrant. Each bank is 16 MB.
User-defined map: 5-bit vault LSB position and 5-bit bank LSB position (Address Mapping Mode Register, defined by the Register Addendum, not on disk: modelled as parameters).

## 6. Mode registers, atomics, errors
MODE READ / WRITE ADRS (Table 97): register[21:0], size[26:22] (0 = 32 bits, 1..31), start[31:27], 33:32 unused; data right-justified in the low 4 bytes; non-existent
register: MODE READ returns zeros (DINV 0), MODE WRITE answered but not performed; one mode request at a time. Atomics: Tables 27 .. 96 (operand layouts, atomic flag rules).
ERRSTAT (Tables 17 .. 22): 0x01 temp, 0x02 host token overflow, 0x03 poisoned data, 0x05 repair warning, 0x06 repair alarm, 0x07 cube attention, 0x10 SBE, 0x1F MUE,
0x20..0x23 link n retry in progress, 0x30 invalid command, 0x31 invalid length, 0x32 non-existent cube, 0x60..0x6F vault 0..15 critical, 0x50..0x5F vault 16..31 critical, 0x70..0x73 link retry failed,
0x78..0x7B input buffer overrun, 0x7D reliability temperature, 0x7E packet length fatal (LNG > 17), 0x7F internal fatal. Error response TAG[2:0] = CUB, TAG[10:3] = 0.

## 7. Timing (Tables 112, 113, generated by `tools/hmc/gen_timing.py` into `crates/hmc/src/timing_gen.rs`)
tRST >= 20 ns, tINIT <= 40 ms, tRESP1 <= 1 ms, tRESP2 <= 4 us, tRESP3 10 .. 200 ns, tPST <= 1.5 us, tIS >= 10 ns, tSS <= 500 ns, tSME <= 400 ns, tSD <= 150 us,
tSREF >= 1 ms, tOP >= 1 ms, tRXD / tTXD / tSigDet <= 50 us, tLRP 100 .. 250 ns, tLRT <= 1.5 us, tLRE <= 400 ns, tLRTPRBS 25 .. 50 ms, tHW >= 200 ms (Warm Reset).
tPSC and tQUIESCE are TBD / unnamed in the text: "defined here".

## 7b. Physical layer, logical sub-block (`crates/hmc/src/phy.rs`, rules PH1 .. PH5; full-width links only)
Link Serialization (Table 3): a 128-bit FLIT is 8 UI on 16 lanes, lane l carries FLIT bit 16u + l in UI u, least significant portion first (half / quarter width, Tables 4, 5: not modelled).
Scrambling (Table 6): PRBS31 `1 + x-28 + x-31` (protocol 2.x, default), PRBS15 `1 + x-14 + x-15` (1.x); "XOR the LSB of the LFSR with the data. Seeding values vary per lane."
TS1 (Table 7): 16-bit character `1111 0000 LLLL SSSS`, bit 0 sent first, L = 0xC on the highest numbered active lane, 0x3 on the lowest, 0x5 on any other, S a 4-bit counter incrementing per
TS1 sent on a lane (HMC-30G-VSR: the HMC transmitter may increment every 1, 2 or 4 characters); the TS1 -> NULL transition may fall on any byte boundary (note 5), so no odd-beat rule.
Run length: at most 100 consecutive identical digits on any lane ("a run of 101 or more ... must not be generated"), downstream and (by the HMC's own design) upstream.
Lane reversal (external lane 0 is internal lane 15) and per-lane polarity are detected by the receiver from the training sequence and "remain unchanged thereafter".
Defined here: the seed values (`phy::seed`, nonzero, different per lane); PRBS beats are all-zero data through the scrambler; the register is seeded when a transmitter starts after idle
and advances every UI of every non-idle beat; a TS1 phase starts at a character boundary; polarity of a lane is recovered from the 32nd digit of the zero-data training stream (the
recurrence holds up to a constant inversion), reversal from the lane fields of the first TS1 character; PH1 is judged on zero-data beats only (PRBS and the NULL FLITs before the first packet).

Independent reference (hmc5): `rtl/hmc_ref/hmc_phy.sv` is a lane-level SystemVerilog PHY written from the clauses above, sharing no code with `phy.rs`. `hmc_phy_tx` serializes the cube's FLIT-level beats (8 UI per beat,
lane l carries bit 16u + l), scrambles every lane with its own PRBS31 seed (`seedf`, the SV choice, different from `phy::seed`), generates the TS1 characters (hold 1 / 2 / 4) and puts them on a board that may reverse
the lanes and invert pins. `hmc_phy_rx` descrambles the host's lanes (it learns every lane's sequence from the first 32 UI of a stream and fixes the polarity at the 32nd digit), finds lane reversal from the first TS1
character and hands the cube the FLITs in logical lane order (`det_rev` / `det_inv` are cross-checked by the monitor against the wire the host model drove). The Rust `LineChk` judges the SV transmitter's pins, so PH1 .. PH5 of
the cube direction are judged against an independent implementation; the host direction is the Rust transmitter received by the SV receiver. SV fault knobs (`+PHYF=n`): 2 PH1, 4 PH2, 6 PH3, 8 PH4, 10 PH5, 12 PH5 (reversal
toggles), 14 PH4 (lane field); odd n = the same defect in the host's Rust transmitter. The sideband `k` (idle / PRBS / TS1 / FLIT) is shared by both ends, as in `phy.rs`.

## 7c. Link power state sequencing (rules PS1 .. PS3; HMC 2.1 Power State Management pp. 27-30, Table 8, Figures 11 / 12, Table 113)
Beyond the pin timing of PW1 .. PW8 (`chk.rs pin()`): PS1 a sleep (LxRXPS low longer than tLRP max) is entered only on a quiesced link: "all link traffic must be quiesced such that all requests have received a response or tQUIESCE has passed since the last request" (p. 27; tQUIESCE is named, not given: defined here, 10 us, `chk::TQUIESCE_PS`; judged at the rising edge, when the pulse proves to be a sleep, from the state at the falling edge). PS2 no request packet while LxRXPS is low (Figure 11: the downstream link carries NULL FLITs or is pulled high / low, note 4; flow packets and NULLs are legal, they return tokens and pointers while the cube drains). PS3 down mode at initialization (Table 8 "Down" method 1, p. 28): a link whose LxRXPS is LOW when P_RST_N rises is in down mode, the cube transmits nothing until LxRXPS rises (Tx lanes "pulled high or low"); reported once per down period. Sequence numbers, retry pointers and tokens continuing across sleep ("the sequence number (SEQ field) must continue from where it left off prior to sleep or down mode in both directions", p. 28) are judged by LK1 / LK2 / LK3 / FC* on the packets after the wake; the E2E run `+PWR=2 +RESUME=1` sends half the requests before the sleep and half after it so that the rules really see packets on both sides. Re-initialization after sleep or down mode (PRBS within tTXD, 32 NULL FLITs before the first packet, TS1 order) is judged by PW8 and IN1 .. IN4 as for a first initialization.
NOT modelled (the text gives a mechanism, the bench has one link): LINKPOWERMODE = 1 (direct down mode on LxRXPS fall), sleep-to-down transition tSD of the last active link, self refresh and tSREF across several links, the tSS stagger of simultaneous transitions, pass-through link LxTXPS, tPSC (TBD in the text).

## 7d. Revision 1.1 end-to-end configuration (`tools/hmc/run_all.sh` config `r11`, `-G REV=1`)
The SV reference (hmc_link.sv, hmc_cube.sv) takes `REV`: revision 1.1 field layout of openHMC `hmc_field_functions.h` (CMD 6 bit, LNG[10:7] and DLN[14:11], TAG 9 bit at [23:15], tail RRP[7:0], FRP[15:8], SEQ[18:16], ERRSTAT[26:20], RTC[31:27] as a plain count up to 31, 256-FLIT retry buffer, IRTRY flags at FRP bit 0 / 1). The host (Rust) and the checker run with `Rev::V1_1`; the request mix is the revision 1.1 subset of Table 23 (`since == 1`: WR16..128, P_WR, RD16..128, MD_WR / MD_RD, 2ADD8, ADD16, P_2ADD8, P_ADD16, BWR, P_BWR). LIMITS: the lane-level PHY of the bench is PRBS31 (2.x), so a 1.1 run connects the FLITs directly (no PH1 .. PH5 for revision 1.1 in the E2E; the 1.x scrambler PRBS15 is covered by the unit tests of `phy.rs` only); the cube never drives DINV in a 1.1 run (the 2.1 DINV bit lies inside the 1.1 ERRSTAT field of the model, `pkt.rs`); the 1.1 layout comes from openHMC, not from a 1.1 specification (not on disk).
Flow command codes (Table 101, CMD[5:0]): NULL 000000, PRET 000001, TRET 000010, IRTRY 000011. An earlier version of this file and of `cmd.rs` had 000011 / 000101 / 000111 (a model bug, found by the SV reference audit of 2026-12-08 and confirmed against openHMC `rx_crc_compare.v`, `rx_link.v`, `tx_link.v` at commit 0cf58e2f; fixed in `cmd.rs`, `mut_region_a.rs`, `hmc_link.sv`).

## 8. "Defined here" choices
Per-lane scrambler seeds; retry buffer depth (512 FLITs = pointer space); IRTRY transmit / receive counts (Register Addendum, absent); retry timeout and attempt limit; link
input buffer size; vault latency; poison code; tQUIESCE (PS1, 10 us); tPSC.
