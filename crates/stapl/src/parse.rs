// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Statement and expression parser of the Jam language (spec "Statements", "Expressions & Operators", "Jam Instruction Specifications").

use crate::JamError;
use crate::lex::{Stmt, Tok};
use periph::jtag::State;

pub type Res<T> = Result<T, JamError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Un {
    Not,
    Inv,
    Neg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bi {
    Mul,
    Div,
    Mod,
    Add,
    Sub,
    Shl,
    Shr,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Xor,
    Or,
    LAnd,
    LOr,
}

#[derive(Clone, Debug)]
pub enum E {
    Lit(i64),
    Var(String),
    Index(String, Box<E>),
    Un(Un, Box<E>),
    Bin(Bi, Box<E>, Box<E>),
    Func(String, Box<E>),
}

/// A Boolean array argument of DRSCAN / IRSCAN.
#[derive(Clone, Debug)]
pub enum Arr {
    Var(String),
    Range(String, E, E),
    Hex(String),
}

#[derive(Clone, Debug)]
pub enum Init {
    None,
    Expr(E),
    Bin(String),
    Hex(String),
    Rlc(String),
    Aca(String),
    List(Vec<E>),
}

#[derive(Clone, Debug)]
pub enum PItem {
    Str(String),
    Expr(E),
    Chr(E),
}

#[derive(Clone, Debug)]
pub enum Lv {
    Var(String),
    Elem(String, E),
}

#[derive(Clone, Debug)]
pub enum S {
    Decl { boolean: bool, name: String, size: Option<E>, init: Init },
    Call(String),
    Goto(String),
    Return,
    Exit(E),
    Export(String, E),
    For { var: String, from: E, to: E, step: Option<E> },
    Next(String),
    If(E, Box<S>),
    Let(Lv, E),
    Print(Vec<PItem>),
    Push(E),
    Pop(String),
    Irscan(E, Arr),
    Drscan(Box<DrScan>),
    Irstop(State),
    Drstop(State),
    State(Vec<State>),
    Wait { wait: Option<State>, steps: Vec<WaitStep>, end: Option<State> },
    Padding(Box<[E; 4]>),
    /// NOTE, CRC and an empty statement: nothing to execute (CRC is an error when executed).
    Nop,
    Crc,
}

#[derive(Clone, Debug)]
pub struct DrScan {
    pub len: E,
    pub data: Arr,
    pub cap: Option<Arr>,
    pub cmp: Option<(Arr, Arr, String)>,
}

#[derive(Clone, Debug)]
pub enum WaitStep {
    Cycles(E),
    Usec(E),
}

pub fn state_by_name(n: &str) -> Option<State> {
    Some(match n {
        "RESET" => State::TestLogicReset,
        "IDLE" => State::RunTestIdle,
        "DRSELECT" => State::SelectDr,
        "DRCAPTURE" => State::CaptureDr,
        "DRSHIFT" => State::ShiftDr,
        "DREXIT1" => State::Exit1Dr,
        "DRPAUSE" => State::PauseDr,
        "DREXIT2" => State::Exit2Dr,
        "DRUPDATE" => State::UpdateDr,
        "IRSELECT" => State::SelectIr,
        "IRCAPTURE" => State::CaptureIr,
        "IRSHIFT" => State::ShiftIr,
        "IREXIT1" => State::Exit1Ir,
        "IRPAUSE" => State::PauseIr,
        "IREXIT2" => State::Exit2Ir,
        "IRUPDATE" => State::UpdateIr,
        _ => return None,
    })
}

const INSTRUCTIONS: [&str; 28] = [
    "BOOLEAN", "CALL", "CRC", "DRSCAN", "DRSTOP", "EXIT", "EXPORT", "FOR", "GOTO", "IF", "INTEGER", "IRSCAN", "IRSTOP", "LET", "NEXT", "NOTE",
    "PADDING", "POP", "PRINT", "PUSH", "REM", "RETURN", "STATE", "WAIT", "VECTOR", "VMAP", "THEN", "STEP",
];
const KEYWORDS: [&str; 14] = ["ABS", "BIN", "CAPTURE", "CEIL", "CHR$", "COMPARE", "CYCLES", "FLOOR", "HEX", "LOG2", "RLC", "SQRT", "TO", "USEC"];

/// Names that cannot be variables or labels: instructions, the sixteen state names and the reserved words.
pub fn reserved(n: &str) -> bool {
    INSTRUCTIONS.contains(&n) || KEYWORDS.contains(&n) || n == "ACA" || state_by_name(n).is_some()
}

pub fn valid_name(n: &str) -> bool {
    n.len() <= 32 && n.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && !n.ends_with('$') && !reserved(n)
}

struct P<'a> {
    t: &'a [Tok],
    i: usize,
}

