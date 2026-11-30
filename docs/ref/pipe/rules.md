# PIPE rules (Rev 7.1, PCIe mode, original PIPE architecture, PCLK as PHY output, 8b/10b rates)

Stable IDs. `side` = who must obey the rule (MAC = what the user's controller drives, PHY = what our PHY model drives).
`status` = `checked` (enforced by `crates/pcie-pipe/src/rules.rs`, one negative test each in `rules.rs` and the E2E fault matrix) or
`extracted` (stated by the specification, not yet enforced; see the gap list in `crates/pcie-pipe/README.md`).
The catalogue gate (`cargo test -p pcie-pipe catalogue`) parses the table rows below and fails if a `checked` row has no rule in
the code, a rule in the code has no `checked` row, a rule has no negative test, or a citation is missing.

| id | side | rule | cite | status |
|---|---|---|---|---|
| PIPE-RST-01 | MAC | While Reset# is asserted the MAC drives TxDetectRx=0, TxElecIdle=1, TxCompliance=0, PowerDown=P1 and Rate=2.5 GT/s | Rev 7.1 §8.2 p.116 | checked |
| PIPE-RST-02 | MAC | After Reset# deasserts the MAC starts no operation (power or rate change, receiver detect, TxElecIdle deassertion) until PhyStatus has pulsed and deasserted | §8.2 p.116, Table 6-8 PhyStatus | checked |
| PIPE-STA-01 | PHY | PhyStatus for a power, rate or detect completion is a single PCLK pulse | §8.3.1 p.116, §8.4.1 p.126, §8.7 p.130 | checked |
| PIPE-STA-02 | PHY | PhyStatus asserts only as the completion of a request (reset deassertion, PowerDown change, Rate/Width change, TxDetectRx) | Table 6-8 PhyStatus p.64 | checked |
| PIPE-STA-03 | PHY | The PHY completes every request within its advertised latency (model bound: default 1024 PCLK, the specification leaves it to the datasheet; a PHY that fails to assert PhyStatus is a PHY error) | Table 6-8 PhyStatus p.64, §8.22 Table 8-4 | checked |
| PIPE-PWR-01 | MAC | The only legal PowerDown requests are P0 to P0s, P0 to P1, P0 to P2 and back to P0 (PHY-specific states aside) | §8.3.1 p.118 | checked |
| PIPE-PWR-02 | MAC | The MAC changes PowerDown, Rate/Width, or asserts TxDetectRx only when no earlier request still waits for its PhyStatus | §8.3.1 p.117 | checked |
| PIPE-PWR-03 | MAC | In P0s, P1 and P2 the MAC keeps TxElecIdle asserted (beacon in P2 aside); TxElecIdle=0 in P0s/P1 is illegal | §8.23 Table 8-5 p.153 | checked |
| PIPE-PWR-04 | MAC | TxCompliance is asserted only in P0 | §8.23 p.152 | checked |
| PIPE-RATE-01 | MAC | Rate and Width change only in P0 or P1 with TxElecIdle=1, and with RxStandby=1 in P0 | §8.4.1 p.126 | checked |
| PIPE-RATE-02 | MAC | Rate and Width carry defined encodings (Rate 0..6, Width 0..2 in original PIPE) and a rate the PHY supports | Table 6-5 sheets 9, 11 pp.57, 59 | checked |
| PIPE-RATE-03 | MAC | After a Rate/Width change the MAC does not deassert TxElecIdle or RxStandby, change power or change Rate again before the completing PhyStatus | §8.4.1 p.126 | checked |
| PIPE-DET-01 | MAC | TxDetectRx is asserted with TxElecIdle=1 in P1 or P2 (with TxElecIdle=0 in P0 it means loopback; TxDetectRx=1 with TxElecIdle=1 in P0 is illegal) | §8.7 p.130, Table 8-5 p.153 | checked |
| PIPE-DET-02 | MAC | Once asserted, TxDetectRx stays asserted until the PHY's PhyStatus | §8.7 p.130 | checked |
| PIPE-DET-03 | PHY | A receiver detect completes with PhyStatus and RxStatus 011 (present) or 000 (absent) | §8.7 Fig 8-19 p.131 | checked |
| PIPE-EI-01 | MAC | TxDataValid is 1 in every PCLK in which TxElecIdle changes (it qualifies the sample) | Table 6-5 sheet 2 p.50, §8.19 p.143 | checked |
| PIPE-DV-01 | MAC | TxDataValid strobes exactly once every N PCLKs (N from PCLK, width, rate: Table 3-1) and is constantly 1 when N=1 | Table 3-1 p.28, §8.27 p.156 | checked |
| PIPE-DV-02 | PHY | In modes that use the strobe (N > 1) RxDataValid is never asserted while RxValid=0 | Table 6-20 RxDataValid p.73 | checked |
| PIPE-DV-03 | PHY | RxDataValid strobes at the 1-in-N rate of the mode while RxValid is high (constantly 1 when N=1 in active P0) | Table 3-1 p.28, Table 6-20 p.73 | checked |
| PIPE-RX-01 | PHY | RxStatus 001 (SKP added) and 010 (SKP removed) are single-cycle values | §8.14 p.135 | checked |
| PIPE-RX-02 | PHY | MODEL INVARIANT (not a sentence of the specification: Table 6-8 calls RxElecIdle asynchronous and, at 5 GT/s and above, not to be relied on): this PHY model never asserts RxValid while its RxElecIdle is asserted | Table 6-8 RxValid, RxElecIdle p.64 (context) | checked |
| PIPE-RX-03 | PHY | RxStandbyStatus equals RxStandby once RxStandby has been stable for 8 PCLKs (model bound) (in P0/P0s) | Table 6-6 p.63 | checked |
| PIPE-MB-01 | both | The message bus is all zeroes when idle; a transaction occupies the cycles its command needs, contiguously; reserved commands are not used | §6.1.4.1 Table 6-10, §6.1.4.2 pp.66-68 | checked |
| PIPE-MB-02 | both | After a write_committed the initiator sends no write until the write_ack | §8.29.1 p.158 | checked |
| PIPE-MB-03 | both | Reads and writes are not mixed: no read while a write is outstanding, no write while a read is outstanding | §8.29.1 p.158 | checked |
| PIPE-MB-04 | both | One read outstanding per direction; a read completion answers a read | §8.29.1 p.158 | checked |
| PIPE-MB-05 | both | At most 4 write_uncommitted before the write_committed (the minimum write buffer holds 5) | §6.1.4.1 p.67 | checked |
| PIPE-MB-06 | both | The bus is idle while Reset# is asserted and until Reset# is deasserted and PhyStatus has deasserted (the spec's exception, PHY LocalFS/LF updates, is not modelled and not exempted) | §8.29.1 p.158 | checked |
| PIPE-MB-07 | PHY | The PHY returns the write_ack of a write_committed (and the completion of a read) within the bound (model bound: default 256 PCLK, datasheet-defined in the specification) | §8.29.1 p.158, Table 6-10 | checked |
| PIPE-MB-08 | both | write_ack and read completion are only sent in answer to an outstanding write_committed / read | Table 6-10 p.67 | checked |
| PIPE-EB-02 | PHY | RxStatus 001 / 010 (SKP added / removed) is reported on the word that carries the COM of the SKP ordered set (8b/10b), whichever byte of the word COM is in | §8.14 p.135, Fig 8-25, 8-26 | checked |
| PIPE-EB-03 | PHY | A decode error (RxStatus 100) and an elastic buffer underflow (110) come with the EDB symbol (K30.7) in the data | §8.15.1 p.137, §8.15.3 p.139 | checked |
| PIPE-EB-04 | PHY | RxStatus 001, 010 and 100..111 are only given with RxValid (the 011 receiver-detect result and a PhyStatus completion are exempt) | §8.15 p.137, Table 6-8 sheet 2 p.65 | checked |
| PIPE-LPB-01 | PHY | In loopback (P0, TxDetectRx/Loopback=1, TxElecIdle=0) the PHY keeps presenting received data: RxValid does not stay low for 16 PCLK while RxElecIdle is low (defined here: the 64 PCLK settle and 16 PCLK bounds) | §8.16 p.140 | checked |
| PIPE-LPB-02 | MAC | Loopback is left by deasserting TxDetectRx/Loopback together with or before asserting TxElecIdle (P0, {1,1} is illegal) | §8.16 p.141, §8.23 Table 8-5 p.153 | checked |
| PIPE-BCN-01 | MAC | The MAC asserts TxElecIdle (ending the beacon) before it leaves P2; in P2 TxDetectRx/Loopback is a don't care while TxElecIdle is low | §8.8 p.131, §8.23 Table 8-5 p.153 | checked |
| PIPE-BCN-02 | PHY | In P2 (and the PCLK-less PHY-specific states) a deasserted RxElecIdle means a beacon, not data: RxValid stays low | §8.11 p.133, §8.3.1 p.117 | checked |
| PIPE-ASY-01 | PHY | PhyStatus of a power change between two states without PCLK (P2 and the PHY-specific L1-substate states) stays asserted until AsyncPowerChangeAck and falls within 4 PCLK of it (defined here: the bound) | §8.3.1 p.117, Table 6-7 AsyncPowerChangeAck p.63 | checked |
| PIPE-ASY-02 | MAC | The MAC asserts AsyncPowerChangeAck while PhyStatus of such a change is asserted (within the 1024 PCLK model bound) and deasserts it once PhyStatus is low | §8.3.1 p.117, Table 6-7 AsyncPowerChangeAck p.63 | checked |
| PIPE-LNK-01 | MAC | In a multi-lane link the MAC drives the "per-lane or shared" inputs alike on every lane: Rate, Width, PCLK Rate, TxDataValid and TxDetectRx/Loopback (a link-level rule: the lane that differs from lane 0 is named) | §10 Table 10-1 and the paragraph after it, p.188 | checked |
| PIPE-TS-01 | PHY | In loopback / compliance: TxCompliance sets negative disparity for one byte only | §8.18 p.142 | extracted |
| PIPE-EQ-01 | MAC | RxEqEval stays set until the PHY's feedback write unless aborted; cleared before the next evaluation | §8.21 p.145 | extracted |
| PIPE-EQ-02 | PHY | After an aborted RxEqEval the PHY completes as quickly as possible | §8.21 p.145 | extracted |
| PIPE-EQ-03 | MAC | FS/LF are written only when a new value is captured or the rate changes; LocalFS/LF are written by the PHY before the first PhyStatus of a rate change | §7.1.17, §8.29.2 p.159 | extracted |
| PIPE-BLK-01 | PHY | At 8/16/32 GT/s TxDataValid/RxDataValid deassert for one PCLK exactly every N blocks (N=4/8/16 for 8/16/32 bit) | §8.27 p.156 | extracted |
| PIPE-BLK-02 | MAC | TxStartBlock marks byte 0 of a block; TxSyncHeader is read at TxStartBlock | Tables 6-19, 6-21 pp.72-74 | extracted |
| PIPE-BLK-02a | MAC / PHY | (word level, `specphy::pipeblk::WordChecker`) StartBlock never inside an open block (a block is 16 symbols, a SKP OS 8..24) | Tables 6-19, 6-21 | derived |
| PIPE-BLK-02b | MAC / PHY | no data word without StartBlock at the first word of a stream | Tables 6-19, 6-21 | derived |
| PIPE-BLK-02c | MAC / PHY | the sync header with StartBlock is 01b or 10b | Tables 6-21, 6-22 | derived |
| PIPE-BLK-02d | MAC / PHY | an idle word (TxElecIdle / RxElecIdle) carries no StartBlock | Fig 8-35 | derived |
| PIPE-LPB-01 | PHY | Loopback: PHY stops transmitting parallel data, loops received symbols; at least three bytes of the EIOS are transmitted before idle | §8.16 p.141 | extracted |
| PIPE-POL-01 | PHY | Inverted data appears within 20 PCLKs of RxPolarity | §8.17 p.142 | extracted |
| PIPE-EB-01 | PHY | Nominal-empty mode: all SKP symbols removed, RxDataValid deasserted on empty, RxStatus 0 on empty | §8.14 p.135 | extracted |
