// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Builder-constructed CIR designs: generated Rust must print exactly what `carc-interp` prints.
//!
//! The arithmetic matrix runs every unary/binary/width operator over widths 1..=128, signed and
//! unsigned, two- and four-state operands (four-state ones with X and Z bits). Two-state
//! operands up to 64 bits exercise the native `u64` code; all others the interpreter delegate.
mod common;
use carc_ir::*;
use common::*;

/// A deterministic `w`-bit pattern string (MSB first). `kind` picks the shape.
fn pattern(w: u32, kind: u32, four: bool) -> String {
    let mut s = String::new();
    let mut x = 0x9E37_79B9u64.wrapping_mul(u64::from(w) + 1) ^ (u64::from(kind) * 0x85EB_CA6B);
    for i in 0..w {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let c = match kind {
            0 => '0',
            1 => '1',
            2 => {
                if i + 1 == w {
                    '1'
                } else {
                    '0'
                }
            }
            3 => {
                if i + 1 == w {
                    '0'
                } else if i == 0 {
                    '1'
                } else {
                    '0'
                }
            }
            4 if four && x.is_multiple_of(7) => 'x',
            4 if four && x.is_multiple_of(11) => 'z',
            _ => {
                if x & 1 == 1 {
                    '1'
                } else {
                    '0'
                }
            }
        };
        s.push(c);
    }
    s
}

fn vk(b: &mut BodyBuilder, w: u32, signed: bool, four: bool, kind: u32) -> ValueId {
    let ty = b.types().bits(w, signed, four);
    let lit = format!(
        "{w}'{}b{}",
        if signed { "s" } else { "" },
        pattern(w, kind, four)
    );
    b.konst(ty, Const::Bits(ConstBits::parse(&lit).expect("literal")))
}

const BINOPS: &[BinOp] = &[
    BinOp::Add,
    BinOp::Sub,
    BinOp::Mul,
    BinOp::Div,
    BinOp::Mod,
    BinOp::Pow,
    BinOp::And,
    BinOp::Or,
    BinOp::Xor,
    BinOp::Xnor,
    BinOp::Shl,
    BinOp::Shr,
    BinOp::AShr,
    BinOp::Eq,
    BinOp::Ne,
    BinOp::CaseEq,
    BinOp::CaseNe,
    BinOp::WildEq,
    BinOp::WildNe,
    BinOp::Lt,
    BinOp::Le,
    BinOp::Gt,
    BinOp::Ge,
    BinOp::LogAnd,
    BinOp::LogOr,
    BinOp::LogImpl,
    BinOp::LogEquiv,
];

const UNOPS: &[UnOp] = &[
    UnOp::Neg,
    UnOp::Not,
    UnOp::RedAnd,
    UnOp::RedOr,
    UnOp::RedXor,
    UnOp::RedNand,
    UnOp::RedNor,
    UnOp::RedXnor,
    UnOp::LogNot,
];

fn matrix(w: u32) -> Design {
    one_initial(&[], |b, _, _| {
        for signed in [false, true] {
            for four in [false, true] {
                let vals: Vec<ValueId> = (0..5).map(|k| vk(b, w, signed, four, k)).collect();
                // Pairs: (neg-looking, noise), (noise, zero), (ones, ones), (noise4, min), (min, ones)
                let pairs = [(0, 4), (4, 0), (1, 1), (3, 2), (2, 1)];
                for (i, j) in pairs {
                    let (x, y) = (vals[i], vals[j]);
                    for op in BINOPS {
                        let r = b.bin(*op, x, y);
                        show(b, r);
                    }
                    let c = b.concat(&[x, y]);
                    show(b, c);
                    let m = b.un(UnOp::RedOr, x);
                    let r = b.mux(m, x, y);
                    show(b, r);
                }
                for &x in &vals {
                    for op in UNOPS {
                        let r = b.un(*op, x);
                        show(b, r);
                    }
                    let z = b.zext(x, w + 5);
                    show(b, z);
                    let s = b.sext(x, w + 5);
                    show(b, s);
                    let t = b.trunc(x, (w / 2).max(1));
                    show(b, t);
                    if w * 2 <= 256 {
                        let r = b.replicate(x, 2);
                        show(b, r);
                    }
                    for lsb in [0i64, i64::from(w) / 2, i64::from(w) - 1, -2] {
                        let l = b.sint(32, lsb);
                        let e = b.extract(x, l, 4);
                        show(b, e);
                    }
                    // Dynamic offset taken from the value itself (can be X or huge).
                    let e = b.extract(x, x, 3);
                    show(b, e);
                }
            }
        }
        fin(b);
    })
}

