<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# APB signals

Terminology of [E]: the bridge side is the **Requester**, the peripheral side the **Completer** (older issues: master / slave).
A width of zero means the signal is absent ([E 2.1]). Per-version presence is [E Table B-1] (APB2: no PPROT, PSTRB, PREADY, PSLVERR; APB3: PREADY, PSLVERR optional for outputs and mandatory as inputs, default PREADY = 1 and PSLVERR = 0; APB4: PPROT, PSTRB optional; APB5: PNSE, PWAKEUP, user signals, check signals conditional on their properties).

| Signal | Source | Width | Since | Meaning | Source |
|--------|--------|-------|-------|---------|--------|
| PCLK | clock | 1 | APB2 | all signals timed to its rising edge | E 2.1 |
| PRESETn | system | 1 | APB2 | active-LOW reset | E 2.1 |
| PADDR | Requester | `ADDR_WIDTH` (up to 32) | APB2 | byte address; an unaligned PADDR gives an UNPREDICTABLE result (Completer may use it, align it or signal an error) | E 2.1, 2.1.1 |
| PSELx | Requester | 1 per Completer | APB2 | selects a Completer; the transfer is required | E 2.1 |
| PENABLE | Requester | 1 | APB2 | marks the second and later cycles (Access phase) of a transfer | E 2.1 |
| PWRITE | Requester | 1 | APB2 | HIGH write, LOW read | E 2.1 |
| PWDATA | Requester | `DATA_WIDTH` (8, 16 or 32) | APB2 | write data | E 2.1, 2.1.2 |
| PRDATA | Completer | `DATA_WIDTH` | APB2 | read data; read and write buses have the same width | E 2.1, 2.1.2 |
| PREADY | Completer | 1 | APB3 | extends the transfer while LOW. Completers without it behave as PREADY tied HIGH (APB2: fixed two-cycle transfer) | E 3.1.2; B |
| PSLVERR | Completer | 1 | APB3 | optional transfer error, tied LOW when absent | E 2.1, 3.4 |
| PPROT | Requester | 3 | APB4 | `[0]` privileged, `[1]` non-secure (LOW = secure), `[2]` instruction (hint) | E 3.5, Table 3-2; C |
| PSTRB | Requester | `DATA_WIDTH/8` | APB4 | write strobes, `PSTRB[n]` covers `PWDATA[8n+7:8n]`; all LOW on a read | E 3.2; C |
| PNSE | Requester | 1 | APB5 (Issue E) | with `PPROT[1]` gives the physical address space (Table 3-5): 00 Secure, 01 Non-secure, 10 Root, 11 Realm. Requires PPROT | E 3.6 |
| PWAKEUP | Requester | 1 | APB5 | glitch-free activity indication | E 3.7 |
| PAUSER | Requester | `USER_REQ_WIDTH` (recommended <= 128) | APB5 | user request attribute | E 3.8 |
| PWUSER | Requester | `USER_DATA_WIDTH` (recommended <= DATA_WIDTH/2) | APB5 | user write data attribute | E 3.8 |
| PRUSER | Completer | `USER_DATA_WIDTH` | APB5 | user read data attribute | E 3.8 |
| PBUSER | Completer | `USER_RESP_WIDTH` (recommended <= 16) | APB5 | user response attribute | E 3.8 |

## Compatibility of optional signals

* PSTRB ([E Table 3-1]): Requester without / Completer without: compatible, sparse writes unsupported. Requester without / Completer
  with: compatible, tie the Completer's PSTRB inputs to the Requester's PWRITE. Requester with / Completer without: compatible,
  sparse writes unsupported.
* PPROT ([E Table 3-3]): Requester without / Completer with: not compatible unless fixed protection attributes are functionally
  correct. Requester with / Completer without: compatible, PPROT ignored.
* RME_Support ([E Table 3-6]): a Requester with PNSE cannot drive a Completer without it; the converse ties PNSE LOW.
* PWAKEUP, user signals, PNSE and parity exist only on APB5 interfaces ([E 3.6.2, 3.7.1, 3.8.1]).
* Mapping of PSLVERR: AXI RRESP / BRESP on AXI-to-APB bridges, HRESP on AHB-to-APB bridges ([E 3.4.3]).
