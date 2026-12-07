<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Open-source TSN RTL: what was found and what runs

`tools/oss/tsn.sh` clones Pilszje/TSN-NI at a pinned commit outside the repository (`$OSS`, default `/mnt/bulk/carc-scratch-models/oss`), runs its own Makefile unmodified and checks one
testbench against IEEE 802.1Q-2022. Nothing of the clone is committed.

## Candidates

| Project | Licence | Build flow (read first) | Result |
|---|---|---|---|
| fast-codesign/OpenTSN3.4 (`035eb687124d4a46428c722617f641b76781aff2`) | Mulan PSL v2 | `TOOLS/OpenEmulator/demo/sim_project/Makefile` is a Synopsys VCS + Verdi flow (`vcs -full64 ... -P novas.tab`, `$fsdbDumpfile`, UCLI `pre_cmd`), the file list pulls Altera megafunction simulation libraries (`altera_lnsim.sv`, `altera_mf.v`, `220model.v`) and the testbench reads and writes packet files for a software co-simulation | does not run here: `iverilog -g2012 -f file_list.f -s top_module` stops in the vendor library (`altera_lnsim.sv:1166` syntax error, 'break statements not supported'); VCS and Verdi are not installed; not used |
| Pilszje/TSN-NI (`96ba67884fce02460c4ef3c87ef7a934ee6100aa`) | AGPL-3.0 | `HDL/Makefile` and `HDL/test.mk`: `verilator --binary -Wall --trace` per testbench from `.f` lists; the MAC targets need the git submodule `HDL/taxi` (ssh URL, not fetched) | the four 802.1Q 8.6.9 targets below |

TSN-NI implements the scheduled traffic state machines of 802.1Q 8.6.9 (Cycle Timer, List Execute, List Config), the transmission selection and a guard band; it is the closest open design to the
gate control list of `crates/tsn`.

## Run (Verilator 5.032 of this machine; the README says the design was written with 5.053)

| Make target | Outcome with the Makefile unmodified |
|---|---|
| `list_config` | builds only with the include directory `EP/` given: `make list_config WNO="... -IEP"` (the Makefile's own `WNO` variable on the command line; without it Verilator cannot find `list_config_sm`); runs and writes a VCD |
| `list_execute`, `cycle_timer_sm` | do not build: `TB/*_tb.sv:2:10: Cannot find include file: 'datatypes.svh'`: the file is not in the repository at this commit (`find` finds none) |
| `transmission_selection_sm` | does not build: the include is missing as well and `TB/transmission_selection_sm_tb.sv:29` declares `TimeInterval_t [1:0] AdminBaseTime ;`, a syntax error in Verilator 5.032 |

## Check of `list_config` against the standard

The testbench writes three configurations (8.6.9.3.1 cases a), b), c)). `tools/oss/tsn_vcd.py` reads the VCD, takes at every edge with ConfigChange the values the state machine samples
(AdminBaseTime and AdminCycleTime of element `[!ControlListPointer]`, CurrentTime before the edge) and compares the `ConfigChangeTime` the design shows 8 edges later with the value the rule text
gives (computed in the script, independently of `crates/tsn`). Result at the pin:

* case a) AdminBaseTime 6 >= CurrentTime 2: the standard gives ConfigChangeTime = AdminBaseTime = 6; the design shows 143 = 6 + 137 (base plus one cycle).
* case b) AdminBaseTime 5 < CurrentTime 7, GateEnabled FALSE, cycle 3: the standard gives 8; the design still shows 143: a second ConfigChange while ConfigPending is TRUE does not recompute the time.
* case c): the testbench writes the cycle time to the other element of the double-buffered array, so the selected AdminCycleTime is 0: not judged.

These are observations of the design at its pin made by an independent reading of the rule; the design's author may have intended a different (documented-elsewhere) behaviour. They were not reported
upstream and no file of the clone was changed. `docs/ref/tsn/README.md` lists the corresponding behaviour of this library's `GateMachine`, which implements the state machines literally (tests/gcl.rs
compares it with a one-nanosecond tick execution of Figures 8-19 .. 8-21 on 200 random schedules).
