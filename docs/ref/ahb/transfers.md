<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AHB transfers and rules

## Phases ([C 1.3, 3.1])

A transfer has an **address phase** (one cycle, extended when the previous transfer's data phase is extended) and a **data phase** (one
or more cycles, extended by the Subordinate with HREADY LOW). The address phase of a transfer overlaps the data phase of the previous
one. A Subordinate cannot extend the address phase itself. Signals are sampled at the rising edge of HCLK; a Subordinate samples HSELx,
address and control only when HREADY is HIGH ([C 4.2]). Writes: the Manager holds HWDATA until the data phase ends (HREADY HIGH).
Reads: HRDATA need only be valid in the last data-phase cycle ([C 3.1, 6.1.2]).

## Transfer types ([C 3.2, Table 3-1])

| HTRANS | Type | Meaning |
|--------|------|---------|
| 0b00 | IDLE | no data transfer; the Subordinate must give a zero-wait OKAY and ignore it. Recommended to end a locked sequence |
| 0b01 | BUSY | continues a burst but the next beat cannot start now; address and control reflect the **next** beat; zero-wait OKAY, ignored |
| 0b10 | NONSEQ | a single transfer or the first beat of a burst; unrelated to the previous transfer |
| 0b11 | SEQ | remaining beats; control identical to the previous transfer; address = previous + transfer size (wrapping bursts wrap) |

## Transfer size ([C 3.4, Table 3-2])

HSIZE 0..7 = 8, 16, 32, 64, 128, 256, 512, 1024 bits. HSIZE must not exceed the data bus width; constant through a burst.

## Burst encodings ([C 3.6, Table 3-4])

| HBURST | Type | Beats |
|--------|------|-------|
| 000 | SINGLE | 1 |
| 001 | INCR | undefined length |
| 010 / 011 | WRAP4 / INCR4 | 4 |
| 100 / 101 | WRAP8 / INCR8 | 8 |
| 110 / 111 | WRAP16 / INCR16 | 16 |

* All beats are aligned to the transfer size (HADDR[size-1:0] = 0); recommended for IDLE addresses too (a rule in Issues A, B).
* Incrementing bursts: each address is the previous plus the size. **A Manager must not start an incrementing burst that crosses a 1KB
  boundary** ([C 3.6]); the minimum Subordinate address region is 1KB with 1KB-aligned start and end, so a burst never crosses a decode
  boundary ([C 4.2]).
* Wrapping bursts: the wrap boundary is `beats x size` bytes. Example: WRAP4 of words from 0x34 gives 0x34, 0x38, 0x3C, 0x30. WRAP8 of
  words from 0x34: 0x34, 0x38, 0x3C, 0x20, 0x24, 0x28, 0x2C, 0x30 ([C Figures 3-8, 3-10]). INCR4 of words from 0x38: 0x38, 0x3C, 0x40,
  0x44. INCR8 of halfwords from 0x34: 0x34, 0x36, ... 0x42.
* Equation used by the model: `next = base + ((addr + size) mod (beats x size))` with `base = addr rounded down to beats x size` for WRAP;
  `next = addr + size` otherwise.
* HWRITE, HSIZE, HBURST, HPROT (and HNONSEC) are constant through a burst ([C 2.2, 3.4, 3.8, 3.10]).
* SINGLE and an INCR burst of length one are both ways to do a single transfer.

### Burst termination ([C 3.6.1, 3.6.2])

* A BUSY transfer is not permitted immediately after a SINGLE; SINGLE is followed by IDLE or NONSEQ.
* Only an undefined-length INCR may end with BUSY, after which IDLE or NONSEQ ends the burst. **Fixed-length bursts (INCR4/8/16,
  WRAP4/8/16) must end with a SEQ.**
* Early termination: (a) after an ERROR response the Manager may cancel the rest of the burst, in which case it must change HTRANS to IDLE
  during the two-cycle ERROR response; continuing is also allowed; the burst need not be rebuilt later. (b) A multi-layer interconnect can
  terminate a burst so another Manager gets the Subordinate; Managers may not end a burst early on their own, but Subordinates must
  cope with an unfinished burst.

## Waited transfers ([C 3.7])

While the Subordinate holds HREADY LOW the Manager may not change the transfer type except:

