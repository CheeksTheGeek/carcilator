<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# TSN family (IEEE 802.1 Time-Sensitive Networking)

Rust models and checkers (`crates/tsn`), Carcilator monitors (`crates/tsn-carc`), SystemVerilog reference (`rtl/tsn_ref`), tools (`tools/tsn`), open-source run (`tools/oss/tsn.sh`, `docs/ref/oss-tsn.md`).
Built on the Ethernet family (`crates/eth`: frame builder / parser, XGMII and MAC checkers, MAC Merge). Rule catalogue: `rules.md`; version history per rule: `history.md`; compliance map: `compliance.md`.

## Sources (text extracts in /mnt/ssd/carc-models-specs/ethernet, never committed)

IEEE Std 802.1Q-2022 (8.6.5 flow classification and metering, 8.6.6 queuing, 8.6.8 transmission selection incl. 8.6.8.2 credit-based shaper and 8.6.8.4 scheduled traffic, 8.6.9 and 8.6.10 state machines,
6.7.2 frame preemption, 6.9.3 / 6.9.4 priority encoding, 12.29 .. 12.31, 34 FQTSS, Annex L, Annex A PICS), IEEE Std 802.1AS-2025 (8.1, 10.2 .. 10.7, 11, Annex A, Annex B), the amendments 802.1Qcw-2023 (YANG for scheduled
traffic, preemption, PSFP), 802.1Qdx-2024 (YANG for the credit-based shaper), 802.1Qdj-2024 (CUC / CNC YANG) and 802.1Qdy-2025 (RSTP / MSTP YANG), and IEEE 802.3-2022 Clause 99 (802.3br, already modelled by
`eth::merge`). Qcw and Qdx contribute configuration ranges and defaults; Qdj and Qdy contain no data-plane rule (see `history.md`).

## Model map

| Module (`crates/tsn/src`) | Clauses | What |
|---|---|---|
| `gcl` | 802.1Q 8.6.8.4, 8.6.9 | gate control list, Cycle Timer / List Execute / List Config in closed form (ps), gate-close events, configuration rules G6 .. G9 |
| `cbs` | 8.6.8.2, 34.3, Annex L, Qdx | credit in exact integers (10^-12 bit units scaled by GateOpenTime), bandwidth rules C2 .. C6 |
| `port` | 8.6.6, 8.6.8, 8.6.8.4, 12.4.2.2 | queues, Traffic Class Table, strict priority, CBS, gates, guard band, queueMaxSDU; the judge `PortChecker` (G1 .. G5, G10, S1 .. S4, C1, C7) |
| `vlan` | 6.9.3, 6.9.4, 8.6.6, 34.5 | PCP encode / decode tables, regeneration, Traffic Class Tables 8-5, 34-1, 34-2 (V1 .. V5) |
| `psfp` | 8.6.5.2 .. 8.6.5.5, 8.6.10 | stream filters, max SDU, stream gates (IPV, IntervalOctetMax), permanent discarding, flow meters, counters (F1 .. F8) |
| `preempt` | 6.7.2, 8.6.8, 8.6.8.4 Table 8-7, 12.30 | status table, hold windows of a gate list, hold / release timing (P1 .. P5) over `eth::merge` |
| `gptp` | 802.1AS-2025 10.6, 10.7, 11.2 .. 11.5, Annex B | messages, intervals, Pdelay, meanLinkDelay (11-5), neighborRateRatio, asCapable (A1 .. A18) |
| `bmca` | 802.1AS-2025 10.3 | priority vectors, selection, port states, Announce fields, timeouts (B1 .. B5) |
| `bridge`, `endstation` | 8.6.6; 34.4, 34.6.1.1 | the Bridge Port composition (BR1, BR2, whole-port configuration check) and the Talker (E1 .. E4) |
| `sched` | | the scenarios of tools/tsn/sched.txt shared with the SystemVerilog |

## Conventions

Time is picoseconds (`u64`); credit and rates are integers (no floating point anywhere). A column is 6400 ps (156.25 MHz XGMII, 8 octets); an octet is 800 ps. A pin sample taken at an edge was launched one clock
earlier and is attributed to that instant. The PTP time of the end-to-end runs is the simulation time. The gate time of the reference starts at column 200 (1.28 us) so that reset is over.
`+SEED=n` shifts the whole scenario by 5 x (n mod 7) columns and changes the payload octets.

## "Defined here" choices (each is also in the rule's `Source` column)

