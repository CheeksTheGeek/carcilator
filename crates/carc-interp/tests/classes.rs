// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Classes: handles, constructors, inheritance, virtual dispatch, statics, casts, null errors.
//! The expected texts follow IEEE 1800-2023 clause 8 and were cross-checked against Verilator
//! (see `docs/divergences.md` for the null-handle message).
mod common;
use carc_interp::{ExitStatus, RtOptions};
use carc_ir::*;
use common::*;

struct Fx {
    d: Design,
    int: TypeId,
    void: TypeId,
    ca: ClassId,
    cb: ClassId,
    ta: TypeId,
    tb: TypeId,
}

fn func(name: &str, ret: TypeId, body: BodyId) -> Func {
    Func {
        name: Symbol::new(name),
        kind: FuncKind::Function,
        ret,
        lifetime: Lifetime::Automatic,
        body,
        loc: SrcLoc::NONE,
    }
}

/// ```systemverilog
/// class A;  int x; static int count;
///   function new(int v); x = v; count++; endfunction
///   virtual function int get(); return x; endfunction
/// endclass
/// class B extends A;  int y;
///   function new(int v); super.new(v); y = v * 2; endfunction
///   virtual function int get(); return x + 100; endfunction     // override
///   function int sup(); return super.get() + y; endfunction
/// endclass
/// ```
fn fixture() -> Fx {
    let mut d = Design::new();
    let int = d.types.bits(32, true, false);
    let void = d.types.intern(Type::Void);
    let ca = d.classes.push(Class::new("A", None));
    let cb = d.classes.push(Class::new("B", Some(ca)));
    let ta = d.types.intern(Type::Class(ca));
    let tb = d.types.intern(Type::Class(cb));
    d.classes[ca].fields.push((Symbol::new("x"), int));
    d.classes[ca].statics.push((Symbol::new("count"), int));
    d.classes[cb].fields.push((Symbol::new("y"), int));

    // A::new
    let mut b = BodyBuilder::new(&mut d.types);
    let this = b.param("this", ta, ArgDir::Input);
    let v = b.param("v", int, ArgDir::Input);
    let h = b.read(Place::Local(this), ta);
    let vv = b.read(Place::Local(v), int);
    b.assign(Place::ClassField(h, FieldId::new(0)), vv);
    let cnt = b.read(Place::ClassStatic(ca, 0), int);
    let one = b.sint(32, 1);
    let n = b.bin(BinOp::Add, cnt, one);
    b.assign(Place::ClassStatic(ca, 0), n);
    b.ret(None);
    let body = d.classes[ca].bodies.push(b.finish());
    let a_new = d.classes[ca].funcs.push(func("new", void, body));
    d.classes[ca].ctor = Some(a_new);

    // A::get
    let mut b = BodyBuilder::new(&mut d.types);
    let this = b.param("this", ta, ArgDir::Input);
    let h = b.read(Place::Local(this), ta);
    let x = b.read(Place::ClassField(h, FieldId::new(0)), int);
    b.ret(Some(x));
    let body = d.classes[ca].bodies.push(b.finish());
    let a_get = d.classes[ca].funcs.push(func("get", int, body));
    d.classes[ca].vtable.push((ca, a_get));

    // B::new
    let mut b = BodyBuilder::new(&mut d.types);
    let this = b.param("this", tb, ArgDir::Input);
    let v = b.param("v", int, ArgDir::Input);
    let h = b.read(Place::Local(this), tb);
    let vv = b.read(Place::Local(v), int);
    b.emit(
        void,
        Op::Call {
            callee: Callee::Method(h, ca, a_new),
            args: vec![Arg::Val(vv)],
        },
    );
    let two = b.sint(32, 2);
    let y = b.bin(BinOp::Mul, vv, two);
    b.assign(Place::ClassField(h, FieldId::new(1)), y);
    b.ret(None);
    let body = d.classes[cb].bodies.push(b.finish());
    let b_new = d.classes[cb].funcs.push(func("new", void, body));
    d.classes[cb].ctor = Some(b_new);

    // B::get (override)
    let mut b = BodyBuilder::new(&mut d.types);
    let this = b.param("this", tb, ArgDir::Input);
    let h = b.read(Place::Local(this), tb);
    let x = b.read(Place::ClassField(h, FieldId::new(0)), int);
    let c = b.sint(32, 100);
    let r = b.bin(BinOp::Add, x, c);
    b.ret(Some(r));
    let body = d.classes[cb].bodies.push(b.finish());
    let b_get = d.classes[cb].funcs.push(func("get", int, body));
    d.classes[cb].vtable.push((cb, b_get));

    // B::sup
    let mut b = BodyBuilder::new(&mut d.types);
    let this = b.param("this", tb, ArgDir::Input);
    let h = b.read(Place::Local(this), tb);
    let g = b.emit(
        int,
        Op::Call {
            callee: Callee::Method(h, ca, a_get),
            args: vec![],
        },
    );
    let y = b.read(Place::ClassField(h, FieldId::new(1)), int);
    let r = b.bin(BinOp::Add, g, y);
    b.ret(Some(r));
    let body = d.classes[cb].bodies.push(b.finish());
    d.classes[cb].funcs.push(func("sup", int, body));
    Fx {
        d,
        int,
        void,
        ca,
        cb,
        ta,
        tb,
    }
}

