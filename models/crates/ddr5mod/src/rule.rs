// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rule registry shared by every device of the crate: a rule has a stable ID (`RCD-I1`), a one-line statement and the clause it comes from
//! (or the words "defined here" when the spec leaves the behaviour open). `rules!` generates the enum, the table and `from_id`.

use std::fmt;

/// One finding: which rule, when (ps), and a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding<R> {
    pub rule: R,
    pub t_ps: i64,
    pub msg: String,
}

pub trait HasId: Copy {
    fn id(self) -> &'static str;
}

impl<R: HasId> fmt::Display for Finding<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} t={}ps: {}", self.rule.id(), self.t_ps, self.msg)
    }
}

/// `rules! { Enum; Id => ("ID", "statement", "source"), ... }`
#[macro_export]
macro_rules! rules {
    ($en:ident; $($v:ident => ($id:expr, $text:expr, $src:expr)),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $en { $($v),* }
        impl $en {
            pub const ALL: &'static [$en] = &[$($en::$v),*];
            pub fn id(self) -> &'static str { match self { $($en::$v => $id),* } }
            pub fn text(self) -> &'static str { match self { $($en::$v => $text),* } }
            pub fn src(self) -> &'static str { match self { $($en::$v => $src),* } }
            pub fn from_id(s: &str) -> Option<$en> { $en::ALL.iter().copied().find(|r| r.id() == s) }
        }
        impl $crate::rule::HasId for $en { fn id(self) -> &'static str { $en::id(self) } }
    };
}

/// `rules.md` rows of a rule table: `| ID | statement | source |`.
pub fn rows<R: HasId>(all: &[R], text: impl Fn(R) -> &'static str, src: impl Fn(R) -> &'static str) -> String {
    all.iter().map(|&r| format!("| {} | {} | {} |\n", r.id(), text(r), src(r))).collect()
}