* Media-dependent overhead 20 octets (12.4.2.2 gives this as the 802.3 example); the guard band is judged to the picosecond with that overhead.
* `transmit` of the credit-based shaper is TRUE from the first preamble octet to the last FCS octet (8.6.8.2 says "for the duration of a frame transmission").
* Selection latency (S1, S2, P3, P4): 2 columns (12 800 ps); the reference may start a frame one column after it became available. Every limit that is a latency is read through `lim()` and mutated.
* TimeInterval granularity (G9): a multiple of the port's tick; interval 0 executes as 1 ns (8.6.9.2.1 a)).
* queueMaxSDU: SDU = frame octets - 22 (DA, SA, EtherType, one C-tag, FCS).
* Flow meter (F6): MEF 10.3 is not in the specification set; the committed / excess buckets with coupling flag and color modes are written from the description in 8.6.5.5 and the general structure of a two-bucket profile; the meter
  length is DA .. FCS. This is the one rule family whose algorithm is not verified against a primary source.
* Table 11-1 prints the threshold as `80010` in the extract (800 ns plus a footnote mark; the 2011 edition value is 800 ns): 800 ns is used.
* A9 judges every interval between Pdelay_Req messages (the MDPdelayReq state machine, 11.2.19.4), which implies the 0.9 x mean of 11.5.2.2; A12 (10 ms turnaround) and the residence time are "should" and marked so.
* The extra FTM / 802.11, CMLDS, one-step, multi-domain, external port configuration and Signaling TLV parts of 802.1AS are not modelled; the amendment 802.1ASed-2026 (fault-tolerant timing) is not modelled.

## Test, end-to-end and fault evidence

`tools/tsn/test.sh` (cargo test, clippy -D warnings for both crates, generator check). Every rule has a negative, an at-limit and an exact (one unit beyond: ps, octet, ppt) test in `crates/tsn/tests/*.rs`;
`tests/port.rs` and `tests/gptp.rs` have `coverage` tests that fail when a rule lacks one of the three. `tests/gcl.rs` compares the closed form with a literal tick execution of Figures 8-19 .. 8-21 on 200 random schedules
including reconfiguration (this found and fixed a model bug: a configuration that has not taken effect is overwritten by the next ConfigChange, and STAGE_WAIT, once entered, persists).

End-to-end under Carcilator (`tools/tsn/run_all.sh`): `tb_port` (reference port: queues, strict priority, CBS, gates from `tsn_gcl.sv`, XGMII) judged by `TsnPortMon`; `tb_gptp` (two reference gPTP ports with a link delay,
a 37 ppm peer clock error, Pdelay and Sync) judged by `TsnGptpMon`. Each fault run must end with exactly its own rule id on the single `TSN RULES` line:

| Fault | Rule | Fault | Rule |
|---|---|---|---|
| gcl 1 | TSN-G1 | gptp 20 | TSN-A1 |
| gcl 2 | TSN-G2 | gptp 21 | TSN-A2 |
| gcl 3 | TSN-G3 | gptp 22 | TSN-A3 |
| gcl 4 | TSN-G4 | gptp 23 | TSN-A4 |
| gcl 5 | TSN-G5 | gptp 24 | TSN-A5 |
| gcl / prio 6 | TSN-S1 | gptp 25 | TSN-A6 |
| gcl / prio 7 | TSN-S2 | gptp 26 | TSN-A7 |
| gcl / prio 8 | TSN-S3 | gptp 27 | TSN-A8 |
| gcl / prio 9 | TSN-S4 | gptp 28 | TSN-A9 |
| cbs / cbsgate 10, cbsgate 11 | TSN-C1 | gptp 29 .. 36 | TSN-A10 .. A16, A18 (see tb_gptp.sv) |

Not exercised end-to-end (unit tests only, each with negative / at-limit / exact cases): PSFP (F1 .. F8), frame preemption (P1 .. P5), BMCA (B1 .. B5), the Bridge Port composition and the Talker (BR, E), the VLAN tables (V1 .. V5),
the configuration rules (G6 .. G9, C2 .. C6) and A17 (time error, needs a time receiver). TSN-G10 (ConfigChangeError) is judged by the port monitor only when a scenario changes the configuration at run time; the reference
`tsn_gcl.sv` has a static list, so G10 is covered by `tests/port.rs` and the state machine tests.

## Mutation

`tools/tsn/mutate.sh` (every `lim()` / `within!` limit +-1, every rule id switched off, against all test binaries with `--features mutation`): `docs/ref/tsn/mutation-results/mutation.tsv`. Final result: see the report of
the lane (147 targets, 147 killed, 0 survivors, 0 not reached). Survivors found on the way and the tests added: A14 tolerance (a one ps deviation), A8 / A18 mean limit (a mean over the limit with 90 % of intervals inside),
C1 credit threshold (a credit of exactly one unit below zero), C6 rate (one b/s over), TSN-U1 (the pin rule reports).

## Seeds

`tools/tsn/sweep.sh 20`: every run of run_all.sh once per seed 1 .. 20.
