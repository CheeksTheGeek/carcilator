// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `default disable iff` (IEEE 1800-2023 16.15) and `$inferred_disable` (16.14.7).
//!
//! slang binds the expression of a `default disable iff` declaration but the bindings do not expose
//! it, so the condition is read from the declaration's text. A small expression grammar is
//! understood: names of the definition's variables, one-bit literals, `!`, `~`, `&&`, `||`,
//! `==`/`!=`/`===`/`!==` of a variable with a literal, and parentheses. The declaration of the
//! nearest enclosing scope (module, interface, program, checker or generate block) applies; a
//! checker instance inherits the one of the scope it is instantiated in (17.4).

use crate::expr::Lower;
use carc_ir::{BinOp, Idx, Place, UnOp, ValueId, VarId};
use sv_lang::{Symbol as SSym, SyntaxTree};
use sv_lang_kinds::SyntaxKind as SK;

/// A parsed default-disable condition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DisExpr {
    Var(VarId),
    Const(u64),
    Not(Box<DisExpr>),
    And(Box<DisExpr>, Box<DisExpr>),
    Or(Box<DisExpr>, Box<DisExpr>),
    /// `var <op> const` (`==`, `!=`, `<`, `<=`, `>`, `>=`).
    Cmp(VarId, BinOp, u64),
}

#[derive(Debug, PartialEq)]
enum Tok {
    Id(String),
    Num(u64),
    Op(&'static str),
}

fn lex(s: &str) -> Option<Vec<Tok>> {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    const OPS: [&str; 14] = ["!==", "===", "!=", "==", "<=", ">=", "&&", "||", "<", ">", "!", "~", "(", ")"];
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let rest: String = b[i..].iter().collect();
        if let Some(op) = OPS.iter().find(|o| rest.starts_with(**o)) {
            out.push(Tok::Op(op));
            i += op.len();
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let st = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || "_$.".contains(b[i])) {
                i += 1;
            }
            out.push(Tok::Id(b[st..i].iter().collect()));
            continue;
        }
        if c.is_ascii_digit() || c == '\'' {
            let st = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '\'' || b[i] == '_') {
                i += 1;
            }
            let t: String = b[st..i].iter().collect();
            // `8'hFF` -> 255, `'1` -> 1, a bare number is decimal.
            let (radix, digits) = match t.rfind('\'') {
                Some(p) => {
                    let r = t[p + 1..].trim_start_matches(['s', 'S']);
                    match r.chars().next() {
                        Some(c) if "bBdDhHoO".contains(c) && r.len() > 1 => (
                            match c.to_ascii_lowercase() {
                                'b' => 2,
                                'o' => 8,
                                'h' => 16,
                                _ => 10,
                            },
                            &r[1..],
                        ),
                        _ => (10, r),
                    }
                }
                None => (10, t.as_str()),
            };
            let v = u64::from_str_radix(&digits.replace('_', ""), radix).ok()?;
            out.push(Tok::Num(v));
            continue;
        }
        return None;
    }
    Some(out)
}

/// `l <op> r` of a variable and a constant (either order).
fn cmp(l: DisExpr, op: BinOp, r: DisExpr) -> Option<DisExpr> {
    match (l, r) {
        (DisExpr::Var(v), DisExpr::Const(c)) => Some(DisExpr::Cmp(v, op, c)),
        (DisExpr::Const(c), DisExpr::Var(v)) => {
            let flipped = match op {
                BinOp::Lt => BinOp::Gt,
                BinOp::Le => BinOp::Ge,
                BinOp::Gt => BinOp::Lt,
                BinOp::Ge => BinOp::Le,
                o => o,
            };
            Some(DisExpr::Cmp(v, flipped, c))
        }
        _ => None,
    }
}

struct P<'a> {
    t: Vec<Tok>,
    at: usize,
    names: &'a dyn Fn(&str) -> Option<VarId>,
}

