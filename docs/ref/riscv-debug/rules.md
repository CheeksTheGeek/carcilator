<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# RISC-V debug rule catalogue

Generated from `riscv_debug::checker::Rule` by `crates/riscv-debug/tests/catalogue.rs` (`RVD_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.
`ID` is stable. `Source` is a section of "RISC-V External Debug Support, version 0.13.2" ("spec") or `defined here`; response limits are parameters of `CheckerCfg`.
Every rule has a negative run in `tests/negatives.rs` (a defect injected into the reference DM / DTM, or defective debugger stimulus) that is caught by exactly that rule.

## JTAG DTM (RVD-D*)

Rules about the DTM as seen on the JTAG pins (IDCODE, dtmcs, dmi scans).

| ID | Name | Source | Rule |
|----|------|--------|------|
| RVD-D1 | IdcodeAfterReset | spec 6.1.2, 6.1.3 | after a TAP reset the instruction register selects IDCODE: the first data scan returns an identification register whose bit 0 is 1 |
| RVD-D2 | IdcodeStable | spec 6.1.3 | every IDCODE scan returns the same value and bit 0 is 1 |
| RVD-D3 | DtmcsFields | spec 6.1.4 | dtmcs reserved bits (31:18, 15) and the write-1-only dmireset / dmihardreset bits read 0 and version is 0, 1 or 15 |
| RVD-D4 | AbitsRange | spec 3.1, 6.1.4 | dtmcs.abits is between 7 and 32 (the DMI uses 7 to 32 address bits) |
| RVD-D5 | StickyStatus | spec 6.1.5 (op 2 and 3 are sticky) | once a dmi scan returned op 2 or 3 every later dmi scan returns the same op until dmireset or dmihardreset is written |
| RVD-D6 | NopNeverFails | spec 6.1.5 (op 0 nop) | the scan after a nop never reports busy or error unless the status was already sticky |
| RVD-D7 | OpNeverReserved | spec 6.1.5 (op 1, 3 on write) | a dmi scan never returns the reserved op value 1 |
| RVD-D8 | BusyHonoursIdle | spec 6.1.4 (idle) | a dmi scan is not answered busy when at least dtmcs.idle Run-Test/Idle cycles separated it from the previous scan |
| RVD-D9 | DmiResetClears | spec 6.1.4 (dmireset, dmihardreset) | after dmireset or dmihardreset is written dtmcs.dmistat reads 0 |
| RVD-D10 | DmistatMatches | spec 6.1.4 (dmistat) | dtmcs.dmistat equals the sticky op of the last dmi scan (0 when none) |
| RVD-D11 | ReservedIrBypass | spec 6.1.2 (Table 6.1) | the reserved instruction codes 0x12 - 0x17 select the one-bit BYPASS register |
| RVD-D12 | IrLength | spec 6.1.2 | the instruction register of a DTM TAP has at least 5 bits |
| RVD-D13 | ReadDataMatchesDm | spec 6.1.5 (data) | the data a dmi scan returns for a read is the value the Debug Module read |
| RVD-D14 | WriteReachesDm | spec 6.1.5 (Update-DR starts the operation) | a dmi write that completes without error reaches the Debug Module with its address and data |

## Debug Module registers (RVD-M*)

Rules about dmstatus, dmcontrol and the register file of the Debug Module.

| ID | Name | Source | Rule |
|----|------|--------|------|
| RVD-M1 | DmstatusVersion | spec 3.12.1 (version) | dmstatus.version is 1, 2 or 15 when the Debug Module is present (0 means none) |
| RVD-M2 | DmstatusReserved | spec 3.12.1 | the reserved bits of dmstatus (31:23, 21:20) read 0 |
| RVD-M3 | DmstatusConsistent | spec 3.4, 3.12.1 | every all* bit of dmstatus implies its any* bit, and a hart is in exactly one state: at most one of allhalted, allrunning, allunavail, allnonexistent is set |
| RVD-M4 | DmstatusMatchesHarts | spec 3.4, 3.12.1 | dmstatus.{all,any}{halted,running,unavail,nonexistent} describe the currently selected harts |
| RVD-M5 | ResumeackHavereset | spec 3.2, 3.5, 3.12.1 | dmstatus.{all,any}{resumeack,havereset} describe the currently selected harts |
| RVD-M6 | ImpebreakProgbuf1 | spec 3.12.1 (impebreak) | impebreak is 1 when progbufsize is 1 |
| RVD-M7 | LockedReadsZero | spec 3.11 | while authenticated is 0 every register except dmstatus (authenticated, authbusy, version), dmcontrol.dmactive and authdata reads 0 |
| RVD-M8 | DmactiveReset | spec 3.12.2 (dmactive) | while dmactive is 0 the Debug Module state has its reset values: dmcontrol reads 0, cmderr is 0 and data0 reads 0 |
| RVD-M9 | HartselMask | spec 3.12.2 (HARTSELLEN) | hartsel reads back only bits that were written, and the number of implemented bits does not change |
| RVD-M10 | WriteOnlyReadZero | spec 1.2.2 Table 1.2, 3.12.2 | the write-only dmcontrol fields (haltreq, resumereq, ackhavereset, setresethaltreq, clrresethaltreq) read 0 |
| RVD-M11 | UnimplementedReadsZero | spec 3.12 (unimplemented registers) | an unimplemented Debug Module register (including data / progbuf beyond datacount / progbufsize) reads 0 |
| RVD-M12 | HawindowReadback | spec 3.12.4, 3.12.5 | hawindow reads back only bits that were written to the selected window |
| RVD-M13 | HaltsumMatches | spec 3.12.14 | haltsum0 bit n reflects whether hart {hartsel[19:5], 5'hn} is halted |

## Abstract commands (RVD-A*)

Rules about command, abstractcs, abstractauto, data and program buffer registers.

| ID | Name | Source | Rule |
|----|------|--------|------|
| RVD-A1 | CmderrInhibit | spec 3.12.6, 3.12.7 (cmderr) | while cmderr is non-zero a write to command starts no command |
| RVD-A2 | CmderrSticky | spec 3.12.6 (cmderr is R/W1C) | cmderr only changes by being set from 0 or by writing 1s to its bits in abstractcs |
| RVD-A3 | BusyCmderr | spec 3.12.6, 3.12.7, 3.12.11 | writing command, abstractauto, a data or a progbuf register while a command is executing sets cmderr to 1 (busy) and changes nothing |
| RVD-A4 | UnsupportedCmdType | spec 3.6.1 (Table 3.2), 3.6 | a command with a reserved cmdtype is not started and sets cmderr to 2 (not supported) |
| RVD-A5 | BadAarsize | spec 3.6.1.1 (aarsize), 3.6 | an Access Register transfer with a reserved aarsize (not 2, 3 or 4) is not started and sets cmderr |
| RVD-A6 | NoSuchRegister | spec 3.6.1.1, Table 3.3 | an Access Register transfer to a register number that does not exist (0x1040 - 0xbfff) sets cmderr to 3 (exception) |
| RVD-A7 | DataRetained | spec 3.12.11, 3.12.12 | data and progbuf registers read back the last value written, until a command may have changed them |
| RVD-A8 | CommandCompletes | spec 3.6 (busy), limit defined here | a command that has started is not busy for longer than the command limit |
| RVD-A9 | AutoexecTriggers | spec 3.12.8 | an access to a data / progbuf word whose abstractauto bit is 1 executes command again, and one whose bit is 0 does not |
| RVD-A10 | AbstractcsFields | spec 3.12.6 | abstractcs: datacount is 1 to 12, progbufsize at most 16, both constant, cmderr is not 6 and the reserved bits read 0 |

## System bus access (RVD-S*)

Rules about sbcs, sbaddress and sbdata.

| ID | Name | Source | Rule |
|----|------|--------|------|
| RVD-S1 | SbcsFields | spec 3.12.18 | sbcs: sbversion is 0 or 1 and the reserved bits 28:23 read 0 |
| RVD-S2 | SbBusyError | spec 3.12.18 (sbbusyerror), 3.12.19, 3.12.23 | a bus access initiated or an sbdata read while sbbusy is 1 sets sbbusyerror and does nothing else |
| RVD-S3 | SbErrorSticky | spec 3.12.18 (sberror, sbbusyerror are R/W1C) | sberror and sbbusyerror stay set until cleared by writing 1 to them in sbcs |
| RVD-S4 | SbNoAccessOnError | spec 3.12.18, 3.12.23 | no system bus access starts while sberror or sbbusyerror is set |
| RVD-S5 | SbUnsupportedSize | spec 3.12.18 (sbaccess) | an access with an unsupported sbaccess is not performed and sets sberror to 4 |
| RVD-S6 | SbReadOnAddr | spec 3.12.18 (sbreadonaddr), 3.12.19 | a write to sbaddress0 starts a bus read at the new address iff sbreadonaddr is set |
| RVD-S7 | SbWriteOnData | spec 3.12.23 | a write to sbdata0 performs a bus write of the new data to sbaddress |
| RVD-S8 | SbReadOnData | spec 3.12.18 (sbreadondata), 3.12.23 | a read of sbdata0 starts a bus read at sbaddress iff sbreadondata is set |
| RVD-S9 | SbAutoincrement | spec 3.12.18 (sbautoincrement) | after a successful bus access sbaddress is incremented by the access size iff sbautoincrement is set |

## Run control and resets (RVD-R*)

Rules about halt, resume, reset and halt-on-reset of harts.

| ID | Name | Source | Rule |
|----|------|--------|------|
| RVD-R1 | HaltResponse | spec 3.5 (response in less than one second; limit defined here) | a running, available selected hart halts within the response limit after haltreq is written 1 |
| RVD-R2 | ResumeResponse | spec 3.5, C.1.1 (limit defined here) | a halted selected hart resumes and sets its resume ack within the response limit after resumereq is written 1 |
| RVD-R3 | ResumeIgnoredWithHaltreq | spec 3.12.2 (resumereq) | resumereq is ignored when haltreq is written 1 in the same write |
| RVD-R4 | ResetSetsHavereset | spec 3.2 (havereset) | after ndmreset or hartreset has been asserted and deasserted every reset hart has its havereset bit set |
| RVD-R5 | AckHavereset | spec 3.2, 3.12.2 (ackhavereset) | writing ackhavereset clears havereset for the selected harts |
| RVD-R6 | HaltOnReset | spec 3.5, 4.5 (resethaltreq; limit defined here) | a hart whose halt-on-reset request is set halts when it comes out of reset |

## Hart in Debug Mode (RVD-C*)

Rules about dcsr, dpc and single step on entry to and exit from Debug Mode.

| ID | Name | Source | Rule |
|----|------|--------|------|
| RVD-C1 | DpcOnEntry | spec 4.8.2 (Table 4.3) | on entry to Debug Mode dpc is the address of the ebreak (ebreak) or of the next instruction (halt request, step, halt out of reset) |
| RVD-C2 | CauseMatchesReason | spec 4.8.1 (cause) | dcsr.cause reports why Debug Mode was entered (ebreak 1, haltreq 3, step 4, resethaltreq 5 or 3) |
| RVD-C3 | StepOneInstruction | spec 4.4 | with dcsr.step set a resumed hart executes exactly one instruction and re-enters Debug Mode with cause 4 |
| RVD-C4 | ResumeAtDpc | spec 4.8.2 | when resuming the program counter is the value of dpc |
| RVD-C5 | DcsrOnEntry | spec 4.8.1 (xdebugver, cause) | in Debug Mode dcsr.xdebugver is 4 and dcsr.cause is 1 to 5 |

## Debugger obligations (RVD-H*)

Rules about what the debugger (the DMI master) must do.

| ID | Name | Source | Rule |
|----|------|--------|------|
| RVD-H1 | OneAction | spec 3.12.2 | a write to dmcontrol writes 1 to at most one of resumereq, hartreset, ackhavereset, setresethaltreq, clrresethaltreq |
| RVD-H2 | ControlClearAtCommand | spec 3.6 | haltreq, resumereq and ackhavereset are 0 when an abstract command is started |
| RVD-H3 | NoChangeWhileBusy | spec 3.6, 3.12.2 | while a command is executing hartsel is not changed and haltreq, resumereq, ackhavereset, setresethaltreq, clrresethaltreq are not written 1 |
| RVD-H4 | HartselStableInReset | spec 3.12.2 (hartreset) | while hartreset is 1 the selected harts are not changed |
