// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI-C call path through a Rust `DpiHost`: svdpi.h layouts of every argument class, output
//! arguments, the return value, and a `context` import calling an exported SV function.
mod common;
use carc_interp::{DpiArg, DpiExports, DpiHost, DpiSig, ExitStatus, Interp, RtOptions};
use carc_ir::*;
use carcilator_rt::context::Context;

struct Host {
    log: Vec<String>,
}

impl DpiHost for Host {
    fn call(
        &mut self,
        name: &str,
        _sig: &DpiSig,
        args: &mut [DpiArg],
        exports: &mut dyn DpiExports,
    ) -> Result<Option<DpiArg>, String> {
        self.log.push(format!("{name}{args:?}"));
        match name {
            "c_add" => {
                let (DpiArg::Int { value: a, .. }, DpiArg::Int { value: b, .. }) =
                    (&args[0], &args[1])
                else {
                    return Err("c_add: bad args".into());
                };
                Ok(Some(DpiArg::Int {
                    width: 32,
                    signed: true,
                    value: a + b,
                }))
            }
            "c_vec" => {
                // (input bit [40:0] x, output logic [35:0] y, inout bit b, output real r)
                let DpiArg::BitVec { words, .. } = &args[0] else {
                    return Err("x".into());
                };
                let sum = u64::from(words[0]) + (u64::from(words[1]) << 32);
                args[1] = DpiArg::LogicVec {
                    width: 36,
                    // aval=4,bval=1: bit0 (a0,b1)=z, bit1 (0,0)=0, bit2 (1,0)=1
                    words: vec![[sum as u32 & !3, 1], [0, 0]],
                };
                args[2] = DpiArg::Bit(1);
                args[3] = DpiArg::Real(0.5);
                Ok(None)
            }
            "c_str" => {
                let DpiArg::Str(s) = &args[0] else {
                    return Err("s".into());
                };
                Ok(Some(DpiArg::Int {
                    width: 32,
                    signed: true,
                    value: s.len() as i64,
                }))
            }
            "c_back" => {
                // context import: call the exported SV function `sv_double`.
                let mut a = [args[0].clone()];
                let r = exports.call_export("sv_double", &mut a)?;
                let Some(DpiArg::Int { value, .. }) = r else {
                    return Err("no result".into());
                };
                Ok(Some(DpiArg::Int {
                    width: 32,
                    signed: true,
                    value: value + 1,
                }))
            }
            other => Err(format!("unknown import {other}")),
        }
    }
}

#[test]
fn dpi_calls_exports_and_layouts() {
    let mut d = Design::new();
    let int = d.types.bits(32, true, false);
    let bit41 = d.types.bits(41, false, false);
    let logic36 = d.types.bits(36, false, true);
    let bit1 = d.types.bits(1, false, false);
    let real = d.types.real();
    let st = d.types.string();
    let void = d.types.intern(Type::Void);
    let mut imp = |name: &str, args: Vec<TypeId>, dirs: Vec<ArgDir>, ret: TypeId| {
        let mut i = DpiImport::new(Symbol::new(name), args, ret);
        i.dirs = dirs;
        d.imports.push(i)
    };
    let add = imp("c_add", vec![int, int], vec![], int);
    let vec = imp(
        "c_vec",
        vec![bit41, logic36, bit1, real],
        vec![ArgDir::Input, ArgDir::Output, ArgDir::Inout, ArgDir::Output],
        void,
    );
    let slen = imp("c_str", vec![st], vec![], int);
    let back = imp("c_back", vec![int], vec![], int);

    let mut def = Definition::new("t", DefKind::Module);
    // export function int sv_double(int x); return x + x; endfunction
    let mut b = BodyBuilder::new(&mut d.types);
    let x = b.param("x", int, ArgDir::Input);
    let xv = b.read(Place::Local(x), int);
    let r = b.bin(BinOp::Add, xv, xv);
    b.ret(Some(r));
    let body = def.bodies.push(b.finish());
    let fid = def.funcs.push(Func {
        name: Symbol::new("sv_double"),
        kind: FuncKind::Function,
        ret: int,
        lifetime: Lifetime::Automatic,
        body,
        loc: SrcLoc::NONE,
    });
    let did_hint = d.defs.len();
    let _ = did_hint;
    // main process
    let mut b = BodyBuilder::new(&mut d.types);
    let (y, bb, rr) = (
        Place::Local(b.local("y", logic36)),
        Place::Local(b.local("bb", bit1)),
        Place::Local(b.local("rr", real)),
    );
    let (c3, c4) = (b.sint(32, 3), b.sint(32, 4));
    let s = b.emit(int, Op::Dpi(add, vec![c3, c4]));
    b.display(DisplayKind::Display, "add=%0d", &[s]);
    let x41 = b.konst(bit41, Const::Bits(ConstBits::from_u64(41, 0x1_0000_0006)));
    let z1 = b.uint(1, 0);
    b.assign(bb.clone(), z1);
    b.emit(
        void,
        Op::DpiCall {
            import: vec,
            args: vec![
                Arg::Val(x41),
                Arg::Place(y.clone()),
                Arg::Place(bb.clone()),
                Arg::Place(rr.clone()),
            ],
        },
    );
    let (yv, bv, rv) = (b.read(y, logic36), b.read(bb, bit1), b.read(rr, real));
    b.display(DisplayKind::Display, "y=%b bb=%b r=%g", &[yv, bv, rv]);
    let hello = b.konst(st, Const::Str("hello".into()));
    let l = b.emit(int, Op::Dpi(slen, vec![hello]));
    b.display(DisplayKind::Display, "len=%0d", &[l]);
    let c10 = b.sint(32, 10);
    let r = b.emit(int, Op::Dpi(back, vec![c10]));
    b.display(DisplayKind::Display, "back=%0d", &[r]);
    b.ret(None);
    let body = def.bodies.push(b.finish());
    def.procs.push(Process {
        kind: ProcKind::Initial,
        sens: Sensitivity::None,
        body,
        loc: SrcLoc::NONE,
    });
    let did = d.defs.push(def);
    d.exports.push(DpiExport {
        c_name: Symbol::new("sv_double"),
        pkg: None,
        def: Some(did),
        func: fid,
        arg_c: vec![],
        ret_c: Default::default(),
        arg_names: vec![],
        dirs: vec![],
        arg_w: vec![],
    });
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

    let mut it = Interp::new(&d, RtOptions::default(), Context::for_test());
    it.set_dpi_host(Box::new(Host { log: vec![] }));
    assert_eq!(it.run(), ExitStatus::Quiescent);
    let out = String::from_utf8_lossy(it.ctx.captured()).into_owned();
    assert_eq!(
        out,
        "add=7\n\
         y=00000000000000000000000000000000010z bb=1 r=0.5\n\
         len=5\nback=21\n"
    );
}

#[test]
fn missing_host_is_an_error_not_a_panic() {
    let mut d = Design::new();
    let int = d.types.bits(32, true, false);
    let imp = d
        .imports
        .push(DpiImport::new(Symbol::new("nope"), vec![], int));
    let d = common::initial_in(d, &[], |b, _, _| {
        let r = b.emit(int, Op::Dpi(imp, vec![]));
        b.display(DisplayKind::Display, "%0d", &[r]);
        b.ret(None);
    });
    let (st, _) = common::run(&d, RtOptions::default());
    assert!(matches!(st, ExitStatus::Error(e) if e.contains("DPI")));
}
