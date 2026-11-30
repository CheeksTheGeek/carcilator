<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
<!-- Generated from crates/scemi/src/rules.rs by tests/catalogue.rs: do not edit. -->
# SCE-MI rule catalogue

Every rule the `scemi` checkers report, with the section of the SCE-MI 2.4 standard it comes from (or `defined here` where the standard leaves a choice open). A fault run counts only when its own rule ID appears in the output.

## Pipes (`SCEMI-P-*`, sections 4.8 and 5.8)

| ID | Source | Rule |
|----|--------|------|
| `SCEMI-P-CFG-VIS` | 5.8.5.1.1 | VISIBILITY_MODE must be 1 (immediate) or 2 (deferred); the default 0 denotes an illegal pipe interface |
| `SCEMI-P-CFG-BUF` | 5.8.5.1.3 | BUFFER_MAX_ELEMENTS, if specified, must be greater than PAYLOAD_MAX_ELEMENTS |
| `SCEMI-P-CFG-THR` | 5.8.5.1.3 | NOTIFICATION_THRESHOLD must be 1 or BUFFER_MAX_ELEMENTS; all other values are an error |
| `SCEMI-P-CFG-GEOM` | defined here | BYTES_PER_ELEMENT and PAYLOAD_MAX_ELEMENTS must be at least 1 |
| `SCEMI-P-HDL-PAYLOAD` | 5.8.5.4 | an HDL-side send, receive, try_send or try_receive with num_elements above PAYLOAD_MAX_ELEMENTS is an error |
| `SCEMI-P-HDL-SYNC` | 5.8.5.4.1 | a sync_control above 0 on a pipe with IS_CLOCKED_INTF == 0 is an error |
| `SCEMI-P-ARG-COUNT` | defined here | num_elements must be at least 1 on every transfer call, and the data buffer must hold the requested elements from byte_offset |
| `SCEMI-P-DIR` | 5.8.2.1 | a send call belongs to an input pipe handle and a receive call to an output pipe handle |
| `SCEMI-P-FULL-ZERO` | 5.8.5.4 | a try_send on a pipe that holds BUFFER_MAX_ELEMENTS elements must return 0 |
| `SCEMI-P-CAPACITY` | 5.8.5.1.3 | a pipe never holds more than BUFFER_MAX_ELEMENTS elements |
| `SCEMI-P-ORDER` | 4.8.1 | the data sent by the producer is received by the consumer unchanged and in the same order |
| `SCEMI-P-EOM` | 4.8.8.1.2 | the eom flag is passed as sent and a consumer sees it only with the last element of the message |
| `SCEMI-P-DEFER-VIS` | 5.8.5.1.1 | in deferred visibility mode the consumer sees no element until the pipe is filled or flushed |
| `SCEMI-P-IMM-VIS` | 5.8.5.1.1 | in immediate visibility mode every element written by the producer is visible to the consumer at once |
| `SCEMI-P-FIG511` | 5.8.5.1.4 Figure 5.11 | every pipe operation takes the state transition, with the notify, that Figure 5.11 gives for its visibility mode |
| `SCEMI-P-FLUSH-DONE` | 5.8.4.3.1 | a flush completes only when the consumer has consumed every element sent before it; try_flush returns 1 exactly when the pipe is empty |
| `SCEMI-P-AUTOFLUSH` | 5.8.4.3.3 | with autoflush enabled a send with eom set has the effect of a flush call after it |
| `SCEMI-P-SHAPE` | 5.8.4.3.4 | a receive that asks for more elements than the producer sent before an eom or a flush returns fewer valid elements and leaves the pipe empty |
| `SCEMI-P-CB-CLEAR` | 5.8.5.3.3 | scemi_pipe_clear_notify_callback is an error for an unknown handle, an already removed callback or an expired one-time callback |
| `SCEMI-P-CB-ORDER` | 5.8.5.3.3 | eligible notify callbacks are called in the order of registration |
| `SCEMI-P-USER-DATA` | 5.8.5.3.4 | scemi_pipe_put_user_data with an invalid pipe handle or a NULL user_data is an error |
| `SCEMI-P-HANDLE` | 5.8.3 | a pipe handle must come from scemi_pipe_c_handle for an existing HDL endpoint path |

## Function-based interface (`SCEMI-F-*`, sections 4.7 and 5.6)

