// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A literal transcription of the pipe state diagram, SCE-MI 2.4 Figure 5.11 (section 5.8.5.1.4), as data.
//!
//! One row per arrow label of the figure: the visibility modes the label applies to, the state it leaves, the action, the state it
//! enters and the notify it carries. This table is the checker's reference ([`crate::check::PipeChecker`]); the engine in
//! [`crate::pipe`] is written as code over the same text and the test `tests/pipe_fig511.rs` runs every row through the engine.

use crate::pipe::{Action, Side, State, Vis};

/// Which visibility modes a label applies to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Modes {
    Both,
    /// Labelled "(immediate visibility only)" in the figure.
    ImmediateOnly,
}

/// A notify that the figure marks "if immediate visibility".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotifyWhen {
    Never,
    Always(Side),
    /// `/notify <side>` printed with "if immediate visibility".
    IfImmediate(Side),
}

#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub modes: Modes,
    pub from: State,
    pub action: Action,
    pub to: State,
    pub notify: NotifyWhen,
}

use Action::*;
use Modes::*;
use NotifyWhen::*;
use Side::{Consumer as Cons, Producer as Prod};
use State::{EmptyBuffering as EB, EmptyPendingReceive as EPR, Flush as FL, FullBuffering as FB, FullPendingSend as FPS};

const fn r(modes: Modes, from: State, action: Action, to: State, notify: NotifyWhen) -> Row {
    Row { modes, from, action, to, notify }
}

/// Every arrow label of Figure 5.11, expanded over the action variants a label covers.
pub const ROWS: &[Row] = &[
    // Empty/Buffering
    r(Both, EB, Adds, EB, Never),
    r(Both, EB, AddsGe, EB, Never),
    r(Both, EB, Fills, EB, Never),
    r(ImmediateOnly, EB, Removes, EB, Never),
    r(ImmediateOnly, EB, RemovesGe, EB, Never),
    r(ImmediateOnly, EB, Empties, EB, Never),
    r(Both, EB, Flush, FL, Always(Cons)),
    r(Both, EB, SendFails, FPS, Always(Cons)),
    r(Both, EB, RecvFails, EPR, IfImmediate(Prod)),
    // Empty/Pending Receive
    r(ImmediateOnly, EPR, Removes, EB, Never),
    r(ImmediateOnly, EPR, RemovesGe, EB, Never),
    r(ImmediateOnly, EPR, Empties, EB, Never),
    r(Both, EPR, Adds, EPR, Never),
    r(Both, EPR, AddsGe, FB, Always(Cons)),
    r(Both, EPR, Fills, FB, Always(Cons)),
    r(Both, EPR, SendFails, FPS, Always(Cons)),
    r(Both, EPR, RecvFails, EPR, Never),
    r(Both, EPR, Flush, FL, Always(Cons)),
    // Full/Buffering
    r(Both, FB, Removes, FB, Never),
    r(Both, FB, RemovesGe, FB, Never),
    r(Both, FB, Empties, FB, Never),
    r(ImmediateOnly, FB, Adds, FB, Never),
    r(ImmediateOnly, FB, AddsGe, FB, Never),
    r(ImmediateOnly, FB, Fills, FB, Never),
    r(Both, FB, RecvFails, EPR, Always(Prod)),
    r(Both, FB, SendFails, FPS, IfImmediate(Cons)),
    r(Both, FB, Flush, FL, IfImmediate(Cons)),
    // Full/Pending Send
    r(ImmediateOnly, FPS, Adds, FB, Never),
    r(ImmediateOnly, FPS, AddsGe, FB, Never),
    r(ImmediateOnly, FPS, Fills, FB, Never),
    r(Both, FPS, RemovesGe, EB, Always(Prod)),
    r(Both, FPS, Empties, EB, Always(Prod)),
    r(Both, FPS, Removes, FPS, Never),
    r(Both, FPS, RecvFails, EPR, Always(Prod)),
    r(Both, FPS, SendFails, FPS, Never),
    r(Both, FPS, Flush, FL, Never),
    // Flush
    r(Both, FL, Removes, FL, Never),
    r(Both, FL, RemovesGe, FL, Never),
    r(Both, FL, Empties, EB, Always(Prod)),
    r(Both, FL, RecvFails, EPR, Always(Prod)),
    r(Both, FL, SendFails, FL, Never),
    r(Both, FL, Flush, FL, Never),
];

/// The figure's outcome for `action` taken in `from` under visibility mode `vis`: `Some((next state, notify))`, or `None` when the
/// figure has no such arrow (the action cannot occur there).
pub fn expect(vis: Vis, from: State, action: Action) -> Option<(State, Option<Side>)> {
    ROWS.iter().find(|r| r.from == from && r.action == action && (r.modes == Both || vis == Vis::Immediate)).map(|r| {
        let n = match r.notify {
            Never => None,
            Always(s) => Some(s),
            IfImmediate(s) => (vis == Vis::Immediate).then_some(s),
        };
        (r.to, n)
    })
}
