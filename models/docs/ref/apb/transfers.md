<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# APB transfers and rules

## State machine ([E 4.1], Figure 4-1)

* **IDLE**: default, `PSELx` = 0.
* **SETUP**: `PSELx` = 1, `PENABLE` = 0. Entered when a transfer is required; lasts exactly one clock and always moves to ACCESS at the
  next rising edge.
* **ACCESS**: `PSELx` = 1, `PENABLE` = 1. Exit is controlled by `PREADY`: LOW stays in ACCESS; HIGH leaves it, to IDLE if no further
  transfer, directly to SETUP if another follows.
* Between SETUP and ACCESS, and in every ACCESS cycle, these do not change: `PADDR`, `PPROT`, `PWRITE`, `PWDATA` (writes only),
  `PSTRB`, `PAUSER`, `PWUSER` ([E 4.1]; `PSELx` and `PENABLE` themselves are held by the state definition).
* Every transfer takes at least two cycles ([E 1.1]).

## Write transfers ([E 3.1])

Setup phase: `PSEL` asserted, `PADDR`, `PWRITE`, `PWDATA` valid. Access phase: `PENABLE` asserted; `PREADY` HIGH at the edge means the
data is accepted. While `PREADY` is LOW in the access phase the following stay unchanged: `PADDR`, `PWRITE`, `PSELx`, `PENABLE`,
`PWDATA`, `PSTRB`, `PPROT`, `PAUSER`, `PWUSER`. `PREADY` may take any value while `PENABLE` is LOW (so a fixed two-cycle peripheral can
tie it HIGH). At the end, `PENABLE` is deasserted; `PSEL` too unless another transfer to the same peripheral follows.

## Read transfers ([E 3.3])

Timing of PADDR, PWRITE, PSEL, PENABLE as for writes. The Completer provides `PRDATA` before the end of the transfer (the last access
cycle, `PREADY` HIGH). The same signals stay unchanged while `PREADY` is LOW (PADDR, PWRITE, PSEL, PENABLE, PPROT, PAUSER).

## Write strobes ([E 3.2])

`PSTRB` is optional. For read transfers the Requester drives all bits LOW.

## Error response ([E 3.4])

* `PSLVERR` is valid only in the last cycle of a transfer: `PSEL`, `PENABLE` and `PREADY` all HIGH. It is *recommended* (not required)
  to be LOW otherwise.
* A transfer that received an error might or might not have changed the peripheral's state; a read error can return invalid data
  (no requirement to drive zeros); a Requester that gets a read error may still use the data.
* Completers need not implement PSLVERR (the Requester's input is tied LOW).

## Protection ([E 3.5])

`PPROT[0]` normal / privileged, `PPROT[1]` secure (LOW) / non-secure (HIGH), `PPROT[2]` data (LOW) / instruction (HIGH, a hint).

## RME ([E 3.6])

`PNSE` must be valid when `PSEL` is asserted; `PNSE`:`PPROT[1]` = 00 Secure, 01 Non-secure, 10 Root, 11 Realm. APB5 only; PPROT must be
present.

## Wake-up ([E 3.7])

`PWAKEUP` (APB5, property `Wakeup_Signal`): glitch-free; may be asserted before, during or after `PSELx`; a Completer may wait for it
before asserting `PREADY` (deadlock if never asserted); **must remain asserted until `PREADY` is asserted if `PWAKEUP` and `PSELx` are
HIGH in the same cycle**; recommended: asserted at least one cycle before `PSELx`, deasserted when no transfer is needed. Asserting
without a transfer is permitted.

## User signals ([E 3.8])

`PAUSER` valid when `PSELx` asserted, same value in Setup and every Access cycle. `PWUSER` valid when `PSEL` and `PWRITE` asserted, same
value in Setup and Access. `PRUSER` valid when `PSEL`, `PENABLE`, `PREADY` HIGH and `PWRITE` LOW. `PBUSER` valid when `PSEL`, `PENABLE`,
`PREADY` HIGH.

## Reset

[E 2.1] defines `PRESETn` as active LOW and "normally connected to the system bus reset" but does not state output levels in reset.
The catalogue rule RST-1 (PSEL and PENABLE LOW in reset, IDLE at the first edge after) is therefore *derived* from the state
machine's "IDLE is the default state" ([E 4.1]) and is marked as derived in `rules.md`.

## Signal validity ([E Appendix A, A.1])

Always valid: `PSEL`, `PWAKEUP`. Valid when `PSEL` is asserted: `PADDR`, `PPROT`, `PNSE`, `PENABLE`, `PWRITE`, `PAUSER`, `PSTRB`, `PWDATA` (active write
data lanes only), `PWUSER` (write only). Valid when `PSEL` and `PENABLE` are asserted: `PREADY`. Valid when `PSEL`, `PENABLE` and `PREADY` are asserted:
`PRDATA` (read only), `PSLVERR`, `PRUSER` (read only), `PBUSER`. Signals that need not be valid are recommended to be driven to zero.
