// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$sscanf`/`$fscanf`/`$fgets`, `$writemem*`/`$readmem*` ranges, and `$monitoron/off`
//! (LRM 21.2.3, 21.3.4, 21.4). Scan and memory-file expectations were produced by Verilator 5.053.
mod common;
use carc_interp::{ExitStatus, RtOptions};
use carc_ir::*;
use common::*;

fn sys(b: &mut BodyBuilder, ty: TypeId, f: SysFn, args: Vec<Arg>) -> ValueId {
    b.emit(ty, Op::SysCall(f, args))
}

fn strc(b: &mut BodyBuilder, t: &str) -> ValueId {
    let ty = b.types().string();
    b.konst(ty, Const::Str(t.into()))
}

fn tmp(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("carc-systasks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name).to_string_lossy().into_owned()
}

#[test]
fn sscanf_fscanf_fgets() {
    let input = tmp("in.txt");
    std::fs::write(&input, "12 1F abc 3.5 Zq\nline two\n").unwrap();
    let d = one_initial(&[], |b, _, _| {
        let int = b.types().bits(32, true, false);
        let st = b.types().string();
        let real = b.types().real();
        let a = Place::Local(b.local("a", int));
        let bb = Place::Local(b.local("b", int));
        let h = Place::Local(b.local("h", int));
        let s = Place::Local(b.local("s", st));
        let r = Place::Local(b.local("r", real));
        let n = Place::Local(b.local("n", int));
        let scan = |b: &mut BodyBuilder, text: &str, fmt: &str, places: &[&Place]| {
            let t = strc(b, text);
            let mut args = vec![Arg::Val(t)];
            args.extend(places.iter().map(|p| Arg::Place((*p).clone())));
            let v = sys(b, int, SysFn::Sscanf { fmt: fmt.into() }, args);
            b.assign(n.clone(), v);
        };
        let show = |b: &mut BodyBuilder, fmt: &str, ps: &[&Place], tys: &[TypeId]| {
            let vals: Vec<ValueId> = ps
                .iter()
                .zip(tys)
                .map(|(p, t)| b.read((*p).clone(), *t))
                .collect();
            b.display(DisplayKind::Display, fmt, &vals);
        };
        scan(b, "12 ff abc 3.5", "%d %h %s %f", &[&a, &h, &s, &r]);
        show(
            b,
            "%0d a=%0d h=%h s=%s r=%g",
            &[&n, &a, &h, &s, &r],
            &[int, int, int, st, real],
        );
        scan(b, "7,8", "%d,%d", &[&a, &bb]);
        show(b, "%0d %0d %0d", &[&n, &a, &bb], &[int, int, int]);
        scan(b, "", "%d", &[&a]);
        show(b, "%0d", &[&n], &[int]);
        scan(b, "101 17", "%b %o", &[&a, &bb]);
        show(b, "%0d %0d %0d", &[&n, &a, &bb], &[int, int, int]);
        scan(b, "AB", "%c%c", &[&a, &bb]);
        show(b, "%0d %0d %0d", &[&n, &a, &bb], &[int, int, int]);
        scan(b, "1234", "%2d%d", &[&a, &bb]);
        show(b, "%0d %0d %0d", &[&n, &a, &bb], &[int, int, int]);
        scan(b, "5 6", "%*d %d", &[&a]);
        show(b, "%0d %0d", &[&n, &a], &[int, int]);
        // $fscanf then $fgets continue from the same position.
        let name = strc(b, &input);
        let mode = strc(b, "r");
        let fd = Place::Local(b.local("fd", int));
        let f = sys(b, int, SysFn::Fopen, vec![Arg::Val(name), Arg::Val(mode)]);
        b.assign(fd.clone(), f);
        let fdv = b.read(fd.clone(), int);
        let v = sys(
            b,
            int,
            SysFn::Fscanf {
                fmt: "%d %h".into(),
            },
            vec![Arg::Val(fdv), Arg::Place(a.clone()), Arg::Place(h.clone())],
        );
        b.assign(n.clone(), v);
        show(b, "%0d %0d %h", &[&n, &a, &h], &[int, int, int]);
        for _ in 0..3 {
            let fdv = b.read(fd.clone(), int);
            let v = sys(
                b,
                int,
                SysFn::Fgets,
                vec![Arg::Place(s.clone()), Arg::Val(fdv)],
            );
            b.assign(n.clone(), v);
            show(b, "%0d [%s]", &[&n, &s], &[int, st]);
        }
        let fdv = b.read(fd, int);
        sys(b, int, SysFn::Fclose, vec![Arg::Val(fdv)]);
        b.ret(None);
    });
    let (st, out) = run(&d, RtOptions::default());
    assert_eq!(st, ExitStatus::Quiescent);
    assert_eq!(
        out,
        "4 a=12 h=000000ff s=abc r=3.5\n2 7 8\n-1\n2 5 15\n2 65 66\n2 12 34\n1 6\n\
         2 12 0000001f\n12 [ abc 3.5 Zq\n]\n9 [line two\n]\n0 []\n"
    );
}

#[test]
fn writemem_readmem_ranges() {
    let (hex, bin) = (tmp("out.hex"), tmp("out.bin"));
    let d = one_initial(&[], |b, _, _| {
        let int = b.types().bits(32, true, false);
        let w8 = b.types().bits(8, false, true);
        let mem_ty = b.types().intern(Type::Unpacked {
            elem: w8,
            range: Range {
                left: 10,
                right: 13,
            },
        });
        let mem = Place::Local(b.local("m", mem_ty));
        for k in 0..4 {
            let i = b.sint(32, 10 + k);
            let v = b.uint(8, (k + 1) as u64);
            b.assign(Place::Index(Box::new(mem.clone()), i), v);
        }
        let name = strc(b, &hex);
        sys(
            b,
            int,
            SysFn::WriteMem { hex: true },
            vec![Arg::Val(name), Arg::Place(mem.clone())],
        );
        let name = strc(b, &bin);
        let (s, f) = (b.sint(32, 11), b.sint(32, 12));
        sys(
            b,
            int,
            SysFn::WriteMem { hex: false },
            vec![
                Arg::Val(name),
                Arg::Place(mem.clone()),
                Arg::Val(s),
                Arg::Val(f),
            ],
        );
        // Read the binary file back into addresses 12.. (start only): two words, then no more.
        let name = strc(b, &bin);
        let s = b.sint(32, 12);
        sys(
            b,
            int,
            SysFn::ReadMem {
                hex: false,
                lrm: false,
            },
            vec![Arg::Val(name), Arg::Place(mem.clone()), Arg::Val(s)],
        );
        for k in 10..14 {
            let i = b.sint(32, k);
            let v = b.read(Place::Index(Box::new(mem.clone()), i), w8);
            b.display(DisplayKind::Display, "m[%0d]=%0d", &[i, v]);
        }
        b.ret(None);
    });
    let (st, out) = run(&d, RtOptions::default());
    assert_eq!(st, ExitStatus::Quiescent);
    assert_eq!(std::fs::read_to_string(&hex).unwrap(), "01\n02\n03\n04\n");
    assert_eq!(
        std::fs::read_to_string(&bin).unwrap(),
        "00000010\n00000011\n"
    );
    assert_eq!(out, "m[10]=1\nm[11]=2\nm[12]=2\nm[13]=3\n");
}

#[test]
fn monitoron_monitoroff() {
    let d = one_initial(&[("x", 32)], |b, v, t| {
        let x = Place::Var(v[0]);
        let xv = b.read(x.clone(), t[0]);
        b.display(DisplayKind::Monitor, "x=%0d", &[xv]);
        let mut cur = b.cur();
        for k in 1..=5i64 {
            let one = b.uint(32, 1);
            let next = b.new_block();
            b.delay(one, next);
            b.switch_to(next);
            cur = next;
            let id = if k == 3 {
                Some(SysFn::MonitorOff)
            } else if k == 5 {
                Some(SysFn::MonitorOn)
            } else {
                None
            };
            if let Some(f) = id {
                let u = b.types().bits(1, false, false);
                sys(b, u, f, vec![]);
            }
            let nv = b.uint(32, k as u64);
            b.assign(x.clone(), nv);
        }
        let _ = cur;
        b.ret(None);
    });
    let (st, out) = run(&d, RtOptions::default());
    assert_eq!(st, ExitStatus::Quiescent);
    // k=3 turns it off before x=3; k=4 is silent; k=5 turns it on and x=5 prints once.
    assert_eq!(out, "x=x\nx=1\nx=2\nx=5\n");
}

/// LRM 6.6.7: `nettype int sumnet with Tsum;` where `Tsum` adds the driver values. Two continuous
/// assignments drive `n` (3 and 4), `m` has no drivers (the function runs once on an empty array).
#[test]
fn user_nettype_resolution() {
    let mut d = Design::new();
    let int = d.types.bits(32, true, false);
    let dyn_int = d.types.intern(Type::Dynamic { elem: int });
    let mut def = Definition::new("t", DefKind::Module);
    // function int Tsum(int drivers[]); return drivers.sum(); endfunction
    let mut b = BodyBuilder::new(&mut d.types);
    let p = b.param("drivers", dyn_int, ArgDir::Input);
    let sum = b.emit(
        int,
        Op::Agg {
            op: AggOp::Sum,
            target: Place::Local(p),
            args: vec![],
            with: None,
        },
    );
    b.ret(Some(sum));
    let body = def.bodies.push(b.finish());
    let fid = def.funcs.push(Func {
        name: Symbol::new("Tsum"),
        kind: FuncKind::Function,
        ret: int,
        lifetime: Lifetime::Automatic,
        body,
        loc: SrcLoc::NONE,
    });
    let net = |name: &str| Var {
        name: Symbol::new(name),
        ty: int,
        kind: VarKind::Net {
            kind: NetKind::User,
            resolution: Resolution::User(fid),
        },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    };
    let n = def.vars.push(net("n"));
    let m = def.vars.push(net("m"));
    for k in [3, 4] {
        let mut b = BodyBuilder::new(&mut d.types);
        let v = b.sint(32, k);
        b.assign(Place::Var(n), v);
        b.ret(None);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::ContAssign,
            sens: Sensitivity::None,
            body,
            loc: SrcLoc::NONE,
        });
    }
    let mut b = BodyBuilder::new(&mut d.types);
    let one = b.uint(32, 1);
    let next = b.new_block();
    b.delay(one, next);
    b.switch_to(next);
    let (rn, rm) = (b.read(Place::Var(n), int), b.read(Place::Var(m), int));
    b.display(DisplayKind::Display, "n=%0d m=%0d", &[rn, rm]);
    b.ret(None);
    let body = def.bodies.push(b.finish());
    def.procs.push(Process {
        kind: ProcKind::Initial,
        sens: Sensitivity::None,
        body,
        loc: SrcLoc::NONE,
    });
    let did = d.defs.push(def);
    let inst = d.insts.push(Instance {
        name: Symbol::new("t"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(inst);
    verify(&d).expect("verifies");
    let (st, out) = run(&d, RtOptions::default());
    assert_eq!(st, ExitStatus::Quiescent);
    assert_eq!(out, "n=7 m=0\n");
}
