<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ACE: Distributed Virtual Memory transactions (extraction)

Sources: `[H]` IHI0022 Issue H.c chapter D13 (`[E]` Issue E chapter C12), D1.6.3 (`[E]` C1.6.3). Not modelled by the checker (rules.md NC-4); recorded here so the
extraction is complete.

* **Kinds** (H D13.1): *DVM message* (TLB Invalidate, Branch Predictor Invalidate, Physical / Virtual Instruction Cache Invalidate, Synchronization, Hint) and
  *DVM Complete*, issued in response to a Synchronization message once all required operations and associated transactions completed.
* **Support** (H D13.1, Table D13-1): optional on ACE, ACE5 and ACE5-LiteDVM; property `DVM_Message_Support` = Bidirectional (initiate and receive: AR/R and AC/CR),
  Receiver (messages in on AC/CR, Complete out on AR/R) or False; undeclared means Bidirectional on ACE / ACE5 / ACE5-LiteDVM. Address width below 32 bits: False.
* **Encodings** (H Tables D3-7, D3-19): `ARSNOOP` 1111 DVM Message, 1110 DVM Complete, `ARDOMAIN` Inner or Outer, `ARBAR[0]` 0; on AC `ACSNOOP` 1111 / 1110.
* **Flow** (H D13.2.1, Figure D13-1): the originator issues the message on AR; the interconnect distributes it on AC to every participating manager except the
  originator; each acknowledges on CR (for ACE5-LiteDVM independent of AR / AW progress); the interconnect collects the acknowledgements and answers the originator on R (one
  transfer, `RRESP[3:2]` zero, `RLAST`); `RACK` follows like any read. A message that carries an address is two transactions (two AR requests, two AC snoops), a
  message without an address is one.
* **Synchronization** (H D13.2.2, Figure D13-3): the Sync is issued on AR, distributed on AC to the other managers, acknowledged on CR and answered on R; each receiving
  manager then issues a DVM Complete on AR (after the handshake of the Sync on its own AC), the interconnect answers each Complete on R, and when all Completes have arrived it
  issues one DVM Complete on the initiating manager's AC, which acknowledges on CR.
* The checker validates only the encodings (REQ-1, SNP-1) and the response shape of a DVM read (RSP-1, RSP-3); payload formats, Sync / Complete pairing and the
  DVMv7 / DVMv8 conversions (H D13.4 - D13.10) are not modelled.
