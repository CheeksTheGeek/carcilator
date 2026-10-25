// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Hooks for compiled code (`carc-codegen-rust`).
//!
//! The interpreter's scheduler (regions, threads, waiters, NBA queue, time queue) is the single
//! implementation of the dynamic schedule; generated Rust only replaces the *execution of op
//! sequences*. A body's blocks are cut into *segments*: a segment starts at pc 0 of a block, or
//! right after an op that pushes a frame (a call), and runs to the next such op or the end of the
//! block. When the scheduler is about to execute the op at `(block, pc)` and compiled code exists
//! for exactly that position, it calls the segment function instead of interpreting op by op.
//!
//! A segment function leaves the frame exactly as the interpreter would after the same ops
//! (`frame.vals` filled, `frame.pc` after the last executed op) so any segment can be skipped, and
//! the interpreter can always take over mid-block. Anything a segment does not implement itself it
//! delegates to [`Exec::op`], which runs the interpreter's own implementation of that op.

use crate::bitvec::BitVec;
use crate::interp::{Frame, Interp};
use crate::value::Value;
use carc_ir::{BlockId, Body, Idx, ValueId};

/// What a segment did.
pub enum SegExit {
    /// Keep scheduling: the interpreter looks at the frame stack again.
    Next,
    /// The thread is a fork child that reached its join block.
    ThreadDone,
}

/// Compiled segment.
pub type SegFn = for<'a, 'd> fn(&mut Exec<'a, 'd>) -> Result<SegExit, String>;

/// Compiled code of one body: segments indexed by block, each `(start pc, function)`.
pub struct CodeBody {
    /// Per block, the segments sorted by start pc.
    pub blocks: &'static [&'static [(u32, SegFn)]],
}

impl CodeBody {
    pub(crate) fn seg(&self, block: BlockId, pc: usize) -> Option<SegFn> {
        let segs = self.blocks.get(block.index())?;
        segs.iter()
            .find(|(s, _)| *s as usize == pc)
            .map(|(_, f)| *f)
    }
}

/// Which table a body belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyOwner {
    /// `design.defs[i]`.
    Def(usize),
    /// `design.packages[i]`.
    Pkg(usize),
    /// `design.classes[i]`.
    Class(usize),
}

/// The running thread as seen by a segment.
pub struct Exec<'a, 'd> {
    it: &'a mut Interp<'d>,
    tid: usize,
    frames: &'a mut Vec<Frame<'d>>,
}

impl<'a, 'd> Exec<'a, 'd> {
    pub(crate) fn new(it: &'a mut Interp<'d>, tid: usize, frames: &'a mut Vec<Frame<'d>>) -> Self {
        Exec { it, tid, frames }
    }

    /// Interpret the op at position `pc` of the current block. Returns true if the call stack
    /// changed (a callee frame was pushed); the segment must then return [`SegExit::Next`].
    pub fn op(&mut self, pc: usize) -> Result<bool, String> {
        let top = self.frames.len() - 1;
        let fr = &mut self.frames[top];
        let vid: ValueId = fr.body.blocks[fr.block].ops[pc];
        fr.pc = pc + 1;
        self.it.exec_op_native(self.tid, self.frames, vid)
    }

    /// The two-state value of `v` (low 64 bits; unknown bits read as 0). Generated code calls this
    /// only for values whose CIR type is a two-state vector of at most 64 bits.
    pub fn get_u64(&self, v: u32) -> Result<u64, String> {
        let top = self.frames.len() - 1;
        match &self.frames[top].vals[v as usize] {
            Value::Bits(b) => Ok(b.low_u64()),
            o => Err(format!("expected a bit vector, found {o:?}")),
        }
    }

    /// Store a `w`-bit two-state value as the value of `v` (what the interpreter would have
    /// computed for the same op).
    pub fn set_u64(&mut self, v: u32, w: u32, x: u64) {
        let top = self.frames.len() - 1;
        self.frames[top].vals[v as usize] = Value::Bits(BitVec::from_u64(w, x));
    }

    /// Declare that ops up to (not including) `pc` are done.
    pub fn set_pc(&mut self, pc: usize) {
        let top = self.frames.len() - 1;
        self.frames[top].pc = pc;
    }

    /// All ops of the block are done; the terminator is next.
    pub fn end_ops(&mut self) {
        let top = self.frames.len() - 1;
        let fr = &mut self.frames[top];
        fr.pc = fr.body.blocks[fr.block].ops.len();
    }

    /// Jump to block `b`.
    pub fn goto(&mut self, b: u32) -> SegExit {
        if self.it.enter(self.frames, BlockId(b)) {
            SegExit::ThreadDone
        } else {
            SegExit::Next
        }
    }
}

impl<'d> Interp<'d> {
    /// Register compiled bodies. Must be called before [`Interp::run`].
    ///
    /// # Panics
    /// If an owner/body index is outside the design (code built for another design).
    pub fn install_code(&mut self, bodies: &[(BodyOwner, usize, &'static CodeBody)]) {
        let d = self.d;
        for &(owner, body, code) in bodies {
            let b: &Body = match owner {
                BodyOwner::Def(i) => &d.defs.as_slice()[i].bodies.as_slice()[body],
                BodyOwner::Pkg(i) => &d.packages.as_slice()[i].bodies.as_slice()[body],
                BodyOwner::Class(i) => &d.classes.as_slice()[i].bodies.as_slice()[body],
            };
            self.code.insert(std::ptr::from_ref(b), code);
        }
    }

    pub(crate) fn code_for(&self, body: &Body) -> Option<&'static CodeBody> {
        if self.code.is_empty() {
            return None;
        }
        self.code.get(&std::ptr::from_ref(body)).copied()
    }
}