fn new_obj(b: &mut BodyBuilder, ty: TypeId, v: i64) -> ValueId {
    let a = b.sint(32, v);
    b.emit(ty, Op::New { ty, args: vec![a] })
}

#[test]
fn constructors_virtual_dispatch_super_and_statics() {
    let f = fixture();
    assert_eq!(verify(&f.d), Ok(()));
    let Fx {
        d,
        int,
        ca,
        cb,
        ta,
        tb,
        ..
    } = f;
    let d = initial_in(d, &[], |b, _, _| {
        let a = new_obj(b, ta, 1);
        let bb = new_obj(b, tb, 5);
        // A h = bb;  (upcast)
        let h = b.local("h", ta);
        let up = b.emit(ta, Op::DownCast(bb, ca));
        b.assign(Place::Local(h), up);
        let hv = b.read(Place::Local(h), ta);
        let virt = |b: &mut BodyBuilder, o: ValueId| {
            b.emit(
                int,
                Op::Call {
                    callee: Callee::Virtual(o, 0),
                    args: vec![],
                },
            )
        };
        let (g1, g2) = (virt(b, a), virt(b, hv));
        // bb.sup() is the second method of B (FuncId 2).
        let sup = b.emit(
            int,
            Op::Call {
                callee: Callee::Method(bb, cb, FuncId::new(2)),
                args: vec![],
            },
        );
        let cnt = b.read(Place::ClassStatic(ca, 0), int);
        let y = b.read(Place::ClassField(bb, FieldId::new(1)), int);
        b.display(
            DisplayKind::Display,
            "%0d %0d %0d %0d %0d",
            &[g1, g2, sup, cnt, y],
        );
        // Handle semantics: same object, distinct object, null.
        let bit = int_bit(b);
        let same = b.emit(
            bit,
            Op::HandleEq {
                a: hv,
                b: bb,
                ne: false,
            },
        );
        let diff = b.emit(bit, Op::HandleEq { a, b: bb, ne: true });
        let null = b.konst(ta, Const::Null);
        let isnull = b.emit(
            bit,
            Op::HandleEq {
                a,
                b: null,
                ne: false,
            },
        );
        let a_is_b = b.emit(bit, Op::InstanceOf(a, cb));
        let b_is_a = b.emit(bit, Op::InstanceOf(bb, ca));
        let down = b.emit(tb, Op::DownCast(a, cb));
        let dnull = b.emit(
            bit,
            Op::HandleEq {
                a: down,
                b: null,
                ne: false,
            },
        );
        b.display(
            DisplayKind::Display,
            "%b%b%b%b%b%b",
            &[same, diff, isnull, a_is_b, b_is_a, dnull],
        );
        // Writes through one handle are seen through the other.
        let k = b.sint(32, 77);
        b.assign(Place::ClassField(hv, FieldId::new(0)), k);
        let seen = b.read(Place::ClassField(bb, FieldId::new(0)), int);
        b.display(DisplayKind::Display, "%0d", &[seen]);
        b.ret(None);
    });
    let (st, out) = run(&d, RtOptions::default());
    assert_eq!(st, ExitStatus::Quiescent);
    // A(1).get()=1, B(5) via A handle -> override: 5+100; sup = A::get(5) + y(10) = 15; count=2; y=10.
    assert_eq!(out, "1 105 15 2 10\n110011\n77\n");
}

