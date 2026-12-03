// SPDX-License-Identifier: GPL-3.0-or-later
//! Opt-in link-model options with no C counterpart (`docs/design/pcie-downshift.md`). Like `tl.rs` and `gen8.rs` they are
//! `configure_pcie` selectors outside the C range of `consts.rs`; every one defaults to off, and with it off the engine runs
//! exactly the C-exact path (the G3 oracle scenarios and `oracle/gen8.sh` are unchanged).

/// `CONFIG_TL_ALLOW_DOWNSHIFT` (`configure_pcie` value 1 = on): a speed change to a lower rate is a real downshift. Recovery.Speed
/// then also leaves 128b/130b for 8b/10b (target below Gen3), leaves flit mode (target below Gen6), clears the precoding
/// commit of a rate below Gen3 and returns the SI sublayer to 2-level signalling. Without it the engine's Recovery changes
/// only the observed rate for a target below Gen3 and keeps the coding it had (the documented upward-only behaviour).
/// 203 follows `gen8.rs` (202).
pub const CONFIG_TL_ALLOW_DOWNSHIFT: i32 = 203;

/// `CONFIG_TL_NEGOTIATE_WIDTH` (`configure_pcie` value 1 = on): Configuration negotiates the link width from the lanes that
/// work on both ends instead of keeping the configured one, and the data path then stripes over the negotiated lanes. The
/// failed-lane bitmap of `CONFIG_GEN6_LANE_FAIL` then applies at every rate and in Configuration (a failed lane drives
/// nothing and its receive side is ignored). 204 follows [`CONFIG_TL_ALLOW_DOWNSHIFT`].
pub const CONFIG_TL_NEGOTIATE_WIDTH: i32 = 204;

/// The width Configuration settles at under [`CONFIG_TL_NEGOTIATE_WIDTH`]: the widest of x16, x8, x4, x2, x1 (the widths of
/// `PL_LINK_CAP_MAX_LINK_WIDTH`; x12 is left out as `cfg_negotiated_width` has no code for it) that fits the lowest contiguous
/// lanes of `usable` (bit i = lane i works at both ends) and `max`. Lane 0 is the anchor (lane reversal is not modelled), so
/// the result is at least 1.
pub fn negotiated_width(usable: u32, max: i32) -> i32 {
    let contig = (!usable).trailing_zeros() as i32;
    [16, 8, 4, 2, 1].into_iter().find(|&w| w <= contig && w <= max).unwrap_or(1)
}

// ---- second batch (docs/design/pcie-downshift.md, section 4 on): every one is again a `configure_pcie` selector outside the
// ---- C range, default off.

/// `CONFIG_TL_LANE_REVERSAL` (value 1 = on): this end supports lane reversal. In Configuration.Lanenum.Wait an upstream port
/// (node != 0; node 0 is the downstream port of the back-to-back bench) whose lane 0 receives lane number N-1 reflects the lane
/// numbers it receives and, once Lanenum.Accept starts, reverses its logical lanes against the physical ones (the wrapper's
/// [`LANE_REVERSE`] register), so every later symbol, scrambler seed and flit column uses the logical lane. 205 follows
/// [`CONFIG_TL_NEGOTIATE_WIDTH`] (204, which it needs).
pub const CONFIG_TL_LANE_REVERSAL: i32 = 205;

/// `CONFIG_TL_X12` (value 1 = on): x12 joins the width ladder (x16, x12, x8, x4, x2, x1). Valid below the flit rates only: at
/// Gen6 and above a flit does not divide into 12 lanes, so x12 settles at x8 there (the width is decided in Configuration at the
/// rate the link was trained at, so this applies to the `Configuration` of a link trained at Gen6+ only).
pub const CONFIG_TL_X12: i32 = 206;

/// `CONFIG_TL_SPEED_EI` (value 1 = on): Recovery.Speed is modelled: after RcvrCfg of a speed change both ends send an EIOS
/// sequence, stay in electrical idle for at least [`SPEED_EI_MIN_NS`] (counted in symbol times of the rate left), switch the
/// rate and its coding, and run Recovery.RcvrLock and RcvrCfg again at the new rate, with a bounded RcvrLock
/// ([`SPEED_LOCK_TIMEOUT`] engine clocks). A lock that fails returns both ends to the previous rate (EIOS, electrical idle,
/// the old coding, RcvrLock and RcvrCfg at the old rate) and counts a fallback.
pub const CONFIG_TL_SPEED_EI: i32 = 207;

