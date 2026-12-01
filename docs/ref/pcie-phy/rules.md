# PCIe PHY lane checker rules (spec mode)

Implemented by `crates/pcievhost/src/specphy/checker.rs` (`RULES`). The checker watches the pins of one direction and decodes them with
its own receiver (its own block assembly, scrambler instances, token / flit state); the only code it shares with the shim are the
primitive tables and codecs that the known-answer tests pin to the specification. Citations are to the PCI Express Base Specification
Revision 6.0 (6.0-1.0-PUB), chapter 4.2 (section, table, page); the rule text is a paraphrase, not spec text.

Every rule has a negative test in `checker.rs` named `neg_<id>` (lower case, `-` becomes `_`; the TS and DLP rules share one test
each): it builds a wire from the specification primitives with exactly that one defect and asserts that the set of reported rule ids is
exactly `{id}`. Positive tests run the shim's own output (every rate, several widths, with and without precoding) through the checker
and assert zero violations.

| id | citation | rule |
|---|---|---|
| PHY-SYNC-01 | 4.2.2.1 p.319 | A block starts with sync header 10b (Data) or 01b (Ordered Set); 00b / 11b are undefined |
| PHY-SYNC-02 | 4.2.2.1 p.320 | All lanes carry the same sync header in the same block time |
| PHY-BLK-01 | 4.2.2.1 p.320-321 | A data stream starts with an EIEOS block (alignment) |
| PHY-BLK-02 | 4.2.2.3 p.439 | SDS follows an EIEOS, a TS or (16.0 GT/s and above) a Control SKP block, never a Data Block |
| PHY-BLK-03 | 4.2.2.1 p.321 | No Data Block before the SDS |
| PHY-EDS-01 | 4.2.2.3.2 p.327 | An Ordered Set block after a Data Block needs an EDS token in the last DW of that Data Block |
| PHY-EDS-02 | 4.2.2.3.2 p.329 | No Data Block directly after an EDS |
| PHY-EDS-03 | Table 4-4 p.322 | The EDS token is in the last DW of a Data Block |
| PHY-TOK-01 | 4.2.2.3.1 p.324 | STP Frame CRC and Frame Parity match the TLP Length |
| PHY-TOK-02 | Table 4-4 p.322 | Token symbols are IDL, SDP, STP, EDB or EDS |
| PHY-TOK-03 | Table 4-4 p.322 | EDB only directly after a TLP |
| PHY-TOK-04 | 4.2.2.3.2 p.329 | TLP Length is 5 DW or more and at most 1151 DW |
| PHY-OS-01 | Tables 4-35..4-37 p.432 | An EIEOS block has the pattern of the data rate |
| PHY-OS-02 | 4.2.2.2 p.325 | An Ordered Set block is a TS1, TS2, SKP, EIOS, EIEOS, FTS or SDS |
| PHY-OS-03 | Table 4-32 p.431 | An EIOS block is 16 x 66h |
| PHY-SDS-01 | Tables 4-41, 4-42 p.439 | An SDS block is E1h then fifteen 55h (87h at 32 GT/s) |
| PHY-SKP-01 | Tables 4-52, 4-53 pp.533-534 | A SKP OS is 8..24 symbols: 1..5 groups of four SKP symbols, then the END group |
| PHY-SKP-02 | 4.2.8.2 p.533 | A Standard SKP OS carries the LFSR of the lane's scrambler |
| PHY-SKP-03 | 4.2.8.2 pp.531-532 | A Standard SKP OS after a Data Block carries the Data Parity (8 GT/s) |
| PHY-SKP-04 | 4.2.8.4 pp.540-541 | SKP Ordered Sets are scheduled at most every 375 blocks |
| PHY-SKP-05 | Table 4-53 p.534 | A Control SKP OS carries a valid Margin CRC and Margin Parity |
| PHY-SKP-06 | 4.2.8.1 p.531 | At 8b/10b a transmitted SKP OS is a COM followed by three SKP Symbols (`Checker8::with_l0_skp`; not on a Retimer's pins or a Loopback Follower's; negative `neg_phy_skp_06_to_08`, SV MAC fault 29) |
| PHY-SKP-07 | 4.2.8.4 p.540 | At 8b/10b (Link not in SRIS) a SKP OS is scheduled every 1180 to 1538 Symbol Times and sent unless a packet or Ordered Set is in progress: none is more than 1538 Symbol Times (plus 3 for the 32-bit word alignment, defined here) after the previous one; counted from the first run of 16 data symbols, electrical idle disarms (SV MAC fault 27) |
| PHY-SKP-08 | 4.2.8.4 p.540, 4.2.8 p.531 | At 8b/10b (Link not in SRIS) SKP OS are not scheduled more often than every 1180 Symbol Times: the n-th is at least (n-1) x 1180 after the first less one maximum-payload packet time (4124 Symbol Times, defined here: 4.2.8 p.531 "the extra time it may take to schedule a SKP Ordered Set if the latter falls immediately after a maximum payload sized packet") (SV MAC fault 28) |
| PHY-TS-01 | Table 4-25 p.415 | TS1 symbols 6, 7, 8, 9[6:0] have even parity with symbol 9 bit 7 |
| PHY-TS-02 | Tables 4-25, 4-26 pp.412-420 | TS1/TS2 identifier symbols and DC Balance Symbols are well formed |
| PHY-TS-03 | Table 4-25 p.416 | A TS1 with Equalization Control 01b has Reject Coefficient Values clear (it is only set in the phases that answer a request) |
| PHY-TS-04 | Table 4-25 p.415, 4.2.2.5 p.337 | Transmitter Precoding On (TS1 symbol 7 bit 6) is clear below 32.0 GT/s |
| PHY-TS-05 | Table 4-25 p.415 | Retimer Equalization Extend (TS1 symbol 7 bit 7) is clear at 8.0 GT/s |
| PHY-EQ-01 | 4.2.7.4.2 pp.490-502 | Equalization Control steps 00b, 01b, 10b, 11b, 00b: a TS1 stream never skips a phase or goes back |
| PHY-SDS-02 | 4.2.7.4.5 p.512 | At 16.0 GT/s and above (non-flit) the SDS directly follows a Control SKP OS |
| PHY-EI-01 | 4.2.5.3 p.433, 4.2.7.4.3 p.502 | A Data Stream or training sequence ends with an EIOS before the lane goes to electrical idle |
| PHY6-OS-01 | Table 4-38 p.432 | An EIEOS at 64 GT/s is 8 x 00h then 8 x FFh |
| PHY6-OS-02 | Table 4-43 p.439-440 | The SDS at 64 GT/s is B1h C6h C6h C6h repeated, sent twice back to back |
| PHY6-SKP-01 | 4.2.3.4.5 p.391 | A Control SKP OS follows the SDS sequence |
| PHY6-SKP-02 | 4.2.3.4.5 Table 4-21 p.392 | OS insertion interval of Table 4-21 is not exceeded |
| PHY6-SKP-03 | Table 4-54 p.536 | A 1b/1b Control SKP OS: 24 B F0 0F pattern, SKP_END, 8 B payload |
| PHY6-FLT-01 | 4.2.3.4.3 pp.384-385 | The flit 8-byte CRC is valid after FEC correction |
| PHY6-FLT-02 | 4.2.3.4.4 pp.385-387 | No FEC group reports an uncorrectable pattern |
| PHY6-DLP-01 | Table 4-16 p.360 | An IDLE flit has all-zero DLP0/DLP1 (usage 00b, sequence number 0, replay command 00b) |
| PHY6-DLP-02 | Table 4-16 p.360 | A Payload flit with Replay Command 00b has a non-zero Flit Sequence Number |
| PHY6-DLP-03 | Table 4-17 p.360 | Flit Usage 10b / 11b is reserved |
| PHY6-DLP-04 | Table 4-16 p.360 | No IDLE flit after the first valid non-IDLE flit |
| PHY6-SKP-04 | Table 4-55 p.539, Fig 4-57 p.537 | The PHY Payload of a Control SKP OS repeats its header bits (type, port, retimer parities) in all four 16-bit groups and carries the 24-bit payload twice |
| PHY6-SKP-05 | Table 4-55 p.539, Fig 4-58 p.538 | A LFSR PHY Payload carries the lane's LFSR[22:0] and its even parity |
| PHY6-SKP-06 | Table 4-55 p.539 | The Port Parity bit is the even parity of the data bits sent on the lane since the previous SKP OS (the retimer parity bits copy it when no retimer is present) |
| PHY6-TS-01 | 4.2.5.1 p.426 | A 1b/1b TS0 / TS1 / TS2 repeats symbols 0..6 in symbols 8..14 |
| PHY6-TS-02 | Tables 4-28, 4-29 pp.425-426 | TS symbol 7 (15) is the byte-level even parity of symbols 0..6 (8..14) unless it is a DC Balance Symbol |
| PHY6-TS-03 | 4.2.3.1.2 p.343 | The scrambled symbols of a TS0 use only the NRZ levels 0 and 3 (units 00b and 10b) |
| PHY6-EQ-01 | Table 4-51 p.489 | At 64.0 GT/s Equalization Control 01b is carried by TS0, not TS1 (phases 0 and 1 use TS0) |
| PHY6-EQ-02 | 4.2.7.4.2 pp.490-502 | Equalization Control steps 00b, 01b, 10b, 11b, 00b across the TS0 / TS1 of one lane at 64.0 GT/s |
| PHY-WID-01 | 6.0 4.2.5.11 p.441; Base 5.0 4.2.4.11 p.310 | A Link is x1, x2, x4, x8 or x16 wide; x12 (and x32) exist only in Base 5.0 and earlier, so a x12 wire is flagged unless the checker was told it checks a pre-6.0 Link (`allow_x12`; the 64 GT/s checker takes widths 1, 2, 4, 8, 16 only) |
| PHY6-EI-01 | 4.2.5.3 p.433 | The 1b/1b stream ends with an EIOS before electrical idle |
| PHY-LBK-01 | 4.2.7.10.1 p.524, Table 4-25 p.414 | A TS1 sent in Loopback.Entry has the Loopback bit (symbol 5 bit 2) asserted |
| PHY-LBK-02 | 4.2.7.10.1 pp.522-523 | A Loopback Lead that is about to change the data rate sends 16 consecutive TS1 (Loopback bit asserted) before the EIOS that starts the electrical idle |
| PHY-LBK-03 | 4.2.7.10.2 p.527, 4.2.7.10.3 p.528 | A Loopback Lead sends no EIOS as data in Loopback.Active; at Loopback.Exit it sends eight consecutive EIOS (a Port that supports more than 2.5 GT/s) |
| PHY-LBK-04 | 4.2.7.10.1 pp.522-523, 4.2.7.10.3 p.528 | After the EIOS of a Loopback Lead's rate change the Lane stays in electrical idle for 1 ms, after the eight EIOS of Loopback.Exit for 2 ms |
| PHY-LBK-05 | 4.2.7.10.1 pp.522-524 | A Loopback Lead directed to the Lane under test procedure sends the 16 consecutive TS1 before the EIOSQ of its rate change to 32.0 / 64.0 GT/s with Enhanced Link Behavior Control 01b (rule active when the Lane under test is lane 0: the lane checkers decode the training sets of lane 0) |
| PHY-LBK-06 | 4.2.7.10.1 p.524 | The TS1 sent in a Loopback.Entry entered from Recovery.Equalization have the Equalization Control field 00b |
| PHY-LBK-07 | 4.2.7.10.2 p.527, 4.2.7.10.1 p.525 | A Loopback Follower that entered Loopback.Active from Recovery.Equalization (Lane under test procedure) with transmit_modified_compliance_pattern_in_loopback = 0b keeps the Lanes that are not under test in Electrical Idle (checked on the Follower's pins by `trainnode.rs`; negative `neg_phy_lbk_07_modified_compliance_pattern_that_was_not_asked_for`) |
| PHY-LBK-08 | 4.2.7.10.2 p.527, 4.2.7.10.1 p.525 | With transmit_modified_compliance_pattern_in_loopback = 1b (set when the Lead's TS1 carried the Transmit Modified Compliance Pattern in Loopback bit) those Lanes transmit the Modified Compliance Pattern and are not idle; the pattern itself is checked by `PHY-CMP-03..08` / `PHY6-CMP-01` (negative `neg_phy_lbk_08_idle_although_the_pattern_was_asked_for`) |
| PHY-CMP-01 | 4.2.11 pp.545-546 | Blocks 1..3 of the 128b/130b Compliance Pattern (64 ones and 64 zeros; the two lane / preset tables by Lane number modulo 8) and their sync header 01b |
| PHY-CMP-02 | 4.2.11 p.545 | Symbol 7 of blocks 2 and 3 of the Compliance Pattern is {P, ~P} with the same preset 0..10 in both blocks |
| PHY-CMP-03 | 4.2.11 p.546, 4.2.12 p.547 | The block sequence of the 128b/130b Compliance Pattern (36 blocks, 37 at 32.0 GT/s: three blocks, an EIEOSQ, 32 Data Blocks) and Modified Compliance Pattern (EIEOSQ, 256 Data Blocks, 255 x SKP OS + 256 Data Blocks) |
| PHY-CMP-04 | 4.2.11 p.546 | The Data Blocks of a compliance pattern carry the scrambler output of idle (00h) Symbols, the LFSR initialised by the EIEOS |
| PHY-CMP-05 | 4.2.12 p.547, Table 4-52 p.533 | A SKP OS of the Modified Compliance Pattern is SKP symbols, SKP_END, then AAh, Error_Status, ~Error_Status |
| PHY-CMP-06 | 4.2.13 p.548 | The Jitter Measurement Pattern on a Lane is Ordered Set blocks of 16 Symbols 55h |
| PHY-CMP-07 | 4.2.9 pp.542-543, 4.2.10 pp.543-544 | The 8b/10b Compliance and Modified Compliance Pattern: K28.5 D21.5 K28.5 D10.2 (ERR ERR K28.5 K28.5), every eighth Lane delayed in its slot |
| PHY-CMP-08 | 4.2.10 p.543 | The two error status Symbols of a Modified Compliance Sequence are identical |
| PHY6-CMP-01 | 4.2.14 pp.548-549, 4.2.15 p.549 | The 1b/1b Compliance Pattern (137 blocks: level 3, level 0, two toggle blocks, the two per-lane blocks, EIEOS, 64 idle blocks, level 2, level 1, 64 idle blocks) and Modified Compliance Pattern (EIEOS, 256 idle blocks, 255 x SKP OS + 256 idle blocks) |
| PHY6-CMP-02 | 4.2.16 p.549, 4.2.17 p.550 | The Jitter Measurement Pattern (52 UI) and the High / Low Swing Toggle Pattern on the Lanes they are on |
| PHY-RT-01 | Table 4-26 pp.419-420 | Retimer Present / Two Retimers Present (TS2 symbol 5 bits 4, 5) are reserved at 8.0 GT/s and above and clear |
| PHY-RT-02 | 4.2.5.1 p.410, 4.3.7.2 p.588 | Retimer Equalization Extend (TS1 symbol 7 bit 7) is clear in the TS1 of a Downstream or Upstream Port at 16.0 GT/s and above: only a Retimer sets it |
| PHY-RT-03 | 4.3.6.7 p.578, Table 4-26 p.419 | A Retimer's TS2 at 2.5 GT/s has Retimer Present set, and Two Retimers Present only together with it |
| PHY-RT-04 | Table 4-26 p.419, 4.3.6.7 p.578 | The TS2 of a Downstream or Upstream Port at 2.5 GT/s has Retimer Present and Two Retimers Present clear: only a Retimer sets them |
| PHY6-L0P-01 | 4.2.6.7 p.447, 4.2.3.4.5 p.391 | L0p down-size: the lanes being turned off, a contiguous set at the top of the Link, send an EIOS in place of the SKP OS that the other lanes send in the same block time |
| PHY6-L0P-02 | 4.2.6.7 pp.445-447 | L0p widths are x1, x2, x4, x8, x16 and at least one lane stays active in each direction |
| PHY6-L0P-03 | 4.2.6.7 pp.445-446 | A lane turned off is in electrical idle (not driven with silent symbols) until it is activated again |
| PHY6-L0P-04 | 4.2.6.7 p.446, Table 8-7 | A lane that goes to electrical idle for L0p stays idle for at least TTX-IDLE-MIN (20 ns) |
| PHY6-L0P-05 | 4.2.6.7 p.447 | A lane being activated sends an EIEOS, then TS1, then TS2 (never TS1 after TS2), then the SDS, with its SKP OS in step with the active lanes |
| PHY6-L0P-06 | 4.2.6.7 p.447, 4.2.3.4.5 p.391 | The SDS of the lanes being activated is immediately followed by the SKP OS across the wider Link; the wider Link is x2, x4, x8 or x16 |
| PHY6-L0P-10 | 4.2.3.2 pp.349-350, 4.2.6.7 p.447 | 1b/1b L0p down-size: the lanes that send an EIOS where the others send the 40-symbol Control SKP OS are a contiguous set at the top of the Link, the others all send the SKP OS (`Checker64`; negative `crates/pcievhost/tests/l0p64.rs`) |
| PHY6-L0P-11 | 4.2.5.3 p.433, Table 4-33 | The EIOS a lane being turned off sends at 64.0 GT/s is the 16-symbol 1b/1b EIOS (symbols 0Fh F0h repeated) |
| PHY6-L0P-12 | 4.2.6.7 p.447, Table 4-43 | 1b/1b: the SDS of a lane being activated is the pair of Table 4-43 (two back-to-back 16-symbol sets) and is followed by nothing but the Control SKP OS |
| PHY6-L0P-07 | 4.2.6.7 p.447 | Both directions (`l0plink.rs`, from the two lane checkers' activation logs): the Port that did not request the L0p up-size starts a lane being activated only after the requester's lane left electrical idle |
| PHY6-L0P-08 | 4.2.6.7 p.447 | Both directions: a lane being activated sends TS2 only after eight consecutive TS1 or TS2 were received on it |
| PHY6-L0P-09 | 4.2.6.7 p.447 | Both directions: a lane being activated sends the SDS only after eight consecutive TS2 were received on it and sixteen TS2 were sent after the first TS2 was received |
| PHY6-TS-04 | Table 4-28 p.425 | A 1b/1b TS1 / TS2 Data Rate Identifier (symbol 5) has bit 0 clear and a defined Supported Link Speeds encoding |
| PHY6-TS-05 | Table 4-28 p.425 | A 1b/1b TS1 / TS2 Training Control (symbol 6) is one of the defined codes 0000b, 0001b, 0010b, 0100b, 0101b, 0110b, 1000b, 1100b with bits 7:4 clear |
| PHY6-TS-06 | Table 4-28 pp.423-424, 4.2.7.4.4 p.503 | Symbol 1 of a 1b/1b TS2 is PAD (F7h) or Equalization Byte 0 with the reserved bits 2:0 clear |
| PHY-RTF-01 | 4.3.6.7 p.577 | Retimer Forwarding mode: a forwarded training set differs from the received one only in the fields 4.3.6.7 lists (`retfwd.rs`, the forwarding checker: it compares what a Retimer received with what it sent) |
| PHY-RTF-02 | 4.3.6.7 p.577 | FS and LF of a forwarded TS1 (EC 01b) are the Retimer's |
| PHY-RTF-03 | 4.3.6.7 p.577 | Transmitter Preset and Pre-Cursor / Cursor / Post-Cursor of a forwarded TS1 (EC 00b) are the Retimer Transmitter's current setting |
| PHY-RTF-04 | 4.3.6.7 p.578 | The Data Rate Identifier of a forwarded set names only rates that were received and the Retimer supports; Flit Mode only if supported |
| PHY-RTF-05 | 4.3.6.7 p.578 | At 2.5 GT/s the Retimer sets Retimer Present in every forwarded TS2 |
| PHY-RTF-06 | 4.3.6.7 p.578 | A Retimer that supports 16.0 GT/s sets Two Retimers Present when the received TS2 had Retimer Present set |
| PHY-RTF-07 | 4.3.6.7 pp.578-579 | The Loopback bit of a forwarded training set is clear (Follower Loopback in Execution mode) |
| PHY-RTF-08 | 4.3.6.7 p.579 | Enhanced Link Behavior Control of a forwarded set at 2.5 GT/s is what the Retimer supports and the set requested (32.0 GT/s and above) |
| PHY-RTF-09 | 4.3.6.7 p.577, Table 4-25 | The Parity bit of a forwarded 128b/130b TS1 is the even parity of its own symbols 6..9 |
| PHY-RTF-10 | 4.3.6.7 p.578 | A SKP Ordered Set is lengthened or shortened by one step of its coding (one SKP Symbol, four, eight bytes) and by the same on all Lanes |
| PHY-RTF-12 | 4.3.6.5 pp.573-574, 4.2.6.7 p.447 | A Retimer forwards an EIOS on the lanes the rules name: its own lane while forwarding training sets and in the L0p down-size slot, every forwarding lane for other non-training sets (the L0p exception to "an EIOS on any Lane idles all Lanes") |
| PHY-RTF-11 | 4.3.6.7 p.577 | The Transmitter Preset of an EQ TS2 is not modified in the Upstream direction |
| PHY-RTF-13 | 4.3.6.7 p.578, 4.2.8.2 p.534 | A Retimer forwarding a Control SKP OS at 16.0 GT/s or above overwrites the First (Retimer Present was clear in the 2.5 GT/s TS2) or Second Retimer Data Parity bit (symbol 4N+1 bit 6 / 5) with the even parity of the Data Block payload bits it received since the last Control SKP OS (initialised by SDS, a rate change and a Control SKP OS, not a Standard SKP OS), and no other bit ; at 64.0 GT/s the same for the Retimer 1 / Retimer 2 Parity bit of the PHY Payload of the 1b/1b Control SKP OS (Table 4-55: bit 2 / 3 of the four replicated header nibbles; `retfwd::check_ctl_skp_1b`, `FwdLanes::new_1b`, the Link without precoding, defined here) |
| PHY-RTF-14 | 4.3.1 p.565, 4.3.6.5 p.573, 4.2.5.12 pp.441-442 | The symbols a Retimer forwards are de-skewed when more than one Lane forwards (also a Lane that joins later: upconfigure, L0p up-size): the markers of 4.2.5.12 (COM at 8b/10b; EIEOS, SDS, SKP block at 128b/130b; EIEOS, SDS, Control SKP OS at 1b/1b) leave every forwarding Lane in the same Symbol Time, for an input skew up to LRX-SKEW of Table 8-11 (20, 8, 6, 5, 5, 5 ns = 5, 4, 6, 10, 20, 40 Symbol Times at 2.5 .. 64.0 GT/s); a Lane with more skew is not forwarded (`retfwd::Deskew` in `FwdLanes::with_deskew`, checker `retfwd::check_deskew`, negative `negative_phy_rtf_14`, joiner test `a_lane_that_joins_later_is_aligned_with_the_forwarding_lanes`, 8b/10b link test `trainnode::tests::skewed_lanes_train_through_a_deskewing_retimer_on_the_pins`) |
| PHY-RTF-15 | 4.3.8.1 p.592, 4.3.8.2 p.592 Table 4-66 | Retimer latency in Forwarding mode with the Link in L0 (from the last bit of a Symbol at the input pins of one Pseudo Port to the equivalent bit on the output pins of the other) is less than 32, 32, 64, 128, 256, 512 Symbol Times at 2.5 .. 64.0 GT/s (not SRIS): `retfwd::measure_latency` on the pins of a forwarder, `check_latency`, negative `negative_phy_rtf_15` (40 / 32 Symbol Times at 2.5 GT/s, 128 at 16.0 GT/s); the slot-level Retimer LTSSM on the pins (`retltssm`, idle exit and SKP OS of L0, every rate, both directions) and the Flit Mode data path (`pcie-flit-phy` `retimer_latency.rs`, every width, negative with the framing not lined up) |
| PHY-RTF-16 | 4.3.8.2 p.593 Table 4-67 | With SRIS the latency is less than the limit of Table 4-67 for the Max_Payload_Size the Retimer is programmed to: 34, 36, 39, 46, 59, 86 Symbol Times at 2.5 / 5.0 GT/s, 66 .. 118 at 8.0, 130 .. 182 at 16.0, 258 .. 310 at 32.0 / 64.0 GT/s for 128 .. 4096 bytes (each is Table 4-66 plus the Equation 4-3 elastic store, 2 x (MPS + 28) / 154 at x1; negative `negative_phy_rtf_16`) |

Scope: 8.0 / 16.0 / 32.0 GT/s rules are `PHY-*`, 64.0 GT/s flit-mode rules are `PHY6-*`. Not covered (gaps): the 8b/10b training sets, Modified TS at
the lane level, retimer parity, Loopback / Compliance patterns.
| PHY-RTX-01 | 4.3.6 p.569 | A Retimer enters Execution mode Link Equalization only after the Upstream Pseudo Port received two consecutive TS1 (EC = 10b) (`retltssm.rs`: the Retimer's own log, checked by `retltssm::check`) |
| PHY-RTX-02 | 4.3.7.2.1.2 p.588, 4.3.7.2.2.5 p.590 | At 16.0 GT/s and above the Downstream Pseudo Port sends Retimer Equalization Extend = 1 in its TS1 while the Upstream Pseudo Port is in Phase 2 Active, the Upstream Pseudo Port while the Downstream Pseudo Port is in Phase 3 Active, and 0 otherwise |
| PHY-RTX-03 | 4.3.7.2.2.4 p.590 | The Upstream Pseudo Port leaves Phase 2 (Passive) for Phase 3 only when the Downstream Pseudo Port has completed (8.0 GT/s) / started (16.0 GT/s and above) Phase 3 Active |
| PHY-RTX-04 | 4.3.7.2.1.4 p.589, 4.3.7.2.2.5 p.590 | The Downstream Pseudo Port stays in Phase 3 (Passive) and both Pseudo Ports go to Forwarding mode when the Upstream Pseudo Port exits Phase 3 |
| PHY-RTX-05 | 4.3.7.2.1.2-3 pp.588-589, 4.3.7.2.2.3 and 4.3.7.2.2.5 pp.589-590 | A Pseudo Port times out after 32 ms (Downstream: Phase 2; Upstream: Phase 3) or after 2.5 ms at 8.0 GT/s / 22 ms above (Downstream: Phase 3 Active; Upstream: Phase 2 Active), tolerance -0 / +4 ms, +0.1 ms, +1.0 ms; milliseconds are the model's scaled ones (`MS` slots, defined here) |
| PHY-RTX-06 | 4.3.7.2.3 p.590 | Force Timeout: both Pseudo Ports send the Electrical Idle Exit pattern for at least 1.0 ms (real time) before the EIOSQ |
| PHY-RTX-07 | 4.3.7.2.3 p.590 | Force Timeout: when a Receiver of a Pseudo Port receives an EIOS or infers Electrical Idle, the Transmitters of all Lanes of the opposite Pseudo Port send an EIOSQ and go to Electrical Idle |
| PHY-RTX-08 | 4.3.7.2.3 p.590 | Force Timeout: both Transmitters are in Electrical Idle for at least 6 us before data is forwarded |
| PHY-RTX-09 | 4.3.7.2.3 p.590, 4.3.3 pp.567-568 | Force Timeout: RT_next_data_rate becomes RT_error_data_rate (2.5 GT/s after the 48 ms timeout) and RT_error_data_rate becomes 2.5 GT/s |
| PHY-RTX-10 | 4.3.7.3 p.591, 4.3.7.3.1-2 p.591 | Execution mode Follower Loopback: the Pseudo Port that is not the Loopback Follower keeps its Transmitter in Electrical Idle and ignores its Receivers |
| PHY-RTX-11 | 4.3.7.3.3 pp.591-592 | Follower Loopback.Exit: the data rate is 2.5 GT/s and both Pseudo Ports are placed in Forwarding mode (instead of the Lead's and Follower's next state Detect) |
| PHY-RTX-12 | 4.3.6 p.569 | A Retimer configured for Execution mode Follower Loopback enters it after two consecutive TS1 or TS2 with the Loopback bit on any Lane of either Pseudo Port |
| PHY-RTX-13 | 4.3.7.1.1 p.586 | CompLoadBoard.Entry: both Pseudo Ports in Electrical Idle at 2.5 GT/s, Receiver Detection on Pseudo Port B; no Receiver on any Lane: next state CompLoadBoard.Exit, otherwise CompLoadBoard.Pattern |
| PHY-RTX-14 | 4.3.7.1.2 pp.586-587 | CompLoadBoard.Pattern: Pseudo Port B sends the Compliance Pattern setting of the entry (each entry advances it; not Setting #1; not #26 and later once a TS1 or TS2 was received), with more than 1 ms and at most 2 ms of Electrical Idle before a data rate change |
| PHY-RTX-15 | 4.3.7.1.3 p.587 | CompLoadBoard.Exit: Pseudo Port A sends the Electrical Idle Exit pattern for 1 ms then idles; Pseudo Port B sends eight EIOS if it was above 2.5 GT/s, idles at least 1.0 ms and goes to 2.5 GT/s; both are placed in Forwarding mode |
| PHY-RTX-16 | 4.3.5 p.568 | Switching between Forwarding and Execution mode, 16 .. 64 TS1 are transmitted by a Pseudo Port between the last EIEOS of the previous mode and the first EIEOS of the new mode (`retltssm::check_switch` on the Retimer's transmit tape; negative `negative_phy_rtx_16`, fault `NoTs1Gap`) |
| PHY-RTX-17 | 4.3.5 p.568, 4.2.8.4 | Switching to and from Execution mode Link Equalization a Transmitter does not send two SKP Ordered Sets in a row (`retltssm::check_skp` on `NodeStats::skp_in_row`; negative `negative_phy_rtx_17`, fault `DoubleSkp`) |
| PHY-RTX-18 | 4.3.7.2.3 p.590 | Force Timeout with no EIOS and no inferred Electrical Idle on any Receiver ends only after the 48 ms timeout, with RT_next_data_rate = RT_error_data_rate = 2.5 GT/s (negative `negative_phy_rtx_18`; both 48 ms tests run in `cargo test` with `RtCfg::ft_time_compression` = 100: the Force Timeout clock runs 100 times faster, the limit and the reported time are the real 48 ms) |
| PHY-RTX-19 | 4.3.7.1.2 p.587 | Every consecutive entry into CompLoadBoard advances the Compliance Pattern: Pseudo Port B sends the next setting of Table 4-49 up to the Retimer's rate (#2, #3, #4 ... without #1, and without #26 and later once a TS1 or TS2 was received), round again after the last (`retltssm::check`, fault `ClNoAdvance`; run `comp_load_board_is_entered_again_and_advances_the_pattern_each_time`: three entries, the 100 MHz signal of the compliance load board on Lane 0 ends each) |
| PHY-RTX-20 | 4.3.7.1.3 p.587 | CompLoadBoard.Exit: Pseudo Port A sends the Electrical Idle Exit pattern on the Lane(s) where Pseudo Port B detected the Electrical Idle exit (the 100 MHz signal of the load board, 4.2.7.2.2 p.460), not on the others (`Ltssm::rx_idle_mask`, fault `ClExitAllLanes`) |
| PHY-RTX-21 | 4.3.6 p.569 | A Retimer enters CompLoadBoard behind an EIOS (the Port attached to Pseudo Port A changed the data rate for its Compliance Pattern) only when the Electrical Idle after the EIOS lasted less than 5 ms (crafted log: the model's Link partner idles 1.5 ms) |
