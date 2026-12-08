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
* Start grid (S1, S2): a frame starts on lane 0 of the transmit interface (802.3-2022 46.3.1.4 allows the RS to insert idle characters to align the Start control character); the reference starts frames on a column of 8 octets, so `PortCfg::start_align` is 6400 ps and the earliest start the judge expects is the next grid point at or after the instant the frame is otherwise allowed. Without it a frame whose end is not on the grid, followed by one that fits the gate window exactly, was reported by S2 although the reference could not start it (the 802.3 rule allows it, the reference's grid does not).
* Fragment grid (P4): the reference ends a fragment on a column of 8 octets (`Reassembler::cut_align`); 802.3-2022 99.4.4 preempts only if at least 60 octets were sent and at least 64 remain, so an express frame behind a final mPacket with no such point waits for its end (`TxFrame::uncut_until`).
* TimeInterval granularity (G9): a multiple of the port's tick; interval 0 executes as 1 ns (8.6.9.2.1 a)).
* queueMaxSDU: SDU = frame octets - 22 (DA, SA, EtherType, one C-tag, FCS).
* Flow meter (F6): MEF 10.3 is not in the specification set; the committed / excess buckets with coupling flag and color modes are written from the description in 8.6.5.5 and the general structure of a two-bucket profile; the meter
  length is DA .. FCS. This is the one rule family whose algorithm is not verified against a primary source.
* Table 11-1 prints the meanLinkDelayThresh of 100BASE-TX / 1000BASE-T as `80010` in the pdftotext extract; the figure is read as 800 ns followed by the note marker 10 (the page image was not inspected): 800 ns is used and the value is a configuration field of `GptpCfg`.
* A9 judges every interval between Pdelay_Req messages (the MDPdelayReq state machine, 11.2.19.4), which implies the 0.9 x mean of 11.5.2.2; A12 (10 ms turnaround) and the residence time are "should" and marked so.
* The extra FTM / 802.11, CMLDS, one-step, multi-domain, external port configuration and Signaling TLV parts of 802.1AS are not modelled; the amendment 802.1ASed-2026 (fault-tolerant timing) is not modelled.

## Test, end-to-end and fault evidence

`tools/tsn/test.sh` (cargo test, clippy -D warnings for both crates, generator check). Every rule has a negative, an at-limit and an exact (one unit beyond: ps, octet, ppt) test in `crates/tsn/tests/*.rs`;
the `coverage` tests of `tests/port.rs`, `gptp.rs`, `bmca.rs`, `bridge.rs`, `preempt.rs`, `psfp.rs` fail when a rule lacks one of the three, and `docs/ref/tsn/rule-coverage.md` lists, per rule, where each of the three is (including the
configuration, VLAN and pin rules). `tests/gcl.rs` compares the closed form with a literal tick execution of Figures 8-19 .. 8-21 on 200 random schedules including reconfiguration (this found and fixed a model bug: a configuration
that has not taken effect is overwritten by the next ConfigChange, and STAGE_WAIT, once entered, persists).

End-to-end under Carcilator (`tools/tsn/run_all.sh`, 11 configurations, 73 runs; reference in `rtl/tsn_ref`, monitors in `crates/tsn-carc`). The port benches `tb_port` (reference port `tsn_port.sv`: ingress stage, queues, strict priority,
CBS, gates from `tsn_gcl.sv`, XGMII, mPackets) are judged by `TsnPortMon`; the gPTP benches `tb_gptp` (two reference ports, link delay, a peer clock error, Pdelay, Sync, Announce) by `TsnGptpMon`. Each fault run must end with exactly its
own rule id on the single `TSN RULES` line (a timeout or watchdog is never a pass):

| Config | Scenario (`tools/tsn/sched.txt` index / bench parameter) | Clean | Faults -> rule |
|---|---|---|---|
| gcl | SCN=0 gate schedule | 1 | 1 G1, 2 G2, 3 G3, 4 G4, 5 G5, 6 S1, 7 S2, 8 S3, 9 S4, 12 U1 |
| prio | SCN=1 strict priority | 1 | 6 S1, 7 S2, 8 S3, 9 S4 |
| cbs | SCN=2 credit-based shaper | 1 | 10 C1, 12 U1 |
| cbsgate | SCN=3 shaper under gates | 1 | 10 C1, 11 C1 |
| psfp | SCN=4 PSFP + bridge port ingress | 1 | 40 F1, 41 F2, 42 F3, 43 F4, 44 F5, 45 F6, 46 F7, 47 F8, 48 BR1, 49 BR2, 50 F6 |
| talker | SCN=5 Talker | 1 | 51 E1, 52 E2, 53 E3, 54 E4 |
| pre | SCN=6 preemption (hold / release windows) | 1 | 60 P1, 61 P2, 62 P3, 63 P4, 64 P5 |
| reconf | SCN=7 run-time reconfiguration (Figures 8-19 .. 8-21 literal in `tsn_gcl.sv`) | 1 | 70 G10 |
| gptp | `LINK=100` | 1 | 20 .. 34 A1 .. A15, 36 A18 |
| gptpfar | `LINK=160` (link above the threshold) | 1 | 35 A16 |
| bmca | `BM=1`: Announce exchange, one port | 1 | 37 A17, 38 B1, 39 B2, 40 B3, 41 B4, 42 B5 |

Last full run (lane tsn3, seed 0): all 11 builds, 73 runs, 73 match, 0 MISMATCH. Not exercised end-to-end: the VLAN tables (V1 .. V5) and the configuration rules (G6 .. G9, C2 .. C6; configuration inputs of the DUT, unit tests only).

## Mutation

Two drivers, both with zero unexplained survivors.

* Limit / rule mutation, `tools/tsn/mutate.sh` (every `lim()` / `within!` limit +-1, every rule id switched off, against all test binaries with `--features mutation`): `mutation-results/mutation.tsv`,
  165 targets, 165 killed, 0 survivors, 0 not reached (re-run of the A8 / A18 subset in round 3: 9 of 9 killed). Only limits read through `lim()` are mutated; the unwrapped ones are configuration inputs
  (`GptpCfg` fields other than the ones listed, `PortCfg.lat`, `PreCfg`) that the tests drive directly. Survivors found on the way and the tests added: A14 tolerance (a one ps deviation), A8 / A18 mean and
  90 % / 30 % edges, A16 threshold, allowedFaults and allowedLostResponses, C1 credit threshold (a credit of exactly one unit below zero), C6 rate (one b/s over).
* Source mutation of the round-2/3 code, `tools/mutate/mutate.py --pkg tsn` over `bridge`, `monitor` (the logic of the Carcilator monitors that lives in the library), `bmca`, `preempt`, `sched`:
  `mutation-results/round4-source-mutation.md` (and the two raw `round4-*.tsv`): 405 mutants, 362 killed, 31 do not build, 12 survivors, every one argued equivalent. 153 mutants survived the first run;
  `tests/round4.rs`, `tests/monitor.rs` and `tests/config.rs` were added for them (each test cites its clause in the report). The run was done in debug after a green `cargo test -p tsn`.

Not mutated: the glue of `crates/tsn-carc` that samples pins and calls into `tsn::monitor` (covered by the 62 injected-fault end-to-end runs instead).

The `coverage` tests of `tests/port.rs`, `gptp.rs`, `bmca.rs`, `bridge.rs`, `preempt.rs`, `psfp.rs` and the table in `tests/config.rs` check that every rule has a negative, at-limit and exact case;
`rule-coverage.md` lists where.

## Seeds

Round 1: `tools/tsn/sweep.sh 20` ran every run of run_all.sh once per seed 1 .. 20 on the four port configs and the two gPTP benches (459 runs, all matched; `mutation-results/sweep-20-seeds.txt`); there a seed only shifted the
whole port scenario by 5 x (seed mod 7) columns and changed the payload octets.
Round 2 replaced this with generated variants: `tools/tsn/gen_seeds.py` writes `tools/tsn/sched_seeds.txt` (8 scenarios x 20 variants: gate schedule, shaper rates, stream sets, meters, hold / release windows,
re-configurations and traffic differ per seed; `tests/sched.rs` checks that every variant loads, that frames are one per column and that the variants differ), and the gPTP / BMCA benches take the link delay, the peer's ppm
error and offset from the seed (`seedargs` in `run_all.sh`).
Round 5 ran the 20-seed sweep of these generated variants over all 11 configs for the first time: 1288 of 1460 runs matched. Root causes (one line each; the model rounds table in `history.md` has the detail):
* `gcl` (all 20 seeds, S2) and `cbsgate` (seed 17, S2): the judge worked to the picosecond while the reference starts frames on a column (802.3-2022 46.3.1.4); at a guard band edge that is a whole window of difference. Model fix `PortCfg::start_align`.
* `pre` (P4 at seeds 4 .. 9 and others; a fault run cascade of P4 on P1): 802.3-2022 99.4.4 lets no preemption happen when fewer than 64 octets would remain, and a frame sent as express against the status table is P1's. Model fixes `uncut_until`, `cut_align`, and P4 judges express priorities only.
* `pre` fault 62 not caught at seeds 5, 7, 8: P3 judged only the first fragment of a frame; the restart after a release was never judged. Model fix `cont_free`.
* `cbs` seed 14, `reconf` seed 10 and `gcl` seeds with 500 octet class 0 .. 6 frames: the generated scenario was not one a Port can finish (a frame longer than any open interval of its class blocks its queue for ever, 802.1Q-2022 8.6.8.4 and 8.6.6;
  a cooldown shorter than a credit recovery, 802.1Q-2022 34.4, ends the run with frames still queued). Generator fix: `legal()` in `gen_seeds.py` fails the generation for such a variant and raises `cool` to the longest wait.
Round 5 result on the fixed tree (builds and runs under one OUT_ROOT): `tools/tsn/run_all.sh` seed 0: 73 runs, 73 match; `SKIP_BUILD=1 tools/tsn/sweep.sh 20`: **20 seeds, 1460 runs matching, 0 not** (73 per seed, every clean run PASS with no rule, every fault run caught by exactly its own rule).

## Known limitations (what this family does not claim)

Not verified against a primary source:
* The flow meter (F6, 8.6.5.5) is written from the description in 8.6.5.5 and the general two-bucket structure; its algorithm is defined by MEF 10.3 Section 12 (Bandwidth Profile Algorithm, 12.2; 8.6.5.5 NOTE 2 refers to it),
  which is not in the specification set (searched `/root/hw-specs` and `Standards_Specs.zip`). F6 is "defined here", not verified.
* Table 11-1 `80010` (meanLinkDelayThresh) is read as 800 ns plus a note marker (see above); the page image was not inspected.

Not expressible or not driven in the SystemVerilog references (so these are judged by Rust unit tests only):
* Picosecond-exact boundaries. The reference runs on the 6400 ps XGMII column: events and pin samples sit on column edges, so an end-to-end run cannot place an event at one picosecond beyond a limit. The faults
  injected end to end are gross (a frame a column or more over the guard band, a wrong priority, a missing interval); the ps-exact and at-limit cases of every timing rule are in `tests/*.rs`.
* The reference starts a frame only in lane 0 of a column and updates the credit octet time by octet time as integers (picobits for the Talker streams); the Rust checker evaluates the same quantities in closed form
  from the pins. Differences below one selection latency (2 columns) are therefore absorbed by the defined-here latency (S1, S2, P3, P4) and are not visible end to end.
* The VLAN tables (V1 .. V5) and the configuration rules (G6 .. G9, C2 .. C6) judge configuration inputs; no run drives them (unit tests only).
* A port with several Passive states: the `bmca` bench is a single-port system, so the Passive state (B4) is not seen end to end. The reference exchanges Announce, Sync and Pdelay on one link.
* Relay / multi-hop correction (residence time, rateRatio accumulation) is not modelled (the reference has two stations).

Known differences between the reference and the Rust model that the tests do not hide:
* The Talker per-stream shaper reference (`tsn_port.sv`, scenario `talker`) clamps the credit as the real credit-based shaper does; `TalkerChecker` keeps it unbounded. They agree on the bursts of the scenarios
  (credit never reaches the clamp), not in general.
* The preemption bench (`pre`) disables the `PortChecker` gate and selection rules (G, S, C) for the run: with mPackets on the wire the port judge's frame model does not apply; the gate and selection rules are
  judged by the `gcl`, `prio`, `cbs` and `cbsgate` benches, preemption by `PreChecker` and `eth::merge` in `pre`.
* `tsn_gcl.sv` implements Figures 8-19 .. 8-21 literally (for `reconf`); the Rust gate machine is the closed form. They are compared by the 200 random schedules of `tests/gcl.rs` and by the run of `reconf`, not by an
  equivalence proof.

Scope:
* Not modelled: Table 6-5 SRP domain-boundary priority regeneration override (FQTSSE3 / E6), the extra FTM / 802.11, CMLDS, one-step, multi-domain, external port configuration and Signaling TLV parts of 802.1AS, the
  amendment 802.1ASed-2026, the management entities and MIBs (SCHED2 / 3, PSFP2 / 3), the YANG modules beyond their ranges.
* Of the amendments only the YANG groupings and Qdx's editing instructions were read in detail (`history.md`).
* The Carcilator monitors in `crates/tsn-carc` are covered end to end (73 runs, 62 of them injected faults, each caught by exactly its rule); the logic in them that does not depend on the simulator (`tsn::monitor`) is
  mutated and unit tested (below). The thin glue that samples pins into those functions is not mutated.
