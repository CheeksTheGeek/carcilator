<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB 3.x (Enhanced SuperSpeed): cited extraction

Source: **Universal Serial Bus 3.2 Specification, Revision 1.1, June 2022** (USB 3.0 Promoter Group; package `usb_32_202206.zip` from
`https://www.usb.org/document-library/usb-32-revision-11-june-2022`, saved in `/mnt/ssd/carc-models-specs/usb3/`; the file read is
`USB 3.2 Revision 1.1.pdf`, 569 pages, text extracted with `pdftotext -layout`). It folds in the ECNs of the package (Gen 1 SSCdf/dt, UFP exit
condition, Gen 1 SKP OS correction, NRDY/ERDY behaviour, ... ). All 19 ECN PDFs of the package (`USB 3.2 ECNs/`) were read (section 11): the ones that change a rule are folded in. PHY side: **PIPE 7.1** (Intel, ref. 643108,
`/mnt/ssd/carc-models-specs/pipe/pipe71.pdf`), USB mode (Tables 3-3, 6-5, 8-6, section 8.3.2, 8.7, 8.9, 8.12). Citations are `USB3 <section>` /
`USB3 Table n-m` and `PIPE <section>`. **"defined here"** marks a number or a choice the specifications leave open.

Extraction traps found (all verified against the rendered PDF pages, not the text dump): the dump drops the micro sign (`0.6 s` is 0.6 us in
Tables 6-30, 6-31, 6-33, 7-8, 8-36); Table 7-4 and Figures 7-3 / 7-7 / 7-13 / D-1 / D-2 / 6-12 are pictures; Figure D-3 draws a Gen 2 SKP ordered set of
28 symbols while 6.3.2.2 and 6.4.3.3 say a transmitted SKP OS is 24 symbols (192-bit payload; read here as 20 SKP + SKPEND + 3 seed symbols, N=5).

Layout of this directory: `README.md` (this file), `rules.md` (generated from `crates/usb3/src/rules.rs` by `tests/catalogue.rs`, gated),
`table_a.txt` (Appendix A Tables A-1, A-2: the 256 D codes and 12 K codes with both disparities, parsed from the PDF text), `kat_lfsr.txt`,
`kat_scrambled_zero.txt` (Appendix B.1 known answers).

## 1. Scope and "what is a Gen"

Gen 1x1 = SuperSpeed (5 GT/s, 8b/10b, 3-bit header sequence numbers, 4 header buffers, LCRD_A..D); Gen 1x2, Gen 2x1 (10 GT/s, 128b/132b) and Gen 2x2 are
SuperSpeedPlus (4-bit sequence numbers, Type 1 / Type 2 buffer credits LCRD1_x / LCRD2_x, TT field in ACK/DPH, length-field replica in the Gen 2
non-deferred DPH, up to 7 buffers in Gen 2x2) (USB3 7.1.1, 7.2.2.2, 7.2.4.1). The Rust MAC / host / device models and the link checker cover **Gen 1x1 and Gen 2x1**
(`Timing::gen2()`, `CheckCfg::gen2()`, `usb3::sym2`), negotiated (SCD / LBPM, 7.6) or by shortcut; the PIPE PHY model, the RTL device and the Carcilator runs cover both Gen 1x1 and negotiated Gen 2x1 (section 8.11, 10); Gen 1x2 and Gen 2x2 (two lanes) are modelled end to end (7.13, 7.14); Gen 2x2 under Carcilator is the `x22` / `x22fb` configurations of `tools/usb3/run_ext.sh`.

## 2. Physical layer: coding and scrambling (USB3 ch. 6)

### 2.1 Gen 1 (6.3.1)
* 8b/10b exactly as ANSI X3.230 clause 11 (`abcdei fghj`, bit `a` first); initial disparity free after electrical idle, receiver disparity starts at
  the first symbol that gives symbol lock; decode / disparity errors are reported to the link layer, the decoder substitutes K28.4 (SUB) for an
  invalid group and does not by itself cause Recovery (6.3.1.2, 6.3.1.4, 7.3.11). Tables A-1 / A-2 are in `table_a.txt`; the KAT in
  `crates/usb3/tests/kats.rs` encodes and decodes all 256 D + 12 K codes against them for both running disparities.
* Special symbols (Table 6-2), Gen 1 / Gen 2: SKP K28.1 / CCh, SKPEND - / 33h, SDP K28.2 / 96h, EDB K28.3 / 69h, SUB K28.4, COM K28.5 /
  (none), SHP K27.7 / 9Ah, DPHP - / 95h, END K29.7 / 65h, SLC K30.7 / 4Bh, EPF K23.7 / 36h, SDS - / E1h.
* Scrambling (6.3.1.3, App. B.1): 16-bit LFSR, `G(X) = X^16 + X^5 + X^4 + X^3 + 1`, seed FFFFh, reset by every COM sent or received (also BRST),
  advanced 8 shifts per symbol except SKP, XOR with data bit `D0 ^ LFSR D15` ... `D7 ^ D8`; K codes are not scrambled but do advance the LFSR; the D
  codes inside TS1/TS2/TSEQ are not scrambled; logical idle = scrambled 00h. App. B.1 C code is the normative reference; its first 128 LFSR states and
  first 304 scrambled-zero bytes are `kat_lfsr.txt` / `kat_scrambled_zero.txt` (Table 6-3 symbols 1..15 of TSEQ equal bytes 0..14 of that sequence).
  Lane 1 of Gen 1x2 uses seed 8000h (6.13.5).
* Scrambling can be disabled by the Disable Scrambling bit of the TS2 link function (6.4.1.1.2); how is implementation specific (**defined here**:
  the models keep scrambling on, the bit is encoded and decoded but never asserted).

### 2.2 Gen 2 (6.3.2)
* 128b/132b: 4-bit block header 0011b (data block) or 1100b (control block), 128-bit payload (16 symbols), SKP control block has a 192-bit payload (24
  symbols). Control blocks: TS1, TS2, TSEQ, SYNC, SKP, SDS; everything else is data blocks (Idle symbol 5Ah, packets, link commands). Single-bit header
  errors are corrected (Soft Error Count), two-bit errors force Recovery (6.3.2.2, 6.3.2.4, 7.3.12). Bits go LSB first (Figure 6-10).
* Scrambler (6.3.2.3, Figure 6-12): 23-bit LFSR `G(X) = X^23 + X^21 + X^16 + X^8 + X^5 + X^2 + 1`, seed 1DBFBCh (lane 0; 0607BBh lane 1), a Galois
  LFSR: output `D22`, feedback `D22` into `D0, D2, D5, D8, D16, D21` (read from the rendered Figure 6-12); data bit LSB first XOR `D22`. Block headers
  bypass and do not advance; TS1/2/TSEQ: symbol 0 bypasses and advances, 1..13 scrambled, 14/15 bypass+advance when used as DC-balance symbols else
  scrambled; SKP OS bypass and do not advance (and no symbol of a block whose symbol 0 is SKP / SKPEND advances the receiver LFSR); SDS bypasses but
  advances; SYNC bypasses and the LFSR is re-seeded after its last symbol; all data-block symbols scramble and advance; a SYNC OS every 16384 TSEQ and
  every 32 TS1/TS2 in Gen 2 training.
* Ordered sets (Tables 6-7..6-11): TS1 symbols 0-3 / 6-13 = 1Eh, 4 = 00h, 5 = link function; TS2 identifier 2Dh; TSEQ identifier 87h, symbols 4-5 = 00h;
  symbols 14-15 are the identifier or a DC-balance pair (DFh / F7h or 20h / 08h; algorithm 6.4.1.2.2: running balance > 31 at the end of symbol 11 ->
  both symbols, > 15 -> symbol 15 only; the balance counter saturates at +-511); SYNC = 00h FFh repeated 8 times; SDS = E1h x4 then 55h x12; SKP OS =
  `4N` x CCh, 33h (SKPEND), then three seed symbols (`~LFSR[22]:LFSR[22:16]`, `LFSR[15:8]`, `LFSR[7:0]`), receivers may see 4..36 SKP symbols (6.4.3.3).
  TSEQ count 524,288, SKP average spacing 40 blocks, elasticity buffer 11 symbols.
* **No known-answer scrambler sequence exists in the USB 3.2 text for Gen 2** (searched; the Gen 2 compliance pattern CP9 is "SYNC then 00h scrambled",
  Table 6-15, without bytes). The Gen 2 scrambler is therefore tested by properties (maximal period 2^23-1, SKP seed round trip, TS/SKP/data bypass rules) and
  pinned against a regression value; it is **not** claimed as a spec KAT (gaps, section 9).

### 2.3 Training sets, SKP, polarity (6.4)
* Gen 1 TS1 = COM x4, D0.0 (reserved), link function, D10.2 x10; TS2 identical with D5.2 x10; TSEQ = COM + the 15 bytes of Table 6-3 + D10.2 x16 (32
  symbols), 65,536 repeated in Polling.RxEQ with **no SKP** inside (6.4.1.1.1). TS1/TS2 may be interrupted only between sets by SKP OS.
* Link function symbol (Table 6-6): bit0 Reset (host only; Hot Reset), bit2 Loopback, bit3 Disable Scrambling, bit4 local loopback in repeater,
  bit5 retimer Tx compliance; bits 0 and 2 never both set (receivers ignore all bits if they are); bits 1, 6, 7 reserved zero.
* Gen 1 SKP OS = K28.1 K28.1 (Table 6-12); a transmitter keeps `Y` = symbols since the last SKP OS and sends `floor(Y/354)` SKP OSs after each TS1/TS2,
  LMP, DPP or logical idle, never inside a packet; remainder carried; `Y` resets on entering Polling.Active (6.4.3.1). Elasticity buffer 8 symbols.
* Polarity inversion: Gen 1 D10.2 arrives as D21.5 (6.4.2.1); Gen 2 SYNC arrives as FFh instead of 00h (6.4.2.2).
* Compliance patterns CP0..CP16 (Table 6-14): CP0 = scrambled D0.0 without SKP, CP1 D10.2, CP2 D24.3, CP3 K28.5, CP4 LFPS, CP5/6 K28.7, CP7/8 50-250
  ones/zeros, CP9 Gen 2 pseudo-random 65536 symbols; the pattern advances on Ping.LFPS.

### 2.4 LFPS and receiver detection (6.9, 6.11)
Tables read from the rendered pages. `tBurst` / `tRepeat`:

| Signal (Table 6-30, 6-31, 6-32) | tBurst | tRepeat |
|---|---|---|
| Polling.LFPS | 0.6 / 1.0 / 1.4 us (min/typ/max) | 6 / 10 / 14 us |
| Ping.LFPS, Gen 1x1 | 40 ns .. 200 ns, at least 2 LFPS cycles | 160 / 200 / 240 ms |
| Ping.LFPS, SuperSpeedPlus | 40 ns .. 160 ns, at least 2 cycles | 160 / 200 / 240 ms |
| Warm Reset (tReset) | 80 / 100 / 120 ms | - |
| U1 exit | 900 ns .. 2 ms (a receiver still detects 300 ns) | - |
| U2 / Loopback exit | 80 us .. 2 ms | - |
| U3 wakeup | 80 us .. 10 ms | - |

`tPeriod` 20..100 ns (20..80 ns SSP), duty 40..60 %. SCD1 = `0010`, SCD2 = `1101` sent LSb first as `tRepeat` 6..9 us (0) / 11..14 us (1), 9..11 us
illegal, ended by a >28 us burst then idle >= 2 x 14 us (6.9.4); LBPM: `tPWM` 2.0..2.4 us, logic 0 = 1/3 LFPS, 1 = 2/3 LFPS (6.9.5, Table 6-33).
Exit handshake (6.9.2, Table 6-31, `t10` initiator starts, `t11` responder starts, `t12` initiator exit, `t13` responder exit): U1 `t11-t10` 0.3 us..2 us
(2 ms with the U2 inactivity timer on), `t13-t10` >= 1.2 us, `t12-t11` 0.6..2 us, `t13-t11` 0.9..1.2 us, `t12-t10` >= 0.9 us; U2/Loopback: `t11-t10` 0.3 us..2
ms, `t12-t11` 0.6 us..2 ms, `t13-t11` 80 us..2 ms, `t12-t10` 80 us..2 ms; U3: `t11-t10` 0.3 us..10 ms, `t13-t10` <= 20 ms, `t12-t11` 0.6 us..10 ms, 80 us
minimum bursts; `tNoLFPSResponseTimeout` 2 ms (U1, U2), 10 ms (U3). Gap between the last LFPS cycle and the first SuperSpeed symbol <= 20 ns. A
successful exit handshake leads both ports to **Recovery** (7.2.4.2.7). Warm Reset detection `tResetDelay` 18..50 ms, de-assertion synchronous (6.9.3).
Receiver detection (6.11): the transmitter shifts the common mode positive only and measures the charge time; terminations are present in U1/U2/U3 and
absent in SS.Disabled; `Rx.Detect.Active` repeats each 12..120 ms (downstream) / 12 ms (upstream); a peripheral gives up after 8 detections (7.5.3).

