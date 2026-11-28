// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Named, cited rules and violation records shared by the four protocol checkers.

use crate::Ps;
use std::fmt;

/// Define a checker rule enum: each variant carries its stable catalogue ID, its source citation and a one-line statement
/// (`docs/ref/periph/rules.md` is generated from these and gated against them by `tests/catalogue.rs`).
#[macro_export]
macro_rules! rule_enum {
    ($(#[$m:meta])* $vis:vis enum $En:ident { $($v:ident => ($id:literal, $cite:literal, $txt:literal)),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis enum $En { $($v),* }
        impl $En {
            pub const ALL: &'static [$En] = &[$($En::$v),*];
            /// Stable catalogue ID, e.g. `I2C-T3`.
            pub fn id(self) -> &'static str { match self { $($En::$v => $id),* } }
            /// Source and section the rule is taken from, or `defined here`.
            pub fn cite(self) -> &'static str { match self { $($En::$v => $cite),* } }
            /// The rule as a sentence.
            pub fn text(self) -> &'static str { match self { $($En::$v => $txt),* } }
        }
        impl $crate::rules::HasId for $En {
            fn rid(self) -> &'static str { self.id() }
        }
    };
}

/// One rule violation at simulation time `t` (ps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation<R> {
    pub rule: R,
    pub t: Ps,
    pub msg: String,
}

/// Rules expose their ID for printing.
pub trait HasId: Copy + fmt::Debug {
    fn rid(self) -> &'static str;
}

impl<R: HasId> fmt::Display for Violation<R> {
    /// `<ID> <Name> t=<ps> ps: <message>` (the Carcilator wrappers prefix the protocol and instance).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?} t={} ps: {}", self.rule.rid(), self.rule, self.t, self.msg)
    }
}
