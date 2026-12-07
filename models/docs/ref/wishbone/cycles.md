<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Wishbone cycles

## Reset ([B4 3.1.1])

`RST_I` is synchronous. At the edge after `RST_I` is asserted every interface initialises itself and stays initialised until the edge after
`RST_I` is negated (RULE 3.00, 3.15). The master negates `CYC_O` and `STB_O` at that first edge and keeps them negated until the edge after
reset ends; all other master outputs are undefined (RULE 3.20). Reset lasts at least one cycle and may be indefinite (RULE 3.05, PERMISSION 3.00).
A slave negates `ACK_O`, `ERR_O`, `RTY_O` with `STB_I` in standard mode (OBSERVATION 3.10).

## Standard (classic) handshake ([B4 3.1.3.1])

The master asserts `CYC_O` no later than `STB_O` and keeps it until no earlier than `STB_O` is negated (RULE 3.25). `STB_O` stays asserted
until the slave asserts `ACK_I`, `ERR_I` or `RTY_I`; the terminating signal is sampled at every rising edge and a sampled assertion
terminates the data phase. The master qualifies `ADR`, `DAT_O`, `SEL`, `WE`, tags with `STB_O` (RULE 3.60); the slave qualifies `DAT_O` with
the termination (RULE 3.65). In standard mode the terminations are generated in response to `CYC_I AND STB_I` (RULE 3.35) and follow the
assertion and negation of `STB_I` (RULE 3.50); at most one of `ACK`, `ERR`, `RTY` is asserted (RULE 3.45). A slave may answer in the same
cycle (combinational) or one cycle later (registered, one wait state, OBSERVATION 3.45). A master must tolerate `ACK_I` held asserted
(RULE 3.55). The master may insert wait states by negating `STB_O` between data phases. A slave may not respond when `CYC_I` is negated
(RULE 3.30).

## Pipelined handshake ([B4 3.1.3.2])

The master does not wait for `ACK_I` before presenting the next request; `STALL_I` HIGH means the slave cannot take a request in this cycle
and the master waits. A read request is `CYC STB !STALL !WE`, a write request `CYC STB WE !STALL` (RULE 3.57, 3.58). A bus cycle of N requests
ends with N acknowledges, in order; the master drops `CYC_O` after the last one. The master must accept `ACK_I` at any time after a request
was initiated (RULE 3.59). Read data is valid with `ACK_I`. Terminations in pipelined mode are independent of `STB_I`.

## Bus cycles ([B4 3.2 - 3.4], RULE 3.75, 3.80, 3.85)

* **SINGLE READ / WRITE**: one data phase, `CYC_O` for the duration.
* **BLOCK READ / WRITE**: several data phases under one `CYC_O`; `STB_O` may drop between them.
* **RMW**: a read data phase then a write data phase under one `CYC_O` (`LOCK_O` optional).

## Registered feedback ([B4 chapter 4])

`CTI_O` (3 bits) tells the slave what the next data phase is: `000` classic, `001` constant address burst, `010` incrementing burst, `111` end of
burst, `011`..`110` reserved (Table 4-2). `BTE_O` (2 bits) selects the increment of an incrementing burst: `00` linear, `01` wrap 4, `10` wrap 8, `11`
wrap 16 (Table 4-3). Interfaces with `CTI` support at least classic and end of burst (RULE 4.05) and complete unsupported types as classic (RULE 4.10).

* A master signalling a burst must end it with an end-of-burst data phase (RULE 4.30) and may start a new cycle after it (PERMISSION 4.35).
* **Constant address burst**: the next data phase has the same operation, the same `SEL` and the same `ADR` (RULE 4.35).
* **Incrementing burst**: the next data phase has the same operation, the same `SEL`, `ADR` incremented by one word (wrapping inside the wrap
  window set by `BTE_O`) (RULE 4.40, Table 4-3).
* The slave may assert its termination for the next data phase as soon as the current one ends, and may assert terminations while `STB` is
  negated (PERMISSION 4.15, 4.20, 4.40); a cycle terminates only when the termination and `STB` are both asserted (RULE 4.15).
* Interfaces supporting incrementing bursts support `BTE` (RULE 4.20).

## Tags ([B4 3.1.6])

Each tag has a tag type (Table 3-1): an address tag follows `ADR`, a data tag follows `DAT`, a cycle tag is valid for the whole bus cycle (RULE 3.70).
