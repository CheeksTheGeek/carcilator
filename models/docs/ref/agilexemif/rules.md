<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Agilex 5 / Agilex 7 M-Series EMIF user-port rules (generated from crates/agilex-emif/src/rules.rs)

Kind D = the shell must behave so; M = an obligation on the AXI master (the shell's behaviour on a violation is "defined here"). "defined here" = the guide gives no limit (AMBA AXI4 IHI0022 followed).
Version history: UG-817467 (Agilex 5) and UG-772538 (M-Series, 2024.04.01) are the only revisions on disk, every rule is dated by them.

## Agilex 5 (UG-817467)

| id | kind | clause | limit | rule |
|---|---|---|---|---|
| AGX5-CAL-1 | D | Table 40 (s0_axi4_reset_n), 4.1.3 | reset_n low | no channel ready (awready, wready, arready) while the reset output says calibration is incomplete; the controllers are "ready for use" only when it is high (defined here: the guide names no ready behaviour) |
| AGX5-BURST-1 | D | Table 42 (awburst, arburst) + AXI4 A3.4.1 (defined here) | reserved burst types | a burst with a reserved burst type is not executed (no memory access) and is answered SLVERR on every read beat / the write response (defined here: the guide says only "Reserved") |
| AGX5-FIXED-1 | D | Table 42 (awburst; the guide is silent, AXI4 A3.4.1 FIXED) | FIXED | a FIXED read burst returns the data of one address on every beat (defined here: the Agilex 5 guide does not restrict the burst types) |
| AGX5-WRAP-1 | D | Table 42 (awburst; AXI4 A3.4.1 WRAP, defined here) | WRAP | a WRAP read burst walks the addresses of its wrap container, from the start address round to the container's lowest address |
| AGX5-ID-1 | D | Table 42 (bid, rid); Table 12 (ARID/AWID up to 7 bits) | bid / rid of a request | bid carries the awid of a write burst and rid the arid of a read burst: a response ID that no outstanding burst has is a violation |
| AGX5-LAST-1 | D | Table 42 (rlast) | beat awlen+1 | rlast is high on the last beat of a read burst (the arlen+1'th) and only there |
| AGX5-WRESP-1 | D | Table 42 (bvalid, bresp); AXI4 A3.3.1 | one B per burst | exactly one write response per write burst, never before the burst's last W beat and its address have both been accepted |
| AGX5-ORD-1 | D | Table 42; AXI4 A5.3.1 (same-ID ordering; the guide says the controller reorders commands) | same ID | read bursts with the same ARID are answered in the order their addresses were accepted (the controller may reorder internally) |
| AGX5-HOLD-1 | D | AXI4 A3.2.1 (handshake) | valid held until ready | bvalid / rvalid, once asserted, stay asserted with stable payload until bready / rready (defined here: the guide gives no handshake text) |
| AGX5-STRB-1 | D | Table 42 (wstrb) | strobe 0 | a byte lane whose strobe is 0 leaves the memory byte unchanged |
| AGX5-DATA-1 | D | Table 42 (rdata, wdata) | none | read data is what the last write left at the address |
| AGX5-RESP-1 | D | Table 42 (bresp, rresp; AXI4 A3.4.4, defined here) | OKAY | every write response and read beat of a burst that is neither reserved nor exclusive is OKAY (defined here: the shell has no SLVERR / DECERR source apart from the reserved bursts) |
| AGX5-ALIGN-1 | M | Table 13 (AWADDR/ARADDR for aligned access: 32n on a 256-bit port); text below Table 13 | address multiple of 32 | ARADDR / AWADDR is a multiple of the data bus width in bytes (32); an unaligned access "might result in a data error" (the shell executes it with AXI4 lane semantics, defined here) |
| AGX5-NARROW-1 | M | Table 12 (narrow read transfer); text at 'Narrow Read Transfer Support' | arsize 5 | on a configuration without narrow read transfer support (lockstep, and the two listed OPNs) a read is full width: arsize = 5 on a 256-bit port |
| AGX5-BTYPE-1 | M | Table 42 (awburst; AXI4 A3.4.1: 'b11 reserved, defined here) | reserved burst types | the master does not drive a reserved burst type (Agilex 5: 'b11; M-Series: 'b00 and 'b11) |
| AGX5-WLAST-1 | M | Table 42 (wlast); AXI4 A3.4.1 | beat awlen+1 | wlast is high on the last W beat of a burst (the awlen+1'th) and only there |
| AGX5-4K-1 | M | Table 42 (awaddr, awlen, awsize); AXI4 A3.4.1 (defined here) | 4 KB | an INCR burst does not cross a 4 KB boundary |
| AGX5-WRAPLEN-1 | M | Table 42 (awburst); AXI4 A3.4.1 (defined here) | 2, 4, 8, 16 beats | a WRAP burst has 2, 4, 8 or 16 beats and a start address aligned to the transfer size |
| AGX5-SIZE-1 | M | Table 42 (awsize; AXI4 A3.4.1: not wider than the 256-bit data bus, defined here) | arsize / awsize | Agilex 5: a transfer size of at most 5 (32 bytes); M-Series: exactly 5 on a 256-bit AXI port |
| AGX5-HSK-1 | M | AXI4 A3.2.1 (handshake) | valid held until ready | once awvalid / wvalid / arvalid is asserted it stays asserted with stable payload until its ready (defined here: the guides give no handshake text) |

20 rules.

## Agilex 7 M-Series (UG-772538)

| id | kind | clause | limit | rule |
|---|---|---|---|---|
| AGX7M-CAL-1 | D | usr_rst_n (Table 30) | reset_n low | no channel ready (awready, wready, arready) while the reset output says calibration is incomplete; the controllers are "ready for use" only when it is high (defined here: the guide names no ready behaviour) |
| AGX7M-BURST-1 | D | Table 31 (awburst, arburst: 'b00 Reserved (FIXED is not supported), 'b11 Reserved) | reserved burst types | a burst with a reserved burst type is not executed (no memory access) and is answered SLVERR on every read beat / the write response (defined here: the guide says only "Reserved") |
| AGX7M-WRAP-1 | D | Table 31 ('b10 = WRAP) | WRAP | a WRAP read burst walks the addresses of its wrap container, from the start address round to the container's lowest address |
| AGX7M-ID-1 | D | Table 31 (bid, rid) | bid / rid of a request | bid carries the awid of a write burst and rid the arid of a read burst: a response ID that no outstanding burst has is a violation |
| AGX7M-LAST-1 | D | Table 31 (rlast: the last transfer in a read burst) | beat awlen+1 | rlast is high on the last beat of a read burst (the arlen+1'th) and only there |
| AGX7M-WRESP-1 | D | Table 31 (bresp: "A response is sent for the entire burst") | one B per burst | exactly one write response per write burst, never before the burst's last W beat and its address have both been accepted |
| AGX7M-ORD-1 | D | Table 31; AXI4 A5.3.1 | same ID | read bursts with the same ARID are answered in the order their addresses were accepted (the controller may reorder internally) |
| AGX7M-HOLD-1 | D | AXI4 A3.2.1 (handshake) | valid held until ready | bvalid / rvalid, once asserted, stay asserted with stable payload until bready / rready (defined here: the guide gives no handshake text) |
| AGX7M-STRB-1 | D | Table 31 (wstrb) | strobe 0 | a byte lane whose strobe is 0 leaves the memory byte unchanged |
| AGX7M-DATA-1 | D | Table 31 (rdata, wdata) | none | read data is what the last write left at the address |
| AGX7M-RESP-1 | D | Table 31 (bresp, rresp: OKAY = successfully processed) | OKAY | every write response and read beat of a burst that is neither reserved nor exclusive is OKAY (defined here: the shell has no SLVERR / DECERR source apart from the reserved bursts) |
| AGX7M-EXCL-1 | D | Table 31 (awlock, arlock, bresp, rresp: EXOKAY) | exclusive pair | an exclusive read is answered EXOKAY; an exclusive write is answered EXOKAY if the exclusive monitor of its ID still covers its address (nothing wrote the range since) and OKAY otherwise (AXI4 A7.2, defined here) |
| AGX7M-EXCL-2 | D | Table 31 (bresp OKAY: "exclusive write command was not processed as exclusive"); AXI4 A7.2.4 | failed exclusive | an exclusive write that fails (OKAY) does not update memory (the guide does not say; AXI4 A7.2.4: "the write must not update memory"; defined here) |
| AGX7M-BTYPE-1 | M | Table 31 (awburst, arburst: 'b00 Reserved (FIXED is not supported), 'b11 Reserved) | reserved burst types | the master does not drive a reserved burst type (Agilex 5: 'b11; M-Series: 'b00 and 'b11) |
| AGX7M-WLAST-1 | M | Table 31 (wlast: the last transfer in a write burst) | beat awlen+1 | wlast is high on the last W beat of a burst (the awlen+1'th) and only there |
| AGX7M-4K-1 | M | Table 31 (awaddr, awlen, awsize); AXI4 A3.4.1 (defined here) | 4 KB | an INCR burst does not cross a 4 KB boundary |
| AGX7M-WRAPLEN-1 | M | Table 31 (awburst, awlen); AXI4 A3.4.1 (defined here) | 2, 4, 8, 16 beats | a WRAP burst has 2, 4, 8 or 16 beats and a start address aligned to the transfer size |
| AGX7M-SIZE-1 | M | Table 31 (awsize, arsize: 5 (32 bytes) on a 256-bit port) | arsize / awsize | Agilex 5: a transfer size of at most 5 (32 bytes); M-Series: exactly 5 on a 256-bit AXI port |
| AGX7M-QOS-1 | M | Table 31 (awqos, arqos: priority values 0 to 3) | 0..3 | the QoS value is 0 to 3 |
| AGX7M-USER-1 | M | Table 31 (awuser [13:2], aruser [13:1]: "Drive 0") | unused user bits | the unused address user bits are driven 0 (awuser[13:2], aruser[13:1]; awuser[0] auto-precharge and awuser[1] ALLSTRB are hints, aruser[0] auto-precharge) |
| AGX7M-HSK-1 | M | AXI4 A3.2.1 (handshake) | valid held until ready | once awvalid / wvalid / arvalid is asserted it stays asserted with stable payload until its ready (defined here: the guides give no handshake text) |

21 rules.

## Agilex 7 F-Series / I-Series (UG-683216), DDR4, Avalon-MM `ctrl_amm` (generated from crates/agilex-emif/src/avl_rules.rs)

Kind D = the shell must behave so; M = an obligation on the Avalon-MM master (what the shell does then is "defined here", see avl_front.rs). AVL = Avalon Interface Specifications MNL-AVABUSREF-683091 (2025.09.03).
Version history: UG-683216 revision 2025.01.30 is the only revision on disk; its revision history dates the change of the `amm_ready` description to 2024.11.28 (the `since` column).

| id | kind | since | clause | limit | rule |
|---|---|---|---|---|---|
| AGX7FI-CAL-1 | D | 2024.11.28 | Table 28 (amm_ready: "asserted when the controller can accept commands"), Table 21 (local_cal_success), section 3.5 'User-requested Reset' ("user logic must check ... local_cal_success, local_cal_fail, and amm_ready"); defined here: not ready before calibration | local_cal_success low | amm_ready is low while local_cal_success is low |
| AGX7FI-CAL-2 | D | 2025.01.30 | Table 21 (local_cal_success: calibration was successful; local_cal_fail: calibration failed); defined here: the two are exclusive | success and fail | local_cal_success and local_cal_fail are never both high |
| AGX7FI-EARLY-1 | D | 2025.01.30 | Table 29 (amm_early_ready: "1-cycle early version of Wait-request"); polarity follows the port name (a ready, not a wait-request: guide inconsistency), defined here | one cycle | amm_early_ready in cycle t equals amm_ready in cycle t+1 |
| AGX7FI-RVAL-1 | D | 2025.01.30 | Table 28 (amm_readdatavalid); AVL 3.2 and 3.5.5.2 (a read burst of burstcount n gets readdatavalid n times, at least one cycle after acceptance) | n pulses, latency >= 1 | readdatavalid is high exactly burstcount times per accepted read, never in the cycle the read is accepted nor before one is accepted, and every accepted read is answered |
| AGX7FI-ORD-1 | D | 2025.01.30 | AVL 3.5.4.1 (the agent must return readdata in the order the read commands are accepted); Table 'Enable Reordering' (CTRL_DDR4_REORDER_EN) (the controller reorders internally: the user port does not show it) | accept order | read data comes back in the order the read commands were accepted |
| AGX7FI-BE-1 | D | 2025.01.30 | Table 28 (amm_byteenable: byte-enable for write data); AVL 3.2 (byteenable: bytes not enabled are not written) | byteenable 0 | a byte lane whose byteenable is 0 leaves the memory byte unchanged; a write with byteenable 0 changes nothing (AVL 3.5.5.1) |
| AGX7FI-DATA-1 | D | 2025.01.30 | Table 28 (amm_readdata, amm_writedata) | none | read data is what the last write left at the (word) address |
| AGX7FI-HOLD-1 | M | 2024.11.28 | AVL 3.2 (waitrequest: while it is asserted the host's control signals stay constant except beginbursttransfer), 3.5.1; amm_ready = not waitrequest (Table 28) | ready low | while a read / write is presented and amm_ready is low, read, write, address, burstcount, byteenable and (for a write) writedata are unchanged in the next cycle |
| AGX7FI-BCNT-1 | M | 2025.01.30 | Table 9 (3.4.1.1) 'Burst adapter' (burst lengths of 1-127 on the local interface); AVL 3.2 and 3.5.5 (the minimum burstcount is 1) | burstcount 1..127 | the burstcount of a command is at least 1 (the 7-bit port cannot show more than 127) |
| AGX7FI-RW-1 | M | 2025.01.30 | Table 28 (amm_read: read request, amm_write: write request); defined here: one command per cycle | one of the two | amm_read and amm_write are not both high when a command is accepted |
| AGX7FI-WRB-1 | M | 2025.01.30 | AVL 3.5.5.1 (arbitration stays locked to the host until the write burst completes); defined here: no read command inside a write burst | burst in progress | no read is accepted between the first and the last beat of a write burst |
| AGX7FI-ALIGN-1 | M | 2025.01.30 | Section 11.9.5.2.3 'Address Generator Effective Width' (wordAddrDivBy: "the smallest value by which the address on the ctrl_amm interface is divisible ... For a half rate (HR) EMIF IP instance without data masking enabled, wordAddrDivBy is 2. In all other cases it is 1") | address multiple of 2 | without data masking the word address of a command is even |
| AGX7FI-DM-1 | M | 2025.01.30 | Section 11.9.5.2.3 'Address Generator Effective Width' (data masking enabled or not); Table 28 (amm_byteenable); defined here: without data masking every write lane is enabled | byteenable all ones | without data masking every accepted write beat has all byteenable bits set |
| AGX7FI-BEADJ-1 | M | 2025.01.30 | AVL 3.2 (byteenable: "When more than one bit of the byteenable signal is asserted, all asserted lanes are adjacent"); checked on writes (defined here) | contiguous lanes | the enabled lanes of an accepted write beat are contiguous |
| AGX7FI-BBT-1 | M | 2025.01.30 | Table 28 (amm_beginbursttransfer: indicates when a burst is starting); AVL 3.2 (asserted for the first cycle of a burst, deasserted after one cycle regardless of waitrequest) | first cycle | amm_beginbursttransfer is only high in the first cycle in which a new burst command is presented |

Not rules: burstcount above 64 (the guide allows 1-127, "for applications that must strictly adhere to the Avalon memory-mapped interface specification, the maximum burst length is 64", Table 9); `ctrl_auto_precharge_req` / `ctrl_user_priority_hi` (accepted, no effect); read-data back-pressure (the port has none).
