// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Helpers of the negative tests: build a good configuration, break one field, run the checker.

use usbclass::dev::{Dev, Function};
use usbclass::mon::Checker;
use usbclass::xfer::{Ev, Rate};

/// The configuration descriptor set of a function at `rate`.
pub fn cfg_of<F: Function>(f: F, rate: Rate) -> Vec<u8> {
    Dev::new(f, rate).config_desc()
}

/// Offset of the `nth` descriptor of `ty` (and, for class-specific descriptors, subtype `sub`).
pub fn find(cfg: &[u8], ty: u8, sub: Option<u8>, nth: usize) -> usize {
    let mut i = 0;
    let mut n = 0;
    while i < cfg.len() {
        let l = usize::from(cfg[i]);
        if cfg[i + 1] == ty && sub.is_none_or(|s| cfg[i + 2] == s) {
            if n == nth {
                return i;
            }
            n += 1;
        }
        i += l;
    }
    panic!("no descriptor type {ty:#x} sub {sub:?} number {nth}");
}

/// Set wTotalLength to the length of the set.
pub fn fix_total(cfg: &mut [u8]) {
    let n = cfg.len() as u16;
    cfg[2] = n as u8;
    cfg[3] = (n >> 8) as u8;
}

pub fn insert(cfg: &mut Vec<u8>, at: usize, d: &[u8]) {
    for (k, b) in d.iter().enumerate() {
        cfg.insert(at + k, *b);
    }
    fix_total(cfg);
}

pub fn remove(cfg: &mut Vec<u8>, at: usize) {
    let l = usize::from(cfg[at]);
    cfg.drain(at..at + l);
    fix_total(cfg);
}

/// The rule IDs the descriptor rules report for a configuration.
pub fn cfg_ids(cfg: &[u8]) -> Vec<&'static str> {
    Checker::for_config(cfg).ids()
}

/// The rule IDs after the events (the configuration announced first).
pub fn ev_ids(cfg: &[u8], evs: &[Ev]) -> Vec<&'static str> {
    let mut c = Checker::for_config(cfg);
    for (k, e) in evs.iter().enumerate() {
        c.ev(1000 * (k as u64 + 1), e);
    }
    c.finish(1_000_000);
    c.ids()
}

pub mod sweep;