## 3. Link layer (USB3 ch. 7)

### 3.1 Framing, packets, CRCs (7.2.1)
* Symbols are little-endian (7.1). Header packet = HPSTART (SHP SHP SHP EPF) + 12 header bytes + CRC-16 (2) + Link Control Word (2) = 20 symbols (Gen 1;
  also all Gen 2 header packets except the non-deferred DPH, which uses DPHSTART = DPHP x3 + EPF and appends two copies of the 16-bit length). DPP = SDP x3 EPF
  + 0..1024 data bytes + CRC-32 (4) + END x3 EPF (or EDB x3 EPF = DPPABORT, nullified). No gap between a DPH and its DPP. Any single corrupt symbol of a
  four-symbol framing OS is tolerated by receivers (>= 3 of 4 valid in order, Tables 7-9, 7-10); transmitters send all four.
* **CRC-16**: polynomial 100Bh, init FFFFh over the 12 header bytes bit 0 first, remainder complemented, result bit `k` is field bit `15-k` (Table 7-1), residual
  F6AAh. **CRC-5**: polynomial 00101b, init 11111b over the 11 LCW (or link command) bits 0..10, complemented, MSb to bit 11 .. LSb to bit 15, residual 01100b.
  **CRC-32**: polynomial 04C11DB7h, init FFFFFFFFh over the DPP bytes bit 0 first, complemented, result bit `k` is field bit `31-k` (Table 7-2), residual
  C704DD7Bh. The three KATs of Appendix D (Figures D-1 / D-2: a sample ERDY TP and a 9-byte sample DP with their CRC-16, CRC-5 and CRC-32) are in
  `tests/kats.rs`.
* Link Control Word (7.2.1.1.3, Table 8-2): bits 2:0 header sequence number (3 bits SS, 4 bits SSP using bit 3), 5:3 reserved (2 bits SSP: 5:4), 8:6 hub
  depth, 9 DL (delayed), 10 DF (deferred), 15:11 CRC-5.
* Link command (7.2.2): LCSTART (SLC x3, EPF) + 16-bit word + the same word again; word = 11 bits + CRC-5 in bits 15:11 (Table 7-4): bits 10:9 class, 8:7
  type, 6:4 reserved, 3:0 sub-type.
  `00/00` LGOOD_n (n in 2:0 SS, 3:0 SSP), `00/01` LCRD_x (b3 reserved, b2 credit series, b1:0 index A..D; SSP: b2=0 LCRD1_x, b2=1 LCRD2_x; Gen 2x2: b3 series,
  b2:0 index A..G), `00/10` LRTY, `00/11` LBAD, `01/00` LGO_U1 (sub-type 0001) / LGO_U2 (0010) / LGO_U3 (0011), `01/01` LAU, `01/10` LXU, `01/11` LPMA,
  `10/00` LUP, `10/11` LDN, everything else reserved. A SuperSpeed receiver accepts a link command only if both words are equal and their CRC-5 is good; a
  SuperSpeedPlus receiver accepts one good word when the other is bad (7.3.5). Link commands never sit inside a header packet, a DPP or between a DPH and
  its DPP; all scheduled SKP OSs go first (7.2.2.3).
* Logical idle: Gen 1 symbol 00h (scrambled), Gen 2 5Ah (7.2.3).

### 3.2 Header flow control, retry (7.2.4.1)
Each port keeps a Tx header sequence number, an ACK Tx header sequence number (expected LGOOD), an Rx header sequence number, up to four unacknowledged Tx
header buffers, four Rx header buffers (SS) and the Local / Remote Rx Header Buffer Credit counts.
* **Entry to U0** (7.2.4.1.1): start PENDING_HP_TIMER and CREDIT_HP_TIMER; send the **Header Sequence Number Advertisement** `LGOOD_(Rx seq - 1)` (Rx seq =
  0 from Polling / Hot Reset, the next expected one from Recovery; Tx seq = 0 or unchanged); then the **credit advertisement** `LCRD_A .. LCRD_(count)` with the
  credit index restarting at A and the remote count at 0 (local count 4 from Polling / Hot Reset); no header packet is sent before the advertisement is
  received and a remote credit is available; the peer's advertised `n` sets ACK Tx seq = n + 1 and flushes every Tx buffer with a sequence number <= n (all of
  them from Polling / Hot Reset); no low-power request before both advertisements are done.
* **Receiving a header packet** (7.2.4.1.5): check CRC-5, CRC-16, sequence number == Rx seq, a free Rx buffer. Good: one `LGOOD_n`, Rx seq + 1 (mod 8 / 16),
  consume a buffer. CRC error: one `LBAD`, ignore every later header packet until `LRTY` (or Recovery); third consecutive failure: go to Recovery without a third
  LBAD. Sequence mismatch or no buffer: Recovery. `LCRD_x` is sent when the packet has been processed (the buffer is free again), x advancing A,B,C,D,A..;
  LCRD is still sent after an LBAD.
* **Receiving LGOOD_n** (7.2.4.1.10): flush the Tx buffer with that number and advance ACK Tx seq; `n != ACK Tx seq` (not an advertisement) -> Recovery.
  **LCRD_x**: remote credit + 1; out of alphabetical order -> Recovery. **LBAD**: send one LRTY, then resend all unacknowledged header packets unchanged except
  DL = 1 (CRC-5 recomputed, CRC-16 unchanged, DPP re-sent by the host/device); retries consume no credit and keep their sequence numbers (7.2.4.1.3,
  7.2.4.1.12). Credits: a header packet sent for the first time after entering U0 (including after Recovery) consumes a remote credit; none is sent at zero.
* Timers (Tables 7-7, 7-8, 7-12): PENDING_HP_TIMER 10 us (Recovery on expiry), CREDIT_HP_TIMER 5000 us, `tDHPResponse` (LGOOD/LBAD within 2540 ns of the first
  bit of the header packet, Gen 1x1; 1610 ns Gen 2x1, 2270 ns Gen 1x2, 1355 ns Gen 2x2), a link command is processed within 200 ns, PM_LC_TIMER 4 us (x1) / 8 us
  (x2), PM_ENTRY_TIMER 8 / 16 us, Ux_EXIT_TIMER 6000 us, U1_MIN_RESIDENCY_TIMER 3 us, `tU0RecoveryTimeout` 1 ms (no link command), `tU0LTimeout` 10 us.
  All timers have 0..+50 % tolerance (7.5).
* Power management (7.2.4.2): LGO_Ux only when every packet received was answered by LGOOD + LCRD, every packet sent was answered, nothing is queued, both
  advertisements are done, and the higher layer directs it; the peer answers LAU (all those conditions, or Force_LinkPM_Accept) or LXU; after sending LGO_Ux
  no packet is sent until LXU; a missing LAU/LXU within PM_LC_TIMER -> Recovery; LAU is followed by one LPMA, nothing more is sent after LAU / LPMA; LAU sender
  enters Ux on LPMA, or at PM_ENTRY_TIMER expiry when neither LPMA nor TS1 arrived, goes to Recovery on TS1. U3: only a downstream port requests, an upstream
  port never rejects, three failed attempts -> eSS.Inactive. Concurrent requests: a downstream port that sent LGO and receives LGO_U1/U2 sends LXU; the
  upstream port waits for LXU then answers. Exit: LFPS handshake (2.4) -> Recovery; U1 exit not before U1_MIN_RESIDENCY_TIMER; a U1/U2 exit that does not
  reach U0 within Ux_EXIT_TIMER or tNoLFPSResponseTimeout -> eSS.Inactive; U3 wakeup retried after 100 ms.
* Error classes (7.3, Table 7-11): the Link Error Count (up to 65,535) counts U0 -> Recovery transitions caused by missing framing, Rx / ACK Tx sequence
  errors, advertisement errors; header packet CRC errors, invalid link commands, 8b/10b errors and single-bit Gen 2 errors only bump the Soft Error Count. Missing
  LGOOD / LCRD (or timer expiry), LGO_Ux without LAU/LXU, missing LUP/LDN -> Recovery.

### 3.3 LTSSM (7.5, Table 7-12)
States: eSS.Disabled, eSS.Inactive (.Quiet 12 ms, .Disconnect.Detect), Rx.Detect (.Reset, .Active, .Quiet), Polling (.LFPS, .LFPSPlus, .PortMatch, .PortConfig,
.RxEQ, .Active, .Configuration, .Idle), Compliance Mode, U0, U1, U2, U3, Recovery (.Active, .Configuration, .Idle), Loopback (.Active, .Exit), Hot Reset (.Active,
.Exit). Timeouts: `tPollingLFPSTimeout` 360 ms, `tPollingSCDLFPSTimeout` 60 us, `tPollingLBPMLFPSTimeout` 12 ms, `tPollingActive/ConfigurationTimeout` 12 ms (24 ms x2),
`tPollingIdleTimeout` 2 ms, `tU0RecoveryTimeout` 1 ms, `tU0LTimeout` 10 us, `tU1PingTimeout` 300 ms, `tRecoveryActiveTimeout` 12 ms,
`tRecoveryConfigurationTimeout` 6 ms, `tRecoveryIdleTimeout` 2 ms, `tLoopbackExitTimeout` 2 ms, `tHotResetActiveTimeout` 12 ms, `tHotResetExitTimeout` 2 ms,
`tU3WakeupRetryDelay`, `tU2RxdetDelay`, `tU3RxdetDelay` 100 ms. `cPollingTimeout` counts consecutive Polling -> Rx.Detect timeouts (saturates at 2, then
eSS.Inactive for a downstream port; a peripheral goes to eSS.Disabled).
* **Polling.LFPS**: Gen 1x1 ports send Polling.LFPS; exit to Polling.RxEQ after >= 16 bursts sent, 2 consecutive bursts received and 4 consecutive bursts sent
  after receiving one; never-succeeded 360 ms timeout -> Compliance Mode (upstream always, downstream when enabled). SSP ports first send SCD1 and fall
  back to plain Polling.LFPS after 4 SCD1 (7.5.4.3-7.5.4.4; LFPSPlus, PortMatch (Tables 7-13..7-15 rank Gen 2x2 > 2x1 > 1x2 > 1x1), PortConfig with PHY
  Ready LBPM: not modelled).
* **Polling.RxEQ**: send TSEQ (65,536 sets Gen 1 / 524,288 Gen 2), polarity detection on, then -> Polling.Active. **Polling.Active**: send TS1, -> Configuration
  on 8 consecutive identical TS1 or TS2 received; 12 ms timeout. **Polling.Configuration**: send TS2 (link function: Reset when directed, Loopback,
  Disable Scrambling), -> Idle after 8 consecutive identical TS2 received AND 16 TS2 sent after the first of them. **Polling.Idle**: decode the received TS2
  (Loopback -> Loopback slave; Reset -> Hot Reset on an upstream port), enable scrambling, send idle symbols (Gen 2: one SDS first), -> U0 after 8 consecutive
  idle symbols received and 16 sent after the first received one; 2 ms timeout.
* **U0**: LFPS receiver on, `tU0RecoveryTimeout` 1 ms (downstream: no link command -> Recovery; upstream: no link command or packet), `tU0LTimeout` 10 us ->
  a downstream port sends LDN, an upstream port LUP when nothing else went out; Port Capability LMPs within `tPortConfiguration` (20 ms, Table 8-36)
  else downstream -> eSS.Inactive / upstream -> eSS.Disabled; TS1 received on any lane -> Recovery; fourth consecutive PENDING_HP_TIMER expiry ->
  eSS.Inactive.
* **U1**: Tx common mode within spec, termination on, LFPS exit detector on, U2 inactivity timer (-> U2 when it expires and no exit LFPS arrived), the upstream port sends
  Ping.LFPS (160..240 ms) and a downstream port restarts `tU1PingTimeout` (300 ms) on every Ping.LFPS (expiry -> Rx.Detect); exit by LFPS handshake -> Recovery.
  **U2**: like U1 without common-mode and Ping rules; a downstream port runs receiver detection every 100 ms (a high-impedance far end -> Rx.Detect). **U3**: Ping
  detection off, wakeup detect on, same 100 ms receiver detection; 10 ms response timeout, retry after 100 ms.
* **Recovery** (7.5.10): Recovery.Active sends TS1 (12 ms) until 8 consecutive identical TS1/TS2 are received; .Configuration sends TS2 (6 ms) until 8 TS2 received
  and 16 sent after the first; .Idle (2 ms) decodes the link function (Loopback, Hot Reset when the Reset bit was set by the downstream port) and exchanges
  idle symbols as in Polling.Idle -> U0 with the advertisement rules of 3.2; equalizers are kept. Timeout: downstream -> eSS.Inactive (-> Rx.Detect when
  the Recovery was an attempt for Hot Reset), upstream -> eSS.Inactive.
