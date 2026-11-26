// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Foreign modules: a SystemVerilog module whose body is a Rust type (`docs/design/foreign.md`).
//!
//! ```systemverilog
//! (* carc_foreign = "mycrate::Counter", carc_clock = "clk" *)
//! module Counter #(parameter int Step = 1) (input clk, input [7:0] d, output [7:0] q);
//! endmodule
//! ```
//!
//! ```ignore
//! use carcilator_rt::foreign::{Foreign, Init, Io};
//! pub struct Counter { step: u64, q: u64 }
//! impl Foreign for Counter {
//!     const CLOCKED: bool = true;
//!     fn new(init: &Init<'_>) -> Self { Counter { step: init.param_int("Step").unwrap_or(1) as u64, q: 0 } }
//!     fn eval(&mut self, io: &mut Io<'_>) { self.q = self.q.wrapping_add(self.step); io.set_output(0, self.q); }
//! }
//! ```
//!
//! Each instance is its own value, owned by the model's [`Context`] (no global registry), built at time 0 with the instance's
//! hierarchical name, its parameter values and the run's plusargs. Inputs are read as four-state planes (LRM encoding: a set
//! unknown bit with a clear value bit is X, with a set value bit Z) or as two-state values; outputs are set the same ways.

use crate::context::Context;
use crate::native::bitvec::BitVec;

/// A Rust model behind a foreign module.
pub trait Foreign: Send + 'static {
    /// `true`: evaluated on the edge of the declaration's `carc_clock` input, outputs applied like nonblocking assignments.
    /// `false`: combinational, evaluated whenever an input changes, outputs applied at once. Must match the declaration (checked when
    /// the model is compiled).
    const CLOCKED: bool;
    /// Build the instance (time 0, before any evaluation).
    fn new(init: &Init<'_>) -> Self
    where
        Self: Sized;
    /// The outputs at time 0, before the first evaluation (default: none set, so they stay X until the first one).
    fn reset(&mut self, _io: &mut Io<'_>) {}
    /// One evaluation: read the inputs, set the outputs.
    fn eval(&mut self, io: &mut Io<'_>);
}

/// A parameter value of the instance.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    /// An integral parameter (its value as `i64`; X/Z bits read as 0).
    Int(i64),
    /// A `string` parameter.
    Str(String),
}

/// What [`Foreign::new`] gets.
pub struct Init<'a> {
    /// Hierarchical name of the instance (`%m`).
    pub instance: &'a str,
    params: &'a [(&'a str, Param)],
    inputs: &'a [&'a str],
    outputs: &'a [&'a str],
    args: &'a [String],
}

impl<'a> Init<'a> {
    /// The view the generated model builds (also usable in a model's own tests).
    pub fn new(
        instance: &'a str,
        params: &'a [(&'a str, Param)],
        inputs: &'a [&'a str],
        outputs: &'a [&'a str],
        args: &'a [String],
    ) -> Self {
        Init {
            instance,
            params,
            inputs,
            outputs,
            args,
        }
    }

    /// Every parameter, in declaration order.
    pub fn params(&self) -> &[(&'a str, Param)] {
        self.params
    }

    /// The value of parameter `name`.
    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    /// The value of integral parameter `name`.
    pub fn param_int(&self, name: &str) -> Option<i64> {
        match self.param(name)? {
            Param::Int(v) => Some(*v),
            Param::Str(_) => None,
        }
    }

    /// The value of string parameter `name`.
    pub fn param_str(&self, name: &str) -> Option<&str> {
        match self.param(name)? {
            Param::Str(s) => Some(s),
            Param::Int(_) => None,
        }
    }

    /// The names of the input ports, in declaration order (the indices of [`Io::input`]).
    pub fn inputs(&self) -> &[&'a str] {
        self.inputs
    }

    /// The names of the output ports, in declaration order (the indices of [`Io::set_output`]).
    pub fn outputs(&self) -> &[&'a str] {
        self.outputs
    }

    /// Index of input `name`.
    pub fn input_index(&self, name: &str) -> Option<usize> {
        self.inputs.iter().position(|n| *n == name)
    }

    /// Index of output `name`.
    pub fn output_index(&self, name: &str) -> Option<usize> {
        self.outputs.iter().position(|n| *n == name)
    }

    /// `$test$plusargs(name)`: does any `+arg` start with `name`?
    pub fn test_plusarg(&self, name: &str) -> bool {
        self.plus().any(|a| a.starts_with(name))
    }

    /// The text after `+name` of the first plusarg that starts with `name` (`$value$plusargs("<name>%s")`).
    pub fn plusarg(&self, name: &str) -> Option<&'a str> {
        self.plus().find_map(|a| a.strip_prefix(name))
    }

    fn plus(&self) -> impl Iterator<Item = &'a str> {
        self.args.iter().filter_map(|a| a.strip_prefix('+'))
    }
}