impl P<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn eat_sym(&mut self, s: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Sym(x)) if *x == s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect_sym(&mut self, s: &str) -> Res<()> {
        if self.eat_sym(s) { Ok(()) } else { Err(JamError::Syntax) }
    }
    fn eat_kw(&mut self, k: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Ident(x)) if x == k) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect_kw(&mut self, k: &str) -> Res<()> {
        if self.eat_kw(k) { Ok(()) } else { Err(JamError::Syntax) }
    }
    fn name(&mut self) -> Res<String> {
        match self.peek() {
            Some(Tok::Ident(n)) if valid_name(n) => {
                let n = n.clone();
                self.i += 1;
                Ok(n)
            }
            _ => Err(JamError::Syntax),
        }
    }
    fn end(&self) -> Res<()> {
        if self.i == self.t.len() { Ok(()) } else { Err(JamError::Syntax) }
    }

    // ------------------------------------------------------------------------------------------------ expressions
    fn expr(&mut self) -> Res<E> {
        self.bin(0)
    }

    /// Precedence climbing over Table 13 (lowest first): `||`, `&&`, `|`, `^`, `&`, `== !=`, `< <= > >=`, `<< >>`, `+ -`, `* / %`.
    fn bin(&mut self, level: usize) -> Res<E> {
        const LEVELS: [&[(&str, Bi)]; 10] = [
            &[("||", Bi::LOr)],
            &[("&&", Bi::LAnd)],
            &[("|", Bi::Or)],
            &[("^", Bi::Xor)],
            &[("&", Bi::And)],
            &[("==", Bi::Eq), ("!=", Bi::Ne)],
            &[("<=", Bi::Le), (">=", Bi::Ge), ("<", Bi::Lt), (">", Bi::Gt)],
            &[("<<", Bi::Shl), (">>", Bi::Shr)],
            &[("+", Bi::Add), ("-", Bi::Sub)],
            &[("*", Bi::Mul), ("/", Bi::Div), ("%", Bi::Mod)],
        ];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut l = self.bin(level + 1)?;
        'outer: loop {
            for &(s, op) in LEVELS[level] {
                if self.eat_sym(s) {
                    let r = self.bin(level + 1)?;
                    l = E::Bin(op, Box::new(l), Box::new(r));
                    continue 'outer;
                }
            }
            return Ok(l);
        }
    }

    fn unary(&mut self) -> Res<E> {
        // -2147483648 is a literal (its absolute value alone is out of range)
    if matches!((self.t.get(self.i), self.t.get(self.i + 1)), (Some(Tok::Sym("-")), Some(Tok::Num(_))))
        && let Some(Tok::Num(n)) = self.t.get(self.i + 1)
    {
        let n = *n;
        self.i += 2;
        return Ok(E::Lit(-n));
    }
    for (s, u) in [("!", Un::Not), ("~", Un::Inv), ("-", Un::Neg)] {
            if self.eat_sym(s) {
                return Ok(E::Un(u, Box::new(self.unary()?)));
            }
        }
        self.primary()
    }

    fn primary(&mut self) -> Res<E> {
        match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.i += 1;
                Ok(E::Lit(n))
            }
            Some(Tok::Sym("(")) => {
                self.i += 1;
                let e = self.expr()?;
                self.expect_sym(")")?;
                Ok(e)
            }
            Some(Tok::Ident(n)) if matches!(n.as_str(), "ABS" | "LOG2" | "SQRT" | "CEIL" | "FLOOR") => {
                self.i += 1;
                self.expect_sym("(")?;
                let e = self.expr()?;
                self.expect_sym(")")?;
                Ok(E::Func(n, Box::new(e)))
            }
            Some(Tok::Ident(n)) if valid_name(&n) => {
                self.i += 1;
                if self.eat_sym("[") {
                    let ix = self.expr()?;
                    self.expect_sym("]")?;
                    Ok(E::Index(n, Box::new(ix)))
                } else {
                    Ok(E::Var(n))
                }
            }
            _ => Err(JamError::Syntax),
        }
    }

    // ------------------------------------------------------------------------------------------------ arrays
    fn arr(&mut self) -> Res<Arr> {
        match self.peek().cloned() {
            Some(Tok::HexLit(h)) => {
                self.i += 1;
                Ok(Arr::Hex(h))
            }
            Some(Tok::Num(n)) => {
                self.i += 1;
                Ok(Arr::Hex(n.to_string()))
            }
            _ => {
                let n = self.name()?;
                if self.eat_sym("[") {
                    let a = self.expr()?;
                    self.expect_sym("..")?;
                    let b = self.expr()?;
                    self.expect_sym("]")?;
                    Ok(Arr::Range(n, a, b))
                } else {
                    Ok(Arr::Var(n))
                }
            }
        }
    }

    fn state_name(&mut self) -> Option<State> {
        if let Some(Tok::Ident(n)) = self.peek()
            && let Some(s) = state_by_name(n)
        {
            self.i += 1;
            return Some(s);
        }
        None
    }

    fn init(&mut self, boolean: bool) -> Res<Init> {
        let raw = |p: &mut P<'_>| -> Res<String> {
            let Some(Tok::Raw(s)) = p.peek().cloned() else { return Err(JamError::Syntax) };
            p.i += 1;
            Ok(s)
        };
        if boolean {
            for (k, f) in [("BIN", Init::Bin as fn(String) -> Init), ("HEX", Init::Hex), ("RLC", Init::Rlc), ("ACA", Init::Aca)] {
                if self.eat_kw(k) {
                    return Ok(f(raw(self)?));
                }
            }
        }
        let mut v = vec![self.expr()?];
        while self.eat_sym(",") {
            v.push(self.expr()?);
        }
        if v.len() == 1 { Ok(Init::Expr(v.remove(0))) } else { Ok(Init::List(v)) }
    }
}