* **Hot Reset** (7.5.12, 7.4.2): the downstream port sends >= 16 TS2 with Reset=1 on entry, keeps sending until the upstream port has gone to Reset=0, leaves
  .Active when >= 16 Reset TS2 were sent, 2 consecutive Reset=0 TS2 received and 4 consecutive Reset=0 TS2 sent after the first received; .Exit exchanges idle
  symbols (2 ms) -> U0 (Link Error Count, PM timers and U1/U2 timeouts reset, port configuration kept). A Hot Reset TS2 overrides Loopback.
* **Loopback** (7.5.11): the master sets the Loopback bit; the slave retransmits received 10b groups (Gen 1) with SKP adjustment; exit by Loopback LFPS exit
  (80 us..2 ms) -> Rx.Detect, 2 ms. BERT ordered sets BRST (COM K28.7), BDAT, BERC, BCNT (6.8.4.1) in Gen 1x1.
* **Warm Reset** (7.4.2): tReset LFPS from a downstream port in any state but eSS.Disabled; upstream detects within 18..50 ms -> Rx.Detect; port configuration reset.

## 4. Protocol layer (USB3 ch. 8)

* Header formats (DWORD:bit as in the tables). DWORD0: Type [4:0] (00000 LMP, 00100 TP, 01000 DPH, 01100 ITP, others reserved), route string / reserved [24:5]
  (20 bits), device address [31:25]. TP DWORD1: SubType [3:0] (1 ACK, 2 NRDY, 3 ERDY, 4 STATUS, 5 STALL, 6 DEV_NOTIFICATION, 7 PING, 8 PING_RESPONSE), rty [6],
  D [7] (1 = device to host), Ept Num [11:8], TT [14:12] (SSP: 100 control, 101 isochronous, 110 bulk, 111 interrupt, 000 unknown), HE [15], NumP [20:16], Seq Num
  [25:21], TPF [31]; DWORD2: Stream ID [15:0], PP [27] (host only), SSI/WPA/DBI/NBI deprecated reserved. NRDY: NumP and rty reserved; ERDY: only NumP;
  STATUS / STALL / PING: reserved after Ept Num; PING_RESPONSE echoes D and Ept Num (Tables 8-13..8-24). DPH DWORD1: Seq Num [4:0], EOB/LPF [6], D [7], Ept Num
  [11:8], TT [14:12], Setup [15], Data Length [31:16]; DWORD2 as above (Table 8-25). ITP: Isochronous Timestamp [31:5] (bus interval counter [13:0], delta
  [26:14]), DWORD1 correction [20:7] (Table 8-26), multicast, within `tTimestampWindow` 8 us of each 125 us bus interval boundary when the link is in U0, first one
  within 250 us of entering U0; DL set -> timestamp unreliable. Receivers ignore reserved fields; transmitters send them as zero; a packet with a defined field at a
  reserved value is ignored but still acknowledged and its credit returned (8.3.1.1).
* LMP (8.4): SubType [8:5] (1 Set Link Function, 2 U2 Inactivity Timeout, 3 Vendor Device Test, 4 Port Capability, 5 Port Configuration, 6 Port Configuration Response,
  7 PTM); Port Capability: link speed bits [15:9] (bit 0 = Gen 1), num HP buffers DW1[7:0] = 4, direction DW1[17:16] (bit0 can be downstream, bit1 can be upstream),
  OTG DW1[18], tiebreaker DW1[23:20] (Table 8-8: the higher tiebreaker value is the downstream port, equal -> exchange again with new random values); Port
  Configuration and its Response (response bit 0 = accepted). `tPortConfiguration` 20 ms.
* Responses: device to a TP requesting data (Table 8-27): invalid TP (wrong address, endpoint, sequence number) ignored; halted -> STALL; not ready -> NRDY; ready ->
  DPs starting at the requested sequence number; deferred bit set -> ERDY. Host to a DP (Table 8-28): bad DPH ignored; DPP error -> ACK with rty and the sequence
  number of the failed DP (HE if the host could not take it); good -> ACK with the next expected sequence number and NumP. Device to an OUT DP (Table 8-29): bad
  DPH ignored; halted -> STALL; no buffer -> NRDY; DPP error with buffer -> ACK rty with the expected number; good -> ACK next number + NumP. SETUP DP (Table 8-30):
  Setup = 1, Data Length 8, sequence number 0, endpoint control -> ACK with sequence number 1 (NumP = 0 flow-controls the next stage; ERDY later); DPP error -> ACK seq 0
  rty NumP 1.
* **Bulk** (8.12.1): sequence numbers per endpoint and direction, 5 bits, start at 0 after Set Configuration / Set Interface / ClearFeature(ENDPOINT_HALT) and wrap 31 -> 0;
  IN: the host sends ACK TP (next sequence number, NumP = packets it will take, <= bMaxBurst), the device answers DPs, the last of a short burst has EOB = 1; every
  valid DP is acknowledged by an ACK TP; retry = ACK with rty and the sequence number to resend; OUT: DPs bursted up to NumP, a device ACK per DP with the next number and its NumP.
  Short packet (< wMaxPacketSize) ends a transfer. Flow control (8.10.1): IN endpoint = NRDY or EOB; OUT endpoint = NRDY or ACK with NumP 0; ERDY returns it to the active
  state (only after the last DP is ACKed for IN); the host ignores ERDY from an endpoint not in flow control. Streams (8.12.1.4): Stream ID in DPH / ACK / NRDY / ERDY,
  NoStream FFFFh, Prime FFFEh, valid 1..FFFDh, SPSM states Disabled / Prime Pipe / Idle / Start Stream / Move Data.
* **Control** (8.12.2): SETUP DP (8 bytes, seq 0), data stage (DP with direction 0 in the Direction field always, seq starts at 0, all INs or all OUTs, burst 1), then STATUS TP
  (host) answered by ACK (NumP 0) / STALL / NRDY. A protocol STALL lasts until the next SETUP. Variable-length data stage ends at a short packet or a zero-length DP.
* Interrupt: as bulk with host-scheduled service interval. Isochronous (8.12.6): no handshakes, burst of DPs per service interval, LPF marks the last, PING /
  PING_RESPONSE (400 ns) wake the path first (`tPingTimeout` 2 service intervals): modelled for one IN endpoint, section 7.5.
* Timing (Table 8-36): `tPortConfiguration` 20 ms, `tPingResponse` / `tNRDYorSTALLResponse` / `tDPResponse` / `tACKResponse` 400 ns (last framing symbol received to first framing
  symbol sent), `tHostACKResponse` 3 us, `tERDYTimeout` 500 ms, `tNotification` 2500 ms, `tMaxBurstInterval` 100 ns (Gen 1), `tGen2MaxBurstInterval` 50 ns, `tTimestampWindow` 0..8 us,
  `tIsochronousTimestampStart` 250 us, `tHostTransactionTimeout` max 25 ms (the lower bound printed in the table is unreadable in the text: **defined here** 2 ms is not enforced),
  `tHostTPFTimeout` 25 ms, `tDeviceTPFNotification` 400 ns.

## 5. PIPE 7.1, USB mode (`PIPE <section>`)
* Rates (Table 6-5, Rate): 0 = 5.0 GT/s, 1 = 10.0 GT/s. PCLK / width for 5 GT/s (Table 3-3): 125 MHz x 32 (40) bits, 250 MHz x 16 (20), 500 MHz x 8 (10);
  10 GT/s: 312.5 MHz x 32, 625 MHz x 16, 1250 MHz x 8; 8b/10b rates use TxData / TxDataK, 128b/132b uses TxStartBlock / TxSyncHeader.
* PowerDown (Table 6-5): P0 0000b normal (the only state that transmits or receives USB signalling and LFPS, Tx and Rx), P1 0001b (PCLK on, Tx LFPS / Rx LFPS,
  U1), P2 0010b (PCLK on, Tx common mode off, Rx LFPS, remote receiver detect; U2, Rx.Detect, SS.Inactive), P3 0011b (PCLK off, asynchronous; SS.Disabled and U3;
  receive LFPS, receiver detect). Legal moves (8.3.2): P0->P1, P0->P2, P0->P3, P1->P0, P2->P0, P2->P3, P3->P0, P3->P2, P1->P2. P0/P1/P2 changes complete with one
  cycle of PhyStatus; the MAC starts nothing new until it. P1 only while transmitting and receiving idle; P2 only when both directions idle. U1 exit latency: PHY
  reflects LFPS on RxElecIdle within 120 ns, P1 -> P0 within 300 ns, LFPS transmit latency 100 ns (Figure 8-11).
* Control decode (Table 8-6): P0: `TxDetectRx/Loopback`=0 `TxElecIdle`=0 transmit data; 0/1 electrical idle; 1/0 loopback; **1/1 LFPS**. P1: TxElecIdle=0 -> LFPS (TxDetectRx
  ignored), 1 -> electrical idle. P2/P3: TxElecIdle must be 1; TxDetectRx 1 -> **receiver detection**, 0 idle. The MAC holds TxDetectRx until PhyStatus; the PHY pulses
  PhyStatus for one clock with RxStatus = 011b (receiver present) or 000b (absent) and keeps both while the MAC holds TxDetectRx in P3; the MAC drops TxDetectRx before the
  next detect, power change or rate change (8.7). LFPS: the PHY finishes a whole LFPS period before data (8.9).
* LFPS receive (8.12): RxElecIdle is low for as long as LFPS is present (two cycles or less of Ping LFPS -> low for at most 200 ns); the PHY takes <= 120 ns in P0..P2,
  up to 10 us in P3; `RxEIDetectDisable` disables the detector. RxStatus (Table 6-8): 000b ok, 001b SKP OS added, 010b SKP OS removed, 011b receiver detected, 100b
  decode error, 101b / 110b elastic buffer over / underflow, 111b disparity error (Gen 2: SKP corrected). RxValid = symbol lock. RXTermination 1 = terminations present.
  The elastic buffer adds / removes whole SKP ordered sets (5 GT/s) or multiples of four SKP symbols (10 GT/s) (8.14). `TxOnesZeros` (PHY Tx Control register 401h bit 0)
  drives CP7/CP8. `RxPolarity` inverts the receive polarity (P0).

## 6. Layering used by the models (**defined here**, see 8)
`Mac` (scrambler, framing, link layer, LTSSM, one Gen 1 symbol per tick) <-> PIPE (8-bit, 500 MHz class: one symbol per PCLK) <-> PHY (8b/10b, LFPS envelope,
receiver detect, power states) <-> **line** (one 10-bit code group, electrical idle or LFPS burst per 2 ns symbol time) <-> PHY <-> PIPE <-> `Mac`. Header packet buffers hold
their serialized 12 bytes so a resend is byte-identical except DL / CRC-5.

## 7. Rule catalogue
`rules.md` (generated). `U3-C*` coding / scrambling / SKP, `U3-F*` framing, `U3-K*` packet integrity, `U3-L*` link flow control, `U3-N*` SuperSpeedPlus negotiation, `U3-P*` power / LFPS timing / training,
`U3-X*` protocol layer, `U3-G*` Gen 2 block stream, `U3-PIPE-*` PIPE USB mode. Every rule has a negative test that must report exactly that ID.

### 7.1 Gen 2x1 additions (`U3-G6`..`U3-G9`, generalised wording of `C3 C4 K5 L1 L3 L4 L5 L8 X1`)
`G6` DphReplica (DPHSTART + two copies of the length), `G7` NullCrc (partially nullified DPP, ECN), `G8` BlockAlign (control / data block mixing), `G9` SkpRxEq (ECN: SKP in Polling.RxEQ no more often
than once per 128 TSEQ). The Gen 2 link checker (`CheckCfg::gen2()`) shares the Gen 1 upper half: the same IDs apply with 4-bit sequence numbers, per-class (Type 1 / Type 2) credits and
tick = 825 ps; negatives of the Gen 2 forms are in `tests/negatives2.rs`, the Gen 2 stream writer in `tests/gen2neg/mod.rs`.

