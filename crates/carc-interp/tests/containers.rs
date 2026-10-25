// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Queues, dynamic arrays and associative arrays (LRM 7.8 - 7.12). The program in each test is the
//! CIR image of the SystemVerilog quoted above it; the expected text was produced by Verilator
//! 5.053 where it agrees with the LRM, and by the LRM where it does not (docs/divergences.md).
mod common;
use carc_interp::{ExitStatus, RtOptions};
use carc_ir::*;
use common::*;

struct Fx {
    d: Design,
    int: TypeId,
    qint: TypeId,
    dint: TypeId,
    aint: TypeId,
    astr: TypeId,
    bq: TypeId,
    str_: TypeId,
}

impl Fx {
    fn new() -> Fx {
        let mut d = Design::new();
        let int = d.types.bits(32, true, false);
        let str_ = d.types.string();
        let qint = d.types.intern(Type::Queue {
            elem: int,
            bound: None,
        });
        let bq = d.types.intern(Type::Queue {
            elem: int,
            bound: Some(2),
        });
        let dint = d.types.intern(Type::Dynamic { elem: int });
        let aint = d.types.intern(Type::Assoc {
            elem: int,
            key: Some(int),
        });
        let astr = d.types.intern(Type::Assoc {
            elem: int,
            key: Some(str_),
        });
        Fx {
            d,
            int,
            qint,
            dint,
            aint,
            astr,
            bq,
            str_,
        }
    }
}