macro_rules! matrix_tests {
    ($($name:ident: $w:expr,)*) => {$(
        #[test]
        fn $name() {
            rust_equals_interp(&matrix($w), stringify!($name));
        }
    )*};
}

matrix_tests! {
    matrix_w1: 1,
    matrix_w7: 7,
    matrix_w32: 32,
    matrix_w33: 33,
    matrix_w63: 63,
    matrix_w64: 64,
    matrix_w65: 65,
    matrix_w100: 100,
    matrix_w128: 128,
}

#[test]
fn nba_versus_blocking() {
    let d = one_initial(&[("a", 8), ("b", 8)], |b, v, t| {
        let one = b.uint(8, 1);
        b.assign(Place::Var(v[0]), one);
        let two = b.uint(8, 2);
        b.nba(Place::Var(v[0]), two);
        let a = b.read(Place::Var(v[0]), t[0]);
        b.display(
            DisplayKind::Display,
            "blocking then nba, same step: %0d",
            &[a],
        );
        let three = b.uint(8, 3);
        b.assign(Place::Var(v[1]), three);
        let nxt = b.new_block();
        let d1 = b.uint(32, 1);
        b.delay(d1, nxt);
        b.switch_to(nxt);
        let a = b.read(Place::Var(v[0]), t[0]);
        let bb = b.read(Place::Var(v[1]), t[1]);
        b.display(DisplayKind::Display, "after step: a=%0d b=%0d", &[a, bb]);
        fin(b);
    });
    rust_equals_interp(&d, "nba_versus_blocking");
}

#[test]
fn display_formats() {
    let d = one_initial(&[], |b, _, _| {
        let s8 = b.types().bits(8, true, true);
        let neg = b.konst(s8, Const::Bits(ConstBits::parse("8'sb11110110").unwrap()));
        let u8t = b.types().bits(8, false, true);
        let xv = b.konst(u8t, Const::Bits(ConstBits::parse("8'b10xz01xz").unwrap()));
        let ch = b.uint(8, 65);
        let big = b.lit("100'hdeadbeefcafef00dfeedface5");
        for f in [
            "%d|%0d|%5d|%-5d|%b|%o|%h|%x",
            "%c|%s|%0h|%10b",
            "%d %h %b %o",
        ] {
            b.display(
                DisplayKind::Display,
                f,
                &[neg, neg, neg, neg, neg, neg, neg, neg][..f.matches('%').count().min(8)],
            );
        }
        b.display(DisplayKind::Display, "%d %h %b %o", &[xv, xv, xv, xv]);
        b.display(DisplayKind::Display, "%c%c|%s", &[ch, ch, ch]);
        b.display(DisplayKind::Display, "%d %h %0d", &[big, big, big]);
        b.display(DisplayKind::Write, "w:%0d ", &[neg]);
        b.display(DisplayKind::Display, "", &[]);
        fin(b);
    });
    rust_equals_interp(&d, "display_formats");
}

#[test]
fn finish_and_stop_exit_codes() {
    let fin_d = one_initial(&[], |b, _, _| {
        let x = b.uint(8, 9);
        show(b, x);
        fin(b);
    });
    let stop_d = one_initial(&[], |b, _, _| {
        let x = b.uint(8, 9);
        show(b, x);
        stop(b);
    });
    let (c1, _) = interp(&fin_d);
    let (c2, _) = interp(&stop_d);
    assert_eq!((c1, c2), (0, 1), "interpreter exit codes");
    rust_equals_interp(&fin_d, "exit_finish");
    rust_equals_interp(&stop_d, "exit_stop");
}