### 7.2 Power management additions (`U3-P8`, `U3-P9`, `U3-X8`)
`P8` only a downstream port requests U3 and an upstream port never answers LGO_U3 with LXU (7.2.4.2.4), `P9` U1 exit no earlier than U1_MIN_RESIDENCY_TIMER (3 us) after the LPMA (7.2.4.2.7),
`X8` device notification types 1..5, FUNCTION_WAKE only after SET_FEATURE(FUNCTION_SUSPEND) with function remote wake enabled (interface recipient, bmRequestType 01h, wValue = selector 0, wIndex MSB bit 1 =
Function Remote Wake Enable, i.e. wIndex bit 9, LSB = the first interface; 9.4.9, Table 9-9; DEVICE_REMOTE_WAKEUP is ignored by Enhanced SuperSpeed devices, 9.2.5.4; the RTL device accepts it only when
configured, which the host program ensures). The RTL device initiates U1 / U2 entry only after SET_FEATURE(U1_ENABLE / U2_ENABLE) (device recipient, selectors 48 / 49, 9.4.9); rule `P12` checks it: a device-sent
LGO_U1 / LGO_U2 needs the matching enable (U1 and U2 separately) set since the last reset (ClearFeature, Hot Reset and Warm Reset clear it; the Rust device and the RTL honour it, the RTL fault `+FAULT=14` requests U2 with only U1 enabled). Device-initiated U1 / U2 entry (the device sends LGO_Ux; concurrent requests resolved as in 7.2.4.2.5), device-initiated exit (an ERDY after a flow-controlled IN wakes the link) and
U3 suspend with remote wakeup (device LFPS wakeup >= 80 us, FUNCTION_WAKE notification after U0) run in the Rust models (`Device::auto_ux`, `echo_delay`, `remote_wake`; host jobs `WaitLink`,
`WaitU0`, `WaitNotification`, `BulkInUx`; `tests/pm.rs`, Gen 1x1 and Gen 2x1) and in the RTL / Carcilator `dpm` configuration (`crates/usb3-pipe-carc/README.md`).

### 7.4 Protocol additions (`U3-X10`)
`X10` after an NRDY of an IN endpoint the host's next ACK TP does not carry the Retry bit (ECN NRDY ERDY Behavior). Host retransmission of an OUT data packet after the device's ACK with Retry (payload error) and
after an NRDY rewinds to the start of the packet (`tests/proto2.rs`, Gen 1x1 and Gen 2x1).

### 7.3 Inband reset additions (`U3-T4`, `U3-X9`, `U3-P10`, `U3-P11`)
`T4` each port sends at least 16 TS2 with the Reset bit before de-asserting it (7.5.12.3.1), `X9` after a Hot Reset a device sends packets only to address 0 or to the address of a later SET_ADDRESS,
`P10` a Warm Reset is an LFPS burst of 80..120 ms from the downstream port (bursts above 10 ms are read as Warm Reset), `P11` the upstream port declares the detection 18..50 ms after the start by
asserting LFPS itself and keeps asserting it until the downstream LFPS ends (6.9.3: "shall continue to assert the Warm Reset until it no longer receives any LFPS"; the 2 us slack is defined here).
Models: `Job::HotReset`, `Job::BulkInHotReset`, `Job::WarmReset` (host), the device returns to the default state on either reset and redoes the Port Capability exchange after a Warm Reset
(`tests/reset.rs`, Gen 1x1 and Gen 2x1; Warm Reset with scaled `Timing::t_reset` / `warm_detect` and checker `warm_class` / `treset` / `treset_delay`, all defined here). The Hot Reset downstream port
sends at least 16 Reset TS2 even if the partner de-asserts early (7.5.12.3.2 condition 1). Warm Reset out of a low power state (Figure 6-34, 6.9.2 note): the upstream port first answers the LFPS as an exit handshake (burst of the exit minimum, then Recovery) and declares the Warm Reset
only at tResetDelay by asserting LFPS again until the downstream LFPS ends. The checker tells the two bursts apart by their start time (an upstream burst that starts less than the Warm Reset class after the downstream burst is the handshake answer
and is exempt from the Ux exit-initiation rules, `P9` included; one that starts later is the echo, `P11`), and clears the low power state at the end of a Warm Reset. `tests/negatives3.rs` has the clean Ux forms and
the `P11` negatives, `tests/reset.rs` the model runs out of U1 / U2 / U3, the Carcilator `rstu` configuration (`WARM=400000`, `WARM_DET=150000`, scaled so that handshake answer < tResetDelay < tReset as in the specification) the RTL run out of U3 with
fault runs for `P11` and `P10`. Not covered: a Warm Reset detection that the checker cannot time because the answer burst is still asserted when tResetDelay elapses (the shortest legal answer is 80 us, the scaled tResetDelay must exceed it).

### 7.5 Isochronous IN and bulk IN streams (`U3-I1`..`U3-I4`, `U3-S1`..`U3-S3`)
The device function has two more endpoints (configuration descriptor of 70 bytes, in the Rust device and the RTL): **endpoint 2 IN**, bulk with streams (SuperSpeed endpoint companion bmAttributes MaxStreams = 2), and **endpoint 3 IN**, isochronous
(wMaxPacketSize 1024, bMaxBurst 1 (Table 9-24), bInterval 1, 1064 bytes per interval: a 1024 byte packet and a last packet of 40 bytes). The checker is told which endpoints those are (`CheckCfg::stream_eps`, `iso_eps`, `iso_mps`: **defined here**, it does not parse descriptors).
* **Isochronous IN** (8.12.6.1, 8.12.6.5, Table 8-33): per bus interval, after the host's ITP, the host sends a PING (8.5.7), receives the PING_RESPONSE (the device copies D and Ept Num, 400 ns, `U3-X6` times it), sends an ACK TP (Seq 0, NumP 2, TT
  isochronous at Gen 2) and the device answers one or two data packets: Seq 0..N-1, LPF 1 on the last, all but the last exactly MaxPacketSize bytes (here 64 + 40); the host sends no handshake. Rules: `I1` PING_RESPONSE copies the endpoint of its PING and follows a PING,
  `I2` a PING and its PING_RESPONSE precede every isochronous ACK TP (8.12.6.1.1: "a host is always required to send a PING and wait for a PING_RESPONSE before servicing an isochronous endpoint before the start of each service interval"), `I3` sequence
  numbers of an interval (first 0, then +1; the ACK TP carries 0), `I4` LPF / length (an interval left open is found by the next ACK TP). The checker's `U3-X3` and `U3-X6` host-ACK expectations do not apply to isochronous endpoints (they have no handshake).
  Service interval = one bus interval (bInterval 1, "defined here"); LDM / PTM / ITP delta correction are not modelled, the ITP only paces the host's intervals (`U3-X7` times the ITPs themselves).
* **Streams** (8.12.1.4): Active Stream IDs are named out of band (**defined here**: vendor request 51h, wValue = n, streams 1..n; stream k carries 16 + 8k bytes). Device IN SPSM (Figure 8-39): Disabled -> `ACK(Prime, NumP>0, PP=0)` -> Prime Pipe -> `NRDY(Prime)`
  -> Idle -> `ERDY(Stream n, NumP>0)` -> Start Stream -> `ACK(Stream n, NumP>0, PP=1)` -> Move Data (`DP(CStream, EOB=1)`) -> terminating `ACK(CStream, NumP=0)` -> Idle; a rejected proposal is `ACK(NoStream, NumP=0, PP=0)` (stream Not Ready), and a host
  initiated Move Data (HIMD) is an `ACK(Stream x)` in Idle. The host and device models run all three paths (`Job::StreamsIn`, `Host::streams_program`; the rejected stream is started by the host once every other stream is done, which avoids the
  crossing-messages race of 8.12.1.4.2.5 that a line checker cannot order). Rules: `S1` Stream ID values by packet type (valid 1..FFFDh, Prime FFFEh, NoStream FFFFh, 0 on endpoints without streams), `S2` the SPSM (packet legal in the state the line
  put the pipe in: NRDY(Prime) answers ACK(Prime), ERDY only in Idle with NumP > 0, DP only in Move Data with CStream, ACK(NoStream) only rejects a proposal), `S3` NumP / PP of ACK(Prime) (NumP>0, PP=0), ACK(NoStream) (0, 0), ACK(Stream) (NumP>0, PP=1).
  Only the device IN protocol (8.12.1.4.2) is modelled; bursts longer than one packet, Deferred (DF) Prime, retries inside Move Data (INMvData Burst End) and the OUT stream protocol are not.

