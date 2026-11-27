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