| ID | Source | Rule |
|----|--------|------|
| `SCEMI-F-TYPE` | 5.6.1.3 Table 5.3 | DPI formal argument types are limited to byte, shortint, int, longint (signed or unsigned), bit, packed bit and logic vectors, string and packed structs |
| `SCEMI-F-STR-DIR` | 5.6.1.3.2 | a string argument is allowed on import DPI-C functions only, never on exports |
| `SCEMI-F-TASK-CTX` | 5.6.2.1 | an exported task may be called only from a context imported function or task call chain |
| `SCEMI-F-TASK-TIME` | 5.6.2.1 | an imported task call chain executes in zero simulation time or delta time |
| `SCEMI-F-NEST` | 5.6.2.3 | two levels of DPI nesting (an import that calls an export) are supported; deeper nesting is undefined |
| `SCEMI-F-SCOPE-EARLY` | 5.6.2.4 note | scope related DPI utility functions cannot be called before design elaboration is complete |
| `SCEMI-F-PAIR-NAME` | 5.6.3.1.1 | an HVL-side function is named the HDL-side name with the prefix (default svc_) in front |
| `SCEMI-F-PAIR-RET` | 5.6.3.1.2 | the return types of the HVL-side and HDL-side paired functions match |
| `SCEMI-F-PAIR-ARGS` | 5.6.3.1.3 | the arguments of a pair are the same, in the same order, with one additional chandle first argument on the HVL side |
| `SCEMI-F-FUNC-ONLY` | 5.6.3.1.4 | SV-Connect is defined for functions only, not tasks |
| `SCEMI-F-USER-KEY` | 5.6.2.4 | svGetUserData returns what svPutUserData stored for the same scope and key, and nothing for another key |

## Macro-based interface (`SCEMI-M-*`, sections 4.4, 5.2 and 5.4)

| ID | Source | Rule |
|----|--------|------|
| `SCEMI-M-RDY-HOLD` | 5.2.1 note 1 | after TransmitReady or ReceiveReady has been asserted it cannot be removed until a data transfer has taken place |
| `SCEMI-M-RDY-DATA` | 5.2.1 note 2 | after TransmitReady has been asserted the data must be held constant until the transfer |
| `SCEMI-M-IN-READY` | 5.2.2.2 | software shall not send on a message input port for which no input-ready notification is outstanding |
| `SCEMI-M-IN-READY-PROP` | 5.2.2.2 | input-ready propagates on the first uclock rising edge after reset with ReceiveReady asserted and on the first one after each transfer with ReceiveReady asserted |
| `SCEMI-M-OUT-ORDER` | 5.2.3.3 | messages of one output port are delivered to software in the order they moved; different ports in the order of their transfer cclock |
| `SCEMI-M-CLK-NUM` | 5.2.4.1 | two SceMiClockPort instances must not share a ClockNum |
| `SCEMI-M-CLK-PHASE` | 5.2.4.3 | it is an error if Phase >= DutyHi + DutyLo |
| `SCEMI-M-CLK-RATIO` | 5.2.4 | ratios are relative to the fastest controlled clock (1/1); a ratio below 1/1 or with a zero term is not allowed |
| `SCEMI-M-CLK-BINDING` | 5.2.5.1 | every SceMiClockControl names exactly one SceMiClockPort by ClockNum |
| `SCEMI-M-CLK-RESET` | 5.2.4.4 | Creset starts low, rises, stays high for at least max(ResetCycles) cclock edges, then goes low for the rest of the run |
| `SCEMI-M-CLK-FORCED` | 5.2.4.4 | while Creset is asserted cclock edges are forced regardless of ReadyForCclock |
| `SCEMI-M-CLK-ALIGN` | 5.2.4.5 | all cclocks align on the first uclock rising edge after Creset falls and every cclock edge occurs on a uclock edge |
| `SCEMI-M-CLK-ENABLE` | 5.2.5.2 | CclockEnabled is asserted only if every ReadyForCclock is asserted, and an edge is disabled just in time |
| `SCEMI-M-CLK-DONTCARE` | 5.2.5.2 | CclockEnabled is always 0 for a negedge-active don't care duty cycle and CclockNegEdgeEnabled always 0 for a posedge-active one |
| `SCEMI-M-CLK-STOP` | 4.4.4 | when one transactor stops controlled time, all controlled clocks stop in unison |
| `SCEMI-M-STAMP` | 5.4.5.2 | the cycle stamp of an output message is the count of 1/1 cclock cycles since the end of Creset: 0 while Creset is asserted, 1 at the point of alignment |
| `SCEMI-M-BINDING` | 5.4.3.5 | binding a port needs a transactor name and port name that exist; a match shall be found or it is an error |
| `SCEMI-M-MSG-INDEX` | 5.4.5.2 | word and bit indexes into a SceMiMessageData must lie inside its width |
| `SCEMI-M-MSG-WIDTH` | 5.4.5.1 | a SceMiMessageData can only be sent on a port of its own width |
| `SCEMI-M-PARAM-RO` | 5.4.4.5 | the predefined parameter attributes of Table 5.1 are read-only and an unknown object kind, index or attribute is an error |
| `SCEMI-M-PARAM-LATE` | 5.4.4 | parameters must be overridden before SceMi::Init; later overriding has no effect |
| `SCEMI-M-VERSION` | 5.4.3.1 | SceMi::Init with a version the infrastructure does not support is an error |
| `SCEMI-M-SEND-RX` | 5.4.7.1 | the message data object handed to a receive callback must not be passed to Send |