pub fn parse(st: &Stmt) -> Res<S> {
    let toks: &[Tok] = &st.toks;
    // a leading label is not part of the statement
    let skip = if label(st).is_some() { 2 } else { 0 };
    let mut p = P { t: &toks[skip..], i: 0 };
    if p.t.is_empty() {
        return Ok(S::Nop);
    }
    let s = stmt(&mut p)?;
    p.end()?;
    Ok(s)
}

/// The label of a statement, if it has one.
pub fn label(st: &Stmt) -> Option<&str> {
    match (st.toks.first(), st.toks.get(1)) {
        (Some(Tok::Ident(n)), Some(Tok::Sym(":"))) if valid_name(n) => Some(n),
        _ => None,
    }
}

fn stmt(p: &mut P<'_>) -> Res<S> {
    match p.peek().cloned() {
        Some(Tok::Note(..)) => {
            p.i += 1;
            return Ok(S::Nop);
        }
        Some(Tok::Crc(..)) => {
            p.i += 1;
            return Ok(S::Crc);
        }
        _ => {}
    }
    let Some(Tok::Ident(k)) = p.peek().cloned() else { return Err(JamError::Syntax) };
    p.i += 1;
    Ok(match k.as_str() {
        "BOOLEAN" | "INTEGER" => {
            let boolean = k == "BOOLEAN";
            let name = p.name()?;
            let size = if p.eat_sym("[") {
                let e = p.expr()?;
                p.expect_sym("]")?;
                Some(e)
            } else {
                None
            };
            let init = if p.eat_sym("=") { p.init(boolean && size.is_some())? } else { Init::None };
            S::Decl { boolean, name, size, init }
        }
        "CALL" => S::Call(p.name()?),
        "GOTO" => S::Goto(p.name()?),
        "RETURN" => S::Return,
        "EXIT" => S::Exit(p.expr()?),
        "EXPORT" => {
            let Some(Tok::Str(key)) = p.peek().cloned() else { return Err(JamError::Syntax) };
            p.i += 1;
            p.expect_sym(",")?;
            S::Export(key, p.expr()?)
        }
        "FOR" => {
            let var = p.name()?;
            p.expect_sym("=")?;
            let from = p.expr()?;
            p.expect_kw("TO")?;
            let to = p.expr()?;
            let step = if p.eat_kw("STEP") { Some(p.expr()?) } else { None };
            S::For { var, from, to, step }
        }
        "NEXT" => S::Next(p.name()?),
        "IF" => {
            let c = p.expr()?;
            p.expect_kw("THEN")?;
            S::If(c, Box::new(stmt(p)?))
        }
        "LET" => {
            let n = p.name()?;
            let lv = if p.eat_sym("[") {
                let e = p.expr()?;
                p.expect_sym("]")?;
                Lv::Elem(n, e)
            } else {
                Lv::Var(n)
            };
            p.expect_sym("=")?;
            S::Let(lv, p.expr()?)
        }
        "PRINT" => {
            let mut items = Vec::new();
            loop {
                match p.peek().cloned() {
                    Some(Tok::Str(s)) => {
                        p.i += 1;
                        items.push(PItem::Str(s));
                    }
                    Some(Tok::Ident(c)) if c == "CHR$" => {
                        p.i += 1;
                        p.expect_sym("(")?;
                        let e = p.expr()?;
                        p.expect_sym(")")?;
                        items.push(PItem::Chr(e));
                    }
                    _ => items.push(PItem::Expr(p.expr()?)),
                }
                if !p.eat_sym(",") {
                    break;
                }
            }
            S::Print(items)
        }
        "PUSH" => S::Push(p.expr()?),
        "POP" => S::Pop(p.name()?),
        "IRSCAN" => {
            let len = p.expr()?;
            p.expect_sym(",")?;
            S::Irscan(len, p.arr()?)
        }
        "DRSCAN" => {
            let len = p.expr()?;
            p.expect_sym(",")?;
            let data = p.arr()?;
            let (mut cap, mut cmp) = (None, None);
            if p.eat_sym(",") {
                if p.eat_kw("CAPTURE") {
                    cap = Some(p.arr()?);
                } else if p.eat_kw("COMPARE") {
                    let a = p.arr()?;
                    p.expect_sym(",")?;
                    let m = p.arr()?;
                    p.expect_sym(",")?;
                    cmp = Some((a, m, p.name()?));
                } else {
                    return Err(JamError::Syntax);
                }
            }
            S::Drscan(Box::new(DrScan { len, data, cap, cmp }))
        }
        "IRSTOP" | "DRSTOP" => {
            let st = p.state_name().unwrap_or(State::RunTestIdle);
            if !matches!(st, State::RunTestIdle | State::TestLogicReset | State::PauseDr | State::PauseIr) {
                return Err(JamError::State);
            }
            if k == "IRSTOP" { S::Irstop(st) } else { S::Drstop(st) }
        }
        "STATE" => {
            let mut v = Vec::new();
            while let Some(s) = p.state_name() {
                v.push(s);
            }
            if v.is_empty() {
                return Err(JamError::Syntax);
            }
            S::State(v)
        }
        "WAIT" => {
            let (mut wait, mut end) = (None, None);
            let mut steps = Vec::new();
            loop {
                if let Some(s) = p.state_name() {
                    if steps.is_empty() && wait.is_none() {
                        wait = Some(s);
                    } else if end.is_none() {
                        end = Some(s);
                    } else {
                        return Err(JamError::Syntax);
                    }
                } else {
                    let e = p.expr()?;
                    if p.eat_kw("CYCLES") {
                        steps.push(WaitStep::Cycles(e));
                    } else if p.eat_kw("USEC") {
                        steps.push(WaitStep::Usec(e));
                    } else {
                        return Err(JamError::Syntax);
                    }
                }
                if !p.eat_sym(",") {
                    break;
                }
            }
            S::Wait { wait, steps, end }
        }
        "PADDING" => {
            let a = p.expr()?;
            p.expect_sym(",")?;
            let b = p.expr()?;
            p.expect_sym(",")?;
            let c = p.expr()?;
            p.expect_sym(",")?;
            S::Padding(Box::new([a, b, c, p.expr()?]))
        }
        _ => return Err(JamError::Syntax),
    })
}