impl P<'_> {
    fn op(&mut self, o: &str) -> bool {
        if matches!(self.t.get(self.at), Some(Tok::Op(x)) if *x == o) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn or(&mut self) -> Option<DisExpr> {
        let mut l = self.and()?;
        while self.op("||") {
            l = DisExpr::Or(Box::new(l), Box::new(self.and()?));
        }
        Some(l)
    }

    fn and(&mut self) -> Option<DisExpr> {
        let mut l = self.eq()?;
        while self.op("&&") {
            l = DisExpr::And(Box::new(l), Box::new(self.eq()?));
        }
        Some(l)
    }

    fn eq(&mut self) -> Option<DisExpr> {
        let mut l = self.rel()?;
        loop {
            let op = [
                ("==", BinOp::Eq),
                ("===", BinOp::Eq),
                ("!=", BinOp::Ne),
                ("!==", BinOp::Ne),
            ]
            .into_iter()
            .find(|(o, _)| self.op(o))
            .map(|(_, b)| b);
            let Some(op) = op else { return Some(l) };
            l = cmp(l, op, self.rel()?)?;
        }
    }

    fn rel(&mut self) -> Option<DisExpr> {
        let mut l = self.un()?;
        loop {
            let op = [
                ("<=", BinOp::Le),
                (">=", BinOp::Ge),
                ("<", BinOp::Lt),
                (">", BinOp::Gt),
            ]
            .into_iter()
            .find(|(o, _)| self.op(o))
            .map(|(_, b)| b);
            let Some(op) = op else { return Some(l) };
            l = cmp(l, op, self.un()?)?;
        }
    }

    fn un(&mut self) -> Option<DisExpr> {
        if self.op("!") || self.op("~") {
            return Some(DisExpr::Not(Box::new(self.un()?)));
        }
        if self.op("(") {
            let e = self.or()?;
            return self.op(")").then_some(e);
        }
        let t = self.t.get(self.at)?;
        self.at += 1;
        match t {
            Tok::Num(n) => Some(DisExpr::Const(*n)),
            Tok::Id(n) => (self.names)(n).map(DisExpr::Var),
            Tok::Op(_) => None,
        }
    }
}

/// Parse the text of a default-disable condition.
pub(crate) fn parse(text: &str, names: &dyn Fn(&str) -> Option<VarId>) -> Option<DisExpr> {
    let t = lex(text)?;
    let mut p = P { t, at: 0, names };
    let e = p.or()?;
    (p.at == p.t.len()).then_some(e)
}

fn is_scope(k: SK) -> bool {
    matches!(
        k,
        SK::ModuleDeclaration
            | SK::InterfaceDeclaration
            | SK::ProgramDeclaration
            | SK::CheckerDeclaration
            | SK::GenerateBlock
    )
}

/// The text of the `default disable iff` condition declared directly in the scope node `a`.
fn declared_in(a: &sv_lang::Node<'_>) -> Option<String> {
    let range = a.byte_range();
    for d in a.descendants() {
        if d.kind() != SK::DefaultDisableDeclaration {
            continue;
        }
        let mut p = d.parent();
        while let Some(x) = p {
            if is_scope(x.kind()) {
                break;
            }
            p = x.parent();
        }
        if p.is_some_and(|x| x.byte_range() == range) {
            let text = d.text();
            return text
                .trim()
                .trim_end_matches(';')
                .trim()
                .strip_prefix("default")
                .and_then(|r| r.trim().strip_prefix("disable"))
                .and_then(|r| r.trim().strip_prefix("iff"))
                .map(|r| r.trim().to_string());
        }
    }
    None
}

/// The condition text of the default disable that applies at syntax node `n` of tree `t`.
fn text_at(t: &SyntaxTree, node: Option<sv_lang::Node<'_>>) -> Option<String> {
    let _ = t;
    let mut n = node;
    while let Some(x) = n {
        if is_scope(x.kind())
            && let Some(s) = declared_in(&x)
        {
            return Some(s);
        }
        n = x.parent();
    }
    None
}

/// The default disable text for a statement or symbol syntax, climbing out of checker instances
/// to the scope they are instantiated in.
pub(crate) fn text_for(
    trees: &[SyntaxTree],
    start: impl Fn(&SyntaxTree) -> Option<sv_lang::Node<'_>>,
    mut inst: Option<SSym<'_>>,
) -> Option<String> {
    for t in trees {
        if let Some(n) = start(t)
            && let Some(s) = text_at(t, Some(n))
        {
            return Some(s);
        }
    }
    while let Some(i) = inst {
        for t in trees {
            if let Some(s) = text_at(t, i.syntax(t)) {
                return Some(s);
            }
        }
        inst = crate::checker::enclosing_instance(i);
    }
    None
}

impl<'d> Lower<'_, '_, 'd, '_> {
    /// The value of a default-disable condition.
    pub(crate) fn dis_value(&mut self, d: &DisExpr) -> ValueId {
        match d {
            DisExpr::Var(v) => {
                let ty = self.cx.info().var_ty[v.index()];
                let x = self.b.read(Place::Var(*v), ty);
                self.cond_bit(x)
            }
            DisExpr::Const(c) => self.b.uint(1, u64::from(*c != 0)),
            DisExpr::Not(e) => {
                let c = self.dis_value(e);
                self.b.un(UnOp::LogNot, c)
            }
            DisExpr::And(a, b) => {
                let (a, b) = (self.dis_value(a), self.dis_value(b));
                self.b.bin(BinOp::LogAnd, a, b)
            }
            DisExpr::Or(a, b) => {
                let (a, b) = (self.dis_value(a), self.dis_value(b));
                self.b.bin(BinOp::LogOr, a, b)
            }
            DisExpr::Cmp(v, op, c) => {
                let ty = self.cx.info().var_ty[v.index()];
                let x = self.b.read(Place::Var(*v), ty);
                let k = self.b.uint(64, *c);
                let k = self.fit(k, ty);
                self.b.bin(*op, x, k)
            }
        }
    }
}
