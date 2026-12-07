// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Inter-Domain time synchronization computations (USB4 7.4.2, Equations 7-14 .. 7-20): what an Inter-Domain Time Initiator (IDTI) Port computes from an Inter-Domain Time Sync
//! Handshake with an Inter-Domain Time Responder (IDTR) Port and the Follow-Up Packet it sends, so that every Router of the Domain can compute the Inter-Domain Host Router Time.
//! Times are nanoseconds, the frequency offsets `F` are the 2^-41 fixed point values of the registers (Equation 7-4: F = (f - 1) * 2^41, `f` the frequency ratio).
//!
//! Notation of the specification: `U_i` the Upstream Facing Port and `H_i` the Host Router of the Domain of the IDTI Port, `D_j` the Downstream Facing Port of the IDTR Port
//! and `H_j` the Host Router of its Domain, `H_g` the Inter-Domain Time Source.

/// 2^41: the frequency offset registers count in units of 2^-41.
pub const TWO41: f64 = 2_199_023_255_552.0;

/// The frequency ratio of a frequency offset register value.
pub fn ratio(f: f64) -> f64 {
    1.0 + f / TWO41
}

/// The frequency offset register value of a frequency ratio (Equation 7-4, 7-6, 7-16).
pub fn offset_of_ratio(r: f64) -> f64 {
    (r - 1.0) * TWO41
}

/// Equation 7-14: the Inter-Domain Time Stamp, a `t4` stamp of the Local Clock of `U_i` translated to Host Router time of Domain i:
/// `t_last + O(U,H) + (t4 - t_last) * 2^41 / (2^41 + F(U,H))`.
pub fn id_time_stamp(t_last_u: f64, o_u_h: f64, t4: f64, f_u_h: f64) -> f64 {
    t_last_u + o_u_h + (t4 - t_last_u) * TWO41 / (TWO41 + f_u_h)
}

/// Equation 7-15 / 7-16: the frequency offset between the Host Router of the Domain with the IDTI Port and the Inter-Domain Time Source:
/// `f(H_i,H_g) = f(U_i,D_j) * f(D_j,H_j) * f(H_j,H_g) / f(U_i,H_i)`, returned as `F(H_i,H_g)`. Inputs: the frequency ratio `f(U_i,D_j)` of the Inter-Domain Link, the offsets
/// `F(D_j,H_j)` and `F(H_j,H_g)` of the Follow-Up Packet and `F(U_i,H_i)` of the Domain.
pub fn freq_offset_hi_hg(f_ui_dj: f64, f_dj_hj: f64, f_hj_hg: f64, f_ui_hi: f64) -> f64 {
    offset_of_ratio(f_ui_dj * ratio(f_dj_hj) * ratio(f_hj_hg) / ratio(f_ui_hi))
}

/// Equation 7-17: the time offset the IDTR Port sends in the Follow-Up Packet: `O(D_j,H_j) - (t3 - t_last(U_j)) * F(D_j,H_j) / (2^41 + F(D_j,H_j))`.
pub fn time_offset_from_idtr(o_dj_hj: f64, t3: f64, t_last_uj: f64, f_dj_hj: f64) -> f64 {
    o_dj_hj - (t3 - t_last_uj) * f_dj_hj / (TWO41 + f_dj_hj)
}

/// Equation 7-18: the time offset between the IDTI Port and the Inter-Domain Time Source's Domain Host Router: `O(U_i,D_j) + phi_j`.
pub fn time_offset_di_hj(o_ui_dj: f64, phi_j: f64) -> f64 {
    o_ui_dj + phi_j
}

/// Inputs of Equation 7-19 / 7-20 (all times in ns, offsets as in the specification).
#[derive(Clone, Copy, Debug)]
pub struct IdInputs {
    /// `t4[n]`: the time stamp of the Inter-Domain handshake at `U_i`.
    pub t4: f64,
    /// `t_last(U_i)` and `O(U_i,H_i)`, `F(U_i,H_i)`: the last computation of the Upstream Facing Port in its own Domain.
    pub t_last_ui: f64,
    pub o_ui_hi: f64,
    pub f_ui_hi: f64,
    /// `O(D_i,H_j)` of Equation 7-18.
    pub o_di_hj: f64,
    /// `O(U_i,H_j)`: the time offset from `H_j`'s Domain Host Router as computed from the Inter-Domain handshake (Equation 7-18 for `U_i`).
    pub o_ui_hj: f64,
    /// `t_last-id` of the Follow-Up Packet (IDTimeStamp), `O(H_j,H_g)` and `F(H_j,H_g)` (TimeOffsetFromInterDomainHR, FreqOffsetFromInterDomainHR).
    pub t_last_id: f64,
    pub o_hj_hg: f64,
    pub f_hj_hg: f64,
}

/// Equation 7-19: the time offset between the Host Router of the Domain with the IDTI Port and the Inter-Domain Time Source.
pub fn time_offset_hi_hg(x: &IdInputs) -> f64 {
    x.o_di_hj + x.o_hj_hg - x.o_ui_hi + (x.t4 - x.t_last_ui) * x.f_ui_hi / (TWO41 + x.f_ui_hi) - (x.t4 - x.t_last_id + x.o_ui_hj) * x.f_hj_hg / (TWO41 + x.f_hj_hg)
}

/// Equation 7-20: the Inter-Domain Host Router Time at `t_now` (the Local Clock of the Router): `t_last-id + O(H_i,H_g) + (t_h - t_last-id) / (1 + F(H_i,H_g) / 2^41)` with `t_h` the
/// Host Router Time of the Domain (Equation 7-13).
pub fn inter_domain_host_router_time(t_now: f64, t_last_u: f64, o_u_h: f64, f_u_h: f64, t_last_id: f64, o_hi_hg: f64, f_hi_hg: f64) -> f64 {
    let t_h = t_last_u + o_u_h + (t_now - t_last_u) / ratio(f_u_h);
    t_last_id + o_hi_hg + (t_h - t_last_id) / ratio(f_hi_hg)
}
