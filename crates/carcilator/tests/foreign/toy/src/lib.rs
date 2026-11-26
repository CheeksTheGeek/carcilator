// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Toy foreign models for `crates/carcilator/tests/foreign.rs`.

use carcilator_rt::foreign::{Foreign, Init, Io};

/// A clocked counter: `q` advances by the `Step` parameter on each edge while `en` is 1, starts at `+CTR_START=<n>`, goes X while
/// `en` is unknown, and requests `$finish` once it reaches 20.
pub struct Ctr {
    step: u64,
    q: u64,
    tag: String,
    en: usize,
}

impl Foreign for Ctr {
    const CLOCKED: bool = true;
    fn new(init: &Init<'_>) -> Self {
        let start = init.plusarg("CTR_START=").and_then(|s| s.parse().ok()).unwrap_or(0);
        Ctr {
            step: init.param_int("Step").unwrap_or(1) as u64,
            q: start,
            tag: format!("{}:{}", init.param_str("Tag").unwrap_or("?"), init.instance),
            en: init.input_index("en").expect("an `en` input"),
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(0, self.q);
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        if io.input_has_x(self.en) {
            io.set_output_x(0);
            return;
        }
        if io.input_u64(self.en) != 0 {
            self.q += self.step;
        }
        io.set_output(0, self.q);
        if self.q >= 20 {
            io.print(&format!("{} reached {} at {}\n", self.tag, self.q, io.time()));
            io.finish();
        }
    }
}

/// A combinational adder: `s = a + b`, X when an input holds an unknown bit.
pub struct Add;

impl Foreign for Add {
    const CLOCKED: bool = false;
    fn new(_init: &Init<'_>) -> Self {
        Add
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        if io.input_has_x(0) || io.input_has_x(1) {
            io.set_output_x(0);
            return;
        }
        io.set_output(0, io.input_u64(0).wrapping_add(io.input_u64(1)));
    }
}
