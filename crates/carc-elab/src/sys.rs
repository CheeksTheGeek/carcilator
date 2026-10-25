// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! System function and task calls.

use crate::expr::Lower;
use carc_ir::{Arg, DisplayKind, Op, RealBinOp, RealUnOp, Severity, SysFn, TypeId, ValueId};
use sv_lang::Expression;
use sv_lang_kinds::ExpressionKind as EK;

/// The text of a string-literal argument (looking through implicit conversions).
fn literal_text(e: Expression<'_>) -> Option<String> {
    let mut e = e;
    loop {
        match e.kind() {
            EK::StringLiteral => return e.string_literal_value(),
            EK::Conversion => e = e.conversion_operand()?,
            _ => return None,
        }
    }
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// `(format, arguments)` of a display-like call whose format starts at `args[first]`.
    fn fmt_and_args(&mut self, args: &[Expression<'d>], first: usize) -> (String, Vec<Arg>) {
        let mut vals = Vec::new();
        let mut fmt = String::new();
        let mut rest = first;
        if let Some(a) = args.get(first)
            && let Some(s) = literal_text(*a)
        {
            fmt = s;
            rest += 1;
        } else {
            // No format string: every argument prints in its default format.
            for a in args.iter().skip(first) {
                let is_str = a.expr_type().is_some_and(|t| t.canonical().is_string());
                let is_real = a.expr_type().is_some_and(|t| t.canonical().is_floating());
                fmt.push_str(if is_str {
                    "%s"
                } else if is_real {
                    "%g"
                } else {
                    "%d"
                });
            }
            rest = first;
        }
        for a in args.iter().skip(rest) {
            let v = self.expr(*a);
            vals.push(Arg::Val(v));
        }
        (fmt, vals)
    }

    fn sys_emit(&mut self, ty: TypeId, f: SysFn, args: Vec<Arg>) -> ValueId {
        self.b.emit(ty, Op::SysCall(f, args))
    }

    pub(crate) fn system_call(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let name = e.call_subroutine_name().unwrap_or_default();
        let args = e.operands();
        self.set_loc(sp);
        let void = self.b.types().void();
        match name.as_str() {
            "$display" | "$write" | "$strobe" | "$monitor" | "$displayb" | "$displayh"
            | "$displayo" | "$writeb" | "$writeh" | "$writeo" => {
                let kind = match name.as_str() {
                    "$strobe" => DisplayKind::Strobe,
                    "$monitor" => DisplayKind::Monitor,
                    n if n.starts_with("$write") => DisplayKind::Write,
                    _ => DisplayKind::Display,
                };
                if name.len() > 8
                    && !matches!(name.as_str(), "$strobe" | "$monitor")
                    && name != "$display"
                {
                    self.unsup(sp, &name);
                    return self.poison(ty);
                }
                let (fmt, a) = self.fmt_and_args(&args, 0);
                self.set_loc(sp);
                self.sys_emit(
                    void,
                    SysFn::Display {
                        kind,
                        fmt,
                        fd: false,
                    },
                    a,
                )
            }
            "$fdisplay" | "$fwrite" | "$fstrobe" | "$fmonitor" => {
                if args.is_empty() {
                    return self.poison(ty);
                }
                let kind = match name.as_str() {
                    "$fwrite" => DisplayKind::Write,
                    "$fstrobe" => DisplayKind::Strobe,
                    "$fmonitor" => DisplayKind::Monitor,
                    _ => DisplayKind::Display,
                };
                let fd = self.expr(args[0]);
                let (fmt, mut a) = self.fmt_and_args(&args, 1);
                a.insert(0, Arg::Val(fd));
                self.set_loc(sp);
                self.sys_emit(
                    void,
                    SysFn::Display {
                        kind,
                        fmt,
                        fd: true,
                    },
                    a,
                )
            }
            "$sformatf" => {
                let (fmt, a) = self.fmt_and_args(&args, 0);
                self.set_loc(sp);
                self.sys_emit(ty, SysFn::SFormatF { fmt }, a)
            }
            "$finish" | "$stop" => {
                let level = args
                    .first()
                    .and_then(|a| a.constant_value())
                    .and_then(|c| c.as_integer().and_then(|i| i.as_i64()))
                    .unwrap_or(1) as u8;
                let f = if name == "$finish" {
                    SysFn::Finish { level }
                } else {
                    SysFn::Stop { level }
                };
                self.sys_emit(void, f, vec![])
            }
            "$fatal" | "$error" | "$warning" | "$info" => {
                let sev = match name.as_str() {
                    "$fatal" => Severity::Fatal,
                    "$error" => Severity::Error,
                    "$warning" => Severity::Warning,
                    _ => Severity::Info,
                };
                let first = usize::from(name == "$fatal");
                let (fmt, a) = self.fmt_and_args(&args, first);
                self.set_loc(sp);
                self.sys_emit(void, SysFn::Severity { sev, fmt }, a)
            }
            "$time" => self.sys_emit(ty, SysFn::Time, vec![]),
            "$stime" => self.sys_emit(ty, SysFn::STime, vec![]),
            "$realtime" => self.sys_emit(ty, SysFn::RealTime, vec![]),
            "$random" | "$urandom" => {
                let f = if name == "$random" {
                    SysFn::Random
                } else {
                    SysFn::Urandom
                };
                let mut a = Vec::new();
                if let Some(x) = args.first() {
                    if name == "$random" {
                        match self.place(*x) {
                            Some((p, _)) => a.push(Arg::Place(p)),
                            None => return self.poison(ty),
                        }
                    } else {
                        let v = self.expr(*x);
                        a.push(Arg::Val(v));
                    }
                }
                self.sys_emit(ty, f, a)
            }
            "$urandom_range" => {
                let a: Vec<Arg> = args.iter().map(|x| Arg::Val(self.expr(*x))).collect();
                self.sys_emit(ty, SysFn::UrandomRange, a)
            }
            "$clog2" | "$countones" | "$onehot" | "$onehot0" | "$isunknown" => {
                let f = match name.as_str() {
                    "$clog2" => SysFn::Clog2,
                    "$countones" => SysFn::CountOnes,
                    "$onehot" => SysFn::OneHot,
                    "$onehot0" => SysFn::OneHot0,
                    _ => SysFn::IsUnknown,
                };
                let a: Vec<Arg> = args.iter().map(|x| Arg::Val(self.expr(*x))).collect();
                self.sys_emit(ty, f, a)
            }
            "$test$plusargs" => {
                let a: Vec<Arg> = args.iter().map(|x| Arg::Val(self.expr(*x))).collect();
                self.sys_emit(ty, SysFn::TestPlusargs, a)
            }
            "$signed" | "$unsigned" => match args.first() {
                Some(x) => {
                    let v = self.expr(*x);
                    self.set_loc(sp);
                    self.convert(v, ty)
                }
                None => self.poison(ty),
            },
            "$itor" => match args.first() {
                Some(x) => {
                    let v = self.expr(*x);
                    self.b.emit(ty, Op::IntToReal(v))
                }
                None => self.poison(ty),
            },
            "$rtoi" => match args.first() {
                Some(x) => {
                    let v = self.expr(*x);
                    self.b.emit(ty, Op::RealToInt(v))
                }
                None => self.poison(ty),
            },
            "$sqrt" | "$exp" | "$ln" | "$log10" | "$floor" | "$ceil" | "$sin" | "$cos" | "$tan"
            | "$asin" | "$acos" | "$atan" | "$sinh" | "$cosh" | "$tanh" => {
                let op = match name.as_str() {
                    "$sqrt" => RealUnOp::Sqrt,
                    "$exp" => RealUnOp::Exp,
                    "$ln" => RealUnOp::Ln,
                    "$log10" => RealUnOp::Log10,
                    "$floor" => RealUnOp::Floor,
                    "$ceil" => RealUnOp::Ceil,
                    "$sin" => RealUnOp::Sin,
                    "$cos" => RealUnOp::Cos,
                    "$tan" => RealUnOp::Tan,
                    "$asin" => RealUnOp::Asin,
                    "$acos" => RealUnOp::Acos,
                    "$atan" => RealUnOp::Atan,
                    "$sinh" => RealUnOp::Sinh,
                    "$cosh" => RealUnOp::Cosh,
                    _ => RealUnOp::Tanh,
                };
                match args.first() {
                    Some(x) => {
                        let v = self.expr(*x);
                        self.b.emit(ty, Op::RealUn(op, v))
                    }
                    None => self.poison(ty),
                }
            }
            "$pow" | "$atan2" | "$hypot" => {
                let op = match name.as_str() {
                    "$pow" => RealBinOp::Pow,
                    "$atan2" => RealBinOp::Atan2,
                    _ => RealBinOp::Hypot,
                };
                if args.len() != 2 {
                    return self.poison(ty);
                }
                let (a, b) = (self.expr(args[0]), self.expr(args[1]));
                self.b.emit(ty, Op::RealBin(op, a, b))
            }
            n if n.starts_with("$dump") || matches!(n, "$timeformat" | "$printtimescale") => {
                if n == "$timeformat" {
                    let a: Vec<Arg> = args.iter().map(|x| Arg::Val(self.expr(*x))).collect();
                    return self.sys_emit(void, SysFn::Timeformat, a);
                }
                self.sys_emit(void, SysFn::Ignored(name.clone()), vec![])
            }
            _ => {
                if let Some(v) = self.container_method(&name, e, ty) {
                    return v;
                }
                self.unsup(sp, &format!("system call {name}"));
                self.poison(ty)
            }
        }
    }
}
