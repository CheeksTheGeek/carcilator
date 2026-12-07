<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HDMI 1.4 (and DVI 1.0 compatibility): what the models implement

Written from **High-Definition Multimedia Interface Specification Version 1.4** (HDMI Licensing, LLC, licensed; the PDF and its text
extraction stay outside git in `/mnt/ssd/carc-models-specs/hdmi/`). Section numbers below are that document's; "CEC n" is Supplement 1
(Consumer Electronics Control, bound into the same PDF). Everything is paraphrased; only short quotes are cited. The rule catalogue is
[rules.md](rules.md) (generated from the `Rule` enums by `crates/hdmi/tests/catalogue.rs`).

**HDMI 2.0 and 2.1** (the other two specifications, written from `HDMI_Specification_Version_2_0` and `HDMI_Specification_2_1`, extracts in `/mnt/ssd/carc-models-specs/hdmi2/`) are in three slice READMEs, with the rule
catalogue [rules2.md](rules2.md) (generated from the `Rule` enums by `crates/hdmi/tests/catalogue2.rs`, `HDMI_WRITE_CATALOGUE=1`; every rule with the revision it appears in and its history) and the mutation report
[mutation2.md](mutation2.md):

* [README-hdmi2.md](README-hdmi2.md): the TMDS slice of 2.0 (scrambling 6.1.2, the TMDS bit clock ratio 6.1.3, SCDC and the Read Request 10.4, YCbCr 4:2:0 7.1, the HF-VSDB 10.3), its end-to-end runs and the
  version history / compliance map.
* [README-frl.md](README-frl.md): the Fixed Rate Link of 2.1 (6.4 link training, 6.5 packets and Super Blocks, 6.5.4 Reed-Solomon, 6.5.8 16b/18b). **The 16b/18b 9b10b / 7b8b tables and the Reed-Solomon test vectors are UNVERIFIED**:
  they exist only in the companion spreadsheets `HDMI_16b18b_Coding_v1.xlsx` and `HDMI_ReedSolomon_TestVectors_v1.xlsx`, which are not among the licensed documents, and nothing is invented in their place (rules F4 .. F12, R1, R2, T12
  are listed in the last section of `rules2.md` as excluded from any compliance claim).
* [README-ext.md](README-ext.md): ALLM, EMP, VRR / FVA (2.1 10.x) and eARC (CMDC / DMAC).

