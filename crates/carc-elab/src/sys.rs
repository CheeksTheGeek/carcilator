// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! System function and task calls.

use crate::expr::Lower;
use carc_ir::{
    Arg, BinOp, DisplayKind, DistKind, DumpOp, FinishKind, Idx as _, Op, RealBinOp, RealUnOp,
    Severity, StrOp, SysFn, Terminator, TypeId, ValueId, WriteKind,
};
use std::collections::HashMap;
use sv_lang::{Expression, SourceSpan};
use sv_lang_kinds::ExpressionKind as EK;

/// Put the LRM marker (byte 1) before every `%v` and `%p` of `fmt`: the renderers print the strength format of
/// 21.2.1.4 (three characters per scalar) for a marked `%v` and Verilator's for a plain one, and the
/// assignment pattern of 21.2.1.6 (packed structures by member, an unknown scalar as `x`) for a marked `%p`.
/// A `%v` whose argument has a statically known strength pair gets the longer marker `\u{2}` `s0` `s1`
/// (the levels as the characters `'0' + level`) instead: the renderers then print that strength.
fn mark_strength(fmt: &str, st: &[Option<(u8, u8)>]) -> String {
    let b = fmt.as_bytes();
    let mut out = String::with_capacity(fmt.len());
    let mut i = 0;
    let mut k = 0;
    while i < b.len() {
        if b[i] != b'%' {
            let n = fmt[i..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&fmt[i..i + n]);
            i += n;
            continue;
        }
        if b.get(i + 1) == Some(&b'%') {
            out.push_str("%%");
            i += 2;
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && matches!(b[j], b'0'..=b'9' | b'-' | b'.') {
            j += 1;
        }
        if j < b.len() && matches!(b[j], b'v' | b'V') {
            match st.get(k).copied().flatten() {
                Some((s0, s1)) => {
                    out.push('\u{2}');
                    out.push(char::from(b'0' + s0));
                    out.push(char::from(b'0' + s1));
                }
                None => out.push('\u{1}'),
            }
        }
        if j < b.len() && matches!(b[j], b'p' | b'P') {
            out.push('\u{1}');
        }
        if j < b.len() && !matches!(b[j], b'm' | b'M' | b'l' | b'L') {
            k += 1;
        }
        out.push_str(&fmt[i..j.min(b.len())]);
        i = j;
    }
    out
}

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

/// The operands of a `$c` call. A call with several arguments reaches the elaborator as one
/// concatenation (`carc_front::inline_c`): its operands, in order, are the arguments.
fn c_operands<'d>(e: Expression<'d>) -> Vec<Expression<'d>> {
    let ops = e.operands();
    if let [a] = ops.as_slice() {
        let mut a = *a;
        while a.kind() == EK::Conversion {
            match a.conversion_operand() {
                Some(x) => a = x,
                None => break,
            }
        }
        if a.kind() == EK::Concatenation {
            return a.operands();
        }
    }
    ops
}

/// The value of a `$countbits` control argument (`'0`, `'1`, `'x`, `'z`, or a constant bit).
fn ctrl_bit(e: Expression<'_>) -> Option<sv_lang::Bit> {
    let mut e = e;
    while e.kind() == EK::Conversion {
        e = e.conversion_operand()?;
    }
    if let Some(b) = e.unbased_unsized_literal_bit() {
        return Some(b);
    }
    let cv = e.constant_value()?;
    cv.as_integer()?.bits().first().copied()
}

/// The text of a constant string argument: a literal or any constant-folded value.
fn const_text(e: Expression<'_>) -> Option<String> {
    literal_text(e).or_else(|| {
        let mut e = e;
        while e.kind() == EK::Conversion {
            e = e.conversion_operand()?;
        }
        let cv = e.constant_value()?;
        cv.as_str()
            .map(str::to_string)
            .or_else(|| cv.as_integer().and_then(int_text))
    })
}

/// The text of an integral constant holding a string (`{name_p, "=%s"}` with an untyped string
/// parameter): its bytes from the most significant, leading NULs dropped (LRM 5.9).
fn int_text(v: &sv_lang::SVInt) -> Option<String> {
    let bits = v.bits();
    if bits.iter().any(|b| b.is_unknown()) {
        return None;
    }
    let mut out = Vec::new();
    for byte in bits.chunks(8).rev() {
        let c = byte.iter().enumerate().fold(0u8, |a, (i, b)| {
            a | (u8::from(*b == sv_lang::Bit::One) << i)
        });
        if c != 0 || !out.is_empty() {
            out.push(c);
        }
    }
    String::from_utf8(out).ok()
}

/// Number of arguments a format string consumes (`%%`, `%m` and `%l` take none).
fn consumed_args(fmt: &str) -> usize {
    let mut n = 0;
    let mut it = fmt.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            continue;
        }
        let spec = it
            .by_ref()
            .find(|c| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')));
        if !matches!(spec, Some('%' | 'm' | 'M' | 'l' | 'L') | None) {
            n += 1;
        }
    }
    n
}

/// Byte offset of the conversion letter of the `k`-th argument-consuming specifier of `fmt`.
fn spec_pos(fmt: &str, k: usize) -> Option<usize> {
    let b = fmt.as_bytes();
    let (mut i, mut n) = (0, 0);
    while i < b.len() {
        if b[i] != b'%' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && (b[j].is_ascii_digit() || matches!(b[j], b'.' | b'-' | b'+')) {
            j += 1;
        }
        let c = *b.get(j)?;
        if !matches!(c, b'%' | b'm' | b'M' | b'l' | b'L') {
            if n == k {
                return Some(j);
            }
            n += 1;
        }
        i = j + 1;
    }
    None
}

/// The conversion letter of the `k`-th argument-consuming specifier of `fmt`, lower-cased.
fn spec_of(fmt: &str, k: usize) -> Option<char> {
    spec_pos(fmt, k).map(|p| char::from(fmt.as_bytes()[p]).to_ascii_lowercase())
}

/// `fmt` with the conversion letter of its `k`-th argument specifier replaced by `c`.
fn respec(fmt: &str, k: usize, c: char) -> String {
    match spec_pos(fmt, k) {
        Some(p) => format!("{}{c}{}", &fmt[..p], &fmt[p + 1..]),
        None => fmt.to_string(),
    }
}