fn int_bit(b: &mut BodyBuilder) -> TypeId {
    b.types().bits(1, false, false)
}

#[test]
fn null_handle_dereference_is_a_runtime_error() {
    let Fx { d, int, ta, .. } = fixture();
    let d = initial_in(d, &[], |b, _, _| {
        let n = b.local("n", ta);
        let h = b.read(Place::Local(n), ta);
        let x = b.read(Place::ClassField(h, FieldId::new(0)), int);
        b.display(DisplayKind::Display, "unreachable %0d", &[x]);
        b.ret(None);
    });
    let (st, out) = run(&d, RtOptions::default());
    match st {
        ExitStatus::Error(m) => assert!(m.contains("null object dereference"), "{m}"),
        o => panic!("expected an error, got {o:?}"),
    }
    assert_eq!(out, "");
}

#[test]
fn null_method_call_is_a_runtime_error() {
    let Fx { d, int, ta, .. } = fixture();
    let d = initial_in(d, &[], |b, _, _| {
        let n = b.local("n", ta);
        let h = b.read(Place::Local(n), ta);
        b.emit(
            int,
            Op::Call {
                callee: Callee::Virtual(h, 0),
                args: vec![],
            },
        );
        b.ret(None);
    });
    let (st, _) = run(&d, RtOptions::default());
    assert!(matches!(st, ExitStatus::Error(m) if m.contains("null object")));
}

/// A constructor that `new`s other objects and static initialisers (clause 8.9, 8.7).
#[test]
fn static_initialiser_runs_before_time_zero_and_objects_are_independent() {
    let mut f = fixture();
    let (int, ca, ta) = (f.int, f.ca, f.ta);
    let mut b = BodyBuilder::new(&mut f.d.types);
    let k = b.sint(32, 40);
    b.ret(Some(k));
    let body = f.d.classes[ca].bodies.push(b.finish());
    f.d.classes[ca].static_inits.push((0, body));
    assert_eq!(verify(&f.d), Ok(()));
    let d = initial_in(f.d, &[], |b, _, _| {
        let o1 = new_obj(b, ta, 3);
        let o2 = new_obj(b, ta, 4);
        let (x1, x2) = (
            b.read(Place::ClassField(o1, FieldId::new(0)), int),
            b.read(Place::ClassField(o2, FieldId::new(0)), int),
        );
        let cnt = b.read(Place::ClassStatic(ca, 0), int);
        b.display(DisplayKind::Display, "%0d %0d %0d", &[x1, x2, cnt]);
        b.ret(None);
    });
    let (_, out) = run(&d, RtOptions::default());
    assert_eq!(out, "3 4 42\n");
    let _ = f.void;
    let _ = f.tb;
}

#[test]
fn class_ids_print_and_verify_reject_bad_vtable() {
    let mut f = fixture();
    let text = print(&f.d);
    assert!(text.contains("cls1 B class extends cls0"), "{text}");
    assert!(text.contains("vslot#0 = cls1::f1"), "{text}");
    f.d.classes[f.cb].vtable.push((f.ca, FuncId::new(99)));
    let errs = verify(&f.d).unwrap_err();
    assert!(errs.iter().any(|e| e.contains("vtable slot 1")), "{errs:?}");
}
