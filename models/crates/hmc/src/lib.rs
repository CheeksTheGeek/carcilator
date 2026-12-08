// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Hybrid Memory Cube (HMC) models, simulator independent. Specification: Hybrid Memory Cube Specification 2.1 (Pub. 10/15); `docs/ref/hmc/README.md` is the cited extraction.
//!
//! * `crc`, `cmd`, `pkt`: the Koopman CRC, the command tables and the packet codec (revision 2.1 and, for interoperability with openHMC, revision 1.1).
//! * `addr`, `atomic`, `mem`: the vault / bank address map, the atomic operations and the cube memory.
//! * `link`: one end of a link: link master and link slave with sequence numbers, retry pointers, the retry buffer, IRTRY sequences and token flow control.
//! * `phy`: lane serialization, scrambler (PRBS31 / PRBS15), TS1 training character, run length limit, lane reversal and polarity (`Tx`, `LineChk`; the PH rules). The initialization / power timing is judged at pin level by `chk` (`timing_gen`).
//! * `cube`, `host`: a cube (link slave + vault execution + link master) and a host (tags, tokens, traffic).
//! * `chk`: the rule checker; `rules`: the cited rule catalogue; `rules_since`: the revision history of each rule.

#![allow(clippy::needless_range_loop, clippy::manual_is_multiple_of, clippy::collapsible_if, clippy::too_many_arguments, clippy::should_implement_trait)]

pub mod addr;
pub mod atomic;
pub mod chk;
pub mod cmd;
pub mod crc;
pub mod cube;
pub mod host;
pub mod link;
pub mod mem;
pub mod mutation;
pub mod phy;
pub mod pkt;
pub mod rules;
mod rules_since;
pub mod timing_gen;
