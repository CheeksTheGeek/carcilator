<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Exclusive access, locked access, atomic transactions, unique ID indicator

## Exclusive access [H A7.2; L A6.3]

1. Manager issues an exclusive read (`AxLOCK` = exclusive). A Subordinate that supports exclusive access records address and
   `ARID` in a monitor and answers EXOKAY on every beat; otherwise OKAY (a mix of OKAY and EXOKAY inside one read is not
   permitted).
2. Later the Manager issues an exclusive write with `AWID` = that `ARID`, same address. If nothing wrote the monitored
   location since, the Subordinate updates memory and answers EXOKAY; otherwise it does **not** update memory and answers
   OKAY. A Subordinate without exclusive support ignores `AxLOCK`, always answers OKAY and **does** update memory for the write.
3. One monitored address per ID; a new exclusive read with the same ID moves it. The write part may never come.
4. The write part must not start until the read part completed.
5. Restrictions (violations give UNPREDICTABLE behaviour): address aligned to total bytes (`N*L`); total bytes a power of two
   (1..128); at most 128 bytes; at most 16 beats [H A7.2.4; L A6.3.3]. (AXI4: also AxCACHE must let the access reach the
   monitor; the domain / opcode restrictions belong to shareability which is out of scope.)
6. The pair is one sequence only if ID, ADDR, REGION, LEN, SIZE, BURST, LOCK, CACHE, PROT agree [H A7.2.4; L Table A6.5];
   otherwise the write may fail although memory was untouched.
7. Responses: exclusive write has one response among OKAY, EXOKAY, SLVERR, DECERR; exclusive read beats are all EXOKAY or all
   OKAY (with SLVERR / DECERR beats allowed) [H A7.2.5]. EXOKAY is only legal for an exclusive access [H A3.4.5].
8. The monitor may cover up to 128 bytes, so a neighbouring write may fail a sequence (model: exact `N*L` bytes).

## Locked access (AXI3 only) [H A7.3, A7.4, Table A7-1]

`AxLOCK[1:0]` = 0b10 is a locked access. The interconnect gives the Manager exclusive use of the Subordinate region until an
unlocked transaction from it completes (the final unlocking transaction belongs to the sequence). The Manager must have no
other transactions outstanding when it starts the sequence, finish earlier locked transactions before the unlocking one, and
use the same ID for the whole sequence. Recommended (not mandatory): one 4 KB region, at most two transactions. AXI4 has no
locked access; an AXI3 locked transaction entering AXI4 becomes normal [H A7.4.1].

## Atomic transactions (AXI5) [H E1.1; L A6.4]

Four forms, request on AW with `AWATOP`, data on W, response on B, original data returned on R (not for AtomicStore):

| Form | `AWATOP[5:0]` | Outbound data | Inbound (R) data |
|------|---------------|---------------|------------------|
| AtomicStore | `01exxx` | 1, 2, 4 or 8 bytes | none (B only) |
| AtomicLoad | `10exxx` | 1, 2, 4 or 8 bytes | same size as outbound |
| AtomicSwap | `110000` | 1, 2, 4 or 8 bytes | same size |
| AtomicCompare | `110001` | 2, 4, 8, 16 or 32 bytes (compare value + swap value, equal halves) | half the outbound size |

Operators for Store/Load (`AWATOP[2:0]`): 000 ADD, 001 CLR, 010 EOR, 011 SET, 100 SMAX, 101 SMIN, 110 UMAX, 111 UMIN.
`AWATOP[3]` (`e`): 0 little endian, 1 big endian, applies to arithmetic operators only (ADD, SMAX, SMIN, UMAX, UMIN),
ignored for CLR, EOR, SET. Other `AWATOP` values (`11xxxx` except 110000/110001) are reserved.

Semantics: result stored = `op(memory, sent)`; ADD: memory + data; CLR: memory & ~data; EOR: memory ^ data; SET: memory | data;
SMAX/SMIN signed, UMAX/UMIN unsigned. Swap stores the sent data, returns the old. Compare returns the old value and stores the
swap value only if old == compare value (`AtomicCompare` gives no outcome flag).

Rules [H E1.1.3-E1.1.9; L A6.4.3-A6.4.9]:
* `AWLEN`/`AWSIZE` give the outbound byte count (for Compare both values); if `AWLEN` > 0 then `AWSIZE` = full bus width;
  strobes inside the data window HIGH, outside LOW.
* Store/Load/Swap: `AWADDR` aligned to the data size, `AWBURST` INCR.
* Compare: `AWADDR` aligned to a single value (half the total). Lower half: compare value first (lower bytes of a single
  beat, first beats of a multi-beat), burst INCR. Upper half: swap value first, burst WRAP. For Compare, a WRAP of length 1 is
  allowed and `AWADDR` need not be size-aligned. Examples, 64-bit bus, single beat [H Example E1-1]: addr 0x00 size 2 INCR:
  compare in byte 0, swap in byte 1; addr 0x01 size 2 WRAP: compare byte 1, swap byte 0; addr 0x04 size 4 INCR: compare
  bytes 4-5, swap bytes 6-7; addr 0x06 size 4 WRAP: compare bytes 6-7, swap bytes 4-5; addr 0x00 size 8 INCR: compare bytes
  0-3, swap 4-7; addr 0x04 size 8 WRAP: compare 4-7, swap 0-3; size 8 len 1 INCR (addr 0x00): beat 1 compare, beat 2 swap;
  addr 0x08 WRAP len 1: beat 1 swap, beat 2 compare (KAT `atomic_compare_layout`).
* One ID for request, B and R. An atomic ID must not equal an outstanding non-atomic ID (AR or AW) and two outstanding atomics
  do not share an ID; they may reuse an ID once the other transaction fully completed. Atomic outstanding until both B and R
  (if any) are accepted.
* `AWLOCK` = 0 (normal). Number of R beats: Load/Swap: as AW beats; Compare: half of `AWLEN+1` beats if `AWLEN` > 0, else 1.
* The Subordinate may wait for all W before R and may send R before accepting W; the Manager can supply all W without R and
  accept all R without W. B only after all W received and the result observable. A Subordinate must send the right R count
  even if B is an error. Error responses permitted if the target lacks atomic support.
* No error from the operation itself.

## Unique ID indicator (AXI5) [H E1.13; L A5.2]

`AWIDUNQ`/`ARIDUNQ` (request) and `BIDUNQ`/`RIDUNQ` (response), active HIGH.
* Asserted on a request: no outstanding transaction from this Manager with the same ID; and while that transaction is
  outstanding no request may reuse its ID.
* The response indicator equals the request indicator on every response beat of the transaction.
* Outstanding: from request until the final response accepted (an atomic until both B and R).