/// `("$displayb") -> ("$display", 'b')`: the base task name and its default radix.
fn split_radix(name: &str) -> (&str, char) {
    match name.strip_suffix(['b', 'h', 'o']) {
        Some(base)
            if matches!(
                base,
                "$display"
                    | "$write"
                    | "$strobe"
                    | "$monitor"
                    | "$fdisplay"
                    | "$fwrite"
                    | "$fstrobe"
                    | "$fmonitor"
            ) =>
        {
            (base, name.chars().last().unwrap_or('d'))
        }
        _ => (name, 'd'),
    }
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// The switch network and member index of the net `e` names (`defs::switch`).
    fn sw_member_of(&self, e: Expression<'d>) -> Option<(usize, usize)> {
        let mut n = e;
        while n.kind() == EK::Conversion {
            n = n.conversion_operand()?;
        }
        let v = *self.cx.info().var_of.get(&n.referenced_symbol()?.id())?;
        self.cx.info().sw_member.get(&v).copied()
    }

    /// The declared charge strength of the net `e` names, if any.
    fn net_charge(&self, e: Expression<'d>) -> Option<sv_lang::ChargeStrength> {
        let mut n = e;
        while n.kind() == EK::Conversion {
            n = n.conversion_operand()?;
        }
        n.referenced_symbol()?.net_charge_strength()
    }

    /// Is `e` (through implicit conversions) a reference to a net?
    fn net_symbol(&self, e: Expression<'d>) -> bool {
        let mut n = e;
        while n.kind() == EK::Conversion {
            match n.conversion_operand() {
                Some(x) => n = x,
                None => break,
            }
        }
        n.kind() == EK::NamedValue
            && n.referenced_symbol()
                .is_some_and(|s| s.kind() == sv_lang_kinds::SymbolKind::Net)
    }

    /// `(format, arguments)` of a display-like call whose format starts at `args[first]`.
    ///
    /// Arguments beyond what the format consumes print in the default radix and string literals
    /// among them are spliced into the format text, as in the reference (`$write("x", a, "\n")`
    /// prints `xa5` and a newline).
    fn fmt_and_args(
        &mut self,
        args: &[Expression<'d>],
        first: usize,
        radix: char,
    ) -> (String, Vec<Arg>) {
        let mut vals = Vec::new();
        let mut fmt = String::new();
        let mut rest = first;
        let mut needed = 0;
        if let Some(a) = args.get(first)
            && let Some(s) = literal_text(*a)
        {
            needed = consumed_args(&s);
            fmt = s;
            rest += 1;
        }
        let mut strengths: Vec<Option<(u8, u8)>> = Vec::new();
        for (k, a) in args.iter().skip(rest).enumerate() {
            // `%v`: the strength of a net with one static driver (21.2.1.5)
            let st = if k < needed
                && spec_of(&fmt, k) == Some('v')
                && self.cx.mode.lrm_sysio
                && self.sw_member_of(*a).is_none()
            {
                self.net_static_strength(*a)
            } else {
                None
            };
            let dyn_net = st.is_none()
                && k < needed
                && spec_of(&fmt, k) == Some('v')
                && self.cx.mode.lrm_sysio
                && self.net_symbol(*a);
            strengths.push(st);
            if k >= needed {
                if let Some(text) = literal_text(*a) {
                    fmt.push_str(&text.replace('%', "%%"));
                    continue;
                }
                let is_str = a.expr_type().is_some_and(|t| t.canonical().is_string());
                let is_real = a.expr_type().is_some_and(|t| t.canonical().is_floating());
                fmt.push_str(if is_str {
                    "%s"
                } else if is_real {
                    "%g"
                } else {
                    match radix {
                        'b' => "%b",
                        'h' => "%h",
                        'o' => "%o",
                        _ => "%d",
                    }
                });
            }
            // `%p` (and, non-standard like most simulators, `%s`) of an enum prints its member
            // name, or the value in decimal when it is none (t_enum_type_methods,
            // t_enum_large_methods). slang converts a constant member under `%s` to a string.
            let mut a = *a;
            while a.kind() == EK::Conversion
                && let Some(op) = a.conversion_operand()
                && op.expr_type().is_some_and(|t| t.canonical().is_enum())
            {
                a = op;
            }
            // `%v` of a net with several or unknown drivers: the runtime computes the strength of
            // every bit from the net's drivers (28.12) and the renderer prints that vector.
            if st.is_none()
                && dyn_net
                && let Some((gi, mi)) = self.sw_member_of(a)
            {
                let sv = self.sw_solve_value(gi, mi);
                strengths.pop();
                strengths.push(Some((9, 9)));
                vals.push(Arg::Val(sv));
                continue;
            }
            if st.is_none()
                && dyn_net
                && let Some((p, ty)) = self.place(a)
                && let Some(w) = self.b.types().bits_info(ty).map(|i| i.width)
            {
                let sty = self.b.types().bits(w * 8, false, false);
                let charge = match self.net_charge(a) {
                    Some(sv_lang::ChargeStrength::Small) => 1,
                    Some(sv_lang::ChargeStrength::Large) => 4,
                    _ => 2,
                };
                let sv = self.sys_emit(sty, SysFn::NetStrength { charge }, vec![Arg::Place(p)]);
                strengths.pop();
                strengths.push(Some((9, 9)));
                vals.push(Arg::Val(sv));
                continue;
            }
            let v = self.expr(a);
            let v = match (k < needed, a.expr_type()) {
                (true, Some(t))
                    if t.canonical().is_enum() && matches!(spec_of(&fmt, k), Some('p' | 's')) =>
                {
                    match self.enum_members(&t) {
                        Some((ety, m)) if !m.is_empty() => {
                            fmt = respec(&fmt, k, 's');
                            self.enum_name_value(v, ety, &m, true)
                        }
                        _ => v,
                    }
                }
                _ => v,
            };
            vals.push(Arg::Val(v));
        }
        if self.cx.mode.lrm_sysio {
            fmt = mark_strength(&fmt, &strengths);
        }
        (fmt, vals)
    }

    /// The severity tasks and failing assertions, as Verilator's V3Assert lowers them
    /// (`V3Assert.cpp:499-523` message text, `verilog.y:4332-4343` the `$stop` that follows an
    /// error or fatal): `[time] %Severity: file:line: [Assertion failed in ]%m[: message]`.
    pub(crate) fn fire_message(
        &mut self,
        sp: SourceSpan,
        sev: Severity,
        fmt: &str,
        args: Vec<Arg>,
    ) -> ValueId {
        // `$error` stops only where a failed assertion does (`--stop-fail`, `--verilator-compat`); LRM 20.10
        // makes it a severity, not a stop. `$fatal` always ends the run.
        let stop = !self.cx.mode.no_stop_fail;
        self.fire_message_stop(sp, sev, fmt, args, stop)
    }

    /// The message of a failing assertion: no `$stop` under `--no-stop-fail`.
    pub(crate) fn fire_assert_message(&mut self, sp: SourceSpan, fmt: &str) -> ValueId {
        let stop = !self.cx.mode.no_stop_fail;
        self.fire_message_stop(sp, Severity::Error, fmt, Vec::new(), stop)
    }

    pub(crate) fn fire_message_stop(
        &mut self,
        sp: SourceSpan,
        sev: Severity,
        fmt: &str,
        mut args: Vec<Arg>,
        stop: bool,
    ) -> ValueId {
        let (file, line) = self.cx.base_line(sp);
        let (prefix, failed) = match sev {
            Severity::Fatal => ("%%Fatal", "Assertion failed in "),
            Severity::Error => ("%%Error", "Assertion failed in "),
            Severity::Warning => ("%%Warning", ""),
            Severity::Info => ("-Info", ""),
        };
        let sep = if fmt.is_empty() { "" } else { ": " };
        let text = format!("[%0t] {prefix}: {file}:{line}: {failed}%m{sep}{fmt}\n");
        let t64 = self.b.types().bits(64, false, false);
        self.set_loc(sp);
        let now = self.sys_emit(t64, SysFn::Time, vec![]);
        args.insert(0, Arg::Val(now));
        let void = self.b.types().void();
        let shown = self.sys_emit(
            void,
            SysFn::Display {
                kind: DisplayKind::Write,
                fmt: text,
                fd: false,
            },
            args,
        );
        match sev {
            // `$fatal` always stops (`VL_STOP_MT(.., false)`).
            Severity::Fatal => {
                self.set_loc(sp);
                self.b.terminate(Terminator::Finish(FinishKind::Stop(1)));
                let rest = self.b.new_block();
                self.b.switch_to(rest);
            }
            Severity::Error if stop => self.stop_maybe(sp),
            _ => {}
        }
        shown
    }

    /// `$stop` (`VL_STOP_MT(.., maybe = true)`): within `+verilator+error+limit+` the run goes
    /// on; otherwise it aborts at once and nothing after it in this thread runs.
    pub(crate) fn stop_maybe(&mut self, sp: SourceSpan) {
        let bt = self.b.types().bits(1, false, false);
        self.set_loc(sp);
        let ignored = self.b.emit(bt, Op::SysCall(SysFn::StopIgnored, Vec::new()));
        let (stop, rest) = (self.b.new_block(), self.b.new_block());
        self.b.branch(ignored, rest, stop);
        self.b.switch_to(stop);
        self.set_loc(sp);
        self.b.terminate(Terminator::Finish(FinishKind::Stop(1)));
        self.b.switch_to(rest);
    }

    pub(crate) fn sys_emit(&mut self, ty: TypeId, mut f: SysFn, args: Vec<Arg>) -> ValueId {
        if let SysFn::Display { fmt, .. } | SysFn::SFormatF { fmt } = &mut f
            && has_lib_spec(fmt)
        {
            // `%l`: library and module name of the scope (Verilator prints `work.<module>`).
            let lib = format!("work.{}", self.cx.info().body.name()).replace('%', "%%");
            *fmt = expand_lib(fmt, &lib);
        }
        if let SysFn::Display { fmt, .. } | SysFn::SFormatF { fmt } = &mut f
            && (!self.m_path.is_empty() || self.m_base.is_some())
        {
            *fmt = with_block_path(fmt, self.m_base.as_deref(), &self.m_path);
        }
        self.b.emit(ty, Op::SysCall(f, args))
    }

    pub(crate) fn system_call(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let name = e.call_subroutine_name().unwrap_or_default();
        let args = e.operands();
        self.set_loc(sp);
        let void = self.b.types().void();
        match name.as_str() {
            "$cast" => self.dollar_cast(e, ty),
            "randomize" | "rand_mode" | "constraint_mode" | "pre_randomize" | "post_randomize"
                if crate::randomize::enabled() =>
            {
                self.rand_builtin(e, &name, ty)
            }
            "$display" | "$write" | "$strobe" | "$monitor" | "$displayb" | "$displayh"
            | "$displayo" | "$writeb" | "$writeh" | "$writeo" | "$strobeb" | "$strobeh"
            | "$strobeo" | "$monitorb" | "$monitorh" | "$monitoro" => {
                let (base, radix) = split_radix(&name);
                let kind = match base {
                    "$strobe" => DisplayKind::Strobe,
                    "$monitor" => DisplayKind::Monitor,
                    "$write" => DisplayKind::Write,
                    _ => DisplayKind::Display,
                };
                let (fmt, a) = self.fmt_and_args(&args, 0, radix);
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
            "$fdisplay" | "$fwrite" | "$fstrobe" | "$fmonitor" | "$fdisplayb" | "$fdisplayh"
            | "$fdisplayo" | "$fwriteb" | "$fwriteh" | "$fwriteo" | "$fstrobeb" | "$fstrobeh"
            | "$fstrobeo" | "$fmonitorb" | "$fmonitorh" | "$fmonitoro" => {
                if args.is_empty() {
                    return self.poison(ty);
                }
                let (base, radix) = split_radix(&name);
                let kind = match base {
                    "$fwrite" => DisplayKind::Write,
                    "$fstrobe" => DisplayKind::Strobe,
                    "$fmonitor" => DisplayKind::Monitor,
                    _ => DisplayKind::Display,
                };
                let fd = self.expr(args[0]);
                let (fmt, mut a) = self.fmt_and_args(&args, 1, radix);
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
                let (fmt, a) = self.fmt_and_args(&args, 0, 'd');
                self.set_loc(sp);
                self.sys_emit(ty, SysFn::SFormatF { fmt }, a)
            }
            "$sformat" | "$swrite" | "$swriteb" | "$swriteo" | "$swriteh" if args.len() >= 2 => {
                let radix = match name.as_str() {
                    "$swriteb" => 'b',
                    "$swriteo" => 'o',
                    "$swriteh" => 'h',
                    _ => 'd',
                };
                let Some((dst, dty)) = self.place(args[0]) else {
                    self.unsup(sp, "$sformat destination");
                    return self.poison(ty);
                };
                let (fmt, a) = self.fmt_and_args(&args, 1, radix);
                self.set_loc(sp);
                let st = self.b.types().string();
                let v = self.sys_emit(st, SysFn::SFormatF { fmt }, a);
                let v = if self.is_bits(dty) {
                    self.b.emit(dty, Op::Str(StrOp::ToBits, vec![v]))
                } else {
                    self.fit(v, dty)
                };
                self.b.write(dst, v, WriteKind::Blocking);
                self.b.uint(1, 0)
            }
            "$exit" => self.sys_emit(void, SysFn::ProgExit, vec![]),
            "$finish" | "$stop" => {
                let level = args
                    .first()
                    .and_then(|a| a.constant_value())
                    .and_then(|c| c.as_integer().and_then(|i| i.as_i64()))
                    .unwrap_or(1) as u8;
                if name == "$stop" {
                    self.stop_maybe(sp);
                    return self.b.uint(1, 0);
                }
                // LRM mode: a bare `$finish` is level 1, the runtime default; compat: Verilator's full report
                if !self.cx.mode.lrm_sysio {
                    self.sys_emit(void, SysFn::FinishLevel(2), vec![]);
                } else if !args.is_empty() || level != 1 {
                    self.sys_emit(void, SysFn::FinishLevel(level.min(2)), vec![]);
                }
                self.sys_emit(void, SysFn::Finish { level }, vec![])
            }
            "$fatal" | "$error" | "$warning" | "$info" => {
                let sev = match name.as_str() {
                    "$fatal" => Severity::Fatal,
                    "$error" => Severity::Error,
                    "$warning" => Severity::Warning,
                    _ => Severity::Info,
                };
                let first = usize::from(name == "$fatal");
                // 20.10: the first argument of `$fatal` is the `$finish` diagnostic level (20.2; default 1):
                // 0 prints nothing for the termination, 1 the location, 2 also the statistics.
                if name == "$fatal" {
                    let level = args
                        .first()
                        .and_then(|a| a.constant_value())
                        .and_then(|c| c.as_integer().and_then(|i| i.as_i64()))
                        .unwrap_or(1)
                        .clamp(0, 2) as u8;
                    if !self.cx.mode.lrm_sysio {
                        self.sys_emit(void, SysFn::FinishLevel(2), vec![]);
                    } else if !args.is_empty() || level != 1 {
                        self.sys_emit(void, SysFn::FinishLevel(level), vec![]);
                    }
                }
                let (fmt, a) = self.fmt_and_args(&args, first, 'd');
                self.fire_message(sp, sev, &fmt, a)
            }
            // The default disable condition of the instantiation scope (17.4, 16.14.7).
            "$inferred_disable" => {
                let v = self.inferred_disable();
                self.fit(v, ty)
            }
            // 20.4.1: `$timeunit` / `$timeprecision` are the power of ten (in seconds) of the unit
            // or precision of the scope of the call, or of the named module.
            "$timeunit" | "$timeprecision" => {
                let unit = name == "$timeunit";
                let ts = args.first().and_then(|a| {
                    let sym = a.arbitrary_symbol().or_else(|| a.referenced_symbol())?;
                    let d = sym.instance_definition()?;
                    d.definition_time_scale()
                });
                let exp = match (args.first(), ts) {
                    (Some(_), Some(ts)) => {
                        let t = if unit { ts.base } else { ts.precision };
                        i64::from(crate::defs::time_exp(t.unit, t.magnitude))
                    }
                    (Some(_), None) => {
                        self.unsup(sp, "$timeunit of a scope without a timescale");
                        return self.poison(ty);
                    }
                    (None, _) if unit => i64::from(self.cx.info().time_exp),
                    (None, _) => i64::from(self.cx.info().time_prec),
                };
                let v = self.b.sint(32, exp);
                self.fit(v, ty)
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
                    if name == "$random" && self.cx.mode.lrm_sysio {
                        // 20.14.1 / Annex N.1: `$random(seed)` is `rtl_dist_uniform(seed, LONG_MIN, LONG_MAX)`
                        // on the 32-bit seed variable.
                        return self.dist_call(
                            *x,
                            DistKind::Uniform,
                            &[],
                            Some((i32::MIN, i32::MAX)),
                            ty,
                        );
                    }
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
            "$ferror" => {
                let (Some(fd), Some(dst)) = (args.first(), args.get(1)) else {
                    return self.poison(ty);
                };
                let Some((p, pty)) = self.place(*dst) else {
                    self.unsup(sp, "$ferror destination");
                    return self.poison(ty);
                };
                let fd = self.expr(*fd);
                let st = self.b.types().string();
                let msg = self.sys_emit(st, SysFn::FerrorMsg, vec![Arg::Val(fd)]);
                let msg = self.fit(msg, pty);
                self.b.write(p, msg, WriteKind::Blocking);
                self.sys_emit(ty, SysFn::Ferror, vec![Arg::Val(fd)])
            }
            "$shortrealtobits" | "$bitstoshortreal" if args.len() == 1 => {
                let v = self.expr(args[0]);
                self.set_loc(sp);
                if name == "$shortrealtobits" {
                    let u32t = self.b.types().bits(32, false, false);
                    let v = self.b.emit(u32t, Op::ShortToBits(v));
                    self.fit(v, ty)
                } else {
                    let u32t = self.b.types().bits(32, false, false);
                    let v = self.convert(v, u32t);
                    self.b.emit(ty, Op::BitsToShort(v))
                }
            }
            "$realtobits" | "$bitstoreal" if args.len() == 1 => {
                let v = self.expr(args[0]);
                self.set_loc(sp);
                if name == "$realtobits" {
                    let u64t = self.b.types().bits(64, false, false);
                    let v = self.b.emit(u64t, Op::RealToBits(v));
                    self.fit(v, ty)
                } else {
                    let u64t = self.b.types().bits(64, false, false);
                    let v = self.convert(v, u64t);
                    self.b.emit(ty, Op::BitsToReal(v))
                }
            }
            // The coverage-database routines (IEEE 1800-2023 20.14, 40.3): this simulator keeps no
            // toggle/statement/FSM/assertion coverage that they could query, so every query
            // reports `SV_COV_NOCOV` (0), a merge finds no database (`SV_COV_ERROR`, -1), and the
            // database-name tasks do nothing.
            "$coverage_control" | "$coverage_get_max" | "$coverage_get" | "$coverage_save" => {
                let z = self.b.sint(32, 0);
                self.fit(z, ty)
            }
            "$coverage_merge" => {
                let m = self.b.sint(32, -1);
                self.fit(m, ty)
            }
            "$get_coverage" => {
                let real = self.b.types().real();
                let r = self.cov_call_op(carcilator_rt::cov::op::OVERALL, "", &[], real);
                self.convert(r, ty)
            }
            "$set_coverage_db_name" | "$load_coverage_db" => self.b.uint(1, 0),
            "$monitoron" | "$monitoroff" => {
                let f = if name == "$monitoron" {
                    SysFn::MonitorOn
                } else {
                    SysFn::MonitorOff
                };
                self.sys_emit(void, f, Vec::new())
            }
            "$countbits" => {
                let mut set = 0u8;
                for c in args.iter().skip(1) {
                    match ctrl_bit(*c) {
                        Some(sv_lang::Bit::Zero) => set |= 1,
                        Some(sv_lang::Bit::One) => set |= 2,
                        Some(sv_lang::Bit::X) => set |= 4,
                        Some(sv_lang::Bit::Z) => set |= 8,
                        None => {
                            self.unsup(sp, "$countbits control bit that is not constant");
                            return self.poison(ty);
                        }
                    }
                }
                let Some(v) = args.first() else {
                    return self.poison(ty);
                };
                let v = self.expr(*v);
                self.sys_emit(ty, SysFn::CountBits { set }, vec![Arg::Val(v)])
            }
            "$dist_uniform" | "$dist_normal" | "$dist_exponential" | "$dist_poisson"
            | "$dist_chi_square" | "$dist_t" | "$dist_erlang" => {
                let kind = match name.as_str() {
                    "$dist_uniform" => DistKind::Uniform,
                    "$dist_normal" => DistKind::Normal,
                    "$dist_exponential" => DistKind::Exponential,
                    "$dist_poisson" => DistKind::Poisson,
                    "$dist_chi_square" => DistKind::ChiSquare,
                    "$dist_t" => DistKind::T,
                    _ => DistKind::Erlang,
                };
                let Some(seed) = args.first() else {
                    return self.poison(ty);
                };
                self.dist_call(*seed, kind, &args[1..], None, ty)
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
            "$fopen" | "$fclose" | "$fflush" | "$feof" | "$fgetc" | "$ungetc" | "$ftell"
            | "$fseek" | "$rewind" => {
                let f = match name.as_str() {
                    "$fopen" => SysFn::Fopen,
                    "$fclose" => SysFn::Fclose,
                    "$fflush" => SysFn::Fflush,
                    "$feof" => SysFn::Feof,
                    "$fgetc" => SysFn::Fgetc,
                    "$ungetc" => SysFn::Ungetc,
                    "$ftell" => SysFn::Ftell,
                    "$fseek" => SysFn::Fseek,
                    _ => SysFn::Rewind,
                };
                let a: Vec<Arg> = args.iter().map(|x| Arg::Val(self.expr(*x))).collect();
                self.set_loc(sp);
                self.sys_emit(
                    if f == SysFn::Fclose || f == SysFn::Fflush {
                        void
                    } else {
                        ty
                    },
                    f,
                    a,
                )
            }
            "$readmemh" | "$readmemb" | "$writememh" | "$writememb" => {
                if args.len() < 2 {
                    return self.poison(ty);
                }
                let hex = name.ends_with('h');
                let f = if name.starts_with("$readmem") {
                    SysFn::ReadMem {
                        hex,
                        lrm: self.cx.mode.lrm_sysio,
                    }
                } else {
                    SysFn::WriteMem { hex }
                };
                let file = self.expr(args[0]);
                let Some((mem, _)) = self.place(args[1]) else {
                    self.unsup(sp, &format!("{name} target"));
                    return self.poison(ty);
                };
                let mut a = vec![Arg::Val(file), Arg::Place(mem)];
                for x in &args[2..] {
                    a.push(Arg::Val(self.expr(*x)));
                }
                self.set_loc(sp);
                self.sys_emit(void, f, a)
            }
            "$value$plusargs" => {
                let (Some(fmt), Some(dst)) =
                    (args.first().and_then(|a| const_text(*a)), args.get(1))
                else {
                    self.unsup(sp, "$value$plusargs with a non-constant format");
                    return self.poison(ty);
                };
                let Some((p, _)) = self.place(*dst) else {
                    self.unsup(sp, "$value$plusargs destination");
                    return self.poison(ty);
                };
                self.set_loc(sp);
                // The runtime yields a 1-bit flag; the call's type is `int`.
                let flag = self.b.types().bits(1, false, false);
                let v = self.sys_emit(flag, SysFn::ValuePlusargs { fmt }, vec![Arg::Place(p)]);
                self.convert(v, ty)
            }
            "$fgets" => {
                let (Some(dst), Some(fd)) = (args.first(), args.get(1)) else {
                    return self.poison(ty);
                };
                let Some((p, _)) = self.place(*dst) else {
                    self.unsup(sp, "$fgets destination");
                    return self.poison(ty);
                };
                let fd = self.expr(*fd);
                self.set_loc(sp);
                self.sys_emit(ty, SysFn::Fgets, vec![Arg::Place(p), Arg::Val(fd)])
            }
            "$fread" => {
                let (Some(dst), true) = (args.first(), args.len() >= 2) else {
                    return self.poison(ty);
                };
                let Some((p, _)) = self.place(*dst) else {
                    self.unsup(sp, "$fread destination");
                    return self.poison(ty);
                };
                let mut ops = vec![Arg::Place(p)];
                for a in args.iter().skip(1).take(3) {
                    let v = self.expr(*a);
                    ops.push(Arg::Val(v));
                }
                self.set_loc(sp);
                self.sys_emit(ty, SysFn::Fread, ops)
            }
            "$fscanf" | "$sscanf" => {
                let (Some(src), Some(fmt)) =
                    (args.first(), args.get(1).and_then(|a| const_text(*a)))
                else {
                    self.unsup(sp, &format!("{name} with a non-constant format"));
                    return self.poison(ty);
                };
                let mut a = vec![Arg::Val(self.expr(*src))];
                for x in &args[2..] {
                    match self.place(*x) {
                        Some((p, _)) => a.push(Arg::Place(p)),
                        None => {
                            self.unsup(sp, &format!("{name} destination"));
                            return self.poison(ty);
                        }
                    }
                }
                self.set_loc(sp);
                let f = if name == "$fscanf" {
                    SysFn::Fscanf { fmt }
                } else {
                    SysFn::Sscanf { fmt }
                };
                self.sys_emit(ty, f, a)
            }
            "$assertcontrol"
            | "$asserton"
            | "$assertoff"
            | "$assertkill"
            | "$assertpasson"
            | "$assertpassoff"
            | "$assertfailon"
            | "$assertfailoff"
            | "$assertnonvacuouson"
            | "$assertvacuousoff" => self.assert_ctl(&name, sp, &args),
            "$system" => {
                let a: Vec<Arg> = args
                    .first()
                    .map(|x| {
                        let v = self.expr(*x);
                        Arg::Val(self.as_string_value(v))
                    })
                    .into_iter()
                    .collect();
                self.set_loc(sp);
                self.sys_emit(ty, SysFn::System, a)
            }
            "$test$plusargs" => {
                let a: Vec<Arg> = args.iter().map(|x| Arg::Val(self.expr(*x))).collect();
                let flag = self.b.types().bits(1, false, false);
                let v = self.sys_emit(flag, SysFn::TestPlusargs, a);
                self.convert(v, ty)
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
                    // truncation toward zero (LRM 20.5), not the rounding of a cast
                    let v = self.expr(*x);
                    self.real_trunc_to_int(v, ty)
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
            // `$printtimescale(hier_ref)` (20.4.2): the unit and precision of the named instance's
            // definition, printed at the call.
            "$printtimescale" if args.len() == 1 && self.cx.mode.lrm_sysio => {
                let sym = args[0]
                    .arbitrary_symbol()
                    .or_else(|| args[0].referenced_symbol());
                let ts = sym
                    .as_ref()
                    .and_then(|s| s.instance_definition())
                    .and_then(|d| d.definition_time_scale());
                match (sym, ts) {
                    (Some(s), Some(ts)) => {
                        let fmt = format!(
                            "Time scale of ({}) is {}{} / {}{}",
                            s.hierarchical_path(),
                            ts.base.magnitude,
                            ts.base.unit,
                            ts.precision.magnitude,
                            ts.precision.unit
                        );
                        self.sys_emit(
                            void,
                            SysFn::Display {
                                kind: DisplayKind::Display,
                                fmt,
                                fd: false,
                            },
                            vec![],
                        )
                    }
                    _ => {
                        self.unsup(sp, "$printtimescale of an instance without a timescale");
                        self.poison(ty)
                    }
                }
            }
            "$printtimescale" if args.is_empty() => {
                let paren = self.cx.mode.lrm_sysio;
                self.sys_emit(void, SysFn::PrintTimescale(paren), vec![])
            }
            // 21.7.3.1: `$dumpports(scope_list, filename)` writes the extended VCD of the ports of
            // the named instances (default: the instance of the call) to `filename`.
            "$dumpports" if self.cx.mode.dump_lrm => {
                self.set_loc(sp);
                let st = self.b.types().string();
                let mut targets = Vec::new();
                let mut file = None;
                for (i, a) in args.iter().enumerate() {
                    let sym = a.arbitrary_symbol().or_else(|| a.referenced_symbol());
                    match sym {
                        Some(s) if matches!(s.kind(), sv_lang_kinds::SymbolKind::Instance) => {
                            targets.push(s.hierarchical_path());
                        }
                        _ if i + 1 == args.len() && a.kind() != EK::EmptyArgument => {
                            file = Some(*a);
                        }
                        _ => {}
                    }
                }
                let here = self.sys_emit(st, SysFn::SFormatF { fmt: "%m".into() }, vec![]);
                let mut a = vec![Arg::Val(here)];
                if let Some(x) = file {
                    let v = self.expr(x);
                    a.push(Arg::Val(self.as_string_value(v)));
                }
                self.sys_emit(
                    void,
                    SysFn::DumpPorts {
                        targets,
                        file: file.is_some(),
                    },
                    a,
                )
            }
            // 21.7.3.2 to 21.7.3.5: `$dumpportsoff|on|all|flush[(file)]`, `$dumpportslimit(size[, file])`
            "$dumpportsoff" | "$dumpportson" | "$dumpportsall" | "$dumpportsflush"
            | "$dumpportslimit"
                if self.cx.mode.dump_lrm =>
            {
                self.set_loc(sp);
                let op = match name.as_str() {
                    "$dumpportsoff" => DumpOp::Off,
                    "$dumpportson" => DumpOp::On,
                    "$dumpportsall" => DumpOp::All,
                    "$dumpportslimit" => DumpOp::Limit,
                    _ => DumpOp::Flush,
                };
                let mut a: Vec<Arg> = Vec::new();
                let mut rest = args.iter();
                if op == DumpOp::Limit
                    && let Some(x) = rest.next()
                {
                    a.push(Arg::Val(self.expr(*x)));
                }
                let file = rest.next().filter(|x| x.kind() != EK::EmptyArgument);
                if let Some(x) = file {
                    let v = self.expr(*x);
                    a.push(Arg::Val(self.as_string_value(v)));
                }
                self.sys_emit(
                    void,
                    SysFn::DumpPortsCtl {
                        op,
                        file: file.is_some(),
                    },
                    a,
                )
            }
            // `$dumpfile(name)` and `$dumpports(scope, name)` name the dump file; `$dumpvars` and
            // `$dumpports` open the dumper. The level and scope arguments are ignored.
            "$dumpfile" | "$dumpvars" | "$dumpports" => {
                self.set_loc(sp);
                let file = (name != "$dumpvars")
                    .then(|| args.get(usize::from(name == "$dumpports")).copied())
                    .flatten();
                let named = file.map(|x| {
                    let v = self.expr(x);
                    let a = vec![Arg::Val(self.as_string_value(v))];
                    self.sys_emit(void, SysFn::DumpFile, a)
                });
                let lrm = self.cx.mode.dump_lrm && name != "$dumpports";
                match (name.as_str(), named) {
                    ("$dumpfile", Some(v)) => v,
                    // 21.7.1.1: the file name defaults to "dump.vcd" (the runtime's empty-argument
                    // `DumpFile`).
                    ("$dumpfile", None) if lrm => self.sys_emit(void, SysFn::DumpFile, vec![]),
                    ("$dumpfile", None) => {
                        self.sys_emit(void, SysFn::Ignored(name.clone()), vec![])
                    }
                    _ => {
                        let trace = self.cx.mode.trace;
                        let (mut a, mut targets) = (Vec::new(), Vec::new());
                        if lrm {
                            // `$dumpvars(levels, scope_or_var, ...)`: the targets are names, not
                            // values.
                            if let Some(l) = args.first() {
                                a.push(Arg::Val(self.expr(*l)));
                            }
                            for t in args.iter().skip(1) {
                                if let Some(sym) = t.referenced_symbol() {
                                    targets.push(sym.hierarchical_path());
                                }
                            }
                        }
                        self.sys_emit(
                            void,
                            SysFn::DumpVars {
                                trace,
                                lrm,
                                targets,
                            },
                            a,
                        )
                    }
                }
            }
            "$dumpoff" | "$dumpon" | "$dumpall" | "$dumplimit" | "$dumpflush"
                if self.cx.mode.dump_lrm =>
            {
                self.set_loc(sp);
                let op = match name.as_str() {
                    "$dumpoff" => DumpOp::Off,
                    "$dumpon" => DumpOp::On,
                    "$dumpall" => DumpOp::All,
                    "$dumplimit" => DumpOp::Limit,
                    _ => DumpOp::Flush,
                };
                let a: Vec<Arg> = args
                    .first()
                    .filter(|_| op == DumpOp::Limit)
                    .map(|x| Arg::Val(self.expr(*x)))
                    .into_iter()
                    .collect();
                self.sys_emit(void, SysFn::DumpCtl(op), a)
            }
            n if n.starts_with("$dump") || matches!(n, "$timeformat" | "$printtimescale") => {
                if n == "$timeformat" {
                    let a: Vec<Arg> = args.iter().map(|x| Arg::Val(self.expr(*x))).collect();
                    return self.sys_emit(void, SysFn::Timeformat, a);
                }
                self.sys_emit(void, SysFn::Ignored(name.clone()), vec![])
            }
            "$sampled" | "$past" | "$rose" | "$fell" | "$stable" | "$changed" | "$past_gclk"
            | "$rose_gclk" | "$fell_gclk" | "$stable_gclk" | "$changed_gclk" | "$future_gclk"
            | "$rising_gclk" | "$falling_gclk" | "$steady_gclk" | "$changing_gclk" => {
                self.sampled_call(&name, e, ty)
            }
            // `seq.triggered` (16.13.6): the hidden event of the sequence, which a process triggers at
            // every match, is triggered for the rest of the time step.
            "triggered"
                if args.first().is_some_and(|a| {
                    a.kind() == EK::AssertionInstance
                        || a.expr_type().is_some_and(|t| t.is_sequence_type())
                }) =>
            {
                match self.seq_event_var(args[0]) {
                    Some(v) => self.b.emit(ty, Op::Triggered(carc_ir::Place::Var(v))),
                    None => self.poison(ty),
                }
            }
            // `seq.matched` (16.13.6): set by the matching process of the sequence, kept until the
            // reading assertion's next tick.
            "matched"
                if args.first().is_some_and(|a| {
                    a.kind() == EK::AssertionInstance
                        || a.expr_type().is_some_and(|t| t.is_sequence_type())
                }) =>
            {
                let Some(ev) = self.seq_event_var(args[0]) else {
                    return self.poison(ty);
                };
                let bt = self.b.types().bits(1, false, false);
                let flag =
                    self.cx
                        .samp
                        .alloc(format!("__Vseqm{}", self.cx.seq_flags.len()), bt, None);
                self.cx.seq_flags.push((ev, flag));
                self.matched_reads.push((flag, self.clock.clone()));
                let v = self.b.read(carc_ir::Place::Var(flag), bt);
                self.fit(v, ty)
            }
            "triggered" => match args.first().and_then(|r| self.ev_object(*r)) {
                Some((p, _, _)) => self.b.emit(ty, Op::Triggered(p)),
                None => self.poison(ty),
            },
            n if n == "$c"
                || n == "$cpure"
                || n.strip_prefix("$c")
                    .is_some_and(|r| r.bytes().all(|b| b.is_ascii_digit())) =>
            {
                self.inline_c(sp, e, ty, n == "$cpure")
            }
            // `item.index` inside a `with` clause (7.12.1).
            "index" if self.with_index.is_some() => {
                let (l, t) = self.with_index.expect("checked");
                let v = self.b.read(carc_ir::Place::Local(l), t);
                self.fit(v, ty)
            }
            "$sdf_annotate" => crate::sdf::sdf_annotate(self, e, ty),
            _ => {
                if let Some(v) = self.array_query(&name, e, ty) {
                    return v;
                }
                if let Some(v) = self.container_method(&name, e, ty) {
                    return v;
                }
                if let Some(v) = self.string_method(&name, e, ty) {
                    return v;
                }
                if let Some(v) = self.enum_method(&name, e, ty) {
                    return v;
                }
                if self.cx.mode.vpi && name.starts_with('$') {
                    return self.user_systf(sp, &name, e, ty);
                }
                self.unsup(sp, &format!("system call {name}"));
                self.poison(ty)
            }
        }
    }
    /// `$dist_*(seed, a, b)` and `$random(seed)` (Annex N): `seed` is read, the packed
    /// `{new_seed, result}` of the pure operation is split, and the new seed is stored back.
    fn dist_call(
        &mut self,
        seed: Expression<'d>,
        kind: DistKind,
        params: &[Expression<'d>],
        konst: Option<(i32, i32)>,
        ty: TypeId,
    ) -> ValueId {
        let Some((place, pty)) = self.place(seed) else {
            return self.poison(ty);
        };
        let u = self.b.types().bits(32, false, false);
        let u64t = self.b.types().bits(64, false, false);
        let sv = self.b.read(place.clone(), pty);
        let mut a = vec![Arg::Val(self.convert(sv, u))];
        if let Some((lo, hi)) = konst {
            a.push(Arg::Val(self.b.uint(32, u64::from(lo as u32))));
            a.push(Arg::Val(self.b.uint(32, u64::from(hi as u32))));
        }
        for x in params.iter().take(2) {
            let v = self.expr(*x);
            a.push(Arg::Val(self.convert(v, u)));
        }
        while a.len() < 3 {
            let z = self.b.uint(32, 0);
            a.push(Arg::Val(z));
        }
        let packed = self.sys_emit(u64t, SysFn::Dist(kind), a);
        let res = self.b.trunc(packed, 32);
        let c32 = self.b.uint(32, 32);
        let hi = self.b.bin(BinOp::Shr, packed, c32);
        let new_seed = self.b.trunc(hi, 32);
        let new_seed = self.fit(new_seed, pty);
        self.b.write(place, new_seed, WriteKind::Blocking);
        self.fit(res, ty)
    }
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// Verilator's inline C (`$c("...")`, `$cN("...")`; `verilog.y` `yD_C`, `V3Width.cpp` visit
    /// `AstCExpr`). The C++ text cannot run here, but the common test idiom of an
    /// optimisation barrier is a bare integer literal (`$c32("1")`, `$c(1)`): that is the
    /// value, truncated or zero-extended to the call's width. An empty string is a no-op.
    /// Anything else is reported as unsupported.
    fn inline_c(&mut self, sp: SourceSpan, e: Expression<'d>, ty: TypeId, pure: bool) -> ValueId {
        let args = c_operands(e);
        let text = match args.as_slice() {
            [] => Some(String::new()),
            [a] => literal_text(*a).or_else(|| {
                let mut a = *a;
                while a.kind() == EK::Conversion {
                    a = a.conversion_operand()?;
                }
                a.constant_value()?.as_i64().map(|v| v.to_string())
            }),
            _ => None,
        };
        let t = text.as_deref().map(str::trim).unwrap_or("");
        if t.is_empty() && text.is_some() {
            return self.poison(ty);
        }
        match t.parse::<u64>() {
            Ok(v) if text.is_some() => {
                let c = self.b.uint(64, v);
                self.fit(c, ty)
            }
            _ => self.inline_c_call(sp, e, ty, pure),
        }
    }

    /// The general `$c`: the C++ text is compiled by the host as a function `carc_cpp_<n>` of the
    /// operand values, and the call is a DPI call ([`resolve_inline_c`] turns this placeholder
    /// into the import). Only the host's C++ compile can reject the text.
    fn inline_c_call(
        &mut self,
        sp: SourceSpan,
        e: Expression<'d>,
        ty: TypeId,
        pure: bool,
    ) -> ValueId {
        let mut enc = String::new();
        let mut args = Vec::new();
        for op in c_operands(e) {
            if !enc.is_empty() {
                enc.push('\u{2}');
            }
            if let Some(t) = literal_text(op) {
                enc.push('T');
                enc.push_str(&t);
            } else {
                enc.push('A');
                enc.push_str(&args.len().to_string());
                let v = self.expr(op);
                args.push(Arg::Val(v));
            }
        }
        let ret_bits = match self.b.types().get(ty) {
            carc_ir::Type::Void => 0,
            _ => self.b.types().bits_info(ty).map_or(32, |i| i.width),
        };
        // `V3Width.cpp:2186`: the result of `$c` is at most 64 bits wide.
        if self.cx.mode.inline_rust && ret_bits > 64 {
            self.unsup(sp, "$c can't generate wider than 64 bits");
            return self.poison(ty);
        }
        self.sys_emit(
            ty,
            SysFn::Ignored(format!(
                "{INLINE_C}\u{1}{ret_bits}\u{1}{}\u{1}{enc}",
                u8::from(pure)
            )),
            args,
        )
    }
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// A call of a user system task or function (`--vpi`; the front end registered the name with
    /// its call-site argument count). The operands are read without slang's conversion to the
    /// signature type, so the host sees their own width and four-state values.
    fn user_systf(&mut self, sp: SourceSpan, name: &str, e: Expression<'d>, ty: TypeId) -> ValueId {
        let mut args = Vec::new();
        let mut desc = Vec::new();
        for op in e.operands() {
            let mut o = op;
            while o.kind() == EK::Conversion {
                match o.conversion_operand() {
                    Some(x) => o = x,
                    None => break,
                }
            }
            let var = (o.kind() == EK::NamedValue)
                .then(|| {
                    let sym = o.referenced_symbol()?;
                    self.cx
                        .info()
                        .var_of
                        .contains_key(&sym.id())
                        .then(|| sym.name().to_string())
                })
                .flatten();
            let konst = o.constant_value().is_some();
            let v = self.expr(o);
            let vt = self.b.ty(v);
            let real = matches!(self.b.types().get(vt), carc_ir::Type::Real(_));
            let (v, w) = if real {
                let u64t = self.b.types().bits(64, false, false);
                (self.b.emit(u64t, Op::RealToBits(v)), 64)
            } else if let Some(w) = self.b.types().bits_info(vt).map(|i| i.width) {
                (v, w)
            } else {
                self.unsup(
                    sp,
                    &format!("an argument of {name} that is neither a bit vector nor real"),
                );
                return self.poison(ty);
            };
            desc.push(format!(
                "{w},{},{},{}",
                u8::from(konst),
                u8::from(real),
                var.unwrap_or_default()
            ));
            args.push(Arg::Val(v));
        }
        self.sys_emit(
            ty,
            SysFn::Ignored(format!("{SYSTF}\u{1}{name}\u{1}{}", desc.join("\u{2}"))),
            args,
        )
    }
}

/// Prefix of the `SysFn::Ignored` placeholder of a user system task or function call
/// ([`resolve_systf`]).
pub const SYSTF: &str = "systf";

/// Give every user system task/function call a site in `d.systf` and rewrite its placeholder to
/// `systf\u{1}<name>\u{1}<site>`.
pub(crate) fn resolve_systf(d: &mut carc_ir::Design) {
    let carc_ir::Design {
        defs,
        packages,
        classes,
        systf,
        files,
        ..
    } = d;
    let mut fix = |bodies: &mut [carc_ir::Body]| {
        for b in bodies.iter_mut() {
            for vi in 0..b.values.len() {
                let vid = ValueId::new(vi);
                let Op::SysCall(SysFn::Ignored(text), _) = &b.values[vid].op else {
                    continue;
                };
                let Some(rest) = text
                    .strip_prefix(SYSTF)
                    .and_then(|r| r.strip_prefix('\u{1}'))
                else {
                    continue;
                };
                let mut it = rest.splitn(2, '\u{1}');
                let (Some(name), Some(desc)) = (it.next(), it.next()) else {
                    continue;
                };
                if desc.starts_with(|c: char| c.is_ascii_digit()) && !desc.contains(',') {
                    continue;
                }
                let args = desc
                    .split('\u{2}')
                    .filter(|a| !a.is_empty())
                    .map(|a| {
                        let mut f = a.splitn(4, ',');
                        let width = f.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                        let konst = f.next() == Some("1");
                        let real = f.next() == Some("1");
                        let var = f.next().filter(|s| !s.is_empty()).map(str::to_string);
                        carc_ir::SystfArg {
                            width,
                            konst,
                            real,
                            var,
                        }
                    })
                    .collect();
                let idx = systf.len();
                systf.push(carc_ir::SystfSite {
                    name: name.to_string(),
                    at: (
                        files.file_name(b.values[vid].loc).to_string(),
                        b.values[vid].loc.line,
                    ),
                    args,
                });
                let new = format!("{SYSTF}\u{1}{name}\u{1}{idx}");
                if let Op::SysCall(SysFn::Ignored(t), _) = &mut b.values[vid].op {
                    *t = new;
                }
            }
        }
    };
    for def in defs.iter_mut() {
        fix(def.bodies.as_mut_slice());
    }
    for pkg in packages.iter_mut() {
        fix(pkg.bodies.as_mut_slice());
    }
    for c in classes.iter_mut() {
        fix(c.bodies.as_mut_slice());
    }
}

/// Prefix of the `SysFn::Ignored` placeholder for a general `$c` ([`resolve_inline_c`]).
const INLINE_C: &str = "inline_c";

/// Replace every general-`$c` placeholder in `d` by a call of a DPI import `carc_cpp_<n>` and
/// record its text in `d.inline_c` (one function per distinct text and result width).
pub(crate) fn resolve_inline_c(d: &mut carc_ir::Design, rust: bool) {
    use carc_ir::{ArgDir, DpiC, DpiImport, InlineC, InlinePart, Symbol, Type};
    let mut seen: HashMap<String, carc_ir::ImportId> = HashMap::new();
    let carc_ir::Design {
        types,
        defs,
        packages,
        classes,
        imports,
        inline_c,
        files,
        ..
    } = d;
    let mut fix = |bodies: &mut [carc_ir::Body]| {
        for b in bodies.iter_mut() {
            let nvals = b.values.len();
            for vi in 0..nvals {
                let vid = ValueId::new(vi);
                let Op::SysCall(SysFn::Ignored(name), _) = &b.values[vid].op else {
                    continue;
                };
                let Some(rest) = name
                    .strip_prefix(INLINE_C)
                    .and_then(|r| r.strip_prefix('\u{1}'))
                else {
                    continue;
                };
                let mut it = rest.splitn(3, '\u{1}');
                let (Some(bits), Some(pure), Some(enc)) = (it.next(), it.next(), it.next()) else {
                    continue;
                };
                let ret_bits: u32 = bits.parse().unwrap_or(0);
                let pure = pure == "1";
                let key = rest.to_string();
                let prefix = if rust { "carc_inline_" } else { "carc_cpp_" };
                let Op::SysCall(_, args) = b.values[vid].op.clone() else {
                    continue;
                };
                let arg_tys: Vec<TypeId> = args
                    .iter()
                    .map(|a| match a {
                        Arg::Val(v) => b.values[*v].ty,
                        Arg::Place(_) => b.values[vid].ty,
                    })
                    .collect();
                let import = *seen.entry(key).or_insert_with(|| {
                    let n = inline_c.len();
                    let sym = Symbol::new(&format!("{prefix}{n}"));
                    let parts: Vec<InlinePart> = enc
                        .split('\u{2}')
                        .filter_map(|p| match p.split_at_checked(1)? {
                            ("T", t) => Some(InlinePart::Text(t.to_string())),
                            ("A", i) => Some(InlinePart::Arg(i.parse().unwrap_or(0))),
                            _ => None,
                        })
                        .collect();
                    inline_c.push(InlineC {
                        name: sym.clone(),
                        parts,
                        nargs: args.len(),
                        ret_bits,
                        rust,
                        pure_fn: pure,
                        at: (
                            files.file_name(b.values[vid].loc).to_string(),
                            b.values[vid].loc.line,
                        ),
                    });
                    let cty = |t: TypeId| -> DpiC {
                        let w = types.bits_info(t).map_or(32, |i| i.width);
                        let signed = types.bits_info(t).is_some_and(|i| i.signed);
                        DpiC::Int {
                            bits: if w <= 32 { 32 } else { 64 },
                            unsigned: !signed,
                        }
                    };
                    let ret_ty = b.values[vid].ty;
                    let mut imp = DpiImport::new(sym, arg_tys.clone(), ret_ty);
                    imp.dirs = vec![ArgDir::Input; arg_tys.len()];
                    if rust {
                        // Typed operands (docs/rust-api.md): the DPI marshalling maps them to
                        // `u8..u64`/`i8..i64`, `&BitVec`, `f64` or `&str`.
                        imp.inline_rust = true;
                        imp.pure_fn = pure;
                        imp.arg_c = arg_tys
                            .iter()
                            .map(|t| match types.get(*t) {
                                Type::Real(_) => DpiC::Real,
                                Type::String => DpiC::Str,
                                _ => match types.bits_info(*t) {
                                    Some(i) if i.width <= 64 && !i.four_state => DpiC::Int {
                                        bits: match i.width {
                                            0..=8 => 8,
                                            9..=16 => 16,
                                            17..=32 => 32,
                                            _ => 64,
                                        },
                                        unsigned: !i.signed,
                                    },
                                    _ => DpiC::Other,
                                },
                            })
                            .collect();
                        imp.ret_c = if matches!(types.get(ret_ty), Type::Void) {
                            DpiC::Void
                        } else {
                            DpiC::Int {
                                bits: if ret_bits <= 32 { 32 } else { 64 },
                                unsigned: true,
                            }
                        };
                    } else {
                        // Operands are `long long` parameters of the host function (`inline_c_glue`).
                        imp.arg_c = arg_tys
                            .iter()
                            .map(|t| match cty(*t) {
                                DpiC::Int { unsigned, .. } => DpiC::Int { bits: 64, unsigned },
                                c => c,
                            })
                            .collect();
                        imp.ret_c = if matches!(types.get(ret_ty), Type::Void) {
                            DpiC::Void
                        } else {
                            cty(ret_ty)
                        };
                    }
                    imports.push(imp)
                });
                b.values[vid].op = Op::DpiCall { import, args };
            }
        }
    };
    for def in defs.iter_mut() {
        fix(def.bodies.as_mut_slice());
    }
    for pkg in packages.iter_mut() {
        fix(pkg.bodies.as_mut_slice());
    }
    for c in classes.iter_mut() {
        fix(c.bodies.as_mut_slice());
    }
}

/// `fmt` with every `%m` followed by `.B.C` for the enclosing named blocks `path` (the runtime
/// expands `%m` to the instance path only), or replaced by `base` and `path` when the scope has
/// no instance (`%` in `base` doubled).
fn with_block_path(fmt: &str, base: Option<&str>, path: &[String]) -> String {
    let suffix: String = path.iter().map(|n| format!(".{n}")).collect();
    let mut out = String::with_capacity(fmt.len() + suffix.len());
    let mut it = fmt.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('m') => {
                match base {
                    Some(b) => out.push_str(&b.replace('%', "%%")),
                    None => out.push_str("%m"),
                }
                out.push_str(&suffix);
            }
            Some(n) => {
                out.push('%');
                out.push(n);
            }
            None => out.push('%'),
        }
    }
    out
}

/// True when `fmt` holds a `%l` / `%L` conversion (not `%%l`).
fn has_lib_spec(fmt: &str) -> bool {
    expand_lib(fmt, "") != fmt
}

/// `fmt` with each `%l` / `%L` conversion (flags and width kept out) replaced by `lib`.
fn expand_lib(fmt: &str, lib: &str) -> String {
    let mut out = String::with_capacity(fmt.len());
    let mut it = fmt.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut spec = String::from("%");
        while let Some(&n) = it.peek() {
            if n.is_ascii_digit() || n == '-' || n == '0' || n == '.' {
                spec.push(n);
                it.next();
            } else {
                break;
            }
        }
        match it.next() {
            Some('l' | 'L') => out.push_str(lib),
            Some(n) => {
                out.push_str(&spec);
                out.push(n);
            }
            None => out.push_str(&spec),
        }
    }
    out
}
