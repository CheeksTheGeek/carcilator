<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HMC rule catalogue

Generated from the `hmc::rules::Rule` enum by `crates/hmc/tests/catalogue.rs` (`HMC_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`Since` is the first protocol revision with the rule (`1.x`, `2.0`, `2.1`; only the 2.1 specification is on disk, see `history.md`); `Source` is `HMC 2.1 <section>` or `defined here`. Every row has negative, at-limit and picosecond-exact tests in `crates/hmc/tests/rules.rs`.

| ID | Name | Since | Source | Rule |
|----|------|-------|--------|------|
| HMC-PK1 | PkCrc | 1.x | HMC 2.1 Packet Integrity, Poisoned Packets | the CRC of a transmitted packet is the Koopman CRC-32K of the packet with the CRC field zero; only the inverted value (poisoned packet) is otherwise allowed, and a NULL FLIT is never poisoned |
| HMC-PK2 | PkLength | 1.x | HMC 2.1 Packet Length, Tables 23, 100, 101 | the LNG field equals the number of FLITs of the packet and the length the command defines (flow packets 1 FLIT, a read response 1 + its data FLITs, never more than 17) |
| HMC-PK3 | PkCmdDir | 1.x | HMC 2.1 Tables 23, 100, 101 | the command is an encoding defined for the direction of the packet: request and flow commands from the requester, response and flow commands from the responder |
| HMC-PK4 | PkFlowFields | 1.x | HMC 2.1 Table 102, Flow Commands | the fields of NULL, PRET, TRET and IRTRY packets that Table 102 requires to be 0 are 0 (ADRS, CUB, TAG; SEQ and FRP of PRET; RTC of PRET and IRTRY; SEQ of IRTRY) |
| HMC-PK5 | PkContiguous | 1.x | HMC 2.1 Link Layer | all FLITs of a packet are transmitted sequentially without interruption: no idle beat, NULL FLIT or training beat inside a packet |
| HMC-PK6 | PkResponseMatch | 1.x | HMC 2.1 Tagging, Request Packets, Response Commands | a response carries the CUB of its cube and the tag of an outstanding non-posted request (once), or is an unsolicited ERROR response: no response to a posted request, no duplicate, no orphan |
| HMC-PK7 | PkDinv | 2.1 | HMC 2.1 Table 102 note 7 | DINV = 1 comes with a non-zero ERRSTAT |
| HMC-PK8 | PkErrorTag | 1.x | HMC 2.1 Table 102 note 6, Error Response Command | the TAG of an ERROR response holds the cube number in TAG[2:0] and zero in TAG[10:3] |
| HMC-LK1 | LkSeq | 1.x | HMC 2.1 Packet Sequence Number Generation | SEQ increments by 1 modulo 8 for every packet saved for retransmission, not for PRET and IRTRY (first packet after reset: 1; it continues across sleep) |
| HMC-LK2 | LkFrp | 1.x | HMC 2.1 Forward Retry Pointer Generation | FRP of a saved packet is the retry buffer position after its tail, modulo 512 FLITs (the first packet has FRP 1) |
| HMC-LK3 | LkRrp | 1.x | HMC 2.1 Forward Retry Pointer Reception and Embedding | RRP is 0 until the local link slave extracted an FRP, then the FRP of the latest good packet received, never an older one than before |
| HMC-LK4 | LkIrtryStream | 1.x | HMC 2.1 StartRetry Sequence, LinkRetry Sequence | an IRTRY stream (StartRetry flag FRP[0] or ClearErrorAbort flag FRP[1], never both) is contiguous and has exactly the programmed number of IRTRY packets |
| HMC-LK5 | LkRetryStart | 1.x | HMC 2.1 Error Abort Mode, StartRetry Sequence | a link slave that received a corrupted packet starts its StartRetry IRTRY stream within 64 FLIT times of the corrupted tail (defined here) |
| HMC-LK6 | LkReplay | 1.x | HMC 2.1 LinkRetry_FLIT State | after the ClearErrorAbort stream the master retransmits all packets saved for retransmission, in order, with their original SEQ and FRP and content |
| HMC-LK7 | LkReplayFirst | 1.x | HMC 2.1 LinkRetry Sequence Exit | no new packet is sent between a ClearErrorAbort stream and the end of the retransmission of the saved packets |
| HMC-LK8 | LkClear | 1.x | HMC 2.1 LinkRetry Sequence, IRTRY Packet Operation | a master that received a StartRetry stream answers with a ClearErrorAbort stream within 64 FLIT times of the end of the received stream (defined here) |
| HMC-FC1 | FcOverdraw | 1.x | HMC 2.1 Packet Flow Control | the link master does not transmit a transaction packet whose LNG exceeds the tokens returned to it (flow packets and retransmissions use no tokens) |
| HMC-FC2 | FcOverReturn | 1.x | HMC 2.1 Packet Flow Control | the tokens a receiver returns do not exceed its input buffer plus the FLITs it received |
| HMC-FC3 | FcInit | 1.x | HMC 2.1 Transaction Layer Initialization | the host grants at least the FLITs of its largest response packet plus 6 tokens before its first request and the credit outstanding never exceeds 1023 tokens |
| HMC-IN1 | InNullHold | 1.x | HMC 2.1 Power-On and Initialization 5e, 5f | at least 32 NULL FLITs are sent after the training sequence before the first non-NULL packet |
| HMC-IN2 | InFirstTret | 1.x | HMC 2.1 Power-On and Initialization 5g | the first packet of the cube after the link layer became active is a TRET (with FRP 1 and RRP 0, which LK2 and LK3 judge) |
| HMC-IN3 | InOrder | 1.x | HMC 2.1 Power-On and Initialization 4a, 5a .. 5f, Figure 9 | training order: the cube sends PRBS, then NULL FLITs, then TS1, then NULL FLITs; the host sends NULL FLITs, then TS1, then NULL FLITs; packets only after the training |
| HMC-IN4 | InTiming | 1.x | HMC 2.1 Table 112, Figure 10 | the cube starts NULL FLITs within tRESP1 (1 ms) of the host's, TS1 within tRESP2 (4 us) of the host's TS1, and the NULL FLITs after TS1 between tRESP3 min (10 ns) and max (200 ns) after the host's |
| HMC-PW1 | PwTpst | 1.x | HMC 2.1 Power State Management, Table 113 (tPST) | LxTXPS follows every transition of LxRXPS within tPST max (1.5 us) |
| HMC-PW2 | PwTrst | 1.x | HMC 2.1 Power-On and Initialization 2a, Table 112 (tRST) | P_RST_N is low for at least tRST (20 ns) |
| HMC-PW3 | PwTis | 1.x | HMC 2.1 Power-On and Initialization 2a, Table 113 (tIS) | LxRXPS is stable at least tIS (10 ns) before P_RST_N rises |
| HMC-PW4 | PwTlrp | 2.1 | HMC 2.1 Table 8, Table 113 (tLRP) | a link retraining pulse on LxRXPS (a low pulse not longer than tLRP max) is between 100 ns and 250 ns wide |
| HMC-PW5 | PwTsref | 1.x | HMC 2.1 Table 8, Table 113 (tSREF) | LxRXPS stays low for at least tSREF (1 ms) when it enters sleep (a low pulse longer than tLRP max) |
| HMC-PW6 | PwTsme | 1.x | HMC 2.1 Table 113 (tSME), Figure 11 | after LxTXPS fell the cube stops transmitting (beats idle) within tSME (400 ns) |
| HMC-PW7 | PwTop | 1.x | HMC 2.1 Table 113 (tOP) | LxRXPS stays high for at least tOP (1 ms) between low pulses |
| HMC-PW8 | PwTtxd | 2.0 | HMC 2.1 Table 113 (tTXD), Figure 11 | after LxTXPS rose the cube sends PRBS within tTXD (50 us) |
| HMC-PS1 | PsQuiesce | 1.x | HMC 2.1 Power State Management (sleep or down mode entry), Table 8 | a link enters sleep (LxRXPS low longer than tLRP max) only when its traffic is quiesced: every request has received a response, or tQUIESCE (defined here: 10 us) has passed since the last request |
| HMC-PS2 | PsNoRequest | 1.x | HMC 2.1 Power State Management, Figure 11 note 4, Table 8 | the host sends no request packet while LxRXPS is low (sleep or down mode, retraining): the downstream link carries NULL FLITs or is pulled high or low |
| HMC-PS3 | PsDownQuiet | 1.x | HMC 2.1 Power State Management (down mode, first way), Table 8 | a link whose LxRXPS is LOW when P_RST_N rises is in down mode: its cube transmits nothing (Tx lanes pulled high or low) until LxRXPS rises |
| HMC-TX1 | TxRespType | 1.x | HMC 2.1 Table 23, Table 100 | the response of a request is the response command Table 23 lists for it (RD_RS, WR_RS, MD_RD_RS, MD_WR_RS) with the length it lists |
| HMC-TX2 | TxOnce | 1.x | HMC 2.1 Transaction Layer, Tagging | every non-posted request is answered within the watchdog time (defined here) |
| HMC-TX3 | TxReadData | 1.x | HMC 2.1 READ and WRITE Request Commands | a read response returns the data last written to the (wrapping) address range, zero where nothing was written |
| HMC-TX4 | TxAtomic | 2.1 | HMC 2.1 Atomic Request Commands | an atomic request returns the original operand and atomic flag Tables 27 .. 96 define and leaves the result in memory |
| HMC-TX5 | TxMode | 1.x | HMC 2.1 MODE READ and WRITE Request Commands | a MODE request is issued only after the previous one was answered, and a MODE READ returns the register bits selected by start and size right-justified (zero for a non-existent register) |
| HMC-TX6 | TxErrstat | 1.x | HMC 2.1 Tables 17 .. 22, Valid Field Command Summary | ERRSTAT of a response is zero except for the defined cases: invalid command 0x30, invalid length 0x31, non-existent cube 0x32, poisoned data 0x03 |
| HMC-TX8 | TxTagReuse | 1.x | HMC 2.1 Tagging | a tag is not used in another non-posted request while a request with that tag is outstanding |
| HMC-PH1 | PhyScramble | 1.x | HMC 2.1 Scrambling and Descrambling, Table 6 | the scrambled stream of zero data (PRBS beats, NULL FLITs of the training) on every lane obeys the scrambler polynomial: PRBS31 1 + x-28 + x-31 for protocol 2.x, PRBS15 1 + x-14 + x-15 for 1.x, up to a constant inversion of the lane (polarity) |
| HMC-PH2 | PhySeeds | 1.x | HMC 2.1 Scrambling and Descrambling | the scrambler seeding values vary per lane: no two lanes carry the same scrambler sequence |
| HMC-PH3 | PhyRunLength | 1.x | HMC 2.1 Lane Run Length Limitation | no lane carries a run of 101 or more consecutive identical digits (limit 100 UI), in either direction, at any time |
| HMC-PH4 | PhyTs1 | 1.x | HMC 2.1 Training Sequence, Table 7 | a TS1 character is 1111 0000 LLLL SSSS (bit 0 sent first): lane field 0xC on the highest numbered lane, 0x3 on the lowest, 0x5 on the others (lanes counted as the transmitter numbers them), sequence incrementing by 1 modulo 16 per character (every 1, 2 or 4 characters for the programmed HMC option) |
| HMC-PH5 | PhyOrient | 1.x | HMC 2.1 Lane Reversal, Lane Polarity | the lane reversal and the per-lane polarity found at the first training stay unchanged at every later training until the next power-on reset |
| HMC-TX7 | TxAddr | 1.x | HMC 2.1 Memory Addressing, Tables 9 .. 11 | the vault and bank a cube selects for a request are the ones the address map of the programmed maximum block size and density gives |