### 7.5a Isochronous OUT (`U3-I5`..`U3-I7`)
Read from 8.12.6.1 (Figure 8-61: the host sends the data packets of a service interval directly after the ITP, no PING, no handshake, sequence numbers from 0, LPF on the last), 8.12.6.7 and Table 8-35 (a device never answers; an errored packet is discarded, a packet with the expected
sequence number is accepted, another number is discarded with the rest of the interval). **Endpoint 4 OUT** (isochronous, 1024 byte packets, bMaxBurst 1, 1064 bytes per interval; configuration descriptor of 83 bytes, in the Rust device and the RTL; `CheckCfg::iso_out_eps`, defined here as `iso_eps` is): the host sends two packets per
interval (64 + 40 bytes, `iso_out_data`), the device counts the accepted packets and sums their bytes, and the host reads the device's report back with the vendor request C0h 52h (**defined here**, 8 bytes: packets, byte sum, little endian) and fails the program if it differs (`Job::ExpectIn`). Rules: `I5` sequence numbers of an OUT
interval (first 0, then +1), `I6` LPF / length of an OUT interval (an interval left open is found by the next interval's packet 0), `I7` no ACK / NRDY / STALL TP for an isochronous OUT endpoint. The checker's OUT-sequence rule `U3-X3` and the host-request response timing `U3-X6` do not apply to isochronous OUT packets.
Models: `Job::IsoOut`, `Host::iso_out_program`, `Device::iso_out` (`tests/proto3.rs`, Gen 1 and Gen 2: clean, host defects `fault_iso_out` 1 / 2 end with `I5` / `I6` alone, the device discards the packet of the wrong number); RTL: `iso_out_dp`, `+FAULT=50` (an ACK TP for the OUT packet, `U3-I7`); Carcilator: the `iso` / `g2iso` programs end with six OUT
intervals and the report check (PASS counter `iso_out`), fault runs `+USB3_ISOOUTFAULT=1 / 2` (`U3-I5` / `U3-I6`, host-injected) and `+FAULT=50` (`U3-I7`) at both rates. Not covered: more than two packets per interval, ITP-derived timing of the OUT packets, the TT field of the OUT packet at Gen 2 beyond what the host sets, a device that is not ready (Table 8-35 "device cannot accept").

### 7.6 SuperSpeedPlus capability negotiation (`U3-N1`..`U3-N7`)
Read from 6.9.4, 6.9.5, 7.5.4.3..7.5.4.7 (Tables 6-32, 6-33, 7-13, 7-14, 7-15). A port with `Timing::ssp` runs, at the Gen 1 tick (2000 ps), Polling.LFPS with **SCD1** (0010b LSb first: logic values 0, 1, 0, 0; each value is a 1 us burst
whose distance to the next burst start is 7.5 us for 0 (band 6..9) and 12.5 us for 1 (band 11..14); the 9..11 us guard band is where ordinary Polling.LFPS at 10 us lies, so a SuperSpeed port is never misread), leaves for **Polling.LFPSPlus** after two SCD1 are sent
following one SCD received (an **end-of-SCD** burst of 30 us and 30 us of idle ends the train, Figure 6-36 (c)), sends **SCD2** (1101b: 1, 0, 1, 1), leaves for **Polling.PortMatch** after two SCD2 sent following one received, announces its PHY capability with
**LBPM** (tPWM 2.2 us: delimiter = 2.2 us LFPS + 2.2 us idle, logic 0 = 0.73 us LFPS, logic 1 = 1.47 us, byte LSb first, delimiter shared by consecutive messages; PHY Capability 00h Gen 1x1 / 04h Gen 2x1, PHY Ready 01h), adjusts down to the partner's capability,
and leaves for **Polling.PortConfig** (Ready LBPMs, four sent after two received) and then Polling.RxEQ at the matched rate. Against a SuperSpeed partner (no SCD seen, bursts seen, four SCD1 sent) it sends sixteen ordinary bursts (or sees 60 us of silence: the
partner is in RxEQ) and trains at Gen 1; if no SCD2 comes in 64 bursts of LFPSPlus it sends twenty ordinary bursts. The models take x2 out: bit 6 of a capability LBPM (dual lane) is decoded and never announced. Rules: `N1` an SCD train is whole SCD1 / SCD2 units,
`N2` the end-of-SCD burst is > 28 us and followed by >= 28 us of idle, `N3` SCD2 only after the partner's SCD, `N4` LBPM structure (burst lengths, tPWM pitch, eight values between delimiters), `N5` LBPM fields (type, speed, reserved bits), `N6` the first PHY Ready
only after announcing the Table 7-14 match of the two initial announcements, `N7` the symbol spacing after the handshake is the negotiated rate's (2000 / 825 ps; a link with no LBPM runs Gen 1).

### 7.6a Dual-lane layer (`U3-W1`..`U3-W4`, `crates/usb3/src/lanes.rs`; used by the Gen 1x2 MAC, checker and RTL, 7.13; the Gen 2 counterpart is `lanes2.rs`, 7.14)
Read from 6.13.1..6.13.9, 6.4.3.2, Table 6-34, Tables 7-13..7-15. `LaneTx` queues units built by `SymTx` and sends packets / idle striped one symbol per lane in turn (lane 0 first, a unit that ends on lane 0 is followed by the next unit's first symbol on lane 1)
and ordered sets (TS1, TS2, TSEQ, SKP) duplicated on both lanes, an idle symbol padding an odd striped run before one (6.4.3.2; the lane 1 / odd-unit order is **defined here** from the 6.13.4 sentence: Figure 6-40 is a figure); every lane has its own LFSR
(`LaneScr`, seed FFFFh / 8000h, reloaded by COM, 6.13.5). `LaneRx` descrambles per lane, aligns the lanes on the first COM / SKP (the symbols before it are dropped), merges the lanes into the one logical stream of `SymRx` (ordered sets taken from lane 0 and compared with lane 1) and reports the skew
of each ordered-set start; `detect_inverted` finds a lane whose 10-bit groups arrive complemented from its TSEQ (6.13.7: per lane). `LaneCheck` (the lane view of the checker) has four rules: `W1` the skew of the two lanes' COM / SKP is at most 6400 ps (Table 6-34, TP4, the checker is told to
look at the receiver input), `W2` ordered sets are the same symbols on both lanes and start on both at once (6.13.6, 6.4.3.2), `W3` per-lane seeds (a lane whose logical idle does not descramble to 00h with its own seed, 6.13.5), `W4` LFPS only on lane 0 (6.13.1, 6.13.3). Their negatives
(`tests/lanesneg`, in the `negatives.rs` gate: 4 more rules, 82 in all) and the clean x2 stream at skew 0..3 lane ticks (`tests/lanes.rs`, 6000 ps is the largest whole tick below the limit) were the first runs; the Carcilator fault runs of `W1`..`W4` exist now (7.13, 7.14).

### 7.7 Gen 2x1 under Carcilator (`g2`, `g1f`, `g2rst`)
The RTL device (`rtl/usb3_ref/usb3_dev_pipe.sv`, parameters `NEG`, `CAP2`) implements the SuperSpeedPlus port: Polling.LFPS with SCD1, Polling.LFPSPlus with SCD2 and the end-of-SCD burst, Polling.PortMatch / PortConfig with PHY Capability / PHY Ready LBPMs (all at the 2000 ps pitch, the transmit script is a segment queue as in `neg.rs`, the receivers decode burst intervals and lengths), the rate change at Polling.RxEQ (`Rate`, PhyStatus, `TxElecIdle` held) and the Gen 2 symbol layer (23-bit scrambler, SYNC every 32 TS1/TS2 and 16384 TSEQ, SDS first in each Idle state, SKP ordered sets every 640 symbols with the transmitter LFSR as seed, DC-balance symbols 14 / 15, ordered sets padded to the block grid, idle symbols 5Ah, DPHSTART with the length replica, the payload length from the header or the replica, DPPABORT framing, 4-bit header sequence numbers, Type 1 / Type 2 credits with LCRD1_x / LCRD2_x, Gen 2 form of the Port Capability LMP). `g2`: both ports Gen 2 capable, enumeration, bulk loopback, U1 and U2 entry and exit at 10 GT/s. `g1f`: the RTL is Gen 1x1 only (`CAP2 = 0`), the Gen 2 capable host adjusts down and both train at Gen 1. `g2rst`: Hot Reset and Warm Reset at Gen 2 (the Warm Reset takes the link back to Gen 1 and it negotiates Gen 2 again, scaled `WARM=400000`: the 30 us end-of-SCD burst must not be read as a Warm Reset, README 8.11). Fault runs of `g2` and the rule each ends with: `FAULT=1 / 2 / 3 / 4 / 5` `K1 / L5 / L1 / P4 / T1`, `20` `L3`, `22` `X1`, `23` `G6`, `24` `G7` (DPPABORT after the full length with a good CRC-32), `26` `G9`, `27` `PIPE-9`, `28` `PIPE-10`, `30..35` `N1..N6` (`32` with `+USB3_HOSTDELAY=60000`: SCD2 needs a silent partner, an SCD2 unit takes longer than an SCD1 unit), `+PCLK_FIXED` `N7`, `+USB3_PHYFAULT=1` `PIPE-11`.

### 7.8 Full-length TSEQ at Gen 2 (`g2full`)
`g2full` (`-G TSEQ_SETS=524288 -G QUIET=100 -G NEG=1`) runs Polling.RxEQ with the specification count of 524,288 TSEQ ordered sets (SYNC every 16384) on the host model, the RTL and the checker (`U3-T3` / `tseq_sets` counts exactly that many), then enumeration, bulk loopback and U1 / U2 at 10 GT/s: 8,895,855 PCLK cycles, **141 s** wall time on one core (taskset -c 2, Carcilator native build, run alone), PASS with no violation.
Only Rx.Detect.Quiet is still scaled (100 cycles instead of 12 ms).

### 7.9 Credit overrun at Gen 2, power management / isochronous / streams at Gen 2, SuperSpeed fallback (`nb`, `g2nb`, `g2dpm`, `g2iso`, `ssfb`)
* **`U3-L4` fault runs** (`nb` Gen 1, `g2nb` Gen 2): the RTL parameter `NOTIFY_BURST=n` (default 0, nothing changes) keeps up to `n` header packets outstanding: after SET_CONFIGURATION the device sends `n` Device Notification
  (BUS_INTERVAL_ADJUSTMENT) header packets back to back without waiting for LGOOD (the sequence numbers are tracked separately, `nb_inflight`), each one using a credit; it stops when its credits are used up. The host model's knob
  `Mac::dn_hold` (plusarg `+USB3_DNHOLD=ticks`, **defined here**) stops releasing Rx buffers for that many ticks from the first device notification on, so no credit comes back while the burst is sent. PASS: all six notifications go through
  (the device waits for the credit that is returned when the hold ends); `+FAULT=36`: the device ignores its credit counter and sends the fifth packet of the burst while the checker's count of LCRD minus header packets is zero: exactly `U3-L4` (the host also leaves U0 for Recovery,
  "no Rx header buffer", 7.3.8, after the rule fired).