#[test]
fn fork_join_and_delays() {
    let d = one_initial(&[], |b, _, _| {
        let (c1, c1b, c2, join) = (b.new_block(), b.new_block(), b.new_block(), b.new_block());
        b.terminate(Terminator::Fork {
            branches: vec![c1, c2],
            join: JoinKind::Join,
            resume: join,
        });
        b.switch_to(c1);
        let two = b.uint(32, 2);
        b.delay(two, c1b);
        b.switch_to(c1b);
        b.display(DisplayKind::Display, "A at %0d", &[two]);
        b.jump(join);
        b.switch_to(c2);
        b.display(DisplayKind::Display, "B", &[]);
        b.jump(join);
        b.switch_to(join);
        b.display(DisplayKind::Display, "joined", &[]);
        fin(b);
    });
    rust_equals_interp(&d, "fork_join");
}

#[test]
fn clocked_counter_with_events() {
    let d = module(|d, def| {
        let t1 = d.types.bits(1, false, true);
        let t8 = d.types.bits(8, false, true);
        let clk = def.vars.push(var("clk", t1));
        let cnt = def.vars.push(var("cnt", t8));
        let mut b = BodyBuilder::new(&mut d.types);
        let z = b.uint(1, 0);
        b.assign(Place::Var(clk), z);
        let z8 = b.uint(8, 0);
        b.assign(Place::Var(cnt), z8);
        for k in 0..6 {
            let one = b.uint(32, 1);
            let next = b.new_block();
            b.delay(one, next);
            b.switch_to(next);
            let v = b.uint(1, u64::from(k % 2 == 0));
            b.assign(Place::Var(clk), v);
        }
        let one = b.uint(32, 1);
        let last = b.new_block();
        b.delay(one, last);
        b.switch_to(last);
        let c = b.read(Place::Var(cnt), t8);
        b.display(DisplayKind::Display, "cnt=%0d", &[c]);
        fin(&mut b);
        let init = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::Initial,
            sens: Sensitivity::None,
            body: init,
            loc: SrcLoc::NONE,
        });
        let mut b = BodyBuilder::new(&mut d.types);
        let c = b.read(Place::Var(cnt), t8);
        let one = b.uint(8, 1);
        let s = b.bin(BinOp::Add, c, one);
        b.nba(Place::Var(cnt), s);
        b.ret(None);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::Always,
            sens: Sensitivity::Explicit(EventExpr {
                terms: vec![EventTerm {
                    edge: Edge::Pos,
                    place: Place::Var(clk),
                    iff: None,
                }],
            }),
            body,
            loc: SrcLoc::NONE,
        });
    });
    rust_equals_interp(&d, "clocked_counter");
}

fn func_design(lifetime: Lifetime) -> Design {
    module(|d, def| {
        let t8 = d.types.bits(8, false, false);
        let mut f = BodyBuilder::new(&mut d.types);
        let cnt = f.local("cnt", t8);
        let cur = f.read(Place::Local(cnt), t8);
        let one = f.uint(8, 1);
        let nx = f.bin(BinOp::Add, cur, one);
        f.assign(Place::Local(cnt), nx);
        f.ret(Some(nx));
        let fb = def.bodies.push(f.finish());
        let fid = def.funcs.push(Func {
            name: Symbol::new("f"),
            kind: FuncKind::Function,
            ret: t8,
            lifetime,
            body: fb,
            loc: SrcLoc::NONE,
        });
        let mut b = BodyBuilder::new(&mut d.types);
        for _ in 0..3 {
            let r = b.emit(
                t8,
                Op::Call {
                    callee: Callee::Func(fid),
                    args: vec![],
                },
            );
            show(&mut b, r);
        }
        fin(&mut b);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::Initial,
            sens: Sensitivity::None,
            body,
            loc: SrcLoc::NONE,
        });
    })
}

