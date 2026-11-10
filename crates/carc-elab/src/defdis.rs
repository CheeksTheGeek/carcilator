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
#[derive(Clone)]
pub(crate) enum DisExpr<'d> {
    Var(VarId),
    /// A formal argument of the enclosing checker: its actual argument expression.
    Ex(sv_lang::Expression<'d>),
    Const(u64),
    Not(Box<DisExpr<'d>>),
    And(Box<DisExpr<'d>>, Box<DisExpr<'d>>),
    Or(Box<DisExpr<'d>>, Box<DisExpr<'d>>),
    /// `operand <op> const` (`==`, `!=`, `<`, `<=`, `>`, `>=`); the operand is a `Var` or `Ex`.
    Cmp(Box<DisExpr<'d>>, BinOp, u64),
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
    const OPS: [&str; 14] = [
        "!==", "===", "!=", "==", "<=", ">=", "&&", "||", "<", ">", "!", "~", "(", ")",
    ];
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
fn cmp<'d>(l: DisExpr<'d>, op: BinOp, r: DisExpr<'d>) -> Option<DisExpr<'d>> {
    match (l, r) {
        (v @ (DisExpr::Var(_) | DisExpr::Ex(_)), DisExpr::Const(c)) => {
            Some(DisExpr::Cmp(Box::new(v), op, c))
        }
        (DisExpr::Const(c), v @ (DisExpr::Var(_) | DisExpr::Ex(_))) => {
            let flipped = match op {
                BinOp::Lt => BinOp::Gt,
                BinOp::Le => BinOp::Ge,
                BinOp::Gt => BinOp::Lt,
                BinOp::Ge => BinOp::Le,
                o => o,
            };
            Some(DisExpr::Cmp(Box::new(v), flipped, c))
        }
        _ => None,
    }
}

struct P<'a, 'd> {
    t: Vec<Tok>,
    at: usize,
    names: &'a dyn Fn(&str) -> Option<DisExpr<'d>>,
}

impl<'d> P<'_, 'd> {
    fn op(&mut self, o: &str) -> bool {
        if matches!(self.t.get(self.at), Some(Tok::Op(x)) if *x == o) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn or(&mut self) -> Option<DisExpr<'d>> {
        let mut l = self.and()?;
        while self.op("||") {
            l = DisExpr::Or(Box::new(l), Box::new(self.and()?));
        }
        Some(l)
    }

    fn and(&mut self) -> Option<DisExpr<'d>> {
        let mut l = self.eq()?;
        while self.op("&&") {
            l = DisExpr::And(Box::new(l), Box::new(self.eq()?));
        }
        Some(l)
    }

    fn eq(&mut self) -> Option<DisExpr<'d>> {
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

    fn rel(&mut self) -> Option<DisExpr<'d>> {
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

    fn un(&mut self) -> Option<DisExpr<'d>> {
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
            Tok::Id(n) => (self.names)(n),
            Tok::Op(_) => None,
        }
    }
}

/// Parse the text of a default-disable condition.
pub(crate) fn parse<'d>(
    text: &str,
    names: &dyn Fn(&str) -> Option<DisExpr<'d>>,
) -> Option<DisExpr<'d>> {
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
/// Declaration text per scope node: `(tree, start, end)` of the node.
pub(crate) type DisCache = std::collections::HashMap<(usize, usize, usize), Option<String>>;

fn text_at(ti: usize, node: Option<sv_lang::Node<'_>>, cache: &mut DisCache) -> Option<String> {
    let mut n = node;
    while let Some(x) = n {
        if is_scope(x.kind()) {
            let r = x.byte_range();
            let hit = cache
                .entry((ti, r.start, r.end))
                .or_insert_with(|| declared_in(&x))
                .clone();
            if hit.is_some() {
                return hit;
            }
        }
        n = x.parent();
    }
    None
}

/// The default disable text for a statement or symbol syntax, climbing out of checker instances
/// to the scope they are instantiated in.
pub(crate) fn text_for(
    trees: &[SyntaxTree],
    cache: &mut DisCache,
    start: impl Fn(&SyntaxTree) -> Option<sv_lang::Node<'_>>,
    mut inst: Option<SSym<'_>>,
) -> Option<String> {
    for (ti, t) in trees.iter().enumerate() {
        if let Some(n) = start(t)
            && let Some(s) = text_at(ti, Some(n), cache)
        {
            return Some(s);
        }
    }
    while let Some(i) = inst {
        for (ti, t) in trees.iter().enumerate() {
            if let Some(s) = text_at(ti, i.syntax(t), cache) {
                return Some(s);
            }
        }
        inst = crate::checker::enclosing_instance(i);
    }
    None
}

/// Resolves a name of a default-disable condition.
pub(crate) type NameLookup<'d> = Box<dyn Fn(&str) -> Option<DisExpr<'d>> + 'd>;

/// The names a default disable condition may use: the variables of the definition and, inside a
/// checker, the formal arguments (their actual arguments).
pub(crate) fn name_lookup<'d>(lw: &Lower<'_, '_, 'd, '_>) -> NameLookup<'d> {
    let mut formals: std::collections::HashMap<String, sv_lang::Expression<'d>> =
        std::collections::HashMap::new();
    let mut inst = lw.cx.checker_inst;
    while let Some(i) = inst {
        let conns: Vec<_> = i.checker_instance_connections().collect();
        for (k, f) in crate::checker::formals(i) {
            if f.kind() == sv_lang_kinds::SymbolKind::AssertionPort
                && let Some(e) = conns
                    .get(k)
                    .and_then(|c| c.actual())
                    .and_then(|n| n.as_expression())
            {
                formals.entry(f.name().to_string()).or_insert(e);
            }
        }
        inst = crate::checker::enclosing_instance(i);
    }
    let vars = lw.cx.info().var_by_name.clone();
    Box::new(move |n: &str| {
        formals
            .get(n)
            .map(|e| DisExpr::Ex(*e))
            .or_else(|| vars.get(n).map(|v| DisExpr::Var(*v)))
    })
}

impl<'d> Lower<'_, '_, 'd, '_> {
    fn dis_operand(&mut self, d: &DisExpr<'d>) -> Option<(ValueId, carc_ir::TypeId)> {
        match d {
            DisExpr::Var(v) => {
                let ty = self.cx.info().var_ty[v.index()];
                Some((self.b.read(Place::Var(*v), ty), ty))
            }
            DisExpr::Ex(e) => {
                let ty = self.expr_ty(*e)?;
                let v = self.expr(*e);
                Some((v, ty))
            }
            _ => None,
        }
    }

    /// The value of a default-disable condition.
    pub(crate) fn dis_value(&mut self, d: &DisExpr<'d>) -> ValueId {
        match d {
            DisExpr::Var(_) | DisExpr::Ex(_) => match self.dis_operand(d) {
                Some((x, _)) => self.cond_bit(x),
                None => self.b.uint(1, 0),
            },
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
            DisExpr::Cmp(x, op, c) => match self.dis_operand(x) {
                Some((x, ty)) => {
                    let k = self.b.uint(64, *c);
                    let k = self.fit(k, ty);
                    self.b.bin(*op, x, k)
                }
                None => self.b.uint(1, 0),
            },
        }
    }
}
