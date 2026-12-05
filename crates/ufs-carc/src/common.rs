// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared plumbing of the ufs foreign modules: port lookup, violation printing, word serialisation.

use carcilator_rt::foreign::{Init, Io};
use periph::Violation;
use periph::rules::HasId;
use std::collections::VecDeque;
use ufs::upiu::{from_words, to_words};

pub fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("ufs: instance {} has no input port `{n}`", init.instance))
}

pub fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("ufs: instance {} has no output port `{n}`", init.instance))
}

pub fn bit(io: &Io<'_>, i: usize, x_as: bool) -> bool {
    if io.input_has_x(i) { x_as } else { io.input_u64(i) & 1 != 0 }
}

/// Violation printing for one instance; every violation is printed (the runs are short).
pub struct Reporter {
    pub name: String,
    pub total: u64,
    printed: usize,
}

impl Reporter {
    pub fn new(init: &Init<'_>) -> Reporter {
        Reporter { name: init.instance.to_string(), total: 0, printed: 0 }
    }
    /// Print the violations from index `self.printed` on.
    pub fn flush<R: HasId>(&mut self, io: &mut Io<'_>, v: &[Violation<R>]) {
        while self.printed < v.len() {
            io.print(&format!("UFS VIOLATION [{}] {}\n", self.name, v[self.printed]));
            self.printed += 1;
            self.total += 1;
        }
    }
}

/// Receive side of a word stream: collects words until `last` and hands out whole UPIUs.
#[derive(Default)]
pub struct WordRx {
    words: Vec<u32>,
}

impl WordRx {
    pub fn push(&mut self, valid: bool, data: u32, last: bool) -> Option<Vec<u8>> {
        if !valid {
            return None;
        }
        self.words.push(data);
        if last { Some(from_words(&std::mem::take(&mut self.words))) } else { None }
    }
    pub fn clear(&mut self) {
        self.words.clear();
    }
}

/// Transmit side of a word stream: one word per call.
#[derive(Default)]
pub struct WordTx {
    cur: VecDeque<u32>,
}

impl WordTx {
    pub fn busy(&self) -> bool {
        !self.cur.is_empty()
    }
    pub fn load(&mut self, bytes: &[u8]) {
        self.cur.extend(to_words(bytes));
    }
    /// (valid, data, last)
    pub fn next(&mut self) -> (bool, u32, bool) {
        match self.cur.pop_front() {
            Some(w) => (true, w, self.cur.is_empty()),
            None => (false, 0, false),
        }
    }
    pub fn clear(&mut self) {
        self.cur.clear();
    }
}
