// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Avalon Interface Specifications (Altera / Intel, version 22.3 read from docs.altera.com; `docs/ref/avalon/`):
//!
//! * [`mm`]: Avalon-MM host / agent signal bundles, the protocol checker (every rule of `docs/ref/avalon/rules.md` as a named
//!   [`mm::Rule`]), a Host (reads, writes, bursts, lock sequences; `waitrequest` with or without `waitrequestAllowance`, pipelined
//!   reads with `readdatavalid` or fixed latency, responses) and an Agent (memory with backpressure, latency spread, error windows).
//! * [`st`]: Avalon-ST source / sink with `readyLatency` and `readyAllowance`, packets (`startofpacket`, `endofpacket`, `empty`),
//!   `channel` and `error`; the checker ([`st::Rule`]), Source and Sink models.
//! * [`irq`]: interrupt sender / receiver (`irq` held until acknowledged). Conduit interfaces have no protocol (rules.md NC rows).
//! * [`bridge`]: Avalon-MM to AXI4 and AXI4 to Avalon-MM (`amba` models on the AXI side).
//!
//! Cycle contract (as `amba::types`): a model's registered drive for the coming cycle is `model.sig`; `model.clock(reset_n, &other.sig)`
//! consumes the other side's value at the edge and computes the next drive; the checkers are shown both at the same edge.
//! Addresses on the models' pins are word addresses (`addressUnits = words`, the agent's view).

pub mod bridge;
pub mod credit;
pub mod irq;
pub mod mm;
pub mod st;

/// Limit hook (crates/busmut, tools/mutate/run.sh): the limit `v` itself, or offset by the active `lit:<key>` mutation. Without the
/// `mutation` feature this is the identity.
#[cfg(feature = "mutation")]
#[inline]
pub(crate) fn lim(key: &str, v: u64) -> u64 {
    busmut::lim(key, v)
}
#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub(crate) fn lim(_key: &str, v: u64) -> u64 {
    v
}