/// Install `withs` (bodies of `with` clauses) in the module, then run `main`.
fn program(
    mut fx: Fx,
    withs: impl FnOnce(&mut TypeTable) -> Vec<Body>,
    main: impl FnOnce(&mut BodyBuilder, &[BodyId]),
) -> (ExitStatus, String) {
    let mut def = Definition::new("t", DefKind::Module);
    let ids: Vec<BodyId> = withs(&mut fx.d.types)
        .into_iter()
        .map(|b| def.bodies.push(b))
        .collect();
    let mut b = BodyBuilder::new(&mut fx.d.types);
    main(&mut b, &ids);
    let body = def.bodies.push(b.finish());
    def.procs.push(Process {
        kind: ProcKind::Initial,
        sens: Sensitivity::None,
        body,
        loc: SrcLoc::NONE,
    });
    let did = fx.d.defs.push(def);
    let inst = fx.d.insts.push(Instance {
        name: Symbol::new("t"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    fx.d.tops.push(inst);
    verify(&fx.d).expect("design verifies");
    run(&fx.d, RtOptions::default())
}

/// `with` body returning `f(item, index)`; `item` has type `ity`, `index` is `int`.
fn with_body(
    t: &mut TypeTable,
    ity: TypeId,
    f: impl FnOnce(&mut BodyBuilder, ValueId, ValueId) -> ValueId,
) -> Body {
    let int = t.bits(32, true, false);
    let mut b = BodyBuilder::new(t);
    let item = b.param("item", ity, ArgDir::Input);
    let idx = b.param("index", int, ArgDir::Input);
    let i = b.read(Place::Local(item), ity);
    let x = b.read(Place::Local(idx), int);
    let r = f(&mut b, i, x);
    b.ret(Some(r));
    b.finish()
}

fn agg(b: &mut BodyBuilder, ty: TypeId, op: AggOp, p: &Place, args: &[ValueId]) -> ValueId {
    agg_with(b, ty, op, p, args, None)
}
fn agg_with(
    b: &mut BodyBuilder,
    ty: TypeId,
    op: AggOp,
    p: &Place,
    args: &[ValueId],
    with: Option<BodyId>,
) -> ValueId {
    b.emit(
        ty,
        Op::Agg {
            op,
            target: p.clone(),
            args: args.to_vec(),
            with,
        },
    )
}

fn ints(b: &mut BodyBuilder, v: &[i64]) -> Vec<(ValueId, bool)> {
    v.iter().map(|x| (b.sint(32, *x), false)).collect()
}

/// Display `name`, the size and the first `n` elements of the queue/array at `p`.
fn show(b: &mut BodyBuilder, name: &str, p: &Place, ty: TypeId, int: TypeId, n: usize) {
    let sz = agg(b, int, AggOp::Size, p, &[]);
    let mut vals = vec![sz];
    let mut fmt = format!("{name} n=%0d");
    for i in 0..n {
        let k = b.sint(32, i as i64);
        vals.push(b.read(Place::Index(Box::new(p.clone()), k), int));
        fmt += " %0d";
    }
    let _ = ty;
    b.display(DisplayKind::Display, &fmt, &vals);
}

fn assign_q(b: &mut BodyBuilder, p: &Place, ty: TypeId, vals: &[i64]) {
    let items = ints(b, vals);
    let v = b.emit(ty, Op::Build(items));
    b.assign(p.clone(), v);
}

#[test]
fn queue_methods_and_out_of_range_rules() {
    let fx = Fx::new();
    let (int, qint) = (fx.int, fx.qint);
    let (st, out) = program(
        fx,
        |_| vec![],
        |b, _| {
            let q = b.local("q", qint);
            let q = Place::Local(q);
            let v = b.local("v", int);
            let one = |b: &mut BodyBuilder, n: i64| b.sint(32, n);
            for n in [5, 3] {
                let a = one(b, n);
                agg(b, int, AggOp::PushBack, &q, &[a]);
            }
            let a = one(b, 9);
            agg(b, int, AggOp::PushFront, &q, &[a]);
            let (i, a) = (one(b, 1), one(b, 7));
            agg(b, int, AggOp::Insert, &q, &[i, a]);
            let a = one(b, 3);
            agg(b, int, AggOp::PushBack, &q, &[a]);
            show(b, "q", &q, qint, int, 5);
            let r = agg(b, int, AggOp::PopFront, &q, &[]);
            b.display(DisplayKind::Display, "pop_front %0d", &[r]);
            let r = agg(b, int, AggOp::PopBack, &q, &[]);
            let n = agg(b, int, AggOp::Size, &q, &[]);
            b.display(DisplayKind::Display, "pop_back %0d n=%0d", &[r, n]);
            let i = one(b, 1);
            agg(b, int, AggOp::Delete, &q, &[i]);
            show(b, "after delete(1)", &q, qint, int, 2);
            // insert out of range: no effect (LRM 7.10.2.2)
            let (i, a) = (one(b, 9), one(b, 1));
            agg(b, int, AggOp::Insert, &q, &[i, a]);
            show(b, "insert oob", &q, qint, int, 0);
            agg(b, int, AggOp::DeleteAll, &q, &[]);
            // pop on empty: the nonexistent-element value (0 for a 2-state int)
            let r = agg(b, int, AggOp::PopFront, &q, &[]);
            let n = agg(b, int, AggOp::Size, &q, &[]);
            b.display(DisplayKind::Display, "empty pop %0d n=%0d", &[r, n]);
            let i = one(b, 3);
            let r = b.read(Place::Index(Box::new(q.clone()), i), int);
            b.assign(Place::Local(v), r);
            let r = b.read(Place::Local(v), int);
            b.display(DisplayKind::Display, "oob read %0d", &[r]);
            // q[$+1] = x appends; q[$+2] = x is ignored (LRM 7.10.1)
            let (i, a) = (one(b, 0), one(b, 11));
            b.assign(Place::Index(Box::new(q.clone()), i), a);
            let (i, a) = (one(b, 5), one(b, 12));
            b.assign(Place::Index(Box::new(q.clone()), i), a);
            show(b, "append", &q, qint, int, 1);
            b.ret(None);
        },
    );
    assert_eq!(st, ExitStatus::Quiescent);
    assert_eq!(
        out,
        "q n=5 9 7 5 3 3\npop_front 9\npop_back 3 n=3\nafter delete(1) n=2 7 3\n\
         insert oob n=2\nempty pop 0 n=0\noob read 0\nappend n=1 11\n"
    );
}

#[test]
fn array_manipulation_methods_with_clauses() {
    let fx = Fx::new();
    let (int, qint) = (fx.int, fx.qint);
    let (st, out) = program(
        fx,
        |t| {
            let int = t.bits(32, true, false);
            vec![
                // 0: item > 2
                with_body(t, int, |b, i, _| {
                    let c = b.sint(32, 2);
                    b.bin(BinOp::Gt, i, c)
                }),
                // 1: item == 1
                with_body(t, int, |b, i, _| {
                    let c = b.sint(32, 1);
                    b.bin(BinOp::Eq, i, c)
                }),
                // 2: -item
                with_body(t, int, |b, i, _| b.un(UnOp::Neg, i)),
                // 3: item * 2
                with_body(t, int, |b, i, _| {
                    let c = b.sint(32, 2);
                    b.bin(BinOp::Mul, i, c)
                }),
                // 4: item == index   (captures nothing)
                with_body(t, int, |b, i, x| b.bin(BinOp::Eq, i, x)),
            ]
        },
        |b, w| {
            let q = Place::Local(b.local("q", qint));
            let r = Place::Local(b.local("r", qint));
            assign_q(b, &q, qint, &[4, 1, 3, 1, 5]);
            let go =
                |b: &mut BodyBuilder, name: &str, op: AggOp, with: Option<usize>, n: usize| {
                    let v = agg_with(b, qint, op, &q, &[], with.map(|k| w[k]));
                    b.assign(r.clone(), v);
                    show(b, name, &r, qint, int, n);
                };
            go(b, "find", AggOp::Find, Some(0), 3);
            go(b, "find_index", AggOp::FindIndex, Some(0), 3);
            go(b, "find_first", AggOp::FindFirst, Some(0), 1);
            go(b, "find_last", AggOp::FindLast, Some(0), 1);
            go(b, "ffi", AggOp::FindFirstIndex, Some(1), 1);
            go(b, "fli", AggOp::FindLastIndex, Some(1), 1);
            go(b, "min", AggOp::Min, None, 1);
            go(b, "max", AggOp::Max, None, 1);
            go(b, "min with", AggOp::Min, Some(2), 1);
            go(b, "unique", AggOp::Unique, None, 4);
            go(b, "unique_index", AggOp::UniqueIndex, None, 4);
            go(b, "item==index", AggOp::Find, Some(4), 1);
            for (name, op, with) in [
                ("sum", AggOp::Sum, None),
                ("product", AggOp::Product, None),
                ("sum with", AggOp::Sum, Some(3)),
                ("xor", AggOp::Xor, None),
                ("or", AggOp::Or, None),
                ("and", AggOp::And, None),
            ] {
                let v = agg_with(b, int, op, &q, &[], with.map(|k| w[k]));
                b.display(DisplayKind::Display, &format!("{name} %0d"), &[v]);
            }
            agg(b, int, AggOp::Sort, &q, &[]);
            show(b, "sort", &q, qint, int, 5);
            agg(b, int, AggOp::Rsort, &q, &[]);
            show(b, "rsort", &q, qint, int, 5);
            agg(b, int, AggOp::Reverse, &q, &[]);
            show(b, "reverse", &q, qint, int, 5);
            agg_with(b, int, AggOp::Sort, &q, &[], Some(w[2]));
            show(b, "sort with", &q, qint, int, 5);
            let m = agg_with(b, qint, AggOp::Map, &q, &[], Some(w[3]));
            b.assign(r.clone(), m);
            show(b, "map", &r, qint, int, 5);
            // slices (LRM 7.10.1)
            for (name, lo, hi, n) in [
                ("slice", 1, 3, 3),
                ("slice rev", 3, 1, 0),
                ("slice neg", -2, 1, 2),
                ("slice hi", 3, 9, 2),
            ] {
                let (l, h) = (b.sint(32, lo), b.sint(32, hi));
                let s = agg(b, qint, AggOp::Slice, &q, &[l, h]);
                b.assign(r.clone(), s);
                show(b, name, &r, qint, int, n);
            }
            // {q, 7, 8}
            let (a, c) = (b.sint(32, 7), b.sint(32, 8));
            let cat = b.read(q.clone(), qint);
            let v = b.emit(qint, Op::Build(vec![(cat, true), (a, false), (c, false)]));
            b.assign(r.clone(), v);
            show(b, "concat", &r, qint, int, 7);
            b.ret(None);
        },
    );
    assert_eq!(st, ExitStatus::Quiescent);
    // Verilator 5.053 prints the same text for the equivalent SystemVerilog on q = '{4,1,3,1,5}.
    let expect = "find n=3 4 3 5\nfind_index n=3 0 2 4\nfind_first n=1 4\nfind_last n=1 5\n\
        ffi n=1 1\nfli n=1 3\nmin n=1 1\nmax n=1 5\nmin with n=1 5\nunique n=4 4 1 3 5\n\
        unique_index n=4 0 1 2 4\nitem==index n=1 1\n\
        sum 14\nproduct 60\nsum with 28\nxor 2\nor 7\nand 0\n\
        sort n=5 1 1 3 4 5\nrsort n=5 5 4 3 1 1\nreverse n=5 1 1 3 4 5\nsort with n=5 5 4 3 1 1\n\
        map n=5 10 8 6 2 2\nslice n=3 4 3 1\nslice rev n=0\nslice neg n=2 5 4\nslice hi n=2 1 1\n\
        concat n=7 5 4 3 1 1 7 8\n";
    assert_eq!(out, expect);
}

/// `int a[int]` ordering is numeric and signed (LRM 7.8). Verilator 5.053 orders the negative key
/// last (as unsigned) and `prev` from it misbehaves, a deliberate departure (docs/divergences.md);
/// everything else here matches it.
#[test]
fn associative_arrays_int_and_string_keys() {
    let fx = Fx::new();
    let (int, aint, astr, str_, qint) = (fx.int, fx.aint, fx.astr, fx.str_, fx.qint);
    let (st, out) = program(
        fx,
        |t| {
            let int = t.bits(32, true, false);
            // item > 10
            vec![with_body(t, int, |b, i, _| {
                let c = b.sint(32, 10);
                b.bin(BinOp::Gt, i, c)
            })]
        },
        |b, w| {
            let a = Place::Local(b.local("a", aint));
            let k = b.local("k", int);
            let s = Place::Local(b.local("s", astr));
            let sk = b.local("sk", str_);
            for (key, val) in [(5, 50), (-3, 30), (100, 1000), (0, 7)] {
                let (i, v) = (b.sint(32, key), b.sint(32, val));
                b.assign(Place::Index(Box::new(a.clone()), i), v);
            }
            let n = agg(b, int, AggOp::Size, &a, &[]);
            b.display(DisplayKind::Display, "assoc n=%0d", &[n]);
            // first / next traversal
            let init = b.sint(32, 0);
            b.assign(Place::Local(k), init);
            let kv = b.read(Place::Local(k), int);
            let mut cur = agg(b, int, AggOp::FirstKey, &a, &[kv]);
            for _ in 0..4 {
                b.assign(Place::Local(k), cur);
                let kv = b.read(Place::Local(k), int);
                let v = b.read(Place::Index(Box::new(a.clone()), kv), int);
                b.display(DisplayKind::Display, "a[%0d]=%0d", &[kv, v]);
                cur = agg(b, int, AggOp::NextKey, &a, &[kv]);
            }
            // next past the end leaves the key unchanged (status = result != k)
            b.assign(Place::Local(k), cur);
            let kv = b.read(Place::Local(k), int);
            let same = b.bin(BinOp::Eq, cur, kv);
            b.display(DisplayKind::Display, "end unchanged=%0d k=%0d", &[same, kv]);
            // last / prev traversal
            let mut cur = agg(b, int, AggOp::LastKey, &a, &[kv]);
            for _ in 0..4 {
                b.assign(Place::Local(k), cur);
                let kv = b.read(Place::Local(k), int);
                b.display(DisplayKind::Display, "rev %0d", &[kv]);
                cur = agg(b, int, AggOp::PrevKey, &a, &[kv]);
            }
            let (e5, e6) = (b.sint(32, 5), b.sint(32, 6));
            let bit = b.types().bits(1, false, false);
            let x5 = agg(b, bit, AggOp::Exists, &a, &[e5]);
            let x6 = agg(b, bit, AggOp::Exists, &a, &[e6]);
            b.display(DisplayKind::Display, "exists %0d %0d", &[x5, x6]);
            let (d5, d77) = (b.sint(32, 5), b.sint(32, 77));
            agg(b, int, AggOp::Delete, &a, &[d5]);
            agg(b, int, AggOp::Delete, &a, &[d77]);
            let n = agg(b, int, AggOp::Size, &a, &[]);
            b.display(DisplayKind::Display, "after del n=%0d", &[n]);
            // reading a missing key yields the default and does not create the entry
            let m = b.sint(32, 1234);
            let v = b.read(Place::Index(Box::new(a.clone()), m), int);
            let n = agg(b, int, AggOp::Size, &a, &[]);
            b.display(DisplayKind::Display, "missing %0d n=%0d", &[v, n]);
            // string keys sort lexicographically
            for (key, val) in [("pear", 1), ("apple", 2), ("fig", 3)] {
                let ty = b.types().string();
                let kc = b.konst(ty, Const::Str(key.into()));
                let v = b.sint(32, val);
                b.assign(Place::Index(Box::new(s.clone()), kc), v);
            }
            let empty = b.konst(str_, Const::Str(String::new()));
            b.assign(Place::Local(sk), empty);
            let skv = b.read(Place::Local(sk), str_);
            let mut cur = agg(b, str_, AggOp::FirstKey, &s, &[skv]);
            for _ in 0..3 {
                b.assign(Place::Local(sk), cur);
                let skv = b.read(Place::Local(sk), str_);
                let v = b.read(Place::Index(Box::new(s.clone()), skv), int);
                b.display(DisplayKind::Display, "s[%s]=%0d", &[skv, v]);
                cur = agg(b, str_, AggOp::NextKey, &s, &[skv]);
            }
            // locator / reduction on an associative array: index results use the key type
            let r = agg_with(b, qint, AggOp::FindIndex, &a, &[], Some(w[0]));
            let rq = Place::Local(b.local("r", qint));
            b.assign(rq.clone(), r);
            show(b, "assoc find_index", &rq, qint, int, 2);
            let sum = agg(b, int, AggOp::Sum, &a, &[]);
            b.display(DisplayKind::Display, "assoc sum %0d", &[sum]);
            b.ret(None);
        },
    );
    assert_eq!(st, ExitStatus::Quiescent);
    assert_eq!(
        out,
        "assoc n=4\na[-3]=30\na[0]=7\na[5]=50\na[100]=1000\nend unchanged=1 k=100\n\
         rev 100\nrev 5\nrev 0\nrev -3\nexists 1 0\nafter del n=3\nmissing 0 n=3\n\
         s[apple]=2\ns[fig]=3\ns[pear]=1\nassoc find_index n=2 -3 100\nassoc sum 1037\n"
    );
}

#[test]
fn dynamic_arrays_bounded_queues_and_with_captures() {
    let fx = Fx::new();
    let (int, dint, bq, qint) = (fx.int, fx.dint, fx.bq, fx.qint);
    let (st, out) = program(
        fx,
        |t| {
            let int = t.bits(32, true, false);
            // item > captured (third parameter)
            let mut b = BodyBuilder::new(t);
            let item = b.param("item", int, ArgDir::Input);
            let _idx = b.param("index", int, ArgDir::Input);
            let cap = b.param("lim", int, ArgDir::Input);
            let (i, c) = (
                b.read(Place::Local(item), int),
                b.read(Place::Local(cap), int),
            );
            let r = b.bin(BinOp::Gt, i, c);
            b.ret(Some(r));
            vec![b.finish()]
        },
        |b, w| {
            // d = new[3]; d[1] = 4; d = new[5](d);
            let d = Place::Local(b.local("d", dint));
            let n3 = b.sint(32, 3);
            let nd = b.emit(
                dint,
                Op::New {
                    ty: dint,
                    args: vec![n3],
                },
            );
            b.assign(d.clone(), nd);
            let (i, v) = (b.sint(32, 1), b.sint(32, 4));
            b.assign(Place::Index(Box::new(d.clone()), i), v);
            let (n5, src) = (b.sint(32, 5), b.read(d.clone(), dint));
            let nd = b.emit(
                dint,
                Op::New {
                    ty: dint,
                    args: vec![n5, src],
                },
            );
            b.assign(d.clone(), nd);
            show(b, "dyn", &d, dint, int, 5);
            // writing past the end of a dynamic array is ignored (unlike queue's Q[$+1])
            let (i, v) = (b.sint(32, 5), b.sint(32, 9));
            b.assign(Place::Index(Box::new(d.clone()), i), v);
            show(b, "dyn oob", &d, dint, int, 0);
            // bounded queue [$:2] holds three elements; the rest are discarded (LRM 7.10.5)
            let q = Place::Local(b.local("bq", bq));
            for n in 0..5 {
                let v = b.sint(32, n);
                agg(b, int, AggOp::PushBack, &q, &[v]);
            }
            show(b, "bounded", &q, bq, int, 3);
            // captured value reaches the with clause
            let lim = Place::Local(b.local("lim", int));
            let c = b.sint(32, 3);
            b.assign(lim.clone(), c);
            let src = Place::Local(b.local("src", qint));
            assign_q(b, &src, qint, &[1, 5, 2, 8]);
            let capv = b.read(lim, int);
            let r = agg_with(b, qint, AggOp::Find, &src, &[capv], Some(w[0]));
            let rq = Place::Local(b.local("res", qint));
            b.assign(rq.clone(), r);
            show(b, "captured", &rq, qint, int, 2);
            b.ret(None);
        },
    );
    assert_eq!(st, ExitStatus::Quiescent);
    assert_eq!(
        out,
        "dyn n=5 0 4 0 0 0\ndyn oob n=5\nbounded n=3 0 1 2\ncaptured n=2 5 8\n"
    );
}
