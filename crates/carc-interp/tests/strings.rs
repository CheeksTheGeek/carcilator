// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! String methods of LRM 6.16. The expected text is Verilator 5.053's output for the equivalent
//! SystemVerilog (except `compare`, which returns the sign: Verilator leaks libstdc++'s raw difference, 32) (`s.putc`, `s.itoa`, ... are modelled as value-returning `StrOp`s that
//! elaboration assigns back to the string).
mod common;
use carc_interp::{ExitStatus, RtOptions};
use carc_ir::*;
use common::*;

#[test]
fn string_methods() {
    let d = one_initial(&[], |b, _, _| {
        let st = b.types().string();
        let int = b.types().bits(32, true, false);
        let byte = b.types().bits(8, true, false);
        let real = b.types().real();
        let s = Place::Local(b.local("s", st));
        let lit = |b: &mut BodyBuilder, t: &str| b.konst(st, Const::Str(t.into()));
        let cur = |b: &mut BodyBuilder| b.read(s.clone(), st);
        let show = |b: &mut BodyBuilder| {
            let v = cur(b);
            b.display(DisplayKind::Display, "%s", &[v]);
        };
        let init = lit(b, "hello");
        b.assign(s.clone(), init);
        // putc: in range, out of range, and a NUL character
        for (i, c) in [(1, b'A'), (9, b'Z'), (0, 0)] {
            let (cs, i, c) = (cur(b), b.sint(32, i), b.sint(8, i64::from(c)));
            let n = b.emit(st, Op::Str(StrOp::Putc, vec![cs, i, c]));
            b.assign(s.clone(), n);
            show(b);
        }
        let ints = [
            (StrOp::Itoa, -42i64),
            (StrOp::Hextoa, 255),
            (StrOp::Hextoa, 0),
            (StrOp::Octtoa, 64),
            (StrOp::Bintoa, 10),
        ];
        for (op, v) in ints {
            let a = b.sint(32, v);
            let n = b.emit(st, Op::Str(op, vec![a]));
            b.assign(s.clone(), n);
            show(b);
        }
        for r in [3.5, 1e10] {
            let a = b.konst(real, Const::Real(r));
            let n = b.emit(st, Op::Str(StrOp::Realtoa, vec![a]));
            b.assign(s.clone(), n);
            show(b);
        }
        let hw = lit(b, "Hello World");
        b.assign(s.clone(), hw);
        let (c0, c1, c2, c3) = (cur(b), cur(b), cur(b), cur(b));
        let up = b.emit(st, Op::Str(StrOp::ToUpper, vec![c0]));
        let lo = b.emit(st, Op::Str(StrOp::ToLower, vec![c1]));
        let len = b.emit(int, Op::Str(StrOp::Len, vec![c2]));
        let one = b.sint(32, 1);
        let gc = b.emit(byte, Op::Str(StrOp::Getc, vec![c3, one]));
        b.display(DisplayKind::Display, "%s %s %0d %0d", &[up, lo, len, gc]);
        let (c0, c1) = (cur(b), cur(b));
        let (h, hw2) = (lit(b, "Hello"), lit(b, "hello world"));
        let cmp = b.emit(int, Op::Str(StrOp::Compare, vec![c0, h]));
        let icmp = b.emit(int, Op::Str(StrOp::ICompare, vec![c1, hw2]));
        b.display(DisplayKind::Display, "%0d %0d", &[cmp, icmp]);
        let (c0, lo, hi) = (cur(b), b.sint(32, 2), b.sint(32, 4));
        let sub = b.emit(st, Op::Str(StrOp::Substr, vec![c0, lo, hi]));
        b.display(DisplayKind::Display, "[%s]", &[sub]);
        for (op, text) in [
            (StrOp::Atoi, "12_3x"),
            (StrOp::Atohex, "ff"),
            (StrOp::Atooct, "17"),
            (StrOp::Atobin, "101"),
        ] {
            let t = lit(b, text);
            let v = b.emit(int, Op::Str(op, vec![t]));
            b.display(DisplayKind::Display, "%0d", &[v]);
        }
        let t = lit(b, "2.5e1");
        let r = b.emit(real, Op::Str(StrOp::Atoreal, vec![t]));
        b.display(DisplayKind::Display, "%g", &[r]);
        b.ret(None);
    });
    let (st, out) = run(&d, RtOptions::default());
    assert_eq!(st, ExitStatus::Quiescent);
    assert_eq!(
        out,
        "hAllo\nhAllo\nhAllo\n-42\nff\n0\n100\n1010\n3.5\n1e+10\n\
         HELLO WORLD hello world 11 101\n1 0\n[llo]\n123\n255\n15\n5\n25\n"
    );
}
