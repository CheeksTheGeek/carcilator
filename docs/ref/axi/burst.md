<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Bursts, address calculation, narrow and unaligned transfers, write strobes

Notation: `S` start address (`AxADDR`), `N` = bytes per beat = 2^`AxSIZE`, `L` = beats = `AxLEN`+1, `B` = data bus bytes,
`INT` = round down. Equations are [H A3.4.1 "Burst address"] = [L A3.1.6]; pseudocode [H A3.4.2] = [L A3.1.7].

## Rules on bursts

* A burst must not cross a 4 KB boundary [H A3.4.1; L A3.1, A3.1.3]. The test is on the bytes the burst can touch: from the
  **aligned** start (`INT(S/N)*N`) to `aligned + N*L - 1` for INCR (the container); WRAP and FIXED stay inside one container /
  one beat, so they never cross if the start is. An unaligned `S` therefore does not enlarge the burst (`S + N*L` overstates it).
* Lengths: AXI3 1-16 for all types (`AxLEN[3:0]`); AXI4/AXI5 INCR 1-256, FIXED and WRAP up to 16; WRAP length 2, 4, 8 or
  16 [H A3.4.1; L A3.1.2].
* `AxSIZE` must not exceed the data bus width of either side [H A3.4.1; L A3.1.1]. `AxBURST` 0b11 reserved.
* WRAP: start address aligned to `N`; AXI5 `Wrap_CLS_Modifiable` optionally restricts WRAP to cache-line, Modifiable
  transactions (not modelled) [L A3.1.4]. FIXED: same address every beat, constant byte lanes, WSTRB may differ per beat.
* No early termination; unused write beats are disabled with WSTRB = 0 but still sent; unneeded read data is still
  accepted [H A3.4.1; L A3.1.2].
* `Regular` transactions (AXI5 `Regular_Transactions_Only`, not enforced): length in {1,2,4,8,16}, size = bus width if
  length > 1, INCR or WRAP, INCR aligned to the container, WRAP aligned to size [L A3.1.8].

## Address equations

```
Aligned   = INT(S / N) * N
Addr_1    = S
INCR / unwrapped WRAP:  Addr_n = Aligned + (n-1)*N                       (n = 1..L)
Wrap_Boundary = INT(S / (N*L)) * (N*L)         Container = N*L
WRAP:  when Addr_n would equal Wrap_Boundary + N*L:  Addr_n = Wrap_Boundary, and later beats continue upward
       from there; equivalently Addr_n = Aligned + (n-1)*N - N*L for the beats after the wrap.
FIXED: Addr_n = S
```
The pseudocode (`DataTransfer`) is the reference for the implementation: after beat 1 all beats are aligned
(`addr = Aligned + N` for an unaligned start); WRAP wraps when `addr >= Upper_Wrap_Boundary`.

## Byte lanes

```
beat 1:  Lower = S - INT(S/B)*B                   Upper = Aligned + (N-1) - INT(S/B)*B
beat n>1: Lower = Addr_n - INT(Addr_n/B)*B        Upper = Lower + N - 1
data is on  DATA[8*Upper+7 : 8*Lower]
```
Narrow transfers (`N < B`) use different lanes per INCR/WRAP beat and the same lanes for FIXED [H A3.4.4]. Examples
(spec figures, [H Fig A3-8, A3-9, A3-13, A3-14, A3-15]): 8-bit INCR from 0 on a 32-bit bus uses lanes 0,1,2,3,0; 32-bit
from 4 on a 64-bit bus uses lanes 4-7 (upper) then 0-3 then 4-7; unaligned 32-bit INCR from 0x01 on 32 bits: beat 1 uses
lanes 1-3 (address 1), beat 2 is the aligned address 0x04; WRAP 32-bit x4 from 0x04 on a 64-bit bus visits 0x04, 0x08,
0x0C, 0x00.

## Write strobes and unaligned starts [H A3.4.4; L A3.2.1, A3.2.3, A3.2.5]

* `WSTRB[n]` covers `WDATA[8n+7:8n]`; a Manager drives it HIGH only for lanes that carry valid data of this transfer, i.e.
  only for lanes `Lower..Upper` of the beat. Within them, a strobe may be LOW. WSTRB when `WVALID` is LOW is free.
* An unaligned first beat either drives the low address bits (lanes below `S` carry no data: their strobes are LOW) or an
  aligned address plus strobes; the two must agree. Subsequent beats are aligned.
* A Subordinate need not act on alignment information beyond strobes; reads return the bytes of lanes `Lower..Upper`.
* Atomics (AXI5): strobes inside the data window HIGH, outside LOW ([exclusive-atomic.md](exclusive-atomic.md)).

## Max transaction

Max transaction is 4 KB (`Max_Transaction_Bytes` AXI5 property lowers it to 64..2048) and the transaction must not cross a
`Max_Transaction_Bytes` boundary [L A3.1.3]. AXI4 INCR > 16 beats may be split by an interconnect even if Non-modifiable
[H A3.4.1, A4.3.1].
