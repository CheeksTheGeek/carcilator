// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Jam interpreter: variables, the stack, program flow and the JTAG instructions (spec "Program Flow", "Data Management",
//! "Jam Instruction Specifications").

use crate::data;
use crate::lex::{Stmt, Tok, lex};
use crate::parse::{Arr, Bi, DrScan, E, Init, Lv, PItem, Res, S, Un, WaitStep, label, parse};
use crate::{JamError, JamJtag, Outcome};
use periph::jtag::{Driver, State};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ty {
    Int,
    Bool,
    /// the literals 0 and 1, which are Integer or Boolean according to the context
    Lit,
}

#[derive(Clone, Copy, Debug)]
struct V {
    n: i64,
    ty: Ty,
}

impl V {
    fn int(self) -> Res<i64> {
        if self.ty == Ty::Bool { Err(JamError::Type) } else { Ok(self.n) }
    }
    fn boolean(self) -> Res<bool> {
        if self.ty == Ty::Int { Err(JamError::Type) } else { Ok(self.n != 0) }
    }
}

#[derive(Debug)]
enum Var {
    Int(i32),
    Bool(bool),
    IntArr { d: Vec<i32>, ro: bool },
    BoolArr { d: Vec<bool>, ro: bool },
}

enum Rec {
    Call(usize),
    For { var: String, at: usize },
    Push(i64),
}

enum Flow {
    Next,
    Jump(usize),
    Exit(i32),
}

pub struct Config {
    /// Statements executed before the player gives up (an endless loop in the program).
    pub step_limit: u64,
}

impl Default for Config {
    fn default() -> Config {
        Config { step_limit: 200_000_000 }
    }
}

pub struct Vm<'a, J: JamJtag> {
    stmts: Vec<Stmt>,
    cache: Vec<Option<Rc<S>>>,
    labels: HashMap<String, usize>,
    vars: HashMap<String, Var>,
    stack: Vec<Rec>,
    init: HashMap<String, i64>,
    jtag: &'a mut J,
    st: State,
    /// The player does not know the state of the TAP until it has forced Test-Logic-Reset (five TMS-high clocks) once.
    known: bool,
    dr_end: State,
    ir_end: State,
    pad: [usize; 4],
    pub out: Outcome,
    steps: u64,
    cfg: Config,
    line: usize,
}

fn hold(s: State) -> bool {
    s == State::TestLogicReset
}

impl<'a, J: JamJtag> Vm<'a, J> {
    pub fn new(src: &str, init: &[(&str, i64)], jtag: &'a mut J, cfg: Config) -> Result<Self, (JamError, usize)> {
        let stmts = lex(src)?;
        let mut labels = HashMap::new();
        for (i, s) in stmts.iter().enumerate() {
            if let Some(l) = label(s)
                && labels.insert(l.to_string(), i).is_some()
            {
                return Err((JamError::Label, s.line));
            }
        }
        let n = stmts.len();
        Ok(Vm {
            stmts,
            cache: vec![None; n],
            labels,
            vars: HashMap::new(),
            stack: Vec::new(),
            init: init.iter().map(|(k, v)| (k.to_ascii_uppercase(), *v)).collect(),
            jtag,
            st: State::TestLogicReset,
            known: false,
            dr_end: State::RunTestIdle,
            ir_end: State::RunTestIdle,
            pad: [0; 4],
            out: Outcome::default(),
            steps: 0,
            cfg,
            line: 0,
        })
    }

    pub fn run(mut self) -> Outcome {
        let mut pc = 0;
        let r = loop {
            if pc >= self.stmts.len() {
                break Err(JamError::NoExit);
            }
            self.steps += 1;
            if self.steps > self.cfg.step_limit {
                break Err(JamError::StepLimit);
            }
            self.line = self.stmts[pc].line;
            let s = match self.stmt(pc) {
                Ok(s) => s,
                Err(e) => break Err(e),
            };
            match self.exec(&s, pc) {
                Ok(Flow::Next) => pc += 1,
                Ok(Flow::Jump(t)) => pc = t,
                Ok(Flow::Exit(c)) => break Ok(c),
                Err(e) => break Err(e),
            }
        };
        match r {
            Ok(c) => self.out.exit_code = Some(c),
            Err(e) => {
                self.out.error = Some(e);
                self.out.error_line = self.line;
            }
        }
        self.out
    }

