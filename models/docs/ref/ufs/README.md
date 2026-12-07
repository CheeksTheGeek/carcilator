<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UFS models (`ufs`)

A UFS device (target), a UFSHCI host controller, a host driver and two rule checkers, written from JESD220 UFS 4.0 (JESD220F) and UFS 3.1
(JESD220E) and JESD223 UFSHCI (JESD223G = 5.0 text, JESD223C = 2.1 text). Same pattern as `nvme` / `usbhc`: a simulator independent crate,
Carcilator foreign modules, an independent SystemVerilog reference and the gates. The specifications are licensed: sources cite clauses, tables
and figures and quote nothing but a few words.

| Item | Where |
|------|-------|
| Crate (pure Rust, simulator independent) | `crates/ufs` |
| Carcilator foreign modules (host, device, link monitor) | `crates/ufs-carc` |
| Rule catalogue (generated, gated) with revision column | `docs/ref/ufs/rules.md`, `docs/ref/ufs/versions.md` |
| Build / run / gates | `tools/ufs/{build,run_all,test,mutate}.sh`, `tools/ufs/gen_tb.py`, `tools/ufs/faults.tsv` |
| Independent SV reference device (the whole session, Normal RPMB with its own HMAC SHA-256) | `rtl/ufs_ref/ufs_ref_dev.sv` |
| Source mutation (round 2) and its report | `tools/ufs/mutate_src.sh`, `tools/ufs/mutate_rev.py`, `tools/ufs/mutation_check.py`, `docs/ref/ufs/mutation-report.md` |

## The link: UniPro and M-PHY are "defined here"

M-PHY and UniPro are separate MIPI specifications. UFS 4.0 references M-PHY 5.0 and UniPro 2.0; on disk there is only M-PHY v2.0 (2012,
`/root/hw-specs/mipi`) and no UniPro text, so neither is cited. The models sit at the UniPro T_CO_SAP service boundary, which JESD220 clause 9.3
itself describes: one message per UPIU with EOM on its last fragment, no end-to-end flow control. Below that boundary everything is "defined
here": the link carries one 32-bit word per 10 ns link clock (`WORD_PS`), valid / last (EOM) per direction, no back pressure; RST_n and the three
supply ramps are pins. UIC commands (DME_GET / SET / LINKSTARTUP / ...) are modelled as the UFSHCI register interface describes them; the MIB
attribute store behind DME_GET / DME_SET is a map ("defined here", UniPro MIB not on disk).

## What is modelled

* `upiu`: the UPIU codec for every type (NOP OUT / IN, COMMAND, RESPONSE, DATA OUT / IN, READY TO TRANSFER, TASK MANAGEMENT REQUEST / RESPONSE,
  QUERY REQUEST / RESPONSE, REJECT) with EHS and padding, Query function / opcode / response codes, task management functions and service
  responses (Tables 10.1 - 10.59).
* `dev`: the device: SCSI subset (TEST UNIT READY, INQUIRY, REQUEST SENSE, READ CAPACITY (10, 16), READ / WRITE (6, 10, 16), SYNCHRONIZE CACHE,
  START STOP UNIT, REPORT LUNS, MODE SENSE (10), VERIFY, PRE-FETCH, FORMAT UNIT, SEND DIAGNOSTIC; others answer ILLEGAL REQUEST), logical units
  with sparse media, the four well known logical units with their command lists (Table 10.64), unit attention (10.8.9), READY TO TRANSFER with
  bMaxNumOfRTT / bMaxDataOutSize, DATA OUT mismatch handling (Flags.D), residual flags, query (flags, attributes, descriptors with the access
  properties of Tables 14.25 / 14.27 and every Query Response code), task management (ABORT TASK, ABORT / CLEAR TASK SET, LOGICAL UNIT RESET, QUERY
  TASK / SET), power modes Active / UFS-Sleep / UFS-PowerDown with their transitions (Tables 7.4 - 7.7, 7.9, 7.10), RST_n detection (tRSTW, tRSTF),
  fDeviceInit, power-on / hardware reset defaults (Table 7.3). All latencies are "defined here" (`dev::Lat`).
* `hci`: UFSHCI legacy single doorbell mode: CAP, VER, IS / IE, HCS, HCE, UTRLBA / UTMRLBA, doorbells, clear, run-stop, UTRLCNR, UTRIACR (counter
  threshold and 40 us timer), UIC command interface (DME_GET, SET, PEER_*, ENABLE, RESET, ENDPOINTRESET, LINKSTARTUP, HIBERNATE_*), UTRD / UCD /
  4DW PRDT, scatter / gather DATA IN placement, DATA OUT generation from READY TO TRANSFER, task management list.