/// What a control request asks for after the evaluation (the generated module acts on it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum Control {
    /// Go on.
    #[default]
    Run = 0,
    /// `$stop`.
    Stop = 1,
    /// `$finish`.
    Finish = 2,
    /// `$fatal`.
    Fatal = 3,
}

/// The ports of one evaluation.
pub struct Io<'a> {
    ins: &'a [&'a BitVec],
    outs: &'a mut [BitVec],
    set: &'a mut [bool],
    ctx: &'a mut Context,
    ctl: Control,
}

impl<'a> Io<'a> {
    /// The view the generated model builds: `ins` the input values, `outs` the outputs (their current values), `set` which outputs
    /// the evaluation set.
    pub fn new(
        ins: &'a [&'a BitVec],
        outs: &'a mut [BitVec],
        set: &'a mut [bool],
        ctx: &'a mut Context,
    ) -> Self {
        Io {
            ins,
            outs,
            set,
            ctx,
            ctl: Control::Run,
        }
    }

    /// Number of input ports.
    pub fn inputs(&self) -> usize {
        self.ins.len()
    }

    /// Input `i` as four-state planes.
    pub fn input(&self, i: usize) -> &BitVec {
        self.ins[i]
    }

    /// Input `i` as a two-state value: its low 64 bits, an unknown bit read as 0.
    pub fn input_u64(&self, i: usize) -> u64 {
        let b = self.ins[i];
        let v = b.val_plane().first().copied().unwrap_or(0);
        let u = b.unk_plane().first().copied().unwrap_or(0);
        v & !u
    }

    /// Does input `i` hold an unknown (X or Z) bit?
    pub fn input_has_x(&self, i: usize) -> bool {
        self.ins[i].unk_plane().iter().any(|w| *w != 0)
    }

    /// Width of output `i`.
    pub fn output_width(&self, i: usize) -> u32 {
        self.outs[i].width()
    }

    /// Set output `i` to a two-state value (bits above its width dropped, the rest 0).
    pub fn set_output(&mut self, i: usize, v: u64) {
        let w = self.outs[i].width();
        self.outs[i] = BitVec::from_u64(w, v);
        self.set[i] = true;
    }

    /// Set output `i` to four-state planes (limbs, least significant first; missing limbs 0).
    pub fn set_output_planes(&mut self, i: usize, val: &[u64], unk: &[u64]) {
        let w = self.outs[i].width();
        self.outs[i] = BitVec::from_planes(w, val, unk);
        self.set[i] = true;
    }

    /// Set output `i` all X.
    pub fn set_output_x(&mut self, i: usize) {
        let w = self.outs[i].width();
        self.outs[i] = BitVec::all_x(w);
        self.set[i] = true;
    }

    /// Simulation time, in the model's time precision.
    pub fn time(&self) -> u64 {
        self.ctx.time
    }

    /// Print through the simulator's output, in order with `$display`.
    pub fn print(&mut self, s: &str) {
        self.ctx.print(s.as_bytes());
    }

    /// `$finish` after this evaluation.
    pub fn finish(&mut self) {
        self.ctl = Control::Finish;
    }

    /// `$stop` after this evaluation.
    pub fn stop(&mut self) {
        self.ctl = Control::Stop;
    }

    /// `$fatal` after this evaluation, `msg` printed first.
    pub fn fatal(&mut self, msg: &str) {
        self.ctx.print(msg.as_bytes());
        if !msg.ends_with('\n') {
            self.ctx.print(b"\n");
        }
        self.ctl = Control::Fatal;
    }

    /// The control request of this evaluation.
    pub fn control(&self) -> Control {
        self.ctl
    }
}

/// The instances of one model ([`Context::foreign`]).
#[derive(Default)]
pub struct Slots(Vec<Box<dyn std::any::Any + Send>>);

impl std::fmt::Debug for Slots {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Slots({} instances)", self.0.len())
    }
}

/// Build an instance of `T` (the generated `initial` block of a foreign module): its handle.
pub fn create<T: Foreign>(
    ctx: &mut Context,
    instance: &str,
    params: &[(&str, Param)],
    inputs: &[&str],
    outputs: &[&str],
) -> i32 {
    let args = ctx.command_args.clone();
    let t = T::new(&Init::new(instance, params, inputs, outputs, &args));
    ctx.foreign.0.push(Box::new(t));
    (ctx.foreign.0.len() - 1) as i32
}