    fn stmt(&mut self, pc: usize) -> Res<Rc<S>> {
        if let Some(s) = &self.cache[pc] {
            return Ok(s.clone());
        }
        let s = Rc::new(parse(&self.stmts[pc])?);
        self.cache[pc] = Some(s.clone());
        Ok(s)
    }

    // ------------------------------------------------------------------------------------------------ expressions
    fn lit(n: i64) -> Res<V> {
        if !(i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&n) {
            return Err(JamError::Range);
        }
        Ok(V { n, ty: if n == 0 || n == 1 { Ty::Lit } else { Ty::Int } })
    }

    fn index(&self, ix: &E, len: usize) -> Res<usize> {
        let i = self.eval(ix)?.int()?;
        usize::try_from(i).ok().filter(|&i| i < len).ok_or(JamError::Index)
    }

    fn eval(&self, e: &E) -> Res<V> {
        Ok(match e {
            E::Lit(n) => Self::lit(*n)?,
            E::Var(n) => match self.vars.get(n) {
                Some(Var::Int(v)) => V { n: i64::from(*v), ty: Ty::Int },
                Some(Var::Bool(b)) => V { n: i64::from(*b), ty: Ty::Bool },
                Some(_) => return Err(JamError::Type),
                None => return Err(JamError::Undeclared),
            },
            E::Index(n, ix) => match self.vars.get(n) {
                Some(Var::IntArr { d, .. }) => V { n: i64::from(d[self.index(ix, d.len())?]), ty: Ty::Int },
                Some(Var::BoolArr { d, .. }) => V { n: i64::from(d[self.index(ix, d.len())?]), ty: Ty::Bool },
                Some(_) => return Err(JamError::Type),
                None => return Err(JamError::Undeclared),
            },
            E::Un(u, x) => {
                let v = self.eval(x)?;
                match u {
                    Un::Not => V { n: i64::from(!v.boolean()?), ty: Ty::Bool },
                    Un::Inv => V { n: i64::from(!(v.int()? as i32)), ty: Ty::Int },
                    Un::Neg => V { n: i64::from((v.int()? as i32).wrapping_neg()), ty: Ty::Int },
                }
            }
            E::Bin(op, a, b) => self.binary(*op, self.eval(a)?, self.eval(b)?)?,
            E::Func(f, x) => self.func(f, x)?,
        })
    }

    fn binary(&self, op: Bi, a: V, b: V) -> Res<V> {
        let int = |n: i32| V { n: i64::from(n), ty: Ty::Int };
        let bl = |b: bool| V { n: i64::from(b), ty: Ty::Bool };
        match op {
            Bi::LAnd => return Ok(bl(a.boolean()? && b.boolean()?)),
            Bi::LOr => return Ok(bl(a.boolean()? || b.boolean()?)),
            Bi::Eq | Bi::Ne => {
                let eq = match (a.ty, b.ty) {
                    (Ty::Int, Ty::Bool) | (Ty::Bool, Ty::Int) => return Err(JamError::Type),
                    _ => a.n == b.n,
                };
                return Ok(bl(eq == (op == Bi::Eq)));
            }
            _ => {}
        }
        let (x, y) = (a.int()? as i32, b.int()? as i32);
        Ok(match op {
            Bi::Lt => bl(x < y),
            Bi::Le => bl(x <= y),
            Bi::Gt => bl(x > y),
            Bi::Ge => bl(x >= y),
            Bi::Add => int(x.wrapping_add(y)),
            Bi::Sub => int(x.wrapping_sub(y)),
            Bi::Mul => int(x.wrapping_mul(y)),
            Bi::Div => int(x.checked_div(y).ok_or(JamError::DivZero)?),
            Bi::Mod => int(x.checked_rem(y).ok_or(JamError::DivZero)?),
            Bi::And => int(x & y),
            Bi::Or => int(x | y),
            Bi::Xor => int(x ^ y),
            Bi::Shl | Bi::Shr => {
                if !(0..32).contains(&y) {
                    return Err(JamError::Range);
                }
                int(if op == Bi::Shl { x.wrapping_shl(y as u32) } else { x >> y })
            }
            _ => unreachable!(),
        })
    }

