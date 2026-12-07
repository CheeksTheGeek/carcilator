// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The plain Rust functions behind the `import "DPI-C"` declarations of `rtl/scemi/scemi_macros.sv` (the macro-based interface):
//! registration of the macro instances, the samples of an edge, the evaluation of the edge with the host service, and what the
//! hardware drives. The `scemi_dpi_mi!` macro wraps them for the DPI module of a design.
//!
//! The violations the infrastructure finds are printed by [`crate::glue`] in the same `SCEMI VIOLATION ...` format as the pipes'.

use crate::glue;
use scemi::mi::{ClockSpec, Infra, MiFault};
use std::sync::Arc;

fn arg_value(prefix: &str) -> Option<String> {
    std::env::args().find_map(|a| a.strip_prefix(prefix).map(str::to_string))
}

/// `scemi_mi_cfg`: the uclock period, the fault of the model (`+SCEMI_MI_FAULT=<name>`) and the wait function of the host threads.
pub fn cfg(period_ps: u64) {
    let infra = Infra::global();
    let fault = arg_value("+SCEMI_MI_FAULT=").map_or(MiFault::None, |n| MiFault::from_name(&n).unwrap_or_else(|| panic!("unknown +SCEMI_MI_FAULT={n}")));
    infra.configure(period_ps, fault);
    infra.set_host_wait(Arc::new(|| {
        if let Some(c) = scemi::host::current() {
            c.sleep_ps(1);
        }
    }));
}

pub fn reg_in(path: &str, width: i32) -> i32 {
    Infra::global().reg_in_port(&glue::path_of_scope(path), width as u32) as i32
}
pub fn reg_out(path: &str, width: i32) -> i32 {
    Infra::global().reg_out_port(&glue::path_of_scope(path), width as u32) as i32
}
#[allow(clippy::too_many_arguments)]
pub fn reg_clock(path: &str, num: i32, rn: i32, rd: i32, hi: i32, lo: i32, phase: i32, rc: i32) -> i32 {
    let p = glue::path_of_scope(path);
    let name = p.rsplit('.').next().unwrap_or(&p).to_string();
    let spec = ClockSpec {
        name,
        num: num as u32,
        ratio_num: rn as u32,
        ratio_den: rd as u32,
        duty_hi: hi as u32,
        duty_lo: lo as u32,
        phase: phase as u32,
        reset_cycles: rc as u32,
    };
    Infra::global().reg_clock_port(spec) as i32
}
pub fn reg_ctl(num: i32, path: &str) -> i32 {
    Infra::global().reg_clock_control(num as u32, &glue::path_of_scope(path)) as i32
}

/// The 32 bit words (little endian word order) of a `bit [N:0]` as the DPI hands it over.
pub fn words_of(val: &[u64], nwords: usize) -> Vec<u32> {
    (0..nwords)
        .map(|i| {
            let w = val.get(i / 2).copied().unwrap_or(0);
            if i % 2 == 0 { w as u32 } else { (w >> 32) as u32 }
        })
        .collect()
}

/// The 64 bit planes of `words`.
pub fn planes_of(words: &[u32], nplanes: usize) -> Vec<u64> {
    let mut v = vec![0u64; nplanes];
    for (i, w) in words.iter().enumerate() {
        if i / 2 < nplanes {
            v[i / 2] |= u64::from(*w) << (32 * (i % 2));
        }
    }
    v
}

pub fn sample_in(id: i32, rr: bool, tr: bool, data: &[u32]) {
    Infra::global().sample_in(id as usize, rr, tr, data);
}
pub fn sample_out(id: i32, tr: bool, rr: bool, data: &[u32]) {
    Infra::global().sample_out(id as usize, tr, rr, data);
}
pub fn sample_ctl(id: i32, rdy: bool, rdyn: bool, en: bool, enn: bool, ureset: bool) {
    Infra::global().sample_ctl(id as usize, (rdy, rdyn), (en, enn), ureset);
}
pub fn sample_clock(id: i32, creset: bool) {
    Infra::global().sample_clock(id as usize, creset);
}
pub fn clock_edge(id: i32, t: u64, rising: bool) {
    Infra::global().clock_edge(id as usize, t, rising);
}

/// `scemi_mi_step`: evaluate uclock edge `e` (the first instance to arrive does it), run the host side, plan the next edge.
pub fn step(e: u64, t: u64) {
    let infra = Infra::global();
    if !infra.process(e, t) {
        return;
    }
    glue::service(t);
    infra.plan_next(e);
    glue::add_violations(infra.take_violations());
}

pub fn drive_in(id: i32) -> (bool, Vec<u32>) {
    Infra::global().drive_in(id as usize)
}
pub fn drive_out(id: i32) -> i32 {
    i32::from(Infra::global().drive_out(id as usize))
}
pub fn drive_ctl(id: i32) -> (bool, bool, bool) {
    Infra::global().drive_ctl(id as usize)
}
pub fn drive_clock(id: i32) -> (bool, bool, bool, bool, bool) {
    let d = Infra::global().drive_clock(id as usize);
    (d.creset, d.ureset, d.en_pos, d.en_neg, d.lvl_next)
}