/// One evaluation of instance `h` (`reset`: the time-0 outputs instead): updates `outs` (only the outputs the model set) and returns
/// the control request.
pub fn eval<T: Foreign>(
    ctx: &mut Context,
    h: i32,
    reset: bool,
    ins: &[&BitVec],
    outs: &mut [&mut BitVec],
) -> Control {
    let Some(slot) = usize::try_from(h).ok().filter(|i| *i < ctx.foreign.0.len()) else {
        panic!("carcilator: foreign instance handle {h} was never created");
    };
    let mut boxed = std::mem::replace(
        &mut ctx.foreign.0[slot],
        Box::new(()) as Box<dyn std::any::Any + Send>,
    );
    let t = boxed
        .downcast_mut::<T>()
        .expect("carcilator: foreign instance handle of another type");
    let mut vals: Vec<BitVec> = outs.iter().map(|o| (**o).clone()).collect();
    let mut set = vec![false; outs.len()];
    let ctl = {
        let mut io = Io::new(ins, &mut vals, &mut set, ctx);
        if reset {
            t.reset(&mut io);
        } else {
            t.eval(&mut io);
        }
        io.control()
    };
    ctx.foreign.0[slot] = boxed;
    for ((o, v), s) in outs.iter_mut().zip(vals).zip(set) {
        if s {
            **o = v;
        }
    }
    ctl
}

/// An integral DPI argument as `i64` (the known bits; a parameter of the generated creating call).
pub fn int_of(b: &BitVec) -> i64 {
    let v = b.val_plane().first().copied().unwrap_or(0);
    let u = b.unk_plane().first().copied().unwrap_or(0);
    let w = b.width();
    let x = v & !u;
    if w == 0 || w >= 64 {
        x as i64
    } else {
        ((x << (64 - w)) as i64) >> (64 - w)
    }
}

/// A 32-bit `int` result (handle or control code) as the DPI wrapper returns it.
pub fn int_bits(v: i32) -> BitVec {
    BitVec::from_u64(32, u64::from(v as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Acc {
        step: u64,
        q: u64,
        name: String,
    }

    impl Foreign for Acc {
        const CLOCKED: bool = true;
        fn new(init: &Init<'_>) -> Self {
            Acc {
                step: init.param_int("Step").unwrap_or(1) as u64,
                q: init
                    .plusarg("ACC_START=")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                name: init.instance.to_string(),
            }
        }
        fn reset(&mut self, io: &mut Io<'_>) {
            io.set_output(0, self.q);
        }
        fn eval(&mut self, io: &mut Io<'_>) {
            if io.input_has_x(0) {
                io.set_output_x(0);
                return;
            }
            self.q = self.q.wrapping_add(self.step * io.input_u64(0));
            io.set_output(0, self.q);
            if self.q >= 10 {
                io.print(&format!("{} done\n", self.name));
                io.finish();
            }
        }
    }

    #[test]
    fn two_instances_keep_their_own_state_and_read_params_and_plusargs() {
        let mut ctx = Context::new();
        ctx.command_args = vec!["+ACC_START=3".to_string()];
        let a = create::<Acc>(&mut ctx, "t.a", &[("Step", Param::Int(2))], &["en"], &["q"]);
        let b = create::<Acc>(&mut ctx, "t.b", &[("Step", Param::Int(5))], &["en"], &["q"]);
        let one = BitVec::from_u64(1, 1);
        let mut qa = BitVec::all_x(8);
        let mut qb = BitVec::all_x(8);
        assert_eq!(
            eval::<Acc>(&mut ctx, a, true, &[&one], &mut [&mut qa]),
            Control::Run
        );
        assert_eq!(qa.val_plane()[0], 3);
        assert_eq!(
            eval::<Acc>(&mut ctx, a, false, &[&one], &mut [&mut qa]),
            Control::Run
        );
        assert_eq!(
            eval::<Acc>(&mut ctx, b, false, &[&one], &mut [&mut qb]),
            Control::Run
        );
        assert_eq!((qa.val_plane()[0], qb.val_plane()[0]), (5, 8));
        assert_eq!(
            eval::<Acc>(&mut ctx, b, false, &[&one], &mut [&mut qb]),
            Control::Finish
        );
        // an unknown input reaches the model
        let x = BitVec::all_x(1);
        eval::<Acc>(&mut ctx, a, false, &[&x], &mut [&mut qa]);
        assert!(qa.unk_plane()[0] != 0);
        assert_eq!(int_of(&BitVec::from_u64(8, 0xff)), -1);
        assert_eq!(int_of(&BitVec::from_u64(64, 7)), 7);
    }
}