* `drv`, `scen`: a driver written the way JESD223 clause 7 describes bring-up and request building, and the session both the tests and the
  Carcilator runs execute (power-up, HCE, link startup, NOP, queries, unit attention, data-checked reads and writes in several forms with
  scatter / gather and batches, deliberately invalid commands with their statuses, a DATA OUT mismatch, task management including an aborted write,
  power modes, hardware reset and a RST_n glitch, interrupt aggregation by threshold and timer).
* `chk`, `hchk`, `rules`: 110 rules (`docs/ref/ufs/rules.md`), each with a clause citation; `LinkChk` watches the UPIUs and pins (host rules: framing,
  query use, write path, reset timing, supplies; device rules: what the target must answer), `HciChk` watches the registers, descriptors and memory
  (software rules `HCI-H*`, controller rules `HCI-X*`, with its own model of the interrupt aggregation logic compared with the controller to the picosecond).
* `rpmb`, `rpmb_adv`, `sha`: Normal RPMB (frames of 512 bytes, HMAC SHA-256 over bytes 228 - 511, write counter, key once, address / counter / authentication
  failures) with SHA-256 / HMAC checked against Python `hashlib` vectors; round 2 adds the Secure Write Protect Configuration Block (12.4.3.1, read / write,
  the three write protect types, enforcement on WRITE, the reset behaviour of Table 12.4), RPMB Purge (enable, status read, rejection of authenticated
  reads / writes with 000Ch) and Advanced RPMB mode (the message in the 64 byte EHS of the COMMAND and RESPONSE UPIU, 4 KB blocks, MAC over data +
  meta information + four zero bytes, 12.4.3.3) for every request type, with the mode check (a request of the other mode fails with ILLEGAL REQUEST).
  The rules `UFS-R1` - `UFS-R16` check the response messages on the link: `chk_rpmb.rs` keeps an ideal RPMB engine and compares every response with it.
* auto-hibernate (`AHIT`, JESD223 5.2.7, in UFSHCI 2.1 already): the idle timer (AH8ITV x 1 us ... 100 ms, restarted by every register access, running only
  while no request / UIC command / task management request is outstanding), the link goes down at the exact instant, a request or UIC command brings it
  up (exit latency defined here); rules `HCI-H14`, `HCI-X14` - `X16`.
* multi-circular queue mode (`mcq.rs`, `hchk_mcq.rs`; JESD223G 4.4, 5.9, 6.2): `Config.QT`, MCQConfig (MaxActiveCommand, round robin / strict priority),
  two queue pairs with 1:1 and N:1 mapping, SQ tail / head and CQ head / tail pointers, 32 byte SQ and CQ entries, nullified UTRDs (CT = Fh), CQISy / CQIEy and
  IS.CQES; rules `HCI-H15` - `H17`, `HCI-X17` - `X21`. The text of UFSHCI 4.0 / 4.1 (JESD223E / F) is not on disk; the 5.0 text is followed.
* `rev`, `desc::Rev`: UFS 3.1 and 4.0 differences that change behaviour (EHS, EXT_IID, bEXTIIDEn, wSpecVersion, interconnect versions, bRefClkFreq default).

## Defects and gates

`DrvFault` (39), `DevFault` (75) and `HciFault` (24, and one more, `McqCqNoWrap`, that derails the host and is checked for its rule in `tests/hci2.rs`) break exactly one rule each (the exhaustive `match` in `tests/rules.rs` means a defect without a
rule cannot exist and `every_rule_has_a_negative` means a rule without a defect cannot exist). `tools/ufs/faults.tsv` is generated from the same
mapping and read by `run_all.sh`.

| Gate | What it proves |
|------|----------------|
| `cargo test -p ufs --test rules` | a correct session raises nothing for 20 seeds; every defect raises exactly its rule for 20 seeds |
| `--test boundaries` | every limit: value on the limit passes, one ps / unit beyond is reported (tRSTW / tRSTH / tRSTF, supply ramps, NOP / reject / init times, HCE time, IATOVAL x 40 us), revision tests |
| `--test catalogue` | `docs/ref/ufs/rules.md` equals the rule enum |
| `tools/ufs/run_all.sh` | E2E under Carcilator: Rust device (also in Advanced RPMB mode) and the SV reference device, 20 seeds each, every defect run as `FAIL:<its rule>` and nothing else; every host defect (driver and controller) also runs against the SV device |
| `--test limits`, `--test table`, `--test stats`, `--test hci2` | the at-limit tests of the literals, the specification tables as literals with golden byte images, the exact counters, auto-hibernate / MCQ |
| `tools/ufs/mutate.sh` | mutation of the checkers: every limit +/- 1 and every rule switched off; zero unexplained survivors |
| `tools/ufs/mutate_src.sh`, `mutation_check.py` | source mutation of every non-test line of the model, both checkers, the controller, the driver and the session: comparison, logic, literal +/- 1 and inverted guards; `mutation_check.py` fails on an unexplained survivor |