* **Gen 2 power management, isochronous and streams in the RTL**: `g2dpm` (`-G NEG=1` with the `dpm` parameters: device-initiated U1 / U2 entry and exit, U3 suspend with remote wakeup, FUNCTION_WAKE) and `g2iso` (isochronous IN, PING, bulk streams) run the same host programs and fault runs as `dpm` / `iso` at 10 GT/s.
  One checker limit changed: after an LPMA a symbol may still be on the line for 150 ns at Gen 2 (`U3-P7`, 100 ns at Gen 1; the last unit's block padding and the PHY pipeline at 10 GT/s add up to about 100 ns, defined here).
* **SuperSpeed fallback in the RTL's NEG mode** (`ssfb`: `-G NEG=1 -G HNEG=0`: the host is a plain SuperSpeed port, the RTL a SuperSpeedPlus port): the device sends SCD1 trains, sees ordinary Polling.LFPS bursts (no SCD), sends sixteen ordinary bursts (or sees 60 us without LFPS) and trains at Gen 1 as 7.5.4.3.2 says. The
  PASS line carries `scd_dev` (SCD units the checker counted from the device: positive means the RTL really ran SCD1) with `gen2=0`.

### 7.10 Compliance Mode (Gen 1 CP0..CP8) and the polling timeouts (`U3-T5`, `U3-T6`, `U3-Q1`..`U3-Q3`; `comp`, `g2comp`, `acto`, `g2acto`)
Read from 7.5.4.3.2 (the 360 ms timer: an upstream port whose very first Polling.LFPS handshake after power-on times out enters Compliance Mode, every other timeout returns to Rx.Detect), 7.5.5, 6.4.4, Table 6-14 and Table 7-12 (the timers run 0 to +50 %).
* **Rules**: `T6` (below) and `T5` Polling.LFPS bursts of one port (at most 64 us apart: one attempt, **defined here**; the end-of-SCD idle is 30 us) do not go on past 1.5 x tPollingLFPSTimeout, `Q1` the symbols of a pattern are those of Table 6-14 (CP0 scrambled D0.0 from the LFSR start without SKP, D10.2, D24.3, K28.5, K28.7 for CP5 and CP6, runs of 50..250 ones and 50..250 zeros for CP7 and CP8; anything else, a SKP for one, is `Q1`), `Q2` the pattern (also CP4's LFPS, which is the only LFPS) advances (CP0 .. CP8, CP0) upon each Ping.LFPS (40..200 ns burst of the downstream port, 6.9.1) and only then, `Q3` Compliance Mode starts only after the 360 ms timer (2 us tolerance) of the first Polling.LFPS attempt and with CP0.
  The pattern the checker expects is `pings mod 9`; the previous pattern's symbols are accepted for 1 us after a Ping.LFPS; CP5 and CP6 (they differ in de-emphasis, a PHY setting) and CP7 / CP8 (the same runs) cannot be told apart on the line. CP0 starts the LFSR at FFFFh with its first symbol (**defined here**: the specification says only "scrambled D0.0 ... exactly the same as logical idle but without SKP").
  CP4 sends Polling.LFPS bursts (1 us every 10 us, defined here). The checker takes `CheckCfg::compliance` (the partner is a tester, not a host) and `CheckCfg::poll_timeout`.
* **PIPE `TxOnesZeros`** (PHY Tx Control1 register 401h bit 0, a level, 8b/10b only): `MacSigs::tx_ones_zeros` and the foreign module's `tx_ones_zeros` input; with it set the PHY model sends alternating runs of ten ones and ten zeros 10-bit groups (100 bits each, defined here; the line item is `Code(3FFh)` / `Code(000h)`)
  and ignores TxData (`usb3-pipe/tests/phy.rs`). The same test file checks that an LFPS burst is reflected on RxElecIdle while the transmitter sends in P0.
* **RTL** (`rtl/usb3_ref/usb3_dev_pipe.sv`, parameters `POLL_TO` = 180,000,000 PCLK cycles = 360 ms, `ACT_TO` = 6,000,000 = 12 ms; the timers are scaled in the runs): Polling.LFPS (plain and SuperSpeedPlus negotiation) times out at `POLL_TO`: the first attempt after power-on enters Compliance Mode (state `S_COMP`:
  CP0 .. CP8, advancing on a Ping.LFPS of 10..150 cycles, `tx_ones_zeros` for CP7 / CP8), later attempts go back to Rx.Detect (P2, at 10 GT/s the rate returns to 5 GT/s first). Polling.Active / Polling.Configuration time out at `ACT_TO` (Rx.Detect again; Polling.Idle after a sixth of it). Rule **`U3-T6`** (Table 7-12, tPollingActiveTimeout, 0..+50 %): a port's TS1 train (Polling.Active, Recovery.Active) goes on for at most 1.5 x the timer without a TS2.
  Runs (`acto`, `g2acto`: `-G ACT_TO=120000 -G QUIET=40000`, host model, RTL and checker scaled alike): `+FAULT=47` the RTL does not see the partner's TS1 in its first Polling.Active attempt: it times out at `ACT_TO`, both ports retrain from Rx.Detect and the run passes (PASS counter `train_dev >= 2`: the checker saw two TS1 trains of the device) - `g2acto` too: the inferring checker follows the rate return to 5 GT/s after a Polling timeout (`end_burst`: a short LFPS burst at 10 GT/s outside a low power state and a Warm Reset, while the other direction is not sending symbols, is Polling.LFPS of a new attempt, so the checker goes back to Gen 1 as after a Warm Reset and the next negotiation decides the rate; a port that stays at 10 GT/s keeps the checker at 10 GT/s so that `+FAULT=48` still ends with `U3-T6` alone); `+FAULT=48` no Polling.Active timer and the port stays deaf: `U3-T6` (both configs, the second at 10 GT/s).
  The timer should not be shorter than the retraining skew of the two ports (the RTL and the host restart their Rx.Detect.Quiet at different instants, 80 us apart here): `ACT_TO=30000` timed out the second attempt too.
* **Compliance tester** (`+USB3_COMPLIANCE`, `+USB3_DWELL=cycles`, default 8000): the foreign module does not run the host MAC; it terminates the receiver (a passive load), stays silent in Polling.LFPS, and once the checker sees CP0 sends a Ping.LFPS of 60 cycles every `dwell` cycles, nine times (CP0 .. CP8 and back to CP0), then ends. PASS needs `comp_pats >= 9`.
  Scaled runs (`-G POLL_TO=100000 -G QUIET=40000`: Rx.Detect.Quiet must exceed the checker's 64 us attempt gap): `comp` (plain Polling.LFPS) and `g2comp` (`NEG=1`: the SuperSpeedPlus RTL times out in Polling.LFPS with its SCD1 trains and enters Compliance Mode at Gen 1).
  Fault runs: `+FAULT=40` the RTL has no Polling.LFPS timer `U3-T5` (both configs), `42` Compliance Mode after a quarter of the timer `U3-Q3`, `43` a SKP symbol in CP1 `U3-Q1`, `44` CP2 is skipped on a Ping `U3-Q2`, `45` the pattern advances by itself `U3-Q2`.

### 7.11 Configuration descriptor consistency (`U3-D1`..`U3-D5`)
**Bug fixed**: the Rust device's configuration descriptor header said wTotalLength 44 (the first two endpoints) while the set had grown to 83 bytes, and bNumEndpoints said 2 for five endpoint descriptors (the RTL ROM had 83 but also bNumEndpoints 2). `proto::config_descriptor()` now computes both
from the descriptors it builds, and the RTL derives wTotalLength (`CFG_TOTAL`) and bNumEndpoints from one endpoint count (`CFG_NEP`) and an endpoint table. Rules, evaluated by the checker at the end of every GET_DESCRIPTOR(Configuration) data stage (it follows the SETUP, the device's control data packets in sequence and the STATUS TP):
`D1` wTotalLength = the bytes returned = min(wLength, wTotalLength) (9.4.3, 9.6.3, Table 9-23; the task text says "Table 9-21", the table of this edition is 9-23) and the bLength fields add up to exactly that (a read shorter than the set, such as the host's first 9 byte look, is judged only on its length);
`D2` bNumInterfaces = the distinct interfaces described (9.6.3, 9.6.5), `D3` each interface's bNumEndpoints = the endpoint descriptors that follow it (9.6.5, Table 9-25), `D4` every endpoint descriptor is immediately followed by a SuperSpeed Endpoint Companion descriptor (type 30h, bLength 6) and a companion follows nothing else (9.6.7, Table 9-28).
Structural rules `D2`..`D4` are judged only on a complete read (wLength >= wTotalLength and the length rule satisfied). **`D5`** (added with the x2 work, 9.6.6 Table 9-24 and 9.6.7 Table 9-28): per endpoint wMaxPacketSize 512 (control) / 1024 (bulk) / 1024 whenever bMaxBurst > 0 (interrupt, isochronous; 0..1024 isochronous and 1..1024 interrupt when bMaxBurst is 0), bMaxBurst 0..15, Mult 0..2 and 0 with bMaxBurst 0, MaxStreams 0..16, reserved bmAttributes bits zero, wBytesPerInterval at most wMaxPacketSize x (bMaxBurst + 1) x (Mult + 1). **Bug fixed**: the isochronous endpoints declared wMaxPacketSize 64 with bMaxBurst 1, which Table 9-24 forbids; they now declare 1024 / bMaxBurst 1 / 1064 bytes per interval and the traffic is a 1024 byte packet plus a 40 byte last packet (`proto::ISO_MPS`, RTL `iso_make_dp`). Not checked (gap): string descriptors, BOS. Negatives in `tests/negatives.rs`; Carcilator: `quick` `+FAULT=51..54` (`D1`..`D4`), `+FAULT=57` (`D5`, the isochronous IN endpoint with wMaxPacketSize 64) and `g2` `+FAULT=51` (`D1`).

### 7.12 Bulk OUT streams, the Deferred bit, burst end and retry (`U3-S4`..`U3-S6`)
Read from 8.12.1.4.3 (Figures 8-41, 8-42; sub-clauses .1 .. .10). The device function has a sixth endpoint, **endpoint 5 OUT** (bulk, 1024 byte packets, SuperSpeed Endpoint Companion MaxStreams = 2; configuration descriptor of 96 bytes). Active Stream IDs are named out of band (vendor request 53h, wValue = n, **defined here**, as 51h for the IN endpoint); the device reports what it accepted with the vendor request C0h 54h (8 bytes: packets, byte sum). Stream n has `n + 1` packets: `n` of 1024 bytes and a last of `40 + n` bytes (`proto::sout_data`), the last has PP 0, the others PP 1.
* **Device OUT Stream Protocol State Machine** (Figure 8-41): Disabled -> `DP(Prime, PP 0, zero length)` -> Prime Pipe -> `NRDY(Prime)` -> Idle -> `ERDY(Stream n, NumP > 0)` -> Start Stream -> host `DP(Stream n)` (accept, Move Data) or `DP(NoStream)` (reject, Start Stream End, `NRDY(NoStream)`, the stream is Not Ready) -> Idle; a host initiated Move Data (`DP(Stream x)` in Idle) and crossing messages (Start Stream + `DP(Prime)` / `DP(Stream x)`) are handled. An NRDY drops the data packet, so its sequence number is not consumed (the checker rewinds its expectation; `U3-X3` is otherwise unchanged).
* **Move Data** (Figure 8-42): `OUTMvData Device` (a DP with PP 1 is answered by `ACK(CStream, NumP > 0)` -> the host sends the next, or `ACK(CStream, NumP 0)` when the device's buffer is full: **burst end**, back to Idle with the stream still Ready, resumed at its next ERDY; the device here accepts **two packets per grant**), `OUTMvData Host Terminate` (a DP with PP 0 is answered by an ACK with NumP > 0, Idle, the stream is Not Ready) and **retry** (`ACK(CStream, NumP > 0, Rty)` with the sequence number of the packet to resend; the device here reports one payload error although the copy was good, on the second packet of stream 2 - an error injected into the function, **defined here**, because a checked link has no real bit errors; `U3-X3` covers the resend's sequence number).
* **Deferred**: the Deferred bit (LCW bit 10, with the hub depth in bits 8:6) "may only be set by a hub" (Table 8-2, 8.3), and a DPH with it has **no data packet payload** (8.12.1.4.3.1, .4, .5, .9 `DPH(Deferred)`: Disabled / Idle / Start Stream go to (Deferred Prime Pipe,) Idle, Move Data exits to Idle, no handshake; all Active streams become Ready). The models have no hub: `Mac::df_next` sends the next data packet header as a deferred one (DF 1, hub depth 1, HPSTART without the length replica at Gen 2, no DPP) and `CheckCfg::hub` tells the checker a hub is part of the topology (**defined here**; the Carcilator runs set it, `+USB3_NOHUB` clears it). The RTL parses the DF bit and queues the header without waiting for a payload.
* **Rules**: `S4` the state machine (a packet legal in the state the line put the pipe in: NRDY / ERDY / ACK / DP in the wrong state, ACK or NRDY not carrying CStream, an ERDY with NumP 0), `S5` fields (DP(Prime) / DP(NoStream) zero-length with PP 0; an ACK carries the next sequence number, or the same one with Retry and NumP > 0: Retry is never set in a packet that exits Move Data, i.e. NumP 0), `S6` the Deferred bit only in a topology with a hub. The Stream ID rule `S1` also covers OUT stream packets (an invalid Stream ID in a DP or ERDY).
* **Runs**: models in `tests/proto3.rs` (`streams_out_gen1`, `streams_out_gen2`: 1 / 3 streams, burst end, retry, rejected proposal with HIMD, deferred Prime; the S4 / S5 / S6 defects ending in their own rule), checker negatives and a clean exchange in `tests/negatives.rs`, RTL parameters-free (`so_*` in `usb3_dev_pipe.sv`), Carcilator `iso` / `g2iso` (PASS counters `streams_out`, `so_retries`, `so_bursts`; `+FAULT=55` an ERDY in the Disabled state `U3-S4`, `+FAULT=56` the burst-end ACK with Retry `U3-S5`, `+USB3_NOHUB` the deferred header without a hub `U3-S6` (host-injected, like `U3-X10`)).
Figures 8-41 and 8-42 were rendered and compared (printed pages 272, 275): the transition set of `S4` is the figure's (Disabled / Idle / Start Stream on DP(Prime) to Prime Pipe, Start Stream on DPH(Deferred) to Idle, Idle on DP(Stream x) to Move Data, NoStream through Start Stream End); the text's "OUTMvData Device Terminate" is the figure's "OUTMvData Host Terminate" (a first DP with PP 0), and "burst end" here is the figure's `ACK(CStream, NumP=0)` / `NRDY(CStream)` exit from OUTMvData Device, not the IN protocol's "INMvData Burst End".
Not covered: crossing messages in the line checker (the device model handles them, but an ERDY that follows a crossing DP(Prime) is reported as `U3-S4`, as the IN crossing race is avoided in 7.5), a payload after a deferred header (reported by `U3-F3`, not `U3-S6`), the host side state machines (Host OUT Stream Protocol, 8.12.1.4.6) beyond what the device's view needs, bursts with several DPs in flight (the device acks every packet and NumP is 0 or 1), the IN-direction Deferred / burst-end / retry states (8.12.1.4.2: the IN models send one data packet per stream), Deferred TPs (ACK / NRDY / ERDY with DF), and hub depth values and their rules.

### 7.13 Gen 1x2 (two lanes)
Read from 6.13, 7.5.4.5, Tables 6-34, 7-13, 7-14, 7-15, 7.5.6.1. **Defined here**: (a) the MAC ticks at the lane period (2000 ps) and hands the PHY one symbol per lane per tick; units (packets, link commands, idle) are striped (symbol 2n on lane 0, 2n + 1 on lane 1, an odd unit is padded by one scrambled idle symbol), ordered sets (TS1, TS2, TSEQ, SKP) go out on both lanes at once, each lane has its own LFSR (seeds FFFFh and 8000h, reloaded by COM); the SKP count Y / 354 is per lane, i.e. per tick. (b) The checker's tick is half a lane tick (1000 ps, one tick per striped symbol, `CheckCfg::gen1x2`), its SKP limit is 1258 lane ticks (2 x 354 plus half a maximum data packet), tDHPResponse is 2270 ns (7.5.6.1), `U3-C2` is replaced by `U3-W3` (which names the lane) on a two-lane line. (c) PIPE: `Phy2` is two PHY slices; `Rate`, `Reset#`, `TxDataValid` are shared, everything else per lane, and **`TxDetectRx/Loopback` is per lane** (Table 10-1 allows per lane or shared; with a shared pin lane 1 would send LFPS whenever lane 0 does, since P0 + TxElecIdle + TxDetectRx is LFPS). Lane 1 stays in P2 / electrical idle until Polling.PortMatch ends with a dual-lane match, then follows lane 0. LFPS, SCD, LBPM, Ping and Warm Reset are lane 0 only. (d) The PHY Ready LBPM of a matched x2 link: b6 is not yet set by the DFP (the checker does not check it).
Live faults (each caught by its own rule and no other): W1 lane 1 trails lane 0 by 4 ticks (8000 ps; 3 ticks = 6000 ps is legal and a clean run), W2 one SKP ordered set sent a lane tick later on lane 1, W3 one bit of a lane 1 idle symbol flipped after scrambling (LFSR in step: a wrong seed cannot be a live fault, it desynchronises the lane until the next COM; the wrong-seed form is a Rust negative only), W4 an LFPS burst on lane 1. Rust: `tests/x2.rs`; Carcilator `x2f`: `+USB3_LANESKEW=3` PASS, `+USB3_LANESKEW=4` W1 (the host's lane 1 is skewed, the RTL receiver de-skews), `+FAULT=59` W2, `+FAULT=60` W3, `+FAULT=61` W4. RTL hooks `+FAULT=58 / 62` (lane 1 delayed inside the RTL) exist but cascade into other rules (the delayed lane 1 loses its tail at a state change) and are **not** part of `run_all.sh`.

### 7.14 Gen 2x2 (two lanes, 128b/132b block striping)
Read from 6.13.4 (Figure 6-40 was rendered and read from page 111: both lanes carry a block header at the same time, a data block is 16 symbols per lane and the logical stream alternates lanes, symbol 2n on lane 0 and 2n + 1 on lane 1, so one pair of blocks is 32 logical symbols), 6.13.5 (seeds 1DBFBCh lane 0 / 0607BBh lane 1), 6.13.6, 6.4.3.3 (Y counted in blocks per lane), 7.3.13 (BH0 / BH1), 7.2.4.1.2 (LCRD1_A..G, LCRD2_A..G, Table 7-5: b3 series, b2:0 letter), 7.5.6.1 (tDHPResponse 1355 ns), Table 7-8 (PM_LC_TIMER 4 -> 8 us, PM_ENTRY_TIMER 8 -> 16 us), Table 7-12 (Polling.Active / Configuration 12 -> 24 ms) and 7.5.4.9.2 ("data striping shall start after SDS").
**Defined here**: (a) `usb3::lanes2` (`LaneTx2`, `LaneRx2`): packets, link commands and idle symbols are striped continuously (a unit that ends on lane 0 is followed by the next unit's first symbol on lane 1 when queued back to back, an idle symbol 5Ah pads when nothing follows; the RTL always starts a unit on lane 0); control blocks (TS1, TS2, TSEQ, SDS, SKP, SYNC) are duplicated on both lanes and start on a pair boundary (idle pairs pad to a multiple of 32 logical symbols). Every lane has its own 23-bit scrambler (reseeded after each SYNC), DC-balance state and SKP LFSR-state symbols, so the scrambled bytes of a duplicated training set, its symbols 14 / 15 and the three seed symbols of a SKP ordered set differ per lane; the receiver compares the *descrambled* control-block events of the two lanes. (b) The MAC and the checker tick at the 825 ps lane tick (one tick carries one symbol of each lane; the checker's lane tick is not halved because half of 825 ps is 412.5 ps, so the SKP limit is 2352 lane ticks, the Gen 2x1 value, although a packet takes half the ticks). (c) The receiver aligns the lanes on the first control block of each lane (skew 0..7 lane ticks = 5775 ps is legal, 8 ticks = 6600 ps is `U3-W1`; the first blocks of a skewed stream are one lane only: `Item::Sym2One`, `LineItem::Sym22One`), keeps a 256-symbol window instead of growing when a lane never delivers, and does not associate BH0 / BH1 (7.3.13 makes it optional): two valid but different block headers are rule `U3-W5` and take the Rust Mac to Recovery; the block type of lane 0 is then used for both lanes so that no descrambler cascades. (d) PIPE: `TxStartBlock`, `TxSyncHeader`, `RxStartBlock`, `RxSyncHeader`, `RxDataValid` are per lane in x2 operation (a skewed lane or a header defect of one lane needs its own pins); `Rate`, `Reset#`, `TxDataValid` stay shared and lane 1 must be in P0 for a rate change. (e) The seven credits: `Mac::ncred` / RTL `ncred` (4, 7 in Gen 2x2), `Lc::info_x` / `from_word_x`; `local_free`, the letters, the advertisement, `remote_credit` and the checker's `credits` all use it. (f) The x2 timers apply to every x2 operation (Gen 1x2 too): `Mac::x2f`, the checker's `pm_factor`, the RTL `2 * ACT_TO`.
Rules: **`U3-W5`** (block headers BH0 = BH1 at the same time); `U3-W2` / `W3` / `W1` / `W4` have Gen 2 forms (W2 compares descrambled content, W3 is the per-lane seed with the idle symbol 5Ah). Rust: `tests/x22.rs` (enumeration and bulk loopback, clean checker at U1 / U2, live faults W1 skew 7 clean / 8, W2, W3, W4, W5 each ending with its own rule, seven credits, `L3` / `L5` at seven letters), `tests/lanes.rs` + `tests/lanesneg` (`neg_rule2`, Gen 2 forms) and `lanes2` unit tests, `tests/negx2.rs` (Table 7-14 for all sixteen pairs incl. Gen 2x2 negotiated end to end). Carcilator `x22` (`-G NEG=1 -G HCAP2=1 -G HX2=1 -G CAP2=1 -G X2=1 -G LANES=2`): PASS (negotiated Gen 2x2, counters `neg gen2 x2`), `+USB3_LANESKEW=7` PASS, `+USB3_LANESKEW=8` `U3-W1` (host side, the RTL de-skews), RTL faults `+FAULT=59` `U3-W2` (lane 1 carries CDh where lane 0 has the SKP symbol CCh in the third SKP ordered set; SKPEND would shift the PHY's block framing and fire `U3-PIPE-9`), `60` `U3-W3`, `61` `U3-W4`, `63` `U3-W5` (one lane 1 data block header reads "control"). `x22nb` (`-G NOTIFY_BURST=9`, `+USB3_DNHOLD=3000`): the device sends nine Device Notification header packets back to back, the host holds its Rx buffers, so exactly seven are outstanding (PASS, `notifs=9`: a four-credit checker would report `U3-L4` at the fifth packet), and `+FAULT=36` (the RTL ignores its credit counter) ends with `U3-L4` alone. **Not covered**: an *invalid* block header on one lane (a header is `Sym{d,k}` here, so only valid but different headers can be written; the single-bit correction and BH association of 7.3.13 are not modelled), per-lane polarity inversion of Gen 2x2, retimers, x2 isochronous / streams / device-initiated power management under Carcilator, Hot / Warm Reset at x2, a data packet whose payload crosses a SKP at the odd lane.

### 7.15 PHY capability fallback after a failed training (Table 7-15)
Read from 7.3.10, 7.5.4.5.1, 7.5.4.8.1, 7.5.4.8.2, 7.5.4.9.2 and Table 7-15 (Gen 2x2 -> Gen 2x1 -> Gen 1x2 -> Gen 1x1; a port that drops a lane count "operates on the Configuration Lane"). **Defined here**: a negotiating port that times out in Polling.Active / Configuration / Idle goes to Polling.PortMatch and advertises `neg::fallback(its capability)` only when `Timing::fb` is set (off by default: the earlier timeout runs go to Rx.Detect, which a SuperSpeedPlus port should not do); `Mac::poll_train_fail` returns the timing set to Gen 1 (the LBPM run at the 2000 ps tick), restarts the PortMatch counters and falls through the usual PortMatch -> PortConfig -> Polling.RxEQ at the matched rate; below Gen 1x1 the plain timeout of `poll_fail` applies. A failed lane is `Fault::LaneDead` (lane 1 never carries a symbol: `Item::Sym2One` at Gen 2; zero symbols at Gen 1, see gaps). The inferring checker follows: an LFPS burst after a stream at a rate / width goes back to Gen 1 and renegotiates (it also resets the parked configuration's width, a latent bug fixed here: an alternate Gen 2 configuration parked with `x2 = true` came back with it), keeps the LBPM framing across the reset (a partner that falls back first is already in the middle of its LBPM stream), decodes the control blocks of a silent-lane direction (`LaneRx2::solo`: lane 1 silent for more than 16 lane ticks) so that it neither loses the TS / SKP events nor reports `U3-C4`, and restarts the SKP count Y with every stream. `tests/fallback.rs`: Gen 2x2 -> Gen 2x1 with the dead lane on either port (clean checker), Gen 1x2 -> Gen 1x1 (Mac only), ports that time out at different times (device first, as the RTL does), no fallback without a failure. Carcilator `x22fb` (`-G FB=1 -G ACT_TO=1200000`): PASS, and `+FAULT=49` (the RTL's lane 1 never transmits: the host cannot complete Polling.Active at Gen 2x2, both ports fall back, train and enumerate at Gen 2x1): PASS counters `fb` (the host's fallbacks) and `x1_end`. The RTL implements Gen 2x2 -> Gen 2x1 only (the PHY returns to 5 GT/s, the port re-enters PortMatch with Gen 2x1, lane 1 stays in P0); Gen 2x1 -> Gen 1x2 -> Gen 1x1 are exercised in the Rust models only. Not covered: a host that gives up before the device with the failed lane on the device (trains and enumerates, but the checker reports device response times of 1.3 us afterwards: unexplained, listed in section 9), fallback out of Recovery, `cPollingTimeout` interplay.

### 7.16 Loopback and the Gen 1 BERT (Rust models and checker; no RTL slave)
Read from 6.8.4, 6.8.4.1 (Tables 6-24..6-27: BRST = COM K28.7, BDAT = scrambled zero starting at FFh, BERC = four K28.3, BCNT = K28.3 K28.3 EC EC, EC held at FFh and cleared by BRST only), 7.5.11 (the master sets the Loopback bit, Table 6-6 bit 2, in its Polling.Configuration TS2; the slave retransmits in the 8b domain; Loopback.Exit is the LFPS exit handshake, 2 ms timer), 7.5.4.10.2. `crates/usb3/src/mac/loopback.rs`: `Mac::set_loopback_master(&[Cmd])` (BRST, BDAT(n), BERC, Exit), `L::LoopActive` / `L::LoopExit`, `Mac::bert_reports()`. **Defined here**: Gen 1x1 only; the slave retransmits the decoded symbols one tick later (an invalid group is K28.4 already), SKP symbols as received; the LFSR is FFFFh at the first BDAT symbol (the K28.7 of a BRST does not advance it) and advances with every symbol but SKP (K codes and the four symbols of a BERC / BCNT included); the master sends a SKP ordered set every 354 symbols and goes on with BDAT (waiting up to 4000 ticks) until the BCNT came back; the exit uses the U2 burst (81 us); a channel (`Link::chan`) stands in for line errors. Checker: `U3-B1` BRST / BERC / BCNT formats (a looped BERC, unequal count copies, stray K symbols), `U3-B2` the master's BDAT, `U3-B3` EC = the number of BDAT symbols the slave sent back that differ from the sequence, `U3-B4` the slave's retransmission differs from the sequence in at most `CheckCfg::bert_channel_errors` symbols (the harness declares the channel's errors), `U3-B5` the exit bursts last 80 us..2 ms; from a BRST on the BERT tracker takes the symbols instead of the packet parser. `tests/loopback.rs` + `tests/loopneg`: a run with two channel errors reports EC = 2 twice, BRST restarts the count (1 then 0), each rule has a defect that ends with its own ID (`Fault::LoopBdat`, `LoopBerc`, `LoopEc`, `LoopCorrupt`, a short exit burst). **Not done**: the RTL as loopback slave and the Carcilator runs (a master that starts BERT before the slave is in Loopback loses the BRST, and the slave's echo of the BDAT that follows is not logical idle for a line checker that has not seen a BRST on that direction: the slave must enter Loopback no later than the master or the master must hold off; not designed), Gen 2 loopback (block retransmission, no BERT), x2 loopback, polarity, SKP adjustment, the PIPE loopback encoding, loopback from Recovery, CP9..CP16.

## 8. "Defined here" choices
1. One symbol per tick (PCLK 500 MHz class, 8-bit PIPE, `Rate` 0): not a data-width generic like `pcie-pipe`; the symbol time is 2000 ps.
2. The line carries the LFPS **burst envelope** (on/off per tick); `tPeriod`, amplitude, duty cycle and common mode are not modelled. A receiver detect is an instantaneous
   query answered by the termination state of the far end.
3. Scrambling is in the MAC (the PIPE PHY does only 8b/10b), as in the other PIPE modes.
4. Elasticity buffer: both ends run the same clock; RxStatus add / remove codes exist in the PHY but the model never needs them. SKP spacing 354 symbols; the checker
   enforces "not more than 2 x 354 symbols between SKP OSs outside packets" (a tolerance for packet lengths; the spec states only the transmitter algorithm).
5. Checker timing limits: header packet acknowledgement `tDHPResponse` 2540 ns, `tNRDYorSTALLResponse`/`tDPResponse`/`tACKResponse` 400 ns counted from the last symbol of the
   request to the first symbol of the response (the spec text says "framing symbol"); LUP/LDN spacing limit 15 us = 10 us + 50 % tolerance.
6. Timer scaling in the models: the models take every long timer from a `Timing` struct whose default is the specification value; the Carcilator runs scale
   `tRxDetectQuiet` (12 ms), `tTSEQ` count and the U2 inactivity timer (documented per run); the checker always uses the specification values.
7. U0 entry: both models accept the peer's advertisement in any order; credit and sequence tracking in the checker re-bases at every U0 entry.
8. Loopback is not entered by the models. Compliance Mode is entered by the RTL (an upstream port, 7.10) and watched by the checker; the host model never enters it (the default for a downstream port is disabled, 7.5.5).
9. The Gen 2 SKP OS is 24 symbols (20 SKP, SKPEND, 3 seed).
10. Gen 2x1 symbol time is 825 ps (132 bits per 16-symbol block at 10 Gb/s); one symbol per tick; `Item::Sym{d,k}` with `k` = the symbol is in a control block (header 1100b). Ordered sets
    start on a block boundary: a unit that ends mid-block is padded with idle symbols (5Ah) to the boundary before a SYNC / SDS / SKP / training set (the specification states only that ordered
    sets are blocks; packets may start at any symbol and cross blocks, 7.2.1.3). The SKP interval is Y/40 with Y counted in symbols / 16.
11. Gen 2 training: **negotiated** (a port built with `Timing::ssp(cap_gen2)`: section 7.6) or the **shortcut** (a port built with `Timing::gen2()`, both ports known to be Gen 2: Polling.LFPS -> Polling.RxEQ with no SCD / LBPM, every existing Gen 2 test and Carcilator run).
    Either way Polling.RxEQ sends SYNC then 524,288 TSEQ (SYNC every 16384) -> Active -> Configuration (a SYNC every 32 TS1/TS2) -> Idle (one SDS, then idle symbols) -> U0. Receivers do not check TS symbols 14 / 15 (ECN); the checker's G3 still checks
    transmitters. Port Capability LMPs of a Gen 2 port carry zero speed and zero buffers, and the Port Configuration LMP a zero link speed (Tables 8-7, 8-9 reserve them when not at Gen 1x1). Appendix D Figure D-4 (read) confirms the Gen 2 DPH layout
    (DPHP x3 EPF, 12 header bytes, CRC-16, link control word, four length field replica bytes, SDP x3 EPF directly after) and idle symbols between packets; the idle padding up to a block boundary before an ordered set is not shown there
    and stays "defined here". **Time base**: a negotiated port ticks at 2000 ps until Polling.RxEQ and then at its matched rate (`Mac::cfg.tick_ps`; its timing set and serializer / parser are exchanged at that instant and back at Rx.Detect, Warm Reset included); `sim::Link` / `bench::Bench`
    schedule each port at its own period and a receiver samples the wire at its own instants (LFPS and idle are levels valid for the sender's tick; symbols are delivered in order and none is lost, standing in for the PHY's symbol lock, which has no block-start signal in `Item`). Taps record picoseconds
    and each sender's period; the checker takes picoseconds (`feed_ps`, `feed_taps`) and, with `CheckCfg::auto`, believes Gen 1 until the first symbol after a PHY Ready exchange and then adopts the matched capability. Two further choices: after its Ready handshake a port sends four
    more PHY Ready LBPMs, goes quiet, and starts Polling.RxEQ when the line has been quiet for 60 us in both directions, so that both ports' first TSEQ symbols are within one Gen 1 tick (a Gen 2 receiver's block alignment has no other source); the 60 us of quiet are counted from the end of the port's own last PHY Ready LBPM and from the end of the partner's (a count from the port's own hold start left the two ports 10 us apart when their LBPM trains were out of phase, the `g2acto` skew of 80 us, and a Gen 2 receiver's block alignment was lost: measured with `+USB3_TRACE` / `+DBG`, Polling.Active took 10 us at the host and the RTL's first U0 advertisement was not acknowledged, `U3-L8`); the MAC's Warm Reset detector (tResetDelay) must be longer than
    the 30 us end-of-SCD burst in scaled runs. A Warm Reset takes both ports back to Rx.Detect at Gen 1: an inferring checker (`CheckCfg::auto`) then believes Gen 1 again, forgets the negotiation (`Checker::follow_warm_reset`, at the end of the Warm Reset LFPS) and adopts the rate of the next negotiation (`tests/neg.rs`, `g2rst` Carcilator run).
    **PHY model and the two clocks** (`usb3-pipe`, `usb3-pipe-carc`; all "defined here"): PCLK is the symbol clock of the PHY's rate, 2000 ps at 5 GT/s and 825 ps (412 + 413) at 10 GT/s; the testbench generates it from the foreign module's `phy_g2` output, which follows `Rate` once the PHY has pulsed PhyStatus (8 PCLK after the MAC's request). The foreign module keeps the host at its own period (the host `Mac` ticks at 2000 / 825 ps and samples the PHY's line output at its own instants through `LWire`, the PHY samples the host's line at each PCLK edge before a host tick at the same instant puts its output; `Io::time()` is the time base, also of the checker's `feed_ps`). A PHY that is not at 10 GT/s reports electrical idle for a 10 GT/s stream (its LFPS detector is frequency qualified), holds the symbols that arrive during the rate change in order (symbol lock), drops the whole blocks that came in before the rate change completed (the stream's block grid is kept by the partial block at the front; a receiver would not have seen them either) and drains the symbols still in its receive path when the line goes idle (no data lost at U1 entry). The transmitter is off while the rate changes. A Warm Reset brings the PHY back to 5 GT/s (Rate = 0 in P0 with TxElecIdle, then P2).
12. Gen 2 data packet payloads end at the length given by the header (7.2.4.1.6, 7.2.1.2.2), found from the header, or from the replica when both copies agree and the header is bad; DPPABORT after
    the full length is a partially nullified DPP (invalid CRC-32 required, ECN).

## 9. Not modelled / gaps
Done since the first USB 3 work: Warm Reset out of U1 / U2 / U3 (7.3), the U1 / U2_ENABLE rule (7.2), isochronous IN and bulk IN streams on the Rust models, the checker and the RTL, with Carcilator fault runs (7.5). **Not done**, each needs the
specification text read and a model, a rule, a negative and a Carcilator fault run (a rule without a Carcilator fault run is not counted as delivered):

* **Gen 2 under Carcilator** (done: 7.7). Not done there: (a) rule `U3-G8` has no exact-ID fault run, and none is possible at the PIPE pins. `Rule::BlockAlign` is flagged at exactly two places, both in the Gen 2 receive parser (`sym2.rs`, `SymRx2::push`): a control symbol arriving while a data block is open, and a data symbol arriving while a control block is open. At the PIPE pins the type of a block is one value for all of its 16 symbols (`TxSyncHeader`, read at `TxStartBlock`; there is no per-symbol K flag in 128b/132b mode), so the PHY model turns a block into either all-control or all-data line symbols and the parser can only see a mix when a block starts off the checker's 16-symbol grid: an extra or missing `TxStartBlock`, which is `U3-PIPE-9` as well (a run with that fault ends with `U3-PIPE-9` + the Gen 2 rules that follow the lost grid). The two PHY-model faults (`+USB3_PHYFAULT=3 / 4`) put a mixed block on the line itself; the scrambler cascade there is inherent (a symbol read as the wrong type shifts the descrambler by one) and cannot be avoided before the next SYNC reseed, which the ordered-set structure of the stream never places directly behind the faulty block. G8 stays covered by its Rust negative (`tests/negatives.rs` / `negatives2.rs`) and by the PHY-model faults `+USB3_PHYFAULT=3 / 4` (not part of `run_all.sh`: they end with a set of rules, not with `U3-G8` alone);
  (b) done: `U3-L4` has Gen 1 and Gen 2 fault runs (7.9); (c) done: 7.9 (fallback); (d) the Gen 2 runs are the `quick` scaled configuration (`TSEQ_SETS=64`, `QUIET=100`) except `g2full` (7.8), and the power-management, isochronous / stream and inband-reset programs of the other configurations run at Gen 2 only for Hot / Warm Reset (`g2rst`) and U1 / U2 (`g2`); the device-initiated U1 / U2 / U3 and wakeup program, isochronous IN and streams now run at Gen 2 too (7.9).
* **x2 lane bonding**: Gen 1x2 (7.13) and Gen 2x2 (7.14) done in the Rust MAC / link layer, the checker, the PIPE PHY model, the RTL and the Carcilator runs; the Table 7-15 fallback is done (7.15). **Not done**: invalid block headers and the BH association of 7.3.13, per-lane polarity inversion in the PHY / RTL (only the Rust `detect_inverted`), x2 isochronous / stream / device-initiated power-management programs under Carcilator, Warm / Hot Reset at x2, the RTL fallback below Gen 2x1, a Gen 1x2 dead lane in the checker (a Gen 1 line item has no silent lane), and the device-last fallback anomaly of 7.15. Gen 1x2 uses 3-bit sequence numbers and four LCRD letters (as a SuperSpeed port) although it is a SuperSpeedPlus configuration (4-bit numbers, LCRD1 / LCRD2): a pre-existing simplification that was not touched.
* **Loopback and BERT**: Gen 1x1 Rust models, checker rules `U3-B1..B5` and negatives done (7.16); the RTL slave, the Carcilator runs, Gen 2 loopback and BERT-less retransmission, x2 loopback, SKP adjustment and **Compliance Mode** CP9..CP16 (Gen 2) are not (CP0..CP8 are done, 7.10).
* Isochronous IN / OUT with more than two packets (isochronous OUT with two packets is done, 7.5a), ITP-derived timestamps and delta correction, the Deferred / burst-end / retry states of the IN stream protocol (7.5 is the covered subset; the OUT stream protocol with them is done, 7.12), PTM / LDM / LTM (the PTM LMPs, sub-type 7, are only validated).
* Gen 2 scrambling disable, hubs (route string, deferred, DL propagation), device notifications other than FUNCTION_WAKE (LTM, BUS_INTERVAL_ADJUSTMENT, HOST_ROLE_REQUEST, SUBLINK_SPEED are only validated, no behaviour), USB 3.2 chapter 9 beyond what the enumeration needs, USB 2.0 fallback,
  electrical parameters (6.5-6.8, 6.10), Type-C configuration lane. The Gen 2 scrambler has no specification known-answer sequence (2.2).
* Carcilator fault runs that exist because the *host model* injects the defect: `U3-X10` (`+USB3_HOSTFAULT`), `U3-P10` (`+USB3_WARMSHORT`), `U3-I2` (`+USB3_ISOFAULT`), `U3-S3` (`+USB3_STREAMFAULT`).

## 10. Where the models and gates are
* `crates/usb3`: `code` (8b/10b, Gen 1 scrambler, CRCs), `hdr` (header packets, link control word, link commands), `sym` (symbol serializer / parser), `mac` (Gen 1x1 LTSSM + link layer),
  `proto` (host controller + device with bulk loopback, power management, resets), `checker` (the lane rules `U3-W1..W5` are in `lanes` / `lanes2`, the loopback rules `U3-B1..B5` in the BERT tracker; Gen 1x1 and Gen 2x1, the line rate fixed by `CheckCfg::gen2` or inferred from the SCD / LBPM with `CheckCfg::auto`), `neg` (SCD / LBPM encoders and decoders shared by the MAC and the checker), `sym2` (Gen 2 symbol layer), `gen2` (Gen 2 codecs + 5-rule block-stream checker),
  `sim` / `bench` (model-to-model benches). `cargo test -p usb3`: KATs (`tests/kats.rs`), catalogue gate, one negative per rule (`tests/negatives.rs`, Gen 2 forms in `tests/negatives2.rs`), model-to-model link and e2e
  tests (`link.rs`, `link2.rs`, `e2e.rs`, `e2e2.rs`, `pm.rs`, `reset.rs`, `proto2.rs`, `proto3.rs`; Ux-state and U1/U2_ENABLE forms of the rules in `negatives3.rs`), live fault tests.
* `crates/usb3-pipe`: PIPE USB-mode PHY (5 GT/s 8b/10b and 10 GT/s 128b/132b block mode: `Rate`, `TxStartBlock`, `TxSyncHeader`, `TxDataValid`, `RxStartBlock`, `RxSyncHeader`, `RxDataValid`; one byte per PCLK,
  "defined here": PCLK = the 825 ps symbol time, so no `TxDataValid` throttling is needed; a rate change takes 8 cycles and one PhyStatus pulse) and 11-rule PIPE checker (`pipe_rules.md`), one negative per rule, a
  two-PHY round trip of a Gen 2 stream (SYNC, TSEQ, TS1, SDS, idle blocks, SKP ordered set) in `tests/phy.rs`.
* `crates/usb3-pipe-carc`, `rtl/usb3_ref`, `tools/usb3`: the Carcilator end-to-end (Gen 1x1 and negotiated Gen 2x1; our RTL device controller behind PIPE enumerated by the host model through the PHY, bulk loopback, U1 / U2 entry / exit, device-initiated power management, resets, isochronous, streams, SuperSpeedPlus negotiation and fallback, Compliance Mode, polling timeouts): `tools/usb3/run_all.sh` builds 19 testbench configurations and runs 106 runs (PASS with counters, and fault runs each reported by exactly its own rule ID, never by a watchdog); all 106 match. README in `crates/usb3-pipe-carc`.
* Additional "defined here" choices of the RTL / bench: the `quick` Carcilator configuration scales Rx.Detect.Quiet (12 ms -> 100 cycles) and the TSEQ count (65536 -> 64) on the host
  model, the RTL and the checker; the `spec` configuration runs the specification values; PCLK is generated by the testbench; a fault run ends 20000 cycles after its first violation.

## 11. ECNs of the package (`USB 3.2 ECNs/`, 19 PDFs: the seven that touch the link or protocol layer were read in full, the other twelve from their title and brief description)
Folded in: *Gen 2 SKP OS Insertion in Polling.RxEQ* (rule `U3-G9`; a SKP OS is optional there, never more often than once per 128 TSEQ), *SSP partially nullified DPP CRC-32* (`U3-G7`), *TSx Symbols 14 & 15
No Check* (receivers of the models do not check symbols 14 / 15), *Gen 1x2 SKP OS Correction* (SKP after HP / DP / link command / idle; up to 8 idle symbols may precede a scheduled SKP; Gen 1x2 count is
Y/354 x (1 + retimers): noted for the bonding gap), *NRDY ERDY Behavior* (a retry request answered with NRDY or a deferred ERDY is discarded and the next transaction has no retry bit: item 4 of the
protocol work), *Gen1 Passthrough Loopback* (a loopback slave retransmits the decoded 8b symbols, invalid groups replaced by K28.4, or the 10b groups unchanged; Gen 2 retransmits whole blocks),
*UFP Exit Condition Clarification* (eSS.Disabled -> Rx.Detect for an upstream port when directed or VBUS valid: no VBUS in the models). No change to a rule: *VCM & TXDetect*, *TxEQ Equalization
Settings*, *Remove WiMax Friendly SSC*, *Gen1 SSCdf/dt Limit*, *Retimer Gen1 Clock Switch SSCdf/dt*, *Retimer tPollingSCDLFPSTimeout* (two ECNs: they redefine the timer of the SCD / LFPSPlus handshake for retimers and faulty Gen 1 devices; that handshake is not modelled, gap), *RetimerEditorial*, *System RFI spec add CP0*, *BLR JTF
Jitter Gain limit*, *USB FW Update* (electrical / retimer / chapter 9 firmware update, outside the link and protocol layers), *Updated Appendix E redline* (retimer).