Not in this specification, so not taken from it: CEA-861-D (video timings, VIC table, SVD/SAD layout, InfoFrame bit definitions beyond what
HDMI repeats), VESA E-EDID (base block layout), IEC 60958 (sub-frame and channel-status layout), the DVI 1.0 specification, I2C. Where a model
needs such a fact it is marked **defined here** or cites the standard by name without its text. **HDCP is out of scope** (see "Where HDCP
would attach").

## 1. Link architecture (5.1, 5.2)

Three TMDS data channels (0, 1, 2) and a clock channel. One TMDS clock period carries one 10-bit character per data channel. The link is
always in exactly one of three periods; a Control period is required between any two non-control periods (5.1.2).

| Period | Per character the three channels carry | Encoding |
|--------|---------------------------------------|----------|
| Control | ch0: HSYNC, VSYNC; ch1: CTL0, CTL1; ch2: CTL2, CTL3 (2 bits each) | 4 control characters per channel (Table 5-34 / 5.4.2) |
| Video data | ch0 B, ch1 G, ch2 R (8 bits each) | transition-minimised 8b to 10b with DC balance (5.4.4) |
| Data island | ch0: HSYNC (bit 0), VSYNC (bit 1), packet header bit (bit 2), bit 3 (see below); ch1, ch2: four packet bits each | TERC4, 4b to 10b (5.4.3) |

ch0 bit 3 in an island: Figure 5-3 of HDMI 1.4 (row D3 of TMDS channel 0 reads `1 | 0 | 1 | 1` left to right: the leading guard band, the first character of the packet, the rest
of the packet, the trailing guard band; the guard bands, TERC4 0xC..0xF, have it set) gives **0 on the first character of every packet and 1 on the other 31**.
Earlier versions of this note recorded the opposite polarity as an "interpretation" because the extracted figure rows looked garbled; the open source transmitter
hdl-util/hdmi (docs/ref/oss-hdmi-util.md) disagreed with it and re-reading the extraction settled it. Rule HDMI-I3 checks it (the earlier text called it HDMI-I6).

Serialisation order: q_out[0] first, q_out[9] last (5.4.1).

### Period structure

* **Control period**: at least tS,min = 12 characters (5.2.1.2, Table 5-3). The Source must also send an **extended control period** of at
  least 32 characters (tEXTS,min) at least every 50 ms (Table 5-4) so a Sink can resynchronise.
* **Preamble** (5.2.1.1): the last 8 characters of a control period before a video or island period are identical; (CTL0..CTL3) = 1000 announces
  a video data period, 1010 a data island. HSYNC and VSYNC may still vary. The code 1010 may appear nowhere else; the HDCP code 1001
  (ENC_EN) may only be used inside HDCP's window.
* **Video data period** (5.2.2): 2-character leading guard band, then the active pixels. No trailing guard band.
* **Data island period** (5.2.3): 2-character leading guard band, 1..18 packets of 32 characters (so the island is 36..580 characters with its
  trailing guard band), 2-character trailing guard band. At least one island is sent every two video fields while video is transmitted.

### Guard band characters

| Guard band | ch0 | ch1 | ch2 |
|------------|-----|-----|-----|
| Video leading (Table 5-5) | 1011001100 | 0100110011 | 1011001100 |
| Data island leading and trailing (Table 5-6) | TERC4 of 0xC..0xF (see below) | 0100110011 | 0100110011 |

The island guard band on ch0 is the TERC4 character of `{1, 1, VSYNC, HSYNC}` (values 0xC, 0xD, 0xE, 0xF as D[3:0]); 0xC = both low.
TERC4 0x8 (1011001100) is also the video guard band of ch0 and ch2, so characters must be classified by period context, never alone.

## 2. Character encodings (5.4)

### Control characters (5.4.2)
`(D1,D0)`: 00 -> 1101010100, 01 -> 0010101011, 10 -> 0101010100, 11 -> 1010101011 (as q_out[9:0]). ch0 uses D0 = HSYNC, D1 = VSYNC; ch1
D0 = CTL0, D1 = CTL1; ch2 D0 = CTL2, D1 = CTL3.

### TERC4 (5.4.3), q_out[9:0]
| D | char | D | char |
|---|------|---|------|
| 0 | 1010011100 | 8 | 1011001100 |
| 1 | 1001100011 | 9 | 0100111001 |
| 2 | 1011100100 | 10 | 0110011100 |
| 3 | 1011100010 | 11 | 1011000110 |
| 4 | 0101110001 | 12 | 1010001110 |
| 5 | 0100011110 | 13 | 1001110001 |
| 6 | 0110001110 | 14 | 0101100011 |
| 7 | 0100111100 | 15 | 1011000011 |

### Video data (5.4.4, Figures 5-7 and 5-8)
Stage 1 (transition minimising): with N1 = number of ones in D[7:0], choose XNOR when N1 > 4, or N1 == 4 and D[0] == 0, else XOR; q_m[0] = D[0],
q_m[i] = q_m[i-1] op D[i]; q_m[8] = 0 for XNOR, 1 for XOR. Stage 2 (DC balance) with the running disparity `cnt` (reset to zero on entering
each video period): invert q_m[7:0] and set q_out[9] when the disparity should be pulled back; q_out[8] = q_m[8]. The encoder emits one of
**460** distinct characters (the spec states the number). The decoder inverts q_m[7:0] when D[9] = 1 then undoes XOR/XNOR per D[8]. Video
characters have at most 5 transitions, control characters at least 7 (5.2.1.2); this is what a Sink uses for character synchronisation.

## 3. Packets (5.2.3.4, 5.2.3.5, 5.3)

A packet is 32 characters: a 24-bit header (HB0..HB2) plus 8 BCH parity bits on ch0 bit 2 (one bit per character, header byte HB0 first), and four
56-bit subpackets (SB0..SB6) each with 8 BCH parity bits (BCH block 0..3). BCH block k is carried on bit k of ch1 and ch2: even bits of the 64-bit
block on ch1 bit k, odd bits on ch2 bit k, so the block takes 32 characters. Both codes use G(x) = 1 + x^6 + x^7 + x^8 (127-cycle LFSR, Figure 5-5).

**Interpretation recorded here (the text gives no vector):** the encoder divides the bit stream, transmitted LSB first within each byte and byte
0 first, by G(x) (data enters at x^8, a systematic cyclic code); the parity byte is the remainder register, its bit 0 being the first parity bit
sent. Header parity covers 24 bits, subpacket parity 56 bits. Zero data has zero parity; a received codeword has a zero syndrome (the sink
checks it with a separately written bit-serial divider); the 127-bit period and distinctness of single-bit syndromes are unit-tested.

### Packet types (Table 5-8)

| HB0 | Packet | Notes |
|-----|--------|-------|
| 0x00 | Null | every byte zero; HB1, HB2 ignored by a Sink (5.3.2) |
| 0x01 | Audio Clock Regeneration | four identical subpackets; CTS (20 bits) in SB1..SB3, N (20 bits) in SB4..SB6; CTS 0 = no new value (5.3.3) |
| 0x02 | Audio Sample | HB1 = layout (bit 4) and sample_present sp3..sp0; HB2 = B.3..B.0 and sample_flat sp3..sp0; subpacket = 24-bit L and R samples, SB6 = PR CR UR VR PL CL UL VL (5.3.4) |
| 0x03 | General Control | Set_AVMUTE (SB0 bit 0), Clear_AVMUTE (bit 4), CD (SB1 low nibble), PP (SB1 high nibble), Default_Phase (SB2 bit 0); four identical subpackets (5.3.6) |
| 0x04 | ACP | audio content protection, type + 28 bytes (5.3.7) |
| 0x05 / 0x06 | ISRC1 / ISRC2 | (5.3.8) |
| 0x07 | One Bit Audio Sample | (5.3.9) |
| 0x08 | DST Audio | (5.3.10) |
| 0x09 | HBR Audio Stream | four IEC 60958 frames (7.6.2) |
| 0x0A | Gamut Metadata | HB1 = Next_Field, GBD_profile, Affected_Gamut_Seq_Num; HB2 = No_Current_GBD, Packet_Seq, Current_Gamut_Seq_Num (Table 5-30) |
| 0x80 + t | InfoFrame | HB1 = version, HB2 = length (<= 27); PB0 = checksum so that the byte sum of HB0..HB2 and PB0..PB(length) is zero (5.3.5) |

InfoFrame types used by HDMI: 0x81 Vendor Specific, 0x82 AVI, 0x83 Source Product Descriptor, 0x84 Audio, 0x85 MPEG Source. "InfoFrames not defined
in CEA-861-D or in this specification shall not be transmitted" (5.3.5).

### InfoFrame contents the models build and parse
* **AVI** (8.2.1, Tables 8-1..8-6): version 2, length 13. PB1 = Y1 Y0 A0 B1 B0 S1 S0; PB2 = C1 C0 M1 M0 R3..R0; PB3 = ITC EC2..0 Q1 Q0 SC1 SC0;
  PB4 = VIC6..0; PB5 = YQ1 YQ0 CN1 CN0 PR3..PR0; PB6..PB13 = bar information. Sent at least once per two video fields by any Source that can send it.
  VIC is 0 for extended (HDMI_VIC) formats and carries the 2D-equivalent VIC for 3D formats.
* **Audio** (8.2.2, Tables 8-7, 8-8): version 1, length 10. PB1 = CT3..0 (always 0) 0 CC2..0; PB2 = SF2..0 SS1..0 (0 for L-PCM / IEC 61937);
  PB3 = 0; PB4 = CA7..0; PB5 = DM_INH LSV3..0 0 LFEPBL1..0; the rest 0. Sent at least once per two fields while audio is active.
* **Vendor Specific** (8.2.3, Tables 8-10..8-12, H-1, H-2): version 1; PB1..PB3 = 0x03 0x0C 0x00 (IEEE 0x000C03, LSB first); PB4[7:5] =
  HDMI_Video_Format (000 none, 001 extended resolution: PB5 = HDMI_VIC, 010 3D: PB5[7:4] = 3D_Structure); 3D_Structure: 0000 frame packing,
  0001 field alternative, 0010 line alternative, 0011 side-by-side (full), 0100 L + depth, 0101 L + depth + graphics + graphics-depth, 1000
  side-by-side (half; PB6[7:4] = 3D_Ext_Data), others reserved. HDMI_VIC: 1 = 4Kx2K 29.97/30 Hz, 2 = 25 Hz, 3 = 23.98/24 Hz, 4 = 4096x2160 24 Hz.
* **SPD** (0x83) is carried as an InfoFrame with a caller-supplied body (defined by CEA-861-D, not here).

### Audio (7.2, 7.6)
* ACR: `128 * fS = f_TMDS * N / CTS`. N must satisfy `128 fS / 1500 Hz <= N <= 128 fS / 300 Hz` (7.2.1); average CTS = `f_TMDS * N / (128 fS)`
  (7.2.2). Tables 7-1..7-3 give recommended (N, CTS), e.g. 48 kHz at 25.2 MHz: N = 6144, CTS = 25200; 74.25 MHz: 6144 / 74250; 44.1 kHz
  at 27 MHz: 6272 / 30000. ACR packets nominally repeat at 128 fS / N and audio sample packets take priority (7.8.2).
* Layout 0: up to four 2-channel samples (one per subpacket); sample_present patterns are only 0000, 0001, 0011, 0111, 1111 (Table 7-7). Layout 1: one
  sample of 3..8 channels, subpackets carry channel pairs 1,2 / 3,4 / 5,6 / 7,8. `sample_flat` is meaningful only with `sample_present`.
* Channel status bits 24..27 give fS (Table 7-4): 1100 32 kHz, 0000 44.1, 0001 88.2, 0011 176.4, 0100 48, 0101 96, 0111 192, 1001 768. The parity
  bits PL / PR are IEC 60958 even parity.

### Deep colour and pixel packing (6.5)
Pixel groups: 24 bit = 1 pixel / 1 fragment; 30 bit = 4 pixels / 5 fragments; 36 bit = 2 / 3; 48 bit = 1 / 2. TMDS clock = pixel clock * bits/24. Each
fragment is one TMDS character per channel; the components B, G, R of the group are packed LSB first across the fragments of their own channel
(10P0 = A0..A7, 10P1 = A8 A9 B0..B5, 10P2 = B6..B9 C0..C3, 10P3 = C4..C9 D0 D1, 10P4 = D2..D9; 12P0 = A0..A7, 12P1 = A8..A11 B0..B3,
12P2 = B4..B11; 16P0 = A0..A7, 16P1 = A8..A15). During blanking HSYNC/VSYNC per pixel (S T U V) are carried per group: 24 bit S; 30 bit S T U V V; 36 bit S T T; 48 bit
S S. Preambles (8), guard bands (2) and packets (32) are unchanged. A GCP with CD != 0 reports the colour depth (CD 4 = 24, 5 = 30, 6 = 36, 7 = 48 bit)
and PP the packing phase of the last character of the preceding video period (PP 0 = phase 4, 1 = phase 1, 2 = phase 2, 3 = phase 3). Default_Phase = 1
promises every video period starts and ends on a group boundary. A Sink leaves deep colour after more than 4 fields without a GCP with CD != 0.
Pixel repetition (6.4, 6.5.4): AVI PR3..0 = repeat count; each pixel is sent PR + 1 times (components packed after repeating). YCbCr 4:2:2: ch1 = Y[11:4],
ch2 = C[11:4], ch0 = Y[3:0] | C[3:0] << 4, alternating Cb / Cr; YCbCr 4:4:4: ch0 Cb, ch1 Y, ch2 Cr.

## 4. DVI 1.0 compatibility (Appendix C, 8.3.5)

A Source assumes a DVI sink at power-up and on a new sink; it is an HDMI sink only if the first CEA extension of the E-EDID holds a Vendor-Specific
Data Block with IEEE 0x000C03 (any length). To a DVI sink: RGB only, **no video guard bands, no data islands**. A Sink assumes a DVI source until
it sees an HDMI indication (a guard band or island). A DVI source sends no guard band before video.

## 5. DDC, E-DDC, E-EDID, HPD (4.2.8, 4.2.9, 8.3..8.5, 8.7)

* DDC is I2C **Standard mode** (100 kHz max); a Sink may stretch SCL after the acknowledge; a Source waits while SCL is held low (8.4.1). DDC pull-ups
  (Source 1.5..2 kOhm, Sink SCL 47 kOhm) and 50 pF limits are electrical and not modelled.
* E-EDID is read at 0xA0/0xA1 (7-bit 0x50), 256 bytes per segment; the **segment pointer** is written at 0x60 (7-bit 0x30) and addresses the next 256-byte
  segment (two 128-byte blocks) at 0xA0; it reads as zero when unspecified and is reset at the completion of every command (8.4.3). Sinks provide EDID 1.3 plus up to
  255 extension blocks (32 KB) whenever HPD is asserted and should provide it within 20 ms of +5 V (8.4.4). The E-DDC read of a block above 1 is
  `S 0x60 A seg A Sr 0xA0 A off A Sr 0xA1 A data... NA P` (standard E-DDC sequence; the exact framing is VESA E-DDC, cited here only).
* E-EDID content as far as HDMI constrains it (8.3): the first 128 bytes are an EDID 1.3 structure; the first extension is a CEA Extension **version 3**
  (never v1 or v2); it contains the HDMI VSDB: tag 3, length N (5..31), IEEE 03 0C 00, source physical address A.B.C.D (4 nibbles), then optional
  Supports_AI, DC_48bit, DC_36bit, DC_30bit, DC_Y444, DVI_Dual (byte 6), Max_TMDS_Clock * 5 MHz (byte 7, must be set when > 165 MHz or any deep colour),
  latency presence flags and fields (video/audio latency in (ms / 2) + 1), CNC3..0, HDMI_VIC list, 3D presence. Sinks signal YCbCr by bits 4 and 5 of
  CEA extension byte 3. VSDB length and the checksum byte (each 128-byte block sums to 0 mod 256) are checked by the models.
* HPD (4.2.9, 8.5): a Sink asserts HPD (2.4..5.3 V) only when its EDID is readable and only when +5 V from the Source is present; a change of EDID contents is
  signalled by a low pulse of at least **100 ms**. A Source reads the EDID after HPD high. Physical address discovery (8.7): the CEC root has 0.0.0.0; a
  Source reads its address from the VSDB; a Sink assigns its input ports `my_address` with the first 0 digit replaced by the port number (F.F.F.F beyond five levels).

## 6. CEC (Supplement 1, "CEC n" clauses)

Single open-drain line, idle high. Frame = start bit + 1..16 blocks of 10 bits (8 information bits, MSB first, then EOM, then ACK). Times from CEC Figures 3-5:

| Item | Nominal | Window |
|------|---------|--------|
| Start bit: low | 3.7 ms | 3.5 .. 3.9 ms |
| Start bit: total | 4.5 ms | 4.3 .. 4.7 ms |
| Data bit period | 2.4 ms | 2.05 .. 2.75 ms |
| Logical 1: low | 0.6 ms | 0.4 .. 0.8 ms |
| Logical 0: low | 1.5 ms | 1.3 .. 1.7 ms |
| Safe sample window | 1.05 ms | 0.85 .. 1.25 ms after the bit start |
| Follower ACK: starts low | | within 0.35 ms of the bit start, ends 1.3 .. 1.7 ms |
| Error notification (follower low) | | 1.4 .. 1.6 x 2.4 ms |

The EOM bit is 1 on the last block; ACK is sent as 1 by the Initiator. For a directly addressed block the addressed Follower drives 0; for a broadcast the sense is
inverted (a Follower drives 0 to reject). Header block = initiator (4 bits) + destination (4 bits), MSB first; destination 15 is broadcast, initiator 15 is
unregistered. Arbitration: from the start-bit edge to the end of the initiator address bits an Initiator that reads low while it sends high has lost and becomes a
Follower (lowest address wins, the TV). Signal free time before a frame, in nominal bit periods measured from the start of the last bit of the previous frame:
>= 7 same initiator sending again, >= 5 new initiator, >= 3 after an unsuccessful attempt. Retransmit up to 5 times. A follower seeing a falling-edge spacing below the minimum
bit period (after a valid start bit) signals an error. Maximum message: 16 blocks (header + opcode + 14 operands). Logical addresses (CEC Table 5): 0 TV, 1/2/9 recording,
3/6/7/10 tuner, 4/8/11 playback, 5 audio system, 12/13 reserved, 14 specific use, 15 unregistered/broadcast. Allocation: poll own candidate address (initiator = destination);
an ACK means taken, try the next, no ACK keeps it. Opcodes modelled (CEC Tables 8-26): 0x00 Feature Abort (2 operands), 0x04 Image View On, 0x0D Text View On, 0x36 Standby,
0x46 Give OSD Name, 0x47 Set OSD Name (>= 1), 0x80 Routing Change (4), 0x82 Active Source (2), 0x83 Give Physical Address, 0x84 Report Physical Address (3), 0x86 Set
Stream Path (2), 0x87 Device Vendor ID (3), 0x8C Give Device Vendor ID, 0x8E Menu Status (1), 0x9D Inactive Source (2), 0x9E CEC Version (1), 0x9F Get CEC Version. A
Follower ignores a frame with fewer operand blocks than its opcode needs (CEC 7.3).

## 7. Where HDCP would attach

HDCP uses the DDC at 0x74/0x75 (7-bit 0x3A) for authentication and the control-period codes ENC_EN (CTL = 1001) / ENC_DIS in the "window of opportunity" before video and island
periods, and encrypts video and island characters. In these models: the checker flags CTL = 1001 as a violation (HDMI-P5) because no HDCP window is modelled; the source and
sink have no cipher stage between the encoder and the character stream (that stage would sit between `tmds::Encoder` output and the 10-bit characters); address 0x3A is not
implemented by the EDID target (a read of it is not acknowledged).

## 8. "Defined here"

* A time-driven model never reacts earlier than the instant it is evaluated; Carcilator wrappers carry a `wake` clock so a model is at most one wake period late
  (the same contract as `crates/periph`); fault injection uses two wake periods.
* The end-to-end video raster is a tiny VIC-0 frame (see `rtl/hdmi_ref`), the blanking just large enough for 12 control + 8 preamble + 2 guard + 32 + 2 + control.
* The 50 ms extended-control interval and the 100 ms HPD pulse are parameters of the checker (spec values by default; scaled by the testbench and reported).
* The MPEG Source InfoFrame (type 85h) is listed in Table 5-8 but its body is CEA-861-D's: version 1, length 10, PB1..PB4 bit rate, PB5 MF1 MF0 (bits 1:0) and FR (bit 4), bits 7:5 and 3:2 and PB6..PB10 zero (HDMI-K12, defined here).
* "Subsequent" for an ISRC1 packet with ISRC_Cont set is read as the very next packet (HDMI-K15, defined here).
* Rule limits quoted from tables are as printed; limits marked "defined here" in [rules.md](rules.md) are the model author's choice with the reason given there.

## 9. Gaps (known, listed so they are not mistaken for coverage)

* No CEA-861-D timing/VIC table: VIC 0 and the numbers in the spec's own tables only; Source/Sink format-support requirements (6.2.1) are not checked.
* IEC 60958 / IEC 61937 stream content is carried, not interpreted (only parity and fS in channel status).
* One-bit audio, DST, HBR packets are recognised and BCH-checked but their payload rules are not checked. ACP and ISRC (9.3, 8.8) are modelled for the formats the specification fixes (HDMI-K13 .. K15, HDMI-M4) but not the content protection
  semantics of the ACP types (the bytes of types 0, 1 and 3 beyond Table 5-19 are all-zero here: defined here) or the copy-control meaning of the ACP_Type 2 fields.
* TMDS electrical (4.2.4..4.2.7), HEC/ARC, CEC Supplement 2 (CDC), 3D timing tables (Table 8-14), E-EDID base-block internals other than what HDMI constrains.
* HDCP (see section 7).
* The reference RTL (section 10) generates deep colour (30 / 36 / 48 bit with the GCP, pixel groups of 4 / 2 / 1 pixels), YCbCr 4:4:4 and 4:2:2 (AVI Y, Figure 6-2 packing), 3D and HDMI_VIC Vendor Specific
  InfoFrames, Gamut Metadata and the SPD InfoFrame (parameters `DEPTH`, `CSP`, `VSI`, `GAMUT`, `SPD`; configs dc30, dc36y, dc48, y422, vsi3d, vsi4k of `tools/hdmi/run_all.sh`, the Rust sink compares pixels, AVI Y, the
  colour depth, the Vendor Specific InfoFrame, the SPD InfoFrame and the Gamut packets bit-exactly). The MPEG Source InfoFrame (`MPEG=1`), the ACP packet (`ACP=1`, ACP_Type 2) and an ISRC1 + ISRC2 pair (`ISRC=1`) are generated, the ACP / ISRC ones only when the E-EDID has Supports_AI
  (`ddc_edid_reader` parses it: output `ai`; configs `ai`, `noai`). Not generated: the 30 bit remnant bridge states (6.5.2, the Rust `Source` has none either),
  YCbCr 4:2:2 deep colour. The SV source reads the E-EDID again after a Hot Plug Detect low pulse (`reads` of `ddc_edid_reader`; the sink serves a changed EDID, physical address 1.0.0.0 -> 2.0.0.0, after the pulse of config
  `hpd`); when the re-read E-EDID is of the other kind (HDMI <-> DVI: `CHANGE_KIND`, configs `h2d` and `d2h`) the testbench holds the source in reset for 8 system clocks, restarts it with the mode of the new E-EDID and the link
  sink (`epoch` input) starts a fresh checker and sink in the new mode; the run passes only when the epoch left behind had >= 2 frames in the old mode and the final one is in the new mode (counter `switches`). Fault 30 (the source keeps
  the HDMI mode towards the DVI sink) is HDMI-M1 + HDMI-M2. `d2h` has no fault run: a source that stays DVI towards an HDMI sink is legal (C.3: a sink assumes a DVI source until it sees a guard band or data island), so no rule applies.
* Of the 81 rules, 49 distinct ones are also hit by an end-to-end fault run under Carcilator; the others are covered by the Rust negatives (one per rule, `tests/*`) only.

## 10. End-to-end under Carcilator (`crates/hdmi-carc`, `rtl/hdmi_ref`, `tools/hdmi`)

The reference RTL is SV source written for this project (no vendor model): `hdmi_src.sv` (a TMDS-character-level HDMI / DVI transmitter: raster, control periods, preambles, guard
bands, the video encoder of Figure 5-7, TERC4, BCH, AVI / Audio InfoFrames, GCP, ACR, audio samples, pixel repetition; its character stream is bit-identical to `hdmi::source::Source`
for the same raster, checked with `crates/hdmi/examples/check_dump.rs` under a quick simulator), `ddc_edid_reader.sv` (a Standard-mode I2C master that waits for Hot Plug Detect, reads
the E-EDID block by block and uses the E-DDC segment pointer above 255 bytes; it picks HDMI or DVI from the HDMI VSDB and passes the physical address on), `cec_src.sv` (a CEC
initiator + follower: bit timing, frames, arbitration, signal-free time, retransmission) and the testbenches `tb_hdmi.sv`, `tb_cec.sv`. The foreign modules (`hdmi-carc`) are the sink:
`hdmi_link_sink` (clocked by the TMDS clock; link checker + bit-exact frame / audio comparison; measures the TMDS clock on the wire, output `tmds_khz`, used by the DP++ run of `docs/ref/dp/README.md` section 37; ends the run), `hdmi_ddc_sink` (DDC target on `periph`, HPD driver, DDC / HPD / I2C /
E-EDID checkers), `hdmi_cec_node` (the TV: acknowledges and answers) and `hdmi_cec_mon` (CEC line checker; ends the run). `tools/hdmi/run_all.sh` builds every configuration and checks
the outcome of every run: PASS needs an empty `HDMI RULES` line, no violation, positive counters; a fault run needs the `HDMI RULES` line to be EXACTLY the rule ids of the injected
defect (a watchdog never counts). Every fault is a plusarg of a built configuration (`+FAULT=n`, `+EDID_FAULT=n`, `+DDC_FAULT=nack`, `+HPD_FAULT=5v|pulse`, `+CECSRC_FAULT=n`,
`+CEC_FAULT=acklow`, `+HDMI_MODE=n` for the runs in which the sink type is not known).

Choices made here (defined here): the TMDS clock of the testbench is 25 MHz (a 40 ns period), the system / DDC clock 10 MHz, the CEC clock 1 MHz; the TMDS clock starts only once the
E-EDID is read (a source does not have to send TMDS before that); ACR uses N = 6144 with CTS = 25000 (exact at 25 MHz and 48 kHz) and the first ACR packet is sent at once; CEC bit
times are the nominal values of the Supplement. A low pulse of at most 1.05 ms is a logical 1 to the checker (the sample time), so a "too long acknowledge" fault is 1.2 ms.

A real bug found by the end-to-end run: the DDC checker took a data byte driven by the sink (CEA byte 3 = 0x60) for the segment pointer address; it now only looks at the first byte after
a START / repeated START as an address (regression test `read_data_that_looks_like_an_address_is_not_a_segment_pointer`).

Changes of this revision: the stream starts at the VSYNC line of a blanking-only frame before frame 0 (so the General Control packet with the colour depth precedes the first video period; before, frame 0 of a deep colour
stream was unpacked with 24 bit packing); the CEC RTL follower answers a spurious pulse (a falling edge less than 2.05 ms after the previous one inside a frame) with an error notification of 3.6 ms (CEC 7.4), `+CEC_GLITCH=1`
injects such a spike in the first frame the TV initiates and `+CECSRC_FAULT=15` makes the notification 4.2 ms long: that run is `CEC-T3` (the spike itself, a bit period violation, as in the unit test) plus `CEC-T7`.
The spike is placed after data bit 3 of the TV's first header (the next bit is a 1): the TV's sample of it sees the error notification low (a collision) and retransmits, so the clean glitch run (`+CEC_GLITCH=1`) completes the script
and reports exactly `CEC-T3`. (Placed before a 0 bit the initiator cannot notice the notification before the acknowledge; the protocol model then carries on.)

## 11. Mutation of the checkers (`tools/hdmi/mutate.sh`)

`crates/hdmi/src/mutation.rs` (feature `mutation`, never default): every numeric limit goes through `lim(key, value)` (the CEC times through `within()`), every report through
`enabled(rule id)`. `tools/hdmi/gen_mutation_targets.py` lists the targets from the source (`--check` fails when `mutation-targets.txt` is out of date, and `mutate.sh` runs it first):
40 limits (each +1 and -1) and 81 rules (each switched off) = 161 mutants. A mutant is killed when any test of the crate fails. Result: 159 killed, 0 not reached, 2 survivors, both
equivalent mutants (explained): `E6.max` + 1 (the VSDB length field has 5 bits: 32 cannot be written) and `E6.min` - 1 (N = 4 is also flagged by the cross-check against the
fields the VSDB announces, so the lower edge of the range is redundant; kept because the specification states it). Re-run 2026-12-02 (after the HDMI-I3 polarity fix, under `prlimit --as=8589934592 -- timeout`): 161 targets, 159 killed, 2 survivors (the same two), 0 not reached, no kill by a crash / time-out. Limits that are not hooked (enumeration values such as the defined
CD / PP codes, InfoFrame types, VIC ranges) are covered by the rule negatives, not by the mutation run.

## 12. HDMI 2.0 / 2.1: version history and compliance map

The rule catalogue [rules2.md](rules2.md) has 183 rules (54 `HDMI2-*`, 129 `HDMI21-*`); every row has `Since` (the specification revision that introduced it: `HDMI2-*` 2.0, `HDMI21-*` 2.1) and `History` (`all`, or the 2.0 / 2.1
difference of the rule text: `HDMI2-S4 S6 S7 S11 S13 E4 L2` differ between the revisions, the scrambling, ratio, Read Request and 4:2:0 rules are word for word the same in both). `rev.rs` gates every checker by `Rev`, so an older link is not judged by a newer rule.

| Family | Rules | Clauses | Slice README | Test binaries (`crates/hdmi/tests`) |
|--------|-------|---------|--------------|-------------------------------------|
| `HDMI2-R` scrambling, scrambler status, TMDS bit clock ratio | 17 | 6.1.2, 6.1.3 | [README-hdmi2.md](README-hdmi2.md) | `link20_neg`, `link20_limits`, `link20_mut`, `loopback`, `hdmi20_mut2` |
| `HDMI2-S` SCDC, `HDMI2-Q` Read Request | 16 + 8 | 10.4, 10.4.4 | README-hdmi2.md | `scdc_model`, `scdc_mut`, `link20_*` |
| `HDMI2-Y` YCbCr 4:2:0 | 6 | 7.1 | README-hdmi2.md | `ycc420`, `link20_*`, `hdmi20_mut2` |
| `HDMI2-E` HF-VSDB, `HDMI2-L` HF-VSIF | 5 + 2 | 10.3.2, 10.2 | README-hdmi2.md, [README-ext.md](README-ext.md) | `edid_ddc`, `link20_limits`, `ext_neg` |
| `HDMI21-F N R T` Fixed Rate Link | 44 | 6.4 .. 6.6 | [README-frl.md](README-frl.md) | `frl_neg`, `frl_scdc`, `frl_e2e_pattern` |
| `HDMI21-L M V` ALLM, EMP, VRR / FVA | 36 | 7.6, 8.x, 10.10, 10.11 | README-ext.md | `ext_neg` |
| `HDMI21-A` eARC CMDC and DMAC | 49 | 9.4, 9.5 | README-ext.md | `earc_neg`, `dmac_neg` |

The end-to-end runs and which rules have a fault run are in the "End to end" section of each slice README (`tools/hdmi2/run_all.sh`, seeds with `tools/hdmi2/sweep.sh`).

**Compliance specification.** The HDMI Compliance Test Specification is not among the licensed documents (the 2.0 and 2.1 specifications and the HDCP mapping document are). The only compliance text in them is 6.1.2.4.1 "TMDS CTS Testing
Considerations" (a Sink must accept SSCPs more often than once per field), which is modelled and tested; there is no CTS test-ID map and none is written from memory.

**UNVERIFIED (nothing invented).** The 16b/18b 9b10b and 7b8b tables (6.5.8, Table 4-1) and the Reed-Solomon test vectors (6.5.4.4, Table 4-1) exist only in the companion spreadsheets `HDMI_16b18b_Coding_v1.xlsx` and
`HDMI_ReedSolomon_TestVectors_v1.xlsx`, which are not available. The model's versions are documented constructions (README-frl.md section 3, `c16b18b.rs`, `rs.rs`), and the rules that depend on them (`HDMI21-F4 .. F12`, `R1`, `R2`,
`T12`) are listed in the last section of rules2.md as excluded from any compliance claim.

**Mutation**: [mutation2.md](mutation2.md) (351 limit / rule-off mutants and 1641 source mutants; every survivor is closed by a test or a written equivalence argument).