## Limits (defined here)

* Not modelled: the 2DW PRDT format, crypto, out of order data transfer hints, Extended UFS Features (EXT_IID use by a device with bEXTIIDEn = 1), HPB,
  WriteBooster, FBO, UME and Zoned extensions (JESD220-1A / -4 / -5 and the zoned text), the expired write counter of RPMB (result bit 7), RPMB regions 1 - 3,
  multi-frame Normal RPMB messages in the SV reference, interrupt aggregation groups, ESI, the SQ cleanup task (ICU) and queues above MAXQ = 1 of MCQ.
* The UFSHCI 3.0 / 4.0 / 4.1 texts are not on disk (only 2.1 and 5.0): revision tags of HCI rules rest on JESD223G Annex A and a search of the 2.1 text;
  MCQ follows the 5.0 text (the 4.1 change to the CQ entry is not separated from it); AHIT is in the 2.1 text.
* The SV reference device implements the whole session except the Secure Write Protect Configuration Block, RPMB Purge and Advanced RPMB steps (`+UFS_SV`
  runs the session with `rpmb_ext = false`; the Rust device runs those, also with `+UFS_RPMB_ADV`). Commands are processed one at a time (one READY TO
  TRANSFER outstanding); the Rust device interleaves tasks. The device defects are faults of the Rust model, they do not apply to the (correct) SV device;
  all 39 driver and 24 controller defects run against it. Picosecond-exact limits are tested in-process (`tests/boundaries.rs`): the Carcilator runs use a
  10 ns clock and 1 ms supply ramps (`+UFS_FASTPOWER`), except the three supply ramp defect runs.
* The 4.0 text numbers its reference clock tables 6.4 / 6.5 / 6.8 inconsistently; the table of the body is cited.
* The text of 12.4.4.3 names SECURITY PROTOCOL IN / OUT the other way round than 12.4.7 and Figures 12.3 / 12.4; the latter (OUT carries requests, IN delivers
  responses) is modelled. The size of the RPMB regions (16 blocks of 256 bytes, 8 blocks of 4 KB), bRPMB_ReadWriteSize in Advanced mode (2), bNumSecureWPArea (4),
  the purge time (2 ms) and its guard band (100 us) are "defined here".

## Running

```
tools/ufs/test.sh                                  # cargo test + clippy -D warnings for ufs and ufs-carc
tools/ufs/run_all.sh                               # builds model + ref configurations, runs the E2E table (SEEDS=20)
tools/ufs/mutate.sh out.tsv "1 2 3 4 5 6"          # CARGO_TARGET_DIR=/mnt/bulk/carc-target/ufs-mut
```

## Results (tree of commit 406db022, mutation results of 9a42cd4c)

* `cargo test --release -p ufs`: 34 tests (8 unit, 1 basic, 19 boundaries, 2 catalogue, 4 rules); `cargo clippy --release -p ufs --all-targets -D warnings` and the same for `ufs-carc`: clean.
* `tools/ufs/run_all.sh`: 193 runs match their expectation, 0 do not: Rust device 139 (20 seeds + a full power-up run + a UFS 3.1 run + 117 defects, each
  `FAIL:<its rule>` and nothing else), SV reference 54 (20 seeds + 21 host software defects + 13 controller defects).
* `tools/ufs/mutate.sh`: 140 mutants (15 limits +1 / -1, 110 rules off), 140 killed, 0 survived, 0 unexplained.
* Defects found by the checkers in the models while building them (fixed): `Sys` looped forever when fDeviceInit never cleared (a stale event time);
  `HciChk` missed completions that happen before its first snapshot (doorbell write and UIC command not recorded) and counted a software cleared
  slot twice; PRDT byte counts of 255 / 18 bytes violated the Dword granularity (the driver now rounds up); the SV reference device accepted a
  DATA OUT whose offset / count differ from its READY TO TRANSFER UPIU (10.7.13 rule 1; found by the `DataOutCount` run, fixed: CHECK CONDITION,
  ABORTED COMMAND, Flags.D); the device and the checker accepted every power condition 4h as invalid (Table 7.5 accepts UFS-DeepSleep) and treated
  every IDN outside the modelled ones as undefined (Table 14.26 / 14.28 list reserved IDNs; the others fail with General failure in the model and are
  not constrained by the checker); REPORT LUNS ignored SELECT REPORT; fPhyResourceRemoval was volatile.
* `ufs-carc` is outside the workspace (like `nvme-carc`): its `Cargo.toml` is generated from `Cargo.toml.in` with the Carcilator runtime path.