#[test]
fn functions_static_and_automatic() {
    rust_equals_interp(&func_design(Lifetime::Static), "func_static");
    rust_equals_interp(&func_design(Lifetime::Automatic), "func_automatic");
}

#[test]
fn memory_read_write_loop() {
    let d = one_initial(&[], |b, _, _| {
        let w8 = b.types().bits(8, false, false);
        let i32t = b.types().bits(32, true, false);
        let mem_ty = b.types().intern(Type::Unpacked {
            elem: w8,
            range: Range { left: 0, right: 7 },
        });
        let mem = Place::Local(b.local("m", mem_ty));
        let k = b.local("k", i32t);
        let zero = b.sint(32, 0);
        b.assign(Place::Local(k), zero);
        let (head, body, exit) = (b.new_block(), b.new_block(), b.new_block());
        b.jump(head);
        b.switch_to(head);
        let kv = b.read(Place::Local(k), i32t);
        let eight = b.sint(32, 8);
        let lt = b.bin(BinOp::Lt, kv, eight);
        b.branch(lt, body, exit);
        b.switch_to(body);
        let kv = b.read(Place::Local(k), i32t);
        let v = b.trunc(kv, 8);
        let three = b.uint(8, 3);
        let v = b.bin(BinOp::Mul, v, three);
        b.assign(Place::Index(Box::new(mem.clone()), kv), v);
        let one = b.sint(32, 1);
        let nk = b.bin(BinOp::Add, kv, one);
        b.assign(Place::Local(k), nk);
        b.jump(head);
        b.switch_to(exit);
        for i in [0i64, 3, 7, 9, -1] {
            let ix = b.sint(32, i);
            let r = b.read(Place::Index(Box::new(mem.clone()), ix), w8);
            show(b, r);
        }
        fin(b);
    });
    rust_equals_interp(&d, "memory_loop");
}

#[test]
fn bounded_loop_with_branches() {
    let d = one_initial(&[], |b, _, _| {
        let i32t = b.types().bits(32, false, false);
        let acc = b.local("acc", i32t);
        let k = b.local("k", i32t);
        let z = b.uint(32, 0);
        b.assign(Place::Local(acc), z);
        b.assign(Place::Local(k), z);
        let (head, body, odd, even, join, exit) = (
            b.new_block(),
            b.new_block(),
            b.new_block(),
            b.new_block(),
            b.new_block(),
            b.new_block(),
        );
        b.jump(head);
        b.switch_to(head);
        let kv = b.read(Place::Local(k), i32t);
        let lim = b.uint(32, 1000);
        let lt = b.bin(BinOp::Lt, kv, lim);
        b.branch(lt, body, exit);
        b.switch_to(body);
        let kv = b.read(Place::Local(k), i32t);
        let one = b.uint(32, 1);
        let bit = b.bin(BinOp::And, kv, one);
        b.branch(bit, odd, even);
        b.switch_to(odd);
        let kv = b.read(Place::Local(k), i32t);
        let a = b.read(Place::Local(acc), i32t);
        let s = b.bin(BinOp::Add, a, kv);
        b.assign(Place::Local(acc), s);
        b.jump(join);
        b.switch_to(even);
        let a = b.read(Place::Local(acc), i32t);
        let seven = b.uint(32, 7);
        let s = b.bin(BinOp::Xor, a, seven);
        b.assign(Place::Local(acc), s);
        b.jump(join);
        b.switch_to(join);
        let kv = b.read(Place::Local(k), i32t);
        let one = b.uint(32, 1);
        let nk = b.bin(BinOp::Add, kv, one);
        b.assign(Place::Local(k), nk);
        b.jump(head);
        b.switch_to(exit);
        let a = b.read(Place::Local(acc), i32t);
        b.display(DisplayKind::Display, "%0d", &[a]);
        fin(b);
    });
    rust_equals_interp(&d, "bounded_loop");
}
