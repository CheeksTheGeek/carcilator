<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced. -->

# DDR4 burst length, type and order

Source: JESD79-4C §4.3 Table 37 (p.31), §4.3.1 (p.31).

## Controls (§4.3, p.31)

- Burst type: MR0 bit A3 (A3 = 0 sequential, A3 = 1 interleaved, per the Table 37 column headings).
- Burst length: MR0 bits A1:A0. Options: fixed BC4, fixed BL8, or on-the-fly (OTF) where BC4 or BL8 is chosen per Read/Write command through A12/BC_n.
- Order within a burst depends on burst length, burst type and starting column address A2:A1:A0.
- Table notation: "T" = output drivers for data and strobes are high impedance (note 3). "X" = don't care. "V" = a valid logic level (0 or 1) but the buffer ignores the level (note 4). Values in the order columns are bit numbers; each number is the value of CA[2:0] that makes that bit the first one read (note 2). Numbers 0..7 are the beat numbers within the 8-beat column group.

## Table 37 - Burst type and burst order (p.31)

Orders listed are the sequence of 8 beats (decimal column offsets within the 8-column aligned group).

### BC4 (4 chop) reads, notes 1,2,3

| Start A2,A1,A0 | Sequential (A3=0) | Interleaved (A3=1) |
|---|---|---|
| 000 | 0,1,2,3,T,T,T,T | 0,1,2,3,T,T,T,T |
| 001 | 1,2,3,0,T,T,T,T | 1,0,3,2,T,T,T,T |
| 010 | 2,3,0,1,T,T,T,T | 2,3,0,1,T,T,T,T |
| 011 | 3,0,1,2,T,T,T,T | 3,2,1,0,T,T,T,T |
| 100 | 4,5,6,7,T,T,T,T | 4,5,6,7,T,T,T,T |
| 101 | 5,6,7,4,T,T,T,T | 5,4,7,6,T,T,T,T |
| 110 | 6,7,4,5,T,T,T,T | 6,7,4,5,T,T,T,T |
| 111 | 7,4,5,6,T,T,T,T | 7,6,5,4,T,T,T,T |

### BC4 writes, notes 1,2,4,5

| Start A2,A1,A0 | Sequential (A3=0) | Interleaved (A3=1) |
|---|---|---|
| 0,V,V | 0,1,2,3,X,X,X,X | 0,1,2,3,X,X,X,X |
| 1,V,V | 4,5,6,7,X,X,X,X | 4,5,6,7,X,X,X,X |

For BC4 writes only A2 selects the half; A1:A0 are "V" (valid logic level but ignored by the buffer), so write order is always ascending within the half.

### BL8 reads, note 2

| Start A2,A1,A0 | Sequential (A3=0) | Interleaved (A3=1) |
|---|---|---|
| 000 | 0,1,2,3,4,5,6,7 | 0,1,2,3,4,5,6,7 |
| 001 | 1,2,3,0,5,6,7,4 | 1,0,3,2,5,4,7,6 |
| 010 | 2,3,0,1,6,7,4,5 | 2,3,0,1,6,7,4,5 |
| 011 | 3,0,1,2,7,4,5,6 | 3,2,1,0,7,6,5,4 |
| 100 | 4,5,6,7,0,1,2,3 | 4,5,6,7,0,1,2,3 |
| 101 | 5,6,7,4,1,2,3,0 | 5,4,7,6,1,0,3,2 |
| 110 | 6,7,4,5,2,3,0,1 | 6,7,4,5,2,3,0,1 |
| 111 | 7,4,5,6,3,0,1,2 | 7,6,5,4,3,2,1,0 |

### BL8 writes, notes 2,4

| Start A2,A1,A0 | Sequential (A3=0) | Interleaved (A3=1) |
|---|---|---|
| V,V,V | 0,1,2,3,4,5,6,7 | 0,1,2,3,4,5,6,7 |

For BL8 writes the start column bits are ignored ("V") and data is always written in ascending order 0..7.

Row count: 8 (BC4 read) + 2 (BC4 write) + 8 (BL8 read) + 1 (BL8 write) = 19 rows.

### Pattern summary (derived from the rows above)

- Sequential: within each 4-beat group the order is a cyclic rotation starting at A1:A0; for BL8 reads the upper group (A2 bit) is visited in the same rotation after the first group (e.g. 001 -> 1,2,3,0,5,6,7,4). For BL8 reads with A2=1 the second group is the low group (e.g. 101 -> 5,6,7,4,1,2,3,0).
- Interleaved: order is start XOR beat index (e.g. 001 -> 1,0,3,2,5,4,7,6; 111 -> 7,6,5,4,3,2,1,0).
- BC4 reads: the 4 data beats are followed by 4 high-impedance beats (T), i.e. the bus is not driven for the second half of the 8-beat slot.

### Table notes (p.31)

1. With burst length fixed to 4 in MR0, the internal write operation starts two clock cycles earlier than for BL8, so the starting point of tWR and tWTR is pulled in by two clocks. With burst length selected on the fly via A12/BC_n, the internal write starts at the same time as a BL8 write, so tWR and tWTR starting points are not pulled in.
2. Bit number 0..7 is the value of CA[2:0] that makes that bit the first read in the burst.
3. Output drivers for data and strobes are in high impedance (the "T" beats).
4. V: valid logic level, level ignored by the buffer.
5. X: don't care.

Note numbers attached per row in the table: BC4 read rows 1,2,3; BC4 write rows 1,2,4,5; BL8 read rows 2; BL8 write row 2,4.

## 4.3.1 BL8 burst order with CRC enabled (p.31)

DDR4 supports only the fixed write burst order with A2:A1:A0 = 0:0:0 when write CRC is enabled in BL8 (fixed) mode.

## UNRESOLVED

- None for the table values. The spec text states that burst type is chosen by MR0 A3 and length by MR0 A1:A0 but the encodings of the A1:A0 field (fixed BL8 / OTF / fixed BC4) are in the MR0 table (§3.4), not in this section.