    /// ABS, LOG2 (rounded up), SQRT (rounded down), CEIL and FLOOR. CEIL / FLOOR of a division, SQRT or LOG2 round that operation instead of
    /// the already rounded integer result (spec "Integer & Boolean Operations"); of anything else they are the identity.
    fn func(&self, f: &str, x: &E) -> Res<V> {
        let int = |n: i64| Self::lit(n).map(|v| V { ty: Ty::Int, ..v });
        let log2 = |v: i64, ceil: bool| -> Res<i64> {
            if v <= 0 {
                return Err(JamError::Range);
            }
            let fl = 63 - i64::from(v.leading_zeros());
            Ok(if ceil && v & (v - 1) != 0 { fl + 1 } else { fl })
        };
        let isqrt = |v: i64| -> Res<(i64, bool)> {
            if v < 0 {
                return Err(JamError::Range);
            }
            let mut r = (v as f64).sqrt() as i64;
            while r * r > v {
                r -= 1;
            }
            while (r + 1) * (r + 1) <= v {
                r += 1;
            }
            Ok((r, r * r == v))
        };
        match f {
            "ABS" => int(self.eval(x)?.int()?.abs()),
            "LOG2" => int(log2(self.eval(x)?.int()?, true)?),
            "SQRT" => int(isqrt(self.eval(x)?.int()?)?.0),
            _ => {
                let ceil = f == "CEIL";
                match x {
                    E::Bin(Bi::Div, a, b) => {
                        let (p, q) = (self.eval(a)?.int()?, self.eval(b)?.int()?);
                        if q == 0 {
                            return Err(JamError::DivZero);
                        }
                        let (d, r) = (p.div_euclid(q), p.rem_euclid(q));
                        // floor division is `div_euclid` for q > 0; adjust for q < 0
                        let fl = if q < 0 && r != 0 { d + 1 } else { d };
                        int(if ceil && p.rem_euclid(q.abs()) != 0 { fl + 1 } else { fl })
                    }
                    E::Func(g, y) if g == "SQRT" => {
                        let (r, exact) = isqrt(self.eval(y)?.int()?)?;
                        int(if ceil && !exact { r + 1 } else { r })
                    }
                    E::Func(g, y) if g == "LOG2" => int(log2(self.eval(y)?.int()?, ceil)?),
                    _ => self.eval(x),
                }
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ arrays
    /// The elements of an array argument, which must be exactly `len` long.
    fn arr_bits(&self, a: &Arr, len: usize) -> Res<Vec<bool>> {
        let bits = match a {
            Arr::Hex(h) => {
                let mut b = data::hex(h)?;
                if b.len() > len && b.len() - len < 8 && b[len..].iter().all(|&x| !x) {
                    b.truncate(len);
                }
                b
            }
            Arr::Var(n) => match self.vars.get(n) {
                Some(Var::BoolArr { d, .. }) => d.clone(),
                Some(_) => return Err(JamError::Type),
                None => return Err(JamError::Undeclared),
            },
            Arr::Range(n, lo, hi) => {
                let Some(Var::BoolArr { d, .. }) = self.vars.get(n) else { return Err(JamError::Type) };
                let (a, b) = self.range(lo, hi, d.len())?;
                d[a..=b].to_vec()
            }
        };
        if bits.len() == len { Ok(bits) } else { Err(JamError::Size) }
    }

    fn range(&self, lo: &E, hi: &E, len: usize) -> Res<(usize, usize)> {
        let (a, b) = (self.index(lo, len)?, self.index(hi, len)?);
        Ok((a.min(b), a.max(b)))
    }

    /// Store `bits` into a writable Boolean array argument.
    fn store(&mut self, a: &Arr, bits: &[bool]) -> Res<()> {
        let (n, lo) = match a {
            Arr::Hex(_) => return Err(JamError::Type),
            Arr::Var(n) => (n, 0),
            Arr::Range(n, lo, hi) => {
                let Some(Var::BoolArr { d, .. }) = self.vars.get(n) else { return Err(JamError::Type) };
                (n, self.range(lo, hi, d.len())?.0)
            }
        };
        match self.vars.get_mut(n) {
            Some(Var::BoolArr { d, ro: false }) => {
                if lo + bits.len() > d.len() || (matches!(a, Arr::Var(_)) && bits.len() != d.len()) {
                    return Err(JamError::Size);
                }
                d[lo..lo + bits.len()].copy_from_slice(bits);
                Ok(())
            }
            Some(Var::BoolArr { ro: true, .. }) => Err(JamError::ReadOnly),
            Some(_) => Err(JamError::Type),
            None => Err(JamError::Undeclared),
        }
    }

    fn declare(&mut self, boolean: bool, name: &str, size: &Option<E>, init: &Init) -> Res<()> {
        if self.vars.contains_key(name) {
            return Err(JamError::Redeclared);
        }
        let var = match size {
            None => {
                let ov = self.init.get(name).copied();
                match (boolean, init) {
                    (true, Init::None) => Var::Bool(match ov {
                        Some(0) | None => false,
                        Some(1) => true,
                        Some(_) => return Err(JamError::Range),
                    }),
                    (true, Init::Expr(e)) => {
                        let b = self.eval(e)?.boolean()?;
                        Var::Bool(match ov {
                            Some(0) => false,
                            Some(1) => true,
                            Some(_) => return Err(JamError::Range),
                            None => b,
                        })
                    }
                    (false, Init::None) => Var::Int(ov.map_or(Ok(0), i32::try_from_i64)?),
                    (false, Init::Expr(e)) => {
                        let v = self.eval(e)?.int()?;
                        Var::Int(ov.map_or(Ok(v as i32), i32::try_from_i64)?)
                    }
                    _ => return Err(JamError::Syntax),
                }
            }
            Some(sz) => {
                let n = self.eval(sz)?.int()?;
                let n = usize::try_from(n).ok().filter(|&n| n > 0).ok_or(JamError::Size)?;
                if boolean {
                    let (d, ro) = match init {
                        Init::None => (vec![false; n], false),
                        Init::Bin(s) => (data::bin(s)?, true),
                        Init::Hex(s) => (data::hex(s)?, true),
                        Init::Rlc(s) => (data::rlc(s)?, true),
                        Init::Aca(s) => (data::aca(s)?, true),
                        Init::List(v) => (v.iter().map(|e| self.eval(e)?.boolean()).collect::<Res<Vec<_>>>()?, true),
                        Init::Expr(e) => (vec![self.eval(e)?.boolean()?], true),
                    };
                    let mut d = d;
                    // a HEX string whose top digit has unused bits: only zero bits may be dropped
                    if d.len() > n && d.len() - n < 8 && d[n..].iter().all(|&x| !x) && matches!(init, Init::Hex(_)) {
                        d.truncate(n);
                    }
                    if d.len() != n {
                        return Err(JamError::Size);
                    }
                    Var::BoolArr { d, ro }
                } else {
                    let (d, ro) = match init {
                        Init::None => (vec![0; n], false),
                        Init::Expr(e) => (vec![self.eval(e)?.int()? as i32], true),
                        Init::List(v) => (v.iter().map(|e| Ok(self.eval(e)?.int()? as i32)).collect::<Res<Vec<_>>>()?, true),
                        _ => return Err(JamError::Syntax),
                    };
                    if d.len() != n {
                        return Err(JamError::Size);
                    }
                    Var::IntArr { d, ro }
                }
            }
        };
        self.vars.insert(name.to_string(), var);
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------ JTAG
    fn clocks(&mut self, seq: &[(bool, bool)]) -> Vec<bool> {
        self.out.clocks += seq.len() as u64;
        self.jtag.clocks(seq)
    }

    fn walk(&mut self, tms: &[bool]) {
        let seq: Vec<(bool, bool)> = tms.iter().map(|&t| (t, false)).collect();
        for &t in tms {
            self.st = self.st.next(t);
        }
        self.clocks(&seq);
    }

    /// Force Test-Logic-Reset once at the first use of the TAP: the state a device is in at the start of a program is unknown.
    fn sync(&mut self) {
        if !self.known {
            self.known = true;
            self.st = State::TestLogicReset;
            self.walk(&[true; 5]);
        }
    }

    /// Move to `to` along the paths of spec Table 14 (the shortest ones); a stable state to itself is one clock.
    fn goto(&mut self, to: State) {
        let was_known = self.known;
        self.sync();
        if !was_known && to == State::TestLogicReset {
            return;
        }
        if self.st == to {
            if matches!(to, State::TestLogicReset | State::RunTestIdle | State::PauseDr | State::PauseIr) {
                self.walk(&[hold(to)]);
            }
            return;
        }
        let p = Driver::path(self.st, to);
        self.walk(&p);
    }

    /// Shift `data` (padded) through DR or IR from the current state and park in `end`; the data bits that were captured come back.
    fn scan(&mut self, ir: bool, data: &[bool], end: State) -> Res<Vec<bool>> {
        let (pre, post) = if ir { (self.pad[2], self.pad[3]) } else { (self.pad[0], self.pad[1]) };
        let shift = if ir { State::ShiftIr } else { State::ShiftDr };
        self.sync();
        let mut seq: Vec<(bool, bool)> = Vec::new();
        let mut st = self.st;
        for t in Driver::path(st, shift) {
            seq.push((t, false));
            st = st.next(t);
        }
        let base = seq.len();
        let bits: Vec<bool> = std::iter::repeat_n(true, pre).chain(data.iter().copied()).chain(std::iter::repeat_n(true, post)).collect();
        for (i, &b) in bits.iter().enumerate() {
            let last = i + 1 == bits.len();
            seq.push((last, b));
            st = st.next(last);
        }
        let pause = if ir { State::PauseIr } else { State::PauseDr };
        let tail: Vec<bool> = if end == pause { vec![false] } else { std::iter::once(true).chain(Driver::path(State::UpdateDr, end)).collect() };
        // Update-DR and Update-IR both continue as Select-DR / Run-Test/Idle, so the path from Update-DR serves both
        for t in tail {
            seq.push((t, false));
            st = st.next(t);
        }
        self.st = st;
        let got = self.clocks(&seq);
        Ok(got[base + pre..base + pre + data.len()].to_vec())
    }

    fn scan_len(&self, e: &E) -> Res<usize> {
        usize::try_from(self.eval(e)?.int()?).ok().filter(|&n| n > 0).ok_or(JamError::Size)
    }

    // ------------------------------------------------------------------------------------------------ statements
    fn target(&self, l: &str) -> Res<usize> {
        self.labels.get(l).copied().ok_or(JamError::Label)
    }

    fn exec(&mut self, s: &S, pc: usize) -> Res<Flow> {
        match s {
            S::Nop => {}
            S::Crc => return Err(JamError::CrcStatement),
            S::Decl { boolean, name, size, init } => self.declare(*boolean, name, size, init)?,
            S::Goto(l) => return Ok(Flow::Jump(self.target(l)?)),
            S::Call(l) => {
                let t = self.target(l)?;
                self.stack.push(Rec::Call(pc + 1));
                return Ok(Flow::Jump(t));
            }
            S::Return => match self.stack.pop() {
                Some(Rec::Call(r)) => return Ok(Flow::Jump(r)),
                _ => return Err(JamError::Stack),
            },
            S::Exit(e) => return Ok(Flow::Exit(self.eval(e)?.int()? as i32)),
            S::Export(k, e) => {
                let v = self.eval(e)?.int()?;
                self.out.exports.push((k.clone(), v));
            }
            S::If(c, t) => {
                if self.eval(c)?.boolean()? {
                    return self.exec(t, pc);
                }
            }
            S::Let(lv, e) => {
                let v = self.eval(e)?;
                match lv {
                    Lv::Var(n) => match self.vars.get_mut(n) {
                        Some(Var::Int(x)) => *x = v.int()? as i32,
                        Some(Var::Bool(x)) => *x = v.boolean()?,
                        Some(_) => return Err(JamError::Type),
                        None => return Err(JamError::Undeclared),
                    },
                    Lv::Elem(n, ix) => {
                        let len = match self.vars.get(n) {
                            Some(Var::IntArr { d, .. }) => d.len(),
                            Some(Var::BoolArr { d, .. }) => d.len(),
                            Some(_) => return Err(JamError::Type),
                            None => return Err(JamError::Undeclared),
                        };
                        let i = self.index(ix, len)?;
                        match self.vars.get_mut(n) {
                            Some(Var::IntArr { d, ro: false }) => d[i] = v.int()? as i32,
                            Some(Var::BoolArr { d, ro: false }) => d[i] = v.boolean()?,
                            _ => return Err(JamError::ReadOnly),
                        }
                    }
                }
            }
            S::For { var, from, to, step } => {
                let f = self.eval(from)?.int()?;
                // the end and the step are evaluated here only for their errors; NEXT evaluates them again (they are re-read from the
                // FOR statement: "the terminating condition is evaluated" at NEXT)
                self.eval(to)?.int()?;
                if let Some(st) = step
                    && self.eval(st)?.int()? == 0
                {
                    return Err(JamError::Range);
                }
                match self.vars.get_mut(var) {
                    Some(Var::Int(x)) => *x = f as i32,
                    Some(_) => return Err(JamError::Type),
                    None => return Err(JamError::Undeclared),
                }
                self.stack.push(Rec::For { var: var.clone(), at: pc });
            }
            S::Next(var) => {
                let Some(Rec::For { var: v, at }) = self.stack.last() else { return Err(JamError::Stack) };
                if v != var {
                    return Err(JamError::Stack);
                }
                let at = *at;
                let for_stmt = self.stmt(at)?;
                let S::For { to, step, .. } = &*for_stmt else { return Err(JamError::Stack) };
                let end = self.eval(to)?.int()?;
                let step = match step {
                    Some(e) => self.eval(e)?.int()?,
                    None => 1,
                };
                if step == 0 {
                    return Err(JamError::Range);
                }
                let Some(Var::Int(x)) = self.vars.get_mut(var) else { return Err(JamError::Type) };
                *x = x.wrapping_add(step as i32);
                let done = if step > 0 { i64::from(*x) > end } else { i64::from(*x) < end };
                if done {
                    self.stack.pop();
                } else {
                    return Ok(Flow::Jump(at + 1));
                }
            }
            S::Push(e) => {
                let v = self.eval(e)?;
                self.stack.push(Rec::Push(v.n));
            }
            S::Pop(n) => {
                let Some(Rec::Push(v)) = self.stack.pop() else { return Err(JamError::Stack) };
                match self.vars.get_mut(n) {
                    Some(Var::Int(x)) => *x = v as i32,
                    Some(Var::Bool(x)) => {
                        if !(0..=1).contains(&v) {
                            return Err(JamError::Range);
                        }
                        *x = v == 1;
                    }
                    Some(_) => return Err(JamError::Type),
                    None => return Err(JamError::Undeclared),
                }
            }
            S::Print(items) => {
                let mut m = String::new();
                for it in items {
                    match it {
                        PItem::Str(s) => m.push_str(s),
                        PItem::Expr(e) => m.push_str(&self.eval(e)?.n.to_string()),
                        PItem::Chr(e) => m.push(char::from(self.eval(e)?.int()? as u8)),
                    }
                }
                self.out.messages.push(m);
            }
            S::Irstop(st) => self.ir_end = *st,
            S::Drstop(st) => self.dr_end = *st,
            S::Padding(p) => {
                for (i, e) in p.iter().enumerate() {
                    self.pad[i] = usize::try_from(self.eval(e)?.int()?).map_err(|_| JamError::Range)?;
                }
            }
            S::State(v) => {
                self.goto(v[0]);
                for &n in &v[1..] {
                    let t = [false, true].into_iter().find(|&t| self.st.next(t) == n).ok_or(JamError::State)?;
                    self.walk(&[t]);
                }
            }
            S::Wait { wait, steps, end } => {
                let ws = wait.unwrap_or(State::RunTestIdle);
                if !matches!(ws, State::TestLogicReset | State::RunTestIdle | State::PauseDr | State::PauseIr) {
                    return Err(JamError::State);
                }
                if self.st != ws {
                    self.goto(ws);
                }
                for st in steps {
                    match st {
                        WaitStep::Cycles(e) => {
                            let n = usize::try_from(self.eval(e)?.int()?).map_err(|_| JamError::Range)?;
                            self.walk(&vec![hold(ws); n]);
                        }
                        WaitStep::Usec(e) => {
                            let n = u64::try_from(self.eval(e)?.int()?).map_err(|_| JamError::Range)?;
                            self.out.delay_us += n;
                            self.jtag.delay_us(n);
                        }
                    }
                }
                let e = end.unwrap_or(State::RunTestIdle);
                if self.st != e {
                    self.goto(e);
                }
            }
            S::Irscan(len, data) => {
                let n = self.scan_len(len)?;
                let bits = self.arr_bits(data, n)?;
                self.scan(true, &bits, self.ir_end)?;
            }
            S::Drscan(d) => {
                let DrScan { len, data, cap, cmp } = &**d;
                let n = self.scan_len(len)?;
                let bits = self.arr_bits(data, n)?;
                let want = match cmp {
                    Some((c, m, _)) => Some((self.arr_bits(c, n)?, self.arr_bits(m, n)?)),
                    None => None,
                };
                let got = self.scan(false, &bits, self.dr_end)?;
                if let Some(c) = cap {
                    self.store(c, &got)?;
                }
                if let (Some((c, m)), Some((_, _, res))) = (want, cmp) {
                    let ok = (0..n).all(|i| !m[i] || got[i] == c[i]);
                    match self.vars.get_mut(res) {
                        Some(Var::Bool(x)) => *x = ok,
                        Some(_) => return Err(JamError::Type),
                        None => return Err(JamError::Undeclared),
                    }
                }
            }
        }
        Ok(Flow::Next)
    }
}

trait TryFromI64: Sized {
    fn try_from_i64(v: i64) -> Res<Self>;
}

impl TryFromI64 for i32 {
    fn try_from_i64(v: i64) -> Res<i32> {
        i32::try_from(v).map_err(|_| JamError::Range)
    }
}

/// All NOTE statements of a program in order (key, value), and the CRC check, without executing it.
pub fn notes(src: &str) -> Result<Vec<(String, String)>, (JamError, usize)> {
    Ok(lex(src)?.iter().filter_map(|s| match s.toks.first() {
        Some(Tok::Note(k, v)) => Some((k.clone(), v.clone())),
        _ => None,
    }).collect())
}

/// `(expected, actual)` CRC: the value of the CRC statement (if any) and the CRC of the file up to it (spec appendix B).
pub fn crc(src: &str) -> Result<(Option<u16>, u16), (JamError, usize)> {
    let stmts = lex(src)?;
    for s in &stmts {
        if let Some(Tok::Crc(v, off)) = s.toks.first() {
            let exp = u16::from_str_radix(v, 16).map_err(|_| (JamError::Syntax, s.line))?;
            return Ok((Some(exp), data::crc16(&src.as_bytes()[..*off])));
        }
    }
    Ok((None, data::crc16(src.as_bytes())))
}