/// `CONFIG_TL_AUTONOMOUS` (value = byte offset of the PCI Express capability in this engine's configuration space, 0 = off): this
/// end may request a speed or width change on its own ([`crate::node::Engine::ltssm_autonomous_change`],
/// [`crate::node::Engine::ltssm_autonomous_width`]). It sets the Autonomous Change bit of its training sequences and refuses the
/// request when the capability's Hardware Autonomous Speed Disable (Link Control 2 bit 5) or Hardware Autonomous Width Disable
/// (Link Control bit 9) is set.
pub const CONFIG_TL_AUTONOMOUS: i32 = 208;

/// `CONFIG_TL_FAIL_RATE` (value = generation 1..8, 0 = off): fault injection for [`CONFIG_TL_SPEED_EI`]: when a speed change
/// commits this generation this end drives nothing and ignores its receiver in the new rate's Recovery.RcvrLock (a lane failure
/// at the new rate; lane 0 cannot be failed with `CONFIG_GEN6_LANE_FAIL`, so the knob fails the rate).
pub const CONFIG_TL_FAIL_RATE: i32 = 209;

/// Wrapper register (outside the C map, like `CONFIG_TL_*`): the width of the lane reversal, 0 = off. With a width W the model's
/// lane l (< W) is the physical lane W-1-l, on the pins in and out and in the electrical idle bits.
pub const LANE_REVERSE: u32 = 211;

/// Minimum electrical idle of Recovery.Speed after a successful speed negotiation, nanoseconds: "at least 800 ns" after the
/// receivers entered electrical idle (PCIe Base 6.0 4.2.7.4.3, successful_speed_negotiation = 1b).
pub const SPEED_EI_MIN_NS: u64 = 800;

/// Minimum electrical idle of Recovery.Speed after an unsuccessful speed negotiation, nanoseconds: "at least 6 us" (PCIe Base 6.0
/// 4.2.7.4.3, successful_speed_negotiation = 0b). The fallback after a failed RcvrLock at the new rate is such an entry: the
/// variable is reset on every entry to Recovery.RcvrLock and set only by a completed RcvrCfg. The spec also bounds the idle by
/// "no longer than an additional 1 ms".
pub const SPEED_EI_MIN_FALLBACK_NS: u64 = 6000;

/// Engine clocks a speed change's RcvrLock at the new rate may take before the fallback (the specification's 24 ms is out of
/// reach of a symbol-clocked model; this is a bound that keeps a failure test short).
pub const SPEED_LOCK_TIMEOUT: i32 = 4096;

/// Symbol times (engine clocks) in [`SPEED_EI_MIN_NS`] at TS data rate `rate` (the rate being left): one symbol is 10 bits at
/// 2.5 and 5 GT/s (8b/10b), 8 bits at the 128b/130b rates and the model's higher ones, so 4 ns, 2 ns, 1 ns, 0.5 ns, 0.25 ns,
/// 0.125 ns, 0.0625 ns and 0.03125 ns for Gen1..Gen8. Rounded up.
pub fn speed_ei_ticks(rate: i32) -> i32 {
    speed_ei_ticks_ns(rate, SPEED_EI_MIN_NS)
}

/// The symbol time of TS data rate `rate` in units of 1/32 ns: Gen1 128 (4 ns), Gen2 64, Gen3 32, Gen4 16, Gen5 8, Gen6 4, Gen7 2, Gen8 1.
pub fn symbol_time_32ns(rate: i32) -> u64 {
    match crate::ltssm_rate::ts_rate_to_gen(rate) {
        crate::ltssm_rate::PcieGen::Gen1 => 128u64,
        crate::ltssm_rate::PcieGen::Gen2 => 64,
        crate::ltssm_rate::PcieGen::Gen3 => 32,
        crate::ltssm_rate::PcieGen::Gen4 => 16,
        crate::ltssm_rate::PcieGen::Gen5 => 8,
        crate::ltssm_rate::PcieGen::Gen6 => 4,
        crate::ltssm_rate::PcieGen::Gen7 => 2,
        crate::ltssm_rate::PcieGen::Gen8 => 1,
    }
}

/// As [`speed_ei_ticks`] for a minimum of `ns` nanoseconds (the fallback uses [`SPEED_EI_MIN_FALLBACK_NS`]).
pub fn speed_ei_ticks_ns(rate: i32, ns: u64) -> i32 {
    (ns * 32).div_ceil(symbol_time_32ns(rate)) as i32
}

/// [`negotiated_width`] with the options of the second batch: `x12` puts x12 between x16 and x8; `no_x12` at flit rates is the
/// caller's decision (it passes `x12 = false`).
pub fn negotiated_width_x12(usable: u32, max: i32, x12: bool) -> i32 {
    let contig = (!usable).trailing_zeros() as i32;
    let ladder: &[i32] = if x12 { &[16, 12, 8, 4, 2, 1] } else { &[16, 8, 4, 2, 1] };
    ladder.iter().copied().find(|&w| w <= contig && w <= max).unwrap_or(1)
}