* IDLE -> NONSEQ (then HTRANS is held until HREADY is HIGH);
* BUSY -> SEQ in a fixed-length burst (then held);
* BUSY -> any other type in an undefined-length INCR burst (SEQ continues it; IDLE or NONSEQ terminates it).

The address may change only once while waiting, except (a) during IDLE transfers (any change), (b) after an ERROR response has started
(HRESP ERROR with HREADY LOW): the Manager may then change the address (and the type to IDLE). Once HTRANS is NONSEQ the address stays
constant until HREADY is HIGH. HAUSER / HWUSER do not change while HREADY is LOW unless HRESP is ERROR ([C 11.2]).

## Responses ([C 5.1])

| HRESP | HREADYOUT | Meaning |
|-------|-----------|---------|
| 0 | 0 | transfer pending (wait state; the response must be OKAY while waiting) |
| 0 | 1 | transfer complete, OKAY |
| 1 | 0 | ERROR, first cycle |
| 1 | 1 | ERROR, second cycle (last) |

ERROR needs two cycles: the Manager sees the first and can cancel the next beat (HTRANS to IDLE) before the second cycle's edge. More than
two cycles for an ERROR: wait states first (HRESP OKAY), then the two ERROR cycles. A Manager that gets an ERROR on a read may still use the
data; a Subordinate cannot rely on ERROR to prevent a value appearing on HRDATA; recommended HRDATA = 0 on an ERROR response. A Subordinate
only has to provide valid read data when the transfer completes OKAY ([C 6.1.2]). A Subordinate that cannot take a transfer as wide as the
Manager attempts may answer ERROR ([C 6.3.1]).

## Decoding ([C 4.2, 4.3])

Decoder: HSELx per Subordinate; minimum region 1KB, 1KB-aligned. **Default Subordinate** for unmapped addresses: ERROR (two-cycle) for NONSEQ
and SEQ, zero-wait OKAY for IDLE and BUSY ([C 4.2.1]). A Subordinate may have several HSELx (multiple Subordinate select, [C 4.2.2]).
Multiplexor: selects HRDATA, HREADY, HRESP, HEXOKAY by the data-phase decode.

## Protection control and memory types ([C 3.8, 3.9])

HPROT[3:0]: [0] data (1) / opcode (0), [1] privileged / user, [2] bufferable, [3] modifiable (cacheable in Issue A). Recommended default for Managers that
cannot say: 0b0011. With `Extended_Memory_Types` HPROT is 7 bits: [4] Lookup, [5] Allocate, [6] Shareable. Table 3-7 (the only
permitted HPROT[6:2] combinations; others "not permitted"):

| [6] Shareable | [5] Allocate | [4] Lookup | [3] Modifiable | [2] Bufferable | Memory type |
|---|---|---|---|---|---|
| 0 (must be 0) | 0 | 0 | 0 | 0 | Device-nE |
| 0 (must be 0) | 0 | 0 | 0 | 1 | Device-E |
| 0 | 0 | 0 | 1 | 0 | Normal Non-cacheable, Non-shareable |
| 0 | 0 or 1 | 1 | 1 | 0 | Write-through, Non-shareable |
| 0 | 0 or 1 | 1 | 1 | 1 | Write-back, Non-shareable |
| 1 | 0 | 0 | 1 | 0 | Normal Non-cacheable, Shareable |
| 1 | 0 or 1 | 1 | 1 | 0 | Write-through, Shareable |
| 1 | 0 or 1 | 1 | 1 | 1 | Write-back, Shareable |

Device memory behaviour requirements (no split / merge, no speculation, ordering, HSIZE unchanged) and Normal memory behaviour
([C 3.9.4, 3.9.5]) concern intermediate components, not one interface: not checked (NC rows). Legacy mapping from HPROT[3:2] to
extended types: Table 3-8.

## Secure transfers ([C 3.10])

`Secure_Transfers`: HNONSEC HIGH = Non-secure; address-phase signal; constant through a burst.

## Locked transfers ([C 3.3])

HMASTLOCK marks an indivisible sequence. The bus is locked after a cycle with HMASTLOCK HIGH (and HSEL if present) and HREADY HIGH;
unlocked after a cycle with HMASTLOCK LOW and HREADY HIGH. Typical use: the read and write of a SWP. Recommended: an IDLE after a locked
sequence. HMASTLOCK may be HIGH on IDLE transfers at the start, middle or end of a sequence (permitted, not recommended: it hurts
arbitration); asserting it for IDLEs and then dropping it without a non-IDLE transfer is permitted, not recommended. **All transfers of
a locked sequence are to the same Subordinate address region** (not a rule in Issue A). Only Subordinates reachable by several Managers
(e.g. a multi-port memory controller) need to implement HMASTLOCK.

## Exclusive transfers ([C chapter 10], `Exclusive_Transfers`)

* Sequence: Exclusive Read, other non-exclusive transfers allowed, Exclusive Write to the same address; the write succeeds (updates memory,
  HEXOKAY HIGH) only if no other Manager wrote the location since; otherwise it fails (memory unchanged, HEXOKAY LOW). An update by the
  same Manager is IMPLEMENTATION DEFINED. An Exclusive Write without a preceding read must fail. The Exclusive Access Monitor tracks at
  least one location per exclusive-capable Manager ([C 10.1, 10.2]).
* Signals: HEXCL (address-phase), HMASTER (address-phase; a valid HMASTER is provided for **all** transfers), HEXOKAY ([C 10.3]).
* HEXOKAY: only in the same cycle as HREADY HIGH; only in response to an Exclusive Transfer; not in the same cycle as HRESP ERROR
  ([C 10.3.1]). HEXOKAY LOW also means "location does not support exclusive transfers".
* Restrictions ([C 10.4]): single beat; burst type SINGLE or INCR; no BUSY; address aligned to HSIZE; HPROT such that the monitor sees
  the transfer. Read and write belong to one sequence only if HADDR, HSIZE, HPROT, HBURST, HMASTER, HNONSEC are equal. A Manager may not
  have two exclusive transfers outstanding: the address phase of an exclusive transfer is not issued while the data phase of an earlier
  exclusive transfer (same HMASTER) is in progress; with a different HMASTER it is allowed. An exclusive address phase is HEXCL HIGH with
  HTRANS NONSEQ (HEXCL with IDLE is not one).

## Endianness ([C 6.2]), property `Endian`

* Little-endian: `Byte_Lane = Address mod Data_Bus_Bytes`; LS byte at the transfer address.
* BE8 (byte-invariant big-endian): same byte lanes as little-endian; MS byte at the transfer address. Invisible at the bus level (lane
  sets identical); only the value ordering inside a transfer differs.
* BE32 (word-invariant big-endian): within each 32-bit word, byte `Byte_Offset` of the word uses lane `Word_Offset + 3 - Byte_Offset`.
  Halfword at offset 0 uses lanes 3..2 and at 2 lanes 1..0; larger-than-word transfers are split into words, LS word first.
* Tables 6-1 (LE), 6-2 (BE8), 6-3 (BE32) list the active lanes of a 32-bit bus (used as known-answer tests, `ahb::addr::lanes`).
* The mapping of write strobes to lanes is independent of endianness ([C 3.5.2]).

## Write strobes ([C 3.5])

Optional `Write_Strobes`. Strobes of active byte lanes may be HIGH or LOW (LOW on an active lane = sparse write); strobes of inactive lanes may be
either (the interface uses HSIZE and HADDR to find the inactive lanes); all strobes LOW is permitted (nothing written); recommended LOW for reads;
may change between beats of a burst.

## Data bus width ([C 6.3])

8..1024 bits; the receiver selects the right lanes (no replication needed); a Manager must never use HSIZE wider than its bus.

## Clock and reset ([C 7.1])

Inputs sampled on the rising edge; outputs change after it. HRESETn asserts asynchronously, deasserts synchronously. **During reset Managers drive valid
address and control with HTRANS = IDLE; Subordinates drive HREADYOUT HIGH.**

## User signals ([C 11.2])

HAUSER valid in the address phase and stable while HREADY is LOW (unless ERROR); HWUSER valid in the write data phase, stable while HREADY LOW
(unless ERROR); HRUSER valid in the read data phase when HREADY HIGH (unless ERROR); HBUSER likewise for read or write.
